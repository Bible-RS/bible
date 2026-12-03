/**
 * PostHog, beside Vercel Web Analytics (routes/+layout.ts), on the website only: the pages viewed,
 * clicks on the app's downloads, and a few things done in the web reader. The privacy page's "This
 * website" describes it; keep the two in step.
 *
 * The root layout starts it in the browser, in a build that has PUBLIC_POSTHOG_KEY (src/env.ts) and
 * never on the dev server, and posthog-js then loads in the background. Until it's started every
 * function here does nothing, so without a key nothing is loaded or sent. Session replay, heatmaps, surveys, exception capture
 * and autocapture are off, Do Not Track is respected, and PostHog's random visitor id is kept in
 * localStorage, not a cookie.
 *
 * The events' own properties are ids and numbers, made by the builders below: never a note, a
 * highlight, a search, a verse's text, or anything named by the reader, such as a plan they wrote
 * or a translation they imported (posthog.test.ts).
 */
import type { AfterNavigate, BeforeNavigate } from '$app/navigation';
import type { CaptureOptions, PostHog, PostHogConfig, Properties } from 'posthog-js';
import { REPO_URL } from './config.js';

/** PostHog's settings: only what's turned on here runs. */
export const config = (host: string): Partial<PostHogConfig> => ({
	api_host: host,
	// Page views come from the root layout's navigation hooks (`pageView`, `pageLeave`); PostHog
	// sends its own page leave when the page unloads.
	capture_pageview: false,
	capture_pageleave: true,
	autocapture: false,
	rageclick: false,
	capture_dead_clicks: false,
	capture_heatmaps: false,
	capture_exceptions: false,
	capture_performance: false,
	disable_session_recording: true,
	disable_surveys: true,
	disable_product_tours: true,
	disable_conversations: true,
	disable_web_experiments: true,
	// No scripts from PostHog's servers and no remote config: these settings are all it does.
	disable_external_dependency_loading: true,
	advanced_disable_flags: true,
	respect_dnt: true,
	// posthog-js adds the page's title to each page view. The reader's tab names a translation
	// imported in this browser by the abbreviation the reader gave it (Shell.svelte), so the title
	// stays here; the address names the page.
	property_denylist: ['title'],
	person_profiles: 'identified_only',
	persistence: 'localStorage'
});

/** A download: its platform, and its release when the link names one. */
export interface Download {
	platform: 'mac' | 'windows' | 'linux' | 'ios';
	release?: string;
}

/** The reader's events and their properties. */
export interface ReaderEvents {
	chapter_opened: { translation: string; book: string; chapter: number };
	translation_changed: { from: string; to: string };
	reading_plan_opened: { plan_id: string; custom: false } | { custom: true };
}

type Capture = [event: string, properties: Properties, options?: CaptureOptions];

let posthog: PostHog | null = null;
/** Events from before posthog-js has loaded; null until `start` and after a failed load. */
let queue: Capture[] | null = null;

/** Loads and starts PostHog (`load` imports posthog-js). An empty key does nothing. */
export function start(key: string | undefined, host: string, load: () => Promise<{ default: PostHog }>) {
	if (!key || typeof window === 'undefined' || queue || posthog) return;
	queue = [];
	load()
		.then(({ default: ph }) => {
			ph.init(key, config(host));
			posthog = ph;
			for (const c of queue ?? []) ph.capture(...c);
		})
		// Blocked or offline: nothing is counted on this page.
		.catch(() => {})
		.finally(() => (queue = null));
}

function send(...c: Capture) {
	if (posthog) posthog.capture(...c);
	else queue?.push(c);
}

/** Counts something done in the reader. */
export function track<E extends keyof ReaderEvents>(event: E, properties: ReaderEvents[E]) {
	send(event, { ...properties });
}

/** Whether a navigation shows another page. The reader's address following the chapter on screen
 *  is a shallow `goto` and doesn't; going back to an address it set does. */
const showsPage = (nav: { type: string; shallow: boolean }) => !nav.shallow || nav.type === 'popstate';

/** The page an event belongs to, should PostHog load after the address has moved on. */
const at = (url: URL): Properties => ({ $current_url: url.href, $host: url.host, $pathname: url.pathname });

/** One page view for each page shown, the first included (the root layout's `afterNavigate`). */
export function pageView(nav: AfterNavigate) {
	if (showsPage(nav)) send('$pageview', at(nav.to?.url ?? new URL(location.href)));
}

/** Leaving a page for another without unloading (`beforeNavigate`); PostHog counts the rest. */
export function pageLeave(nav: BeforeNavigate) {
	if (nav.from && !nav.willUnload && showsPage(nav)) send('$pageleave', at(nav.from.url));
}

/** Counts clicks on download links anywhere on the page (from `onMount`; returns its cleanup). */
export function trackDownloads() {
	const click = (e: MouseEvent) => {
		if (e.type === 'auxclick' && e.button !== 1) return;
		const a = e.target instanceof Element ? e.target.closest('a[href]') : null;
		const d = a instanceof HTMLAnchorElement ? download(a.href, location.origin) : null;
		// Sent at once: the download may take the page with it.
		if (d) send('download_clicked', { ...d }, { send_instantly: true });
	};
	document.addEventListener('click', click, true);
	document.addEventListener('auxclick', click, true);
	return () => {
		document.removeEventListener('click', click, true);
		document.removeEventListener('auxclick', click, true);
	};
}

const FILES: [RegExp, Download['platform']][] = [
	[/\.dmg$/i, 'mac'],
	[/\.(exe|msi|msix)$/i, 'windows'],
	[/\.(appimage|deb|rpm)$/i, 'linux']
];

/** A file on one of the repo's GitHub releases: …/releases/latest/download/<file> or
 *  …/releases/download/<tag>/<file>. */
function asset(url: URL): Download | null {
	const releases = `${new URL(REPO_URL).pathname}/releases/`;
	if (url.origin !== 'https://github.com' || !url.pathname.startsWith(releases)) return null;
	const m = /^(?:latest\/download|download\/([^/]+))\/([^/]+)$/.exec(url.pathname.slice(releases.length));
	const platform = m && FILES.find(([file]) => file.test(m[2]))?.[1];
	if (!platform) return null;
	return m[1] ? { platform, release: m[1] } : { platform };
}

/** What a link downloads, if anything: a file on the repo's releases, or the App Store.
 *  /download is a page about the app, so a visit there is not a download. */
export function download(href: string, origin: string): Download | null {
	let url: URL;
	try {
		url = new URL(href, origin);
	} catch {
		return null;
	}
	if (url.hostname === 'apps.apple.com') return { platform: 'ios' };
	return asset(url);
}

/** A translation as events name it: its id, or `imported` for one imported in this browser, whose
 *  id comes from the reader's file. */
export const translationId = (t: { id: string; imported?: unknown } | undefined) =>
	!t ? 'unknown' : t.imported ? 'imported' : t.id;

type Translation = Parameters<typeof translationId>[0];

/** `book` is the book's slug in the reader's addresses ("1-corinthians"). */
export const chapterOpened = (translation: Translation, book: string, chapter: number): ReaderEvents['chapter_opened'] => ({
	translation: translationId(translation),
	book,
	chapter
});

export const translationChanged = (from: Translation, to: Translation): ReaderEvents['translation_changed'] => ({
	from: translationId(from),
	to: translationId(to)
});

/** A built-in plan by its id; one the reader wrote only as `custom`, nothing of its own. */
export const planOpened = (plan: { id: string; custom: boolean }, builtIn: { id: string }[]): ReaderEvents['reading_plan_opened'] =>
	!plan.custom && builtIn.some((p) => p.id === plan.id) ? { plan_id: plan.id, custom: false } : { custom: true };

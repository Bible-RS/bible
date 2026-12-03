// @vitest-environment happy-dom
import type { AfterNavigate, BeforeNavigate } from '$app/navigation';
import type { PostHog } from 'posthog-js';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DOWNLOAD_URL, REPO_URL } from './config.js';

type Module = typeof import('./posthog.js');
let ph: Module;

const KEY = 'dummy-test-key-not-real';
const HOST = 'http://127.0.0.1:9';

/** A stand-in for posthog-js that records what it's given. */
function fake() {
	const client = { init: vi.fn(), capture: vi.fn() };
	const load = vi.fn(async () => ({ default: client as unknown as PostHog }));
	return { client, load };
}

const settle = () => new Promise((r) => setTimeout(r, 0));

const url = (path: string) => new URL(path, 'https://simplymybible.com');
const after = (to: string, type = 'link', shallow = false) =>
	({ type, shallow, willUnload: false, from: null, to: { url: url(to) } }) as unknown as AfterNavigate;
const before = (from: string, type = 'link', shallow = false, willUnload = false) =>
	({ type, shallow, willUnload, from: { url: url(from) }, to: null }) as unknown as BeforeNavigate;

beforeEach(async () => {
	vi.resetModules();
	ph = await import('./posthog.js');
	document.body.innerHTML = '';
});

describe('without a key', () => {
	it('loads nothing and every call is a no-op', async () => {
		const { client, load } = fake();
		ph.start(undefined, HOST, load);
		ph.start('', HOST, load);
		ph.pageView(after('/'));
		ph.pageLeave(before('/'));
		ph.track('chapter_opened', { translation: 'kjv', book: 'john', chapter: 3 });
		const stop = ph.trackDownloads();
		document.body.innerHTML = `<a href="${DOWNLOAD_URL}">Download</a>`;
		document.querySelector('a')!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
		stop();
		await settle();
		expect(load).not.toHaveBeenCalled();
		expect(client.init).not.toHaveBeenCalled();
		expect(client.capture).not.toHaveBeenCalled();
	});
});

describe('with a key', () => {
	it('starts PostHog with replay, heatmaps, surveys, exceptions and autocapture off', async () => {
		const { client, load } = fake();
		ph.start(KEY, HOST, load);
		await settle();
		expect(load).toHaveBeenCalledOnce();
		expect(client.init).toHaveBeenCalledWith(KEY, expect.objectContaining({
			api_host: HOST,
			capture_pageview: false,
			capture_pageleave: true,
			autocapture: false,
			rageclick: false,
			capture_heatmaps: false,
			capture_exceptions: false,
			disable_session_recording: true,
			disable_surveys: true,
			respect_dnt: true,
			property_denylist: ['title'],
			person_profiles: 'identified_only',
			persistence: 'localStorage'
		}));
	});

	it('keeps events from before posthog-js loads, in order', async () => {
		const { client, load } = fake();
		ph.start(KEY, HOST, load);
		ph.pageView(after('/read', 'enter'));
		ph.track('translation_changed', { from: 'kjv', to: 'bsb' });
		await settle();
		expect(client.capture.mock.calls.map((c) => c[0])).toEqual(['$pageview', 'translation_changed']);
		expect(client.capture.mock.calls[0][1]).toMatchObject({ $current_url: 'https://simplymybible.com/read' });
	});

	it('counts one page view per page, not the reader following the chapter', async () => {
		const { client, load } = fake();
		ph.start(KEY, HOST, load);
		await settle();
		ph.pageView(after('/', 'enter'));
		ph.pageView(after('/privacy'));
		// The reader's address moves with the chapter on screen (Shell.svelte).
		ph.pageView(after('/read/kjv/john/4', 'goto', true));
		// Back to an address it set, from another page.
		ph.pageView(after('/read/kjv/john/4', 'popstate', true));
		expect(client.capture.mock.calls.map((c) => [c[0], c[1].$pathname])).toEqual([
			['$pageview', '/'],
			['$pageview', '/privacy'],
			['$pageview', '/read/kjv/john/4']
		]);
	});

	it('leaves a page for another in the app, but not one that unloads', async () => {
		const { client, load } = fake();
		ph.start(KEY, HOST, load);
		await settle();
		ph.pageLeave(before('/'));
		ph.pageLeave(before('/read/kjv/john/3', 'goto', true));
		ph.pageLeave(before('/', 'link', false, true));
		expect(client.capture.mock.calls.map((c) => [c[0], c[1].$pathname])).toEqual([['$pageleave', '/']]);
	});

	it('counts clicks on download links, sent at once', async () => {
		const { client, load } = fake();
		ph.start(KEY, HOST, load);
		await settle();
		const stop = ph.trackDownloads();
		document.body.innerHTML = `
			<a id="nav" href="${DOWNLOAD_URL}"><span>Download</span></a>
			<a id="read" href="/read">Read online</a>
			<a id="notes" href="${REPO_URL}/releases">Release Notes</a>`;
		const click = (selector: string, type = 'click', button = 0) =>
			document.querySelector(selector)!.dispatchEvent(new MouseEvent(type, { bubbles: true, button }));
		click('#nav span');
		click('#read');
		click('#notes');
		// A right click isn't a download; a middle click opens it in a new tab.
		click('#nav', 'auxclick', 2);
		click('#nav', 'auxclick', 1);
		stop();
		click('#nav');
		expect(client.capture.mock.calls).toEqual([
			['download_clicked', { platform: 'mac' }, { send_instantly: true }],
			['download_clicked', { platform: 'mac' }, { send_instantly: true }]
		]);
	});
});

describe('download', () => {
	const origin = 'https://simplymybible.com';
	const releases = `${REPO_URL}/releases`;

	it('knows the repo’s release files and the App Store', () => {
		expect(ph.download(DOWNLOAD_URL, origin)).toEqual({ platform: 'mac' });
		expect(ph.download(`${releases}/download/v0.3.0/bible-rs-universal.dmg`, origin)).toEqual({
			platform: 'mac',
			release: 'v0.3.0'
		});
		expect(ph.download(`${releases}/latest/download/Bible-Setup.exe`, origin)).toEqual({ platform: 'windows' });
		expect(ph.download(`${releases}/download/v1.0.0/bible.msi`, origin)).toEqual({ platform: 'windows', release: 'v1.0.0' });
		expect(ph.download('https://apps.apple.com/app/id0000000000', origin)).toEqual({ platform: 'ios' });
	});

	it('ignores everything else', () => {
		for (const href of [
			'/read',
			'/download',
			`${origin}/download`,
			'/downloads',
			'https://example.com/download',
			releases,
			`${releases}/tag/v0.3.0`,
			`${releases}/download/v0.3.0/notes.txt`,
			'https://github.com/someone/else/releases/latest/download/app.dmg',
			'http://[bad'
		]) {
			expect(ph.download(href, origin), href).toBeNull();
		}
	});
});

describe('event properties', () => {
	const TEXT = 'My prayer list for Mum';

	it('name a built-in plan by its id and a custom plan only as custom', () => {
		const catalogue = [{ id: 'john-21' }];
		expect(ph.planOpened({ id: 'john-21', custom: false }, catalogue)).toEqual({ plan_id: 'john-21', custom: false });
		expect(ph.planOpened({ id: 'custom-4f2a', custom: true }, catalogue)).toEqual({ custom: true });
		expect(ph.planOpened({ id: 'not-in-the-catalogue', custom: false }, catalogue)).toEqual({ custom: true });
	});

	it('name an imported translation only as imported', () => {
		expect(ph.translationId({ id: 'kjv' })).toBe('kjv');
		expect(ph.translationId({ id: 'mine', imported: { format: 'osis', bytes: 1 } })).toBe('imported');
		expect(ph.translationId(undefined)).toBe('unknown');
	});

	it('leave the page title out of what posthog-js sends', async () => {
		// The reader's tab names an imported translation by the abbreviation its reader gave it
		// (Shell.svelte), and posthog-js copies the title into each page view.
		document.title = `John 3 ${TEXT} – Read the Full Chapter`;
		const sent: { event: string; properties: Record<string, unknown> }[] = [];
		vi.stubGlobal('fetch', vi.fn(async () => new Response('{}')));
		let client: PostHog | undefined;
		ph.start(KEY, HOST, async () => {
			const m = await import('posthog-js');
			client = m.default;
			return m;
		});
		await vi.waitFor(() => expect(client).toBeDefined());
		await settle();
		// happy-dom's user agent reads as a bot's, whose events posthog-js drops.
		client!.set_config({ opt_out_useragent_filter: true });
		client!.on('eventCaptured', (e) => sent.push(e));
		ph.pageView(after('/read', 'enter'));
		ph.track('chapter_opened', { translation: 'imported', book: 'john', chapter: 3 });
		ph.pageLeave(before('/read'));
		vi.unstubAllGlobals();
		expect(sent.map((e) => e.event)).toEqual(['$pageview', 'chapter_opened', '$pageleave']);
		for (const e of sent) {
			expect(e.properties, e.event).not.toHaveProperty('title');
			expect(JSON.stringify(e.properties), e.event).not.toContain(TEXT);
		}
	});

	it('never carry text from the reader', () => {
		const plan = { id: 'custom-1', custom: true, title: TEXT, description: TEXT };
		const imported = { id: TEXT, name: TEXT, abbrev: TEXT, imported: { format: 'usfm', bytes: 1 } };
		const events = [
			ph.planOpened(plan, [{ id: 'john-21' }]),
			ph.translationChanged({ id: 'kjv' }, imported),
			ph.chapterOpened(imported, 'john', 3)
		];
		for (const e of events) {
			expect(JSON.stringify(e)).not.toContain(TEXT);
			for (const key of Object.keys(e)) {
				expect(['plan_id', 'custom', 'from', 'to', 'translation', 'book', 'chapter']).toContain(key);
			}
		}
		expect(events).toEqual([
			{ custom: true },
			{ from: 'kjv', to: 'imported' },
			{ translation: 'imported', book: 'john', chapter: 3 }
		]);
	});
});

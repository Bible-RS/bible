// @vitest-environment happy-dom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import DownloadPage from '../routes/(site)/download/+page.svelte';
import { DOWNLOAD_URL, NAME, SITE_URL, VERSION } from './config.js';
import Nav from './Nav.svelte';
import AboutTab from './read/settings/AboutTab.svelte';

let shown: ReturnType<typeof mount> | undefined;

beforeEach(() => {
	// DownloadCount asks GitHub for the count; the test has no network.
	vi.stubGlobal('fetch', vi.fn(async () => new Response('[]', { status: 503 })));
});

afterEach(() => {
	if (shown) unmount(shown);
	shown = undefined;
	document.head.innerHTML = '';
	document.body.innerHTML = '';
	vi.unstubAllGlobals();
});

function show(component: Parameters<typeof mount>[0]) {
	shown = mount(component, { target: document.body });
	flushSync();
}

describe('download links', () => {
	it('the download page is a page, with the disk image behind its button', () => {
		show(DownloadPage);
		expect(document.querySelector('h1')?.textContent).toBe(`Download ${NAME} for Mac`);
		expect(document.body.textContent).toContain(`Version ${VERSION}`);
		expect(document.querySelector<HTMLAnchorElement>('a.download')?.getAttribute('href')).toBe(DOWNLOAD_URL);
		expect(document.head.querySelector('link[rel="canonical"]')?.getAttribute('href')).toBe(`${SITE_URL}/download`);
		expect(document.head.querySelector('meta[name="robots"]')).toBeNull();
	});

	it("the nav's Download and the reader's Get the Mac App start the download", () => {
		show(Nav);
		expect(document.querySelector('a.pill.mac')?.getAttribute('href')).toBe(DOWNLOAD_URL);
		unmount(shown!);
		show(AboutTab);
		const get = [...document.querySelectorAll('a')].find((a) => a.textContent?.trim() === 'Get the Mac App');
		expect(get?.getAttribute('href')).toBe(DOWNLOAD_URL);
	});
});

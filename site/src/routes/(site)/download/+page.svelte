<!--
	The download page, for search results and links to /download. Its button, like every download
	button on the site, links straight to the disk image on the latest GitHub release.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import Actions from '#lib/Actions.svelte';
	import Doc from '#lib/Doc.svelte';
	import DownloadCount from '#lib/DownloadCount.svelte';
	import { ARCH, MIN_MACOS, NAME, REPO_URL, SITE_NAME, VERSION } from '#lib/config.js';
	import Meta from '#lib/read/seo/Meta.svelte';

	const path = '/download';
	const title = `Download ${NAME} for Mac | ${SITE_NAME}`;
	const description = `Download ${NAME}, a free, very fast, native Bible reader for the Mac. Version ${VERSION}, for ${ARCH} Macs with macOS ${MIN_MACOS} or later.`;
	const crumbs = [
		{ name: 'Home', path: '/' },
		{ name: 'Download', path }
	];
</script>

<Meta {title} {description} {path} {crumbs} type="website" />

<Doc heading="Download {NAME} for Mac" meta="Free · Version {VERSION}">
	<p class="lede">
		{NAME} is a very fast, native Bible reader for the Mac, written in Rust. It's free, and its seven
		public-domain translations come built in and work offline.
	</p>

	<div class="get">
		<Actions />
		<p class="requires">For {ARCH} Macs with macOS {MIN_MACOS} or later<DownloadCount repo={REPO_URL} /></p>
	</div>

	<h2>Install</h2>
	<ol>
		<li>Open the disk image once it has downloaded.</li>
		<li>Drag {NAME} into the Applications folder beside it.</li>
		<li>Open {NAME} from your Applications folder.</li>
	</ol>

	<h2>Updates</h2>
	<p>
		{NAME} looks for a new version once a day and asks before it updates. To look now, choose
		<strong>{NAME} › Check for Updates…</strong>. The <a href="{REPO_URL}/releases">release notes</a> on
		GitHub list the changes in each version.
	</p>

	<h2>Not on a Mac?</h2>
	<!-- hooks.server.ts sets up the reader's page on the server, so links to it need a full page load. -->
	<p>
		<a href={resolve('/read')} data-sveltekit-reload>Read on the web</a>. The reader runs in your
		browser, on phones and tablets too.
	</p>
</Doc>

<style>
	.get {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 14px;
		margin: 28px 0 8px;
	}

	.get :global(.actions) {
		justify-content: flex-start;
	}

	.get .requires {
		margin: 0;
		font-size: 13px;
		line-height: 20px;
	}
</style>

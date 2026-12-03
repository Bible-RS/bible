<script lang="ts">
	import { onMount } from 'svelte';
	import { browser } from '$app/env';
	import { PUBLIC_POSTHOG_HOST, PUBLIC_POSTHOG_KEY } from '$app/env/public';
	import { afterNavigate, beforeNavigate } from '$app/navigation';
	import * as posthog from '#lib/posthog.js';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();

	// PostHog (lib/posthog.ts), in a build with its key (src/env.ts); without one this block and
	// posthog-js are left out of the build. Pages prerendered without JavaScript (csr = false) don't
	// run it.
	if (__POSTHOG__) {
		if (browser) posthog.start(PUBLIC_POSTHOG_KEY, PUBLIC_POSTHOG_HOST, () => import('posthog-js'));
		beforeNavigate(posthog.pageLeave);
		afterNavigate(posthog.pageView);
		onMount(posthog.trackDownloads);
	}
</script>

<svelte:head>
	<link rel="icon" type="image/png" href="/favicon.png" />
	<link rel="apple-touch-icon" sizes="180x180" href="/apple-touch-icon.png" />
</svelte:head>

{@render children()}

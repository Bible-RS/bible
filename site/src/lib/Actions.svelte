<!-- The two ways to get Bible: the Mac app's disk image, and the reader on the web. -->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { DOWNLOAD_URL } from './config.js';
</script>

<div class="actions">
	<a class="download" href={DOWNLOAD_URL}>
		<svg viewBox="0 0 17 21" aria-hidden="true">
			<path
				d="M11.2 4.3c.6-.8 1-1.8.9-2.8-.9 0-2 .6-2.6 1.4-.6.7-1.1 1.7-.9 2.7 1 .1 2-.5 2.6-1.3zM12.1 5.8c-1.4-.1-2.7.8-3.3.8-.7 0-1.7-.8-2.9-.8C4.4 5.9 3 6.8 2.2 8.1c-1.6 2.7-.4 6.8 1.1 9 .8 1.1 1.7 2.3 2.8 2.3 1.1 0 1.6-.7 2.9-.7 1.4 0 1.8.7 2.9.7 1.2 0 2-1.1 2.7-2.2.9-1.3 1.2-2.5 1.2-2.6 0 0-2.4-.9-2.4-3.6 0-2.2 1.8-3.3 1.9-3.4-1-1.5-2.6-1.7-3.2-1.7z"
			/>
		</svg>
		Download for macOS
	</a>
	<!-- hooks.server.ts sets up the reader's page on the server, so links to it need a full page load. -->
	<a class="web" href={resolve('/read')} data-sveltekit-reload>
		<svg viewBox="0 0 16 16" aria-hidden="true">
			<circle cx="8" cy="8" r="6.5" />
			<path d="M1.5 8h13M8 1.5c-1.8 1.7-2.8 4-2.8 6.5s1 4.8 2.8 6.5M8 1.5c1.8 1.7 2.8 4 2.8 6.5s-1 4.8-2.8 6.5" />
		</svg>
		Read on the web
	</a>
</div>

<style>
	.actions {
		--solid-edge: 0 10px 30px rgba(255, 255, 255, 0.07);
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		gap: 12px;
	}

	:global(:root[data-theme='light']) .actions {
		--solid-edge: 0 10px 30px rgba(0, 0, 0, 0.14);
	}

	/* The Mac download leads and the web version follows as the raised button. */
	.actions .download {
		--fill: var(--solid);
		--fill-hover: var(--solid-hover);
		--ink: var(--on-solid);
		--edge: var(--solid-edge);
	}

	.actions .web {
		--fill: var(--raised);
		--fill-hover: var(--raised), color-mix(in srgb, var(--fg) 8%, transparent);
		--ink: var(--fg);
		--edge: var(--raised-edge);
	}

	/* Starting at .actions outweighs a page's own link styles, such as Doc's link colour. */
	.actions .download,
	.actions .web {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 9px;
		padding: 13px 22px 13px 20px;
		border-radius: 999px;
		background: var(--fill);
		box-shadow: var(--edge);
		color: var(--ink);
		font: 600 15px/18px var(--sans);
		text-decoration: none;
		transition:
			scale 0.2s,
			background-color 0.2s;
	}

	.actions .download:hover,
	.actions .web:hover {
		background: var(--fill-hover);
		scale: 1.03;
	}

	.download svg {
		width: 15px;
		height: 18px;
		fill: currentColor;
	}

	.web svg {
		width: 16px;
		height: 16px;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.3;
		stroke-linecap: round;
	}

	/* Phones and tablets can't run the Mac app, so there the web version leads. */
	@media (max-width: 640px), (hover: none) and (pointer: coarse) {
		.actions .web {
			order: -1;
			--fill: var(--solid);
			--fill-hover: var(--solid-hover);
			--ink: var(--on-solid);
			--edge: var(--solid-edge);
		}

		.actions .download {
			--fill: var(--raised);
			--fill-hover: var(--raised), color-mix(in srgb, var(--fg) 8%, transparent);
			--ink: var(--fg);
			--edge: var(--raised-edge);
		}
	}

	@media (max-width: 640px) {
		.actions {
			flex-direction: column;
			width: min(100%, 300px);
		}
	}
</style>

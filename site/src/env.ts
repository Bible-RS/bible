import { defineEnvVars } from '@sveltejs/kit/env';

/**
 * The site's environment variables, read as `$app/env/public`. PostHog's are static: every page is
 * prerendered, so the build inlines the values Vercel has when it builds, and changing one takes a
 * new deploy. With no key the build leaves PostHog out (src/lib/posthog.ts).
 */
export const variables = defineEnvVars({
	PUBLIC_POSTHOG_KEY: {
		public: true,
		static: true,
		description: "The PostHog project's API key. Unset or empty: no PostHog.",
		schema: (value) => value?.trim() || undefined
	},
	PUBLIC_POSTHOG_HOST: {
		public: true,
		static: true,
		description: 'Where PostHog events go. Default: PostHog US Cloud.',
		schema: (value) => value?.trim() || 'https://us.i.posthog.com'
	}
});

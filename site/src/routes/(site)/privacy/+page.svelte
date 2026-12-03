<script lang="ts">
	import { resolve } from '$app/paths';
	import { SITE_NAME, SITE_URL } from '#lib/config.js';
	import Doc from '#lib/Doc.svelte';

	const title = `Privacy policy | ${SITE_NAME}`;
	const description =
		'The Bible app collects no data: no account, no analytics, no ads, no tracking. Your highlights, notes and bookmarks stay on your device unless you turn on sync.';
	const url = `${SITE_URL}/privacy`;
</script>

<svelte:head>
	<title>{title}</title>
	<meta name="description" content={description} />
	<link rel="canonical" href={url} />
</svelte:head>

<Doc heading="Privacy policy" meta="Updated 1 December 2026. Covers Bible for iPhone, iPad and Mac, and this website.">
	<p class="lede">
		The Bible app for iPhone, iPad and Mac collects no data. There's no account, no analytics, no ads
		and no tracking. Your highlights, notes, bookmarks, searches and reading history are never sent
		to the developer.
	</p>

	<h2>What stays on your device</h2>
	<p>
		The app saves your highlights, notes, bookmarks, reading position, history and settings in a
		file inside it on your iPhone, iPad or Mac. They leave it only when you export, share or sync
		them. On iPhone and iPad, your device's iCloud or computer backups include them, as they do for
		any app. Translations you import on the Mac stay on your Mac.
	</p>

	<h2>Study Library sync</h2>
	<p>
		The Study Library is off until you turn it on. On iPhone and iPad, <strong>Sync with
		iCloud</strong> in the Text and theme settings keeps a copy of your notes, highlights, bookmarks
		and reading plans in a Bible Study Library folder in your iCloud Drive. On the Mac,
		<strong>Sync with a folder</strong> keeps the same copy in a folder you choose, such as one in
		iCloud Drive or Dropbox. Each device that uses the folder picks up the others' changes. The
		service that syncs the folder, such as Apple's iCloud Drive, moves the files between your
		devices, and its own privacy policy covers them. None of it goes to the developer. Your reading
		position, history and settings stay on each device.
	</p>

	<h2>When the app uses the internet</h2>
	<p>
		On iPhone and iPad, only through iCloud Drive, and only if you turn on Sync with iCloud. iCloud
		Drive then uploads your study library and downloads changes from your other devices. The app
		makes no network connections of its own, and the eight translations are inside it.
	</p>
	<p>The Mac app goes online for these only:</p>
	<ul>
		<li>
			Checking for updates, which downloads the list of releases from GitHub. The request carries
			only the app's version, and GitHub sees your IP address, as with any download.
		</li>
		<li>
			Online translations you add yourself: the ESV, NLT, NET, or a Bible from API.Bible. The app
			asks that publisher's server directly for the chapters you open, with your API key where one
			is needed. For API.Bible it also reports which passages were shown, with random identifiers,
			as API.Bible's terms require. Each publisher's own privacy policy covers those requests.
		</li>
		<li>
			Translations you install from CrossWire. Only when you press Install in Settings, or run
			<code>bible-rs install kr92</code>, the app downloads that translation from CrossWire's
			server. The request carries the app's version, and CrossWire sees your IP address.
		</li>
		<li>
			Search by meaning, if you set it up. When you tick Meaning under the search field (with text
			already in the field, that sends it at once), press Return while it is ticked, or run
			<code>bible-rs meaning</code>, the app sends what you typed, with its own instructions to the
			model (they name the translation you are reading and its language) and your API key if you
			gave one, to Anthropic or to the OpenAI-compatible server whose address you entered. A key
			for an OpenAI-compatible server goes only to the address it was saved for. It sends
			no verse text, notes or highlights. That provider's privacy
			policy covers the request.
		</li>
	</ul>

	<h2>Sharing and crash reports</h2>
	<p>
		When you copy or share a verse, or export your notes, it goes only where you send it. Apple
		passes crash reports to developers only if you've turned on sharing with app developers in your
		device's settings. They describe the crash, not your notes or highlights.
	</p>

	<h2>Children</h2>
	<p>The app collects nothing from anyone, children included.</p>

	<h2>This website</h2>
	<p>
		This site sets no cookies and serves its own fonts. It counts page views with Vercel Web
		Analytics. For each view, Vercel records the page, the site that linked to it, your country,
		region and city, and your browser, operating system and device type. In the web reader, the
		page is the chapter it opens at. Vercel tells visits apart with a hash of the request, which it
		discards after 24 hours, and doesn't link the views to you or your IP address. The site also
		loads the download count from GitHub, which sees your IP address when it serves it.
	</p>
	<p>
		The site also uses PostHog to count what people do on it. PostHog records the pages you view,
		how long you stay and how far you scroll, and clicks on the download buttons. In the web reader
		it records which chapters, translations and built-in reading plans you open. A plan you wrote
		counts only as one of yours. With each of these, PostHog gets the site that linked to the page,
		your browser and its language, your operating system, device type, screen size and time zone,
		and your approximate location, which it works out from your IP address. It tells visits apart
		with a random ID kept in your browser's storage. The site never sends your notes, highlights,
		searches or the text of the verses. If your browser asks sites not to track you, PostHog sends
		nothing. The apps don't use PostHog.
	</p>
	<p>
		In the web reader, the NLT comes live from Tyndale. When you choose it, the reader asks this
		site for the chapter you're reading, and the site asks Tyndale's NLT API for it with the
		site's own key. Tyndale sees which chapter the site asked for, but not your browser or your IP
		address. Vercel's servers keep each chapter for up to a day, so the next reader of it
		doesn't ask Tyndale again. To keep the service from being overused, the site counts how many
		chapters each IP address asks for. The counts are kept in memory and deleted about a day after
		that address's first request. Your browser keeps only the chapter on screen, and only until
		you move on.
	</p>

	<h2>Changes and questions</h2>
	<p>
		Changes to this policy are published on this page with a new date. Questions are welcome on the
		<a href={resolve('/(site)/support')}>support page</a>.
	</p>

</Doc>

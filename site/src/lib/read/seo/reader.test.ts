import { describe, expect, it } from 'vitest';
import { load } from '../../../routes/read/+layout.server';
import { sitemaps } from './sitemap';

type Data = Exclude<Awaited<ReturnType<typeof load>>, void>;
const read = (params: Record<string, string>) =>
	load({ params } as unknown as Parameters<typeof load>[0]) as Promise<Data>;

describe('/read', () => {
	it('names itself as canonical and describes the reader and its translations', async () => {
		const data = await read({});
		expect(data.restore).toBe(true);
		expect(data.path).toBe('/read');
		expect(data.title).toBe('Read the Bible Online Free – 7 Translations | Simply My Bible');
		expect(data.description).toBe(
			'Read the Bible free online in 7 translations: KJV, WEB, BSB, ASV, YLT, DBY and WBS. No account needed; it works offline and opens where you left off.'
		);
		expect(data.description.length).toBeLessThanOrEqual(155);
		for (const t of data.translations) expect(data.description).toContain(t.abbrev);
		expect(data.crumbs).toEqual([
			{ name: 'Home', path: '/' },
			{ name: 'Read online', path: '/read' }
		]);
		expect(data.type).toBe('website');
	});

	it('still carries John 1 (KJV) to show until the saved place loads', async () => {
		const data = await read({});
		expect(data.translation).toBe('kjv');
		expect(data.label).toBe('John 1');
		expect(data.content.blocks.length).toBeGreaterThan(0);
	});

	it("leaves a chapter's page as it was", async () => {
		const data = await read({ translation: 'kjv', book: 'john', chapter: '1' });
		expect(data.restore).toBe(false);
		expect(data.path).toBe('/read/kjv/john/1');
		expect(data.title).toBe('John 1 KJV – Read the Full Chapter | Simply My Bible');
		expect(data.crumbs.at(-1)).toEqual({ name: '1', path: '/read/kjv/john/1' });
		expect(data.type).toBeUndefined();
	});

	it('is listed in the sitemap of pages', { timeout: 60_000 }, async () => {
		const pages = (await sitemaps()).find((s) => s.file === 'pages.xml')!;
		expect(pages.paths).toContain('/read');
		expect(new Set(pages.paths).size).toBe(pages.paths.length);
	});
});

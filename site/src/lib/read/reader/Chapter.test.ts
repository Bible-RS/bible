// @vitest-environment happy-dom
import { mount, unmount } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import { BOOKS, bookFromSlug, chapterFromPath } from '../books';
import type { ChapterContent } from '../core';
import Chapter from './Chapter.svelte';

/** A typeset chapter with no verses (the heads are what's tested). */
function content(slug: string, n: number): ChapterContent {
	const book = bookFromSlug(BOOKS, slug)!;
	return {
		index: chapterFromPath(BOOKS, slug, String(n))!,
		book: book.index,
		chapter: n,
		status: { type: 'ready' },
		bookName: book.name,
		bookTitle: book.name === 'James' ? 'The General Epistle of James' : '',
		blocks: []
	};
}

let mounted: ReturnType<typeof mount>[] = [];

afterEach(() => {
	for (const m of mounted) unmount(m);
	mounted = [];
	document.body.replaceChildren();
});

const text = (el: Element) => el.textContent!.replace(/\s+/g, ' ').trim();

/** Chapters one after another, as the reader's scroller holds them; `here` is the one in the address. */
function reader(chapters: (ChapterContent | string)[], here = 0, quiet = false) {
	chapters.forEach((c, i) => {
		const loading = typeof c === 'string';
		mounted.push(
			mount(Chapter, {
				target: document.body,
				props: {
					index: loading ? 0 : c.index,
					content: loading ? null : c,
					label: loading ? c : '',
					abbrev: 'KJV',
					marks: new Map(),
					selected: new Set<number>(),
					flash: null,
					noteOpen: null,
					quiet,
					redLetters: false,
					justify: false,
					anchors: i === here
				}
			})
		);
	});
	return {
		h1: [...document.querySelectorAll('h1')].map(text),
		h2: [...document.querySelectorAll('h2')].map(text)
	};
}

describe('chapter heads', () => {
	it('name a later chapter by its book and number', () => {
		expect(reader([content('james', 2)]).h1).toEqual(['James 2']);
	});

	it('name a psalm as the site does ("Psalm 5")', () => {
		expect(reader([content('psalms', 5)]).h1).toEqual(['Psalm 5']);
	});

	it('name a first chapter by its number too, not just its book', () => {
		expect(reader([content('james', 1)]).h1).toEqual(['James 1']);
		expect(document.querySelector('.subtitle')?.textContent).toBe('The General Epistle of James');
	});

	it('give the page one h1, the chapter in the address; the chapters around it are h2s', () => {
		const { h1, h2 } = reader([content('james', 1), content('james', 2), content('james', 3)], 1);
		expect(h1).toEqual(['James 2']);
		expect(h2).toEqual(['James 1', 'James 3']);
	});

	it('keep a heading in focus mode', () => {
		expect(reader([content('romans', 10)], 0, true).h1).toEqual(['Romans 10 · KJV']);
	});

	it('keep a psalm heading in focus mode', () => {
		expect(reader([content('psalms', 5)], 0, true).h1).toEqual(['Psalm 5 · KJV']);
	});

	it('name a chapter still loading from its label', () => {
		expect(reader(['Romans 10']).h1).toEqual(['Romans 10']);
	});
});

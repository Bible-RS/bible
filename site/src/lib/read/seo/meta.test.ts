import { beforeAll, describe, expect, it } from 'vitest';
import { load } from '../../../routes/read/+layout.server';
import { CHAPTERS, chapterLabel, Core, type Run } from '../core';
import { translationBytes, wasmBytes } from '../node';
import * as wasm from '../wasm/bible.js';
import { chapterDescription, versesText } from './meta';

const run = (text: string, more: Partial<Run> = {}): Run => ({
	text,
	verse: 1,
	number: false,
	red: false,
	italic: false,
	bold: false,
	smallCaps: false,
	offset: 0,
	added: false,
	...more
});

/** Two words joined with no space between them: "greeting.My", "LORD;consider", "prayIn". */
const RUN_TOGETHER = /[A-Za-z][.,;:!?][A-Za-z]|[a-z][A-Z]/;

describe('versesText', () => {
	it('puts a space between verses and between the lines of a verse, and leaves out verse numbers', () => {
		const verses = [
			{
				runs: [
					run('1 ', { number: true }),
					run('Give ear to my words, O L'),
					run('ORD', { smallCaps: true }),
					run(';'),
					run(' ', { added: true }),
					run('consider my groaning.')
				]
			},
			{ runs: [run('2 ', { number: true }), run('Attend to the sound of my cry,'), run(' ', { added: true }), run('my King')] }
		];
		expect(versesText(verses)).toBe('Give ear to my words, O LORD; consider my groaning. Attend to the sound of my cry, my King');
	});
});

describe("a chapter page's description", () => {
	const description = async (translation: string, book: string, chapter: string) =>
		((await load({ params: { translation, book, chapter } } as Parameters<typeof load>[0])) as { description: string }).description;

	// Live on 2026-11-30 these read "…greeting.My brethren…" and "O LORD;consider my groaning.Attend…".
	it("puts a space between verses and between a psalm's lines", async () => {
		expect(await description('kjv', 'james', '1')).toBe(
			'James 1 (KJV): James, a servant of God and of the Lord Jesus Christ, to the twelve tribes which are scattered abroad, greeting. My brethren, count it all…'
		);
		expect(await description('bsb', 'psalms', '5')).toBe(
			'Psalm 5 (BSB): Give ear to my words, O LORD; consider my groaning. Attend to the sound of my cry, my King and my God, for to You I pray. In the morning, O…'
		);
	});
});

describe('chapterDescription', () => {
	let c: Core;
	const abbrevs = new Map<string, string>();
	beforeAll(async () => {
		wasm.initSync({ module: wasmBytes() });
		c = new Core(async (id) => translationBytes(id));
		for (const info of await Promise.all(c.bundled.map((id) => c.load(id)))) abbrevs.set(info.id, info.abbrev);
	});

	it('runs no words together in any chapter, and stays within a search snippet', () => {
		const bad: string[] = [];
		for (const id of c.bundled) {
			const abbrev = abbrevs.get(id)!;
			for (let index = 0; index < CHAPTERS; index++) {
				const label = `${chapterLabel(index)} (${abbrev}): `;
				const verses = c.verses(id, index);
				const d = chapterDescription(chapterLabel(index), abbrev, verses);
				// The chapter's own opening words, cut at a word.
				const opening = versesText(verses).startsWith(d.slice(label.length).replace(/…$/, ''));
				if (!d.startsWith(label) || d.length > 155 || d.length < 100 || RUN_TOGETHER.test(d) || !opening) bad.push(`${id}: ${d}`);
			}
		}
		expect(bad).toEqual([]);
	}, 60_000);
});

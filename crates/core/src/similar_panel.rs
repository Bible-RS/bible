//! The fused "Similar" list of the Related panel and `bible-rs related` (spec §4, §8, §10): every
//! precomputed source ([`Similar`]) and the original-words source ([`OrigIndex`]) resolved into
//! the display translation, then [`fuse`]d, each row tagged with the sources that ranked it and,
//! when the original words did, the words it shares with the verse.

use crate::books::{Testament, VerseRef};
use crate::model::Translation;
use crate::similar::{Similar, SimilarVerse, TOP, fuse, resolve_pairs};
use crate::similar_orig::{ORIG_ID, OrigIndex};
use crate::strongs::Strongs;

/// Raw neighbours asked of the original-words source, so that rows dropped by the exclusion
/// (own verse, shown cross-references, verses the translation lacks) don't leave the list short.
pub const FETCH: usize = 100;
/// Shared original words shown on a row.
pub const SHARED: usize = 3;

/// A precomputed source and the tag it carries.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub similar: &'a Similar,
    pub label: &'a str,
}

/// The original-words source: the Strong's data and the index built from it once.
#[derive(Debug, Clone, Copy)]
pub struct Original<'a> {
    pub strongs: &'a Strongs,
    pub index: &'a OrigIndex,
}

/// A row of the fused list.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The verse's index in the display translation.
    pub verse: u32,
    /// The rank-fusion score.
    pub score: f64,
    /// The sources that ranked the verse, in the order they were given, `orig` last.
    pub tags: Vec<String>,
    /// Up to [`SHARED`] original words (lexicon lemmas) the verse shares with the one asked
    /// about, rarest first; empty unless `orig` ranked it.
    pub shared: Vec<String>,
    /// The transliteration of each of [`Row::shared`], same order, for a display that can't
    /// show Hebrew script.
    pub shared_translit: Vec<String>,
}

/// The tag of a precomputed source: its translation's abbreviation when that translation is
/// known, else its ID in capitals.
pub fn source_label(id: &str, abbrev: Option<&str>) -> String {
    abbrev.filter(|a| !a.is_empty()).map_or_else(|| id.to_uppercase(), str::to_string)
}

/// The tag of the original-words source: the language of the verse's testament.
pub fn orig_label(v: VerseRef) -> &'static str {
    match v.book.testament() {
        Testament::Old => "Hebrew",
        Testament::New => "Greek",
    }
}

/// The list of up to [`TOP`] verses for `v` in `t`: each of `sources` and `orig` resolved as
/// [`resolve_pairs`] does (leaving out `v`'s own verse, the indices in `shown` and verses `t`
/// lacks), cut to [`TOP`], then fused. A source of the ID `orig` among `sources` is ignored.
/// Nothing here depends on the language of `t`: it only resolves the numbers (R10).
pub fn panel_list(
    t: &Translation,
    v: VerseRef,
    shown: &[u32],
    sources: &[Source<'_>],
    orig: Option<Original<'_>>,
) -> Vec<Row> {
    let mut lists: Vec<(&str, Vec<SimilarVerse>)> = Vec::new();
    for s in sources.iter().filter(|s| s.similar.translation != ORIG_ID) {
        let mut list = s.similar.related(t, v, shown);
        list.truncate(TOP);
        lists.push((s.similar.translation.as_str(), list));
    }
    if let Some(o) = orig {
        let pairs = o.index.from_verse(o.strongs, v, FETCH);
        let mut list = resolve_pairs(t, v, shown, pairs);
        list.truncate(TOP);
        lists.push((ORIG_ID, list));
    }
    let borrowed: Vec<(&str, &[SimilarVerse])> = lists.iter().map(|(id, l)| (*id, l.as_slice())).collect();
    fuse(t, &borrowed, TOP)
        .into_iter()
        .map(|f| {
            let tags = f
                .sources
                .iter()
                .map(|id| match sources.iter().find(|s| s.similar.translation == *id) {
                    Some(s) if id != ORIG_ID => s.label.to_string(),
                    _ => orig_label(v).to_string(),
                })
                .collect();
            let words = match orig {
                Some(o) if f.sources.iter().any(|s| s == ORIG_ID) => {
                    let to = lists
                        .iter()
                        .find(|(id, _)| *id == ORIG_ID)
                        .and_then(|(_, l)| l.iter().find(|r| r.verse == f.verse).map(|r| r.pair.to));
                    to.map_or_else(Vec::new, |to| shared_words(o, v, to))
                }
                _ => Vec::new(),
            };
            let (shared, shared_translit) = words.into_iter().unzip();
            Row { verse: f.verse, score: f.score, tags, shared, shared_translit }
        })
        .collect()
}

/// The lemmas of the numbers `a` and `b` share, rarest first, each lemma once, at most [`SHARED`].
fn shared_words(o: Original<'_>, a: VerseRef, b: VerseRef) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for n in o.index.shared(o.strongs, a, b) {
        let Some(entry) = o.strongs.entry(n) else { continue };
        let lemma = entry.lemma.trim();
        if !lemma.is_empty() && !out.iter().any(|(l, _)| l == lemma) {
            out.push((lemma.to_string(), entry.translit.trim().to_string()));
        }
        if out.len() == SHARED {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::BookId;
    use crate::model::{TranslationBuilder, TranslationMeta};
    use crate::strongs::Builder;

    fn v(book: u8, chapter: u8, verse: u8) -> VerseRef {
        VerseRef::new(BookId(book), chapter, verse)
    }

    const GEN: u8 = 0;
    const MATT: u8 = 39;

    /// Made-up verses (no real text): Genesis 1:1-6 with 1:3-4 joined, Genesis 2:1 and Matthew 1:1-2.
    fn toy(id: &str, text: &str) -> Translation {
        let mut b = TranslationBuilder::new(TranslationMeta { id: id.into(), ..TranslationMeta::default() });
        b.begin_book(BookId(GEN));
        b.begin_chapter(1);
        for (n, end) in [(1, 1), (2, 2), (3, 4), (5, 5), (6, 6)] {
            b.begin_verse(n, end);
            b.text(text);
        }
        b.begin_chapter(2);
        b.begin_verse(1, 1);
        b.text(text);
        b.begin_book(BookId(MATT));
        b.begin_chapter(1);
        for n in [1, 2] {
            b.begin_verse(n, n);
            b.text(text);
        }
        b.finish()
    }

    fn similar(id: &str, rows: &[(VerseRef, VerseRef, f32)]) -> Similar {
        let mut s = format!("# model: toy\n# translation: {id}\n");
        for (a, b, score) in rows {
            s += &format!("{}\t{}\t{score}\n", a.key(), b.key());
        }
        Similar::parse(&s).unwrap()
    }

    fn from(of: VerseRef, to: &[(VerseRef, f32)]) -> Vec<(VerseRef, VerseRef, f32)> {
        to.iter().map(|&(t, s)| (of, t, s)).collect()
    }

    /// The verses of a list, as references in `t`.
    fn refs(t: &Translation, rows: &[Row]) -> Vec<VerseRef> {
        rows.iter().map(|r| t.verse_view(r.verse).unwrap().reference()).collect()
    }

    fn tags(rows: &[Row]) -> Vec<Vec<&str>> {
        rows.iter().map(|r| r.tags.iter().map(String::as_str).collect()).collect()
    }

    fn src<'a>(s: &'a Similar, label: &'a str) -> Source<'a> {
        Source { similar: s, label }
    }

    #[test]
    fn labels_are_the_abbreviation_when_known_else_the_id_in_capitals() {
        assert_eq!(source_label("web", Some("WEB")), "WEB");
        assert_eq!(source_label("asv", None), "ASV");
        assert_eq!(source_label("asv", Some("")), "ASV");
        assert_eq!(orig_label(v(GEN, 1, 1)), "Hebrew");
        assert_eq!(orig_label(v(MATT, 1, 1)), "Greek");
    }

    #[test]
    fn one_source_gives_its_own_list_in_its_order() {
        let t = toy("t", "x");
        let a = similar(
            "web",
            &from(v(GEN, 1, 1), &[(v(GEN, 1, 5), 0.9), (v(GEN, 1, 2), 0.8), (v(GEN, 1, 6), 0.7)]),
        );
        let got = panel_list(&t, v(GEN, 1, 1), &[], &[src(&a, "WEB")], None);
        assert_eq!(refs(&t, &got), [v(GEN, 1, 5), v(GEN, 1, 2), v(GEN, 1, 6)]);
        let want: Vec<u32> = a.related(&t, v(GEN, 1, 1), &[]).iter().map(|r| r.verse).collect();
        assert_eq!(got.iter().map(|r| r.verse).collect::<Vec<_>>(), want);
        assert_eq!(tags(&got), [["WEB"], ["WEB"], ["WEB"]]);
        assert!(got.iter().all(|r| r.shared.is_empty()));
    }

    #[test]
    fn a_row_carries_only_the_tags_of_the_sources_that_ranked_it() {
        let t = toy("t", "x");
        let a = similar("web", &from(v(GEN, 1, 1), &[(v(GEN, 1, 2), 0.9), (v(GEN, 1, 5), 0.8)]));
        let b = similar("kr38", &from(v(GEN, 1, 1), &[(v(GEN, 1, 5), 0.9), (v(GEN, 1, 6), 0.8)]));
        let got = panel_list(&t, v(GEN, 1, 1), &[], &[src(&a, "WEB"), src(&b, "KR38")], None);
        let by: Vec<(VerseRef, Vec<&str>)> = refs(&t, &got).into_iter().zip(tags(&got)).collect();
        assert_eq!(
            by,
            [(v(GEN, 1, 5), vec!["WEB", "KR38"]), (v(GEN, 1, 2), vec!["WEB"]), (v(GEN, 1, 6), vec!["KR38"]),]
        );
    }

    #[test]
    fn equal_scores_follow_the_start_key() {
        let t = toy("t", "x");
        // Each is first in one list: equal scores; the earlier verse comes first, whatever the
        // order of the sources.
        let a = similar("web", &from(v(GEN, 1, 1), &[(v(GEN, 1, 6), 0.9)]));
        let b = similar("kr38", &from(v(GEN, 1, 1), &[(v(GEN, 1, 2), 0.9)]));
        for sources in [[src(&a, "WEB"), src(&b, "KR38")], [src(&b, "KR38"), src(&a, "WEB")]] {
            let got = panel_list(&t, v(GEN, 1, 1), &[], &sources, None);
            assert_eq!(refs(&t, &got), [v(GEN, 1, 2), v(GEN, 1, 6)]);
        }
    }

    #[test]
    fn no_duplicate_never_the_verse_itself_never_a_shown_reference() {
        let t = toy("t", "x");
        let own = t.find(v(GEN, 1, 3)).unwrap().index;
        let shown = [t.find(v(GEN, 1, 5)).unwrap().index];
        // From 1:3 (joined with 1:4): its own verse by either number, 1:5 (shown), 1:6 twice
        // (once by a joined row's other number), a verse the translation lacks (Gen 9:9).
        let rows = [
            (v(GEN, 1, 3), v(GEN, 1, 4), 0.99),
            (v(GEN, 1, 3), v(GEN, 1, 5), 0.95),
            (v(GEN, 1, 3), v(GEN, 9, 9), 0.94),
            (v(GEN, 1, 3), v(GEN, 1, 6), 0.9),
            (v(GEN, 1, 4), v(GEN, 1, 6), 0.8),
            (v(GEN, 1, 4), v(GEN, 1, 2), 0.7),
        ];
        let a = similar("web", &rows);
        let b = similar("kr38", &from(v(GEN, 1, 3), &[(v(GEN, 1, 6), 0.9), (v(GEN, 1, 3), 0.8)]));
        let got = panel_list(&t, v(GEN, 1, 3), &shown, &[src(&a, "WEB"), src(&b, "KR38")], None);
        let verses: Vec<u32> = got.iter().map(|r| r.verse).collect();
        assert_eq!(refs(&t, &got), [v(GEN, 1, 6), v(GEN, 1, 2)]);
        assert!(!verses.contains(&own) && !verses.contains(&shown[0]));
        let mut once = verses.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(once.len(), verses.len());
    }

    #[test]
    fn the_list_is_cut_to_the_top_twenty() {
        // 30 verses, all listed by one source.
        let mut b = TranslationBuilder::new(TranslationMeta { id: "t".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(GEN));
        b.begin_chapter(1);
        for n in 1..=40u32 {
            b.begin_verse(n, n);
            b.text("x");
        }
        let t = b.finish();
        let to: Vec<(VerseRef, f32)> =
            (2..=40u8).map(|n| (v(GEN, 1, n), 1.0 - f32::from(n) / 100.0)).collect();
        let a = similar("web", &from(v(GEN, 1, 1), &to));
        let got = panel_list(&t, v(GEN, 1, 1), &[], &[src(&a, "WEB")], None);
        assert_eq!(got.len(), TOP);
    }

    #[test]
    fn the_list_does_not_depend_on_the_display_language() {
        // Same numbering, different ids and texts: the same verses in the same order, with the
        // same tags; and a source of any ID is no more special than another (R10).
        let (a, b) = (toy("fin", "yksi"), toy("eng", "one"));
        let s = similar("web", &from(v(GEN, 1, 1), &[(v(GEN, 1, 6), 0.9), (v(GEN, 1, 3), 0.8)]));
        let k = similar("kr38", &from(v(GEN, 1, 1), &[(v(GEN, 1, 3), 0.9), (v(GEN, 2, 1), 0.8)]));
        let sources = [src(&s, "WEB"), src(&k, "KR38")];
        let (ra, rb) = (
            panel_list(&a, v(GEN, 1, 1), &[], &sources, None),
            panel_list(&b, v(GEN, 1, 1), &[], &sources, None),
        );
        assert_eq!(refs(&a, &ra), refs(&b, &rb));
        assert_eq!(tags(&ra), tags(&rb));
        assert_eq!(ra, rb);
    }

    /// Strong's rows for made-up words: `(verse, numbers)`, with the lexicon, padded to 100
    /// verses so the 5 % cap ignores a number in more than 5 of them. Lemmas are `L<number>`.
    fn strongs(verses: &[(VerseRef, &[&str])]) -> Strongs {
        let mut rows = String::new();
        let mut lex = String::new();
        let mut row = |v: VerseRef, i: usize, number: &str| {
            let name = if v.book == BookId(GEN) { "Gen" } else { "Mat" };
            let (chapter, verse) = (v.chapter, v.verse);
            let language = number.chars().next().unwrap();
            if language == 'H' {
                rows += &format!("{name}.{chapter}.{verse}#{:02}=L\tא\ta\tx\t{{{number}}}\tHNcmsa\n", i + 1);
            } else {
                rows +=
                    &format!("{name}.{chapter}.{verse}#{:02}=NKO\tx (x)\tx\t{number}=N\tx=x\tNA28\n", i + 1);
            }
        };
        for (v, numbers) in verses {
            for (i, number) in numbers.iter().enumerate() {
                row(*v, i, number);
            }
        }
        for i in 0..100 - verses.len() {
            row(v(GEN, 20 + (i / 10) as u8, 1 + (i % 10) as u8), 0, &format!("H{}", 6000 + i));
        }
        let mut numbers: Vec<&str> = verses.iter().flat_map(|(_, n)| n.iter().copied()).collect();
        numbers.sort_unstable();
        numbers.dedup();
        for n in numbers {
            lex += &format!("{n}\t{n} =\t{n}\tL{n}\tt\tG:V\tg\td\n");
        }
        let mut b = Builder::default();
        b.words(&rows);
        b.lexicon(&lex);
        b.finish()
    }

    #[test]
    fn orig_ranks_by_shared_words_and_never_crosses_the_testaments() {
        let t = toy("t", "x");
        // Genesis 1:1 shares H0100 with Genesis 1:2 and Genesis 2:1; Matthew 1:1 has G0100 and the
        // same-looking H0100 never; Matthew 1:2 shares G0100 with Matthew 1:1.
        let s = strongs(&[
            (v(GEN, 1, 1), &["H0100"]),
            (v(GEN, 1, 2), &["H0100"]),
            (v(GEN, 2, 1), &["H0100"]),
            (v(MATT, 1, 1), &["G0100"]),
            (v(MATT, 1, 2), &["G0100"]),
        ]);
        let index = OrigIndex::new(&s);
        let o = Original { strongs: &s, index: &index };
        let ot = panel_list(&t, v(GEN, 1, 1), &[], &[], Some(o));
        assert_eq!(refs(&t, &ot), [v(GEN, 1, 2), v(GEN, 2, 1)]);
        assert_eq!(tags(&ot), [["Hebrew"], ["Hebrew"]]);
        let nt = panel_list(&t, v(MATT, 1, 1), &[], &[], Some(o));
        assert_eq!(refs(&t, &nt), [v(MATT, 1, 2)]);
        assert_eq!(tags(&nt), [["Greek"]]);
        // Even a source that lists across the testaments keeps them apart in `orig` itself.
        assert!(ot.iter().all(|r| t.verse_view(r.verse).unwrap().reference().book == BookId(GEN)));
    }

    #[test]
    fn orig_rows_carry_up_to_three_shared_lemmas_rarest_first() {
        let t = toy("t", "x");
        // 1:1 and 1:2 share four numbers: H0100 in 3 verses (rarest), H0200 in 4, H0300 in 5,
        // H0400 in 5 (ties by number); the cap (5 %) keeps all of them.
        let s = strongs(&[
            (v(GEN, 1, 1), &["H0400", "H0300", "H0200", "H0100"]),
            (v(GEN, 1, 2), &["H0100", "H0200", "H0300", "H0400"]),
            (v(GEN, 2, 1), &["H0100", "H0200", "H0300", "H0400"]),
            (v(GEN, 1, 5), &["H0200", "H0300", "H0400"]),
            (v(GEN, 1, 6), &["H0300", "H0400"]),
        ]);
        let index = OrigIndex::new(&s);
        let got = panel_list(&t, v(GEN, 1, 1), &[], &[], Some(Original { strongs: &s, index: &index }));
        let row = got.iter().find(|r| t.verse_view(r.verse).unwrap().reference() == v(GEN, 1, 2)).unwrap();
        assert_eq!(row.shared, ["LH0100", "LH0200", "LH0300"]);
        assert_eq!(row.shared_translit, ["t", "t", "t"]);
    }

    #[test]
    fn a_row_ranked_by_orig_and_a_model_has_both_tags_and_shared_words() {
        let t = toy("t", "x");
        let s =
            strongs(&[(v(GEN, 1, 1), &["H0100"]), (v(GEN, 1, 2), &["H0100"]), (v(GEN, 2, 1), &["H0100"])]);
        let index = OrigIndex::new(&s);
        let a = similar("web", &from(v(GEN, 1, 1), &[(v(GEN, 2, 1), 0.9), (v(GEN, 1, 6), 0.8)]));
        let got = panel_list(
            &t,
            v(GEN, 1, 1),
            &[],
            &[src(&a, "WEB")],
            Some(Original { strongs: &s, index: &index }),
        );
        let by: Vec<(VerseRef, Vec<&str>, usize)> = refs(&t, &got)
            .into_iter()
            .zip(tags(&got))
            .zip(&got)
            .map(|((r, tg), row)| (r, tg, row.shared.len()))
            .collect();
        assert_eq!(
            by,
            [
                (v(GEN, 2, 1), vec!["WEB", "Hebrew"], 1),
                // Both second in their list: tied, so the earlier verse first.
                (v(GEN, 1, 2), vec!["Hebrew"], 1),
                (v(GEN, 1, 6), vec!["WEB"], 0),
            ]
        );
    }

    #[test]
    fn orig_leaves_out_the_verse_itself_and_the_shown_references_too() {
        let t = toy("t", "x");
        let s =
            strongs(&[(v(GEN, 1, 1), &["H0100"]), (v(GEN, 1, 2), &["H0100"]), (v(GEN, 2, 1), &["H0100"])]);
        let index = OrigIndex::new(&s);
        let o = Original { strongs: &s, index: &index };
        let shown = [t.find(v(GEN, 1, 2)).unwrap().index];
        let got = panel_list(&t, v(GEN, 1, 1), &shown, &[], Some(o));
        assert_eq!(refs(&t, &got), [v(GEN, 2, 1)]);
    }
}

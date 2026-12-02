//! "Similar" verses: for each verse, its nearest verses by meaning, computed once offline with a
//! sentence model (`scripts/similar-verses.py`) on one translation's text. References are in KJV
//! numbering like the grid, so the list shows in every translation; a translation's verse is the
//! one covering the number, and a verse it lacks is skipped. The model is not needed to read it.

#[cfg(not(target_arch = "wasm32"))]
use anyhow::Context as _;
use anyhow::{Result, bail, ensure};

use crate::books::VerseRef;
use crate::model::Translation;
use crate::xrefs::{Xref, resolve};

/// One neighbour: `to` is close to `from` by `score` (cosine similarity, higher is closer).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pair {
    pub from: VerseRef,
    pub to: VerseRef,
    pub score: f32,
}

/// A similar verse as a translation has it: the pair and the index of its verse there.
#[derive(Debug, Clone, PartialEq)]
pub struct SimilarVerse {
    pub pair: Pair,
    pub verse: u32,
}

/// Every pair, sorted by the verse it is from, with the model and the text it was computed on.
#[derive(Debug, Default)]
pub struct Similar {
    pub model: String,
    pub translation: String,
    rows: Vec<Pair>,
}

const MAGIC: &[u8; 8] = b"SIMILAR\x01";

/// The verses a list ranks per source, and the rows a fused list keeps (spec §7).
pub const TOP: usize = 20;
/// The rank offset of reciprocal rank fusion: a row at rank `r` scores `1 / (RRF_K + r)`.
pub const RRF_K: f64 = 60.0;

/// The resolution step of [`Similar::related`], for any pair list (spec §8): each pair's `to` as
/// the verse of `t` that covers it, in the order given, each verse once, leaving out `v`'s own
/// verse, verses `t` lacks and the verse indices in `shown`.
/// A verse of a fused list: its index in the display translation, its rank-fusion score and the
/// sources that ranked it, in the order the lists were given.
#[derive(Debug, Clone, PartialEq)]
pub struct Fused {
    pub verse: u32,
    pub score: f64,
    pub sources: Vec<String>,
}

/// Reciprocal rank fusion (spec §7–§8): each list's first `top` rows ranked 1.., a verse scoring
/// `1 / (RRF_K + rank)` per list that ranks it. Rows are keyed by the resolved verse index, so two
/// targets one verse of `t` covers are one row, tagged with every source that ranked it. The
/// `top` highest scores are kept, ties by the verse's start key (R6).
pub fn fuse(t: &Translation, lists: &[(&str, &[SimilarVerse])], top: usize) -> Vec<Fused> {
    let mut out: Vec<Fused> = Vec::new();
    let mut at: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for &(source, rows) in lists {
        for (rank, row) in rows.iter().take(top).enumerate() {
            let i = *at.entry(row.verse).or_insert_with(|| {
                out.push(Fused { verse: row.verse, score: 0.0, sources: Vec::new() });
                out.len() - 1
            });
            let f = &mut out[i];
            // A list ranks a verse once, at its best rank.
            if f.sources.last().is_none_or(|s| s != source) {
                f.score += 1.0 / (RRF_K + (rank + 1) as f64);
                f.sources.push(source.to_string());
            }
        }
    }
    let start = |verse: u32| t.verse_view(verse).map_or(u32::MAX, |view| view.reference().key());
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| start(a.verse).cmp(&start(b.verse))));
    out.truncate(top);
    out
}

pub fn resolve_pairs(t: &Translation, v: VerseRef, shown: &[u32], pairs: Vec<Pair>) -> Vec<SimilarVerse> {
    let mut seen: std::collections::HashSet<u32> = shown.iter().copied().collect();
    seen.extend(t.find(v).map(|o| o.index));
    let mut out = Vec::new();
    for pair in pairs {
        let x = Xref { from: pair.from, to: pair.to, to_end: pair.to, votes: 0 };
        if let Some(&verse) = resolve(t, &x).first()
            && seen.insert(verse)
        {
            out.push(SimilarVerse { pair, verse });
        }
    }
    out
}

impl Similar {
    /// Parses the tool's TSV: `# model: <name>` and `# translation: <id>` lines, then
    /// `from_key<TAB>to_key<TAB>score` rows ([`VerseRef::key`]).
    pub fn parse(text: &str) -> Result<Self> {
        let mut s = Self::default();
        for (n, line) in text.lines().enumerate() {
            if let Some(h) = line.strip_prefix('#') {
                if let Some((k, v)) = h.split_once(':') {
                    match k.trim() {
                        "model" => s.model = v.trim().to_string(),
                        "translation" => s.translation = v.trim().to_string(),
                        _ => {}
                    }
                }
                continue;
            }
            if line.trim().is_empty() {
                continue;
            }
            let row = || -> Option<Pair> {
                let mut cols = line.split('\t');
                let from = VerseRef::from_key(cols.next()?.trim().parse().ok()?)?;
                let to = VerseRef::from_key(cols.next()?.trim().parse().ok()?)?;
                let score = cols.next()?.trim().parse().ok()?;
                Some(Pair { from, to, score })
            };
            let Some(p) = row() else { bail!("line {}: not `from<TAB>to<TAB>score`", n + 1) };
            s.rows.push(p);
        }
        ensure!(!s.model.is_empty() && !s.translation.is_empty(), "no `# model:` or `# translation:` line");
        ensure!(!s.rows.is_empty(), "no similar verses");
        s.rows.sort_by_key(|p| p.from.key());
        Ok(s)
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The neighbours of a verse, closest first.
    pub fn from_verse(&self, v: VerseRef) -> Vec<Pair> {
        let start = self.rows.partition_point(|p| p.from.key() < v.key());
        let mut out: Vec<Pair> = self.rows[start..].iter().take_while(|p| p.from == v).copied().collect();
        out.sort_by(|a, b| b.score.total_cmp(&a.score));
        out
    }

    /// The verses similar to `v` in `t`, closest first, each once: from every number the verse
    /// covers there, leaving out `v`'s own verse, verses `t` lacks, and the verse indices in
    /// `shown` (those already listed, e.g. as cross-references).
    pub fn related(&self, t: &Translation, v: VerseRef, shown: &[u32]) -> Vec<SimilarVerse> {
        let own = t.find(v);
        let numbers = own.map_or(v.verse..=v.verse, |view| view.number..=view.number_end);
        let mut pairs: Vec<Pair> =
            numbers.flat_map(|n| self.from_verse(VerseRef::new(v.book, v.chapter, n))).collect();
        pairs.sort_by(|a, b| b.score.total_cmp(&a.score));
        resolve_pairs(t, v, shown, pairs)
    }

    /// A compact binary form (zstd): the magic, the model and translation (length-prefixed),
    /// the count, then from/to keys and the score's bits.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut raw = Vec::with_capacity(32 + self.rows.len() * 12);
        raw.extend_from_slice(MAGIC);
        for s in [&self.model, &self.translation] {
            raw.extend_from_slice(&(s.len() as u32).to_le_bytes());
            raw.extend_from_slice(s.as_bytes());
        }
        raw.extend_from_slice(&(self.rows.len() as u32).to_le_bytes());
        for p in &self.rows {
            for n in [p.from.key(), p.to.key(), p.score.to_bits()] {
                raw.extend_from_slice(&n.to_le_bytes());
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let out = zstd::bulk::compress(&raw, 9).context("zstd compression")?;
        #[cfg(target_arch = "wasm32")]
        let out = ruzstd::encoding::compress_to_vec(&raw[..], ruzstd::encoding::CompressionLevel::Fastest);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        use std::io::Read;
        let mut raw = Vec::new();
        #[cfg(not(target_arch = "wasm32"))]
        zstd::stream::read::Decoder::with_buffer(bytes)?.read_to_end(&mut raw)?;
        #[cfg(target_arch = "wasm32")]
        ruzstd::decoding::StreamingDecoder::new(bytes)
            .map_err(|e| anyhow::anyhow!("zstd: {e}"))?
            .read_to_end(&mut raw)?;
        ensure!(raw.len() >= 8 && &raw[..8] == MAGIC, "not a similar-verses file");
        let corrupt = || anyhow::anyhow!("corrupt similar-verses file");
        let word = |i: usize| -> Result<u32> {
            Ok(u32::from_le_bytes(raw.get(i..i + 4).ok_or_else(corrupt)?.try_into()?))
        };
        let mut at = 8;
        let mut string = || -> Result<String> {
            let n = word(at)? as usize;
            let s = raw.get(at + 4..at + 4 + n).ok_or_else(corrupt)?;
            at += 4 + n;
            Ok(String::from_utf8(s.to_vec())?)
        };
        let (model, translation) = (string()?, string()?);
        let n = word(at)? as usize;
        at += 4;
        ensure!(raw.len() == at + n * 12, "corrupt similar-verses file");
        let verse = |i: usize| -> Result<VerseRef> { VerseRef::from_key(word(i)?).ok_or_else(corrupt) };
        let mut rows = Vec::with_capacity(n);
        for k in 0..n {
            let i = at + k * 12;
            rows.push(Pair { from: verse(i)?, to: verse(i + 4)?, score: f32::from_bits(word(i + 8)?) });
        }
        Ok(Self { model, translation, rows })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::BookId;
    use crate::model::{TranslationBuilder, TranslationMeta};

    fn v(book: u8, chapter: u8, verse: u8) -> VerseRef {
        VerseRef::new(BookId(book), chapter, verse)
    }

    fn tsv(rows: &[(VerseRef, VerseRef, f32)]) -> String {
        let mut s = "# model: TurkuNLP/sbert-cased-finnish-paraphrase\n# translation: kjv\n".to_string();
        for (a, b, score) in rows {
            s += &format!("{}\t{}\t{score}\n", a.key(), b.key());
        }
        s
    }

    // Public-domain text: the King James Version. 1 John 4:9-10 are one verse here, as an
    // import can have them; John 3:17 is missing.
    fn kjv() -> Translation {
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "kjv".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(42));
        b.begin_chapter(3);
        b.begin_verse(16, 16);
        b.text("For God so loved the world, that he gave his only begotten Son, that whosoever believeth in him should not perish, but have everlasting life.");
        b.begin_book(BookId(44));
        b.begin_chapter(5);
        b.begin_verse(8, 8);
        b.text(
            "But God commendeth his love toward us, in that, while we were yet sinners, Christ died for us.",
        );
        b.begin_book(BookId(61));
        b.begin_chapter(4);
        b.begin_verse(9, 10);
        b.text("In this was manifested the love of God toward us, because that God sent his only begotten Son into the world, that we might live through him. Herein is love, not that we loved God, but that he loved us, and sent his Son to be the propitiation for our sins.");
        b.finish()
    }

    #[test]
    fn round_trips_with_the_model_and_translation() {
        let s = Similar::parse(&tsv(&[(v(42, 3, 16), v(61, 4, 9), 0.81), (v(42, 3, 16), v(44, 5, 8), 0.74)]))
            .unwrap();
        let back = Similar::decode(&s.encode().unwrap()).unwrap();
        assert_eq!(back.model, "TurkuNLP/sbert-cased-finnish-paraphrase");
        assert_eq!(back.translation, "kjv");
        assert_eq!(back.from_verse(v(42, 3, 16)), s.from_verse(v(42, 3, 16)));
        assert_eq!(back.from_verse(v(42, 3, 16))[0].to, v(61, 4, 9));
    }

    #[test]
    fn a_file_without_the_model_is_refused() {
        assert!(Similar::parse(&format!("{}\t{}\t0.5\n", v(42, 3, 16).key(), v(44, 5, 8).key())).is_err());
    }

    #[test]
    fn verses_already_shown_are_left_out() {
        let t = kjv();
        let s = Similar::parse(&tsv(&[(v(42, 3, 16), v(44, 5, 8), 0.9), (v(42, 3, 16), v(61, 4, 9), 0.8)]))
            .unwrap();
        let rom = t.find(v(44, 5, 8)).unwrap().index;
        let got: Vec<VerseRef> = s.related(&t, v(42, 3, 16), &[rom]).iter().map(|r| r.pair.to).collect();
        assert_eq!(got, vec![v(61, 4, 9)]);
    }

    #[test]
    fn a_pair_list_resolves_like_related() {
        let t = kjv();
        let s = Similar::parse(&tsv(&[
            (v(42, 3, 16), v(61, 4, 10), 0.9),
            (v(42, 3, 16), v(44, 5, 8), 0.85),
            (v(42, 3, 16), v(61, 4, 9), 0.8),
            (v(42, 3, 16), v(42, 3, 17), 0.7),
            (v(42, 3, 16), v(42, 3, 16), 0.6),
        ]))
        .unwrap();
        for shown in [vec![], vec![t.find(v(44, 5, 8)).unwrap().index]] {
            let got = resolve_pairs(&t, v(42, 3, 16), &shown, s.from_verse(v(42, 3, 16)));
            assert_eq!(got, s.related(&t, v(42, 3, 16), &shown));
        }
        let rom = t.find(v(44, 5, 8)).unwrap().index;
        let got: Vec<u32> = resolve_pairs(&t, v(42, 3, 16), &[rom], s.from_verse(v(42, 3, 16)))
            .iter()
            .map(|r| r.verse)
            .collect();
        assert_eq!(got, vec![t.find(v(61, 4, 9)).unwrap().index]);
    }

    #[test]
    fn resolves_to_the_covering_verse_once_and_skips_the_missing_and_itself() {
        let t = kjv();
        let s = Similar::parse(&tsv(&[
            (v(42, 3, 16), v(61, 4, 10), 0.9),
            (v(42, 3, 16), v(61, 4, 9), 0.8),
            (v(42, 3, 16), v(42, 3, 17), 0.7),
            (v(42, 3, 16), v(42, 3, 16), 0.6),
        ]))
        .unwrap();
        let got: Vec<(VerseRef, u32)> =
            s.related(&t, v(42, 3, 16), &[]).iter().map(|r| (r.pair.to, r.verse)).collect();
        assert_eq!(got, vec![(v(61, 4, 10), t.find(v(61, 4, 9)).unwrap().index)]);
    }

    // Made-up verses (no real text): Genesis 1:1-6, with 1:3-4 joined as an import can have them.
    fn grid() -> Translation {
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "toy".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(0));
        b.begin_chapter(1);
        for (n, end) in [(1, 1), (2, 2), (3, 4), (5, 5), (6, 6)] {
            b.begin_verse(n, end);
            b.text("x");
        }
        b.finish()
    }

    /// A source's resolved list: rows pointing at Genesis 1 verses, in rank order.
    fn list(t: &Translation, verses: &[u8]) -> Vec<SimilarVerse> {
        let from = v(0, 31, 1);
        let rows = verses.iter().map(|&n| {
            let to = v(0, 1, n);
            SimilarVerse { pair: Pair { from, to, score: 0.5 }, verse: t.find(to).unwrap().index }
        });
        rows.collect()
    }

    fn fused(t: &Translation, got: &[Fused]) -> Vec<(VerseRef, Vec<String>)> {
        got.iter().map(|f| (t.verse_view(f.verse).unwrap().reference(), f.sources.clone())).collect()
    }

    fn tags(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn one_list_fuses_to_its_own_order() {
        let t = grid();
        let a = list(&t, &[5, 2, 6]);
        let got = fuse(&t, &[("web", &a)], TOP);
        let a_ = tags(&["web"]);
        assert_eq!(fused(&t, &got), [(v(0, 1, 5), a_.clone()), (v(0, 1, 2), a_.clone()), (v(0, 1, 6), a_)]);
        let scores: Vec<f64> = got.iter().map(|f| f.score).collect();
        assert_eq!(scores, [1.0 / 61.0, 1.0 / 62.0, 1.0 / 63.0]);
    }

    #[test]
    fn a_verse_in_two_lists_carries_both_tags_and_outranks_one_list_verses() {
        let t = grid();
        let (a, b) = (list(&t, &[1, 6]), list(&t, &[6, 2]));
        let got = fuse(&t, &[("web", &a), ("orig", &b)], TOP);
        assert_eq!(
            fused(&t, &got),
            [
                (v(0, 1, 6), tags(&["web", "orig"])),
                (v(0, 1, 1), tags(&["web"])),
                (v(0, 1, 2), tags(&["orig"]))
            ]
        );
        assert_eq!(got[0].score, 1.0 / 62.0 + 1.0 / 61.0);
    }

    #[test]
    fn rows_of_one_verse_fuse_and_equal_scores_follow_the_start_key() {
        let t = grid();
        // 1:4 and 1:3 are one verse here; 1:5 and 1:2 tie at rank 1 and 2.
        let (a, b) = (list(&t, &[5, 4]), list(&t, &[2, 3]));
        let got = fuse(&t, &[("web", &a), ("kr38", &b)], TOP);
        assert_eq!(
            fused(&t, &got),
            [
                (v(0, 1, 3), tags(&["web", "kr38"])),
                (v(0, 1, 2), tags(&["kr38"])),
                (v(0, 1, 5), tags(&["web"])),
            ]
        );
    }

    #[test]
    fn only_each_lists_top_rows_rank_and_tag() {
        let t = grid();
        let (a, b) = (list(&t, &[1, 2, 6]), list(&t, &[6]));
        let got = fuse(&t, &[("web", &a), ("orig", &b)], 2);
        // 1:6 is third in `web`, so only `orig` ranks it; the fused list keeps the top 2.
        assert_eq!(fused(&t, &got), [(v(0, 1, 1), tags(&["web"])), (v(0, 1, 6), tags(&["orig"]))]);
        assert_eq!(got[1].score, 1.0 / 61.0);
    }
}

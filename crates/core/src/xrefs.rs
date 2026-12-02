//! Cross-references from OpenBible.info (`cross_references.txt`, CC BY): which verses relate to a
//! verse, by votes. Every reference is in KJV numbering, like the canonical grid; a translation's
//! verses are found by the verse that covers the number (merged verses), and those it lacks are
//! skipped. The desktop app bundles the data and prefers the reader's own import in the data
//! folder.

use anyhow::{Context, Result, ensure};

use crate::books::{BookId, ChapterIdx, VerseRef};
use crate::model::Translation;

/// One cross-reference: from a verse to a verse or a range (`to == to_end` for one verse).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Xref {
    pub from: VerseRef,
    pub to: VerseRef,
    pub to_end: VerseRef,
    pub votes: i32,
}

/// A related verse as a translation has it: the cross-reference and the indices of its verses
/// there (the first is where a click goes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Related {
    pub xref: Xref,
    pub verses: Vec<u32>,
}

/// Every cross-reference, sorted by the verse it is from.
#[derive(Debug, Default)]
pub struct Xrefs {
    rows: Vec<Xref>,
}

const MAGIC: &[u8; 8] = b"XREFS\x00\x00\x01";

/// `Gen.1.1` (OSIS book, chapter, verse); `None` for a book or chapter off the grid.
fn parse_ref(s: &str) -> Option<VerseRef> {
    let mut parts = s.trim().split('.');
    let book = BookId::from_osis(parts.next()?)?;
    let chapter: u8 = parts.next()?.parse().ok()?;
    let verse: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || verse == 0 {
        return None;
    }
    ChapterIdx::new(book, chapter)?;
    Some(VerseRef::new(book, chapter, verse))
}

impl Xrefs {
    /// Parses `cross_references.txt`: a header row, then `From Verse`, `To Verse` (a verse or
    /// `A-B`), `Votes`, tab-separated. Rows that don't parse (an unknown book) are skipped.
    pub fn parse(text: &str) -> Self {
        let mut rows = Vec::new();
        for line in text.lines() {
            let mut cols = line.split('\t');
            let (Some(from), Some(to), Some(votes)) = (cols.next(), cols.next(), cols.next()) else {
                continue;
            };
            let Some(from) = parse_ref(from) else { continue };
            let Ok(votes) = votes.trim().parse::<i32>() else { continue };
            let (a, b) = to.split_once('-').unwrap_or((to, to));
            let (Some(to), Some(to_end)) = (parse_ref(a), parse_ref(b)) else { continue };
            rows.push(Xref { from, to, to_end, votes });
        }
        rows.sort_by_key(|x| x.from.key());
        Self { rows }
    }

    /// Parses `cross_references.txt` out of OpenBible.info's zip.
    #[cfg(feature = "import")]
    pub fn from_zip(bytes: &[u8]) -> Result<Self> {
        use std::io::Read;
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("reading zip archive")?;
        let mut file =
            archive.by_name("cross_references.txt").context("no cross_references.txt in the zip")?;
        let mut text = String::new();
        file.read_to_string(&mut text).context("cross_references.txt")?;
        let x = Self::parse(&text);
        ensure!(!x.rows.is_empty(), "no cross-references in cross_references.txt");
        Ok(x)
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The cross-references from a verse with no negative votes, most votes first.
    pub fn from_verse(&self, v: VerseRef) -> Vec<Xref> {
        let start = self.rows.partition_point(|x| x.from.key() < v.key());
        let mut out: Vec<Xref> =
            self.rows[start..].iter().take_while(|x| x.from == v).filter(|x| x.votes >= 0).copied().collect();
        out.sort_by_key(|x| std::cmp::Reverse(x.votes));
        out
    }

    /// The verses related to `v` in `t`: from every number the verse covers there, most votes
    /// first, each verse once; a reference none of whose verses `t` has is left out.
    pub fn related(&self, t: &Translation, v: VerseRef) -> Vec<Related> {
        let numbers = t.find(v).map_or(v.verse..=v.verse, |view| view.number..=view.number_end);
        let mut xrefs: Vec<Xref> =
            numbers.flat_map(|n| self.from_verse(VerseRef::new(v.book, v.chapter, n))).collect();
        xrefs.sort_by_key(|x| std::cmp::Reverse(x.votes));
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for xref in xrefs {
            let verses = resolve(t, &xref);
            if let Some(&first) = verses.first()
                && seen.insert(first)
            {
                out.push(Related { xref, verses });
            }
        }
        out
    }

    /// A compact binary form (zstd): the magic, the count, then from/to/to_end keys and votes.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut raw = Vec::with_capacity(12 + self.rows.len() * 16);
        raw.extend_from_slice(MAGIC);
        raw.extend_from_slice(&(self.rows.len() as u32).to_le_bytes());
        for x in &self.rows {
            for n in [x.from.key(), x.to.key(), x.to_end.key(), x.votes as u32] {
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
        ensure!(raw.len() >= 12 && &raw[..8] == MAGIC, "not a cross-reference file");
        let n = u32::from_le_bytes(raw[8..12].try_into()?) as usize;
        ensure!(raw.len() == 12 + n * 16, "corrupt cross-reference file");
        let word = |i: usize| u32::from_le_bytes(raw[i..i + 4].try_into().expect("4 bytes"));
        let verse = |i: usize| VerseRef::from_key(word(i)).context("corrupt cross-reference file");
        let mut rows = Vec::with_capacity(n);
        for k in 0..n {
            let at = 12 + k * 16;
            rows.push(Xref {
                from: verse(at)?,
                to: verse(at + 4)?,
                to_end: verse(at + 8)?,
                votes: word(at + 12) as i32,
            });
        }
        Ok(Self { rows })
    }
}

/// The indices of `t`'s verses that a cross-reference's verse or range covers, in order.
pub fn resolve(t: &Translation, x: &Xref) -> Vec<u32> {
    let (start, end) = (x.to, x.to_end.max(x.to));
    let (first, last) = (start.chapter_idx(), end.chapter_idx());
    let mut out = Vec::new();
    for c in first.0..=last.0 {
        let c = ChapterIdx(c);
        let low = if c == first { start.verse } else { 0 };
        let high = if c == last { end.verse } else { u8::MAX };
        out.extend(t.verses_in(c).filter(|v| v.number_end >= low && v.number <= high).map(|v| v.index));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TranslationBuilder, TranslationMeta};

    const HEADER: &str = "From Verse\tTo Verse\tVotes\t#www.openbible.info CC-BY 2026-11-29\n";

    fn v(book: u8, chapter: u8, verse: u8) -> VerseRef {
        VerseRef::new(BookId(book), chapter, verse)
    }

    #[test]
    fn parses_a_single_verse() {
        let x = Xrefs::parse(&format!("{HEADER}Gen.1.1\tHeb.11.3\t1072\n"));
        assert_eq!(
            x.from_verse(v(0, 1, 1)),
            vec![Xref { from: v(0, 1, 1), to: v(57, 11, 3), to_end: v(57, 11, 3), votes: 1072 }]
        );
    }

    #[test]
    fn a_range_keeps_both_ends() {
        let x = Xrefs::parse(&format!("{HEADER}Gen.1.1\tRom.1.19-Rom.1.20\t473\n"));
        let r = x.from_verse(v(0, 1, 1));
        assert_eq!((r[0].to, r[0].to_end), (v(44, 1, 19), v(44, 1, 20)));
    }

    #[test]
    fn negative_votes_are_hidden_and_the_most_voted_come_first() {
        let x = Xrefs::parse(&format!(
            "{HEADER}Gen.1.1\tJob.38.4\t5\nGen.1.1\tPs.33.6\t-2\nGen.1.1\tJohn.1.1\t300\n"
        ));
        let to: Vec<VerseRef> = x.from_verse(v(0, 1, 1)).iter().map(|x| x.to).collect();
        assert_eq!(to, vec![v(42, 1, 1), v(17, 38, 4)]);
    }

    #[test]
    fn an_unknown_book_is_skipped() {
        let x = Xrefs::parse(&format!(
            "{HEADER}Gen.1.1\tSir.1.1\t9\nTob.1.1\tGen.1.1\t9\nGen.1.1\tJohn.1.1\t3\n"
        ));
        assert_eq!(x.len(), 1);
    }

    // Public-domain text: the King James Version. Romans 1:20 is missing and Romans 1:21-22 are
    // one verse here, as an import can have them.
    fn kjv() -> Translation {
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "kjv".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(0));
        b.begin_chapter(1);
        b.begin_verse(1, 1);
        b.text("In the beginning God created the heaven and the earth.");
        b.begin_book(BookId(44));
        b.begin_chapter(1);
        b.begin_verse(19, 19);
        b.text(
            "Because that which may be known of God is manifest in them; for God hath shewed it unto them.",
        );
        b.begin_verse(21, 22);
        b.text("Because that, when they knew God, they glorified him not as God, neither were thankful; Professing themselves to be wise, they became fools,");
        b.finish()
    }

    #[test]
    fn a_range_resolves_to_the_verses_the_translation_has() {
        let t = kjv();
        let x = Xrefs::parse(&format!(
            "{HEADER}Gen.1.1\tRom.1.22-Rom.1.23\t9\nGen.1.1\tRom.1.20-Rom.1.21\t8\nGen.1.1\tRom.2.1-Rom.2.3\t7\nGen.1.1\tRom.1.19-Rom.1.20\t6\n"
        ));
        let at = |n: u8| t.find(v(44, 1, n)).unwrap().index;
        let got: Vec<(VerseRef, Vec<u32>)> =
            x.related(&t, v(0, 1, 1)).into_iter().map(|r| (r.xref.to, r.verses)).collect();
        // 1:22-23 has only the merged 21-22, which 1:20-21 repeats; Romans 2 has none of its
        // verses; 1:19-20 has 1:19.
        assert_eq!(got, vec![(v(44, 1, 22), vec![at(21)]), (v(44, 1, 19), vec![at(19)])]);
    }
}

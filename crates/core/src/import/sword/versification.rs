//! SWORD versifications: how a module's index is laid out, and where each of its verses belongs
//! on the KJV grid the app uses.
//!
//! KJV and NRSV verse counts are those of SWORD's `canon.h` and `canon_nrsv.h`. German ones are
//! counted from the public-domain Luther 1912 (Num 25 and 1 Chr 12 from the Westminster Leningrad
//! Codex) and agree with SWORD's German versification. SWORD ships no German-to-KJV mapping; the
//! one here follows the Hebrew/German chapter breaks.

use anyhow::Result;

use crate::books::{BookId, ChapterIdx};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Versification {
    Kjv,
    Nrsv,
    German,
}

/// A chapter a module numbers its own way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fold {
    /// The chapter's verses carry the KJV's numbers.
    AsKjv(u8),
    /// The chapter's first two verses carry the KJV's numbers.
    Carried(u8),
}

/// Where a module's verse goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// A KJV chapter and verse of the same book. Several verses may share one.
    Verse(u8, u8),
    /// A psalm's superscription that the module numbers as a verse; it heads verse 1.
    PsalmTitle,
}

impl Versification {
    pub fn from_name(name: &str) -> Option<Self> {
        // KJVA and NRSVA add the Apocrypha after Malachi, which doesn't move any canonical entry.
        match name.to_ascii_uppercase().as_str() {
            "KJV" | "KJVA" => Some(Self::Kjv),
            "NRSV" | "NRSVA" => Some(Self::Nrsv),
            "GERMAN" => Some(Self::German),
            _ => None,
        }
    }

    pub fn chapters(self, book: BookId) -> u8 {
        match (self, book.0) {
            (Self::German, JOEL) => 4,
            (Self::German, MALACHI) => 3,
            _ => book.chapters(),
        }
    }

    /// Verses in a chapter, numbered as the module numbers them.
    pub fn verses(self, book: BookId, chapter: u8) -> u8 {
        let kjv = || ChapterIdx::new(book, chapter).map_or(0, ChapterIdx::kjv_verses);
        match self {
            Self::Kjv => kjv(),
            // 3 John 1 and Revelation 12 each have one more verse than in the KJV.
            Self::Nrsv => match (book.0, chapter) {
                (THIRD_JOHN, 1) => 15,
                (REVELATION, 12) => 18,
                _ => kjv(),
            },
            Self::German => GERMAN_VERSES
                .iter()
                .find(|&&(b, c, _)| (b, c) == (book.0, chapter))
                .map_or_else(kjv, |&(_, _, n)| n),
        }
    }

    /// Where a module departs from its own versification. Some German modules (CrossWire's
    /// Finnish 1992 for one) leave the extra verse of a chapter empty, having folded its text into
    /// the verses around the chapter break. `is_empty` looks up a verse of `book`.
    pub fn folds(self, book: BookId, mut is_empty: impl FnMut(u8, u8) -> Result<bool>) -> Result<Vec<Fold>> {
        let mut folds = Vec::new();
        if self != Self::German || book == BookId::PSALMS {
            return Ok(folds);
        }
        for m in GERMAN_MOVES.iter().filter(|m| m.book == book.0 && m.first == m.last) {
            // A single verse that German numbering carries across a chapter break.
            let (from, to) = (m.chapter, m.to.0);
            let (extra, fold) = if to + 1 == from && m.first == 1 {
                (from, Fold::AsKjv(from))
            } else if from + 1 == to && m.first == self.verses(book, from) {
                (from, Fold::Carried(to))
            } else {
                continue;
            };
            let last = self.verses(book, extra);
            // A chapter the module doesn't have at all says nothing about its numbering.
            if is_empty(extra, last)? && !is_empty(extra, last - 1)? {
                folds.push(fold);
            }
        }
        Ok(folds)
    }

    /// Whether German numbering carries a verse from another chapter into this KJV verse.
    pub fn is_moved_into(self, book: BookId, chapter: u8, verse: u8) -> bool {
        self == Self::German
            && GERMAN_MOVES.iter().any(|m| {
                m.book == book.0
                    && m.to.0 == chapter
                    && (m.to.1..=m.to.1 + (m.last - m.first)).contains(&verse)
            })
    }

    pub fn place(self, book: BookId, chapter: u8, verse: u8, folds: &[Fold]) -> Place {
        let same = Place::Verse(chapter, verse);
        for &fold in folds {
            match fold {
                Fold::AsKjv(c) if c == chapter => {
                    let last = ChapterIdx::new(book, c).map_or(verse, ChapterIdx::kjv_verses);
                    return Place::Verse(c, verse.min(last));
                }
                // Verse 1 holds what German puts at the end of the chapter before, and verse 2
                // holds its own verse 1 as well.
                Fold::Carried(c) if c == chapter && verse <= 2 => return same,
                _ => {}
            }
        }
        if self != Self::German {
            return same;
        }
        if book == BookId::PSALMS {
            // In Psalm 13 the superscription is verse 1 and the KJV's last two verses are one.
            if chapter == 13 {
                return match verse {
                    1 => Place::PsalmTitle,
                    v => Place::Verse(13, v - 1),
                };
            }
            // Elsewhere a longer chapter means the superscription took one or two numbers.
            let kjv = ChapterIdx::new(book, chapter).map_or(0, ChapterIdx::kjv_verses);
            let title = self.verses(book, chapter).saturating_sub(kjv);
            return if verse <= title { Place::PsalmTitle } else { Place::Verse(chapter, verse - title) };
        }
        GERMAN_MOVES
            .iter()
            .find(|m| m.book == book.0 && m.chapter == chapter && (m.first..=m.last).contains(&verse))
            .map_or(same, |m| Place::Verse(m.to.0, m.to.1 + (verse - m.first)))
    }
}

/// Where a particular CrossWire module departs from the versification it declares.
pub(super) fn module_place(module: &str, book: BookId, chapter: u8, verse: u8) -> Option<Place> {
    match (module, book.0, chapter, verse) {
        // Finnish 1933/38 is NRSV-numbered, but its Psalm 13 is numbered the German way.
        ("FinPR", PSALMS, 13, _) => Some(Versification::German.place(book, chapter, verse, &[])),
        // Finnish 1992 returns to the KJV's numbers for the last two verses of 1 Kings 22,
        ("FinPR92", FIRST_KINGS, 22, 52..) => Some(Place::Verse(chapter, verse)),
        // and has no number for the horses and mules of Nehemiah 7:68.
        ("FinPR92", NEHEMIAH, 7, 68..=72) => Some(Place::Verse(chapter, verse + 1)),
        _ => None,
    }
}

const FIRST_KINGS: u8 = 10;
const NEHEMIAH: u8 = 15;
const PSALMS: u8 = BookId::PSALMS.0;
const JOEL: u8 = 28;
const MALACHI: u8 = 38;
const THIRD_JOHN: u8 = 63;
const REVELATION: u8 = 65;

/// German verses `first..=last` of a chapter are the KJV's verses from `to` onwards.
struct Move {
    book: u8,
    chapter: u8,
    first: u8,
    last: u8,
    to: (u8, u8),
}

const fn mv(book: u8, chapter: u8, first: u8, last: u8, to: (u8, u8)) -> Move {
    Move { book, chapter, first, last, to }
}

/// Every verse outside Psalms whose number differs. Books are `BookId` indexes.
#[rustfmt::skip]
const GERMAN_MOVES: &[Move] = &[
    // Genesis
    mv(0, 32, 1, 1, (31, 55)), mv(0, 32, 2, 33, (32, 1)),
    // Exodus
    mv(1, 7, 26, 29, (8, 1)), mv(1, 8, 1, 28, (8, 5)),
    mv(1, 21, 37, 37, (22, 1)), mv(1, 22, 1, 30, (22, 2)),
    // Leviticus
    mv(2, 5, 20, 26, (6, 1)), mv(2, 6, 1, 23, (6, 8)),
    // Numbers
    mv(3, 17, 1, 15, (16, 36)), mv(3, 17, 16, 28, (17, 1)),
    mv(3, 25, 19, 19, (26, 1)),
    mv(3, 30, 1, 1, (29, 40)), mv(3, 30, 2, 17, (30, 1)),
    // Deuteronomy
    mv(4, 13, 1, 1, (12, 32)), mv(4, 13, 2, 19, (13, 1)),
    mv(4, 23, 1, 1, (22, 30)), mv(4, 23, 2, 26, (23, 1)),
    mv(4, 28, 69, 69, (29, 1)), mv(4, 29, 1, 28, (29, 2)),
    // 1 Samuel
    mv(8, 21, 1, 1, (20, 42)), mv(8, 21, 2, 16, (21, 1)),
    mv(8, 24, 1, 1, (23, 29)), mv(8, 24, 2, 23, (24, 1)),
    // 2 Samuel
    mv(9, 19, 1, 1, (18, 33)), mv(9, 19, 2, 44, (19, 1)),
    // 1 Kings
    mv(10, 5, 1, 14, (4, 21)), mv(10, 5, 15, 32, (5, 1)),
    mv(10, 22, 44, 44, (22, 43)), mv(10, 22, 45, 54, (22, 44)),
    // 2 Kings
    mv(11, 12, 1, 1, (11, 21)), mv(11, 12, 2, 22, (12, 1)),
    mv(11, 15, 39, 39, (15, 38)),
    // 1 Chronicles
    mv(12, 5, 27, 41, (6, 1)), mv(12, 6, 1, 66, (6, 16)),
    mv(12, 12, 5, 5, (12, 4)), mv(12, 12, 6, 41, (12, 5)),
    // 2 Chronicles
    mv(13, 1, 18, 18, (2, 1)), mv(13, 2, 1, 17, (2, 2)),
    mv(13, 13, 23, 23, (14, 1)), mv(13, 14, 1, 14, (14, 2)),
    // Nehemiah
    mv(15, 3, 33, 38, (4, 1)), mv(15, 4, 1, 17, (4, 7)),
    mv(15, 10, 1, 1, (9, 38)), mv(15, 10, 2, 40, (10, 1)),
    // Job
    mv(17, 40, 25, 32, (41, 1)), mv(17, 41, 1, 26, (41, 9)),
    // Ecclesiastes
    mv(20, 4, 17, 17, (5, 1)), mv(20, 5, 1, 19, (5, 2)),
    // Song of Solomon
    mv(21, 7, 1, 1, (6, 13)), mv(21, 7, 2, 14, (7, 1)),
    // Isaiah (63:19 also holds the KJV's 64:1)
    mv(22, 8, 23, 23, (9, 1)), mv(22, 9, 1, 20, (9, 2)),
    mv(22, 64, 1, 11, (64, 2)),
    // Jeremiah
    mv(23, 8, 23, 23, (9, 1)), mv(23, 9, 1, 25, (9, 2)),
    // Ezekiel
    mv(25, 21, 1, 5, (20, 45)), mv(25, 21, 6, 37, (21, 1)),
    // Daniel
    mv(26, 3, 31, 33, (4, 1)), mv(26, 4, 1, 34, (4, 4)),
    mv(26, 6, 1, 1, (5, 31)), mv(26, 6, 2, 29, (6, 1)),
    // Hosea
    mv(27, 2, 1, 2, (1, 10)), mv(27, 2, 3, 25, (2, 1)),
    mv(27, 12, 1, 1, (11, 12)), mv(27, 12, 2, 15, (12, 1)),
    mv(27, 14, 1, 1, (13, 16)), mv(27, 14, 2, 10, (14, 1)),
    // Joel
    mv(JOEL, 3, 1, 5, (2, 28)), mv(JOEL, 4, 1, 21, (3, 1)),
    // Jonah
    mv(31, 2, 1, 1, (1, 17)), mv(31, 2, 2, 11, (2, 1)),
    // Micah
    mv(32, 4, 14, 14, (5, 1)), mv(32, 5, 1, 14, (5, 2)),
    // Nahum
    mv(33, 2, 1, 1, (1, 15)), mv(33, 2, 2, 14, (2, 1)),
    // Zechariah
    mv(37, 2, 1, 4, (1, 18)), mv(37, 2, 5, 17, (2, 1)),
    // Malachi
    mv(MALACHI, 3, 19, 24, (4, 1)),
    // 2 Corinthians
    mv(46, 13, 13, 13, (13, 14)),
    // 3 John
    mv(THIRD_JOHN, 1, 15, 15, (1, 14)),
    // Revelation
    mv(REVELATION, 12, 18, 18, (13, 1)),
];

/// `(book, chapter, verses)` where the German count differs from the KJV's.
///
/// Provenance: counted from Luther 1912 (public domain), the file `deu-luther1912.osis.xml` of
/// github.com/seven1m/open-bibles, with Num 25, 1 Chr 12 and Ps 13 checked against a 1922 Berlin
/// printing of the 1912 text (archive.org/details/diebibeloderdie00luth). Ps 13 has the printing's
/// six verses; Num 25:19 and 1 Chr 12:41 follow the verse division of the Westminster Leningrad
/// Codex (public domain). All counts are cross-checked against SWORD's `include/canon_german.h`;
/// no SWORD code or data file is included (`LICENSES/README.md`).
#[rustfmt::skip]
const GERMAN_VERSES: &[(u8, u8, u8)] = &[
    (0, 31, 54), (0, 32, 33),
    (1, 7, 29), (1, 8, 28), (1, 21, 37), (1, 22, 30),
    (2, 5, 26), (2, 6, 23),
    (3, 16, 35), (3, 17, 28), (3, 25, 19), (3, 29, 39), (3, 30, 17),
    (4, 12, 31), (4, 13, 19), (4, 22, 29), (4, 23, 26), (4, 28, 69), (4, 29, 28),
    (8, 21, 16), (8, 23, 28), (8, 24, 23),
    (9, 18, 32), (9, 19, 44),
    (10, 4, 20), (10, 5, 32), (10, 22, 54),
    (11, 11, 20), (11, 12, 22), (11, 15, 39),
    (12, 5, 41), (12, 6, 66), (12, 12, 41),
    (13, 1, 18), (13, 2, 17), (13, 13, 23), (13, 14, 14),
    (15, 3, 38), (15, 4, 17), (15, 9, 37), (15, 10, 40),
    (17, 40, 32), (17, 41, 26),
    (18, 3, 9), (18, 4, 9), (18, 5, 13), (18, 6, 11), (18, 7, 18), (18, 8, 10), (18, 9, 21), (18, 12, 9),
    (18, 18, 51), (18, 19, 15), (18, 20, 10), (18, 21, 14), (18, 22, 32), (18, 30, 13), (18, 31, 25),
    (18, 34, 23), (18, 36, 13), (18, 38, 23), (18, 39, 14), (18, 40, 18), (18, 41, 14), (18, 42, 12),
    (18, 44, 27), (18, 45, 18), (18, 46, 12), (18, 47, 10), (18, 48, 15), (18, 49, 21), (18, 51, 21),
    (18, 52, 11), (18, 53, 7), (18, 54, 9), (18, 55, 24), (18, 56, 14), (18, 57, 12), (18, 58, 12),
    (18, 59, 18), (18, 60, 14), (18, 61, 9), (18, 62, 13), (18, 63, 12), (18, 64, 11), (18, 65, 14),
    (18, 67, 8), (18, 68, 36), (18, 69, 37), (18, 70, 6), (18, 75, 11), (18, 76, 13), (18, 77, 21),
    (18, 80, 20), (18, 81, 17), (18, 83, 19), (18, 84, 13), (18, 85, 14), (18, 88, 19), (18, 89, 53),
    (18, 92, 16), (18, 102, 29), (18, 108, 14), (18, 140, 14), (18, 142, 8),
    (20, 4, 17), (20, 5, 19),
    (21, 6, 12), (21, 7, 14),
    (22, 8, 23), (22, 9, 20), (22, 64, 11),
    (23, 8, 23), (23, 9, 25),
    (25, 20, 44), (25, 21, 37),
    (26, 3, 33), (26, 4, 34), (26, 5, 30), (26, 6, 29),
    (27, 1, 9), (27, 2, 25), (27, 11, 11), (27, 12, 15), (27, 13, 15), (27, 14, 10),
    (JOEL, 2, 27), (JOEL, 3, 5), (JOEL, 4, 21),
    (31, 1, 16), (31, 2, 11),
    (32, 4, 14), (32, 5, 14),
    (33, 1, 14), (33, 2, 14),
    (37, 1, 17), (37, 2, 17),
    (MALACHI, 3, 24),
    (43, 19, 40),
    (46, 13, 13),
    (THIRD_JOHN, 1, 15),
    (REVELATION, 12, 18),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::BOOK_COUNT;

    fn books() -> impl Iterator<Item = BookId> {
        (0..BOOK_COUNT).filter_map(BookId::new)
    }

    fn total(v: Versification) -> u32 {
        books().flat_map(|b| (1..=v.chapters(b)).map(move |c| u32::from(v.verses(b, c)))).sum()
    }

    #[test]
    fn verse_counts_match_sword() {
        assert_eq!(total(Versification::Kjv), 31_102);
        assert_eq!(total(Versification::Nrsv), 31_104);
        assert_eq!(total(Versification::German), 31_172);
        let nrsv = Versification::from_name("nrsva").unwrap();
        assert_eq!(nrsv.verses(BookId(THIRD_JOHN), 1), 15);
        assert_eq!(nrsv.verses(BookId::REVELATION, 12), 18);
        assert!(Versification::from_name("Vulg").is_none());
    }

    /// German verses arrive in KJV order, stay inside the KJV grid, and fill all of it but the
    /// verses German numbering runs together with a neighbour.
    #[test]
    fn german_covers_the_kjv_grid_in_order() {
        let german = Versification::German;
        let mut missing = Vec::new();
        for book in books() {
            let mut reached = Vec::new();
            for chapter in 1..=german.chapters(book) {
                for verse in 1..=german.verses(book, chapter) {
                    if let Place::Verse(c, v) = german.place(book, chapter, verse, &[]) {
                        let max = ChapterIdx::new(book, c).unwrap().kjv_verses();
                        assert!((1..=max).contains(&v), "{} {chapter}:{verse} -> {c}:{v}", book.name());
                        assert!(
                            reached.last().is_none_or(|&last| last <= (c, v)),
                            "{} {chapter}:{verse} -> {c}:{v} goes backwards",
                            book.name()
                        );
                        reached.push((c, v));
                    }
                }
            }
            for c in 1..=book.chapters() {
                for v in 1..=ChapterIdx::new(book, c).unwrap().kjv_verses() {
                    if !reached.contains(&(c, v)) {
                        missing.push((book.0, c, v));
                    }
                }
            }
        }
        assert_eq!(missing, [(18, 13, 6), (22, 64, 1), (43, 19, 41), (46, 13, 13)]);
    }
}

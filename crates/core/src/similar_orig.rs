//! The original-words source of "Similar" (`orig`): verses that share rare Hebrew or Greek words,
//! by Strong's number, computed at runtime from the loaded [`Strongs`]. A verse's features are
//! the exact numbers its words carry (an extended `H4397G` is not its base `H4397`), each once;
//! they weigh `idf = ln(N / df)` over the N verses with words, and a number in more than
//! [`DF_CAP`] of them (articles, `אֵת`, `καί`) is ignored. Two verses are as close as the cosine
//! of their weights. Hebrew and Greek numbers never meet, so no pair crosses the testaments.

use std::collections::{BTreeSet, HashMap};

use crate::books::VerseRef;
use crate::similar::Pair;
use crate::strongs::{Number, Strongs, Word};

/// The source identity of the original-words source.
pub const ORIG_ID: &str = "orig";
/// A number in more than this share of the verses with words is ignored.
pub const DF_CAP: f64 = 0.05;

/// The weights of every number and the norm of every verse, built once per [`Strongs`].
#[derive(Debug, Default)]
pub struct OrigIndex {
    /// The IDF of each number that is not ignored.
    idf: HashMap<Number, f64>,
    /// The length of each verse's weight vector, for verses with an unignored number.
    norms: HashMap<u32, f64>,
}

/// The distinct numbers of a verse's words, as stored.
fn numbers(words: &[Word]) -> BTreeSet<Number> {
    words.iter().flat_map(|w| w.numbers.iter().copied()).collect()
}

impl OrigIndex {
    pub fn new(strongs: &Strongs) -> Self {
        let mut df: HashMap<Number, u32> = HashMap::new();
        let mut verses = 0u32;
        for (_, words) in strongs.verse_words() {
            verses += 1;
            for n in numbers(words) {
                *df.entry(n).or_default() += 1;
            }
        }
        let total = f64::from(verses);
        let idf: HashMap<Number, f64> = df
            .into_iter()
            .filter(|&(_, df)| f64::from(df) / total <= DF_CAP)
            .map(|(n, df)| (n, (total / f64::from(df)).ln()))
            .collect();
        let mut norms = HashMap::new();
        for (key, words) in strongs.verse_words() {
            let sum: f64 = numbers(words).iter().filter_map(|n| idf.get(n)).map(|w| w * w).sum();
            if sum > 0.0 {
                norms.insert(key, sum.sqrt());
            }
        }
        Self { idf, norms }
    }

    /// A verse's unignored numbers with their weights.
    fn features(&self, strongs: &Strongs, v: VerseRef) -> Vec<(Number, f64)> {
        numbers(strongs.words(v)).into_iter().filter_map(|n| Some((n, *self.idf.get(&n)?))).collect()
    }

    /// Up to `top` neighbours of `v` by TF-IDF cosine, closest first, ties by `to.key()`; never
    /// `v` itself. Empty when `v` has no unignored number.
    pub fn from_verse(&self, strongs: &Strongs, v: VerseRef, top: usize) -> Vec<Pair> {
        let Some(&norm) = self.norms.get(&v.key()) else { return Vec::new() };
        let mut dot: HashMap<u32, f64> = HashMap::new();
        for (n, weight) in self.features(strongs, v) {
            for &key in strongs.postings(n) {
                if key != v.key() {
                    *dot.entry(key).or_default() += weight * weight;
                }
            }
        }
        let mut scored: Vec<(u32, f64)> =
            dot.into_iter().map(|(key, d)| (key, d / (norm * self.norms[&key]))).collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        scored
            .into_iter()
            .filter_map(|(key, score)| {
                Some(Pair { from: v, to: VerseRef::from_key(key)?, score: score as f32 })
            })
            .take(top)
            .collect()
    }

    /// The unignored numbers both verses have, highest IDF first, ties by [`Number`].
    pub fn shared(&self, strongs: &Strongs, a: VerseRef, b: VerseRef) -> Vec<Number> {
        let other = numbers(strongs.words(b));
        let mut out: Vec<(Number, f64)> =
            self.features(strongs, a).into_iter().filter(|(n, _)| other.contains(n)).collect();
        out.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0)));
        out.into_iter().map(|(n, _)| n).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::BookId;
    use crate::strongs::Builder;

    fn genesis(chapter: u8, verse: u8) -> VerseRef {
        VerseRef::new(BookId::from_code("Gen").unwrap(), chapter, verse)
    }

    fn n(s: &str) -> Number {
        Number::parse(s).unwrap()
    }

    /// Made-up verses of numbers, as TAHOT rows (no real text), padded with verses of a number
    /// of their own to 100 verses, so the 5 % cap ignores a number in more than 5 of them.
    fn strongs(verses: &[(VerseRef, &[&str])]) -> Strongs {
        let mut rows = String::new();
        let mut row = |v: VerseRef, i: usize, number: &str| {
            rows += &format!("Gen.{}.{}#{:02}=L\tא\ta\tx\t{{{number}}}\tHNcmsa\n", v.chapter, v.verse, i + 1);
        };
        for (v, numbers) in verses {
            for (i, number) in numbers.iter().enumerate() {
                row(*v, i, number);
            }
        }
        for i in 0..100 - verses.len() {
            row(genesis(20 + (i / 10) as u8, 1 + (i % 10) as u8), 0, &format!("H{}", 6000 + i));
        }
        let mut b = Builder::default();
        b.words(&rows);
        let s = b.finish();
        assert_eq!(s.verse_count(), 100);
        s
    }

    // H0100 is rare (3 verses), H0200 common but kept (5 of 100), H0300 capped (10 of 100).
    const RARE: &str = "H0100";
    const COMMON: &str = "H0200";
    const CAPPED: &str = "H0300";

    fn fixture() -> Strongs {
        let all: &[&str] = &[RARE, COMMON, CAPPED];
        let mut verses: Vec<(VerseRef, &[&str])> = vec![
            (genesis(1, 1), all),
            (genesis(1, 2), &[COMMON]),
            (genesis(1, 3), &[RARE]),
            (genesis(1, 4), all),
            (genesis(2, 1), &[COMMON, "H0701"]),
            (genesis(2, 2), &[COMMON, "H0702"]),
            (genesis(4, 1), &["H4397G"]),
            (genesis(4, 2), &["H4397"]),
            (genesis(4, 3), &["H4397G"]),
            (genesis(5, 1), &["H0500"]),
            (genesis(5, 2), &["H0500"]),
            (genesis(5, 3), &["H0500"]),
        ];
        for verse in 1..=8 {
            verses.push((genesis(3, verse), &[CAPPED]));
        }
        strongs(&verses)
    }

    fn neighbours(s: &Strongs, v: VerseRef) -> Vec<VerseRef> {
        OrigIndex::new(s).from_verse(s, v, 20).iter().map(|p| p.to).collect()
    }

    #[test]
    fn a_rare_shared_number_outranks_a_common_one() {
        let s = fixture();
        let got = neighbours(&s, genesis(1, 1));
        let at = |v: VerseRef| got.iter().position(|&x| x == v).unwrap();
        // Gen 1:3 shares only the rare number, Gen 1:2 only the common one; both have one word.
        assert!(at(genesis(1, 3)) < at(genesis(1, 2)), "{got:?}");
    }

    #[test]
    fn a_capped_number_contributes_nothing() {
        let s = fixture();
        let index = OrigIndex::new(&s);
        let got = index.from_verse(&s, genesis(1, 1), 20);
        assert!(got.iter().all(|p| p.to.chapter != 3), "{got:?}");
        // Nor does it count in the verse's norm: cos = idf(common) / |(idf(rare), idf(common))|.
        let (rare, common) = ((100.0f64 / 3.0).ln(), (100.0f64 / 5.0).ln());
        let score = got.iter().find(|p| p.to == genesis(1, 2)).unwrap().score;
        assert!((f64::from(score) - common / rare.hypot(common)).abs() < 1e-6, "{score}");
        // A verse of capped numbers only has no neighbours.
        assert!(index.from_verse(&s, genesis(3, 1), 20).is_empty());
    }

    #[test]
    fn an_extended_number_is_not_its_base() {
        let s = fixture();
        assert_eq!(neighbours(&s, genesis(4, 1)), [genesis(4, 3)]);
        assert!(neighbours(&s, genesis(4, 2)).is_empty());
    }

    #[test]
    fn the_verse_itself_is_never_listed() {
        let s = fixture();
        for v in [genesis(1, 1), genesis(1, 4), genesis(4, 3), genesis(5, 2)] {
            let got = neighbours(&s, v);
            assert!(!got.is_empty() && !got.contains(&v), "{v:?}: {got:?}");
        }
    }

    #[test]
    fn equal_scores_follow_the_verse_key_and_top_cuts() {
        let s = fixture();
        assert_eq!(neighbours(&s, genesis(5, 3)), [genesis(5, 1), genesis(5, 2)]);
        assert_eq!(neighbours(&s, genesis(5, 2)), [genesis(5, 1), genesis(5, 3)]);
        let index = OrigIndex::new(&s);
        let got = index.from_verse(&s, genesis(5, 3), 1);
        assert_eq!(got.iter().map(|p| (p.from, p.to)).collect::<Vec<_>>(), [(genesis(5, 3), genesis(5, 1))]);
    }

    #[test]
    fn shared_numbers_come_rarest_first_without_the_capped_one() {
        let s = fixture();
        let index = OrigIndex::new(&s);
        assert_eq!(index.shared(&s, genesis(1, 1), genesis(1, 4)), [n(RARE), n(COMMON)]);
        assert_eq!(index.shared(&s, genesis(1, 1), genesis(1, 2)), [n(COMMON)]);
        assert!(index.shared(&s, genesis(1, 1), genesis(3, 1)).is_empty());
    }
}

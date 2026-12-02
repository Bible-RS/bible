//! `cargo run -p xtask -- similar-eval [--display <id>] [--fuse <label,...>] <tsv|orig|bundled>...`
//!
//! The maintainer's measurement tool for the "Similar" sources (spec §13), not shipped. Each
//! argument is a candidate: a TSV written by `scripts/similar-verses.py` (labelled by its file
//! stem), `orig` (the original-words source, computed here) or `bundled` (the KR38 pack in
//! `data/packs/`). It prints
//! - the hand set: for [`HAND_SET`], the top [`SHOWN`] of each candidate and of the fusion of the
//!   `--fuse` labels, side by side, as the Related panel would show them (cross-references
//!   already listed above are left out, so are the verse itself and verses the display
//!   translation lacks), and
//! - the cross-reference recall@[`TOP`] of each candidate (a diagnostic that flags a broken
//!   candidate; it does not rank them).
//!
//! `orig` works on the verse the hand set names (KJV numbering) and uses only that verse's own
//! Strong's numbers, even when the display translation joins it with a neighbour.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use bible_core::books::VerseRef;
use bible_core::similar::{Fused, Pair, Similar, SimilarVerse, TOP, fuse, resolve_pairs};
use bible_core::similar_orig::{ORIG_ID, OrigIndex};
use bible_core::strongs::Strongs;
use bible_core::xrefs::Xrefs;
use bible_core::{ChapterIdx, Translation, format, reference};

/// The verses of the hand set, in KJV numbering.
pub const HAND_SET: [&str; 15] = [
    "Gen 1:1",
    "Ps 23:1",
    "Isa 53:5",
    "Matt 5:3",
    "John 3:16",
    "Rom 8:28",
    "1 Cor 13:4",
    "Heb 11:1",
    "2 Chr 7:14",
    "Mic 6:8",
    "Mark 4:3",
    "Luke 15:4",
    "1 Kgs 18:38",
    "Rev 21:4",
    "Jer 31:31",
];

/// Rows of each column in the hand set.
const SHOWN: usize = 10;
/// Raw pairs asked of a source, so that rows dropped by the exclusion don't leave a list short.
const FETCH: usize = 100;
/// Cross-references below this many votes are not part of the recall.
const MIN_VOTES: i32 = 10;
/// The label of the bundled KR38 pack.
const BUNDLED: &str = "bundled";
/// Characters of a hand-set cell.
const CELL: usize = 46;

/// Translations whose text must never be printed (personal-use only).
const NOT_SHOWN: &[&str] = &["kr92"];

#[derive(Debug, PartialEq)]
struct Options {
    display: String,
    fuse: Vec<String>,
    inputs: Vec<String>,
}

fn parse_args(args: &[String]) -> Result<Options> {
    let mut o = Options { display: "web".into(), fuse: Vec::new(), inputs: Vec::new() };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--display" => o.display = it.next().context("--display needs a translation id")?.clone(),
            "--fuse" => {
                let labels = it.next().context("--fuse needs labels, e.g. --fuse orig,bundled")?;
                o.fuse = labels.split(',').filter(|l| !l.is_empty()).map(String::from).collect();
            }
            flag if flag.starts_with("--") => bail!("unknown option {flag}"),
            _ => o.inputs.push(a.clone()),
        }
    }
    ensure!(!o.inputs.is_empty(), "no candidates; {USAGE}");
    let labels: Vec<String> = o.inputs.iter().map(|i| label(i)).collect();
    for (i, l) in labels.iter().enumerate() {
        ensure!(!labels[..i].contains(l), "two candidates are labelled {l}");
    }
    for l in &o.fuse {
        ensure!(labels.contains(l), "--fuse {l}: not a candidate (labels: {})", labels.join(", "));
    }
    ensure!(
        !NOT_SHOWN.contains(&o.display.as_str()),
        "{} is for personal use only; it is not shown",
        o.display
    );
    Ok(o)
}

const USAGE: &str = "usage: similar-eval [--display <id>] [--fuse <label,...>] <tsv|orig|bundled>...";

/// A candidate's label: `orig` and `bundled` are keywords, a file is its stem.
fn label(input: &str) -> String {
    match input {
        ORIG_ID | BUNDLED => input.to_string(),
        _ => Path::new(input).file_stem().map_or_else(|| input.to_string(), |s| s.to_string_lossy().into()),
    }
}

/// Where a candidate's neighbours come from.
enum Source {
    Tsv(Similar),
    Orig { index: OrigIndex, strongs: Strongs },
}

impl Source {
    /// Up to `top` raw neighbours of `v`, closest first.
    fn pairs(&self, v: VerseRef, top: usize) -> Vec<Pair> {
        match self {
            Source::Tsv(s) => s.from_verse(v).into_iter().take(top).collect(),
            Source::Orig { index, strongs } => index.from_verse(strongs, v, top),
        }
    }
}

/// A source's list for `v` as the panel resolves it (spec §8): into `t`, the cross-references
/// the panel lists above left out, at most [`TOP`] rows.
fn panel_list(
    t: &Translation,
    xrefs: &Xrefs,
    pairs: &dyn Fn(VerseRef, usize) -> Vec<Pair>,
    v: VerseRef,
) -> Vec<SimilarVerse> {
    // What the Related panel lists above "Similar": every verse of every cross-reference.
    let shown: Vec<u32> = xrefs.related(t, v).iter().flat_map(|r| r.verses.iter().copied()).collect();
    let mut list = resolve_pairs(t, v, &shown, pairs(v, FETCH));
    list.truncate(TOP);
    list
}

/// Recall of cross-references: found and total, within and across the testaments.
#[derive(Debug, Default, PartialEq, Eq)]
struct Recall {
    same: (u32, u32),
    cross: (u32, u32),
}

/// The share of OpenBible cross-references (votes ≥ [`MIN_VOTES`], before any exclusion) whose
/// target, or any verse of its range, is among the first [`TOP`] raw neighbours of the
/// reference's verse. Only references from a verse that has a list are counted. `grid` is a
/// translation in KJV numbering, to walk every verse.
fn recall(grid: &Translation, xrefs: &Xrefs, pairs: &dyn Fn(VerseRef, usize) -> Vec<Pair>) -> Recall {
    let mut r = Recall::default();
    for c in ChapterIdx::all().filter(|&c| grid.has_chapter(c)) {
        for n in 1..=grid.last_verse(c) {
            let from = VerseRef::new(c.book(), c.chapter(), n);
            let found: Vec<u32> = pairs(from, TOP).iter().take(TOP).map(|p| p.to.key()).collect();
            if found.is_empty() {
                continue;
            }
            for x in xrefs.from_verse(from).into_iter().filter(|x| x.votes >= MIN_VOTES) {
                // Keys sort like the canon, so a range is the keys between its ends.
                let hit = found.iter().any(|&k| x.to.key() <= k && k <= x.to_end.max(x.to).key());
                let side =
                    if x.to.book.testament() == from.book.testament() { &mut r.same } else { &mut r.cross };
                side.1 += 1;
                side.0 += u32::from(hit);
            }
        }
    }
    r
}

fn load_translation(root: &Path, id: &str) -> Result<Translation> {
    let path = root.join(format!("data/translations/{id}.bbl"));
    format::decode(&std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?)
}

/// `<book> <chapter>:<verse>` as `t` numbers it (a joined verse as `9-10`).
fn ref_in(t: &Translation, view: &bible_core::model::VerseView) -> String {
    let r = view.reference();
    let end = if view.number_end > view.number { format!("-{}", view.number_end) } else { String::new() };
    format!("{} {}:{}{end}", t.meta.ref_name(r.book), r.chapter, view.number)
}

/// A hand-set cell: reference, the tags of the sources that ranked the verse (fused columns),
/// then its text, cut to [`CELL`] characters and padded.
fn cell(t: &Translation, verse: u32, tags: Option<&[String]>) -> String {
    let Some(view) = t.verse_view(verse) else { return " ".repeat(CELL) };
    let tags = tags.map_or(String::new(), |t| format!(" [{}]", t.join("+")));
    let text = view.plain_text().replace('\n', " ");
    let full = format!("{}{tags} {text}", ref_in(t, &view));
    let mut out: String = full.chars().take(CELL).collect();
    if full.chars().count() > CELL {
        out.pop();
        out.push('…');
    }
    format!("{out:<CELL$}")
}

fn print_hand_set(
    t: &Translation,
    xrefs: &Xrefs,
    sources: &[(String, Source)],
    fuse_labels: &[String],
) -> Result<()> {
    for name in HAND_SET {
        let v = reference::parse(name).with_context(|| format!("hand-set verse {name}"))?.verse_ref();
        let Some(view) = t.find(v) else {
            println!("\n== {name}: not in {}\n", t.meta.abbrev);
            continue;
        };
        let text: String = view.plain_text().chars().take(120).collect();
        println!("\n== {} — {text}", ref_in(t, &view));
        let lists: Vec<(&str, Vec<SimilarVerse>)> = sources
            .iter()
            .map(|(l, s)| (l.as_str(), panel_list(t, xrefs, &|v, n| s.pairs(v, n), v)))
            .collect();
        let mut columns: Vec<(String, Vec<String>)> = lists
            .iter()
            .map(|(l, rows)| {
                (l.to_string(), rows.iter().take(SHOWN).map(|r| cell(t, r.verse, None)).collect())
            })
            .collect();
        if !fuse_labels.is_empty() {
            let chosen: Vec<(&str, &[SimilarVerse])> = lists
                .iter()
                .filter(|(l, _)| fuse_labels.iter().any(|f| f == l))
                .map(|(l, r)| (*l, r.as_slice()))
                .collect();
            let fused: Vec<Fused> = fuse(t, &chosen, TOP);
            let rows = fused.iter().take(SHOWN).map(|f| cell(t, f.verse, Some(&f.sources))).collect();
            columns.push((format!("fused({})", fuse_labels.join("+")), rows));
        }
        let header: Vec<String> = columns
            .iter()
            .map(|(l, _)| format!("{:<CELL$}", l.chars().take(CELL).collect::<String>()))
            .collect();
        println!("{}", header.join(" │ "));
        for i in 0..SHOWN {
            let row: Vec<String> =
                columns.iter().map(|(_, c)| c.get(i).cloned().unwrap_or_else(|| " ".repeat(CELL))).collect();
            println!("{}", row.join(" │ ").trim_end());
        }
    }
    Ok(())
}

fn pct(found: u32, total: u32) -> String {
    format!(
        "{found}/{total} ({:.1}%)",
        if total == 0 { 0.0 } else { 100.0 * f64::from(found) / f64::from(total) }
    )
}

pub fn run(root: &Path, args: &[String]) -> Result<()> {
    let o = parse_args(args)?;
    let display = load_translation(root, &o.display)?;
    let grid = load_translation(root, "kjv")?;
    let xrefs = Xrefs::decode(&std::fs::read(root.join("data/packs/openbible.xrefs.zst"))?)?;
    let mut sources: Vec<(String, Source)> = Vec::new();
    for input in &o.inputs {
        let source = match input.as_str() {
            ORIG_ID => {
                let s = Strongs::decode(&std::fs::read(root.join("data/packs/stepbible.strongs.zst"))?)?;
                Source::Orig { index: OrigIndex::new(&s), strongs: s }
            }
            BUNDLED => {
                Source::Tsv(Similar::decode(&std::fs::read(root.join("data/packs/kr38.similar.zst"))?)?)
            }
            path => {
                let text = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
                Source::Tsv(Similar::parse(&text).with_context(|| format!("parsing {path}"))?)
            }
        };
        sources.push((label(input), source));
    }
    println!(
        "Hand set in {} ({}), top {SHOWN} as the Related panel shows them (cross-references left out)",
        display.meta.abbrev, o.display
    );
    print_hand_set(&display, &xrefs, &sources, &o.fuse)?;
    println!("\nCross-reference recall@{TOP} (OpenBible votes >= {MIN_VOTES}, before exclusion; diagnostic)");
    for (l, s) in &sources {
        let r = recall(&grid, &xrefs, &|v, n| s.pairs(v, n));
        println!(
            "{l:<28} same testament {:<20} cross testament {}",
            pct(r.same.0, r.same.1),
            pct(r.cross.0, r.cross.1)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bible_core::books::BookId;
    use bible_core::model::{TranslationBuilder, TranslationMeta};

    fn v(book: u8, chapter: u8, verse: u8) -> VerseRef {
        VerseRef::new(BookId(book), chapter, verse)
    }

    const HEADER: &str = "From Verse\tTo Verse\tVotes\t#www.openbible.info CC-BY 2026-11-29\n";

    fn xrefs(rows: &str) -> Xrefs {
        Xrefs::parse(&format!("{HEADER}{rows}"))
    }

    fn sim(rows: &[(VerseRef, VerseRef)]) -> Similar {
        let mut s = "# model: toy\n# translation: kjv\n".to_string();
        for (i, (a, b)) in rows.iter().enumerate() {
            s += &format!("{}\t{}\t{}\n", a.key(), b.key(), 0.9 - i as f32 * 0.01);
        }
        Similar::parse(&s).unwrap()
    }

    // Public-domain King James text. 1 John 4:9-10 are one verse, as an import can have them;
    // John 3:17 is missing.
    fn toy() -> Translation {
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "kjv".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(0));
        b.begin_chapter(1);
        b.begin_verse(1, 1);
        b.text("In the beginning God created the heaven and the earth.");
        b.begin_book(BookId(42));
        b.begin_chapter(3);
        b.begin_verse(16, 16);
        b.text("For God so loved the world, that he gave his only begotten Son.");
        b.begin_book(BookId(44));
        b.begin_chapter(5);
        b.begin_verse(8, 8);
        b.text(
            "But God commendeth his love toward us, in that, while we were yet sinners, Christ died for us.",
        );
        b.begin_book(BookId(61));
        b.begin_chapter(4);
        b.begin_verse(9, 10);
        b.text("In this was manifested the love of God toward us. Herein is love.");
        b.finish()
    }

    fn at(t: &Translation, r: VerseRef) -> u32 {
        t.find(r).unwrap().index
    }

    #[test]
    fn hand_set_names_fifteen_distinct_verses_that_parse() {
        let refs: Vec<_> = HAND_SET
            .iter()
            .map(|r| reference::parse(r).unwrap_or_else(|| panic!("{r}")).verse_ref())
            .collect();
        let mut keys: Vec<u32> = refs.iter().map(|r| r.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 15);
    }

    #[test]
    fn panel_list_leaves_out_cross_references_the_verse_itself_and_missing_verses() {
        let t = toy();
        let john = v(42, 3, 16);
        let s = sim(&[
            (john, v(44, 5, 8)),  // a cross-reference: the panel lists it above
            (john, john),         // the verse itself
            (john, v(42, 3, 17)), // not in the translation
            (john, v(61, 4, 9)),  // kept; it is the joined verse 9-10
        ]);
        let x = xrefs("John.3.16\tRom.5.8\t50\n");
        let list = panel_list(&t, &x, &|v, n| s.from_verse(v).into_iter().take(n).collect(), john);
        let verses: Vec<u32> = list.iter().map(|r| r.verse).collect();
        assert_eq!(verses, vec![at(&t, v(61, 4, 9))]);
    }

    #[test]
    fn recall_counts_a_range_found_by_its_last_verse_and_skips_verses_without_a_list() {
        let t = toy();
        let john = v(42, 3, 16);
        // John 3:16 has a list: Rom 5:8 only.
        let s = sim(&[(john, v(44, 5, 8))]);
        let x = xrefs(concat!(
            "John.3.16\tRom.5.7-Rom.5.8\t20\n", // same testament, range found by its last verse
            "John.3.16\tGen.1.1\t10\n",         // cross testament, not in the list
            "John.3.16\tRom.5.9\t9\n",          // too few votes
            "Gen.1.1\tJohn.1.1\t50\n",          // Genesis 1:1 has no list: not in the denominator
        ));
        let r = recall(&t, &x, &|v, n| s.from_verse(v).into_iter().take(n).collect());
        assert_eq!(r, Recall { same: (1, 1), cross: (0, 1) });
    }

    #[test]
    fn parses_options_and_labels() {
        let a = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let o = parse_args(&a(&[
            "--display",
            "kr38",
            "/x/web-all-mpnet.tsv",
            "orig",
            "--fuse",
            "web-all-mpnet,orig",
        ]))
        .unwrap();
        assert_eq!(o.display, "kr38");
        assert_eq!(o.fuse, ["web-all-mpnet", "orig"]);
        assert_eq!(label(&o.inputs[0]), "web-all-mpnet");
        assert!(parse_args(&a(&["orig", "--fuse", "nope"])).is_err());
        assert!(parse_args(&a(&["--display", "kr92", "orig"])).is_err());
        assert!(parse_args(&a(&["orig", "orig"])).is_err());
        assert!(parse_args(&a(&[])).is_err());
    }
}

//! Strong's numbers from STEPBible-Data ([`bible_core::strongs`]): bundled with the app
//! ([`crate::packs`]) and updated by `bible-rs strong import <dir>`, which stores them in the data
//! folder. `bible-rs strong "<reference>"` lists a verse's original words and
//! `bible-rs strong <number>` shows a number's lexicon entries and its verses.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use bible_core::VerseRef;
use bible_core::model::Translation;
use bible_core::similar_orig::OrigIndex;
use bible_core::strongs::{Builder, Number, Strongs, Word};

use crate::ref_label::ref_label;

/// How many of a number's verses are listed unless `--limit` says otherwise.
pub(crate) const LIMIT: usize = 50;
/// Shown with every listing.
pub const ATTRIBUTION: &str = "STEPBible-Data © Tyndale House Cambridge / STEPBible.org, CC BY 4.0";
/// Where the data comes from, for the reader who has not imported it.
pub const HOW_TO_IMPORT: &str = "No Strong's data yet. Download or clone https://github.com/STEPBible/STEPBible-Data \
     and run: bible-rs strong import <dir>";

/// The folders of a source folder that hold the files: itself and, in a clone of STEPBible-Data,
/// the two with the current files (not `Older Formats`).
const FOLDERS: [&str; 3] = ["", "Translators Amalgamated OT+NT", "Lexicons"];

/// `<data>/strongs/stepbible.strongs.zst`.
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("strongs").join("stepbible.strongs.zst")
}

/// The imported words and lexicon, else the bundled ones.
pub fn load(data_dir: &Path) -> Option<Result<Strongs>> {
    Some(crate::packs::load(&path(data_dir), crate::packs::STRONGS, Strongs::decode))
}

/// The Strong's data and the index of the original-words source of Similar built on it, each
/// loaded once on first use and shared by the Original Words and the Related panels (one decode).
#[derive(Default)]
pub struct Shared {
    /// Read on first use: `None` inside when there is none.
    data: Option<Option<Result<Arc<Strongs>, String>>>,
    index: Option<Arc<OrigIndex>>,
    /// When the imported file the data was read with was last changed (`None`: there was none).
    read_at: Option<SystemTime>,
    /// Whether to look for data imported since `data` was read, on the next use.
    again: bool,
    /// How many times the data was read.
    loads: usize,
}

impl Shared {
    /// On the next use, read the data again if it was imported or changed since.
    pub fn look_again(&mut self) {
        self.again = true;
    }

    /// The data, read now if it has not been.
    pub fn strongs(&mut self, data_dir: &Path) -> Option<&Result<Arc<Strongs>, String>> {
        if std::mem::take(&mut self.again) && crate::xrefs_cli::modified(&path(data_dir)) != self.read_at {
            self.data = None;
        }
        if self.data.is_none() {
            self.loads += 1;
            self.index = None;
            self.read_at = crate::xrefs_cli::modified(&path(data_dir));
            self.data = Some(load(data_dir).map(|r| r.map(Arc::new).map_err(|e| e.to_string())));
        }
        self.data.as_ref()?.as_ref()
    }

    /// The data and the index of its original words, which is built on the first call. `None`
    /// when there is no readable data: Similar then works without the original words.
    pub fn original(&mut self, data_dir: &Path) -> Option<(Arc<Strongs>, Arc<OrigIndex>)> {
        let Some(Ok(strongs)) = self.strongs(data_dir) else { return None };
        let strongs = Arc::clone(strongs);
        let index = self.index.get_or_insert_with(|| Arc::new(OrigIndex::new(&strongs)));
        Some((strongs, Arc::clone(index)))
    }

    /// How many times the data was read from disk or the bundle.
    pub fn loads(&self) -> usize {
        self.loads
    }
}

/// The text files in `dir` whose names start with `prefix`, by name.
fn sources(dir: &Path, prefix: &str) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for folder in FOLDERS {
        let Ok(entries) = std::fs::read_dir(dir.join(folder)) else { continue };
        for entry in entries {
            let file = entry?.path();
            let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if name.starts_with(prefix) && name.ends_with(".txt") {
                found.push(file);
            }
        }
    }
    if found.is_empty() {
        bail!("no {prefix}*.txt file in {}", dir.display());
    }
    found.sort();
    Ok(found)
}

/// `bible-rs strong import <dir>`.
fn import(dir: &Path, data_dir: &Path) -> Result<()> {
    let mut builder = Builder::default();
    for prefix in ["TAHOT", "TAGNT", "TBESH", "TBESG"] {
        for file in sources(dir, prefix)? {
            let text = std::fs::read_to_string(&file).with_context(|| file.display().to_string())?;
            if prefix.starts_with("TA") {
                builder.words(&text);
            } else {
                builder.lexicon(&text);
            }
        }
    }
    let s = builder.finish();
    if s.word_count() == 0 || s.entry_count() == 0 {
        bail!("no words or no lexicon entries in {}", dir.display());
    }
    let out = path(data_dir);
    std::fs::create_dir_all(out.parent().expect("has a parent"))?;
    let tmp = out.with_extension("tmp");
    std::fs::write(&tmp, s.encode()?).with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, &out).with_context(|| out.display().to_string())?;
    println!(
        "Imported {} words in {} verses and {} lexicon entries ({ATTRIBUTION})",
        s.word_count(),
        s.verse_count(),
        s.entry_count()
    );
    println!("Stored in {}", out.display());
    Ok(())
}

/// One line for a word: as written, transliteration, translation, then each number with its
/// dictionary form and short meaning.
fn word_line(s: &Strongs, w: &Word) -> String {
    let numbers: Vec<String> = w
        .numbers
        .iter()
        .map(|&n| match s.entry(n) {
            Some(e) => format!("{n}  {}: {}", e.lemma, e.gloss),
            None => n.to_string(),
        })
        .collect();
    let mut line = format!("{}  {}  {}", w.surface, w.translit, w.gloss);
    if !numbers.is_empty() {
        line = format!("{line}  {}", numbers.join(" + "));
    }
    line
}

fn text_of(t: &Translation, v: VerseRef) -> String {
    t.find(v).map(|v| v.plain_text()).unwrap_or_default()
}

/// The original words of `v`, a reference in `t`: where the translation joins verses, the words
/// of all of them go with its text.
pub(crate) fn verse_words<'a>(s: &'a Strongs, t: &Translation, v: VerseRef) -> Vec<&'a Word> {
    let numbers = t.find(v).map_or(v.verse..=v.verse, |view| view.number..=view.number_end);
    numbers.flat_map(|n| s.words(VerseRef::new(v.book, v.chapter, n))).collect()
}

/// A verse's reference and text in `t`, then its original words in order.
fn verse_listing(s: &Strongs, t: &Translation, v: VerseRef) -> String {
    let mut out = format!("{} ({})\n{}\n\n", ref_label(&t.meta, v), t.meta.abbrev, text_of(t, v));
    let words = verse_words(s, t, v);
    if words.is_empty() {
        out.push_str("No original words for this verse.\n");
    }
    for w in words {
        out.push_str(&word_line(s, w));
        out.push('\n');
    }
    format!("{out}\n{ATTRIBUTION}\n")
}

/// The lexicon entries a number finds, then up to `limit` of the verses where it occurs.
fn number_listing(s: &Strongs, t: &Translation, query: Number, limit: usize) -> String {
    let query = s.canonical(query);
    let mut out = String::new();
    let entries = s.entries(query);
    if entries.is_empty() {
        out.push_str(&format!("No lexicon entry for {query}.\n\n"));
    }
    for e in entries {
        out.push_str(&format!("{}  {}  {}  {}\n", e.number, e.lemma, e.translit, e.gloss));
        for line in e.definition.lines() {
            out.push_str(&format!("    {line}\n"));
        }
        out.push('\n');
    }
    let verses = s.occurrences(query);
    let noun = if verses.len() == 1 { "verse" } else { "verses" };
    out.push_str(&format!("{} {noun} with {query} ({})", verses.len(), t.meta.abbrev));
    if verses.len() > limit {
        out.push_str(&format!(", the first {limit}"));
    }
    out.push_str(":\n");
    for &v in verses.iter().take(limit) {
        out.push_str(&format!("{:<22} {}\n", ref_label(&t.meta, v), text_of(t, v)));
    }
    format!("{out}\n{ATTRIBUTION}\n")
}

/// `bible-rs strong import <dir>`, `bible-rs strong "<reference>"|<number> [-t <id>] [--limit 50]`.
pub fn strong(rest: &[String], data_dir: &Path) -> Result<()> {
    let usage = "usage: bible-rs strong \"<reference>\"|<number> [-t <id>] [--limit 50]\n\
                 \x20      bible-rs strong import <dir>";
    if rest.first().is_some_and(|a| a == "import") {
        let Some(dir) = rest.get(1) else { bail!(usage) };
        return import(Path::new(dir), data_dir);
    }
    let flag = |name: &str| rest.iter().position(|a| a == name).and_then(|i| rest.get(i + 1)).cloned();
    const VALUED: [&str; 3] = ["-t", "--translation", "--limit"];
    let mut words = Vec::new();
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if VALUED.contains(&a.as_str()) {
            if it.next().is_none() {
                bail!("{a} needs a value");
            }
        } else if a.starts_with('-') {
            bail!("unknown option {a}");
        } else {
            words.push(a.as_str());
        }
    }
    let input = words.join(" ");
    if input.is_empty() {
        bail!(usage);
    }
    let lib = bible_core::library::Library::open(data_dir, std::sync::Arc::new(|| {}));
    let id = flag("--translation").or_else(|| flag("-t")).unwrap_or_else(|| "kjv".into());
    if !lib.contains(&id) {
        bail!("no translation {id:?} (see bible-rs list)");
    }
    let limit: usize = match flag("--limit") {
        Some(l) => l.parse().with_context(|| format!("--limit takes a number, not {l:?}"))?,
        None => LIMIT,
    };
    let t = lib.load(&id)?;
    let number = Number::parse(&input);
    let verse = match number {
        Some(_) => None,
        None => {
            let r = bible_core::reference::parse_named(&input, |b| t.meta.ref_name(b))
                .with_context(|| format!("not a reference or a Strong's number: {input:?}"))?;
            if r.verse.is_none() || r.verse_end.is_some() {
                bail!("give one verse, such as \"John 3:16\"");
            }
            Some(r.verse_ref())
        }
    };
    let Some(s) = load(data_dir) else {
        println!("{HOW_TO_IMPORT}");
        return Ok(());
    };
    let s = s.context("reading the Strong's data")?;
    if let Some(number) = number {
        print!("{}", number_listing(&s, &t, number, limit));
    } else if let Some(v) = verse {
        print!("{}", verse_listing(&s, &t, v));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bible_core::books::BookId;
    use bible_core::model::{TranslationBuilder, TranslationMeta};
    use bible_core::strongs::Builder;

    // A few rows of STEPBible-Data (TAGNT and TBESG, cut down), © Tyndale House Cambridge /
    // STEPBible.org, CC BY 4.0.
    const WORDS: &str = concat!(
        "Mat.1.1#03=NKO\tἸησοῦ (Iēsou)\tof Jesus\tG2424G=N-GSM-P\t-\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
        "Jhn.3.16#03=NKO\tἠγάπησεν (ēgapēsen)\tloved\tG0025=V-AAI-3S\t-\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
        "Jhn.3.16#05=NKO\tθεὸς (theos)\tGod\tG2316=N-NSM-T\t-\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
        "Jhn.11.35#02=NKO\tἸησοῦς. (Iēsous)\tJesus.\tG2424G=N-NSM-P\t-\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
    );
    const LEXICON: &str = concat!(
        "G0025\tG0025 =\tG0025\tἀγαπάω\tagapaō\tG:V\tto love\t<b>ἀγαπάω</b><BR />to love\n",
        "G2424\tG2424G =\tG2424G\tἸησοῦς\tIēsous\tN:N-M-P\tJesus\tJESUS\n",
        "G2424\tG2424H = a Name of\tG0912\tἸησοῦς\tIēsous\tN:N-M-P\tJesus\tBarabbas\n",
    );

    // Public-domain text (the King James Version) under a Finnish language code, for the names.
    fn translation() -> Translation {
        let meta = TranslationMeta {
            id: "test".into(),
            abbrev: "TST".into(),
            language: "fi".into(),
            ..TranslationMeta::default()
        };
        let mut b = TranslationBuilder::new(meta);
        b.begin_book(BookId(39));
        b.begin_chapter(1);
        b.begin_verse(1, 1);
        b.text("The book of the generation of Jesus Christ, the son of David, the son of Abraham.");
        b.begin_book(BookId(42));
        b.begin_chapter(3);
        b.begin_verse(16, 16);
        b.text("For God so loved the world, that he gave his only begotten Son.");
        b.begin_chapter(11);
        b.begin_verse(35, 35);
        b.text("Jesus wept.");
        b.finish()
    }

    #[test]
    fn an_unknown_translation_or_a_limit_that_is_no_number_is_an_error() {
        let dir = std::env::temp_dir().join(format!("bible-rs-strong-options-{}", std::process::id()));
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let e = strong(&args(&["G25", "-t", "wbe"]), &dir).unwrap_err().to_string();
        assert!(e.contains("\"wbe\""), "{e}");
        let e = strong(&args(&["G25", "--limit", "two"]), &dir).unwrap_err().to_string();
        assert!(e.contains("\"two\""), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_option_without_a_value_or_an_unknown_option_is_an_error() {
        let dir = std::env::temp_dir().join(format!("bible-rs-strong-missing-{}", std::process::id()));
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for a in [&["G25", "--limit"][..], &["G25", "-t"], &["G25", "--translation"]] {
            let e = strong(&args(a), &dir).unwrap_err().to_string();
            assert!(e.contains("needs a value"), "{a:?}: {e}");
        }
        let e = strong(&args(&["G25", "--lmit", "5"]), &dir).unwrap_err().to_string();
        assert!(e.contains("unknown option --lmit"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reference_printed_in_finnish_reads_back() {
        let dir = std::env::temp_dir().join(format!("bible-rs-strong-finnish-{}", std::process::id()));
        // KR38 (public domain) prints Genesis as "1. Moos.".
        assert!(strong(&["-t", "kr38", "1. Moos. 1:1"].map(String::from), &dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn strongs() -> Strongs {
        let mut b = Builder::default();
        b.words(WORDS);
        b.lexicon(LEXICON);
        b.finish()
    }

    #[test]
    fn a_verse_lists_its_words_in_order() {
        let john = VerseRef::new(BookId(42), 3, 16);
        assert_eq!(
            verse_listing(&strongs(), &translation(), john),
            format!(
                "Joh. 3:16 (TST)\n\
                 For God so loved the world, that he gave his only begotten Son.\n\n\
                 ἠγάπησεν  ēgapēsen  loved  G0025  ἀγαπάω: to love\n\
                 θεὸς  theos  God  G2316\n\n\
                 {ATTRIBUTION}\n"
            )
        );
    }

    #[test]
    fn a_number_lists_its_entries_and_verses() {
        let (s, t) = (strongs(), translation());
        let jesus = Number::parse("G2424").unwrap();
        assert_eq!(
            number_listing(&s, &t, jesus, 1),
            format!(
                "G2424G  Ἰησοῦς  Iēsous  Jesus\n    JESUS\n\n\
                 G2424H  Ἰησοῦς  Iēsous  Jesus\n    Barabbas\n\n\
                 2 verses with G2424 (TST), the first 1:\n\
                 Matt. 1:1              The book of the generation of Jesus Christ, the son of David, the son of Abraham.\n\n\
                 {ATTRIBUTION}\n"
            )
        );
        let love = number_listing(&s, &t, Number::parse("g25").unwrap(), 20);
        assert!(love.starts_with("G0025  ἀγαπάω  agapaō  to love\n    ἀγαπάω\n    to love\n\n"), "{love}");
        assert!(
            love.contains("1 verse with G0025 (TST):\nJoh. 3:16              For God so loved"),
            "{love}"
        );
    }
}

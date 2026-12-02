//! "Similar" verses ([`bible_core::similar`]), precomputed with a sentence model by
//! `scripts/similar-verses.py`, which needs no model in the app. Those of KR38 and WEB are
//! bundled ([`crate::packs`]); a reader's own module of the same translation replaces the bundled
//! one, and a module of another translation adds a source ([`load`]):
//!
//! ```text
//! bible-rs similar export -t kr38 > kr38.jsonl        (one {"key","ref","text"} per verse)
//! uv run scripts/similar-verses.py kr38.jsonl similar.tsv [--model NAME]   (NAME: a key of its MODELS)
//! bible-rs similar import similar.tsv                 (into <data>/similar/<translation>.similar.zst)
//! ```
//!
//! Only a public-domain text is exported: the module is derived from the text it was computed on.
//! KR38's psalm titles are left out, or titles would come out as each other's nearest verses.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use bible_core::books::BookId;
use bible_core::library::Library;
use bible_core::model::{MarkKind, VerseView};
use bible_core::similar::Similar;
use bible_core::similar_panel::{Original, Row, Source, panel_list, source_label};
use bible_core::{Translation, VerseRef};

use crate::ref_label::ref_label;

/// Translations whose text must never go to the tool (personal-use only).
const NOT_EXPORTED: &[&str] = &["kr92"];

/// The translation that prints a psalm's title as the opening of verse 1, with no mark on it.
const TITLE_IN_VERSE_1: &str = "kr38";

/// For the reader who has no module yet.
pub const HOW_TO_BUILD: &str = "No similar verses yet. Build them: bible-rs similar export -t kr38 > kr38.jsonl; \
     uv run scripts/similar-verses.py kr38.jsonl similar.tsv; bible-rs similar import similar.tsv";

/// `<data>/similar/`.
pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("similar")
}

/// The modules in `<data>/similar/`, by path, with when each was last changed: an import adds or
/// replaces one, so the panel compares this to see whether to read them again.
pub fn files(data_dir: &Path) -> Vec<(PathBuf, Option<SystemTime>)> {
    let mut files: Vec<(PathBuf, Option<SystemTime>)> = std::fs::read_dir(dir(data_dir))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".similar.zst"))
        .map(|p| {
            let at = crate::xrefs_cli::modified(&p);
            (p, at)
        })
        .collect();
    files.sort();
    files
}

/// The sources of "Similar": one module per translation ID (spec §9), and the modules that could
/// not be read.
#[derive(Debug, Default)]
pub struct Loaded {
    /// The bundled IDs first (`kr38`, `web`), then the reader's other IDs in order of ID.
    pub sources: Vec<Similar>,
    /// File names of modules in the data folder that could not be read, in order of path.
    pub skipped: Vec<String>,
}

/// The module of each translation ID: the readable `<data>/similar/<id>.similar.zst`, else the
/// first readable other file that declares the ID (by sorted path), else the bundled pack. Every
/// ID found is a source. `None` when there is no source at all.
pub fn load(data_dir: &Path) -> Option<Result<Loaded>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir(data_dir))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".similar.zst"))
        .collect();
    files.sort();
    let mut loaded = Loaded::default();
    // (file name, module) of every readable file, in order of path; a module moves out once used.
    let mut readable: Vec<(String, Option<Similar>)> = Vec::new();
    for path in &files {
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match std::fs::read(path).ok().and_then(|bytes| Similar::decode(&bytes).ok()) {
            Some(s) => readable.push((name, Some(s))),
            None => loaded.skipped.push(name),
        }
    }
    let declares = |m: &Option<Similar>, id: &str| m.as_ref().is_some_and(|s| s.translation == id);
    let mut ids: Vec<String> = crate::packs::SIMILAR_PACKS.iter().map(|&(id, _)| id.to_string()).collect();
    let mut own: Vec<String> =
        readable.iter().filter_map(|(_, s)| Some(s.as_ref()?.translation.clone())).collect();
    own.sort();
    own.dedup();
    let extra: Vec<String> = own.into_iter().filter(|id| !ids.contains(id)).collect();
    ids.extend(extra);
    for id in ids {
        let canonical = format!("{id}.similar.zst");
        let at = readable
            .iter()
            .position(|(name, m)| *name == canonical && declares(m, &id))
            .or_else(|| readable.iter().position(|(_, m)| declares(m, &id)));
        if let Some(s) = at.and_then(|i| readable[i].1.take()) {
            loaded.sources.push(s);
        } else if let Some(&(_, bytes)) = crate::packs::SIMILAR_PACKS.iter().find(|&&(b, _)| b == id) {
            match Similar::decode(bytes) {
                Ok(s) => loaded.sources.push(s),
                Err(e) => return Some(Err(e.context(format!("the bundled {id} similar verses")))),
            }
        }
    }
    (!loaded.sources.is_empty()).then_some(Ok(loaded))
}

/// The note naming the modules that could not be read, for the panel and `bible-rs related`.
pub fn skipped_note(skipped: &[String]) -> Option<String> {
    (!skipped.is_empty()).then(|| format!("Couldn't read: {}", skipped.join(", ")))
}

/// The footnote under the list: "Similar: <model> on <translation>".
pub fn attribution(s: &Similar) -> String {
    format!("Similar: {} on {}", s.model, s.translation)
}

/// The abbreviation of a bundled translation (`WEB`, `KR38`), for the tag of its source.
pub fn bundled_abbrev(id: &str) -> Option<String> {
    Some(bible_core::format::read_meta(bible_core::bundled::bytes(id)?).ok()?.abbrev)
}

impl Loaded {
    /// The fused list for `v` shown in `t` (see [`bible_core::similar_panel::panel_list`]); a
    /// source is tagged with `abbrev` of its translation ID, else the ID in capitals.
    pub fn list(
        &self,
        t: &Translation,
        v: VerseRef,
        shown: &[u32],
        abbrev: &dyn Fn(&str) -> Option<String>,
        orig: Option<Original<'_>>,
    ) -> Vec<Row> {
        let labels: Vec<String> = self
            .sources
            .iter()
            .map(|s| source_label(&s.translation, abbrev(&s.translation).as_deref()))
            .collect();
        let sources: Vec<Source<'_>> =
            self.sources.iter().zip(&labels).map(|(similar, label)| Source { similar, label }).collect();
        panel_list(t, v, shown, &sources, orig)
    }
}

/// The "Similar" part of `bible-rs related`, as printed: a header naming each source (and the
/// STEPBible data when the original words took part), then a row per verse near `v` in meaning,
/// those in `shown` left out: its tags (the sources that ranked it), then the text, and for a row
/// the original words ranked, a line with the words it shares with `v`.
pub fn similar_text(
    data_dir: &Path,
    t: &Translation,
    v: VerseRef,
    shown: &[u32],
    limit: usize,
    text: impl Fn(&[u32]) -> String,
) -> Result<String> {
    let Some(loaded) = load(data_dir) else { return Ok(format!("\n{HOW_TO_BUILD}\n")) };
    let loaded = loaded.context("reading the similar verses")?;
    let orig = crate::strongs_cli::Shared::default().original(data_dir);
    let original = orig.as_ref().map(|(strongs, index)| Original { strongs, index });
    let list = loaded.list(t, v, shown, &bundled_abbrev, original);
    let mut credits: Vec<String> = loaded.sources.iter().map(attribution).collect();
    if orig.is_some() {
        credits.push(crate::strongs_cli::ATTRIBUTION.to_string());
    }
    Ok(list_text(t, v, &list, &credits, &loaded.skipped, limit, text))
}

/// The header and rows of [`similar_text`], once the list is fused.
fn list_text(
    t: &Translation,
    v: VerseRef,
    list: &[Row],
    credits: &[String],
    skipped: &[String],
    limit: usize,
    text: impl Fn(&[u32]) -> String,
) -> String {
    let at = ref_label(&t.meta, v);
    let mut out = format!("\n{} similar to {at} ({}) · {}\n", list.len(), t.meta.abbrev, credits.join(" · "));
    if let Some(note) = skipped_note(skipped) {
        out += &format!("{note}\n");
    }
    for row in list.iter().take(limit) {
        let Some(view) = t.verse_view(row.verse) else { continue };
        let at = ref_label(&t.meta, view.reference());
        out += &format!("{at:<22} {:<22} {}\n", row.tags.join(" · "), text(&[row.verse]));
        if !row.shared.is_empty() {
            out += &format!("{:<22} shared words: {}\n", "", shared_words(row));
        }
    }
    out
}

/// The words a row shares with the verse, each as the lemma with its transliteration in
/// parentheses when it has one (a terminal can show the lemma, as the panel's fonts can't).
fn shared_words(row: &Row) -> String {
    let translit = row.shared_translit.iter().map(String::as_str).chain(std::iter::repeat(""));
    let words: Vec<String> = row
        .shared
        .iter()
        .zip(translit)
        .map(|(lemma, t)| if t.is_empty() { lemma.clone() } else { format!("{lemma} ({t})") })
        .collect();
    words.join(" · ")
}

/// Prints [`similar_text`].
pub fn print_similar(
    data_dir: &Path,
    t: &Translation,
    v: VerseRef,
    shown: &[u32],
    limit: usize,
    text: impl Fn(&[u32]) -> String,
) -> Result<()> {
    print!("{}", similar_text(data_dir, t, v, shown, limit, text)?);
    Ok(())
}

/// `bible-rs similar export -t <id>` | `bible-rs similar import <tsv>`.
pub fn similar(rest: &[String], data_dir: &Path) -> Result<()> {
    let usage =
        "usage: bible-rs similar export -t <id> > verses.jsonl | bible-rs similar import <similar.tsv>";
    match (rest.first().map(String::as_str), rest.get(1)) {
        (Some("export"), _) => export(rest, data_dir, std::io::stdout().lock()),
        (Some("import"), Some(file)) => import(file, data_dir),
        _ => bail!(usage),
    }
}

/// The verses of `-t <id>` as JSON lines, written to `out`.
fn export(rest: &[String], data_dir: &Path, out: impl Write) -> Result<()> {
    let id = rest
        .iter()
        .position(|a| a == "-t")
        .and_then(|i| rest.get(i + 1))
        .context("which translation? -t <id>")?;
    if NOT_EXPORTED.contains(&id.as_str()) {
        bail!("{id} is for personal use only; its text is not exported");
    }
    let lib = Library::open(data_dir, std::sync::Arc::new(|| {}));
    let t = lib.load(id)?;
    let marked = lib.load("kjv")?;
    let mut out = std::io::BufWriter::new(out);
    for i in 0..t.verse_count() as u32 {
        let Some(v) = t.verse_view(i) else { continue };
        let r = v.reference();
        let text = embedded_text(&t, &v, &marked);
        if text.is_empty() {
            continue;
        }
        let line = serde_json::json!({ "key": r.key(), "ref": r.to_string(), "text": text });
        writeln!(out, "{line}")?;
    }
    // Dropping the buffer would lose a failure to write its last part.
    out.flush()?;
    Ok(())
}

/// The text of `v` to embed, empty when there is nothing but a title. A title kept as a mark is
/// not part of the text. For KR38, `marked` (the KJV) says which psalms have a title, and the cut
/// is by sentences, checked against that text alone.
fn embedded_text(t: &Translation, v: &VerseView<'_>, marked: &Translation) -> String {
    let text = v.plain_text();
    let r = v.reference();
    let has_title = |v: VerseView<'_>| v.marks.iter().any(|m| m.kind == MarkKind::PsalmTitle);
    if t.id() != TITLE_IN_VERSE_1
        || r.book != BookId::PSALMS
        || r.verse != 1
        || has_title(*v)
        || !marked.find(r).is_some_and(has_title)
    {
        return text;
    }
    // The title is the first sentence, with two exceptions.
    let (sentences, lead_in) = match r.chapter {
        18 => (1, "Hän sanoi: "),
        56 => (2, ""),
        _ => (1, ""),
    };
    let mut rest = text.as_str();
    for _ in 0..sentences {
        rest = rest.split_once(". ").map_or("", |(_, after)| after);
    }
    rest.strip_prefix(lead_in).unwrap_or(rest).to_string()
}

fn import(file: &str, data_dir: &Path) -> Result<()> {
    let text = std::fs::read_to_string(file).with_context(|| file.to_string())?;
    let s = Similar::parse(&text)?;
    let id = bible_core::library::file_name_id(&s.translation)?;
    let out = dir(data_dir).join(format!("{id}.similar.zst"));
    std::fs::create_dir_all(dir(data_dir))?;
    let tmp = out.with_extension("tmp");
    std::fs::write(&tmp, s.encode()?).with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, &out).with_context(|| out.display().to_string())?;
    println!("Imported {} similar-verse pairs ({})", s.len(), attribution(&s));
    println!("Stored in {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bible_core::books::BookId;

    /// Takes `left` bytes, then fails, as a pipe whose reader has gone does.
    struct FailsAfter {
        left: usize,
    }

    impl Write for FailsAfter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if buf.len() > self.left {
                return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
            }
            self.left -= buf.len();
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn an_export_whose_last_write_fails_is_an_error() {
        let dir = std::env::temp_dir().join(format!("bible-rs-similar-export-{}", std::process::id()));
        let args = ["export", "-t", "kjv"].map(String::from);
        let mut all = Vec::new();
        export(&args, &dir, &mut all).unwrap();
        assert!(export(&args, &dir, FailsAfter { left: all.len() - 1 }).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
    use bible_core::model::{MarkKind, TranslationBuilder, TranslationMeta};

    /// A one-verse translation with a verse to list.
    fn genesis_1_1() -> Translation {
        let mut b = TranslationBuilder::new(TranslationMeta { id: "kjv".into(), ..Default::default() });
        b.begin_book(BookId::GENESIS);
        b.begin_chapter(1);
        b.begin_verse(1, 1);
        b.text("In the beginning.");
        b.finish()
    }

    fn row_with(shared: &[&str], translit: &[&str]) -> Row {
        Row {
            verse: 0,
            score: 1.0,
            tags: vec!["WEB".into()],
            shared: shared.iter().map(|s| s.to_string()).collect(),
            shared_translit: translit.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn listed(skipped: &[String], rows: &[Row]) -> String {
        let t = genesis_1_1();
        let v = t.verse_view(0).unwrap().reference();
        list_text(&t, v, rows, &["Similar: m on kjv".to_string()], skipped, 10, |_| "text".into())
    }

    #[test]
    fn related_prints_each_shared_word_with_its_transliteration() {
        let out = listed(&[], &[row_with(&["אהב", "λόγος", "x"], &["ʼahav", "logos", ""])]);
        assert!(out.contains("shared words: אהב (ʼahav) · λόγος (logos) · x\n"), "{out}");
    }

    #[test]
    fn skipped_modules_are_named_in_the_note() {
        assert_eq!(skipped_note(&[]), None);
        let two = ["asv.similar.zst".to_string(), "x.similar.zst".to_string()];
        assert_eq!(skipped_note(&two).as_deref(), Some("Couldn't read: asv.similar.zst, x.similar.zst"));
    }

    #[test]
    fn related_names_the_modules_it_could_not_read() {
        let two = ["asv.similar.zst".to_string(), "x.similar.zst".to_string()];
        let out = listed(&two, &[row_with(&[], &[])]);
        assert!(out.contains("Couldn't read: asv.similar.zst, x.similar.zst\n"), "{out}");
        assert!(!listed(&[], &[row_with(&[], &[])]).contains("Couldn't read"));
    }

    /// A translation of psalm openings: (psalm, title kept as a mark, text of verse 1).
    fn psalms(id: &str, openings: &[(u32, Option<&str>, &str)]) -> Translation {
        let mut b = TranslationBuilder::new(TranslationMeta { id: id.into(), ..Default::default() });
        b.begin_book(BookId::PSALMS);
        for &(psalm, title, text) in openings {
            b.begin_chapter(psalm);
            if let Some(title) = title {
                b.heading(MarkKind::PsalmTitle, 0, title);
            }
            b.begin_verse(1, 1);
            b.text(text);
        }
        b.finish()
    }

    fn embedded(t: &Translation, marked: &Translation) -> Vec<String> {
        (0..t.verse_count() as u32).map(|i| embedded_text(t, &t.verse_view(i).unwrap(), marked)).collect()
    }

    #[test]
    fn export_omits_the_psalm_title_kr38_prints_in_verse_1() {
        let title = Some("A Psalm of David.");
        let marked = psalms(
            "kjv",
            &[
                (1, None, "a"),
                (13, title, "b"),
                (18, title, "c"),
                (23, title, "d"),
                (56, title, "e"),
                (98, title, "f"),
            ],
        );
        let openings = [
            (1, None, "Autuas se mies. Hän on kuin puu."),
            (13, Some("Daavidin virsi."), "Kuinka kauan, Herra. Kuinka kauan?"),
            (18, None, "Daavidin virsi Saulin kädestä. Hän sanoi: Sydämestäni minä rakastan sinua."),
            (23, None, "Daavidin virsi. Herra on minun paimeneni. Ei minulta mitään puutu."),
            (
                56,
                None,
                "Veisataan kuin: \"Mykkä kyyhkynen\". Daavidin laulu Gatissa. Jumala, ole armollinen.",
            ),
            (98, None, "Virsi."),
        ];

        assert_eq!(
            embedded(&psalms("kr38", &openings), &marked),
            [
                "Autuas se mies. Hän on kuin puu.",
                "Kuinka kauan, Herra. Kuinka kauan?",
                "Sydämestäni minä rakastan sinua.",
                "Herra on minun paimeneni. Ei minulta mitään puutu.",
                "Jumala, ole armollinen.",
                "",
            ]
        );
        // The rule is verified for KR38 only: other texts go out as they are.
        assert_eq!(embedded(&psalms("other", &openings), &marked), openings.map(|(_, _, text)| text));
    }
    #[test]
    fn import_refuses_a_translation_id_that_is_not_a_plain_file_name() {
        let root = std::env::temp_dir().join(format!("bible-rs-similar-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        for id in ["../escaped", "/abs"] {
            let tsv = root.join("pairs.tsv");
            std::fs::write(&tsv, format!("# model: m\n# translation: {id}\n2753296\t3998729\t0.9\n"))
                .unwrap();
            let err = import(tsv.to_str().unwrap(), &data).expect_err(id);
            assert!(err.to_string().contains("file name"), "{id}: {err:#}");
        }
        assert!(!root.join("escaped.similar.zst").exists(), "nothing written beside the data folder");
        let _ = std::fs::remove_dir_all(&root);
    }
}

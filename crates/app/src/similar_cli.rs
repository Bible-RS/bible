//! "Similar" verses ([`bible_core::similar`]), precomputed with a sentence model by
//! `scripts/similar-verses.py`, which needs no model in the app. Those of KR38 are bundled
//! ([`crate::packs`]); a reader's own replace them:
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

/// The first module in the data folder that can be read, else the bundled one.
pub fn load(data_dir: &Path) -> Option<Result<Similar>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir(data_dir))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".similar.zst"))
        .collect();
    files.sort();
    let own = files.iter().find_map(|p| Similar::decode(&std::fs::read(p).ok()?).ok());
    Some(own.map_or_else(|| Similar::decode(crate::packs::SIMILAR), Ok))
}

/// The footnote under the list: "Similar: <model> on <translation>".
pub fn attribution(s: &Similar) -> String {
    format!("Similar: {} on {}", s.model, s.translation)
}

/// The "Similar" part of `bible-rs related`: verses near `v` in meaning, those in `shown` left out.
pub fn print_similar(
    data_dir: &Path,
    t: &Translation,
    v: VerseRef,
    shown: &[u32],
    limit: usize,
    text: impl Fn(&[u32]) -> String,
) -> Result<()> {
    let Some(s) = load(data_dir) else {
        println!("\n{HOW_TO_BUILD}");
        return Ok(());
    };
    let s = s.context("reading the similar verses")?;
    let list = s.related(t, v, shown);
    let at = ref_label(&t.meta, v);
    println!("\n{} similar to {at} ({}) · {}", list.len(), t.meta.abbrev, attribution(&s));
    for sv in list.iter().take(limit) {
        let Some(view) = t.verse_view(sv.verse) else { continue };
        let at = ref_label(&t.meta, view.reference());
        println!("{at:<22} {:>5.2}  {}", sv.pair.score, text(&[sv.verse]));
    }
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

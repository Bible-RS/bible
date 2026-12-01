//! "Similar" verses ([`bible_core::similar`]), precomputed with a sentence model by
//! `scripts/similar-verses.py`, which needs no model in the app:
//!
//! ```text
//! bible-rs similar export -t kr38 > verses.jsonl      (one {"key","ref","text"} per verse)
//! uv run scripts/similar-verses.py verses.jsonl similar.tsv
//! bible-rs similar import similar.tsv                 (into <data>/similar/<translation>.similar.zst)
//! ```
//!
//! Only a public-domain text is exported: the module is derived from the text it was computed on.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use bible_core::library::Library;
use bible_core::similar::Similar;
use bible_core::{Translation, VerseRef};

/// Translations whose text must never go to the tool (personal-use only).
const NOT_EXPORTED: &[&str] = &["kr92"];

/// For the reader who has no module yet.
pub const HOW_TO_BUILD: &str = "No similar verses yet. Build them: bible-rs similar export -t kr38 > verses.jsonl; \
     uv run scripts/similar-verses.py verses.jsonl similar.tsv; bible-rs similar import similar.tsv";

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

/// The first module in the data folder; `None` when there is none.
pub fn load(data_dir: &Path) -> Option<Result<Similar>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir(data_dir))
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".similar.zst"))
        .collect();
    files.sort();
    let bytes = std::fs::read(files.first()?).ok()?;
    Some(Similar::decode(&bytes))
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
    println!("\n{} similar to {v} ({}) · {}", list.len(), t.meta.abbrev, attribution(&s));
    for sv in list.iter().take(limit) {
        let Some(view) = t.verse_view(sv.verse) else { continue };
        let at =
            format!("{} {}:{}", t.meta.ref_name(view.chapter.book()), view.chapter.chapter(), view.number);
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
    let mut out = std::io::BufWriter::new(out);
    for i in 0..t.verse_count() as u32 {
        let Some(v) = t.verse_view(i) else { continue };
        let r = v.reference();
        let line = serde_json::json!({ "key": r.key(), "ref": r.to_string(), "text": v.plain_text() });
        writeln!(out, "{line}")?;
    }
    // Dropping the buffer would lose a failure to write its last part.
    out.flush()?;
    Ok(())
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

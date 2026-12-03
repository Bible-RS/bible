//! Cross-references from OpenBible.info ([`bible_core::xrefs`]): bundled with the app
//! ([`crate::packs`]) and updated by `bible-rs xrefs import <zip>`, which stores them in the data
//! folder. `bible-rs related "<reference>"` lists a verse's related verses, and the reader's
//! "Related verses" panel ([`crate::related_panel`]) reads the same data.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use bible_core::TranslationMeta;
use bible_core::xrefs::{Xref, Xrefs};

/// Shown with every list of related verses.
pub const ATTRIBUTION: &str = "Cross-references: OpenBible.info, CC BY 4.0";
/// Where the data comes from, for the reader who has not imported it.
pub const HOW_TO_IMPORT: &str = "No cross-references yet. Download https://a.openbible.info/data/cross-references.zip \
     and run: bible-rs xrefs import <zip>";

/// `<data>/xrefs/openbible.xrefs.zst`.
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("xrefs").join("openbible.xrefs.zst")
}

/// The imported cross-references, else the bundled ones.
pub fn load(data_dir: &Path) -> Option<Result<Xrefs>> {
    Some(crate::packs::load(&path(data_dir), crate::packs::XREFS, Xrefs::decode))
}

/// When the file at `path` was last changed, `None` when there is none: an import replaces the
/// file, so a panel that read the data compares this to see whether to read it again.
pub fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// "John 3:16", "Rom 1:19–20", "Gen 1:31–2:3" in the translation's book names.
pub fn label(meta: &TranslationMeta, x: &Xref) -> String {
    let (a, b) = (x.to, x.to_end);
    let first = format!("{} {}:{}", meta.ref_name(a.book), a.chapter, a.verse);
    if b <= a {
        first
    } else if b.book != a.book {
        format!("{first}–{} {}:{}", meta.ref_name(b.book), b.chapter, b.verse)
    } else if b.chapter != a.chapter {
        format!("{first}–{}:{}", b.chapter, b.verse)
    } else {
        format!("{first}–{}", b.verse)
    }
}

/// `bible-rs xrefs import <zip>`.
pub fn xrefs(rest: &[String], data_dir: &Path) -> Result<()> {
    let usage = "usage: bible-rs xrefs import <cross-references.zip>";
    let (Some("import"), Some(zip)) = (rest.first().map(String::as_str), rest.get(1)) else { bail!(usage) };
    let bytes = std::fs::read(zip).with_context(|| zip.clone())?;
    let x = Xrefs::from_zip(&bytes)?;
    let out = path(data_dir);
    std::fs::create_dir_all(out.parent().expect("has a parent"))?;
    let tmp = out.with_extension("tmp");
    std::fs::write(&tmp, x.encode()?).with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, &out).with_context(|| out.display().to_string())?;
    println!("Imported {} cross-references ({ATTRIBUTION})", x.len());
    println!("Stored in {}", out.display());
    Ok(())
}

/// `bible-rs related "<reference>" [-t <id>] [--limit 20]`.
pub fn related(rest: &[String], data_dir: &Path) -> Result<()> {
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
    let lib = bible_core::library::Library::open(data_dir, std::sync::Arc::new(|| {}));
    let id = flag("--translation").or_else(|| flag("-t")).unwrap_or_else(|| "kjv".into());
    if !lib.contains(&id) {
        bail!("no translation {id:?} (see bible-rs list)");
    }
    let limit: usize = match flag("--limit") {
        Some(l) => l.parse().with_context(|| format!("--limit takes a number, not {l:?}"))?,
        None => 20,
    };
    let t = lib.load(&id)?;
    let r = bible_core::reference::parse_named(&input, |b| t.meta.ref_name(b))
        .with_context(|| format!("not a reference: {input:?}"))?;
    let text = |verses: &[u32]| -> String {
        let text: Vec<String> =
            verses.iter().filter_map(|&i| t.verse_view(i)).map(|v| v.plain_text()).collect();
        text.join(" ")
    };
    let mut shown = Vec::new();
    match load(data_dir) {
        None => println!("{HOW_TO_IMPORT}"),
        Some(x) => {
            let x = x.context("reading the cross-references")?;
            let list = x.related(&t, r.verse_ref());
            let at = crate::ref_label::ref_label(&t.meta, r.verse_ref());
            println!("{} related to {at} ({}) · {ATTRIBUTION}", list.len(), t.meta.abbrev);
            for rel in list.iter().take(limit) {
                println!("{:<22} {:>5}  {}", label(&t.meta, &rel.xref), rel.xref.votes, text(&rel.verses));
            }
            shown = list.iter().flat_map(|r| r.verses.iter().copied()).collect();
        }
    }
    crate::similar_cli::print_similar(data_dir, &t, r.verse_ref(), &shown, limit, text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_translation_or_a_limit_that_is_no_number_is_an_error() {
        let dir = std::env::temp_dir().join(format!("bible-rs-related-options-{}", std::process::id()));
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let e = related(&args(&["John 3:16", "-t", "wbe"]), &dir).unwrap_err().to_string();
        assert!(e.contains("\"wbe\""), "{e}");
        let e = related(&args(&["John 3:16", "--limit", "two"]), &dir).unwrap_err().to_string();
        assert!(e.contains("\"two\""), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_option_without_a_value_or_an_unknown_option_is_an_error() {
        let dir = std::env::temp_dir().join(format!("bible-rs-related-missing-{}", std::process::id()));
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for a in [&["John 3:16", "--limit"][..], &["John 3:16", "-t"], &["John 3:16", "--translation"]] {
            let e = related(&args(a), &dir).unwrap_err().to_string();
            assert!(e.contains("needs a value"), "{a:?}: {e}");
        }
        let e = related(&args(&["John 3:16", "--lmit", "5"]), &dir).unwrap_err().to_string();
        assert!(e.contains("unknown option --lmit"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reference_printed_in_finnish_reads_back() {
        let dir = std::env::temp_dir().join(format!("bible-rs-related-finnish-{}", std::process::id()));
        // KR38 (public domain) prints Genesis as "1. Moos.".
        assert!(related(&["-t", "kr38", "1. Moos. 1:1"].map(String::from), &dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

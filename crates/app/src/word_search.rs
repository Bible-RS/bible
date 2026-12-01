//! Word-form search from the command line: `bible-rs index <id>` builds a translation's search
//! module with the Voikko helper ([`crate::lang_voikko`]) and `bible-rs search` uses it when it
//! matches the translation's text (`--exact` skips it). KR38 has a bundled module
//! ([`crate::packs`]). See [`bible_core::lemma`].

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use bible_core::Translation;
use bible_core::lemma::{self, LemmaModule, LemmaQuery};
use bible_core::search::Scope;

use crate::lang_voikko::Analyzer;

/// `<data>/search/<id>.words.zst`, unless the ID is not a plain file name.
pub fn module_path(data_dir: &Path, id: &str) -> Result<PathBuf> {
    let id = bible_core::library::file_name_id(id)?;
    Ok(data_dir.join("search").join(format!("{id}.words.zst")))
}

/// A translation's module, if it has one.
pub enum Module {
    None,
    /// Built for other text: it must be rebuilt.
    Stale,
    Ready(Box<LemmaModule>),
}

/// The data folder's module if it matches `t`'s text, else for KR38 the bundled one if that does.
pub fn load(data_dir: &Path, t: &Translation) -> Module {
    let current = |bytes: &[u8]| LemmaModule::decode(bytes).ok().filter(|m| m.is_current(t));
    let own = module_path(data_dir, &t.meta.id).ok().and_then(|p| std::fs::read(p).ok());
    let bundled = || (t.meta.id == "kr38").then(|| current(crate::packs::KR38_WORDS)).flatten();
    match own.as_deref().and_then(current).or_else(bundled) {
        Some(m) => Module::Ready(Box::new(m)),
        None if own.is_some() => Module::Stale,
        None => Module::None,
    }
}

/// The query with the analyzer's base forms, when the helper runs; else the module's own lists.
pub fn analyzed_query(input: &str) -> (LemmaQuery, Option<String>) {
    let mut q = LemmaQuery::parse(input);
    let words = q.words_to_analyze();
    if words.is_empty() {
        return (q, None);
    }
    let note = match Analyzer::start()
        .map_err(|e| e.to_string())
        .and_then(|mut a| a.analyze(&words).map_err(|e| e.to_string()))
    {
        Ok(readings) => {
            for (w, r) in words.iter().zip(&readings) {
                q.set_readings(w, r);
            }
            None
        }
        Err(why) => Some(why),
    };
    (q, note)
}

/// `bible-rs index <id>`.
pub fn index(rest: &[String], data_dir: &Path) -> Result<()> {
    let id = rest.iter().find(|a| !a.starts_with('-')).context("usage: bible-rs index <translation>")?;
    let lib = bible_core::library::Library::open(data_dir, std::sync::Arc::new(|| {}));
    if !lib.contains(id) {
        bail!("no translation {id:?} (see bible-rs list)");
    }
    let path = module_path(data_dir, id)?;
    let t = lib.load(id)?;
    let started = Instant::now();
    let mut analyzer = Analyzer::start().map_err(|e| anyhow::anyhow!("{e}"))?;
    let forms = lemma::vocabulary(&t);
    let readings = analyzer.analyze(&forms)?;
    let unknown = readings.iter().filter(|r| r.is_empty()).count();
    let module = LemmaModule::build(&t, &analyzer.version, &forms, &readings);
    std::fs::create_dir_all(path.parent().expect("has a parent"))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, module.encode()?).with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, &path).with_context(|| path.display().to_string())?;
    println!(
        "Indexed {} ({} word forms, {} unknown to {}) in {:.1} s",
        t.meta.abbrev,
        forms.len(),
        unknown,
        analyzer.version,
        started.elapsed().as_secs_f64()
    );
    println!("Stored in {}", path.display());
    Ok(())
}

/// `bible-rs search` with a module: prints the results and returns `true`; `false` (nothing
/// printed on stdout) leaves the search to the exact path.
pub fn search(t: &Translation, input: &str, scope: Scope, limit: usize, data_dir: &Path) -> Result<bool> {
    let module = match load(data_dir, t) {
        Module::None => return Ok(false),
        Module::Stale => {
            eprintln!(
                "note: the search module of {} is out of date; rebuild it with `bible-rs index {}`",
                t.meta.abbrev, t.meta.id
            );
            return Ok(false);
        }
        Module::Ready(m) => m,
    };
    // On the command line every word is finished.
    let (q, note) = analyzed_query(&format!("{input} "));
    if let Some(why) = note {
        eprintln!("note: base forms from the module only: {why}");
    }
    t.search_index();
    let out = module.search(t, &q, scope);
    println!(
        "{} verses ({} with every word, {} with some) in {:.3} ms ({}; word forms)",
        out.verses.len(),
        out.full,
        out.verses.len() - out.full,
        out.elapsed.as_secs_f64() * 1000.0,
        t.meta.abbrev
    );
    for (n, &i) in out.verses.iter().enumerate().take(limit) {
        if n == out.full {
            println!("-- some of the words --");
        }
        let v = t.verse_view(i).expect("in range");
        println!("{:<22} {}", crate::ref_label::ref_label(&t.meta, v.reference()), v.plain_text());
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bible_core::books::BookId;
    use bible_core::model::{TranslationBuilder, TranslationMeta};

    /// A translation whose ID came from a `.bbl` header: public-domain text (KJV, John 11:35).
    fn translation(id: &str) -> Translation {
        let mut b = TranslationBuilder::new(TranslationMeta { id: id.into(), ..TranslationMeta::default() });
        b.begin_book(BookId(42));
        b.begin_chapter(11);
        b.begin_verse(35, 35);
        b.text("Jesus wept.");
        b.finish()
    }

    #[test]
    fn a_translation_id_that_is_not_a_plain_file_name_names_no_module_file() {
        let root = std::env::temp_dir().join(format!("bible-rs-words-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("data");
        std::fs::create_dir_all(data.join("search")).unwrap();
        let t = translation("../outside");
        // A module that matches the text, beside the search folder rather than in it.
        let forms = lemma::vocabulary(&t);
        let readings = vec![Vec::new(); forms.len()];
        let module = LemmaModule::build(&t, "test", &forms, &readings);
        std::fs::write(data.join("outside.words.zst"), module.encode().unwrap()).unwrap();

        assert!(matches!(load(&data, &t), Module::None), "read a module outside the search folder");
        let err = module_path(&data, "../outside").expect_err("not a file name");
        assert!(err.to_string().contains("file name"), "{err:#}");
        assert!(module_path(&data, "/abs").is_err());
        assert_eq!(module_path(&data, "kr38").unwrap(), data.join("search").join("kr38.words.zst"));
        let _ = std::fs::remove_dir_all(&root);
    }
}

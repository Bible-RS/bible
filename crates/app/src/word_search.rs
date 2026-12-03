//! Word-form search from the command line: `bible-rs index <id>` builds a translation's search
//! module with the Voikko helper ([`crate::lang_voikko`]) and `bible-rs search` uses it when it
//! matches the translation's text (`--exact` skips it). KR38 has a bundled module
//! ([`crate::packs`]). See [`bible_core::lemma`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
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

/// A temporary file beside `path`: the same folder, so the rename stays atomic.
/// Its name carries the process ID and a counter, so two builds never share one.
fn temp_path(path: &Path) -> PathBuf {
    static BUILDS: AtomicU32 = AtomicU32::new(0);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let n = BUILDS.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!("{name}.{}-{n}.tmp", std::process::id()))
}

/// Writes `bytes` to `path` through a temporary file, so a reader never sees half a module.
fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::create_dir_all(path.parent().expect("has a parent"))?;
    let tmp = temp_path(path);
    let published = std::fs::write(&tmp, bytes)
        .with_context(|| tmp.display().to_string())
        .and_then(|()| std::fs::rename(&tmp, path).with_context(|| path.display().to_string()));
    if published.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    published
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
    write_atomically(&path, &module.encode()?)?;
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

/// Runs `input` against `module`; the note says why the analyzer's base forms are missing.
fn run(
    module: &LemmaModule,
    t: &Translation,
    input: &str,
    scope: Scope,
    whole_words: bool,
) -> (lemma::LemmaOutcome, Option<String>) {
    // On the command line every word is finished.
    let (mut q, note) = analyzed_query(&format!("{input} "));
    if whole_words {
        q.whole_words();
    }
    t.search_index();
    (module.search(t, &q, scope), note)
}

/// `bible-rs search` with a module: prints the results and returns `true`; `false` (nothing
/// printed on stdout) leaves the search to the exact path.
pub fn search(
    t: &Translation,
    input: &str,
    scope: Scope,
    limit: usize,
    whole_words: bool,
    data_dir: &Path,
) -> Result<bool> {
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
    let (out, note) = run(&module, t, input, scope, whole_words);
    if let Some(why) = note {
        eprintln!("note: base forms from the module only: {why}");
    }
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

    #[test]
    fn concurrent_index_builds_write_their_own_temporary_files() {
        let root = std::env::temp_dir().join(format!("bible-rs-words-tmp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let path = root.join("search").join("kr38.words.zst");
        let (a, b) = (temp_path(&path), temp_path(&path));
        assert_ne!(a, b, "two builds would write the same file");
        assert_eq!(a.parent(), path.parent(), "the rename would not be atomic");

        // Many builds at once each publish a whole file, and none leaves a temporary file behind.
        let payloads: Vec<Vec<u8>> = (0..8u8).map(|n| vec![n; 1 << 20]).collect();
        std::thread::scope(|s| {
            for p in &payloads {
                s.spawn(|| write_atomically(&path, p).expect("a build failed"));
            }
        });
        let published = std::fs::read(&path).unwrap();
        assert!(payloads.contains(&published), "a mixed file was published");
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        // A failed publish removes its temporary file.
        std::fs::create_dir(root.join("blocked")).unwrap();
        assert!(write_atomically(&root.join("blocked"), b"x").is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2, "left a temporary file");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn whole_words_reach_the_word_form_search_so_an_unknown_fragment_matches_no_prefix() {
        // Public-domain text: the Finnish Bible of 1933/38, John 13:34.
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "kr38".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(42));
        b.begin_chapter(13);
        b.begin_verse(34, 34);
        b.text("niinkuin minä olen teitä rakastanut");
        let t = b.finish();
        let forms = lemma::vocabulary(&t);
        let module = LemmaModule::build(&t, "test", &forms, &vec![Vec::new(); forms.len()]);
        // The analyzer is not needed: nobody knows "niink", so it is a prefix unless told otherwise.
        let (out, _) = run(&module, &t, "niink", Scope::All, false);
        assert_eq!(out.verses.len(), 1);
        let (out, _) = run(&module, &t, "niink", Scope::All, true);
        assert!(out.verses.is_empty(), "the fragment matched a longer word");
    }
}

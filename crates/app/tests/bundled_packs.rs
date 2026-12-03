//! The data-pack loaders: the bundled packs answer when the data folder has no module or one that
//! can't be used, and the reader's own module wins when it can.

use std::path::{Path, PathBuf};

use bible_core::books::BookId;
use bible_core::lemma::{LemmaModule, LemmaQuery};
use bible_core::model::{TranslationBuilder, TranslationMeta};
use bible_core::search::Scope;
use bible_core::similar::Similar;
use bible_core::strongs::{Builder, Number};
use bible_core::xrefs::Xrefs;
use bible_core::{Translation, VerseRef};
use bible_rs::word_search::{self, Module};
use bible_rs::{packs, similar_cli, strongs_cli, xrefs_cli};

const JOHN: BookId = BookId(42);

/// An empty data folder of this test's own.
fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bible-rs-packs-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn store(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn junk() -> Vec<u8> {
    (0..4096u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect()
}

fn bundled(id: &str) -> Translation {
    bible_core::bundled::load(id).unwrap()
}

/// A text calling itself `id` that is not the bundled one.
fn other_text(id: &str) -> Translation {
    let mut b = TranslationBuilder::new(TranslationMeta { id: id.into(), ..Default::default() });
    b.begin_book(JOHN);
    b.begin_chapter(3);
    b.begin_verse(16, 16);
    b.text("Alussa oli Sana.");
    b.finish()
}

/// A search module of `t` that lists no base forms, marked as made by `analyzer`.
fn own_index(t: &Translation, analyzer: &str) -> Vec<u8> {
    let forms = bible_core::lemma::vocabulary(t);
    let readings = vec![Vec::new(); forms.len()];
    LemmaModule::build(t, analyzer, &forms, &readings).encode().unwrap()
}

fn ready(dir: &Path, t: &Translation) -> Box<LemmaModule> {
    match word_search::load(dir, t) {
        Module::Ready(m) => m,
        Module::Stale => panic!("stale"),
        Module::None => panic!("no module"),
    }
}

/// The bundled similar verses, and the bundled KR38 index finding John 3:16 ("rakastanut") for
/// "rakastaa" with no helper, by the base forms it lists.
fn assert_bundled_finnish(dir: &Path) {
    let john_3_16 = VerseRef::new(JOHN, 3, 16);
    let kr38 = bundled("kr38");

    let loaded = similar_cli::load(dir).expect("similar verses").unwrap();
    let similar = &loaded.sources[0];
    assert_eq!(similar.translation, "kr38");
    assert!(!similar.related(&kr38, john_3_16, &[]).is_empty());

    let m = ready(dir, &kr38);
    let query = LemmaQuery::parse("rakastaa ");
    let verse = kr38.find(john_3_16).unwrap();
    assert!(verse.plain_text().contains("rakastanut"));
    assert!(m.search(&kr38, &query, Scope::All).verses.contains(&verse.index));
}

/// The bundled packs: John 3:16 has related verses, and ἀγαπάω among its words.
fn assert_bundled(dir: &Path) {
    let john_3_16 = VerseRef::new(JOHN, 3, 16);

    let xrefs = xrefs_cli::load(dir).expect("cross-references").unwrap();
    let related = xrefs.from_verse(john_3_16);
    assert!(related.iter().any(|x| x.to == VerseRef::new(BookId(44), 5, 8)), "Romans 5:8: {related:?}");

    let strongs = strongs_cli::load(dir).expect("Strong's data").unwrap();
    let love = Number::parse("G0025").unwrap();
    assert!(strongs.words(john_3_16).iter().any(|w| w.numbers.contains(&love)));
    assert!(!strongs.entries(love).is_empty());
}

#[test]
fn an_empty_data_folder_gets_the_bundled_packs() {
    let dir = data_dir("empty");
    assert_bundled(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_data_folders_module_wins_over_the_bundled_pack() {
    let dir = data_dir("own");
    let own = Xrefs::parse("John.3.16\tGen.1.1\t1\n");
    store(&xrefs_cli::path(&dir), &own.encode().unwrap());
    let mut builder = Builder::default();
    builder.lexicon("G0025\tG0025 =\tG0025\tἀγαπάω\tagapaō\tG:V\tmy own gloss\tto love\n");
    store(&strongs_cli::path(&dir), &builder.finish().encode().unwrap());

    assert_eq!(xrefs_cli::load(&dir).unwrap().unwrap().len(), 1);
    let strongs = strongs_cli::load(&dir).unwrap().unwrap();
    assert_eq!((strongs.word_count(), strongs.entry_count()), (0, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_module_that_cannot_be_read_leaves_the_bundled_pack() {
    let dir = data_dir("corrupt");
    store(&xrefs_cli::path(&dir), &junk());
    store(&strongs_cli::path(&dir), &junk());
    assert_bundled(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_empty_data_folder_gets_similar_verses_and_word_forms_for_kr38() {
    let dir = data_dir("empty-finnish");
    assert_bundled_finnish(&dir);
    // The command line takes the word-form path, not the exact one.
    assert!(word_search::search(&bundled("kr38"), "rakastaa", Scope::All, 0, false, &dir).unwrap());
    // Only KR38 has a bundled index, and only for the bundled text.
    assert!(matches!(word_search::load(&dir, &bundled("kjv")), Module::None));
    assert!(matches!(word_search::load(&dir, &other_text("kr38")), Module::None));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A module of `translation` made by `model` with one pair.
fn module(translation: &str, model: &str) -> Vec<u8> {
    let (from, to) = (VerseRef::new(JOHN, 3, 16).key(), VerseRef::new(BookId(0), 1, 1).key());
    Similar::parse(&format!("# model: {model}\n# translation: {translation}\n{from}\t{to}\t0.5\n"))
        .unwrap()
        .encode()
        .unwrap()
}

/// The sources as (translation, model, pairs).
fn sources(dir: &Path) -> Vec<(String, String, usize)> {
    let loaded = similar_cli::load(dir).expect("sources").unwrap();
    loaded.sources.iter().map(|s| (s.translation.clone(), s.model.clone(), s.len())).collect()
}

fn models(dir: &Path) -> Vec<(String, String)> {
    sources(dir).into_iter().map(|(id, model, _)| (id, model)).collect()
}

fn skipped(dir: &Path) -> Vec<String> {
    similar_cli::load(dir).expect("sources").unwrap().skipped
}

#[test]
fn an_empty_data_folder_has_the_two_bundled_sources() {
    let dir = data_dir("sources-empty");
    let got = sources(&dir);
    assert_eq!(got.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["kr38", "web"]);
    assert!(skipped(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_local_module_replaces_only_the_bundled_source_of_its_id() {
    let dir = data_dir("sources-replace");
    store(&similar_cli::dir(&dir).join("kr38.similar.zst"), &module("kr38", "mine"));
    let got = models(&dir);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0], ("kr38".to_string(), "mine".to_string()));
    assert_eq!(got[1].0, "web");
    assert!(got[1].1.starts_with("mixedbread-ai/"), "{got:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_local_module_of_another_text_adds_a_source() {
    let dir = data_dir("sources-add");
    store(&similar_cli::dir(&dir).join("asv.similar.zst"), &module("asv", "mine"));
    let ids: Vec<String> = models(&dir).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["kr38", "web", "asv"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn of_two_local_files_with_one_id_the_canonical_name_wins_else_the_first_by_path() {
    let dir = data_dir("sources-same-id");
    let similar = similar_cli::dir(&dir);
    store(&similar.join("a.similar.zst"), &module("asv", "first"));
    store(&similar.join("b.similar.zst"), &module("asv", "second"));
    assert_eq!(models(&dir)[2], ("asv".to_string(), "first".to_string()));
    // The canonical name wins, though it sorts after.
    store(&similar.join("asv.similar.zst"), &module("asv", "canonical"));
    let got = models(&dir);
    assert_eq!(got.len(), 3);
    assert_eq!(got[2], ("asv".to_string(), "canonical".to_string()));
    // A file under another name can replace a bundled source as well.
    store(&similar.join("mine.similar.zst"), &module("web", "mine"));
    assert_eq!(models(&dir)[1], ("web".to_string(), "mine".to_string()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_module_that_cannot_be_read_is_skipped_and_named() {
    let dir = data_dir("sources-corrupt");
    let similar = similar_cli::dir(&dir);
    store(&similar.join("bad.similar.zst"), &junk());
    store(&similar.join("kr38.similar.zst"), &junk());
    store(&similar.join("asv.similar.zst"), &module("asv", "mine"));
    // Not a module by its name: not looked at.
    store(&similar.join("notes.txt"), b"x");
    let ids: Vec<String> = models(&dir).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, ["kr38", "web", "asv"]);
    assert_eq!(
        models(&dir)[0].1,
        "sentence-transformers/paraphrase-multilingual-mpnet-base-v2@4328cf26390c98c5e3c738b4460a05b95f4911f5"
    );
    assert_eq!(skipped(&dir), ["bad.similar.zst", "kr38.similar.zst"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_data_folders_similar_verses_and_current_index_win() {
    let dir = data_dir("own-finnish");
    store(&similar_cli::dir(&dir).join("web.similar.zst"), &module("web", "mine"));
    // A file before it by name that can't be read does not hide it.
    store(&similar_cli::dir(&dir).join("bad.similar.zst"), &junk());
    let kr38 = bundled("kr38");
    store(&word_search::module_path(&dir, "kr38").unwrap(), &own_index(&kr38, "mine"));

    let got = sources(&dir);
    assert_eq!((got[1].0.as_str(), got[1].1.as_str(), got[1].2), ("web", "mine", 1));
    assert_eq!(skipped(&dir), ["bad.similar.zst"]);
    assert_eq!(ready(&dir, &kr38).analyzer(), "mine");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unusable_similar_module_or_index_leaves_the_bundled_one() {
    let dir = data_dir("unusable-finnish");
    store(&similar_cli::dir(&dir).join("kr38.similar.zst"), &junk());
    // An index built for other text.
    store(&word_search::module_path(&dir, "kr38").unwrap(), &own_index(&other_text("kr38"), "mine"));
    assert_bundled_finnish(&dir);
    // Another translation's is still reported as out of date.
    store(&word_search::module_path(&dir, "kjv").unwrap(), &own_index(&other_text("kjv"), "mine"));
    assert!(matches!(word_search::load(&dir, &bundled("kjv")), Module::Stale));

    // An index that can't be read.
    store(&word_search::module_path(&dir, "kr38").unwrap(), &junk());
    assert_bundled_finnish(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fails when the bundled KR38 changes: rebuild the packs made from it (see `packs`).
#[test]
fn the_packs_made_from_kr38_match_the_bundled_text() {
    let kr38 = bundled("kr38");
    assert_eq!(packs::KR38_FINGERPRINT, bible_core::lemma::fingerprint(&kr38));
    assert!(LemmaModule::decode(packs::KR38_WORDS).unwrap().is_current(&kr38));
    let similar = Similar::decode(packs::SIMILAR).unwrap();
    assert_eq!(similar.translation, "kr38");
    // Only a model whose licence lets its results be shipped.
    assert_eq!(
        similar.model,
        "sentence-transformers/paraphrase-multilingual-mpnet-base-v2@4328cf26390c98c5e3c738b4460a05b95f4911f5"
    );
}

/// Fails when the bundled WEB changes: rebuild the English similar pack (see `packs`).
#[test]
fn the_english_pack_matches_the_bundled_text() {
    let web = bundled("web");
    assert_eq!(packs::WEB_FINGERPRINT, bible_core::lemma::fingerprint(&web));
    let similar = Similar::decode(packs::SIMILAR_EN).unwrap();
    assert_eq!(similar.translation, "web");
    assert_eq!(similar.model, "mixedbread-ai/mxbai-embed-large-v1@b33106f585b9ce46904ad7443a3b52b7a63e231c");
    // Its verse keys are the KJV numbers WEB is read in: the verses it lists resolve there.
    let john_3_16 = VerseRef::new(JOHN, 3, 16);
    assert!(similar.related(&web, john_3_16, &[]).len() >= 10);
    // Every verse of the text it was computed on has a list, under its own number.
    let missing = (0..web.verse_count() as u32)
        .filter_map(|i| web.verse_view(i))
        .filter(|v| similar.from_verse(v.reference()).is_empty())
        .count();
    assert_eq!(missing, 0);
}

#[test]
fn the_bundled_sources_fuse_into_one_tagged_list_in_any_display_text() {
    let dir = data_dir("fused");
    let loaded = similar_cli::load(&dir).unwrap().unwrap();
    let john_3_16 = VerseRef::new(JOHN, 3, 16);
    let (kjv_like, kr38) = (bundled("web"), bundled("kr38"));
    let (a, b) = (
        loaded.list(&kjv_like, john_3_16, &[], &similar_cli::bundled_abbrev, None),
        loaded.list(&kr38, john_3_16, &[], &similar_cli::bundled_abbrev, None),
    );
    assert_eq!(a.len(), 20);
    assert!(a.iter().any(|r| r.tags == ["KR38", "WEB"]), "{a:?}");
    assert!(a.iter().all(|r| r.tags.iter().all(|t| t == "KR38" || t == "WEB")));
    // The same verses in the same order whichever of the two texts shows them (R10).
    let refs = |t: &Translation, rows: &[bible_core::similar_panel::Row]| -> Vec<VerseRef> {
        rows.iter().map(|r| t.verse_view(r.verse).unwrap().reference()).collect()
    };
    assert_eq!(refs(&kjv_like, &a), refs(&kr38, &b));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `bible-rs related` prints each row's tags and the words shared with the verse, no score, and
/// credits every source plus the STEPBible data.
#[test]
fn the_cli_prints_tags_and_shared_words_instead_of_the_score() {
    let dir = data_dir("cli-tags");
    let kjv = bundled("kjv");
    let john_3_16 = VerseRef::new(JOHN, 3, 16);
    let text = |verses: &[u32]| -> String {
        verses.iter().filter_map(|&i| kjv.verse_view(i)).map(|v| v.plain_text()).collect::<Vec<_>>().join(" ")
    };
    let out = similar_cli::similar_text(&dir, &kjv, john_3_16, &[], 20, text).unwrap();
    let mut lines = out.lines().filter(|l| !l.is_empty());
    let header = lines.next().unwrap();
    for credit in [
        "Similar: mixedbread-ai/mxbai-embed-large-v1",
        "Similar: sentence-transformers/paraphrase-multilingual-mpnet-base-v2",
        strongs_cli::ATTRIBUTION,
    ] {
        assert!(header.contains(credit), "{credit}: {header}");
    }
    let rows: Vec<&str> = lines.collect();
    assert!(rows.iter().any(|l| l.contains("WEB") || l.contains("KR38") || l.contains("Greek")), "{out}");
    // No cosine/fusion score column: the second column is the tags, then text.
    assert!(
        rows.iter().all(|l| !l.split_whitespace().nth(2).is_some_and(|w| w.parse::<f32>().is_ok())),
        "{out}"
    );
    let first = rows[0];
    assert!(!first.contains("0."), "{first}");
    // A row the original words ranked has an indented line of shared words under it.
    let at = rows.iter().position(|l| l.contains("Greek")).expect("a Greek-tagged row");
    assert!(rows[at + 1].starts_with(&format!("{:<23}shared words: ", "")), "{}", rows[at + 1]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Original Words and Similar share one decode of the Strong's data and one index.
#[test]
fn the_strongs_data_is_read_once_for_both_panels() {
    let dir = data_dir("shared-strongs");
    let mut shared = strongs_cli::Shared::default();
    assert!(matches!(shared.strongs(&dir), Some(Ok(_))));
    let (a, i1) = shared.original(&dir).unwrap();
    let (b, i2) = shared.original(&dir).unwrap();
    assert!(std::sync::Arc::ptr_eq(&a, &b) && std::sync::Arc::ptr_eq(&i1, &i2));
    assert_eq!(shared.loads(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Strong's data imported while the app runs is read when a panel opens again.
#[test]
fn a_panel_opened_again_reads_strongs_data_imported_since() {
    let dir = data_dir("strongs-again");
    let mut shared = strongs_cli::Shared::default();
    assert!(matches!(shared.strongs(&dir), Some(Ok(s)) if s.word_count() > 0));
    shared.look_again();
    assert_eq!(shared.loads(), 1, "nothing new: the data is kept");

    let mut builder = Builder::default();
    builder.lexicon("G0025\tG0025 =\tG0025\tἀγαπάω\tagapaō\tG:V\tmy own gloss\tto love\n");
    store(&strongs_cli::path(&dir), &builder.finish().encode().unwrap());
    shared.look_again();
    assert!(matches!(shared.strongs(&dir), Some(Ok(s)) if s.word_count() == 0), "the imported data");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Timing of the Related panel's Similar part with the bundled packs; run it in a release build:
/// `cargo test --release -p bible-rs --test bundled_packs related_timing -- --ignored --nocapture`.
/// The first open (sources, Strong's data, index, list) should take ≤ 0.5 s, each further verse
/// ≤ 20 ms. Printed, never asserted: it flakes under load.
#[test]
#[ignore = "timing, for release builds"]
fn related_timing() {
    use std::time::Instant;
    let dir = data_dir("timing");
    let kjv = bundled("kjv");
    let abbrev = similar_cli::bundled_abbrev;
    let start = Instant::now();
    let loaded = similar_cli::load(&dir).unwrap().unwrap();
    let sources = start.elapsed();
    let mut shared = strongs_cli::Shared::default();
    let at = Instant::now();
    assert!(matches!(shared.strongs(&dir), Some(Ok(_))));
    let strongs_load = at.elapsed();
    let (strongs, index) = shared.original(&dir).unwrap();
    println!(
        "sources: {sources:?}, Strong's load: {strongs_load:?}, + index: {:?}",
        at.elapsed() - strongs_load
    );
    let orig = bible_core::similar_panel::Original { strongs: &strongs, index: &index };
    let first = loaded.list(&kjv, VerseRef::new(JOHN, 3, 16), &[], &abbrev, Some(orig));
    println!("first open: {:?} ({} rows)", start.elapsed(), first.len());
    let verses =
        [(JOHN, 1, 1), (BookId(18), 23, 1), (BookId(0), 1, 1), (BookId(44), 8, 28), (BookId(39), 5, 3)];
    let mut worst = std::time::Duration::ZERO;
    for (book, chapter, verse) in verses {
        let at = Instant::now();
        let rows = loaded.list(&kjv, VerseRef::new(book, chapter, verse), &[], &abbrev, Some(orig));
        let took = at.elapsed();
        worst = worst.max(took);
        println!("{book:?} {chapter}:{verse}: {took:?} ({} rows)", rows.len());
    }
    println!("worst further verse: {worst:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

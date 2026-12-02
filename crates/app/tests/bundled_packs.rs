//! The data-pack loaders: the bundled packs answer when the data folder has no module or one that
//! can't be read, and the reader's own module wins when it can.

use std::path::{Path, PathBuf};

use bible_core::books::BookId;
use bible_core::similar::Similar;
use bible_core::strongs::{Builder, Number};
use bible_core::xrefs::Xrefs;
use bible_core::{Translation, VerseRef};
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

/// The bundled similar verses: the KR38 source lists some for John 3:16.
fn assert_bundled_similar(dir: &Path) {
    let loaded = similar_cli::load(dir).expect("similar verses").unwrap();
    let similar = &loaded.sources[0];
    assert_eq!(similar.translation, "kr38");
    assert!(!similar.from_verse(VerseRef::new(JOHN, 3, 16)).is_empty());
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
fn an_empty_data_folder_gets_the_bundled_similar_verses() {
    let dir = data_dir("empty-similar");
    assert_bundled_similar(&dir);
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
fn the_data_folders_similar_verses_win() {
    let dir = data_dir("own-similar");
    store(&similar_cli::dir(&dir).join("web.similar.zst"), &module("web", "mine"));
    // A file before it by name that can't be read does not hide it.
    store(&similar_cli::dir(&dir).join("bad.similar.zst"), &junk());

    let got = sources(&dir);
    assert_eq!((got[1].0.as_str(), got[1].1.as_str(), got[1].2), ("web", "mine", 1));
    assert_eq!(skipped(&dir), ["bad.similar.zst"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_similar_module_that_cannot_be_read_leaves_the_bundled_one() {
    let dir = data_dir("corrupt-similar");
    store(&similar_cli::dir(&dir).join("kr38.similar.zst"), &junk());
    assert_bundled_similar(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_bundled_similar_verses_come_from_a_shippable_model() {
    let similar = Similar::decode(packs::SIMILAR).unwrap();
    assert_eq!(similar.translation, "kr38");
    // Only a model whose licence lets its results be shipped.
    assert_eq!(
        similar.model,
        "sentence-transformers/paraphrase-multilingual-mpnet-base-v2@4328cf26390c98c5e3c738b4460a05b95f4911f5"
    );
}

/// The English pack is made from the bundled WEB: rebuild it when that text changes (see `packs`).
#[test]
fn the_english_pack_matches_the_bundled_text() {
    let web = bundled("web");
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
    let (kjv_like, kjv) = (bundled("web"), bundled("kjv"));
    let (a, b) = (
        loaded.list(&kjv_like, john_3_16, &[], &similar_cli::bundled_abbrev, None),
        loaded.list(&kjv, john_3_16, &[], &similar_cli::bundled_abbrev, None),
    );
    assert_eq!(a.len(), 20);
    assert!(a.iter().any(|r| r.tags == ["KR38", "WEB"]), "{a:?}");
    assert!(a.iter().all(|r| r.tags.iter().all(|t| t == "KR38" || t == "WEB")));
    // The same verses in the same order whichever of the two texts shows them (R10).
    let refs = |t: &Translation, rows: &[bible_core::similar_panel::Row]| -> Vec<VerseRef> {
        rows.iter().map(|r| t.verse_view(r.verse).unwrap().reference()).collect()
    };
    assert_eq!(refs(&kjv_like, &a), refs(&kjv, &b));
    let _ = std::fs::remove_dir_all(&dir);
}

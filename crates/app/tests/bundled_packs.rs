//! The data-pack loaders: the bundled packs answer when the data folder has no module or one that
//! can't be used, and the reader's own module wins when it can.

use std::path::{Path, PathBuf};

use bible_core::books::BookId;
use bible_core::lemma::{LemmaModule, LemmaQuery};
use bible_core::model::{TranslationBuilder, TranslationMeta};
use bible_core::search::Scope;
use bible_core::{Translation, VerseRef};
use bible_rs::packs;
use bible_rs::word_search::{self, Module};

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

/// The bundled KR38 index finding John 3:16 ("rakastanut") for "rakastaa" with no helper, by the
/// base forms it lists.
fn assert_bundled_finnish(dir: &Path) {
    let john_3_16 = VerseRef::new(JOHN, 3, 16);
    let kr38 = bundled("kr38");

    let m = ready(dir, &kr38);
    let query = LemmaQuery::parse("rakastaa ");
    let verse = kr38.find(john_3_16).unwrap();
    assert!(verse.plain_text().contains("rakastanut"));
    assert!(m.search(&kr38, &query, Scope::All).verses.contains(&verse.index));
}

#[test]
fn an_empty_data_folder_gets_word_forms_for_kr38() {
    let dir = data_dir("empty-finnish");
    assert_bundled_finnish(&dir);
    // The command line takes the word-form path, not the exact one.
    assert!(word_search::search(&bundled("kr38"), "rakastaa", Scope::All, 0, false, &dir).unwrap());
    // Only KR38 has a bundled index, and only for the bundled text.
    assert!(matches!(word_search::load(&dir, &bundled("kjv")), Module::None));
    assert!(matches!(word_search::load(&dir, &other_text("kr38")), Module::None));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_data_folders_current_index_wins() {
    let dir = data_dir("own-finnish");
    let kr38 = bundled("kr38");
    store(&word_search::module_path(&dir, "kr38").unwrap(), &own_index(&kr38, "mine"));

    assert_eq!(ready(&dir, &kr38).analyzer(), "mine");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unusable_index_leaves_the_bundled_one() {
    let dir = data_dir("unusable-finnish");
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

/// Fails when the bundled KR38 changes: rebuild the pack made from it (see `packs`).
#[test]
fn the_pack_made_from_kr38_matches_the_bundled_text() {
    let kr38 = bundled("kr38");
    assert_eq!(packs::KR38_FINGERPRINT, bible_core::lemma::fingerprint(&kr38));
    assert!(LemmaModule::decode(packs::KR38_WORDS).unwrap().is_current(&kr38));
}

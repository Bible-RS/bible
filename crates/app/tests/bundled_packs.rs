//! The data-pack loaders: the bundled packs answer when the data folder has no module or one that
//! can't be read, and the reader's own module wins when it can.

use std::path::{Path, PathBuf};

use bible_core::VerseRef;
use bible_core::books::BookId;
use bible_core::similar::Similar;
use bible_core::strongs::{Builder, Number};
use bible_core::xrefs::Xrefs;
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

/// The bundled similar verses: John 3:16 has some.
fn assert_bundled_similar(dir: &Path) {
    let similar = similar_cli::load(dir).expect("similar verses").unwrap();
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

#[test]
fn the_data_folders_similar_verses_win() {
    let dir = data_dir("own-similar");
    let (from, to) = (VerseRef::new(JOHN, 3, 16).key(), VerseRef::new(BookId(0), 1, 1).key());
    let own = Similar::parse(&format!("# model: mine\n# translation: web\n{from}\t{to}\t0.5\n")).unwrap();
    store(&similar_cli::dir(&dir).join("web.similar.zst"), &own.encode().unwrap());
    // A file before it by name that can't be read does not hide it.
    store(&similar_cli::dir(&dir).join("bad.similar.zst"), &junk());

    assert_eq!(similar_cli::load(&dir).unwrap().unwrap().len(), 1);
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

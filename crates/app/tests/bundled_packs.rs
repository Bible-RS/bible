//! The cross-reference and Strong's loaders: the bundled packs answer when the data folder has no
//! module or one that can't be read, and the reader's own module wins when it can.

use std::path::{Path, PathBuf};

use bible_core::VerseRef;
use bible_core::books::BookId;
use bible_core::strongs::{Builder, Number};
use bible_core::xrefs::Xrefs;
use bible_rs::{strongs_cli, xrefs_cli};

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
    let junk: Vec<u8> = (0..4096u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    store(&xrefs_cli::path(&dir), &junk);
    store(&strongs_cli::path(&dir), &junk);
    assert_bundled(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

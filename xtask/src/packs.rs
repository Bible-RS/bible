//! The data packs bundled in the desktop app (`data/packs/`), both CC BY 4.0 and pinned like the
//! other sources: OpenBible.info's cross-references and STEPBible-Data's Strong's words and
//! lexicon, parsed and encoded by the code `bible-rs xrefs import` and `strong import` use.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use bible_core::strongs::Builder;
use bible_core::xrefs::Xrefs;

use crate::download;

/// OpenBible.info regenerates this file as votes come in, so the pin dates quickly.
const XREFS_URL: &str = "https://a.openbible.info/data/cross-references.zip";
const XREFS_SHA256: &str = "bae14b4b409c00551173115e44c0376611739849a74f3837517a7792ec7141d9";

const STEPBIBLE_COMMIT: &str = "5de0a47f35f0fc13dfe1430d104e5db8a4285f9c";
/// Path in the STEPBible-Data repository and SHA-256, in the order `strong import` reads them.
const STEPBIBLE: &[(&str, &str)] = &[
    (
        "Translators Amalgamated OT+NT/TAHOT Gen-Deu - Translators Amalgamated Hebrew OT - STEPBible.org CC BY.txt",
        "7763ef367bb0e6e1c1a95fb9b652e1d611b2481827611433e82abbf229216d70",
    ),
    (
        "Translators Amalgamated OT+NT/TAHOT Isa-Mal - Translators Amalgamated Hebrew OT - STEPBible.org CC BY.txt",
        "d5a609f5a4b9f7757a2615e55877b07f9f6931a8afccef012c0b4bf662caf540",
    ),
    (
        "Translators Amalgamated OT+NT/TAHOT Job-Sng - Translators Amalgamated Hebrew OT - STEPBible.org CC BY.txt",
        "e0416880bb78f46715bb17ce526b623c3051da0ef83f7bf83beaad350e6272e8",
    ),
    (
        "Translators Amalgamated OT+NT/TAHOT Jos-Est - Translators Amalgamated Hebrew OT - STEPBible.org CC BY.txt",
        "b79add01a8c95673e31ec3ab8ad86183d2312cd96421ddf21f3d1f74377526a7",
    ),
    (
        "Translators Amalgamated OT+NT/TAGNT Act-Rev - Translators Amalgamated Greek NT - STEPBible.org CC-BY.txt",
        "122040eeeaeba50d6abbf67b39cacaff687211bda69b080e5d53927c830d9968",
    ),
    (
        "Translators Amalgamated OT+NT/TAGNT Mat-Jhn - Translators Amalgamated Greek NT - STEPBible.org CC-BY.txt",
        "d4c0c820fdf9f2b450c9f96ce6103d6875028affd2e44094d753f1329ca1fd85",
    ),
    (
        "Lexicons/TBESH - Translators Brief lexicon of Extended Strongs for Hebrew - STEPBible.org CC BY.txt",
        "848eef2ac16753a43694897dbb9e8f266725e7cc9da4809f367ee5b990f05dbb",
    ),
    (
        "Lexicons/TBESG - Translators Brief lexicon of Extended Strongs for Greek - STEPBible.org CC BY.txt",
        "734a5b64a1152f67604bf09d32f15c0ba537151961752fcf168087b41b4d93ea",
    ),
];

#[derive(Debug, Clone, Copy)]
pub enum Pack {
    Xrefs,
    Strongs,
}

impl Pack {
    fn id(self) -> &'static str {
        match self {
            Pack::Xrefs => "xrefs",
            Pack::Strongs => "strongs",
        }
    }

    /// The name under `data/packs/`, the same as the imported module's in the data folder.
    fn file_name(self) -> &'static str {
        match self {
            Pack::Xrefs => "openbible.xrefs.zst",
            Pack::Strongs => "stepbible.strongs.zst",
        }
    }
}

pub fn selected(ids: &[String]) -> Vec<Pack> {
    let all = [Pack::Xrefs, Pack::Strongs];
    all.into_iter().filter(|p| ids.is_empty() || ids.iter().any(|i| i == p.id())).collect()
}

/// The pack's source files in `.sources/`, downloaded if need be and checked against their pins.
pub fn fetch(root: &Path, pack: Pack) -> Result<Vec<PathBuf>> {
    match pack {
        Pack::Xrefs => Ok(vec![download(root, "cross-references.zip", XREFS_URL, XREFS_SHA256, pack.id())?]),
        Pack::Strongs => STEPBIBLE
            .iter()
            .map(|&(path, sha256)| {
                let name = path.rsplit('/').next().context("a source path ends in a file name")?;
                let encoded = path.replace('+', "%2B").replace(' ', "%20");
                let url = format!(
                    "https://raw.githubusercontent.com/STEPBible/STEPBible-Data/{STEPBIBLE_COMMIT}/{encoded}"
                );
                // The commit is in the cached name, so a new pin downloads anew.
                let cached = format!("stepbible-{}-{name}", &STEPBIBLE_COMMIT[..8]);
                download(root, &cached, &url, sha256, name)
            })
            .collect(),
    }
}

/// Writes `data/packs/<file>`.
pub fn build(root: &Path, pack: Pack) -> Result<()> {
    let files = fetch(root, pack)?;
    let (bytes, contents) = match pack {
        Pack::Xrefs => {
            let x = Xrefs::from_zip(&std::fs::read(&files[0])?)?;
            (x.encode()?, format!("{} cross-references", x.len()))
        }
        Pack::Strongs => {
            let mut builder = Builder::default();
            for (&(path, _), file) in STEPBIBLE.iter().zip(&files) {
                let text = std::fs::read_to_string(file).with_context(|| file.display().to_string())?;
                if path.starts_with("Lexicons/") {
                    builder.lexicon(&text);
                } else {
                    builder.words(&text);
                }
            }
            let s = builder.finish();
            ensure!(s.word_count() > 0 && s.entry_count() > 0, "no words or no lexicon entries");
            let contents = format!(
                "{} words in {} verses, {} lexicon entries",
                s.word_count(),
                s.verse_count(),
                s.entry_count()
            );
            (s.encode()?, contents)
        }
    };
    let dir = root.join("data/packs");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(pack.file_name()), &bytes)?;
    println!("{:<7} {contents} → {:.2} MB", pack.id(), bytes.len() as f64 / 1e6);
    Ok(())
}

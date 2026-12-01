//! The data pack bundled in the desktop app (`data/packs/`), CC BY 4.0 and pinned like the other
//! sources: OpenBible.info's cross-references, parsed and encoded by the code `bible-rs xrefs
//! import` uses.

use std::path::{Path, PathBuf};

use anyhow::Result;
use bible_core::xrefs::Xrefs;

use crate::download;

/// OpenBible.info regenerates this file as votes come in, so the pin dates quickly.
const XREFS_URL: &str = "https://a.openbible.info/data/cross-references.zip";
const XREFS_SHA256: &str = "bae14b4b409c00551173115e44c0376611739849a74f3837517a7792ec7141d9";

#[derive(Debug, Clone, Copy)]
pub enum Pack {
    Xrefs,
}

impl Pack {
    fn id(self) -> &'static str {
        match self {
            Pack::Xrefs => "xrefs",
        }
    }

    /// The name under `data/packs/`, the same as the imported module's in the data folder.
    fn file_name(self) -> &'static str {
        match self {
            Pack::Xrefs => "openbible.xrefs.zst",
        }
    }
}

pub fn selected(ids: &[String]) -> Vec<Pack> {
    let all = [Pack::Xrefs];
    all.into_iter().filter(|p| ids.is_empty() || ids.iter().any(|i| i == p.id())).collect()
}

/// The pack's source files in `.sources/`, downloaded if need be and checked against their pins.
pub fn fetch(root: &Path, pack: Pack) -> Result<Vec<PathBuf>> {
    match pack {
        Pack::Xrefs => Ok(vec![download(root, "cross-references.zip", XREFS_URL, XREFS_SHA256, pack.id())?]),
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
    };
    let dir = root.join("data/packs");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(pack.file_name()), &bytes)?;
    println!("{:<7} {contents} → {:.2} MB", pack.id(), bytes.len() as f64 / 1e6);
    Ok(())
}

//! Public-domain SWORD modules from CrossWire, converted with the same SWORD importer users get.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bible_core::Translation;
use bible_core::import::{ImportOptions, import_path};
use bible_core::model::Origin;
use sha2::{Digest, Sha256};

use crate::{download, hex};

pub struct Source {
    id: &'static str,
    abbrev: &'static str,
    name: &'static str,
    url: &'static str,
    sha256: &'static str,
    license: &'static str,
    /// The English description in the module's `.conf`.
    copyright: &'static str,
}

const SOURCES: &[Source] = &[Source {
    id: "kr38",
    abbrev: "KR38",
    name: "Pyhä Raamattu (1933/38)",
    url: "https://crosswire.org/ftpmirror/pub/sword/packages/rawzip/FinPR.zip",
    sha256: "a568258b7c809c1ad1c5dc7b3bdb7141d99c643919c77762488e0c83c0009314",
    license: "Public Domain",
    copyright: "Finnish Bible authorized by Evangelical Lutheran Church of Finland in 1933 (OT) and 1938 \
                (NT). In public domain.",
}];

pub fn selected(ids: &[String]) -> Vec<&'static Source> {
    SOURCES.iter().filter(|s| ids.is_empty() || ids.iter().any(|i| i == s.id)).collect()
}

pub fn fetch(root: &Path, s: &Source) -> Result<PathBuf> {
    let file_name = s.url.rsplit('/').next().context("a source URL ends in a file name")?;
    download(root, file_name, s.url, s.sha256, s.id)
}

/// The translation made from the module, and the importer's warnings.
pub fn build(root: &Path, s: &Source) -> Result<(Translation, Vec<String>)> {
    let zip_path = fetch(root, s)?;
    let digest = hex(&Sha256::digest(std::fs::read(&zip_path)?));
    let options = ImportOptions {
        id: Some(s.id.into()),
        abbrev: Some(s.abbrev.into()),
        name: Some(s.name.into()),
        unlock_key: None,
    };
    let imported = import_path(&zip_path, &options)?;
    let mut t = imported.translation;
    t.meta.license = s.license.into();
    t.meta.copyright = s.copyright.into();
    t.meta.source = format!("{} (sha256 {digest})", s.url);
    t.meta.origin = Origin::Bundled;
    Ok((t, imported.warnings))
}

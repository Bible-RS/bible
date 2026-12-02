//! The data packs built into the desktop app (`data/packs/`, made by `cargo run -p xtask --
//! build-data`), and how a module is chosen: the one in the data folder when it can be read, else
//! the bundled one.

use std::path::Path;

use anyhow::Result;

/// OpenBible.info's cross-references, CC BY.
pub const XREFS: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/packs/openbible.xrefs.zst"));
/// STEPBible-Data's words and lexicon, CC BY 4.0.
pub const STRONGS: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/packs/stepbible.strongs.zst"));

/// The module at `own` if it decodes, else the `bundled` pack.
pub fn load<T>(own: &Path, bundled: &[u8], decode: fn(&[u8]) -> Result<T>) -> Result<T> {
    match std::fs::read(own).ok().and_then(|bytes| decode(&bytes).ok()) {
        Some(module) => Ok(module),
        None => decode(bundled),
    }
}

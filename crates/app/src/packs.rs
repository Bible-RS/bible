//! The data packs built into the desktop app (`data/packs/`), and how a module is chosen: the one
//! in the data folder when it can be read, else the bundled one.
//!
//! `cargo run -p xtask -- build-data` makes the cross-reference and Strong's packs. The similar
//! verses of KR38 need a model, so a maintainer builds them by hand, under an empty data folder,
//! from KR38 imported from CrossWire's FinPR module
//! (<https://crosswire.org/ftpmirror/pub/sword/packages/rawzip/FinPR.zip>):
//!
//! ```text
//! export BIBLE_RS_HOME=$(mktemp -d)
//! bible-rs import FinPR.zip --id kr38
//! bible-rs similar export -t kr38 > "$BIBLE_RS_HOME/kr38.jsonl"
//! uv run scripts/similar-verses.py "$BIBLE_RS_HOME/kr38.jsonl" "$BIBLE_RS_HOME/similar.tsv" \
//!     --model sentence-transformers/paraphrase-multilingual-mpnet-base-v2
//! bible-rs similar import "$BIBLE_RS_HOME/similar.tsv"
//! cp "$BIBLE_RS_HOME/similar/kr38.similar.zst" data/packs/
//! ```
//!
//! The English pack is made the same way from the bundled WEB, and rebuilt when the bundled WEB
//! changes:
//!
//! ```text
//! export BIBLE_RS_HOME=$(mktemp -d)
//! bible-rs similar export -t web > "$BIBLE_RS_HOME/web.jsonl"
//! uv run scripts/similar-verses.py "$BIBLE_RS_HOME/web.jsonl" "$BIBLE_RS_HOME/similar.tsv" \
//!     --model mixedbread-ai/mxbai-embed-large-v1
//! bible-rs similar import "$BIBLE_RS_HOME/similar.tsv"
//! cp "$BIBLE_RS_HOME/similar/web.similar.zst" data/packs/
//! ```

use std::path::Path;

use anyhow::Result;

/// OpenBible.info's cross-references, CC BY.
pub const XREFS: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/packs/openbible.xrefs.zst"));
/// STEPBible-Data's words and lexicon, CC BY 4.0.
pub const STRONGS: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/packs/stepbible.strongs.zst"));

/// "Similar" verses of KR38, from a model pinned in `scripts/similar-verses.py`'s `MODELS` table.
pub const SIMILAR: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/packs/kr38.similar.zst"));
/// "Similar" verses of the bundled WEB, from a model pinned in `scripts/similar-verses.py`.
pub const SIMILAR_EN: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/packs/web.similar.zst"));

/// The bundled similar packs by translation ID, in the order they are listed.
pub const SIMILAR_PACKS: [(&str, &[u8]); 2] = [("kr38", SIMILAR), ("web", SIMILAR_EN)];

/// The module at `own` if it decodes, else the `bundled` pack.
pub fn load<T>(own: &Path, bundled: &[u8], decode: fn(&[u8]) -> Result<T>) -> Result<T> {
    match std::fs::read(own).ok().and_then(|bytes| decode(&bytes).ok()) {
        Some(module) => Ok(module),
        None => decode(bundled),
    }
}

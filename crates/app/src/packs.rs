//! The data packs built into the desktop app (`data/packs/`), and how a module is chosen: the one
//! in the data folder when it can be used, else the bundled one.
//!
//! `cargo run -p xtask -- build-data` makes the cross-reference and Strong's packs. The two made
//! from KR38 need a model and the Voikko helper, so a maintainer builds them by hand, under an
//! empty data folder, and rebuilds both when the bundled KR38 changes ([`KR38_FINGERPRINT`]):
//!
//! ```text
//! export BIBLE_RS_HOME=$(mktemp -d)
//! bible-rs similar export -t kr38 > "$BIBLE_RS_HOME/kr38.jsonl"
//! uv run scripts/similar-verses.py "$BIBLE_RS_HOME/kr38.jsonl" "$BIBLE_RS_HOME/similar.tsv" \
//!     --model sentence-transformers/paraphrase-multilingual-mpnet-base-v2
//! bible-rs similar import "$BIBLE_RS_HOME/similar.tsv"
//! bible-rs index kr38
//! cp "$BIBLE_RS_HOME/similar/kr38.similar.zst" "$BIBLE_RS_HOME/search/kr38.words.zst" data/packs/
//! ```
//!
//! The English pack is made from the bundled WEB alone (it needs no Voikko helper), and rebuilt
//! when the bundled WEB changes ([`WEB_FINGERPRINT`]):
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
/// KR38's word forms and their base forms, as the Voikko helper analyzed them.
pub const KR38_WORDS: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/packs/kr38.words.zst"));
/// [`bible_core::lemma::fingerprint`] of the KR38 text [`SIMILAR`] and [`KR38_WORDS`] were built
/// from. The similar verses don't record it, so this is what ties them to the bundled text.
pub const KR38_FINGERPRINT: &str = "a1d68b5096ffed3d";
/// [`bible_core::lemma::fingerprint`] of the WEB text [`SIMILAR_EN`] was built from.
pub const WEB_FINGERPRINT: &str = "8a652a5ddbb345da";

/// The bundled similar packs by translation ID, in the order they are listed.
pub const SIMILAR_PACKS: [(&str, &[u8]); 2] = [("kr38", SIMILAR), ("web", SIMILAR_EN)];

/// The module at `own` if it decodes, else the `bundled` pack.
pub fn load<T>(own: &Path, bundled: &[u8], decode: fn(&[u8]) -> Result<T>) -> Result<T> {
    match std::fs::read(own).ok().and_then(|bytes| decode(&bytes).ok()) {
        Some(module) => Ok(module),
        None => decode(bundled),
    }
}

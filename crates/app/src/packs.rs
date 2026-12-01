//! The data packs built into the desktop app (`data/packs/`).
//!
//! The one made from KR38 needs the Voikko helper, so a maintainer builds it by hand, under an
//! empty data folder, and rebuilds it when the bundled KR38 changes ([`KR38_FINGERPRINT`]):
//!
//! ```text
//! export BIBLE_RS_HOME=$(mktemp -d)
//! bible-rs index kr38
//! cp "$BIBLE_RS_HOME/search/kr38.words.zst" data/packs/
//! ```

/// KR38's word forms and their base forms, as the Voikko helper analyzed them.
pub const KR38_WORDS: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/packs/kr38.words.zst"));
/// [`bible_core::lemma::fingerprint`] of the KR38 text [`KR38_WORDS`] was built from.
pub const KR38_FINGERPRINT: &str = "a1d68b5096ffed3d";

//! Core of bible-rs: the verse-indexed translation model, the `.bbl` binary format, importers,
//! full-text search, reference parsing and local study storage. No GUI code lives here.

pub mod book_names_fi;
pub mod books;
pub mod bundled;
#[cfg(feature = "tls")]
pub mod catalog;
pub mod content;
pub mod copy;
#[cfg(feature = "native")]
pub mod folder;
pub mod format;
pub mod highlight;
#[cfg(feature = "import")]
pub mod import;
pub mod lemma;
#[cfg(feature = "native")]
pub mod library;
pub mod link;
pub mod model;
pub mod nlt_html;
#[cfg(feature = "native")]
pub mod online;
pub mod plans;
pub mod reference;
pub mod search;
#[cfg(feature = "native")]
pub mod secrets;
pub mod similar;
pub mod similar_orig;
pub mod similar_panel;
pub mod strongs;
pub mod study;
pub mod sync;
pub mod usfm;
pub mod xml;
pub mod xrefs;

pub use books::{BookId, ChapterIdx, Testament, VerseRef};
pub use model::{Translation, TranslationMeta};

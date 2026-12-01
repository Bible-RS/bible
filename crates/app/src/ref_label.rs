//! How the command line names a verse: with the book names of the translation it comes from.

use bible_core::reference::Reference;
use bible_core::{TranslationMeta, VerseRef};

/// "John 3:16", or "Joh. 3:16" in a Finnish translation.
pub fn ref_label(meta: &TranslationMeta, v: VerseRef) -> String {
    format!("{} {}:{}", meta.ref_name(v.book), v.chapter, v.verse)
}

/// A typed passage, a chapter or a verse range, named the same way: "Joh. 3:16–18".
pub fn passage_label(meta: &TranslationMeta, r: &Reference) -> String {
    r.display().replacen(r.book.ref_name(), meta.ref_name(r.book), 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bible_core::books::BookId;

    #[test]
    fn a_reference_is_named_in_the_translations_language() {
        let meta = |language: &str| TranslationMeta { language: language.into(), ..Default::default() };
        let john = VerseRef::new(BookId(42), 3, 16);
        assert_eq!(ref_label(&meta("fi"), john), "Joh. 3:16");
        assert_eq!(ref_label(&meta("en"), john), "John 3:16");
    }
}

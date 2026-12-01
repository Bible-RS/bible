//! Standard Finnish book names, in the style of the 1992 and 1938 church Bibles.
//!
//! Finnish translations imported from SWORD or similar sources carry no book titles of their own,
//! so [`crate::model::TranslationMeta`] falls back to this table for them instead of English.

use crate::books::{BOOK_COUNT, BookId};

/// `(short name used in references and lists, full title)` per book, in canonical order.
static NAMES: [(&str, &str); BOOK_COUNT] = [
    ("1. Moos.", "1. Mooseksen kirja"),
    ("2. Moos.", "2. Mooseksen kirja"),
    ("3. Moos.", "3. Mooseksen kirja"),
    ("4. Moos.", "4. Mooseksen kirja"),
    ("5. Moos.", "5. Mooseksen kirja"),
    ("Joos.", "Joosuan kirja"),
    ("Tuom.", "Tuomarien kirja"),
    ("Ruut.", "Ruutin kirja"),
    ("1. Sam.", "1. Samuelin kirja"),
    ("2. Sam.", "2. Samuelin kirja"),
    ("1. Kun.", "1. Kuninkaiden kirja"),
    ("2. Kun.", "2. Kuninkaiden kirja"),
    ("1. Aik.", "1. Aikakirja"),
    ("2. Aik.", "2. Aikakirja"),
    ("Esra", "Esran kirja"),
    ("Neh.", "Nehemian kirja"),
    ("Est.", "Esterin kirja"),
    ("Job", "Jobin kirja"),
    ("Ps.", "Psalmit"),
    ("Sananl.", "Sananlaskujen kirja"),
    ("Saarn.", "Saarnaajan kirja"),
    ("Laul. l.", "Laulujen laulu"),
    ("Jes.", "Jesajan kirja"),
    ("Jer.", "Jeremian kirja"),
    ("Valit.", "Valitusvirret"),
    ("Hes.", "Hesekielin kirja"),
    ("Dan.", "Danielin kirja"),
    ("Hoos.", "Hoosean kirja"),
    ("Joel", "Joelin kirja"),
    ("Aam.", "Aamoksen kirja"),
    ("Ob.", "Obadjan kirja"),
    ("Joona", "Joonan kirja"),
    ("Miika", "Miikan kirja"),
    ("Nah.", "Nahumin kirja"),
    ("Hab.", "Habakukin kirja"),
    ("Sef.", "Sefanjan kirja"),
    ("Hagg.", "Haggain kirja"),
    ("Sak.", "Sakarjan kirja"),
    ("Mal.", "Malakian kirja"),
    ("Matt.", "Matteuksen evankeliumi"),
    ("Mark.", "Markuksen evankeliumi"),
    ("Luuk.", "Luukkaan evankeliumi"),
    ("Joh.", "Johanneksen evankeliumi"),
    ("Ap. t.", "Apostolien teot"),
    ("Room.", "Kirje roomalaisille"),
    ("1. Kor.", "1. kirje korinttilaisille"),
    ("2. Kor.", "2. kirje korinttilaisille"),
    ("Gal.", "Kirje galatalaisille"),
    ("Ef.", "Kirje efesolaisille"),
    ("Fil.", "Kirje filippiläisille"),
    ("Kol.", "Kirje kolossalaisille"),
    ("1. Tess.", "1. kirje tessalonikalaisille"),
    ("2. Tess.", "2. kirje tessalonikalaisille"),
    ("1. Tim.", "1. kirje Timoteukselle"),
    ("2. Tim.", "2. kirje Timoteukselle"),
    ("Tit.", "Kirje Tiitukselle"),
    ("Filem.", "Kirje Filemonille"),
    ("Hepr.", "Kirje heprealaisille"),
    ("Jaak.", "Jaakobin kirje"),
    ("1. Piet.", "1. Pietarin kirje"),
    ("2. Piet.", "2. Pietarin kirje"),
    ("1. Joh.", "1. Johanneksen kirje"),
    ("2. Joh.", "2. Johanneksen kirje"),
    ("3. Joh.", "3. Johanneksen kirje"),
    ("Juud.", "Juudaksen kirje"),
    ("Ilm.", "Johanneksen ilmestys"),
];

/// Short Finnish name ("Ps.", "1. Moos.").
pub fn short(book: BookId) -> &'static str {
    NAMES[book.index()].0
}

/// Full Finnish title ("Psalmit", "1. Mooseksen kirja").
pub fn long(book: BookId) -> &'static str {
    NAMES[book.index()].1
}

/// Whether a language tag is Finnish ("fi", "fin", "fi-FI", "fi_FI").
pub fn is_finnish_tag(language: &str) -> bool {
    let primary = language.split(['-', '_']).next().unwrap_or("");
    primary.eq_ignore_ascii_case("fi") || primary.eq_ignore_ascii_case("fin")
}

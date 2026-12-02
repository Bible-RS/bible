//! The original Hebrew and Greek words of each verse, with Strong's numbers and a short lexicon,
//! from STEPBible-Data (TAHOT, TAGNT, TBESH, TBESG; © Tyndale House Cambridge / STEPBible.org,
//! CC BY 4.0). Verses are keyed in KJV numbering, like the canonical grid, so the words link to
//! any translation by the verse reference. The desktop app bundles the data and prefers the
//! reader's own import in the data folder; file IO belongs to the caller.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};

use crate::books::{BookId, ChapterIdx, Testament, VerseRef};

/// A Strong's number as STEPBible extends it: `G0025`, `H1254A`, `G2424G`. Packed as the
/// language's letter, the number and the extending letter (0 for none), so the forms of one base
/// number sort together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Number(u32);

impl Number {
    /// `G25`, `g0025` and `G0025` are the same number. The extending letter keeps its case:
    /// STEPBible tells a few Hebrew names apart by it (`H2148v`, `H2148V`).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let language = s.chars().next()?.to_ascii_uppercase();
        if language != 'G' && language != 'H' {
            return None;
        }
        let rest = &s[1..];
        let (digits, suffix) = match rest.as_bytes().last()? {
            &c if c.is_ascii_alphabetic() => (&rest[..rest.len() - 1], c),
            _ => (rest, 0),
        };
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: u16 = digits.parse().ok()?;
        Some(Self(u32::from_be_bytes([language as u8, (n >> 8) as u8, n as u8, suffix])))
    }

    /// The number without its extending letter.
    fn base(self) -> Self {
        Self(self.0 & !0xff)
    }

    /// H9001 and up are STEPBible's numbers for prefixes, suffixes and punctuation.
    fn is_affix(self) -> bool {
        let [language, high, low, _] = self.0.to_be_bytes();
        language == b'H' && u16::from_be_bytes([high, low]) >= 9000
    }
}

impl std::fmt::Display for Number {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [language, high, low, suffix] = self.0.to_be_bytes();
        write!(f, "{}{:04}", language as char, u16::from_be_bytes([high, low]))?;
        if suffix != 0 {
            write!(f, "{}", suffix as char)?;
        }
        Ok(())
    }
}

/// One word of the original text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    /// As written, Hebrew with its prefixes and suffixes.
    pub surface: String,
    pub translit: String,
    /// STEPBible's English rendering of this occurrence.
    pub gloss: String,
    /// The word's number; two or more for words written as one, none for a Hebrew word made
    /// only of a prefix and a suffix.
    pub numbers: Vec<Number>,
    /// The morphology code as STEPBible writes it.
    pub grammar: String,
}

/// The verse a word row is about and its text type: `Psa.3.1(3.2)#01=L` is Psalm 3:1, type `L`.
/// The English reference counts; where the King James Version numbers a verse differently
/// (TAGNT's `Act.2.11[2.10]`), the King James number does. `None` for other lines and for
/// verse 0, a psalm's title.
fn word_ref(column: &str) -> Option<(VerseRef, &str)> {
    let (reference, word) = column.split_once('#')?;
    let (_, kind) = word.split_once('=')?;
    let primary = reference.split(['(', '[', '{']).next()?;
    let (book, primary) = primary.split_once('.')?;
    let kjv = reference.split_once('[').and_then(|(_, r)| r.split_once(']')).map(|(r, _)| r);
    let (chapter, verse) = kjv.unwrap_or(primary).split_once('.')?;
    let book = BookId::from_code(book)?;
    let (chapter, verse) = (chapter.parse().ok()?, verse.parse().ok()?);
    ChapterIdx::new(book, chapter)?;
    (verse > 0).then(|| (VerseRef::new(book, chapter, verse), kind))
}

/// A Hebrew column without its morpheme separators (`/`) and paragraph marks; a doubled or
/// spaced separator stands between two words.
fn hebrew(s: &str) -> String {
    let text: String = s.split('\\').filter(|part| !matches!(part.trim(), "" | "פ" | "ס")).collect();
    text.replace("//", " ").replace('/', "")
}

/// A TAHOT row: Hebrew, transliteration, translation, tags (the word's number in braces, the
/// prefixes' and suffixes' outside them) and grammar.
///
/// The text is the reading STEPBible puts in the line: Leningrad (`L`), the Qere read in place of
/// the Ketiv (`Q`), the restored verses (`R`) and the few manuscript readings it prefers (`V`).
/// The Ketiv (`K`) and words added from the Septuagint (`X`) are variants and are left out.
fn hebrew_word(kind: &str, columns: &[&str]) -> Option<Word> {
    let [surface, translit, gloss, tags, grammar, ..] = columns else { return None };
    if kind.starts_with(['K', 'X']) || !tags.contains('{') {
        return None;
    }
    let numbers = tags
        .split('{')
        .skip(1)
        .filter_map(|t| Number::parse(t.split_once('}')?.0))
        .filter(|n| !n.is_affix())
        .collect();
    Some(Word {
        surface: hebrew(surface),
        translit: hebrew(translit),
        gloss: gloss.replace('/', " ").split_whitespace().collect::<Vec<_>>().join(" "),
        numbers,
        grammar: grammar.to_string(),
    })
}

/// A TAGNT row: `Greek (translit)`, translation, `number=grammar` (joined with `+` when one word
/// has several), dictionary form and the editions that have the word. With the word, whether
/// NA27 and NA28 have it; `None` when neither does.
fn greek_word(columns: &[&str]) -> Option<(Word, bool, bool)> {
    let [greek, gloss, tags, _, editions, ..] = columns else { return None };
    // Nestle-Aland's words, by edition: the row's type says `K`, not `N`, for the passages it
    // prints in double brackets (John 7:53–8:11, Mark 16:9–20), which translations have.
    let (na27, na28) = (editions.contains("NA27"), editions.contains("NA28"));
    if !(na27 || na28) {
        return None;
    }
    let greek = greek.replace('¶', "");
    let (surface, translit) = greek.trim().rsplit_once(" (")?;
    let (mut numbers, mut grammar) = (Vec::new(), Vec::new());
    for tag in tags.split(" + ") {
        let (number, code) = tag.split_once('=')?;
        numbers.push(Number::parse(number)?);
        grammar.push(code.trim());
    }
    let word = Word {
        surface: surface.trim().to_string(),
        translit: translit.trim_end_matches(')').to_string(),
        gloss: gloss.replace('¶', "").trim().to_string(),
        numbers,
        grammar: grammar.join(" + "),
    };
    Some((word, na27, na28))
}

/// A lexicon entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub number: Number,
    pub lemma: String,
    pub translit: String,
    /// A short meaning, such as "to love".
    pub gloss: String,
    /// Plain text, one line per line of the source.
    pub definition: String,
}

/// Collects the rows of the source files.
#[derive(Debug, Default)]
pub struct Builder {
    verses: BTreeMap<u32, Vec<Word>>,
    lexicon: BTreeMap<Number, Entry>,
}

/// A definition without its HTML: `<br>` ends a line, other tags are dropped (a `<` that starts no
/// tag, as in `<->`, stays), and TBESG's `__` indentation goes.
fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match rest.find('>').filter(|_| tag) {
            Some(end) => {
                let name = rest[1..end].trim_end_matches('/').trim();
                if name.eq_ignore_ascii_case("br") {
                    out.push('\n');
                }
                rest = &rest[end + 1..];
            }
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    let out = out.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    let lines: Vec<&str> =
        out.lines().map(|l| l.trim().trim_start_matches('_')).filter(|l| !l.is_empty()).collect();
    lines.join("\n")
}

impl Builder {
    /// Adds the word rows of a TAHOT or TAGNT file (the testament of a row's book says which);
    /// the notes and headers around them are skipped. A Greek verse is one edition's words:
    /// NA27's where NA28 lacks some of them, else NA28's (which then has all of NA27's).
    pub fn words(&mut self, text: &str) {
        let mut greek: BTreeMap<u32, Vec<(Word, bool, bool)>> = BTreeMap::new();
        for line in text.lines() {
            let columns: Vec<&str> = line.split('\t').collect();
            let Some((v, kind)) = word_ref(columns[0]) else { continue };
            match v.book.testament() {
                Testament::Old => {
                    if let Some(word) = hebrew_word(kind, &columns[1..]) {
                        self.verses.entry(v.key()).or_default().push(word);
                    }
                }
                Testament::New => {
                    if let Some(word) = greek_word(&columns[1..]) {
                        greek.entry(v.key()).or_default().push(word);
                    }
                }
            }
        }
        for (key, words) in greek {
            let na27 = words.iter().any(|&(_, na27, na28)| na27 && !na28);
            let kept: Vec<Word> =
                words.into_iter().filter(|&(_, a, b)| if na27 { a } else { b }).map(|(w, ..)| w).collect();
            if !kept.is_empty() {
                self.verses.entry(key).or_default().extend(kept);
            }
        }
    }

    /// Adds the entries of a TBESH or TBESG file: extended number, the disambiguated number
    /// the word tags use, unified number, lemma, transliteration, part of speech, short gloss
    /// and definition.
    pub fn lexicon(&mut self, text: &str) {
        for line in text.lines() {
            let columns: Vec<&str> = line.split('\t').collect();
            let [first, tagged, _, lemma, translit, _, gloss, definition, ..] = columns[..] else { continue };
            // The notes before the entries have no number in the first column.
            if Number::parse(first).is_none() {
                continue;
            }
            let Some(number) = tagged.split([' ', '=']).next().and_then(Number::parse) else { continue };
            let entry = Entry {
                number,
                lemma: lemma.trim().to_string(),
                translit: translit.trim().to_string(),
                gloss: gloss.trim().to_string(),
                definition: plain(definition),
            };
            self.lexicon.insert(number, entry);
        }
    }

    pub fn finish(self) -> Strongs {
        Strongs::new(self.verses, self.lexicon)
    }
}

/// What `query` finds among `map`'s numbers: a base number (`G2424`) every extended form, an
/// extended one (`G2424G`) itself.
fn matching<T>(map: &BTreeMap<Number, T>, query: Number) -> impl Iterator<Item = (Number, &T)> {
    let base = query.base();
    map.range(base..=Number(base.0 | 0xff))
        .map(|(&n, t)| (n, t))
        .filter(move |&(n, _)| query == base || n == query)
}

/// Every verse's words and the lexicon.
#[derive(Debug, Default)]
pub struct Strongs {
    verses: BTreeMap<u32, Vec<Word>>,
    lexicon: BTreeMap<Number, Entry>,
    /// Each word number's verse keys, in order.
    index: BTreeMap<Number, Vec<u32>>,
}

const MAGIC: &[u8; 8] = b"STRONGS\x01";
const CORRUPT: &str = "corrupt Strong's module";

fn put(out: &mut Vec<u8>, n: u32) {
    out.extend_from_slice(&n.to_le_bytes());
}

/// A string as its length in bytes and the bytes.
fn put_str(out: &mut Vec<u8>, s: &str) {
    put(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

/// The rest of a module being decoded.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n).context(CORRUPT)?;
        self.0 = rest;
        Ok(head)
    }

    fn number(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into()?))
    }

    fn string(&mut self) -> Result<String> {
        let n = self.number()? as usize;
        Ok(std::str::from_utf8(self.bytes(n)?).context(CORRUPT)?.to_string())
    }
}

impl Strongs {
    fn new(verses: BTreeMap<u32, Vec<Word>>, lexicon: BTreeMap<Number, Entry>) -> Self {
        let mut index: BTreeMap<Number, Vec<u32>> = BTreeMap::new();
        for (&key, words) in &verses {
            for &n in words.iter().flat_map(|w| &w.numbers) {
                let at = index.entry(n).or_default();
                if at.last() != Some(&key) {
                    at.push(key);
                }
            }
        }
        Self { verses, lexicon, index }
    }

    pub fn word_count(&self) -> usize {
        self.verses.values().map(Vec::len).sum()
    }

    pub fn verse_count(&self) -> usize {
        self.verses.len()
    }

    pub fn entry_count(&self) -> usize {
        self.lexicon.len()
    }

    /// The verses (KJV numbering, canonical order) with a word the number finds.
    pub fn occurrences(&self, query: Number) -> Vec<VerseRef> {
        let found = matching(&self.index, self.canonical(query));
        let keys: BTreeSet<u32> = found.flat_map(|(_, at)| at.iter().copied()).collect();
        keys.into_iter().filter_map(VerseRef::from_key).collect()
    }

    /// A compact binary form (zstd): the magic, the verses (key and words), then the lexicon.
    /// The index is rebuilt when it is read.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut raw = MAGIC.to_vec();
        put(&mut raw, self.verses.len() as u32);
        for (&key, words) in &self.verses {
            put(&mut raw, key);
            put(&mut raw, words.len() as u32);
            for w in words {
                for s in [&w.surface, &w.translit, &w.gloss, &w.grammar] {
                    put_str(&mut raw, s);
                }
                put(&mut raw, w.numbers.len() as u32);
                for n in &w.numbers {
                    put(&mut raw, n.0);
                }
            }
        }
        put(&mut raw, self.lexicon.len() as u32);
        for e in self.lexicon.values() {
            put(&mut raw, e.number.0);
            for s in [&e.lemma, &e.translit, &e.gloss, &e.definition] {
                put_str(&mut raw, s);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let out = zstd::bulk::compress(&raw, 9).context("zstd compression")?;
        #[cfg(target_arch = "wasm32")]
        let out = ruzstd::encoding::compress_to_vec(&raw[..], ruzstd::encoding::CompressionLevel::Fastest);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        use std::io::Read;
        let mut raw = Vec::new();
        #[cfg(not(target_arch = "wasm32"))]
        zstd::stream::read::Decoder::with_buffer(bytes)?.read_to_end(&mut raw)?;
        #[cfg(target_arch = "wasm32")]
        ruzstd::decoding::StreamingDecoder::new(bytes)
            .map_err(|e| anyhow::anyhow!("zstd: {e}"))?
            .read_to_end(&mut raw)?;
        let mut r = Reader(raw.strip_prefix(MAGIC).context("not a Strong's module")?);
        let mut verses = BTreeMap::new();
        for _ in 0..r.number()? {
            let key = r.number()?;
            let mut words = Vec::new();
            for _ in 0..r.number()? {
                let (surface, translit) = (r.string()?, r.string()?);
                let (gloss, grammar) = (r.string()?, r.string()?);
                let numbers = (0..r.number()?).map(|_| r.number().map(Number)).collect::<Result<_>>()?;
                words.push(Word { surface, translit, gloss, numbers, grammar });
            }
            verses.insert(key, words);
        }
        let mut lexicon = BTreeMap::new();
        for _ in 0..r.number()? {
            let number = Number(r.number()?);
            let (lemma, translit) = (r.string()?, r.string()?);
            let (gloss, definition) = (r.string()?, r.string()?);
            lexicon.insert(number, Entry { number, lemma, translit, gloss, definition });
        }
        ensure!(r.0.is_empty(), CORRUPT);
        Ok(Self::new(verses, lexicon))
    }

    /// The verse keys of the words that carry exactly `exact` (no base matching), in order.
    pub(crate) fn postings(&self, exact: Number) -> &[u32] {
        self.index.get(&exact).map_or(&[], Vec::as_slice)
    }

    /// Every verse with words, by key in canonical order.
    pub(crate) fn verse_words(&self) -> impl Iterator<Item = (u32, &[Word])> {
        self.verses.iter().map(|(&key, words)| (key, words.as_slice()))
    }

    /// The words of a verse in KJV numbering, in order; empty when the source has none.
    pub fn words(&self, v: VerseRef) -> &[Word] {
        self.verses.get(&v.key()).map_or(&[], Vec::as_slice)
    }

    /// `query` as the data writes it: an extending letter typed in the other case is turned,
    /// unless it is a number of its own as typed.
    pub fn canonical(&self, query: Number) -> Number {
        let known = |n| self.lexicon.contains_key(&n) || self.index.contains_key(&n);
        // The two cases of an ASCII letter differ in one bit.
        let other = Number(query.0 ^ 0x20);
        if query != query.base() && !known(query) && known(other) { other } else { query }
    }

    /// The lexicon entries a number finds, in the order of their letters.
    pub fn entries(&self, query: Number) -> Vec<&Entry> {
        matching(&self.lexicon, self.canonical(query)).map(|(_, e)| e).collect()
    }

    /// The entry that describes a word's number: its own; for a base number without one, the
    /// first of its extended forms (some words are tagged with a number the lexicon only has in
    /// extended forms); for an extended number without one, the base number's own. Never another
    /// extended form of an extended number: that is another sense.
    pub fn entry(&self, number: Number) -> Option<&Entry> {
        match self.lexicon.get(&number) {
            Some(e) => Some(e),
            None if number == number.base() => self.entries(number).first().copied(),
            None => self.lexicon.get(&number.base()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A few rows of STEPBible-Data (TAHOT and TAGNT, cut after the columns read here),
    // © Tyndale House Cambridge / STEPBible.org, CC BY 4.0.
    const HEBREW: &str = concat!(
        "Gen.1.1#01=L\tבְּ/רֵאשִׁ֖ית\tbe./re.Shit\tin/ beginning\tH9003/{H7225G}\tHR/Ncfsa\n",
        "Gen.1.1#02=L\tבָּרָ֣א\tba.Ra'\the created\t{H1254A}\tHVqp3ms\n",
        "Gen.1.1#07=L\tהָ/אָֽרֶץ\\׃\tha./'A.retz\tthe/ earth\tH9009/{H0776G}\\H9016\tHTd/Ncfsa\n",
        "Gen.4.8#0501=X\tנֵלְכָה\tne.le.Khah\tlet us go\t{H1980G}\tHVqi1cp\n",
        "Gen.30.11#03=Q(K)\tבָּ֣א//גָ֑ד\tbe.//gad\tit has come//good fortune\t{H0935G}//{H1409}\tHVqp3ms//Ncmsa\n",
        "Num.5.10#10=L\tל֥/וֹ\tl/o\tto <the>/ him\tH9005/{H9033}\tHRd/Sp3ms\n",
        "Psa.3.0(3.1)#01=L\tמִזְמ֥וֹר\tmiz.Mor\ta psalm\t{H4210}\tHNcmsa\n",
        "Psa.3.1(3.2)#01=L\tיְ֭הוָה\tYah.weh\tO Yahweh\t{H3068G}\tHNpt\n",
    );
    const GREEK: &str = concat!(
        "Jhn.3.16#03=NKO\tἠγάπησεν (ēgapēsen)\tloved\tG0025=V-AAI-3S\tἀγαπάω=to love\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
        "Jhn.3.16#07=NKO\tκόσμον, (kosmon)\tworld,\tG2889=N-ASM\tκόσμος=world\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
        "Jhn.3.16#11=ko\tαὐτοῦ (autou)\tof him\tG0846=P-GSM\tαὐτός=he/she/it/self\tTreg+TR+Byz\n",
        "Jhn.8.7#01=KO\tὡς (hōs)\tAs\tG5613=PRT\tὡς=which/how\tNA28+NA27+Tyn+WH+TR+Byz\n",
        "Act.2.11[2.10]#01=NKO\tἸουδαῖοί (Ioudaioi)\tJews\tG2453=N-NPM-PG\tἸουδαῖος=Jewish \tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
        "Act.2.14#03=no\tὁ (ho)\t<the>\tG3588=T-NSM\tὁ=the/this/who\tNA28+NA27+Tyn+SBL+WH+Treg\n",
        "Act.4.25#14=NKO\tἱνατί (hinati)\tso why\tG2443=CONJ + G5101=I-NSN\tἵνα=in order that/to + τίς=which?\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
    );

    // TBESG and TBESH rows with shortened definitions, same licence.
    const LEXICON: &str = concat!(
        "G0025\tG0025 =\tG0025\tἀγαπάω\tagapaō\tG:V\tto love\t <b>ἀγαπάω</b>, -ῶ, <BR /> [in LXX chiefly for אהב ;] <BR />__1. <b>Of human affection</b>: <ref='Mat.5.43'>Mat.5:43;</ref> (love<->hate, &gt; φιλέω)\n",
        "G2424\tG2424G =\tG2424G\tἸησοῦς\tIēsous\tN:N-M-P\tJesus\tJESUS\n",
        "G2424\tG2424H = a Name of\tG0912\tἸησοῦς\tIēsous\tN:N-M-P\tJesus\tBarabbas\n",
        "G2425\tG2425 =\tG2425\tἱκανός\thikanos\tG:A\tsufficient\tsufficient\n",
        "H2148a\tH2148v =\tH2148v\tזְכַרְיָה\tze.khar.yah\tN:N-M-P\tZechariah\ta man<br>of Judah\n",
        "H2148a\tH2148V =\tH2148V\tזְכַרְיָהוּ\tze.khar.yah\tN:N-M-P\tZechariah\tanother man\n",
    );

    fn at(book: &str, chapter: u8, verse: u8) -> VerseRef {
        VerseRef::new(BookId::from_code(book).unwrap(), chapter, verse)
    }

    #[test]
    fn rows_parse_to_the_main_words_of_each_verse() {
        let mut b = Builder::default();
        b.words(HEBREW);
        b.words(GREEK);
        let s = b.finish();
        let words = |v: VerseRef| -> Vec<(String, String)> {
            s.words(v)
                .iter()
                .map(|w| {
                    let numbers: Vec<String> = w.numbers.iter().map(Number::to_string).collect();
                    (w.surface.clone(), numbers.join(" "))
                })
                .collect()
        };
        let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter().map(|&(a, b)| (a.to_string(), b.to_string())).collect()
        };

        // The braced number is the word's; prefixes (H9003, H9009) stay in its surface form only.
        assert_eq!(
            words(at("GEN", 1, 1)),
            pairs(&[("בְּרֵאשִׁ֖ית", "H7225G"), ("בָּרָ֣א", "H1254A"), ("הָאָֽרֶץ׃", "H0776G")])
        );
        let first = &s.words(at("GEN", 1, 1))[0];
        assert_eq!((first.translit.as_str(), first.gloss.as_str()), ("be.re.Shit", "in beginning"));
        assert_eq!(first.grammar, "HR/Ncfsa");

        // Words added from the Septuagint are not the text.
        assert_eq!(words(at("GEN", 4, 8)), pairs(&[]));
        // A Qere of two words has both numbers.
        assert_eq!(words(at("GEN", 30, 11)), pairs(&[("בָּ֣א גָ֑ד", "H0935G H1409")]));
        // A preposition with a pronoun is a word of the verse without a number of its own.
        assert_eq!(words(at("NUM", 5, 10)), pairs(&[("ל֥וֹ", "")]));
        // The psalm's title (verse 0) is skipped; the English reference counts, not the Hebrew.
        assert_eq!(words(at("PSA", 3, 0)), pairs(&[]));
        assert_eq!(words(at("PSA", 3, 1)), pairs(&[("יְ֭הוָה", "H3068G")]));
        assert_eq!(words(at("PSA", 3, 2)), pairs(&[]));

        // Only Nestle-Aland words: αὐτοῦ, in the Textus Receptus but not there, is left out.
        assert_eq!(words(at("JHN", 3, 16)), pairs(&[("ἠγάπησεν", "G0025"), ("κόσμον,", "G2889")]));
        let loved = &s.words(at("JHN", 3, 16))[0];
        assert_eq!((loved.translit.as_str(), loved.gloss.as_str()), ("ēgapēsen", "loved"));
        assert_eq!(loved.grammar, "V-AAI-3S");
        // A reference in square brackets is the KJV's.
        assert_eq!(words(at("ACT", 2, 10)), pairs(&[("Ἰουδαῖοί", "G2453")]));
        assert_eq!(words(at("ACT", 2, 11)), pairs(&[]));
        // The editions decide, not the type: John 8 (type KO) is in Nestle-Aland, in brackets.
        assert_eq!(words(at("JHN", 8, 7)), pairs(&[("ὡς", "G5613")]));
        assert_eq!(words(at("ACT", 2, 14)), pairs(&[("ὁ", "G3588")]));
        // Two words written as one keep both numbers.
        assert_eq!(words(at("ACT", 4, 25)), pairs(&[("ἱνατί", "G2443 G5101")]));
        assert_eq!(s.words(at("ACT", 4, 25))[0].grammar, "CONJ + I-NSN");
    }

    #[test]
    fn a_verse_is_one_editions_words() {
        // Acts 16:12 in TAGNT (cut down, same licence): NA27 reads πρώτης μερίδος τῆς, NA28 τῆς
        // μερίδος. Not both: NA27's, as NA28 lacks some of its words.
        let mut b = Builder::default();
        b.words(concat!(
            "Act.16.12#05=NKO\tἐστὶν (estin)\tis\tG1510=V-PAI-3S\tεἰμί=to be\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
            "Act.16.12#06=N(k)O\tπρώτης (prōtēs)\t[the] leading [city]\tG4413J=A-GSF-S\tπρῶτος=first\tNA27\n",
            "Act.16.12#07=ko\tτῆς (tēs)\tof the\tG3588=T-GSF\tὁ=the/this/who\tNA28+Tyn+SBL+WH+Treg+TR+Byz\n",
            "Act.16.12#08=NKO\tμερίδος (meridos)\tdistrict\tG3310=N-GSF\tμερίς=part\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
            "Act.16.12#09=NK\tτῆς (tēs)\t<the>\tG3588=T-GSF\tὁ=the/this/who\tNA27+TR+Byz\n",
            "Act.16.12#10=NKO\tΜακεδονίας (Makedonias)\tof Macedonia\tG3109=N-GSF-L\tΜακεδονία=Macedonia\tNA28+NA27+Tyn+SBL+WH+Treg+TR+Byz\n",
        ));
        let s = b.finish();
        let acts: Vec<String> = s.words(at("ACT", 16, 12)).iter().map(|w| w.surface.clone()).collect();
        assert_eq!(acts, ["ἐστὶν", "πρώτης", "μερίδος", "τῆς", "Μακεδονίας"]);
    }

    fn number(s: &str) -> Number {
        Number::parse(s).unwrap()
    }

    #[test]
    fn a_number_finds_its_entry_however_it_is_written() {
        let mut b = Builder::default();
        b.lexicon(LEXICON);
        b.words("Ezr.5.1#05=L\tזְכַרְיָה\tze.khar.yah\tZechariah\t{H2148v}\tHNpm\n");
        let s = b.finish();
        let found =
            |q: &str| -> Vec<String> { s.entries(number(q)).iter().map(|e| e.number.to_string()).collect() };

        assert_eq!(number("g25").to_string(), "G0025");
        assert_eq!(found("G25"), ["G0025"]);
        assert_eq!(found("g0025"), ["G0025"]);
        // A base number finds every extended form, an extended number only itself.
        assert_eq!(found("G2424"), ["G2424G", "G2424H"]);
        assert_eq!(found("G2424H"), ["G2424H"]);
        assert_eq!(found("g2424h"), ["G2424H"]);
        assert_eq!(found("H2148v"), ["H2148v"]);
        assert!(found("G242").is_empty() && found("H25").is_empty());
        for not_a_number in ["John 3:16", "G", "25", "G25x6", "G99999999", "Heb 1"] {
            assert_eq!(Number::parse(not_a_number), None, "{not_a_number}");
        }
        // The verses follow the same rule, and the number is shown as the data writes it.
        assert_eq!(s.occurrences(number("H2148v")), [at("EZR", 5, 1)]);
        assert!(s.occurrences(number("H2148V")).is_empty());
        assert_eq!(s.canonical(number("g2424h")).to_string(), "G2424H");
        assert_eq!(s.canonical(number("H2148V")).to_string(), "H2148V");
        // A word's number without an entry of its own is described by the base number's first.
        assert_eq!(s.entry(number("G2424")).unwrap().number, number("G2424G"));
        assert_eq!(s.entry(number("G2424H")).unwrap().number, number("G2424H"));
        // An extended number the lexicon lacks is another sense: none of its siblings describes it
        // (TAHOT tags "city" in Isa 60:14 H5892I, TBESH has H5892A "excitement" and H5892B "city").
        assert!(s.entry(number("G2424J")).is_none());
        assert_eq!(s.entry(number("G2425A")).unwrap().number, number("G2425"), "the base number's own");

        let love = s.entry(number("G25")).unwrap();
        assert_eq!(
            (love.lemma.as_str(), love.translit.as_str(), love.gloss.as_str()),
            ("ἀγαπάω", "agapaō", "to love")
        );
        assert_eq!(
            love.definition,
            "ἀγαπάω, -ῶ,\n[in LXX chiefly for אהב ;]\n1. Of human affection: Mat.5:43; (love<->hate, > φιλέω)"
        );
    }

    #[test]
    fn a_module_survives_encoding() {
        let mut b = Builder::default();
        b.words(HEBREW);
        b.words(GREEK);
        b.lexicon(LEXICON);
        let s = b.finish();
        let back = Strongs::decode(&s.encode().unwrap()).unwrap();
        assert_eq!(back.verses, s.verses);
        assert_eq!(back.lexicon, s.lexicon);
        assert_eq!(back.words(at("GEN", 1, 1))[1].gloss, "he created");
        // The verses of a number, in canonical order; a base number counts every extended form.
        assert_eq!(back.occurrences(number("G25")), [at("JHN", 3, 16)]);
        assert_eq!(back.occurrences(number("H776")), [at("GEN", 1, 1)]);
        assert_eq!(back.occurrences(number("G3588")), [at("ACT", 2, 14)]);
        assert!(back.occurrences(number("H9003")).is_empty());
        assert!(Strongs::decode(b"junk").is_err());
    }
}

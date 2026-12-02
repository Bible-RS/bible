//! Word-form ("lemma") search for translations with a search module.
//!
//! A module maps every word form of a translation's text to its base forms, as a morphological
//! analyzer (Voikko, run by the app as a separate program) reads them, and stores each verse as
//! its word forms in order. A query word then matches every inflected form that shares a base
//! form with it, so `rakastaa` finds *rakasti*, *rakastakaa* and *rakastanut*.
//!
//! The analyzer is not part of this crate: the caller hands in its readings, both when building
//! a module ([`LemmaModule::build`]) and for the words of a query ([`LemmaQuery::set_readings`]).
//! Without readings a query word takes the base forms the module lists for that form, and a word
//! the module does not know matches as a prefix.
//!
//! Matching: one or two words must all match; from three words on, a verse is shown when the
//! words it matches carry at least half of the query's weight (a rare word weighs more, by
//! inverse document frequency). `"Quoted phrases"` match exactly, as in [`crate::search`], and
//! `-word` excludes every form of the word; both are hard filters. Ranking: weight, then how
//! close together the matched words are, then canonical order.

use std::ops::Range;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::books::FIRST_NT_BOOK;
use crate::model::Translation;
use crate::search::{Query, Scope};

/// The module file format; a different number is rebuilt, not read.
pub const FORMAT: u32 = 1;

/// One analyzer reading of a word, in the shape of the `voikko-morph/1` protocol (other fields
/// of the protocol are ignored).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Reading {
    pub baseform: String,
    #[serde(default)]
    pub wordbases: String,
    #[serde(default)]
    pub participle: String,
}

/// The base forms a word is indexed and searched under: every reading's base form, lower-cased,
/// and for a participle also its verb, the first base in `wordbases` (`+rakaste(rakastaa)+t+tu(+tu)`
/// → `rakastaa`), so *rakastettu* is found by *rakastaa*.
pub fn base_forms(readings: &[Reading]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let s = s.to_lowercase();
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    for r in readings {
        add(&r.baseform);
        if !r.participle.is_empty() {
            let verb = r
                .wordbases
                .split('(')
                .skip(1)
                .filter_map(|p| p.split(')').next())
                .find(|b| !b.starts_with('+') && !b.is_empty());
            if let Some(v) = verb {
                add(v);
            }
        }
    }
    out
}

/// Splits text into (lower-cased word, byte range) pairs. Letters keep their accents (the
/// analyzer needs them: *sää* is not *saa*); an apostrophe between letters stays in the word.
pub fn tokens(text: &str) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut cur = String::new();
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if c.is_alphanumeric() {
            if start.is_none() {
                start = Some(i);
            }
            cur.extend(c.to_lowercase());
        } else if matches!(c, '\'' | '’' | 'ʼ')
            && start.is_some()
            && iter.peek().is_some_and(|(_, n)| n.is_alphanumeric())
        {
            cur.push(c);
        } else if let Some(s) = start.take() {
            out.push((std::mem::take(&mut cur), s..i));
        }
    }
    if let Some(s) = start {
        out.push((cur, s..text.len()));
    }
    out
}

/// Every distinct word form of the translation, sorted: what the caller analyzes to build.
pub fn vocabulary(t: &Translation) -> Vec<String> {
    let mut set = std::collections::BTreeSet::new();
    for i in 0..t.verses.len() as u32 {
        let text = t.verse_view(i).expect("in range").plain_text();
        for (w, _) in tokens(&text) {
            set.insert(w);
        }
    }
    set.into_iter().collect()
}

/// A hash (FNV-1a, 64 bits) over every verse's place, number range and text, so a module built
/// for other text, or the same text divided into verses differently, is not used.
pub fn fingerprint(t: &Translation) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for i in 0..t.verses.len() as u32 {
        let v = t.verse_view(i).expect("in range");
        eat(&(v.chapter.index() as u32).to_le_bytes());
        eat(&[v.number, v.number_end]);
        eat(v.plain_text().as_bytes());
        eat(&[0]);
    }
    format!("{h:016x}")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ModuleData {
    format: u32,
    translation: String,
    fingerprint: String,
    analyzer: String,
    /// Sorted base forms; a lemma id is a position here.
    lemmas: Vec<String>,
    /// Sorted word forms; a form id is a position here.
    forms: Vec<String>,
    /// `form_lemmas[form]`: its base forms (an unknown word: itself).
    form_lemmas: Vec<Vec<u32>>,
    /// Every verse's word forms in order: `tokens[starts[v]..starts[v + 1]]`.
    tokens: Vec<u32>,
    starts: Vec<u32>,
}

/// A translation's search module. See the module docs.
#[derive(Debug, Clone)]
pub struct LemmaModule {
    data: ModuleData,
    /// `lemma_forms[lemma]`: the forms that have it.
    lemma_forms: Vec<Vec<u32>>,
}

impl LemmaModule {
    /// Builds a module from the analyzer's `readings` of `forms` (as [`vocabulary`] lists them;
    /// `readings[i]` belongs to `forms[i]`, empty when the analyzer does not know the word).
    pub fn build(t: &Translation, analyzer: &str, forms: &[String], readings: &[Vec<Reading>]) -> Self {
        assert_eq!(forms.len(), readings.len(), "one reading list per form");
        let mut pairs: Vec<(String, Vec<String>)> = forms
            .iter()
            .zip(readings)
            .map(|(f, r)| {
                let mut b = base_forms(r);
                if b.is_empty() {
                    b.push(f.clone());
                }
                (f.clone(), b)
            })
            .collect();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs.dedup_by(|a, b| a.0 == b.0);
        let mut lemmas: Vec<String> = pairs.iter().flat_map(|(_, b)| b.iter().cloned()).collect();
        lemmas.sort();
        lemmas.dedup();
        let lemma_id = |s: &str| lemmas.binary_search_by(|l| l.as_str().cmp(s)).expect("listed") as u32;
        let form_lemmas: Vec<Vec<u32>> =
            pairs.iter().map(|(_, b)| b.iter().map(|l| lemma_id(l)).collect()).collect();
        let forms: Vec<String> = pairs.into_iter().map(|(f, _)| f).collect();
        let mut tokens_out = Vec::new();
        let mut starts = Vec::with_capacity(t.verses.len() + 1);
        for i in 0..t.verses.len() as u32 {
            starts.push(tokens_out.len() as u32);
            let text = t.verse_view(i).expect("in range").plain_text();
            for (w, _) in tokens(&text) {
                let id = forms.binary_search(&w).expect("forms come from this translation's vocabulary");
                tokens_out.push(id as u32);
            }
        }
        starts.push(tokens_out.len() as u32);
        let data = ModuleData {
            format: FORMAT,
            translation: t.meta.id.clone(),
            fingerprint: fingerprint(t),
            analyzer: analyzer.to_string(),
            lemmas,
            forms,
            form_lemmas,
            tokens: tokens_out,
            starts,
        };
        Self::from_data(data)
    }

    fn from_data(data: ModuleData) -> Self {
        let mut lemma_forms = vec![Vec::new(); data.lemmas.len()];
        for (f, ls) in data.form_lemmas.iter().enumerate() {
            for &l in ls {
                lemma_forms[l as usize].push(f as u32);
            }
        }
        Self { data, lemma_forms }
    }

    pub fn translation(&self) -> &str {
        &self.data.translation
    }

    pub fn analyzer(&self) -> &str {
        &self.data.analyzer
    }

    /// Whether the module was built from exactly this translation's text and verse division.
    pub fn is_current(&self, t: &Translation) -> bool {
        self.data.translation == t.meta.id
            && self.data.starts.len() == t.verses.len() + 1
            && self.data.fingerprint == fingerprint(t)
    }

    /// The module as bytes: zstd-compressed JSON.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let json = serde_json::to_vec(&self.data)?;
        #[cfg(not(target_arch = "wasm32"))]
        let out = zstd::bulk::compress(&json, 9).context("zstd compression")?;
        #[cfg(target_arch = "wasm32")]
        let out = ruzstd::encoding::compress_to_vec(&json[..], ruzstd::encoding::CompressionLevel::Fastest);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        use std::io::Read;
        let mut json = Vec::new();
        #[cfg(not(target_arch = "wasm32"))]
        zstd::stream::read::Decoder::with_buffer(bytes)?.read_to_end(&mut json)?;
        #[cfg(target_arch = "wasm32")]
        ruzstd::decoding::StreamingDecoder::new(bytes)
            .map_err(|e| anyhow::anyhow!("zstd: {e}"))?
            .read_to_end(&mut json)?;
        let data: ModuleData = serde_json::from_slice(&json).context("search module")?;
        ensure!(data.format == FORMAT, "search module format {} (this build reads {FORMAT})", data.format);
        ensure!(data.form_lemmas.len() == data.forms.len(), "corrupt search module");
        ensure!(
            data.tokens.iter().all(|&f| (f as usize) < data.forms.len())
                && data.form_lemmas.iter().flatten().all(|&l| (l as usize) < data.lemmas.len())
                && data.starts.windows(2).all(|w| w[0] <= w[1])
                && data.starts.last().is_some_and(|&e| e as usize == data.tokens.len()),
            "corrupt search module"
        );
        Ok(Self::from_data(data))
    }

    /// The base forms the module lists for a word form, if the text has it.
    pub fn base_forms_of(&self, form: &str) -> Option<Vec<String>> {
        let f = self.data.forms.binary_search_by(|x| x.as_str().cmp(form)).ok()?;
        Some(self.data.form_lemmas[f].iter().map(|&l| self.data.lemmas[l as usize].clone()).collect())
    }

    /// Prepares `query` against this module: which forms each query word matches.
    pub fn matcher<'a>(&'a self, query: &'a LemmaQuery) -> Matcher<'a> {
        let mut masks = vec![0u64; self.data.forms.len()];
        for (bit, w) in query.words.iter().enumerate().take(MAX_WORDS) {
            for f in self.forms_for(w) {
                masks[f as usize] |= 1 << bit;
            }
        }
        for w in &query.excluded {
            for f in self.forms_for(w) {
                masks[f as usize] |= EXCLUDED;
            }
        }
        Matcher { module: self, query, masks, words: query.words.len().min(MAX_WORDS) }
    }

    /// Ranked search; see the module docs.
    pub fn search(&self, t: &Translation, query: &LemmaQuery, scope: Scope) -> LemmaOutcome {
        let start = Instant::now();
        let mut out = self.matcher(query).search(t, scope);
        out.elapsed = start.elapsed();
        out
    }

    /// The forms a query word matches: those sharing a base form with it (from the analyzer, else
    /// the module's own lists); when the word is the
    /// unfinished last one, also forms and base forms it begins; when nothing gives it base
    /// forms, forms it begins.
    fn forms_for(&self, w: &QueryWord) -> Vec<u32> {
        let d = &self.data;
        let lemmas = w.base_forms.clone().or_else(|| self.base_forms_of(&w.text)).or_else(|| {
            // A base form the text has only inflected (`rakastaa`) is still one.
            d.lemmas.binary_search(&w.text).is_ok().then(|| vec![w.text.clone()])
        });
        let mut out = Vec::new();
        if let Some(ls) = &lemmas {
            for l in ls {
                if let Ok(id) = d.lemmas.binary_search(l) {
                    out.extend_from_slice(&self.lemma_forms[id]);
                }
            }
        }
        if w.prefix || (lemmas.is_none() && !w.whole) {
            out.extend((prefix_range(&d.forms, &w.text)).map(|f| f as u32));
        }
        if w.prefix {
            for id in prefix_range(&d.lemmas, &w.text) {
                out.extend_from_slice(&self.lemma_forms[id]);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

fn prefix_range(sorted: &[String], prefix: &str) -> Range<usize> {
    let lo = sorted.partition_point(|s| s.as_str() < prefix);
    let hi = lo + sorted[lo..].partition_point(|s| s.starts_with(prefix));
    lo..hi
}

/// Query words beyond this many are ignored (one bit each in a `u64`, one bit for exclusions).
const MAX_WORDS: usize = 63;
const EXCLUDED: u64 = 1 << 63;

/// The set bits of `m`.
fn bits(mut m: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        (m != 0).then(|| {
            let b = m.trailing_zeros() as usize;
            m &= m - 1;
            b
        })
    })
}

/// A query prepared against a module.
pub struct Matcher<'a> {
    module: &'a LemmaModule,
    query: &'a LemmaQuery,
    /// Per form: the query words it matches (bit per word) and [`EXCLUDED`].
    masks: Vec<u64>,
    words: usize,
}

impl Matcher<'_> {
    pub fn search(&self, t: &Translation, scope: Scope) -> LemmaOutcome {
        let d = &self.module.data;
        let verses = match scope {
            Scope::All => 0..t.verses.len() as u32,
            Scope::OldTestament => 0..t.book_verse_range(FIRST_NT_BOOK).start,
            Scope::NewTestament => t.book_verse_range(FIRST_NT_BOOK).start..t.verses.len() as u32,
            Scope::Book(b) => t.book_verse_range(b),
        };
        let none = LemmaOutcome { verses: Vec::new(), full: 0, elapsed: Duration::ZERO };
        let phrases = !self.query.phrases.terms.is_empty();
        if (self.words == 0 && !phrases) || verses.is_empty() || d.starts.len() != t.verses.len() + 1 {
            return none;
        }
        let index = t.search_index();
        let phrase_hits = phrases.then(|| {
            let q = Query { terms: self.query.phrases.terms.clone(), excluded: Vec::new() };
            index.search(t, &q, scope)
        });
        let mut phrase_excluded: Vec<u32> = Vec::new();
        for term in &self.query.phrases.excluded {
            let q = Query { terms: vec![term.clone()], excluded: Vec::new() };
            phrase_excluded.extend(index.search(t, &q, scope));
        }
        phrase_excluded.sort_unstable();
        let all: u64 = (1u64 << self.words) - 1;
        // Candidates: verses with at least one word (or, with no words, every phrase hit).
        let mut cands: Vec<(u32, u64)> = Vec::new();
        let mut df = [0u32; MAX_WORDS];
        let visit = |v: u32, cands: &mut Vec<(u32, u64)>, df: &mut [u32; MAX_WORDS]| {
            let m = self.verse_mask(v);
            if m & EXCLUDED != 0 || (self.words > 0 && m == 0) {
                return;
            }
            for (bit, n) in df.iter_mut().enumerate().take(self.words) {
                *n += u32::from(m & (1 << bit) != 0);
            }
            cands.push((v, m));
        };
        match &phrase_hits {
            Some(hits) => hits.iter().for_each(|&v| visit(v, &mut cands, &mut df)),
            None => verses.clone().for_each(|v| visit(v, &mut cands, &mut df)),
        }
        cands.retain(|(v, _)| phrase_excluded.binary_search(v).is_err());
        // Weights: rarer words weigh more. A word no verse has weighs as one found once.
        let n = verses.len() as f64;
        let weight: Vec<f64> =
            df[..self.words].iter().map(|&k| (1.0 + n / f64::from(k.max(1))).ln()).collect();
        let total: f64 = weight.iter().sum();
        let score =
            |m: u64| -> f64 { (0..self.words).filter(|b| m & (1 << b) != 0).map(|b| weight[b]).sum() };
        let mut ranked: Vec<(u32, u64, f64, usize)> = cands
            .into_iter()
            .filter(|&(_, m)| if self.words <= 2 { m & all == all } else { score(m) * 2.0 >= total - 1e-9 })
            .map(|(v, m)| (v, m, score(m), self.span(v, m & all)))
            .collect();
        ranked.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.3.cmp(&b.3)).then(a.0.cmp(&b.0)));
        let full = ranked.iter().filter(|r| r.1 & all == all).count();
        LemmaOutcome { verses: ranked.into_iter().map(|r| r.0).collect(), full, elapsed: Duration::ZERO }
    }

    fn verse_tokens(&self, v: u32) -> &[u32] {
        let d = &self.module.data;
        &d.tokens[d.starts[v as usize] as usize..d.starts[v as usize + 1] as usize]
    }

    fn verse_mask(&self, v: u32) -> u64 {
        self.verse_tokens(v).iter().fold(0, |m, &f| m | self.masks[f as usize])
    }

    /// The fewest words a stretch of the verse spans that holds every word of `need`.
    fn span(&self, v: u32, need: u64) -> usize {
        if need.count_ones() < 2 {
            return 0;
        }
        let toks: Vec<u64> = self.verse_tokens(v).iter().map(|&f| self.masks[f as usize] & need).collect();
        let mut counts = [0u32; MAX_WORDS];
        let mut have = 0u64;
        let mut best = usize::MAX;
        let mut lo = 0;
        for (hi, &m) in toks.iter().enumerate() {
            for b in bits(m) {
                counts[b] += 1;
                have |= 1 << b;
            }
            while have == need {
                best = best.min(hi - lo);
                for b in bits(toks[lo]) {
                    counts[b] -= 1;
                    if counts[b] == 0 {
                        have &= !(1 << b);
                    }
                }
                lo += 1;
            }
        }
        best
    }

    /// Byte ranges in verse `v`'s plain text that a query word or phrase matches, for
    /// highlighting.
    pub fn match_ranges(&self, t: &Translation, v: u32) -> Vec<Range<usize>> {
        let Some(view) = t.verse_view(v) else { return Vec::new() };
        if self.module.data.starts.len() != t.verses.len() + 1 {
            return Vec::new();
        }
        let text = view.plain_text();
        let all: u64 = (1u64 << self.words) - 1;
        let mut out: Vec<Range<usize>> = tokens(&text)
            .into_iter()
            .zip(self.verse_tokens(v))
            .filter(|(_, f)| self.masks[**f as usize] & all != 0)
            .map(|((_, r), _)| r)
            .collect();
        out.extend(self.query.phrases.match_ranges(&text));
        out.sort_by_key(|r| r.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(out.len());
        for r in out {
            match merged.last_mut() {
                Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                _ => merged.push(r),
            }
        }
        merged
    }
}

/// A word of a lemma query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryWord {
    /// Lower-cased, letters as typed.
    pub text: String,
    /// The unfinished last word (no space after it yet): it also matches as a prefix.
    pub prefix: bool,
    /// Only whole words were asked for: it never matches as a prefix.
    pub whole: bool,
    /// Base forms from the analyzer, once known.
    pub base_forms: Option<Vec<String>>,
}

/// A parsed lemma query: bare words, `-excluded` words and `"quoted phrases"`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LemmaQuery {
    pub words: Vec<QueryWord>,
    pub excluded: Vec<QueryWord>,
    /// The quoted phrases (and `-"excluded phrases"`), matched exactly by [`crate::search`].
    pub phrases: Query,
}

impl LemmaQuery {
    pub fn parse(input: &str) -> Self {
        let mut q = LemmaQuery::default();
        let mut phrases = String::new();
        let unfinished = !input.ends_with(char::is_whitespace);
        let mut rest = input.trim_start();
        while !rest.is_empty() {
            let (negated, body) = match rest.strip_prefix('-') {
                Some(b) if !b.starts_with(char::is_whitespace) && !b.is_empty() => (true, b),
                _ => (false, rest),
            };
            if let Some(b) = body.strip_prefix(['"', '“', '”']) {
                let (inner, next) = match b.find(['"', '“', '”']) {
                    Some(end) => {
                        let close = b[end..].chars().next().map_or(1, char::len_utf8);
                        (&b[..end], &b[end + close..])
                    }
                    None => (b, ""),
                };
                phrases.push_str(if negated { " -\"" } else { " \"" });
                phrases.push_str(inner);
                phrases.push('"');
                rest = next.trim_start();
                continue;
            }
            let end = body.find(char::is_whitespace).unwrap_or(body.len());
            let last = end == body.len();
            for (w, _) in tokens(&body[..end]) {
                let word = QueryWord { text: w, prefix: false, whole: false, base_forms: None };
                if negated { q.excluded.push(word) } else { q.words.push(word) }
            }
            if last
                && unfinished
                && !negated
                && let Some(w) = q.words.last_mut()
            {
                w.prefix = true;
            }
            rest = body[end..].trim_start();
        }
        q.phrases = Query::parse(&phrases, false);
        q
    }

    /// Whole words only: no word matches as a prefix, not even the unfinished last one or one
    /// nobody knows.
    pub fn whole_words(&mut self) {
        for w in self.words.iter_mut().chain(&mut self.excluded) {
            w.prefix = false;
            w.whole = true;
        }
        // Quoted phrases and exclusions end in a prefix too, unless told otherwise.
        for t in self.phrases.terms.iter_mut().chain(&mut self.phrases.excluded) {
            t.whole_last = true;
        }
    }

    /// The distinct words to ask the analyzer about.
    pub fn words_to_analyze(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for w in self.words.iter().chain(&self.excluded) {
            if !out.contains(&w.text) {
                out.push(w.text.clone());
            }
        }
        out
    }

    /// Gives `word` the analyzer's readings. An unknown word (no readings) keeps none, so it
    /// falls back to the module's forms or to a prefix.
    pub fn set_readings(&mut self, word: &str, readings: &[Reading]) {
        let b = base_forms(readings);
        if b.is_empty() {
            return;
        }
        for w in self.words.iter_mut().chain(&mut self.excluded) {
            if w.text == word {
                w.base_forms = Some(b.clone());
            }
        }
    }
}

/// A lemma search's result: verses ranked; the first `full` match every word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LemmaOutcome {
    pub verses: Vec<u32>,
    pub full: usize,
    pub elapsed: Duration,
}

impl LemmaOutcome {
    pub fn full_matches(&self) -> &[u32] {
        &self.verses[..self.full]
    }

    pub fn partial_matches(&self) -> &[u32] {
        &self.verses[self.full..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::BookId;
    use crate::model::{TranslationBuilder, TranslationMeta};

    // Public-domain text: the Finnish Bible of 1933/38. The readings below are written by hand in
    // the shape of the analyzer protocol.
    fn kr38() -> Translation {
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "kr38".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(0));
        b.begin_chapter(1);
        b.begin_verse(1, 1);
        b.text("Alussa loi Jumala taivaan ja maan.");
        b.begin_book(BookId(39));
        b.begin_chapter(5);
        b.begin_verse(44, 44);
        b.text("Mutta minä sanon teille: rakastakaa vihollisianne ja rukoilkaa niiden puolesta, jotka teitä vainoavat,");
        b.begin_book(BookId(42));
        b.begin_chapter(3);
        b.begin_verse(16, 16);
        b.text("Sillä niin on Jumala maailmaa rakastanut, että hän antoi ainokaisen Poikansa, ettei yksikään, joka häneen uskoo, hukkuisi, vaan hänellä olisi iankaikkinen elämä.");
        b.begin_chapter(13);
        b.begin_verse(34, 34);
        b.text("Uuden käskyn minä annan teille, että rakastatte toisianne; niinkuin minä olen teitä rakastanut, niin myös te rakastakaa toisianne.");
        b.begin_book(BookId(61));
        b.begin_chapter(4);
        b.begin_verse(9, 9);
        b.text("Siinä Jumalan rakkaus ilmestyi meidän keskuudessamme, että Jumala lähetti ainokaisen Poikansa maailmaan, että me eläisimme hänen kauttansa.");
        b.finish()
    }

    fn r(baseform: &str) -> Reading {
        Reading { baseform: baseform.into(), ..Reading::default() }
    }

    fn fixture(form: &str) -> Vec<Reading> {
        match form {
            "rakastanut" => vec![Reading {
                baseform: "rakastanut".into(),
                wordbases: "+rakasta(rakastaa)+n+ut(+ut)".into(),
                participle: "past_active".into(),
            }],
            "rakastatte" | "rakastakaa" => vec![r("rakastaa")],
            "jumala" => vec![r("jumala"), r("Jumala")],
            "jumalan" => vec![r("jumala")],
            "maailmaa" | "maailmaan" => vec![r("maailma")],
            "antoi" | "annan" => vec![r("antaa")],
            "poikansa" => vec![r("poika")],
            "rakkaus" => vec![r("rakkaus")],
            "ainokaisen" => vec![r("ainokainen")],
            "loi" => vec![r("luoda")],
            _ => Vec::new(),
        }
    }

    fn module(t: &Translation) -> LemmaModule {
        let forms = vocabulary(t);
        let readings: Vec<Vec<Reading>> = forms.iter().map(|f| fixture(f)).collect();
        LemmaModule::build(t, "test 1", &forms, &readings)
    }

    fn refs(t: &Translation, verses: &[u32]) -> Vec<String> {
        verses.iter().map(|&i| t.verse_view(i).unwrap().reference().to_string()).collect()
    }

    fn find(t: &Translation, m: &LemmaModule, q: &LemmaQuery, scope: Scope) -> (Vec<String>, Vec<String>) {
        let out = m.search(t, q, scope);
        (refs(t, out.full_matches()), refs(t, out.partial_matches()))
    }

    #[test]
    fn lemma_participle_gives_its_verb() {
        let rakastettu = Reading {
            baseform: "rakastettu".into(),
            wordbases: "+rakaste(rakastaa)+t+tu(+tu)".into(),
            participle: "past_passive".into(),
        };
        assert_eq!(base_forms(&[rakastettu, r("Rakastettu")]), ["rakastettu", "rakastaa"]);
        // A derivation has no participle: only its own base form.
        let rakastaja = Reading {
            baseform: "rakastaja".into(),
            wordbases: "+rakasta(rakastaa)+ja(+ja)".into(),
            ..Reading::default()
        };
        assert_eq!(base_forms(&[rakastaja]), ["rakastaja"]);
    }

    #[test]
    fn lemma_finds_every_inflected_form() {
        let t = kr38();
        let m = module(&t);
        let (full, partial) = find(&t, &m, &LemmaQuery::parse("rakastaa "), Scope::All);
        assert_eq!(full, ["Matthew 5:44", "John 3:16", "John 13:34"]);
        assert!(partial.is_empty());
        // A form the text lacks still finds the others once the analyzer has read it.
        let mut q = LemmaQuery::parse("rakastaisimme ");
        assert!(m.search(&t, &q, Scope::All).verses.is_empty());
        q.set_readings("rakastaisimme", &[r("rakastaa")]);
        assert_eq!(m.search(&t, &q, Scope::All).verses.len(), 3);
        // Original letters are kept and the case of the text does not matter.
        assert_eq!(find(&t, &m, &LemmaQuery::parse("JUMALA "), Scope::All).0.len(), 3);
    }

    #[test]
    fn lemma_three_words_allow_missing_ones_by_weight() {
        let t = kr38();
        let m = module(&t);
        let mut q = LemmaQuery::parse("jumala rakasti maailmaa antoi poikansa");
        q.set_readings("rakasti", &[r("rakastaa")]);
        let (full, partial) = find(&t, &m, &q, Scope::All);
        assert_eq!(full, ["John 3:16"]);
        // Jumala, maailma and poika: over half the weight. John 13:34 (rakastaa, antaa) is not.
        assert_eq!(partial, ["1 John 4:9"]);
    }

    #[test]
    fn lemma_one_or_two_words_are_all_required() {
        let t = kr38();
        let m = module(&t);
        let (full, partial) = find(&t, &m, &LemmaQuery::parse("jumala poikansa "), Scope::All);
        // 1 John 4:9 first: its words are closer together.
        assert_eq!((full, partial), (vec!["1 John 4:9".to_string(), "John 3:16".to_string()], vec![]));
        // Of two words, one missing finds nothing.
        assert!(m.search(&t, &LemmaQuery::parse("jumala kaste "), Scope::All).verses.is_empty());
    }

    #[test]
    fn lemma_ranking_prefers_words_close_together() {
        let t = kr38();
        let m = module(&t);
        // Both verses hold jumala and maailma; in 1 John 4:9 they are farther apart.
        let (full, _) = find(&t, &m, &LemmaQuery::parse("maailma jumala "), Scope::All);
        assert_eq!(full, ["John 3:16", "1 John 4:9"]);
    }

    #[test]
    fn lemma_unfinished_last_word_is_also_a_prefix() {
        let t = kr38();
        let m = module(&t);
        let mut q = LemmaQuery::parse("rakas");
        q.set_readings("rakas", &[r("rakas")]);
        assert_eq!(m.search(&t, &q, Scope::All).verses.len(), 3);
        // Finished, it is the adjective, which the text does not have.
        let mut q = LemmaQuery::parse("rakas ");
        q.set_readings("rakas", &[r("rakas")]);
        assert!(m.search(&t, &q, Scope::All).verses.is_empty());
        // A word nobody knows matches as a prefix: unknown words are indexed as they are.
        assert_eq!(find(&t, &m, &LemmaQuery::parse("niink "), Scope::All).0, ["John 13:34"]);
        // Unless whole words are asked for.
        let mut q = LemmaQuery::parse("niink ");
        q.whole_words();
        assert!(m.search(&t, &q, Scope::All).verses.is_empty());
    }

    #[test]
    fn lemma_whole_words_also_covers_quoted_phrases_and_exclusions() {
        let t = kr38();
        let m = module(&t);
        // A fragment ends a phrase as a prefix, and an excluded fragment excludes as a prefix.
        let (full, _) = find(&t, &m, &LemmaQuery::parse("\"ainokaisen poikan\""), Scope::All);
        assert_eq!(full, ["John 3:16", "1 John 4:9"]);
        let (full, _) = find(&t, &m, &LemmaQuery::parse("\"ainokaisen poikansa\" -\"maailma\""), Scope::All);
        assert!(full.is_empty());
        // With whole words neither does: the phrase finds nothing, the exclusion excludes nothing.
        let mut q = LemmaQuery::parse("\"ainokaisen poikan\"");
        q.whole_words();
        assert!(m.search(&t, &q, Scope::All).verses.is_empty());
        let mut q = LemmaQuery::parse("\"ainokaisen poikansa\" -\"maailma\"");
        q.whole_words();
        let (full, _) = find(&t, &m, &q, Scope::All);
        assert_eq!(full, ["John 3:16", "1 John 4:9"]);
    }

    #[test]
    fn lemma_phrases_exclusions_and_scope_are_hard_filters() {
        let t = kr38();
        let m = module(&t);
        let (full, _) = find(&t, &m, &LemmaQuery::parse("rakastaa -jumala"), Scope::All);
        assert_eq!(full, ["Matthew 5:44", "John 13:34"]);
        let (full, _) = find(&t, &m, &LemmaQuery::parse("rakastaa \"toisianne\""), Scope::All);
        assert_eq!(full, ["John 13:34"]);
        let (full, _) =
            find(&t, &m, &LemmaQuery::parse("\"ainokaisen poikansa\" -\"maailmaan\""), Scope::All);
        assert_eq!(full, ["John 3:16"]);
        // A phrase is never relaxed, even among three words or more.
        let q = LemmaQuery::parse("jumala maailmaa poikansa \"taivaan\"");
        assert!(m.search(&t, &q, Scope::All).verses.is_empty());
        let (full, _) = find(&t, &m, &LemmaQuery::parse("jumala "), Scope::OldTestament);
        assert_eq!(full, ["Genesis 1:1"]);
        let (full, _) = find(&t, &m, &LemmaQuery::parse("jumala "), Scope::Book(BookId(61)));
        assert_eq!(full, ["1 John 4:9"]);
    }

    #[test]
    fn lemma_match_ranges_cover_every_matched_form() {
        let t = kr38();
        let m = module(&t);
        let q = LemmaQuery::parse("rakastaa \"toisianne\"");
        let v = m.search(&t, &q, Scope::All).verses[0];
        let text = t.verse_view(v).unwrap().plain_text();
        let parts: Vec<&str> = m.matcher(&q).match_ranges(&t, v).into_iter().map(|r| &text[r]).collect();
        assert_eq!(parts, ["rakastatte", "toisianne", "rakastanut", "rakastakaa", "toisianne"]);
    }

    #[test]
    fn lemma_module_round_trips_and_detects_other_text() {
        let t = kr38();
        let m = module(&t);
        let back = LemmaModule::decode(&m.encode().unwrap()).unwrap();
        assert!(back.is_current(&t));
        assert_eq!(back.base_forms_of("rakastanut").unwrap(), ["rakastanut", "rakastaa"]);
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "kr38".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(0));
        b.begin_chapter(1);
        b.begin_verse(1, 1);
        b.text("Alussa loi Jumala taivaan ja maan!");
        assert!(!back.is_current(&b.finish()));
        assert!(LemmaModule::decode(b"not a module").is_err());
    }
}

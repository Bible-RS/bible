//! Word-form search in the sidebar (see [`bible_core::lemma`]). With a current search module
//! for the translation and **Word forms** on, a search matches every form of its words; else
//! the exact search runs as before. Kept out of `sidebar.rs`, which only calls in here.
//!
//! Nothing here blocks the UI: the module is read and checked on a thread once per
//! translation, and the query's words go to one long-lived `voikko-morph` helper on
//! another. A search runs at once with what is known (the module's own word lists and prefixes);
//! when the helper's base forms arrive they are cached per word, and the search runs again only
//! if they belong to the words of the query still shown.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use bible_core::Translation;
use bible_core::lemma::{LemmaModule, LemmaQuery, Reading};
use bible_core::search::Scope;
use eframe::egui::{self, Align2, FontId, Rect, Sense, Ui, pos2, vec2};

use super::{Entry, EntryKind, ITEM_PAD, LIST_INSET, kwic_start};
use crate::lang_voikko::Analyzer;
use crate::theme::{self, Palette, text};
use crate::widgets;
use crate::word_search::{self, Module};

/// A search's verses; `full` is `Some(n)` for a word-form search whose first `n` verses match
/// every word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Found {
    pub verses: Vec<u32>,
    pub full: Option<usize>,
    pub elapsed: Duration,
}

/// Word-form search when `module` is there and `enabled`, else the exact search as before.
/// `readings` are the analyzer's, by word, as far as known.
pub(super) fn dispatch(
    t: &Translation,
    input: &str,
    scope: Scope,
    whole_words: bool,
    module: Option<&LemmaModule>,
    enabled: bool,
    readings: &HashMap<String, Vec<Reading>>,
) -> (Found, Option<LemmaQuery>) {
    match module.filter(|_| enabled) {
        Some(m) => {
            let mut q = LemmaQuery::parse(input);
            if whole_words {
                q.whole_words();
            }
            for w in q.words_to_analyze() {
                if let Some(r) = readings.get(&w) {
                    q.set_readings(&w, r);
                }
            }
            let out = m.search(t, &q, scope);
            (Found { verses: out.verses, full: Some(out.full), elapsed: out.elapsed }, Some(q))
        }
        None => {
            let out = bible_core::search::run(t, input, scope, whole_words);
            (Found { verses: out.verses, full: None, elapsed: out.elapsed }, None)
        }
    }
}

enum State {
    Loading,
    Missing,
    Stale,
    Ready(Arc<LemmaModule>),
}

type Loaded = (String, State);
type Analyzed = Result<Vec<(String, Vec<Reading>)>, String>;

/// The last search, when it was by word form.
struct Active {
    module: Arc<LemmaModule>,
    query: LemmaQuery,
    full: usize,
    /// Highlight ranges of the first results, worked out while laying the list out.
    ranges: HashMap<u32, Vec<Range<usize>>>,
}

/// The sidebar's word-form search state.
pub(super) struct WordForms {
    /// The **Word forms** checkbox.
    enabled: bool,
    modules: HashMap<String, State>,
    loaded: (Sender<Loaded>, Receiver<Loaded>),
    analyzer: Option<Sender<Vec<String>>>,
    analyzed: (Sender<Analyzed>, Receiver<Analyzed>),
    /// Why the helper is not there; no more requests then.
    analyzer_down: Option<String>,
    readings: HashMap<String, Vec<Reading>>,
    pending: HashSet<String>,
    /// The words of the query last searched by word form.
    words: Vec<String>,
    dirty: bool,
    active: Option<Active>,
}

impl Default for WordForms {
    fn default() -> Self {
        Self {
            enabled: true,
            modules: HashMap::new(),
            loaded: channel(),
            analyzer: None,
            analyzed: channel(),
            analyzer_down: None,
            readings: HashMap::new(),
            pending: HashSet::new(),
            words: Vec::new(),
            dirty: false,
            active: None,
        }
    }
}

impl WordForms {
    /// Takes in what the threads have sent, starts loading `t`'s module if it is not known yet,
    /// and returns whether the search must run again.
    pub fn poll(&mut self, ctx: &egui::Context, t: &Arc<Translation>) -> bool {
        while let Ok((id, state)) = self.loaded.1.try_recv() {
            self.dirty |= id == t.meta.id;
            self.modules.insert(id, state);
        }
        while let Ok(reply) = self.analyzed.1.try_recv() {
            match reply {
                Ok(pairs) => {
                    for (w, r) in pairs {
                        self.pending.remove(&w);
                        self.dirty |= self.words.contains(&w);
                        self.readings.insert(w, r);
                    }
                }
                Err(why) => {
                    self.analyzer_down = Some(why);
                    self.analyzer = None;
                    self.pending.clear();
                }
            }
        }
        if !self.modules.contains_key(&t.meta.id) {
            self.modules.insert(t.meta.id.clone(), State::Loading);
            let (tx, t, ctx) = (self.loaded.0.clone(), t.clone(), ctx.clone());
            std::thread::Builder::new()
                .name("word-forms-load".into())
                .spawn(move || {
                    let state = match word_search::load(&crate::data_dir(), &t) {
                        Module::None => State::Missing,
                        Module::Stale => State::Stale,
                        Module::Ready(m) => State::Ready(Arc::from(m)),
                    };
                    let _ = tx.send((t.meta.id.clone(), state));
                    ctx.request_repaint();
                })
                .expect("spawn a thread");
        }
        std::mem::take(&mut self.dirty)
    }

    /// Drops what is known of `id`'s module, which has just been built, so that it is read again.
    /// Reads still under way are dropped too: they may have looked before the file was there.
    pub fn forget(&mut self, id: &str) {
        self.loaded = channel();
        self.modules.retain(|k, state| k != id && !matches!(state, State::Loading));
    }

    fn module(&self, id: &str) -> Option<&Arc<LemmaModule>> {
        match self.modules.get(id) {
            Some(State::Ready(m)) => Some(m),
            _ => None,
        }
    }

    /// The **Word forms** checkbox (when `id` has a current module) or the note that its module
    /// is out of date, each on a row of its own.
    pub fn controls(&mut self, ui: &mut Ui, p: &Palette, id: &str) {
        match self.modules.get(id) {
            Some(State::Ready(_)) => {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
                let check = Rect::from_min_size(row.min + vec2(4.0, 0.0), vec2(16.0, 16.0));
                if widgets::checkbox(ui, p, check, self.enabled, "Word forms")
                    .on_hover_text("Match every inflected form of the words")
                    .clicked()
                {
                    self.enabled = !self.enabled;
                    self.dirty = true;
                }
            }
            Some(State::Stale) => {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "Word-form index is out of date — run `bible-rs index {id}`"
                        ))
                        .font(theme::ui_medium(text::SMALL.size))
                        .color(p.ink_3),
                    )
                    .wrap(),
                );
            }
            _ => {}
        }
    }

    /// Runs the search (see [`dispatch`]) and sends the query's new words to the helper.
    pub fn run(
        &mut self,
        ctx: &egui::Context,
        t: &Translation,
        input: &str,
        scope: Scope,
        whole_words: bool,
    ) -> Found {
        let module = self.module(&t.meta.id).filter(|_| self.enabled).cloned();
        let (found, query) = dispatch(t, input, scope, whole_words, module.as_deref(), true, &self.readings);
        match (module, query) {
            (Some(module), Some(query)) => {
                self.words = query.words_to_analyze();
                self.request(ctx);
                self.active =
                    Some(Active { module, query, full: found.full.unwrap_or(0), ranges: HashMap::new() });
            }
            _ => {
                self.words.clear();
                self.active = None;
            }
        }
        found
    }

    fn request(&mut self, ctx: &egui::Context) {
        if self.analyzer_down.is_some() {
            return;
        }
        let new: Vec<String> = self
            .words
            .iter()
            .filter(|w| !self.readings.contains_key(*w) && !self.pending.contains(*w))
            .cloned()
            .collect();
        if new.is_empty() {
            return;
        }
        let tx = self.analyzer.get_or_insert_with(|| spawn_analyzer(ctx.clone(), self.analyzed.0.clone()));
        if tx.send(new.clone()).is_ok() {
            self.pending.extend(new);
        }
    }

    /// The result list of a word-form search: "Every word", then "Some of the words", each a
    /// header over its hits in rank order. `None` for an exact search.
    pub fn entries(&mut self, ui: &Ui, t: &Translation, results: &[u32]) -> Option<Vec<Entry>> {
        let active = self.active.as_mut()?;
        let matcher = active.module.matcher(&active.query);
        let width = ui.available_width() - 2.0 * LIST_INSET - 2.0 * ITEM_PAD.x;
        let font = FontId::new(text::SNIPPET_SM.size, theme::family(theme::SERIF));
        let mut ranges = HashMap::new();
        let mut out = Vec::with_capacity(results.len() + 2);
        let mut y = 0.0;
        let full = active.full.min(results.len());
        for (group, span) in [(true, 0..full), (false, full..results.len())] {
            if span.is_empty() {
                continue;
            }
            out.push(Entry { kind: EntryKind::Group(group, span.len()), y, height: 28.0 });
            y += 28.0;
            for k in span {
                let vi = results[k];
                let rows = if k < 2000 {
                    let text = t.verse_view(vi).map(|v| v.plain_text()).unwrap_or_default();
                    let r = merge(&text, matcher.match_ranges(t, vi));
                    let start = kwic_start(&text, &r);
                    ranges.insert(vi, r);
                    let w: f32 =
                        ui.fonts_mut(|f| text[start..].chars().map(|c| f.glyph_width(&font, c)).sum());
                    if w + if start > 0 { 12.0 } else { 0.0 } <= width { 1 } else { 2 }
                } else {
                    2
                };
                let height = 40.0 + 20.0 * rows as f32;
                out.push(Entry { kind: EntryKind::Item(k, rows), y, height });
                y += height;
            }
        }
        drop(matcher);
        active.ranges = ranges;
        Some(out)
    }

    /// The words to mark in verse `vi`'s plain text, for a word-form search.
    pub fn ranges(&self, t: &Translation, vi: u32) -> Option<Vec<Range<usize>>> {
        let active = self.active.as_ref()?;
        Some(active.ranges.get(&vi).cloned().unwrap_or_else(|| {
            let text = t.verse_view(vi).map(|v| v.plain_text()).unwrap_or_default();
            merge(&text, active.module.matcher(&active.query).match_ranges(t, vi))
        }))
    }

    /// How many books the results span, for a word-form search (its list has no book headers).
    pub fn books(&self, t: &Translation, results: &[u32]) -> Option<usize> {
        self.active.as_ref()?;
        let books: HashSet<_> =
            results.iter().filter_map(|&v| t.verse_view(v)).map(|v| v.chapter.book()).collect();
        Some(books.len())
    }
}

/// A group's header in the result list, drawn like a book's.
pub(super) fn paint_group(ui: &Ui, p: &Palette, r: Rect, every: bool, count: usize) {
    let cy = r.top() + 8.0 + 10.0;
    let label = if every { "Every word" } else { "Some of the words" };
    ui.painter().text(pos2(r.left() + 8.0, cy), Align2::LEFT_CENTER, label, text::CAPTION.font(), p.ink_3);
    ui.painter().text(
        pos2(r.right() - 8.0, cy),
        Align2::RIGHT_CENTER,
        count.to_string(),
        text::SMALL.font(),
        p.ink_3,
    );
}

/// Ranges separated only by spaces merged, as the exact search marks them.
fn merge(text: &str, ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match out.last_mut() {
            Some(last) if text[last.end..r.start].chars().all(|c| c == ' ') => last.end = r.end,
            _ => out.push(r),
        }
    }
    out
}

/// One helper process for the session, fed batches of words; it reports back on `tx` and asks
/// for a repaint. If the helper cannot start or fails, it says why once and stops.
fn spawn_analyzer(ctx: egui::Context, tx: Sender<Analyzed>) -> Sender<Vec<String>> {
    let (req, rx) = channel::<Vec<String>>();
    std::thread::Builder::new()
        .name("word-forms-voikko".into())
        .spawn(move || {
            let mut analyzer = match Analyzer::start() {
                Ok(a) => a,
                Err(why) => {
                    let _ = tx.send(Err(why.to_string()));
                    ctx.request_repaint();
                    return;
                }
            };
            while let Ok(mut words) = rx.recv() {
                // Typing queues a request per key: take them all at once.
                while let Ok(more) = rx.try_recv() {
                    words.extend(more);
                }
                words.sort();
                words.dedup();
                let reply = analyzer
                    .analyze(&words)
                    .map(|r| words.into_iter().zip(r).collect())
                    .map_err(|e| e.to_string());
                let failed = reply.is_err();
                let _ = tx.send(reply);
                ctx.request_repaint();
                if failed {
                    return;
                }
            }
        })
        .expect("spawn a thread");
    req
}

#[cfg(test)]
mod tests {
    use super::*;
    use bible_core::books::BookId;
    use bible_core::lemma;
    use bible_core::model::{TranslationBuilder, TranslationMeta};

    // Public-domain text: the Finnish Bible of 1933/38. Readings written by hand in the shape of
    // the analyzer protocol.
    fn kr38() -> Translation {
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "kr38".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(39));
        b.begin_chapter(5);
        b.begin_verse(44, 44);
        b.text("Mutta minä sanon teille: rakastakaa vihollisianne ja rukoilkaa niiden puolesta, jotka teitä vainoavat,");
        b.begin_book(BookId(42));
        b.begin_chapter(3);
        b.begin_verse(16, 16);
        b.text("Sillä niin on Jumala maailmaa rakastanut, että hän antoi ainokaisen Poikansa, ettei yksikään, joka häneen uskoo, hukkuisi, vaan hänellä olisi iankaikkinen elämä.");
        b.finish()
    }

    fn fixture(form: &str) -> Vec<Reading> {
        let r = |b: &str| vec![Reading { baseform: b.into(), ..Reading::default() }];
        match form {
            "rakastanut" => vec![Reading {
                baseform: "rakastanut".into(),
                wordbases: "+rakasta(rakastaa)+n+ut(+ut)".into(),
                participle: "past_active".into(),
            }],
            "rakastakaa" => r("rakastaa"),
            "jumala" => r("jumala"),
            "maailmaa" => r("maailma"),
            _ => Vec::new(),
        }
    }

    fn module(t: &Translation) -> LemmaModule {
        let forms = lemma::vocabulary(t);
        let readings: Vec<Vec<Reading>> = forms.iter().map(|f| fixture(f)).collect();
        LemmaModule::build(t, "test 1", &forms, &readings)
    }

    #[test]
    fn a_read_under_way_does_not_bring_a_forgotten_module_back() {
        let mut w = WordForms::default();
        w.modules.insert("kr92".into(), State::Loading);
        let early = w.loaded.0.clone();
        w.forget("kr92");
        // The thread that looked before the index was written answers now.
        let _ = early.send(("kr92".into(), State::Missing));
        assert!(w.loaded.1.try_recv().is_err() && !w.modules.contains_key("kr92"));
    }

    #[test]
    fn exact_search_is_unchanged_without_a_module_or_with_word_forms_off() {
        let t = kr38();
        let m = module(&t);
        let none = HashMap::new();
        for input in ["rakastakaa", "jumala maailmaa", "rakas"] {
            let old = bible_core::search::run(&t, input, Scope::All, false).verses;
            for (module, enabled) in [(None, true), (Some(&m), false)] {
                let (found, q) = dispatch(&t, input, Scope::All, false, module, enabled, &none);
                assert_eq!((found.verses, found.full, q), (old.clone(), None, None), "{input}");
            }
        }
    }

    #[test]
    fn whole_words_turns_off_the_unfinished_word_prefix_in_word_form_mode() {
        let t = kr38();
        let m = module(&t);
        // The analyzer knows "rakas" (the adjective), which the text does not have; as the
        // unfinished last word it still begins the forms of "rakastaa".
        let readings = HashMap::from([(
            "rakas".to_string(),
            vec![Reading { baseform: "rakas".into(), ..Reading::default() }],
        )]);
        let (loose, _) = dispatch(&t, "rakas", Scope::All, false, Some(&m), true, &readings);
        assert!(!loose.verses.is_empty());
        let (whole, q) = dispatch(&t, "rakas", Scope::All, true, Some(&m), true, &readings);
        assert!(whole.verses.is_empty(), "{:?}", whole.verses);
        assert!(q.is_some_and(|q| q.words.iter().all(|w| !w.prefix)));
    }

    #[test]
    fn word_forms_on_with_a_module_search_by_base_form() {
        let t = kr38();
        let m = module(&t);
        // No verse has "rakastaa" as written; both have a form of it.
        assert!(bible_core::search::run(&t, "rakastaa ", Scope::All, false).verses.is_empty());
        let (found, q) = dispatch(&t, "rakastaa ", Scope::All, false, Some(&m), true, &HashMap::new());
        assert_eq!(found.full, Some(2));
        assert_eq!(found.verses.len(), 2);
        assert!(q.is_some());
    }
}

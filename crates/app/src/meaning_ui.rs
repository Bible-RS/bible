//! Meaning search in the sidebar ([`crate::meaning`]). With **Meaning search** on in Settings and
//! a `claude` that supports the isolation options, a **Meaning** checkbox appears under the search
//! options; with it on, Enter sends the query to the model (on a thread) and its verses replace
//! the results once they arrive. Until then, and if it fails, the ordinary search keeps showing.
//! A reply is dropped if the query, the translation or the setting changed meanwhile. Kept out of
//! `sidebar.rs`, which only calls in here.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use bible_core::Translation;
use bible_core::search::Scope;
use eframe::egui::{self, Align2, FontId, Rect, Sense, Ui, pos2, vec2};

use super::word_forms_ui::Found;
use super::{Entry, EntryKind, ITEM_PAD, LIST_INSET, kwic_start};
use crate::meaning::{self, Outcome, Source};
use crate::theme::{self, Palette, text};
use crate::widgets;
use crate::word_search::{self, Module};

enum Cli {
    Unknown,
    Checking,
    Ready(PathBuf),
    Missing(String),
}

/// A request: its number, query and translation.
struct Asked {
    id: u64,
    query: String,
    translation: String,
}

struct Done {
    query: String,
    translation: String,
    outcome: Outcome,
    elapsed: Duration,
}

type Checked = Result<PathBuf, String>;
type Answer = (u64, Result<(Outcome, Duration), String>);

/// The sidebar's meaning search state.
pub(super) struct Meaning {
    /// The **Meaning** checkbox.
    on: bool,
    cli: Cli,
    checked: (Sender<Checked>, Receiver<Checked>),
    answers: (Sender<Answer>, Receiver<Answer>),
    next_id: u64,
    waiting: Option<Asked>,
    /// Why the last request failed, and its query.
    error: Option<(String, String)>,
    done: Option<Done>,
    /// The results list shows `done` (set by [`Meaning::found`]).
    shown: bool,
    dirty: bool,
}

impl Default for Meaning {
    fn default() -> Self {
        Self {
            on: false,
            cli: Cli::Unknown,
            checked: channel(),
            answers: channel(),
            next_id: 1,
            waiting: None,
            error: None,
            done: None,
            shown: false,
            dirty: false,
        }
    }
}

impl Meaning {
    fn active(&self, opt_in: bool) -> bool {
        opt_in && self.on && matches!(self.cli, Cli::Ready(_))
    }

    /// Takes in what the threads sent, drops what no longer belongs to the search shown, finds
    /// the program once the setting is on, and returns whether the search must run again.
    pub fn poll(&mut self, ctx: &egui::Context, opt_in: bool, query: &str, translation: &str) -> bool {
        if opt_in && matches!(self.cli, Cli::Unknown) {
            self.cli = Cli::Checking;
            let (tx, ctx) = (self.checked.0.clone(), ctx.clone());
            std::thread::Builder::new()
                .name("meaning-check".into())
                .spawn(move || {
                    let _ = tx.send(meaning::available());
                    ctx.request_repaint();
                })
                .expect("spawn a thread");
        }
        while let Ok(r) = self.checked.1.try_recv() {
            self.cli = match r {
                Ok(p) => Cli::Ready(p),
                Err(why) => Cli::Missing(why),
            };
        }
        while let Ok((id, answer)) = self.answers.1.try_recv() {
            let Some(asked) = self.waiting.take_if(|a| a.id == id) else { continue };
            match answer {
                Ok((outcome, elapsed)) => {
                    self.done =
                        Some(Done { query: asked.query, translation: asked.translation, outcome, elapsed });
                    self.dirty = true;
                }
                Err(why) => self.error = Some((asked.query, why)),
            }
        }
        let current = |q: &str, t: &str| q == query.trim() && t == translation;
        let active = self.active(opt_in);
        if self.waiting.as_ref().is_some_and(|a| !active || !current(&a.query, &a.translation)) {
            self.waiting = None;
        }
        if self.done.as_ref().is_some_and(|d| !active || !current(&d.query, &d.translation)) {
            self.done = None;
            self.dirty = true;
        }
        if self.error.as_ref().is_some_and(|(q, _)| q != query.trim()) {
            self.error = None;
        }
        std::mem::take(&mut self.dirty)
    }

    /// On Enter: sends the query when the mode is on and it has not been asked yet. `false`
    /// leaves Enter to the result list.
    pub fn submit(
        &mut self,
        ctx: &egui::Context,
        t: &Arc<Translation>,
        query: &str,
        scope: Scope,
        opt_in: bool,
    ) -> bool {
        let query = query.trim();
        let Cli::Ready(program) = &self.cli else { return false };
        if !self.active(opt_in) || query.is_empty() {
            return false;
        }
        let same = |q: &str, id: &str| q == query && id == t.meta.id;
        if self.done.as_ref().is_some_and(|d| same(&d.query, &d.translation))
            || self.waiting.as_ref().is_some_and(|a| same(&a.query, &a.translation))
        {
            return false;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.waiting = Some(Asked { id, query: query.to_string(), translation: t.meta.id.clone() });
        self.error = None;
        let (tx, ctx, t, q, program) =
            (self.answers.0.clone(), ctx.clone(), t.clone(), query.to_string(), program.clone());
        std::thread::Builder::new()
            .name("meaning-ask".into())
            .spawn(move || {
                let started = Instant::now();
                let module = word_search::load(&crate::data_dir(), &t);
                let system = meaning::system_prompt(&t.meta, matches!(module, Module::Ready(_)));
                let answer = meaning::ask(&program, &system, &q)
                    .map(|reply| (meaning::find(&t, &reply, scope, &module), started.elapsed()))
                    .map_err(|e| e.to_string());
                let _ = tx.send((id, answer));
                ctx.request_repaint();
            })
            .expect("spawn a thread");
        true
    }

    /// The **Meaning** checkbox and its status line, or why the mode is not available.
    pub fn controls(&mut self, ui: &mut Ui, p: &Palette, opt_in: bool) {
        if !opt_in {
            return;
        }
        let note = |ui: &mut Ui, s: String| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(s).font(theme::ui_medium(text::SMALL.size)).color(p.ink_3),
                )
                .wrap(),
            );
        };
        match &self.cli {
            Cli::Ready(_) => {}
            Cli::Missing(why) => return note(ui, format!("Meaning search is not available: {why}")),
            _ => return,
        }
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        let check = Rect::from_min_size(row.min + vec2(4.0, 0.0), vec2(16.0, 16.0));
        if widgets::checkbox(ui, p, check, self.on, "Meaning")
            .on_hover_text("Describe the verse in your own words; Enter asks Claude")
            .clicked()
        {
            self.on = !self.on;
            self.dirty = true;
        }
        if !self.on {
            return;
        }
        if self.waiting.is_some() {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(12.0).color(p.ink_3));
                note(ui, "Asking Claude…".into());
            });
        } else if let Some((_, why)) = &self.error {
            note(ui, format!("Meaning search failed: {why}"));
        } else if let Some(d) = self.done.as_ref().filter(|_| self.shown) {
            note(
                ui,
                format!("Claude ({:.1} s) · words: {}", d.elapsed.as_secs_f64(), d.outcome.terms.join(", ")),
            );
        } else {
            note(ui, "Enter sends your query to Claude: it leaves this machine".into());
        }
    }

    /// The verses of the meaning search for `query`, once they are there.
    pub fn found(&mut self, query: &str, translation: &str) -> Option<Found> {
        let d = self.done.as_ref().filter(|d| d.query == query.trim() && d.translation == translation);
        self.shown = d.is_some();
        let d = d?;
        let suggested = d.outcome.items.iter().filter(|(_, s)| *s == Source::Suggested).count();
        Some(Found {
            verses: d.outcome.items.iter().map(|(v, _)| *v).collect(),
            full: Some(suggested),
            elapsed: d.elapsed,
        })
    }

    /// The result list: "Suggested by Claude", then "Found with its words". `None` unless the
    /// list shows a meaning search.
    pub fn entries(&self, ui: &Ui, t: &Translation, results: &[u32]) -> Option<Vec<Entry>> {
        let d = self.done.as_ref().filter(|_| self.shown)?;
        let width = ui.available_width() - 2.0 * LIST_INSET - 2.0 * ITEM_PAD.x;
        let font = FontId::new(text::SNIPPET_SM.size, theme::family(theme::SERIF));
        let suggested =
            d.outcome.items.iter().filter(|(_, s)| *s == Source::Suggested).count().min(results.len());
        let mut out = Vec::with_capacity(results.len() + 2);
        let mut y = 0.0;
        for (group, span) in [(true, 0..suggested), (false, suggested..results.len())] {
            if span.is_empty() {
                continue;
            }
            out.push(Entry { kind: EntryKind::Source(group, span.len()), y, height: 28.0 });
            y += 28.0;
            for k in span {
                let vi = results[k];
                let text = t.verse_view(vi).map(|v| v.plain_text()).unwrap_or_default();
                let ranges = d.outcome.ranges.get(&vi).cloned().unwrap_or_default();
                let start = kwic_start(&text, &ranges);
                let w: f32 = ui.fonts_mut(|f| text[start..].chars().map(|c| f.glyph_width(&font, c)).sum());
                let rows = if w + if start > 0 { 12.0 } else { 0.0 } <= width { 1 } else { 2 };
                let height = 40.0 + 20.0 * rows as f32;
                out.push(Entry { kind: EntryKind::Item(k, rows), y, height });
                y += height;
            }
        }
        Some(out)
    }

    /// The words to mark in verse `vi`, while the list shows a meaning search.
    pub fn ranges(&self, vi: u32) -> Option<Vec<std::ops::Range<usize>>> {
        let d = self.done.as_ref().filter(|_| self.shown)?;
        Some(d.outcome.ranges.get(&vi).cloned().unwrap_or_default())
    }

    /// How many books the results span, while the list shows a meaning search.
    pub fn books(&self, t: &Translation, results: &[u32]) -> Option<usize> {
        self.done.as_ref().filter(|_| self.shown)?;
        let books: HashSet<_> =
            results.iter().filter_map(|&v| t.verse_view(v)).map(|v| v.chapter.book()).collect();
        Some(books.len())
    }
}

/// A source's header in the result list, drawn like a book's.
pub(super) fn paint_group(ui: &Ui, p: &Palette, r: Rect, suggested: bool, count: usize) {
    let cy = r.top() + 8.0 + 10.0;
    let label = if suggested { "Suggested by Claude" } else { "Found with its words" };
    ui.painter().text(pos2(r.left() + 8.0, cy), Align2::LEFT_CENTER, label, text::CAPTION.font(), p.ink_3);
    ui.painter().text(
        pos2(r.right() - 8.0, cy),
        Align2::RIGHT_CENTER,
        count.to_string(),
        text::SMALL.font(),
        p.ink_3,
    );
}

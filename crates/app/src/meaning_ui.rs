//! Meaning search in the sidebar ([`crate::meaning`]). With **Meaning search** on in Settings and
//! its provider configured (the app passes the [`Endpoint`]), a **Meaning** checkbox appears under
//! the search options. Ticking it sends the query already in the field, and with it on, Enter sends
//! the query to the model (on a thread); its verses replace the results once they arrive. Until
//! then, and if it fails, the ordinary search keeps showing.
//! A reply is dropped if the query, the translation, the scope or the provider (its address,
//! model or key) changed meanwhile. One request
//! runs at a time: a query sent while one is out waits for it to end, and only the latest waits. Kept out of
//! `sidebar.rs`, which only calls in here.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use bible_core::Translation;
use bible_core::search::Scope;
use eframe::egui::{self, Align2, FontId, Rect, Sense, Ui, pos2, vec2};

use super::word_forms_ui::Found;
use super::{Entry, EntryKind, ITEM_PAD, LIST_INSET, kwic_start};
use crate::meaning::{self, Endpoint, Outcome, Source};
use crate::theme::{self, Palette, text};
use crate::widgets;
use crate::word_search::{self, Module};

/// A request: its number, query, translation, scope and the provider and model it goes to.
struct Asked {
    id: u64,
    query: String,
    translation: String,
    scope: Scope,
    endpoint: Endpoint,
}

struct Done {
    query: String,
    translation: String,
    scope: Scope,
    endpoint: Endpoint,
    outcome: Outcome,
    elapsed: Duration,
}

type Answer = (u64, Result<(Outcome, Duration), String>);

/// A request to start: what the thread needs.
struct Next {
    id: u64,
    query: String,
    t: Arc<Translation>,
    scope: Scope,
    endpoint: Endpoint,
    ctx: egui::Context,
}

/// The sidebar's meaning search state.
pub(super) struct Meaning {
    /// The **Meaning** checkbox.
    on: bool,
    answers: (Sender<Answer>, Receiver<Answer>),
    next_id: u64,
    /// The request the search waits for (dropped once it no longer belongs to the search shown).
    waiting: Option<Asked>,
    /// The request whose thread runs, which may no longer be `waiting`.
    in_flight: Option<u64>,
    /// The request that starts when `in_flight` ends.
    next: Option<Next>,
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
            answers: channel(),
            next_id: 1,
            waiting: None,
            in_flight: None,
            next: None,
            error: None,
            done: None,
            shown: false,
            dirty: false,
        }
    }
}

impl Meaning {
    fn active(&self, endpoint: Option<&Endpoint>) -> bool {
        endpoint.is_some() && self.on
    }

    /// Takes in what the thread sent, drops what no longer belongs to the search shown, and
    /// returns whether the search must run again. `endpoint` is `None` while the setting is off
    /// or the provider is not configured.
    pub fn poll(
        &mut self,
        endpoint: Option<&Endpoint>,
        query: &str,
        translation: &str,
        scope: Scope,
    ) -> bool {
        while let Ok((id, answer)) = self.answers.1.try_recv() {
            self.in_flight.take_if(|&mut running| running == id);
            let Some(asked) = self.waiting.take_if(|a| a.id == id) else { continue };
            match answer {
                Ok((outcome, elapsed)) => {
                    self.done = Some(Done {
                        query: asked.query,
                        translation: asked.translation,
                        scope: asked.scope,
                        endpoint: asked.endpoint,
                        outcome,
                        elapsed,
                    });
                    self.dirty = true;
                }
                Err(why) => self.error = Some((asked.query, why)),
            }
        }
        let current = |q: &str, t: &str, s: Scope, e: &Endpoint| {
            q == query.trim() && t == translation && s == scope && endpoint == Some(e)
        };
        let active = self.active(endpoint);
        if self
            .waiting
            .as_ref()
            .is_some_and(|a| !active || !current(&a.query, &a.translation, a.scope, &a.endpoint))
        {
            self.waiting = None;
        }
        if self
            .done
            .as_ref()
            .is_some_and(|d| !active || !current(&d.query, &d.translation, d.scope, &d.endpoint))
        {
            self.done = None;
            self.dirty = true;
        }
        if self.error.as_ref().is_some_and(|(q, _)| q != query.trim()) {
            self.error = None;
        }
        // A request still to start that the search no longer waits for is dropped unsent (so is
        // one made for another provider or model than the one now chosen: the wait for it ended
        // above, the query was not meant for the new one).
        if self.next.as_ref().is_some_and(|n| self.waiting.as_ref().is_none_or(|a| a.id != n.id)) {
            self.next = None;
        }
        if self.in_flight.is_none()
            && let Some(next) = self.next.take()
        {
            self.start(next);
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
        endpoint: Option<&Endpoint>,
    ) -> bool {
        let query = query.trim();
        let Some(endpoint) = endpoint.filter(|_| self.on) else { return false };
        if query.is_empty() {
            return false;
        }
        let same = |q: &str, id: &str, s: Scope, e: &Endpoint| {
            q == query && id == t.meta.id && s == scope && e == endpoint
        };
        if self.done.as_ref().is_some_and(|d| same(&d.query, &d.translation, d.scope, &d.endpoint))
            || self.waiting.as_ref().is_some_and(|a| same(&a.query, &a.translation, a.scope, &a.endpoint))
        {
            return false;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.waiting = Some(Asked {
            id,
            query: query.to_string(),
            translation: t.meta.id.clone(),
            scope,
            endpoint: endpoint.clone(),
        });
        self.error = None;
        let next = Next {
            id,
            query: query.to_string(),
            t: t.clone(),
            scope,
            endpoint: endpoint.clone(),
            ctx: ctx.clone(),
        };
        // While a request is out, this one waits for it, in place of any that waited before.
        if self.in_flight.is_some() {
            self.next = Some(next)
        } else {
            self.start(next)
        }
        true
    }

    /// Sends `n` to the model on a thread; a thread that does not start is the request's error.
    fn start(&mut self, n: Next) {
        let Next { id, query, t, scope, endpoint, ctx } = n;
        let tx = self.answers.0.clone();
        let q = query.clone();
        let spawned = std::thread::Builder::new().name("meaning-ask".into()).spawn(move || {
            let started = Instant::now();
            let module = word_search::load(&crate::data_dir(), &t);
            let system = meaning::system_prompt(&t.meta, matches!(module, Module::Ready(_)));
            let answer = meaning::ask(&endpoint, &system, &q)
                .map(|reply| (meaning::find(&t, &reply, scope, &module), started.elapsed()))
                .map_err(|e| e.to_string());
            let _ = tx.send((id, answer));
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => self.in_flight = Some(id),
            Err(e) => {
                self.waiting.take_if(|a| a.id == id);
                self.error = Some((query, format!("could not start a thread: {e}")));
            }
        }
    }

    /// The **Meaning** checkbox and its status line, while the mode is available. Returns
    /// whether the reader has just ticked it, so that the query already in the field is sent
    /// without a second Enter.
    pub fn controls(&mut self, ui: &mut Ui, p: &Palette, endpoint: Option<&Endpoint>) -> bool {
        let Some(endpoint) = endpoint else { return false };
        let note = |ui: &mut Ui, s: String| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(s).font(theme::ui_medium(text::SMALL.size)).color(p.ink_3),
                )
                .wrap(),
            );
        };
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        let check = Rect::from_min_size(row.min + vec2(4.0, 0.0), vec2(16.0, 16.0));
        let mut ticked = false;
        if widgets::checkbox(ui, p, check, self.on, "Meaning")
            .on_hover_text(format!(
                "Describe the verse in your own words; ticking this or Enter asks {}",
                endpoint.name()
            ))
            .clicked()
        {
            self.on = !self.on;
            self.dirty = true;
            ticked = self.on;
        }
        if !self.on {
            return ticked;
        }
        if self.waiting.is_some() {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(12.0).color(p.ink_3));
                note(ui, format!("Asking {}…", endpoint.name()));
            });
        } else if let Some((_, why)) = &self.error {
            note(ui, format!("Meaning search failed: {why}"));
        } else if let Some(d) = self.done.as_ref().filter(|_| self.shown) {
            note(
                ui,
                format!(
                    "{} ({:.1} s) · words: {}",
                    endpoint.name(),
                    d.elapsed.as_secs_f64(),
                    d.outcome.terms.join(", ")
                ),
            );
        } else {
            note(ui, format!("Enter sends your query to {}: it leaves this machine", endpoint.host()));
        }
        ticked
    }

    /// The verses of the meaning search for `query`, once they are there.
    pub fn found(&mut self, query: &str, translation: &str, scope: Scope) -> Option<Found> {
        let d = self
            .done
            .as_ref()
            .filter(|d| d.query == query.trim() && d.translation == translation && d.scope == scope);
        self.shown = d.is_some();
        let d = d?;
        let suggested = d.outcome.items.iter().filter(|(_, s)| *s == Source::Suggested).count();
        Some(Found {
            verses: d.outcome.items.iter().map(|(v, _)| *v).collect(),
            full: Some(suggested),
            elapsed: d.elapsed,
        })
    }

    /// The result list: "Suggested by the model", then "Found with its words". `None` unless the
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
    let label = if suggested { "Suggested by the model" } else { "Found with its words" };
    ui.painter().text(pos2(r.left() + 8.0, cy), Align2::LEFT_CENTER, label, text::CAPTION.font(), p.ink_3);
    ui.painter().text(
        pos2(r.right() - 8.0, cy),
        Align2::RIGHT_CENTER,
        count.to_string(),
        text::SMALL.font(),
        p.ink_3,
    );
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::sync::mpsc::{Receiver, Sender};

    use bible_core::books::BookId;
    use bible_core::model::{TranslationBuilder, TranslationMeta};

    use super::*;
    use crate::meaning::{ApiSettings, Provider};

    const ID: &str = "meaning-ui-test";

    /// Public-domain text (KJV, John 11:35).
    fn translation() -> Arc<Translation> {
        let mut b = TranslationBuilder::new(TranslationMeta { id: ID.into(), ..TranslationMeta::default() });
        b.begin_book(BookId(42));
        b.begin_chapter(11);
        b.begin_verse(35, 35);
        b.text("Jesus wept.");
        Arc::new(b.finish())
    }

    /// A slow fake model server on this machine: passes on each request it gets, then answers it
    /// only when told to.
    fn slow_server() -> (Endpoint, Receiver<String>, Sender<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = ApiSettings {
            provider: Provider::OpenAi,
            openai_model: "test-model".into(),
            openai_base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            ..ApiSettings::default()
        };
        let (requests, got) = channel();
        let (answer, answers) = channel::<()>();
        let answers = Arc::new(std::sync::Mutex::new(answers));
        std::thread::spawn(move || {
            // Each connection on its own thread, so that requests sent at once all arrive.
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let (requests, answers) = (requests.clone(), answers.clone());
                std::thread::spawn(move || {
                    stream.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while let Ok(n) = stream.read(&mut chunk) {
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let request = String::from_utf8_lossy(&buf).into_owned();
                    if requests.send(request).is_err() || answers.lock().unwrap().recv().is_err() {
                        return;
                    }
                    let body = r#"{"choices":[{"message":{"content":"{\"terms\":[],\"refs\":[]}"}}]}"#;
                    let reply = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                    let _ = stream.write_all(reply.as_bytes());
                });
            }
        });
        (api.endpoint(None).unwrap(), got, answer)
    }

    #[test]
    fn a_new_scope_drops_the_answer_and_asks_again() {
        let (e, _requests, _answer) = slow_server();
        let (ctx, t) = (egui::Context::default(), translation());
        let done = Done {
            query: "q".into(),
            translation: ID.into(),
            scope: Scope::All,
            endpoint: e.clone(),
            outcome: Outcome::default(),
            elapsed: Duration::ZERO,
        };
        let mut m = Meaning { on: true, done: Some(done), ..Meaning::default() };
        assert!(m.found("q", ID, Scope::All).is_some());
        assert!(m.found("q", ID, Scope::NewTestament).is_none(), "results of another scope");
        assert!(!m.submit(&ctx, &t, "q", Scope::All, Some(&e)), "already answered in this scope");
        assert!(m.submit(&ctx, &t, "q", Scope::NewTestament, Some(&e)), "Enter asks again for the new scope");
        m.poll(Some(&e), "q", ID, Scope::NewTestament);
        assert!(m.done.is_none(), "the old scope's answer is gone");
    }

    #[test]
    fn a_new_endpoint_drops_the_answer_and_asks_again() {
        let (e, requests, answer) = slow_server();
        let (ctx, t) = (egui::Context::default(), translation());
        let mut m = Meaning { on: true, ..Meaning::default() };
        assert!(m.submit(&ctx, &t, "q", Scope::All, Some(&e)));
        requests.recv_timeout(Duration::from_secs(5)).expect("the query is asked");
        answer.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while m.found("q", ID, Scope::All).is_none() {
            m.poll(Some(&e), "q", ID, Scope::All);
            assert!(Instant::now() < until, "no answer shown");
            std::thread::sleep(Duration::from_millis(10));
        }

        // The reader picks another model (same server, same query, translation and scope).
        let mut other = e.clone();
        other.model = "other-model".into();
        m.poll(Some(&other), "q", ID, Scope::All);
        assert!(m.found("q", ID, Scope::All).is_none(), "the old model's answer is still shown");
        assert!(m.submit(&ctx, &t, "q", Scope::All, Some(&other)), "Enter must ask the new model");
        assert!(requests.recv_timeout(Duration::from_secs(5)).unwrap().contains("other-model"));

        // A reply still on its way from a model the reader has left is not taken for the new one.
        m.poll(Some(&e), "q", ID, Scope::All);
        assert!(m.waiting.is_none(), "the request for the other model is still waited for");
    }

    #[test]
    fn a_queued_request_is_not_sent_to_a_provider_the_reader_has_left() {
        let (cloud, cloud_requests, cloud_answer) = slow_server();
        let (local, local_requests, _local_answer) = slow_server();
        let (ctx, t) = (egui::Context::default(), translation());
        let mut m = Meaning { on: true, ..Meaning::default() };
        assert!(m.submit(&ctx, &t, "first query", Scope::All, Some(&cloud)));
        cloud_requests.recv_timeout(Duration::from_secs(5)).expect("the first query is asked");
        m.poll(Some(&cloud), "second query", ID, Scope::All);
        assert!(m.submit(&ctx, &t, "second query", Scope::All, Some(&cloud)));

        // The reader switches provider while the first request is still out.
        m.poll(Some(&local), "second query", ID, Scope::All);
        assert!(m.next.is_none() && m.waiting.is_none(), "the queued request is dropped");
        cloud_answer.send(()).unwrap();
        for _ in 0..20 {
            m.poll(Some(&local), "second query", ID, Scope::All);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(cloud_requests.recv_timeout(Duration::from_millis(300)).is_err(), "sent to the old provider");
        assert!(local_requests.try_recv().is_err(), "sent without Enter");
        // Enter asks the provider now chosen.
        assert!(m.submit(&ctx, &t, "second query", Scope::All, Some(&local)));
        assert!(local_requests.recv_timeout(Duration::from_secs(5)).unwrap().contains("second query"));
    }

    #[test]
    fn one_request_at_a_time_and_only_the_latest_query_goes_next() {
        let (e, requests, answer) = slow_server();
        let (ctx, t) = (egui::Context::default(), translation());
        let mut m = Meaning { on: true, ..Meaning::default() };
        assert!(m.submit(&ctx, &t, "first query", Scope::All, Some(&e)));
        let first = requests.recv_timeout(Duration::from_secs(5)).expect("the first query is asked");
        assert!(first.contains("first query"));

        // Revised twice while the first is still out.
        for q in ["second query", "third query"] {
            m.poll(Some(&e), q, ID, Scope::All);
            assert!(m.submit(&ctx, &t, q, Scope::All, Some(&e)), "{q} is taken");
        }
        assert!(
            requests.recv_timeout(Duration::from_millis(500)).is_err(),
            "a second request while one runs"
        );

        // When the first answers, only the latest query goes.
        answer.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let next = loop {
            m.poll(Some(&e), "third query", ID, Scope::All);
            if let Ok(r) = requests.try_recv() {
                break r;
            }
            assert!(Instant::now() < until, "the latest query was never asked");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(next.contains("third query") && !next.contains("second query"));
        answer.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while m.found("third query", ID, Scope::All).is_none() {
            m.poll(Some(&e), "third query", ID, Scope::All);
            assert!(Instant::now() < until, "no answer shown");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(requests.recv_timeout(Duration::from_millis(300)).is_err(), "the second query was asked");
    }
}

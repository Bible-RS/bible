//! Settings › Translations › Install from CrossWire: a row per catalogue entry
//! ([`bible_core::catalog`]), and a sheet that downloads the module, shows its own terms and
//! installs it once they are accepted. Nothing is fetched before **Install…** is pressed.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};

use bible_core::catalog::{self, Downloaded, Entry};
use bible_core::import::Imported;
use bible_core::library::Library;
use eframe::egui::{self, Rect, RichText, ScrollArea, Sense, Stroke, Ui, vec2};

use crate::settings_ui::{footnote, group_title, row_label, rows_card};
use crate::theme::{self, Palette, text};
use crate::widgets::{self, BadgeKind, Button, Kind};

const WIDTH: f32 = 480.0;
/// The terms scroll beyond this height.
const TERMS_HEIGHT: f32 = 280.0;

enum Stage {
    Downloading(Receiver<Result<Box<Downloaded>, String>>),
    /// The verified bytes, held until the reader accepts or cancels.
    Terms(Box<Downloaded>),
    /// Accepted: the module is being converted.
    Installing(Receiver<Result<Box<Imported>, String>>),
    /// Installed as `id`.
    Done {
        id: String,
    },
    /// Nothing was installed.
    Failed(String),
}

/// How an installed module's word-form index stands.
enum WordIndex {
    Building,
    Built,
    /// Why there is none.
    Missing(String),
}

/// A finished index build: the translation, and why it failed if it did.
type Indexed = (String, Result<(), String>);

struct Sheet {
    entry: Entry,
    stage: Stage,
}

/// The catalogue section and its sheet.
pub struct Installer {
    entries: Vec<Entry>,
    sheet: Option<Sheet>,
    indexes: HashMap<String, WordIndex>,
    indexed: (Sender<Indexed>, Receiver<Indexed>),
}

impl Default for Installer {
    fn default() -> Self {
        Self::new(catalog::entries())
    }
}

impl Installer {
    pub fn new(entries: Vec<Entry>) -> Self {
        Self { entries, sheet: None, indexes: HashMap::new(), indexed: channel() }
    }

    /// Whether the sheet is up (Escape is then its to take).
    pub fn is_open(&self) -> bool {
        self.sheet.is_some()
    }

    /// Takes in what the threads have sent: adds an accepted module to `library` and starts its
    /// word-form index in `data_dir`. Returns the translations whose index build has just ended.
    pub fn poll(&mut self, ctx: &egui::Context, library: &mut Library, data_dir: &Path) -> Vec<String> {
        let mut ended = Vec::new();
        while let Ok((id, built)) = self.indexed.1.try_recv() {
            let state = match built {
                Ok(()) => WordIndex::Built,
                Err(why) => WordIndex::Missing(format!("Word-form index not built: {why}")),
            };
            self.indexes.insert(id.clone(), state);
            ended.push(id);
        }
        let Some(sheet) = &mut self.sheet else { return ended };
        match &sheet.stage {
            Stage::Downloading(rx) => match rx.try_recv() {
                Ok(Ok(downloaded)) => sheet.stage = Stage::Terms(downloaded),
                Ok(Err(why)) => sheet.stage = Stage::Failed(why),
                Err(_) => {}
            },
            Stage::Installing(rx) => {
                let Ok(imported) = rx.try_recv() else { return ended };
                match imported.and_then(|i| library.install(*i).map_err(|e| format!("{e:#}"))) {
                    Ok(id) => {
                        let finnish = sheet.entry.language == "fi";
                        sheet.stage = Stage::Done { id: id.clone() };
                        if finnish {
                            self.index(ctx, id, data_dir);
                        }
                    }
                    Err(why) => sheet.stage = Stage::Failed(why),
                }
            }
            Stage::Terms(_) | Stage::Done { .. } | Stage::Failed(_) => {}
        }
        ended
    }

    /// Builds `id`'s word-form index on a thread, as `bible-rs index` does, if the helper is
    /// there.
    fn index(&mut self, ctx: &egui::Context, id: String, data_dir: &Path) {
        if let Err(why) = crate::lang_voikko::locate() {
            let hint = format!("Word-form search needs the helper: {why}; then run bible-rs index {id}");
            self.indexes.insert(id, WordIndex::Missing(hint));
            return;
        }
        self.indexes.insert(id.clone(), WordIndex::Building);
        let (tx, ctx, data_dir) = (self.indexed.0.clone(), ctx.clone(), data_dir.to_path_buf());
        std::thread::Builder::new()
            .name("crosswire-index".into())
            .spawn(move || {
                let r = crate::word_search::index(std::slice::from_ref(&id), &data_dir)
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send((id, r));
                ctx.request_repaint();
            })
            .expect("spawn a thread");
    }

    fn download(&mut self, ctx: &egui::Context, entry: Entry) {
        let (tx, rx) = channel();
        let (e, ctx) = (entry.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("crosswire-download".into())
            .spawn(move || {
                let r = catalog::download(&e).map(Box::new).map_err(|e| format!("{e:#}"));
                let _ = tx.send(r);
                ctx.request_repaint();
            })
            .expect("spawn a thread");
        self.sheet = Some(Sheet { entry, stage: Stage::Downloading(rx) });
    }

    /// Converts the module the reader has just accepted.
    fn accept(&mut self, ctx: &egui::Context) {
        let Some(Sheet { entry, stage: Stage::Terms(downloaded) }) = self.sheet.take() else { return };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("crosswire-import".into())
            .spawn(move || {
                let r = downloaded.import().map(Box::new).map_err(|e| format!("{e:#}"));
                let _ = tx.send(r);
                ctx.request_repaint();
            })
            .expect("spawn a thread");
        self.sheet = Some(Sheet { entry, stage: Stage::Installing(rx) });
    }

    /// The section of the Translations settings.
    pub(crate) fn section(&mut self, ui: &mut Ui, p: &Palette, library: &Library) {
        group_title(ui, p, "Install from CrossWire");
        let mut clicked = None;
        let heights = vec![56.0; self.entries.len()];
        rows_card(ui, p, &heights, |ui, i, r| {
            let e = &self.entries[i];
            let (right, cy) = (r.right() - 16.0, r.center().y);
            row_label(ui, p, r, e.name, Some(&format!("{} · {}", e.abbrev, e.license)));
            if library.contains(e.id) {
                let painter = ui.painter().clone();
                let w = widgets::badge_width(&painter, BadgeKind::Neutral, "Installed");
                widgets::badge(&painter, p, right - w, cy, BadgeKind::Neutral, "Installed");
            } else if Button::new(Kind::Secondary, "Install…")
                .small()
                .show_right(ui, p, right, cy, ui.scope_id().with(("crosswire", e.id)))
                .1
                .clicked()
            {
                clicked = Some(e.clone());
            }
        });
        ui.add_space(8.0);
        footnote(
            ui,
            p,
            "Downloaded from CrossWire only when you press Install, and installed only after you \
             accept the module’s terms.",
        );
        ui.add_space(24.0);
        if let Some(entry) = clicked {
            self.download(ui.ctx(), entry);
        }
    }

    /// The sheet over the Settings window, while it is up.
    pub(crate) fn show_sheet(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(sheet) = &self.sheet else { return };
        // Once accepted, the module is installed: nothing closes the sheet meanwhile.
        let cancellable = !matches!(sheet.stage, Stage::Installing(_));
        let (mut close, mut accepted, mut retry) = (false, false, false);
        let frame = egui::Frame::NONE
            .fill(p.surface)
            .stroke(Stroke::new(0.5, p.border))
            .corner_radius(16.0)
            .inner_margin(24.0);
        egui::Modal::new(egui::Id::unique("crosswire-sheet")).backdrop_color(p.scrim).frame(frame).show(
            ctx,
            |ui| {
                ui.set_width(WIDTH);
                ui.spacing_mut().item_spacing.y = 0.0;
                line(ui, &format!("Install {}", sheet.entry.name), theme::ui_semibold(15.0), p.ink);
                ui.add_space(16.0);
                match &sheet.stage {
                    Stage::Downloading(_) => {
                        busy(ui, p, "Downloading from CrossWire…");
                        ui.add_space(8.0);
                        line(ui, &sheet.entry.url, text::SMALL.font(), p.ink_3);
                        let row = footer(ui);
                        close = button(ui, p, Kind::Plain, "Cancel", row.right(), row).1;
                    }
                    Stage::Terms(downloaded) => {
                        let terms = downloaded.terms();
                        line(ui, "The module’s own terms:", text::SMALL.font(), p.ink_3);
                        ui.add_space(8.0);
                        terms_text(ui, p, &terms.about);
                        if !terms.distribution_license.is_empty() {
                            ui.add_space(12.0);
                            let licence = format!("Distribution licence: {}", terms.distribution_license);
                            line(ui, &licence, text::SMALL.font(), p.ink_2);
                        }
                        let row = footer(ui);
                        let (accept, clicked) = button(ui, p, Kind::Primary, "Accept", row.right(), row);
                        accepted = clicked;
                        close = button(ui, p, Kind::Plain, "Cancel", accept.left() - 8.0, row).1;
                    }
                    Stage::Installing(_) => busy(ui, p, "Installing…"),
                    Stage::Done { id } => {
                        let done = format!("{} is installed as “{id}”.", sheet.entry.name);
                        line(ui, &done, text::UI.font(), p.ink);
                        if let Some(index) = self.indexes.get(id) {
                            ui.add_space(12.0);
                            match index {
                                WordIndex::Building => busy(ui, p, "Building the word-form index…"),
                                WordIndex::Built => {
                                    let built = "Word-form index built: word-form search is ready.";
                                    line(ui, built, text::UI.font(), p.ink);
                                }
                                WordIndex::Missing(why) => line(ui, why, text::SMALL.font(), p.ink_2),
                            }
                        }
                        let row = footer(ui);
                        close = button(ui, p, Kind::Primary, "Close", row.right(), row).1;
                    }
                    Stage::Failed(why) => {
                        ScrollArea::vertical().max_height(TERMS_HEIGHT).show(ui, |ui| {
                            line(ui, why, text::UI.font(), p.danger);
                        });
                        let row = footer(ui);
                        let (again, clicked) = button(ui, p, Kind::Primary, "Retry", row.right(), row);
                        retry = clicked;
                        close = button(ui, p, Kind::Plain, "Close", again.left() - 8.0, row).1;
                    }
                }
            },
        );
        if retry {
            let entry = sheet.entry.clone();
            self.download(ctx, entry);
        } else if accepted {
            self.accept(ctx);
        }
        // Cancelling drops the downloaded bytes (or the thread's answer, once it comes).
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if close || escape && cancellable {
            self.sheet = None;
        }
    }
}

/// The module's terms, scrolling when they are long.
fn terms_text(ui: &mut Ui, p: &Palette, about: &str) {
    ui.scope(|ui| {
        // The app's floating bar shows only under the pointer; this one stays up while there is
        // more to read.
        ui.spacing_mut().scroll.floating = false;
        ScrollArea::vertical().max_height(TERMS_HEIGHT).show(ui, |ui| {
            line(ui, about, text::UI.font(), p.ink);
        });
    });
}

/// A wrapped line of the sheet.
fn line(ui: &mut Ui, s: &str, font: egui::FontId, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(s).font(font).color(color)).wrap());
}

/// A spinner and what is going on.
fn busy(ui: &mut Ui, p: &Palette, what: &str) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(14.0).color(p.ink_3));
        line(ui, what, text::UI.font(), p.ink);
    });
}

/// The row for the sheet's buttons.
fn footer(ui: &mut Ui) -> Rect {
    ui.add_space(24.0);
    ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover()).0
}

/// A button ending at `right` in the footer; returns its rectangle and whether it was clicked.
fn button(ui: &mut Ui, p: &Palette, kind: Kind, label: &str, right: f32, row: Rect) -> (Rect, bool) {
    let id = ui.scope_id().with(("crosswire-sheet", label));
    let (r, resp) = Button::new(kind, label).show_right(ui, p, right, row.center().y, id);
    (r, resp.clicked())
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;

    #[test]
    fn long_terms_show_a_scrollbar_without_hovering() {
        let about = "A made-up line of terms.\n\n".repeat(40);
        let mut ready = false;
        let mut h = Harness::new_ui(move |ui| {
            if std::mem::replace(&mut ready, true) {
                ui.set_width(WIDTH);
                terms_text(ui, theme::Theme::Light.palette(), &about);
            } else {
                ui.ctx().set_fonts(theme::font_definitions());
                theme::apply(ui.ctx(), theme::Theme::Light);
            }
        });
        h.run_steps(4);
        // A tall, narrow, visible rectangle: the scroll handle.
        let handle = h.output().shapes.iter().any(|s| {
            matches!(&s.shape, egui::Shape::Rect(r)
                if r.rect.width() <= 10.0 && r.rect.height() > 20.0 && r.fill.a() > 0)
        });
        assert!(handle, "nothing shows that there is more to read");
    }

    #[test]
    fn escape_does_not_drop_a_module_that_is_being_installed() {
        let (_tx, rx) = channel();
        let mut installer = Installer::default();
        let entry = installer.entries[0].clone();
        installer.sheet = Some(Sheet { entry, stage: Stage::Installing(rx) });
        let mut fonts = false;
        let mut h = Harness::new_ui_state(
            move |ui, installer: &mut Installer| {
                if std::mem::replace(&mut fonts, true) {
                    installer.show_sheet(ui.ctx(), theme::Theme::Light.palette());
                } else {
                    ui.ctx().set_fonts(theme::font_definitions());
                }
            },
            installer,
        );
        h.run_steps(2);
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        assert!(h.state().is_open());
    }
}

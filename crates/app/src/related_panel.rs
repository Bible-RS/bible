//! The "Related verses" inspector: a verse's cross-references from OpenBible.info
//! ([`crate::xrefs_cli`]), with their text in the reading translation, most votes first. A click
//! goes to the verse (a range's first verse the translation has). Below them, "Similar": the
//! verses nearest in meaning ([`crate::similar_cli`]), leaving out those already listed. A click
//! on the panel's title goes back to the verse it was opened for.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bible_core::library::Library;
use bible_core::similar_panel::{Original, Row};
use bible_core::xrefs::{Related, Xrefs};
use bible_core::{Translation, VerseRef};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, Align2, FontId, Rect, ScrollArea, Sense, Stroke, Ui, pos2, vec2};

use crate::actions::Action;
use crate::app::Settings;
use crate::icons;
use crate::similar_cli::{self, HOW_TO_BUILD, Loaded};
use crate::strongs_cli;
use crate::strongs_panel::is_hebrew;
use crate::theme::{self, text};
use crate::widgets;
use crate::xrefs_cli::{self, ATTRIBUTION, HOW_TO_IMPORT};

#[derive(Default)]
pub struct RelatedPanel {
    verse: Option<VerseRef>,
    /// The imported data, read on first use: `None` inside when there is none.
    data: Option<Option<Result<Xrefs, String>>>,
    /// When the imported file `data` was read from was last changed (`None`: there was none).
    read_at: Option<SystemTime>,
    /// Whether to look for cross-references imported since `data` was read, on the next draw.
    again: bool,
    /// The list for (verse, translation id).
    list: Option<(VerseRef, String, Vec<Related>)>,
    /// The similar-verses module, read on first use like `data`.
    similar: Option<Option<Result<Loaded, String>>>,
    /// The modules in the data folder `similar` was read from, with when each was last changed.
    similar_files: Vec<(PathBuf, Option<SystemTime>)>,
    /// Whether to look for modules imported since `similar` was read, on the next draw.
    similar_again: bool,
    /// The similar verses for (verse, translation id), cross-references left out.
    similar_list: Option<(VerseRef, String, Vec<Row>)>,
    /// Whether the original words took part in `similar_list`.
    orig_used: bool,
}

impl RelatedPanel {
    pub fn open(&mut self, verse: VerseRef) {
        self.verse = Some(verse);
        // Look again for data imported since.
        self.again = true;
        self.similar_again = true;
    }

    /// The cross-references, read on first use and again when the panel opens after an import.
    fn read_xrefs(&mut self, data_dir: &Path) {
        let file = xrefs_cli::path(data_dir);
        if std::mem::take(&mut self.again) && xrefs_cli::modified(&file) != self.read_at {
            self.data = None;
            self.list = None;
        }
        if self.data.is_none() {
            self.read_at = xrefs_cli::modified(&file);
            self.data = Some(xrefs_cli::load(data_dir).map(|r| r.map_err(|e| e.to_string())));
        }
    }

    /// The similar-verses modules, read on first use and again when the panel opens after an
    /// import.
    fn read_similar(&mut self, data_dir: &Path) {
        if std::mem::take(&mut self.similar_again) && similar_cli::files(data_dir) != self.similar_files {
            self.similar = None;
            self.similar_list = None;
        }
        if self.similar.is_none() {
            self.similar_files = similar_cli::files(data_dir);
            self.similar = Some(similar_cli::load(data_dir).map(|r| r.map_err(|e| e.to_string())));
        }
    }

    pub fn close(&mut self) {
        self.verse = None;
    }

    pub fn is_open(&self) -> bool {
        self.verse.is_some()
    }

    /// A click on the title: back to the verse the panel was opened for.
    fn back(&self, t: &Translation, actions: &mut Vec<Action>) {
        let own = self.verse.and_then(|v| t.find(v)).map(|v| v.index);
        jump(t, own.as_ref(), actions);
    }

    /// Draws the panel in `ui` (its background already painted).
    pub fn show(
        &mut self,
        ui: &mut Ui,
        library: &Library,
        settings: &Settings,
        data_dir: &Path,
        shared: &mut strongs_cli::Shared,
        actions: &mut Vec<Action>,
    ) {
        let Some(verse) = self.verse else { return };
        let p = settings.theme.palette();
        let rect = ui.max_rect();
        // The reading translation, or the KJV when it can't be read whole (an online one).
        let t: Option<Arc<Translation>> =
            library.load(&settings.translation).or_else(|_| library.load("kjv")).ok();
        self.read_xrefs(data_dir);
        let Some(data) = &self.data else { return };
        let message = match (data, &t) {
            (None, _) => Some(HOW_TO_IMPORT.to_string()),
            (Some(Err(e)), _) => Some(format!("Couldn't read the cross-references: {e}")),
            (_, None) => Some("No translation to show the verses in.".to_string()),
            _ => None,
        };
        if let (Some(Ok(x)), Some(t)) = (data, &t)
            && self.list.as_ref().is_none_or(|(v, id, _)| *v != verse || *id != t.meta.id)
        {
            self.list = Some((verse, t.meta.id.clone(), x.related(t, verse)));
            self.similar_list = None;
        }
        self.read_similar(data_dir);
        let Some(similar) = &self.similar else { return };
        if let (Some(Ok(s)), Some(t)) = (similar, &t)
            && self.similar_list.as_ref().is_none_or(|(v, id, _)| *v != verse || *id != t.meta.id)
        {
            let shown: Vec<u32> = match &self.list {
                Some((v, id, l)) if *v == verse && *id == t.meta.id => {
                    l.iter().flat_map(|r| r.verses.iter().copied()).collect()
                }
                _ => Vec::new(),
            };
            // The original words come from the Strong's data Original Words shows too; the index
            // is built on this first open and kept.
            let orig = shared.original(data_dir);
            self.orig_used = orig.is_some();
            let original = orig.as_ref().map(|(strongs, index)| Original { strongs, index });
            self.similar_list = Some((
                verse,
                t.meta.id.clone(),
                s.list(t, verse, &shown, &similar_cli::bundled_abbrev, original),
            ));
        }

        // Header: title, the verse and count, close.
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), 66.0));
        let name = t.as_ref().map_or(verse.book.ref_name(), |t| t.meta.ref_name(verse.book)).to_string();
        let reference = format!("{name} {}:{}", verse.chapter, verse.verse);
        let count = match (&message, &self.list) {
            (None, Some((_, _, l))) => format!(" · {} verses", l.len()),
            _ => String::new(),
        };
        let title = ui.painter().layout_no_wrap("Related verses".to_string(), text::UI_TITLE.font(), p.ink);
        let title_rect =
            Align2::LEFT_CENTER.anchor_size(pos2(header.left() + 16.0, header.top() + 26.0), title.size());
        let hit = title_rect.expand2(vec2(6.0, 2.0));
        let resp = ui.interact(hit, ui.scope_id().with("related-back"), Sense::click());
        if let Some(fill) = widgets::hover_fill(ui, &resp, p, false) {
            ui.painter().rect_filled(hit, 6.0, fill);
        }
        widgets::pointer_on_hover(ui, &resp);
        ui.painter().galley(title_rect.min, title, p.ink);
        let back = resp.on_hover_text(format!("Back to {reference}")).clicked();
        ui.painter().text(
            pos2(header.left() + 16.0, header.top() + 46.0),
            Align2::LEFT_CENTER,
            format!("{reference}{count}"),
            text::SMALL.font(),
            p.ink_2,
        );
        let close =
            Rect::from_center_size(pos2(header.right() - 26.0, header.top() + 33.0), vec2(28.0, 28.0));
        let resp = ui.interact(close, ui.scope_id().with("related-close"), Sense::click());
        if let Some(fill) = widgets::hover_fill(ui, &resp, p, false) {
            ui.painter().circle_filled(close.center(), 14.0, fill);
        }
        icons::heavy(|| {
            icons::close(ui.painter(), Rect::from_center_size(close.center(), vec2(16.0, 16.0)), p.ink_2)
        });
        if resp.on_hover_text("Close").clicked() {
            self.verse = None;
        }
        ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0, p.separator));

        let body =
            Rect::from_min_max(pos2(rect.left(), header.bottom()), pos2(rect.right(), rect.bottom() - 40.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        if let Some(t) = &t {
            let similar_list = self.similar_list.as_ref().map_or(&[][..], |(_, _, l)| &l[..]);
            ScrollArea::vertical().auto_shrink(false).show(&mut child, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let width = ui.available_width();
                    let note = |ui: &mut Ui, m: &str| {
                        ui.label(egui::RichText::new(m).color(p.ink_2).font(text::SMALL.font()));
                    };
                    heading(ui, p, "Cross-references");
                    match (&message, &self.list) {
                        (Some(m), _) => note(ui, m),
                        (None, Some((_, _, list))) if list.is_empty() => note(ui, "No related verses."),
                        (None, Some((_, _, list))) => {
                            for rel in list {
                                let right = format!("{} votes", rel.xref.votes);
                                let label = xrefs_cli::label(&t.meta, &rel.xref);
                                if row(ui, t, p, width, label, right, None, &rel.verses) {
                                    jump(t, rel.verses.first(), actions);
                                }
                            }
                        }
                        (None, None) => {}
                    }
                    if message.is_none() {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(ATTRIBUTION).color(p.ink_3).font(theme::ui_font(11.0)));
                    }
                    similar_section(ui, t, p, width, similar, similar_list, self.orig_used, actions);
                });
            });
        } else if let Some(m) = message {
            egui::Frame::NONE.inner_margin(egui::Margin::same(16)).show(&mut child, |ui| {
                ui.label(egui::RichText::new(m).color(p.ink_2).font(text::SMALL.font()));
            });
        }

        if back && let Some(t) = &t {
            self.back(t, actions);
        }

        // Footer: how to use the panel.
        let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 40.0), rect.max);
        ui.painter().hline(footer.x_range(), footer.top() + 0.5, Stroke::new(1.0, p.separator));
        ui.painter().text(
            pos2(footer.left() + 16.0, footer.center().y),
            Align2::LEFT_CENTER,
            format!("Click a verse to open it · title returns to {reference}"),
            theme::ui_font(11.0),
            p.ink_3,
        );
    }
}

/// A section heading over one of the lists.
pub(crate) fn heading(ui: &mut Ui, p: &theme::Palette, title: &str) {
    ui.label(egui::RichText::new(title).color(p.ink).font(theme::ui_semibold(text::SMALL.size)));
}

/// The "Similar" section: a heading, the verses (or how to build the module) and the model.
#[allow(clippy::too_many_arguments)]
fn similar_section(
    ui: &mut Ui,
    t: &Translation,
    p: &theme::Palette,
    width: f32,
    similar: &Option<Result<Loaded, String>>,
    list: &[Row],
    orig_used: bool,
    actions: &mut Vec<Action>,
) {
    ui.add_space(12.0);
    heading(ui, p, "Similar");
    let note = |ui: &mut Ui, m: String| {
        ui.label(egui::RichText::new(m).color(p.ink_3).font(theme::ui_font(11.0)));
    };
    match similar {
        None => note(ui, HOW_TO_BUILD.to_string()),
        Some(Err(e)) => note(ui, format!("Couldn't read the similar verses: {e}")),
        Some(Ok(s)) => {
            if list.is_empty() {
                note(ui, "No similar verses.".to_string());
            }
            for sv in list {
                let Some(v) = t.verse_view(sv.verse) else { continue };
                let mut label =
                    format!("{} {}:{}", t.meta.ref_name(v.chapter.book()), v.chapter.chapter(), v.number);
                if v.number_end > v.number {
                    label += &format!("–{}", v.number_end);
                }
                let shared = shared_line(sv);
                if row(ui, t, p, width, label, sv.tags.join(" · "), shared.as_deref(), &[sv.verse]) {
                    jump(t, Some(&sv.verse), actions);
                }
            }
            ui.add_space(4.0);
            for source in &s.sources {
                note(ui, similar_cli::attribution(source));
            }
            if orig_used {
                note(ui, strongs_cli::ATTRIBUTION.to_string());
            }
            if let Some(m) = similar_cli::skipped_note(&s.skipped) {
                note(ui, m);
            }
        }
    }
}

/// The muted line of a row's shared original words ("Hebrew" rows only, up to three): the lemma,
/// or its transliteration where the lemma is Hebrew script, which the app's fonts can't show.
fn shared_line(r: &Row) -> Option<String> {
    let words: Vec<&str> = r
        .shared
        .iter()
        .zip(&r.shared_translit)
        .map(|(lemma, translit)| if lemma.contains(is_hebrew) { translit.as_str() } else { lemma.as_str() })
        .filter(|w| !w.is_empty())
        .collect();
    (!words.is_empty()).then(|| words.join(" · "))
}

/// One clickable verse row: the reference, `right` in the corner, the text below and, when given,
/// a muted line `muted` under it; true on a click.
#[allow(clippy::too_many_arguments)]
pub(crate) fn row(
    ui: &mut Ui,
    t: &Translation,
    p: &theme::Palette,
    width: f32,
    label: String,
    right: String,
    muted: Option<&str>,
    verses: &[u32],
) -> bool {
    let body: Vec<String> = verses.iter().filter_map(|&i| t.verse_view(i)).map(|v| v.plain_text()).collect();
    let mut job = LayoutJob::single_section(
        body.join(" "),
        TextFormat {
            font_id: FontId::new(text::SNIPPET_SM.size, theme::family(theme::SERIF)),
            color: p.ink,
            line_height: Some(20.0),
            ..Default::default()
        },
    );
    job.wrap = TextWrapping {
        max_width: width - 16.0,
        max_rows: 4,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    let galley = ui.painter().layout_job(job);
    let extra = if muted.is_some() { 16.0 } else { 0.0 };
    let h = 10.0 + 16.0 + 4.0 + galley.size().y + extra + 10.0;
    let (r, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    if let Some(fill) = widgets::hover_fill(ui, &resp, p, false) {
        ui.painter().rect_filled(r, 10.0, fill);
    }
    let cy = r.top() + 18.0;
    ui.painter().text(
        pos2(r.left() + 8.0, cy),
        Align2::LEFT_CENTER,
        label,
        theme::ui_semibold(text::SMALL.size),
        p.ink,
    );
    ui.painter().text(pos2(r.right() - 8.0, cy), Align2::RIGHT_CENTER, right, theme::ui_font(11.0), p.ink_3);
    let below = galley.size().y;
    ui.painter().galley(pos2(r.left() + 8.0, r.top() + 30.0), galley, p.ink);
    if let Some(m) = muted {
        let at = pos2(r.left() + 8.0, r.top() + 30.0 + below + 10.0);
        ui.painter().text(at, Align2::LEFT_CENTER, m, theme::ui_font(11.0), p.ink_3);
    }
    resp.clicked()
}

/// Goes to verse index `i` of `t`, flashing it.
pub(crate) fn jump(t: &Translation, i: Option<&u32>, actions: &mut Vec<Action>) {
    if let Some(v) = i.and_then(|&i| t.verse_view(i)) {
        actions.push(Action::Jump { chapter: v.chapter, verse: Some(v.number), flash: true });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_of(shared: &[&str], translit: &[&str]) -> Row {
        Row {
            verse: 0,
            score: 0.0,
            tags: vec![],
            shared: shared.iter().map(|s| s.to_string()).collect(),
            shared_translit: translit.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn the_muted_line_shows_greek_as_written_and_hebrew_as_its_transliteration() {
        let r = row_of(&["ἀγάπη", "אהב"], &["agapē", "ʼahav"]);
        assert_eq!(shared_line(&r).as_deref(), Some("ἀγάπη · ʼahav"));
        assert_eq!(shared_line(&row_of(&[], &[])), None);
    }
    use bible_core::ChapterIdx;
    use bible_core::books::BookId;
    use bible_core::model::{TranslationBuilder, TranslationMeta};

    #[test]
    fn opening_again_reads_cross_references_imported_since() {
        let dir = std::env::temp_dir().join(format!("bible-rs-related-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let verse = VerseRef::new(BookId::PSALMS, 23, 2);
        let mut panel = RelatedPanel::default();
        let count = |panel: &RelatedPanel| match &panel.data {
            Some(Some(Ok(x))) => x.len(),
            _ => 0,
        };
        panel.open(verse);
        panel.read_xrefs(&dir);
        assert!(count(&panel) > 1, "the bundled cross-references");

        let own = Xrefs::parse("John.3.16\tGen.1.1\t1\n");
        let path = xrefs_cli::path(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, own.encode().unwrap()).unwrap();
        panel.read_xrefs(&dir);
        assert!(count(&panel) > 1, "read again only when the panel opens");
        panel.open(verse);
        panel.read_xrefs(&dir);
        assert_eq!(count(&panel), 1, "the imported cross-references");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_again_reads_similar_verses_imported_since() {
        let dir = std::env::temp_dir().join(format!("bible-rs-similar-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let verse = VerseRef::new(BookId::PSALMS, 23, 2);
        let mut panel = RelatedPanel::default();
        let ids = |panel: &RelatedPanel| match &panel.similar {
            Some(Some(Ok(l))) => l.sources.iter().map(|s| s.translation.clone()).collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        panel.open(verse);
        panel.read_similar(&dir);
        assert_eq!(ids(&panel), ["kr38", "web"], "the bundled sources");

        let (from, to) = (VerseRef::new(BookId(42), 3, 16).key(), VerseRef::new(BookId(0), 1, 1).key());
        let own = bible_core::similar::Similar::parse(&format!(
            "# model: m\n# translation: asv\n{from}\t{to}\t0.5\n"
        ));
        let path = similar_cli::dir(&dir).join("asv.similar.zst");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, own.unwrap().encode().unwrap()).unwrap();
        panel.read_similar(&dir);
        assert_eq!(ids(&panel), ["kr38", "web"], "read again only when the panel opens");
        panel.open(verse);
        panel.read_similar(&dir);
        assert_eq!(ids(&panel), ["kr38", "web", "asv"], "the imported module");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn title_click_jumps_back_to_the_panels_verse_after_a_row_click() {
        let mut b = TranslationBuilder::new(TranslationMeta { id: "kjv".into(), ..Default::default() });
        b.begin_book(BookId::PSALMS);
        b.begin_chapter(23);
        for n in 1..=3 {
            b.begin_verse(n, n);
            b.text("a");
        }
        let t = b.finish();
        let mut panel = RelatedPanel::default();
        panel.open(VerseRef::new(BookId::PSALMS, 23, 2));
        let mut actions = Vec::new();

        jump(&t, Some(&2), &mut actions); // a row: verse 3
        actions.clear();
        panel.back(&t, &mut actions);

        let psalm = ChapterIdx::new(BookId::PSALMS, 23).unwrap();
        assert!(
            matches!(actions[..], [Action::Jump { chapter, verse: Some(2), flash: true }] if chapter == psalm),
            "{} actions",
            actions.len()
        );
    }
}

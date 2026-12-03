//! ⌘F: the search field and its filters as a palette in the middle of the window, built like the
//! command palette (`ds-11`, [`crate::palette`]), while the results fill the sidebar beside it.
//! Commands and queries open in the centre, verses and views are chosen on the left.

use bible_core::books::BookId;
use eframe::egui::{
    self, Align2, FontId, Id, Key, LayerId, Margin, Modifiers, Order, Rect, Sense, Shape, Stroke, pos2, vec2,
};
use eframe::epaint::RectShape;

use crate::app::Settings;
use crate::icons;
use crate::palette::{FOOTER_H, QUERY_H, TOP, WIDTH, paint_footer};
use crate::sidebar::Sidebar;
use crate::theme;
use crate::widgets;

/// The query field's id.
pub const FIELD: &str = "search-palette-field";
/// The narrowest the palette gets beside the sidebar before it moves to the window's centre, and
/// the space it keeps from the area's edges.
const MIN_WIDTH: f32 = 440.0;
const MARGIN: f32 = 20.0;

pub struct SearchPalette {
    /// The field takes the keyboard this frame (on opening, after clearing, and on ⌘F while open).
    focus: bool,
}

impl Default for SearchPalette {
    fn default() -> Self {
        Self { focus: true }
    }
}

impl SearchPalette {
    /// Gives the field the keyboard again (⌘F while the palette is open).
    pub fn refocus(&mut self) {
        self.focus = true;
    }

    /// Draws the palette over `main`, the area beside the sidebar, with `here` (the book being
    /// read) offered in the book select. The query is the sidebar's, so its results follow every
    /// keystroke. Returns `true` when the palette should close.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        sidebar: &mut Sidebar,
        settings: &mut Settings,
        main: Rect,
        here: BookId,
    ) -> bool {
        let p = settings.theme.palette();
        // Escape closes the palette and keeps the search; an open book menu takes it first.
        if !egui::Popup::is_any_open(ctx) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            sidebar.field_focused = false;
            return true;
        }
        let screen = ctx.content_rect();
        // Over the area beside the sidebar, so the results stay in view, unless that's too narrow.
        let area = if main.width() - 2.0 * MARGIN >= MIN_WIDTH { main } else { screen };
        let width = WIDTH.min(area.width() - 2.0 * MARGIN);
        let left = (area.center().x - width / 2.0).round();
        let top_left = pos2(left, screen.top() + TOP);
        // A press outside the palette and its menus (on the window's panels) closes it, and still
        // reaches what's under it (a result in the sidebar, the reader).
        let mut close = ctx
            .input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten())
            .is_some_and(|pos| ctx.layer_id_at(pos).is_none_or(|l| l.order == Order::Background));
        // Dim the reading area only: the sidebar's results stay as bright as the palette.
        ctx.layer_painter(LayerId::new(Order::Middle, Id::unique("search-palette-dim")))
            .rect_filled(main, 0.0, p.scrim);
        egui::Area::new(Id::unique("search-palette")).order(Order::Foreground).fixed_pos(top_left).show(
            ctx,
            |ui| {
                ui.set_width(width);
                let radius = theme::radius::LG;
                // The panel goes under its content, painted once the content's height is known.
                let drop = ui.painter().add(Shape::Noop);
                let fill = ui.painter().add(Shape::Noop);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

                // Query: magnifier, the text, a clear button while there is any, an esc keycap.
                let (row, _) = ui.allocate_exact_size(vec2(width, QUERY_H), Sense::hover());
                let glass =
                    Rect::from_center_size(pos2(row.left() + 16.0 + 10.0, row.center().y), vec2(20.0, 20.0));
                icons::search(ui.painter(), glass, p.ink_2);
                let esc_w = widgets::keycap_width(ui.painter(), "esc");
                widgets::keycap(ui.painter(), p, row.right() - 16.0 - esc_w, row.center().y, "esc");
                let mut right = row.right() - 16.0 - esc_w - 12.0;
                let field_id = Id::unique(FIELD);
                if !sidebar.query.is_empty() {
                    // Clearing ends the search; the palette stays open for another.
                    let c = Rect::from_center_size(pos2(right - 9.0, row.center().y), vec2(18.0, 18.0));
                    let cr = ui.interact(c.expand(2.0), field_id.with("clear"), Sense::click());
                    widgets::pointer_on_hover(ui, &cr);
                    icons::clear(ui.painter(), c, p.ink_3, p.surface);
                    if cr.clicked() {
                        sidebar.query.clear();
                        self.focus = true;
                    }
                    right = c.left() - 8.0;
                }
                let edit_rect =
                    Rect::from_min_max(pos2(glass.right() + 12.0, row.top()), pos2(right, row.bottom()));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
                child.visuals_mut().text_cursor.stroke = Stroke::new(1.5, p.accent);
                let resp = child.add_sized(
                    edit_rect.size(),
                    egui::TextEdit::singleline(&mut sidebar.query)
                        .id(field_id)
                        .hint_text("Search the Bible")
                        .font(FontId::new(17.0, theme::family(theme::UI)))
                        .text_color(p.ink)
                        .frame(egui::Frame::NONE)
                        .margin(Margin::ZERO)
                        .align(Align2::LEFT_CENTER),
                );
                if std::mem::take(&mut self.focus) {
                    resp.request_focus();
                }
                if resp.changed() && sidebar.searching() {
                    settings.sidebar_open = true;
                }
                // Return opens the selected result (the sidebar jumps to it) and closes the palette.
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    close = true;
                }
                sidebar.field_focused = resp.has_focus() && !close;
                let (div, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
                ui.painter().rect_filled(div, 0.0, p.separator);

                // The filters, drawn by the sidebar that applies them.
                egui::Frame::NONE.inner_margin(Margin::same(16)).show(ui, |ui| {
                    ui.set_width(width - 32.0);
                    ui.spacing_mut().item_spacing.y = 12.0;
                    sidebar.search_options(ui, p, &mut settings.whole_words, here);
                });

                let (foot, _) = ui.allocate_exact_size(vec2(width, FOOTER_H), Sense::hover());
                let total = Rect::from_min_max(top_left, foot.max);
                ui.painter().set(drop, p.shadows.modal.drop_shape(total, radius));
                ui.painter().set(fill, RectShape::filled(total, radius, p.surface));
                p.shadows.modal.paint_ring(ui.painter(), total, radius);
                paint_footer(
                    &ui.painter().with_clip_rect(total),
                    p,
                    foot,
                    &[("↑↓", "Move"), ("↵", "Open"), ("esc", "Close")],
                    "Results are listed in the sidebar",
                );
            },
        );
        if close {
            sidebar.field_focused = false;
        }
        close
    }
}

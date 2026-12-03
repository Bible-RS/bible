//! ⌘F opens the search palette in the middle of the running app: typing there lists results in
//! the sidebar, Escape closes it keeping the search, return opens the selected result. Its own
//! test binary because it sets `BIBLE_RS_OFFSCREEN` (see `book_picker_app.rs`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use bible_core::books::{BookId, ChapterIdx};
use bible_rs::app::{BibleApp, Startup, initialize, online_counter};
use bible_rs::search_palette::FIELD;
use bible_rs::theme;
use eframe::egui::{self, Key, Modifiers, Shape};
use egui_kittest::Harness;

const JOHN: BookId = BookId(42);
const HEBREWS: BookId = BookId(57);
/// Left of this the text is in the (search) sidebar.
const SIDEBAR_RIGHT: f32 = 380.0;

/// Whether any visible text satisfies `want` (its text and left edge).
fn has_text(h: &Harness<'_, BibleApp>, want: &dyn Fn(&str, f32) -> bool) -> bool {
    fn find(shape: &Shape, clip: egui::Rect, want: &dyn Fn(&str, f32) -> bool) -> bool {
        match shape {
            Shape::Vec(v) => v.iter().any(|s| find(s, clip, want)),
            Shape::Text(t) => {
                want(t.galley.text(), t.pos.x) && clip.contains(t.visual_bounding_rect().center())
            }
            _ => false,
        }
    }
    h.output().shapes.iter().any(|s| find(&s.shape, s.clip_rect, want))
}

/// The palette's filters are showing (they are drawn nowhere else).
fn palette_open(h: &Harness<'_, BibleApp>) -> bool {
    has_text(h, &|t, x| t == "Whole words" && x > SIDEBAR_RIGHT)
}

/// The sidebar's result count ("13 verses in 1 book").
fn sidebar_results(h: &Harness<'_, BibleApp>) -> bool {
    has_text(h, &|t, x| t.contains(" verses in ") && x < SIDEBAR_RIGHT)
}

fn field_focused(h: &Harness<'_, BibleApp>) -> bool {
    h.ctx.memory(|m| m.has_focus(egui::Id::unique(FIELD)))
}

#[test]
fn search_palette_drives_the_sidebar_results() {
    // SAFETY: the only test in this binary, so nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("BIBLE_RS_OFFSCREEN", "1") };
    let dir = std::env::temp_dir().join(format!("bible-rs-search-palette-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut init = initialize(dir.clone(), Arc::new(|| {})).expect("loading data");
    init.settings.onboarded = true;
    init.settings.translation = "kjv".into();
    init.settings.sidebar_open = false;
    // Away from the results' book, so opening one moves the reader to another book.
    init.settings.chapter = ChapterIdx::new(JOHN, 1).unwrap().0;
    let startup =
        Startup { t0: Instant::now(), probe: false, init: Duration::ZERO, first_ui: None, frames: 0 };
    let mut h = Harness::builder().with_size(egui::vec2(1280.0, 1000.0)).build_eframe(|cc| {
        cc.egui_ctx.set_fonts(theme::font_definitions());
        BibleApp::new(cc, init, online_counter(), startup)
    });
    h.run_steps(8);
    assert!(!palette_open(&h));

    // ⌘F opens the palette with the keyboard in its field.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(3);
    assert!(palette_open(&h), "⌘F opens the palette");
    assert!(field_focused(&h), "the palette's field has the keyboard");

    // Typing lists results in the sidebar, which opens for them.
    h.event(egui::Event::Text("Melchisedec".into()));
    h.run_steps(3);
    assert!(h.state().sidebar.searching());
    assert!(sidebar_results(&h), "the results are in the sidebar");
    let (_, total) = h.state().sidebar.result_position().expect("results");
    assert!(total > 1);

    // Escape closes the palette and keeps the search.
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(!palette_open(&h), "Escape closes the palette");
    assert!(!field_focused(&h));
    assert_eq!(h.state().sidebar.query(), "Melchisedec", "Escape keeps the query");
    assert!(sidebar_results(&h), "and the results");

    // ⌘F again: the same search, focused. ↓ selects the next result and opens it, in another
    // book than the one being read; the selection stays on it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(3);
    assert!(palette_open(&h));
    assert!(field_focused(&h));
    assert_eq!(h.state().reader.location.0, ChapterIdx::new(JOHN, 1).unwrap(), "nothing opened yet");
    h.key_press(Key::ArrowDown);
    h.run_steps(4);
    // "Melchisedec" (the KJV's New Testament spelling): Hebrews 5:6, then 5:10.
    assert_eq!(h.state().reader.location.0, ChapterIdx::new(HEBREWS, 5).unwrap(), "↓ opens the result");
    assert_eq!(h.state().sidebar.result_position(), Some((2, total)), "↓ selects the next result");
    assert!(palette_open(&h), "and the palette stays");

    // Return opens the selected result and closes the palette; the results stay, and the
    // reader's navigator steps through them.
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert!(!palette_open(&h), "return closes the palette");
    assert_eq!(h.state().reader.location.0, ChapterIdx::new(HEBREWS, 5).unwrap());
    assert_eq!(h.state().sidebar.result_position(), Some((2, total)));
    assert!(sidebar_results(&h));
    assert!(has_text(&h, &|t, _| t == format!("Result 2 of {total}")), "the navigator shows it");

    // ⌘K from the focused search palette hands the keyboard to the command palette: ↓ and return
    // must not step through or open search results behind it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(3);
    assert!(palette_open(&h));
    assert!(field_focused(&h));
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(3);
    assert!(!palette_open(&h), "⌘K replaces the search palette");
    assert!(!h.state().sidebar.field_focused, "the sidebar's search field is not focused any more");
    h.key_press(Key::ArrowDown);
    h.run_steps(3);
    assert_eq!(h.state().sidebar.result_position(), Some((2, total)), "↓ does not step the results");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().sidebar.result_position(), Some((2, total)), "return does not open a result");
    assert_eq!(h.state().reader.location.0, ChapterIdx::new(HEBREWS, 5).unwrap());

    // Reopened, a click in the reader closes the palette; the search stays.
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(3);
    assert!(palette_open(&h));
    let at = egui::pos2(900.0, 800.0);
    h.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
    assert!(!palette_open(&h), "a click outside closes the palette");
    assert!(h.state().sidebar.searching());
    let _ = std::fs::remove_dir_all(&dir);
}

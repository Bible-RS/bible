//! The Original words panel in the running app: the verse menu opens it in the Related panel's
//! place, one side panel at a time. Its own test binary because it sets `BIBLE_RS_OFFSCREEN`
//! (see `book_picker_app.rs`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use bible_core::VerseRef;
use bible_core::books::{BookId, ChapterIdx};
use bible_rs::app::{BibleApp, Startup, initialize, online_counter};
use bible_rs::reader::TextPos;
use bible_rs::theme;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Shape};
use egui_kittest::Harness;

const JOHN: BookId = BookId(42);
const ORIGINALS_FOOTER: &str = "Click a word for its entry · title returns to John 3:16";
const RELATED_FOOTER: &str = "Click a verse to open it · title returns to John 3:16";

/// Where `label` was drawn last frame.
fn find(h: &Harness<'_, BibleApp>, label: &str) -> Option<Pos2> {
    fn walk(shape: &Shape, label: &str) -> Option<Pos2> {
        match shape {
            Shape::Vec(v) => v.iter().find_map(|s| walk(s, label)),
            Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect().center()),
            _ => None,
        }
    }
    h.output().shapes.iter().find_map(|c| walk(&c.shape, label))
}

fn click(h: &mut Harness<'_, BibleApp>, at: Pos2, button: PointerButton) {
    h.event(Event::PointerMoved(at));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(4);
}

/// Right-clicks John 3:16 and picks `item` in the verse menu.
fn verse_menu(h: &mut Harness<'_, BibleApp>, item: &str) {
    let verse = VerseRef::new(JOHN, 3, 16);
    let at = h.state().reader.point_at(TextPos { verse, offset: 4, column: 0 }).expect("John 3:16 on screen");
    click(h, at, PointerButton::Secondary);
    let at = find(h, item).unwrap_or_else(|| panic!("no {item:?} in the verse menu"));
    click(h, at, PointerButton::Primary);
}

#[test]
fn the_side_panel_holds_original_words_or_related_verses() {
    // SAFETY: the only test in this binary, so nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("BIBLE_RS_OFFSCREEN", "1") };
    let dir = std::env::temp_dir().join(format!("bible-rs-original-words-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut init = initialize(dir.clone(), Arc::new(|| {})).expect("loading data");
    init.settings.onboarded = true;
    init.settings.translation = "kjv".into();
    init.settings.chapter = ChapterIdx::new(JOHN, 3).unwrap().0;
    let startup =
        Startup { t0: Instant::now(), probe: false, init: Duration::ZERO, first_ui: None, frames: 0 };
    let mut h = Harness::builder().with_size(egui::vec2(1280.0, 1400.0)).build_eframe(move |cc| {
        cc.egui_ctx.set_fonts(theme::font_definitions());
        BibleApp::new(cc, init, online_counter(), startup)
    });
    h.run_steps(4);

    verse_menu(&mut h, "Related Verses");
    assert!(find(&h, RELATED_FOOTER).is_some(), "the Related panel is open");

    verse_menu(&mut h, "Original Words");
    assert!(find(&h, ORIGINALS_FOOTER).is_some(), "the Original words panel is open on the verse");
    assert!(!h.state().related.is_open(), "Related closes");

    verse_menu(&mut h, "Related Verses");
    assert!(find(&h, RELATED_FOOTER).is_some(), "the Related panel is back");
    assert!(find(&h, ORIGINALS_FOOTER).is_none(), "Original words closes");

    let _ = std::fs::remove_dir_all(&dir);
}

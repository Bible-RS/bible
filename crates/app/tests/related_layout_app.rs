//! The Related panel in a window at its smallest beside the widest sidebar (a search's): the panel
//! stays out of the sidebar. Its own test binary because it sets `BIBLE_RS_OFFSCREEN` (see
//! `book_picker_app.rs`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use bible_core::VerseRef;
use bible_core::books::{BookId, ChapterIdx};
use bible_rs::app::{BibleApp, Startup, initialize, online_counter};
use bible_rs::theme;
use eframe::egui::{self, Rect, Shape};
use egui_kittest::Harness;

const JOHN: BookId = BookId(42);

/// Where `label` was drawn last frame.
fn find(h: &Harness<'_, BibleApp>, label: &str) -> Option<Rect> {
    fn walk(shape: &Shape, label: &str) -> Option<Rect> {
        match shape {
            Shape::Vec(v) => v.iter().find_map(|s| walk(s, label)),
            Shape::Text(t) if t.galley.text() == label => Some(t.visual_bounding_rect()),
            _ => None,
        }
    }
    h.output().shapes.iter().find_map(|c| walk(&c.shape, label))
}

#[test]
fn the_related_panel_stays_out_of_the_search_sidebar_in_the_smallest_window() {
    // SAFETY: the only test in this binary, so nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("BIBLE_RS_OFFSCREEN", "1") };
    let dir = std::env::temp_dir().join(format!("bible-rs-related-layout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut init = initialize(dir.clone(), Arc::new(|| {})).expect("loading data");
    init.settings.onboarded = true;
    init.settings.translation = "kjv".into();
    init.settings.chapter = ChapterIdx::new(JOHN, 3).unwrap().0;
    init.settings.sidebar_open = true;
    let startup =
        Startup { t0: Instant::now(), probe: false, init: Duration::ZERO, first_ui: None, frames: 0 };
    // The window's minimum size.
    let mut h = Harness::builder().with_size(egui::vec2(620.0, 800.0)).build_eframe(move |cc| {
        cc.egui_ctx.set_fonts(theme::font_definitions());
        BibleApp::new(cc, init, online_counter(), startup)
    });
    h.state_mut().sidebar.query = "love".into();
    h.state_mut().related.open(VerseRef::new(JOHN, 3, 16));
    h.run_steps(6);

    let search_sidebar = 352.0;
    let title = find(&h, "Related verses").expect("the Related panel is open");
    assert!(title.left() >= search_sidebar, "the panel's title at {title:?} is inside the sidebar");
    let _ = std::fs::remove_dir_all(&dir);
}

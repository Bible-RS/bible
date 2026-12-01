//! Switching to reading by chapter keeps the chapter being read. Its own test binary because it
//! sets `BIBLE_RS_OFFSCREEN` before anything else runs.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bible_core::books::{BookId, ChapterIdx};
use bible_rs::app::{BibleApp, Startup, initialize, online_counter};
use bible_rs::reader::Scrolling;
use bible_rs::theme;
use eframe::egui;
use egui_kittest::Harness;

#[test]
fn switching_to_by_chapter_keeps_the_chapter_at_the_reading_line() {
    // SAFETY: the only test in this binary, so nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("BIBLE_RS_OFFSCREEN", "1") };
    let dir = std::env::temp_dir().join(format!("bible-rs-chapter-mode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut init = initialize(dir.clone(), Arc::new(|| {})).expect("loading data");
    init.settings.onboarded = true;
    init.settings.scrolling = Scrolling::Continuous;
    let first = ChapterIdx::new(BookId(45), 13).unwrap();
    init.settings.chapter = first.0;
    let startup =
        Startup { t0: Instant::now(), probe: false, init: Duration::ZERO, first_ui: None, frames: 0 };
    let mut harness = Harness::builder().with_size(egui::vec2(1280.0, 800.0)).build_eframe(|cc| {
        cc.egui_ctx.set_fonts(theme::font_definitions());
        BibleApp::new(cc, init, online_counter(), startup)
    });
    harness.run_steps(6);

    // Scroll until the next chapter is the one being read while the anchor is still in this one.
    let next = first.next().unwrap();
    for _ in 0..200 {
        let reader = &harness.state().reader;
        if reader.location.0 == next && reader.anchor.chapter == first {
            break;
        }
        harness.state_mut().reader.anchor.offset += 40.0;
        harness.run_steps(2);
    }
    assert_eq!(harness.state().reader.location.0, next);
    assert_eq!(harness.state().reader.anchor.chapter, first);

    harness.state_mut().settings.scrolling = Scrolling::Chapter;
    harness.run_steps(4);
    assert_eq!(harness.state().reader.anchor.chapter, next);
    assert_eq!(harness.state().reader.location.0, next);
    let _ = std::fs::remove_dir_all(dir);
}

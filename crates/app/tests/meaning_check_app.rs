//! Ticking **Meaning** while a query is already in the search field asks the model at once,
//! without a second Enter in the field. Its own test binary because it sets
//! `BIBLE_RS_OFFSCREEN` (see `book_picker_app.rs`).

use std::io::Read;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bible_core::books::{BookId, ChapterIdx};
use bible_rs::app::{BibleApp, Startup, initialize, online_counter};
use bible_rs::meaning::{ApiSettings, OPENAI_KEY_ADDRESS, Provider};
use bible_rs::theme;
use eframe::egui::{self, Shape};
use egui_kittest::Harness;

/// Where the sidebar paints `label`, if it does.
fn sidebar_text(h: &Harness<'_, BibleApp>, label: &str) -> Option<egui::Pos2> {
    fn find(shape: &Shape, clip: egui::Rect, label: &str) -> Option<egui::Pos2> {
        match shape {
            Shape::Vec(v) => v.iter().find_map(|s| find(s, clip, label)),
            Shape::Text(t) => {
                let c = t.visual_bounding_rect().center();
                (t.galley.text() == label && t.pos.x < 280.0 && clip.contains(c)).then_some(c)
            }
            _ => None,
        }
    }
    h.output().shapes.iter().find_map(|s| find(&s.shape, s.clip_rect, label))
}

fn click(h: &mut Harness<'_, BibleApp>, pos: egui::Pos2) {
    h.event(egui::Event::PointerMoved(pos));
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
}

/// `request` for a failure message: the Authorization header's value left out.
fn shown(request: &str) -> String {
    request
        .lines()
        .map(|l| if l.to_ascii_lowercase().starts_with("authorization:") { "authorization: …" } else { l })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The request the fake model server got within `wait`, if any.
fn request(server: &TcpListener, h: &mut Harness<'_, BibleApp>, wait: Duration) -> Option<String> {
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if let Ok((mut stream, _)) = server.accept() {
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            while let Ok(n) = stream.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            return Some(String::from_utf8_lossy(&buf).into_owned());
        }
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

#[test]
fn ticking_meaning_sends_the_query_already_in_the_field() {
    // SAFETY: the only test in this binary, so nothing else reads the environment meanwhile.
    // On macOS and Windows keys live in the system store: the tests' own service keeps the app's
    // saved keys out of reach.
    unsafe {
        std::env::set_var("BIBLE_RS_OFFSCREEN", "1");
        std::env::set_var("BIBLE_RS_KEYCHAIN_SERVICE", "bible-rs-tests");
    }
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let port = server.local_addr().unwrap().port();

    let dir = std::env::temp_dir().join(format!("bible-rs-meaning-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut init = initialize(dir.clone(), Arc::new(|| {})).expect("loading data");
    init.settings.onboarded = true;
    init.settings.translation = "kjv".into();
    init.settings.sidebar_open = true;
    init.settings.chapter = ChapterIdx::new(BookId(42), 1).unwrap().0;
    init.settings.meaning_search = true;
    init.settings.meaning_api = ApiSettings {
        provider: Provider::OpenAi,
        openai_model: "test-model".into(),
        openai_base_url: format!("http://127.0.0.1:{port}/v1"),
        ..ApiSettings::default()
    };
    // A key saved for OpenAI's own address (in the data folder's file store on Linux; the system
    // stores are left alone) must not go to the local server.
    let file_store = cfg!(not(any(target_os = "macos", windows)));
    if file_store {
        init.library.set_api_key("meaning.openai", "sk-saved-for-openai").unwrap();
        init.library.set_api_key(OPENAI_KEY_ADDRESS, "https://api.openai.com/v1").unwrap();
    }
    let startup =
        Startup { t0: Instant::now(), probe: false, init: Duration::ZERO, first_ui: None, frames: 0 };
    let mut h = Harness::builder().with_size(egui::vec2(1280.0, 1000.0)).build_eframe(|cc| {
        cc.egui_ctx.set_fonts(theme::font_definitions());
        BibleApp::new(cc, init, online_counter(), startup)
    });
    h.run_steps(8);

    // An ordinary search is showing; nothing has gone to the model.
    h.state_mut().sidebar.focus_search(Some("love that seeks not its own".into()));
    h.run_steps(4);
    let meaning = sidebar_text(&h, "Meaning").expect("the Meaning checkbox is shown");
    assert!(request(&server, &mut h, Duration::from_millis(300)).is_none(), "nothing asked yet");

    // Ticking the box asks about the query in the field.
    click(&mut h, meaning);
    h.run_steps(2);
    let sent = request(&server, &mut h, Duration::from_secs(5)).expect("ticking Meaning asks the model");
    assert!(sent.starts_with("POST /v1/chat/completions"), "{}", shown(&sent));
    assert!(sent.contains("love that seeks not its own"), "{}", shown(&sent));
    let authorization = sent.lines().any(|l| l.to_ascii_lowercase().starts_with("authorization:"));
    assert!(!authorization, "a key went to a server it was not saved for:\n{}", shown(&sent));

    // Unticking does not ask again.
    let meaning = sidebar_text(&h, "Meaning").expect("still shown");
    click(&mut h, meaning);
    h.run_steps(2);
    assert!(request(&server, &mut h, Duration::from_millis(500)).is_none(), "unticking asks nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

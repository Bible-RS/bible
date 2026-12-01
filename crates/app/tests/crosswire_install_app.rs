//! Settings › Translations › Install from CrossWire in the running app: nothing is fetched before
//! the click, nothing is written before the terms are accepted, and once the word-form index has
//! been built the sidebar loads it without a restart. A local server hands out a synthetic module
//! and a script stands in for the Voikko helper. Its own test binary because it sets environment
//! variables (see `book_picker_app.rs`).
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bible_core::books::{BookId, ChapterIdx};
use bible_core::catalog::{self, Entry};
use bible_rs::app::{BibleApp, Startup, initialize, online_counter};
use bible_rs::install_sheet::Installer;
use bible_rs::theme;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Shape};
use egui_kittest::Harness;
use sha2::{Digest, Sha256};

const MATTHEW: BookId = BookId(39);
const ABOUT: &str = "A synthetic test module.\n\nPublic domain.";

const READY: &str = r#"{"type":"ready","protocol":"voikko-morph","version":1,"lang":"fi","program":"fake","program_version":"9","analyzer":"fake","analyzer_version":"1","features":["wordbases","participle"]}"#;

/// A stand-in helper at `path`: it greets with `ready` and, once `gate` is there, answers that it
/// knows none of the words.
fn fake_helper(path: &Path, ready: &str, gate: &Path) {
    let script = format!(
        r#"#!/bin/sh
exec awk '
NR == 1 {{ print "{ready}"; fflush(); next }}
{{
  system("i=0; while [ ! -e {gate} ] && [ $i -lt 600 ]; do sleep 0.05; i=$((i+1)); done")
  match($0, /"id":[0-9]+/); id = substr($0, RSTART + 5, RLENGTH - 5)
  w = $0; sub(/.*"words":\[/, "", w); sub(/\].*/, "", w)
  n = (w == "") ? 0 : split(w, parts, ",")
  out = ""
  for (i = 1; i <= n; i++) out = out (i > 1 ? "," : "") "[]"
  printf "{{\"type\":\"readings\",\"id\":%s,\"words\":[%s]}}\n", id, out; fflush()
}}'
"#,
        ready = ready.replace('"', "\\\""),
        gate = gate.display()
    );
    write_executable(path, &script);
}

/// Writes a script through a child process, so this one never holds it open for writing: a thread
/// forking meanwhile would inherit the descriptor, and running the script could then fail with
/// "Text file busy" (as in `lang_voikko`'s tests).
fn write_executable(path: &Path, script: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    assert!(writer.wait().unwrap().success(), "could not write {}", path.display());
}

/// A RawText SWORD module holding two verses of the (public domain) Finnish Bible of 1933/38.
fn module_zip() -> Vec<u8> {
    let verses =
        ["Mutta minä sanon teille: rakastakaa vihollisianne.", "Sillä niin on Jumala maailmaa rakastanut."];
    // Entries 0–3 are the module, testament, book and chapter headings; Matthew 1:1 is entry 4.
    let (mut index, mut data) = (vec![0u8; 4 * 6], Vec::new());
    for v in verses {
        index.extend_from_slice(&(data.len() as u32).to_le_bytes());
        index.extend_from_slice(&(v.len() as u16).to_le_bytes());
        data.extend_from_slice(v.as_bytes());
    }
    let conf = "[Test]\nDataPath=./modules/texts/rawtext/test/\nModDrv=RawText\nSourceType=Plaintext\n\
                Encoding=UTF-8\nVersification=KJV\nLang=fi\nDescription=Test Module\n\
                About=A synthetic test module.\\par\\par Public domain.\nDistributionLicense=Public Domain\n";
    let mut out = std::io::Cursor::new(Vec::new());
    let mut z = zip::ZipWriter::new(&mut out);
    for (name, bytes) in [
        ("mods.d/test.conf", conf.as_bytes()),
        ("modules/texts/rawtext/test/nt.vss", &index),
        ("modules/texts/rawtext/test/nt", &data),
    ] {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
    out.into_inner()
}

/// Serves `body` for every request; returns the base URL and the request count.
fn serve(body: Vec<u8>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let hits2 = hits.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
            }
            hits2.fetch_add(1, Ordering::SeqCst);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
    });
    (base, hits)
}

/// Every text drawn last frame, with where.
fn texts(h: &Harness<'_, BibleApp>) -> Vec<(String, Pos2)> {
    fn walk(shape: &Shape, out: &mut Vec<(String, Pos2)>) {
        match shape {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect().center())),
            _ => {}
        }
    }
    let mut out = Vec::new();
    h.output().shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

/// Where `label` was drawn last frame.
fn find(h: &Harness<'_, BibleApp>, label: &str) -> Option<Pos2> {
    texts(h).into_iter().find(|(t, _)| t == label).map(|(_, at)| at)
}

fn shows(h: &Harness<'_, BibleApp>, part: &str) -> bool {
    texts(h).iter().any(|(t, _)| t.contains(part))
}

/// Whether the catalogue row with `detail` under its name also has `label` (a button or badge).
fn row_has(h: &Harness<'_, BibleApp>, detail: &str, label: &str) -> bool {
    let Some(at) = find(h, detail) else { return false };
    texts(h).iter().any(|(t, p)| t == label && (p.y - at.y).abs() < 20.0)
}

/// Frames until `done`, for replies from threads and the helper.
fn wait(h: &mut Harness<'_, BibleApp>, what: &str, done: impl Fn(&Harness<'_, BibleApp>) -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        h.run_steps(2);
        if done(h) {
            return;
        }
        assert!(Instant::now() < until, "timed out waiting for {what}; on screen: {:?}", texts(h));
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Frames for a while, so that anything on its way would have arrived.
fn settle(h: &mut Harness<'_, BibleApp>) {
    for _ in 0..25 {
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn click(h: &mut Harness<'_, BibleApp>, at: Pos2) {
    h.event(Event::PointerMoved(at));
    h.step();
    for pressed in [true, false] {
        let button = PointerButton::Primary;
        h.event(Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(4);
}

fn press(h: &mut Harness<'_, BibleApp>, label: &str) {
    let at = find(h, label).unwrap_or_else(|| panic!("no {label:?} on screen: {:?}", texts(h)));
    click(h, at);
}

/// Presses **Install…** on the catalogue row with `detail` under its name.
fn install(h: &mut Harness<'_, BibleApp>, detail: &str) {
    let y = find(h, detail).unwrap_or_else(|| panic!("no row {detail:?}: {:?}", texts(h))).y;
    let at = texts(h)
        .into_iter()
        .find(|(t, p)| t == "Install…" && (p.y - y).abs() < 20.0)
        .unwrap_or_else(|| panic!("no Install… on the row {detail:?}"))
        .1;
    click(h, at);
}

#[test]
fn installing_asks_for_acceptance_then_indexes_in_the_background() {
    let dir = std::env::temp_dir().join(format!("bible-rs-crosswire-app-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let data = dir.join("data");
    let helper = dir.join("helper");
    // SAFETY: the only test in this binary, and the app's threads don't exist yet.
    unsafe {
        std::env::set_var("BIBLE_RS_OFFSCREEN", "1");
        std::env::set_var("BIBLE_RS_BACKGROUND", "1");
        std::env::set_var("BIBLE_RS_HOME", &data);
        // Not there until the script is written below.
        std::env::set_var("BIBLE_RS_LANG_VOIKKO", &helper);
        std::env::set_var("BIBLE_RS_DEMO", "settings:translations");
    }
    let zip = module_zip();
    let sha: String = Sha256::digest(&zip).iter().map(|b| format!("{b:02x}")).collect();
    let (base, hits) = serve(zip);
    let entry = |id, abbrev, name, sha256: &str| Entry {
        id,
        abbrev,
        name,
        url: format!("{base}/{id}.zip"),
        sha256: sha256.to_string(),
        license: "Test licence",
        ..catalog::entries().remove(0)
    };
    let entries = vec![
        entry("plain", "PLN", "Plain Test Bible", &sha),
        entry("indexed", "IDX", "Indexed Test Bible", &sha),
        entry("changed", "CHG", "Changed Test Bible", &"0".repeat(64)),
        entry("outdated", "OLD", "Outdated Helper Bible", &sha),
    ];
    const PLAIN: &str = "PLN · Test licence";
    const INDEXED: &str = "IDX · Test licence";
    const CHANGED: &str = "CHG · Test licence";
    const OUTDATED: &str = "OLD · Test licence";

    let mut init = initialize(data.clone(), Arc::new(|| {})).expect("loading data");
    init.settings.onboarded = true;
    init.settings.translation = "kjv".into();
    init.settings.chapter = ChapterIdx::new(MATTHEW, 1).unwrap().0;
    let startup =
        Startup { t0: Instant::now(), probe: false, init: Duration::ZERO, first_ui: None, frames: 0 };
    let mut h = Harness::builder().with_size(egui::vec2(1000.0, 1800.0)).build_eframe(move |cc| {
        cc.egui_ctx.set_fonts(theme::font_definitions());
        BibleApp::new(cc, init, online_counter(), startup)
    });
    h.state_mut().install = Installer::new(entries);
    let nothing_written = |id: &str| !data.join("translations").join(format!("{id}.bbl")).exists();

    // The section lists the catalogue without asking the server anything.
    wait(&mut h, "the section", |h| find(h, "Install from CrossWire").is_some());
    settle(&mut h);
    for row in [PLAIN, INDEXED, CHANGED] {
        assert!(row_has(&h, row, "Install…"), "{row}");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0, "no network before a click");

    // Install… shows the module's terms; nothing is installed while they are on screen.
    install(&mut h, PLAIN);
    wait(&mut h, "the terms", |h| find(h, "Accept").is_some());
    settle(&mut h);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(find(&h, ABOUT).is_some(), "the About text: {:?}", texts(&h));
    assert!(find(&h, "Distribution licence: Public Domain").is_some());
    assert!(nothing_written("plain") && !h.state().library.contains("plain"));

    // Cancel installs nothing.
    press(&mut h, "Cancel");
    settle(&mut h);
    assert!(find(&h, "Accept").is_none(), "the sheet closed");
    assert!(nothing_written("plain") && !h.state().library.contains("plain"));
    assert!(row_has(&h, PLAIN, "Install…"));

    // So does Escape.
    install(&mut h, PLAIN);
    wait(&mut h, "the terms", |h| find(h, "Accept").is_some());
    h.key_press(egui::Key::Escape);
    settle(&mut h);
    assert!(find(&h, "Accept").is_none() && nothing_written("plain"));

    // A module that no longer matches its pin is refused; Retry asks the server again.
    install(&mut h, CHANGED);
    wait(&mut h, "the error", |h| find(h, "Retry").is_some());
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    assert!(shows(&h, "bible-rs import changed.zip --abbrev CHG"), "{:?}", texts(&h));
    press(&mut h, "Retry");
    wait(&mut h, "the second error", |h| hits.load(Ordering::SeqCst) == 4 && find(h, "Retry").is_some());
    press(&mut h, "Close");
    assert!(find(&h, "Retry").is_none(), "the sheet closed");
    assert!(nothing_written("changed") && row_has(&h, CHANGED, "Install…"));

    // Accept installs. Without the helper one line says how to get word-form search.
    install(&mut h, PLAIN);
    wait(&mut h, "the terms", |h| find(h, "Accept").is_some());
    press(&mut h, "Accept");
    wait(&mut h, "the result", |h| find(h, "Close").is_some());
    assert_eq!(hits.load(Ordering::SeqCst), 5);
    assert!(h.state().library.contains("plain") && !nothing_written("plain"));
    assert!(shows(&h, "Plain Test Bible is installed as “plain”"), "{:?}", texts(&h));
    assert!(shows(&h, "Word-form search needs the helper: voikko-morph not found"), "{:?}", texts(&h));
    assert!(row_has(&h, PLAIN, "Installed") && !row_has(&h, PLAIN, "Install…"));
    press(&mut h, "Close");
    assert!(find(&h, "Close").is_none(), "the sheet closed");

    // With the helper there, the index is built in the background.
    let gate = dir.join("gate");
    fake_helper(&helper, READY, &gate);
    install(&mut h, INDEXED);
    wait(&mut h, "the terms", |h| find(h, "Accept").is_some());
    press(&mut h, "Accept");
    const BUILDING: &str = "Building the word-form index…";
    wait(&mut h, "the index to start", |h| find(h, BUILDING).is_some());

    // Meanwhile the new translation is searched, and the sidebar finds it has no index yet.
    h.state_mut().settings.translation = "indexed".into();
    h.state_mut().settings.sidebar_open = true;
    h.state_mut().sidebar.query = "rakastakaa ".into();
    settle(&mut h);
    assert!(h.state().sidebar.result_position().is_some(), "the sidebar searched the new translation");
    assert!(find(&h, BUILDING).is_some() && find(&h, "Word forms").is_none());

    // Once it is built, the sidebar reads it: word-form search is offered without a restart.
    std::fs::write(&gate, "").unwrap();
    wait(&mut h, "the index", |h| shows(h, "Word-form index built"));
    wait(&mut h, "word-form search", |h| find(h, "Word forms").is_some());
    assert!(data.join("search/indexed.words.zst").is_file());
    press(&mut h, "Close");
    assert!(row_has(&h, INDEXED, "Installed"));

    // A helper that cannot index leaves the translation installed, and says why.
    fake_helper(&helper, &READY.replace(r#","features":["wordbases","participle"]"#, ""), &gate);
    install(&mut h, OUTDATED);
    wait(&mut h, "the terms", |h| find(h, "Accept").is_some());
    press(&mut h, "Accept");
    wait(&mut h, "the failure", |h| shows(h, "Word-form index not built:"));
    assert!(shows(&h, "too old") && h.state().library.contains("outdated"));

    let _ = std::fs::remove_dir_all(&dir);
}

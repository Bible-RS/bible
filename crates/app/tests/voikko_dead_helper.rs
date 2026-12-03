//! A word-form helper that exits after the handshake is an error, not the end of bible-rs. The
//! app ends on SIGPIPE like other command-line tools (`bible-rs search … | head`), so a write to
//! a helper that is gone must not raise it. Its own test binary because it sets that disposition
//! for the whole process.
#![cfg(unix)]

use std::path::PathBuf;
use std::time::Duration;

use bible_rs::lang_voikko::Analyzer;

const READY: &str = r#"{"type":"ready","protocol":"voikko-morph","version":1,"lang":"fi","program":"fake","program_version":"9","analyzer":"fake","analyzer_version":"1","features":["wordbases","participle"]}"#;

#[test]
fn a_helper_that_exits_after_the_handshake_is_an_error() {
    // SAFETY: the only test in this binary, before any other thread starts.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let dir: PathBuf = std::env::temp_dir().join(format!("bible-rs-voikko-dead-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("dead-helper");
    std::fs::write(&path, format!("#!/bin/sh\nread line\necho '{READY}'\n")).unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
    std::fs::set_permissions(&path, perms).unwrap();

    let mut a = Analyzer::spawn(&path).expect("the handshake works");
    // Let it exit, so that the request goes to a closed pipe.
    std::thread::sleep(Duration::from_millis(300));
    let words: Vec<String> = (0..1000).map(|i| format!("sana{i}")).collect();
    assert!(a.analyze(&words).is_err(), "a helper that is gone gives no readings");
    drop(a);
    let _ = std::fs::remove_dir_all(&dir);
}

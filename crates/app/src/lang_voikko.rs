//! Client for the Finnish morphology helper `voikko-morph`, a separate program (GPL, see
//! [`HELPER_REPO`]) that wraps libvoikko. bible-rs never links Voikko: it talks to the
//! program over stdio with the `voikko-morph/1` protocol, one JSON message per line.
//!
//! 1. `{"type":"hello","protocol":"voikko-morph","version":1,"lang":"fi"}` →
//!    `{"type":"ready",…,"features":["wordbases","participle"]}`
//! 2. `{"type":"analyze","id":1,"words":[…]}` (at most 4096 words) →
//!    `{"type":"readings","id":1,"words":[[reading,…],…]}`, one list per word, empty if unknown.
//! 3. Closing stdin ends the program.
//!
//! The program is found through `BIBLE_RS_LANG_VOIKKO` (a path, or `off`), then `PATH`. A program
//! whose `ready` lacks the `wordbases` and `participle` features is too old for word-form search.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use bible_core::lemma::Reading;
use serde::Deserialize;

pub const PROGRAM: &str = "voikko-morph";
pub const ENV: &str = "BIBLE_RS_LANG_VOIKKO";
/// Where to get the helper.
pub const HELPER_REPO: &str = "https://github.com/Finnish-Code/voikko-morph";
/// Most words in one request.
pub const MAX_BATCH: usize = 4096;
const FEATURES: [&str; 2] = ["wordbases", "participle"];
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const BATCH_TIMEOUT: Duration = Duration::from_secs(120);

/// Why no analyzer is available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// `BIBLE_RS_LANG_VOIKKO=off`.
    Off,
    /// Not found (or the path in the variable does not exist).
    Missing,
    /// Found but too old: it does not send base-form parts and participles.
    Outdated(PathBuf),
    /// Found but would not start or answered wrongly.
    Failed(String),
}

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unavailable::Off => write!(f, "{PROGRAM} is turned off ({ENV}=off)"),
            Unavailable::Missing => write!(
                f,
                "{PROGRAM} not found (install it from {HELPER_REPO}, then put it on PATH or set \
                 {ENV} to its path)"
            ),
            Unavailable::Outdated(p) => write!(
                f,
                "{} is too old: it does not report word bases and participles; update {PROGRAM} \
                 (install it from {HELPER_REPO})",
                p.display()
            ),
            Unavailable::Failed(why) => write!(f, "{PROGRAM} failed: {why}"),
        }
    }
}

/// Where the program is: `BIBLE_RS_LANG_VOIKKO`, then `PATH`.
pub fn locate() -> Result<PathBuf, Unavailable> {
    if let Some(v) = std::env::var_os(ENV).filter(|v| !v.is_empty()) {
        if v == "off" {
            return Err(Unavailable::Off);
        }
        let p = PathBuf::from(v);
        return if p.is_file() { Ok(p) } else { Err(Unavailable::Missing) };
    }
    let path = std::env::var_os("PATH").ok_or(Unavailable::Missing)?;
    std::env::split_paths(&path).map(|d| d.join(PROGRAM)).find(|p| p.is_file()).ok_or(Unavailable::Missing)
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Reply {
    Ready {
        version: u32,
        #[serde(default)]
        program: String,
        #[serde(default)]
        program_version: String,
        #[serde(default)]
        analyzer: String,
        #[serde(default)]
        analyzer_version: String,
        #[serde(default)]
        features: Vec<String>,
    },
    Readings {
        id: u64,
        words: Vec<Vec<Reading>>,
    },
    Error {
        #[serde(default)]
        code: String,
        #[serde(default)]
        message: String,
    },
}

/// A running helper.
pub struct Analyzer {
    child: Child,
    /// Lines for the program, written by their own thread ([`writer`]); dropping it closes stdin.
    requests: Option<Sender<String>>,
    lines: Receiver<String>,
    next_id: u64,
    /// How long one batch may take.
    batch_timeout: Duration,
    /// The program and analyzer versions, as recorded in a search module.
    pub version: String,
}

impl Analyzer {
    /// Finds and starts the program.
    pub fn start() -> Result<Self, Unavailable> {
        Self::spawn(&locate()?)
    }

    pub fn spawn(path: &Path) -> Result<Self, Unavailable> {
        let failed = |e: &dyn std::fmt::Display| Unavailable::Failed(e.to_string());
        let mut child = Command::new(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| failed(&e))?;
        let stdout = child.stdout.take().expect("piped");
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let requests = child.stdin.take().map(writer);
        let mut a = Analyzer {
            child,
            requests,
            lines,
            next_id: 1,
            batch_timeout: BATCH_TIMEOUT,
            version: String::new(),
        };
        a.send(r#"{"type":"hello","protocol":"voikko-morph","version":1,"lang":"fi"}"#)
            .map_err(|e| failed(&e))?;
        match a.recv(HANDSHAKE_TIMEOUT).map_err(|e| failed(&e))? {
            Reply::Ready { version: 1, program, program_version, analyzer, analyzer_version, features } => {
                if !FEATURES.iter().all(|f| features.iter().any(|g| g == f)) {
                    return Err(Unavailable::Outdated(path.to_path_buf()));
                }
                a.version = format!("{program} {program_version}, {analyzer} {analyzer_version}");
                Ok(a)
            }
            Reply::Ready { version, .. } => {
                Err(Unavailable::Failed(format!("protocol version {version}, want 1")))
            }
            Reply::Error { code, message } => Err(Unavailable::Failed(format!("{code}: {message}"))),
            Reply::Readings { .. } => Err(Unavailable::Failed("expected ready".into())),
        }
    }

    fn send(&mut self, line: &str) -> Result<()> {
        let requests = self.requests.as_ref().context("closed")?;
        requests.send(line.to_string()).ok().context("the program exited")
    }

    fn recv(&self, timeout: Duration) -> Result<Reply> {
        match self.lines.recv_timeout(timeout) {
            Ok(line) => serde_json::from_str(&line).with_context(|| format!("bad reply: {line}")),
            Err(RecvTimeoutError::Timeout) => bail!("no reply in {} s", timeout.as_secs()),
            Err(RecvTimeoutError::Disconnected) => bail!("the program exited"),
        }
    }

    /// The readings of each word, in order (empty for a word the analyzer does not know). Words
    /// go as written, accents included.
    pub fn analyze(&mut self, words: &[String]) -> Result<Vec<Vec<Reading>>> {
        let mut out = Vec::with_capacity(words.len());
        for batch in words.chunks(MAX_BATCH) {
            let id = self.next_id;
            self.next_id += 1;
            let req = serde_json::json!({ "type": "analyze", "id": id, "words": batch });
            self.send(&req.to_string())?;
            match self.recv(self.batch_timeout)? {
                Reply::Readings { id: got, words } if got == id && words.len() == batch.len() => {
                    out.extend(words)
                }
                Reply::Readings { id: got, words } => {
                    bail!("reply {got} with {} words to request {id} with {}", words.len(), batch.len())
                }
                Reply::Error { code, message } => bail!("{PROGRAM}: {code}: {message}"),
                Reply::Ready { .. } => bail!("{PROGRAM}: unexpected ready"),
            }
        }
        Ok(out)
    }
}

/// Writes each line sent to the program's `stdin` on a thread of its own, so that the caller's
/// timeouts cover the writing too: a program that stops reading blocks this thread, not the
/// caller. Ends with the channel, or when a write fails.
fn writer(mut stdin: ChildStdin) -> Sender<String> {
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        // bible-rs ends on SIGPIPE like other command-line tools (see `crate::run`), and a write
        // to a program that has exited raises it in the writing thread. Blocked here, it stays
        // pending on this thread and goes with it, and the write fails with EPIPE instead.
        #[cfg(unix)]
        // SAFETY: changes only this thread's signal mask.
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGPIPE);
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        }
        for line in rx {
            let written = stdin.write_all(line.as_bytes()).and_then(|()| stdin.write_all(b"\n"));
            if written.and_then(|()| stdin.flush()).is_err() {
                break;
            }
        }
    });
    tx
}

impl Drop for Analyzer {
    fn drop(&mut self) {
        // Closing stdin ends the program; don't wait long for it.
        self.requests.take();
        for _ in 0..20 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const READY_NEW: &str = r#"{"type":"ready","protocol":"voikko-morph","version":1,"lang":"fi","program":"fake","program_version":"9","analyzer":"fake","analyzer_version":"1","features":["wordbases","participle"]}"#;
    const READY_OLD: &str = r#"{"type":"ready","protocol":"voikko-morph","version":1,"lang":"fi","program":"fake","program_version":"0.1.0","analyzer":"fake","analyzer_version":"1"}"#;

    /// A fake helper: answers the handshake with `ready`, then reads each word `w` as base form
    /// `w-base`, and logs each batch's size.
    fn fake(dir: &Path, ready: &str) -> PathBuf {
        let log = dir.join("batches.log");
        let script = format!(
            r#"#!/bin/sh
exec awk '
NR == 1 {{ print "{ready}"; fflush(); next }}
{{
  match($0, /"id":[0-9]+/); id = substr($0, RSTART + 5, RLENGTH - 5)
  w = $0; sub(/.*"words":\[/, "", w); sub(/\].*/, "", w)
  n = (w == "") ? 0 : split(w, parts, ",")
  print n >> "{log}"; fflush("{log}")
  out = ""
  for (i = 1; i <= n; i++) {{
    word = parts[i]; gsub(/"/, "", word)
    out = out (i > 1 ? "," : "") "[{{\"baseform\":\"" word "-base\",\"class\":\"x\"}}]"
  }}
  printf "{{\"type\":\"readings\",\"id\":%s,\"words\":[%s]}}\n", id, out; fflush()
}}'
"#,
            ready = ready.replace('"', "\\\""),
            log = log.display()
        );
        let path = dir.join("fake-helper");
        write_executable(&path, &script);
        path
    }

    /// Writes a script another process can run at once. This process never opens the file for
    /// writing: a test forking on another thread would inherit that descriptor, and running the
    /// script while the fork holds it fails with "Text file busy". Renaming a finished file into
    /// place would not help, as the descriptor follows the file.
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

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bible-rs-voikko-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn analyzes_in_batches_with_the_words_as_written() {
        let dir = temp_dir("batches");
        let mut a = Analyzer::spawn(&fake(&dir, READY_NEW)).unwrap();
        assert_eq!(a.version, "fake 9, fake 1");
        let r = a.analyze(&["sää".to_string(), "Kissa".to_string()]).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0][0].baseform, "sää-base");
        assert_eq!(r[1][0].baseform, "Kissa-base");
        let many: Vec<String> = (0..5000).map(|i| format!("w{i}")).collect();
        let r = a.analyze(&many).unwrap();
        assert_eq!(r.len(), 5000);
        assert_eq!(r[4999][0].baseform, "w4999-base");
        drop(a);
        let log = std::fs::read_to_string(dir.join("batches.log")).unwrap();
        assert_eq!(log.lines().collect::<Vec<_>>(), ["2", "4096", "904"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_helper_that_stops_reading_times_out_instead_of_hanging() {
        let dir = temp_dir("stuck");
        let path = dir.join("stuck-helper");
        // Answers the handshake, then reads nothing more.
        write_executable(&path, &format!("#!/bin/sh\nread line\necho '{READY_NEW}'\nexec sleep 30\n"));
        let mut a = Analyzer::spawn(&path).unwrap();
        a.batch_timeout = Duration::from_millis(300);
        // More than a pipe holds, so that writing the request blocks.
        let words: Vec<String> = (0..MAX_BATCH).map(|i| format!("{i:0>40}")).collect();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(a.analyze(&words).map(|_| ()));
        });
        let result = rx.recv_timeout(Duration::from_secs(5)).expect("analyze returns within the timeout");
        assert!(result.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_or_old_helper_message_says_where_to_get_it() {
        let hint = format!("install it from {HELPER_REPO}");
        for why in [Unavailable::Missing, Unavailable::Outdated(PathBuf::from("/some/helper"))] {
            let message = why.to_string();
            assert!(message.contains(&hint), "{message}");
        }
    }

    #[test]
    fn an_old_helper_is_rejected_as_outdated() {
        let dir = temp_dir("old");
        let path = fake(&dir, READY_OLD);
        assert_eq!(Analyzer::spawn(&path).err(), Some(Unavailable::Outdated(path.clone())));
        assert!(Analyzer::spawn(&dir.join("nothing-here")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

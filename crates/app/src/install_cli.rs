//! `bible-rs install [<id> [--accept-terms]]`: lists the modules the reader can install from
//! CrossWire, or downloads one, shows its terms and installs it once they are accepted.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use bible_core::catalog::{self, Entry};
use bible_core::library::Library;

/// `bible-rs install`.
pub fn install(rest: &[String], data_dir: &Path) -> Result<()> {
    run(rest, data_dir, &catalog::entries(), &mut std::io::stdout())
}

fn run(rest: &[String], data_dir: &Path, entries: &[Entry], out: &mut dyn Write) -> Result<()> {
    let mut lib = Library::open(data_dir, Arc::new(|| {}));
    let Some(id) = rest.iter().find(|a| !a.starts_with('-')) else {
        for e in entries {
            let state = if lib.contains(e.id) { "installed" } else { "not installed" };
            writeln!(out, "{:<6} {:<6} {:<26} {:<14} {}", e.id, e.abbrev, e.name, state, e.license)?;
        }
        writeln!(out, "Install one from CrossWire with: bible-rs install <id>")?;
        return Ok(());
    };
    let entry = entries
        .iter()
        .find(|e| e.id == id)
        .with_context(|| format!("no module {id:?} to install (see bible-rs install)"))?;
    if lib.contains(entry.id) {
        writeln!(out, "{} is already installed as \"{}\"", entry.name, entry.id)?;
        return Ok(());
    }
    writeln!(out, "Downloading {} (about {:.1} MB)…", entry.url, entry.size as f64 / 1e6)?;
    let downloaded = catalog::download(entry)?;
    let terms = downloaded.terms();
    if !rest.iter().any(|a| a == "--accept-terms") {
        writeln!(out, "\nTerms of {} (from the module):\n\n{}\n", entry.name, terms.about)?;
        if !terms.distribution_license.is_empty() {
            writeln!(out, "Distribution licence: {}\n", terms.distribution_license)?;
        }
        writeln!(out, "Nothing was installed. If you accept these terms, run:")?;
        writeln!(out, "  bible-rs install {} --accept-terms", entry.id)?;
        return Ok(());
    }
    let id = downloaded.install(&mut lib)?;
    writeln!(out, "Installed {} as \"{id}\" ({})", entry.name, entry.license)?;
    out.flush()?;
    if entry.language == "fi" {
        match crate::lang_voikko::locate() {
            Ok(_) => {
                if let Err(e) = crate::word_search::index(std::slice::from_ref(&id), data_dir) {
                    writeln!(out, "warning: word-form index not built: {e:#}")?;
                }
            }
            Err(why) => {
                writeln!(out, "Word-form search needs the helper: {why}; then run bible-rs index {id}")?
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::Mutex;

    /// A module zip holding only a synthetic `.conf` (enough for the terms).
    fn conf_zip() -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        z.start_file("mods.d/test.conf", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"[Test]\nDescription=Test\nAbout=A test module.\\par\\par Public domain.\nDistributionLicense=Public Domain\n")
            .unwrap();
        z.finish().unwrap();
        out.into_inner()
    }

    /// Serves `body` for every request; returns the base URL and the request count.
    fn serve(body: Vec<u8>) -> (String, Arc<Mutex<usize>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(0));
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
                *hits2.lock().unwrap() += 1;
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

    fn setup(name: &str) -> (Vec<Entry>, Arc<Mutex<usize>>, std::path::PathBuf) {
        use sha2::Digest;
        let zip = conf_zip();
        let sha = sha2::Sha256::digest(&zip).iter().map(|b| format!("{b:02x}")).collect();
        let (base, hits) = serve(zip);
        let e = Entry {
            id: "test",
            abbrev: "TEST",
            name: "Test Bible",
            url: format!("{base}/Test.zip"),
            sha256: sha,
            ..catalog::entries().remove(0)
        };
        let dir = std::env::temp_dir().join(format!("bible-rs-install-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (vec![e], hits, dir)
    }

    fn output(rest: &[&str], dir: &Path, entries: &[Entry]) -> String {
        let args: Vec<String> = rest.iter().map(|s| s.to_string()).collect();
        let mut out = Vec::new();
        run(&args, dir, entries, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn lists_entries_without_the_network() {
        let (entries, hits, dir) = setup("list");
        let out = output(&[], &dir, &entries);
        assert!(out.contains("test") && out.contains("Test Bible") && out.contains("not installed"), "{out}");
        assert_eq!(*hits.lock().unwrap(), 0);
    }

    #[test]
    fn without_acceptance_prints_the_terms_and_installs_nothing() {
        let (entries, hits, dir) = setup("terms");
        let out = output(&["test"], &dir, &entries);
        assert!(out.contains("A test module.\n\nPublic domain."), "{out}");
        assert!(out.contains("bible-rs install test --accept-terms"), "{out}");
        assert_eq!(*hits.lock().unwrap(), 1);
        assert!(!dir.join("translations").exists());
    }

    #[test]
    fn already_installed_makes_no_request() {
        let (entries, hits, dir) = setup("installed");
        let usfm = "\\id JHN\n\\c 3\n\\p\n\\v 16 For God so loved the world.".as_bytes().to_vec();
        let opts = bible_core::import::ImportOptions { id: Some("test".into()), ..Default::default() };
        let files = std::collections::HashMap::from([("43JHN.usfm".to_string(), usfm)]);
        let imported = bible_core::import::import_files(files, "43JHN.usfm", &opts, &Arc::default()).unwrap();
        Library::open(&dir, Arc::new(|| {})).install(imported).unwrap();
        let out = output(&["test", "--accept-terms"], &dir, &entries);
        assert!(out.contains("already installed"), "{out}");
        assert_eq!(*hits.lock().unwrap(), 0);
        let out = output(&[], &dir, &entries);
        assert!(out.contains("installed") && !out.contains("not installed"), "{out}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

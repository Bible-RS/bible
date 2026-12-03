//! Translations the reader can install from CrossWire themselves: a pinned catalogue of SWORD
//! modules whose import was verified. bible-rs never distributes them. Install runs in steps so a
//! front end can show progress and the module's own terms between them: [`download`] fetches the
//! zip into memory and checks it against the pinned SHA-256, [`Downloaded::terms`] reads the
//! terms from its `.conf`, and only after the reader accepts them [`Downloaded::install`] imports
//! it into the library. The zip is never written to disk.

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};

use crate::import::sword::SwordConf;
use crate::import::{ImportOptions, Imported, import_files};
use crate::library::Library;

/// One installable module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: &'static str,
    pub abbrev: &'static str,
    pub name: &'static str,
    pub language: &'static str,
    pub url: String,
    /// The SHA-256 of the zip whose import was verified, in lowercase hex.
    pub sha256: String,
    /// The zip's size in bytes (about).
    pub size: u64,
    /// The licence summary stored with the installed translation.
    pub license: &'static str,
}

/// The catalogue.
pub fn entries() -> Vec<Entry> {
    vec![Entry {
        id: "kr92",
        abbrev: "KR92",
        name: "Pyhä Raamattu (1992)",
        language: "fi",
        url: "https://crosswire.org/ftpmirror/pub/sword/packages/rawzip/FinPR92.zip".into(),
        sha256: "0fc79a53db6970a6cd28b57bc0f44a9c4de452c99d1f269dde96bf6f12c3350d".into(),
        size: 1_627_000,
        license: "© Kirkon keskusrahasto — personal study use only",
    }]
}

/// The catalogue entry `id`.
pub fn find(id: &str) -> Option<Entry> {
    entries().into_iter().find(|e| e.id == id)
}

/// Upper bound on a downloaded module.
const MAX_BYTES: u64 = 64 << 20;

/// A verified module zip in memory, waiting for the reader to accept its terms.
pub struct Downloaded {
    pub entry: Entry,
    bytes: Vec<u8>,
    conf: SwordConf,
}

/// A module's terms, from its `.conf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Terms {
    /// `About`, with RTF line breaks as `\n` and paragraph breaks as `\n\n`.
    pub about: String,
    pub distribution_license: String,
}

/// The manual route that keeps working when the pin no longer matches.
fn manual_route(entry: &Entry) -> String {
    let file = entry.url.rsplit('/').next().unwrap_or_default();
    format!("bible-rs import {file} --abbrev {} --name \"{}\"", entry.abbrev, entry.name)
}

/// Fetches `entry` into memory and verifies it against the pinned SHA-256.
pub fn download(entry: &Entry) -> Result<Downloaded> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(300)))
        .http_status_as_error(false)
        .user_agent(concat!("bible-rs/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut resp = agent.get(&entry.url).call().with_context(|| format!("downloading {}", entry.url))?;
    let status = resp.status();
    ensure!(status.is_success(), "downloading {}: HTTP {}", entry.url, status.as_u16());
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_vec()
        .with_context(|| format!("downloading {}", entry.url))?;
    let sha = hex(&Sha256::digest(&bytes));
    if sha != entry.sha256 {
        bail!(
            "{} has changed on CrossWire since bible-rs was released (SHA-256 {sha}, expected {}), \
             so it was not installed. Download it yourself and import it with:\n  {}",
            entry.url,
            entry.sha256,
            manual_route(entry)
        );
    }
    let conf = read_conf(&bytes).with_context(|| format!("reading {}", entry.url))?;
    Ok(Downloaded { entry: entry.clone(), bytes, conf })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The module's `mods.d/*.conf` from the zip.
fn read_conf(bytes: &[u8]) -> Result<SwordConf> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).context("not a zip archive")?;
    for i in 0..archive.len() {
        let f = archive.by_index(i)?;
        let name = f.name()?.replace('\\', "/");
        if name.starts_with("mods.d/") && name.ends_with(".conf") {
            let mut text = String::new();
            f.take(1 << 20).read_to_string(&mut text)?;
            return SwordConf::parse(&text);
        }
    }
    bail!("no mods.d/*.conf in the module")
}

impl Downloaded {
    pub fn terms(&self) -> Terms {
        Terms {
            about: rtf_text(self.conf.get("About").unwrap_or_default()),
            distribution_license: self.conf.get("DistributionLicense").unwrap_or_default().trim().to_string(),
        }
    }

    /// Imports the module (the reader has accepted its terms) and returns its id.
    pub fn install(self, lib: &mut Library) -> Result<String> {
        lib.install(self.import()?)
    }

    /// The conversion [`Downloaded::install`] makes, without adding it to a library, so that a
    /// front end can run it off its UI thread. Only for a reader who has accepted the terms.
    pub fn import(self) -> Result<Imported> {
        let about = self.terms().about;
        let file = self.entry.url.rsplit('/').next().unwrap_or("module.zip").to_string();
        let opts = ImportOptions {
            id: Some(self.entry.id.into()),
            abbrev: Some(self.entry.abbrev.into()),
            name: Some(self.entry.name.into()),
            unlock_key: None,
        };
        let files = HashMap::from([(file.clone(), self.bytes)]);
        let mut imported = import_files(files, &file, &opts, &Arc::default())?;
        let meta = &mut imported.translation.meta;
        meta.license = self.entry.license.into();
        meta.copyright = english_part(&about);
        meta.source = self.entry.url.clone();
        Ok(imported)
    }
}

/// Plain text of an RTF-flavoured conf value: `\par` is a line break (two make a paragraph
/// break), `\pard` is dropped and `\uN?` escapes are decoded.
fn rtf_text(s: &str) -> String {
    let s = decode_unicode(&s.replace("\\pard", ""));
    let lines: Vec<String> =
        s.split("\\par").map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let mut out = String::new();
    let mut breaks = 0;
    for line in lines {
        if line.is_empty() {
            breaks += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if breaks > 1 { "\n\n" } else { "\n" });
        }
        out.push_str(&line);
        breaks = 1;
    }
    out
}

/// Decodes RTF `\uN?` escapes (N a signed 16-bit code unit, followed by one fallback character).
fn decode_unicode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("\\u") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let len = after
            .char_indices()
            .take_while(|&(j, c)| c.is_ascii_digit() || (j == 0 && c == '-'))
            .map(|(_, c)| c.len_utf8())
            .sum::<usize>();
        match after[..len].parse::<i32>() {
            Ok(n) if after[..len].chars().any(|c| c.is_ascii_digit()) => {
                let unit = if n < 0 { n + 65536 } else { n } as u32;
                out.push(char::from_u32(unit).unwrap_or('\u{fffd}'));
                let mut tail = after[len..].chars();
                tail.next();
                rest = tail.as_str();
            }
            _ => {
                out.push_str("\\u");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The English part of a bilingual `About`: from its first English paragraph on, or all of it.
fn english_part(about: &str) -> String {
    let paras: Vec<&str> = about.split("\n\n").collect();
    let english = |p: &str| {
        !p.chars().any(|c| "äöåÄÖÅ".contains(c))
            && p.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w.eq_ignore_ascii_case("the"))
    };
    match paras.iter().position(|p| english(p)) {
        Some(i) => paras[i..].join("\n\n"),
        None => about.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::{BookId, VerseRef};
    use crate::import::sword::tests::build_module;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;

    /// A synthetic public-domain module (KJV text) with a bilingual About, zipped.
    fn module_zip() -> Vec<u8> {
        let verses = [
            (VerseRef::new(BookId::GENESIS, 1, 1), "In the beginning God created the heaven and the earth."),
            (
                VerseRef::new(BookId(42), 3, 16),
                "For God so loved the world, that he gave his only begotten Son.",
            ),
        ];
        let files = build_module(
            &verses,
            false,
            None,
            "About=Ein Testmodul.\\par\\par A test module of the King James text.\\par Public domain.\n\
             DistributionLicense=Public Domain\n",
        );
        let mut out = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        let mut names: Vec<_> = files.0.keys().cloned().collect();
        names.sort();
        for n in names {
            z.start_file(n.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(&files.0[&n]).unwrap();
        }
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
                    "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        (base, hits)
    }

    fn entry(url: String, sha256: String) -> Entry {
        Entry { id: "test", abbrev: "TEST", name: "Test Bible", url, sha256, ..entries().remove(0) }
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("bible-rs-catalog-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_changed_module_is_refused_with_the_manual_route() {
        let (base, _) = serve(module_zip());
        let e = entry(format!("{base}/FinPR92.zip"), "0".repeat(64));
        let err = download(&e).err().expect("refused").to_string();
        assert!(err.contains("bible-rs import FinPR92.zip --abbrev TEST --name \"Test Bible\""), "{err}");
    }

    #[test]
    fn terms_come_from_the_conf_with_paragraph_breaks() {
        let zip = module_zip();
        let (base, _) = serve(zip.clone());
        let d = download(&entry(format!("{base}/m.zip"), hex(&Sha256::digest(&zip)))).unwrap();
        assert_eq!(
            d.terms(),
            Terms {
                about: "Ein Testmodul.\n\nA test module of the King James text.\nPublic domain.".into(),
                distribution_license: "Public Domain".into(),
            }
        );
    }

    #[test]
    fn accepted_module_is_installed_with_the_summary_licence_and_source() {
        let zip = module_zip();
        let (base, _) = serve(zip.clone());
        let url = format!("{base}/m.zip");
        let dir = tmp("install");
        let mut lib = Library::open(&dir, Arc::new(|| {}));
        let d = download(&entry(url.clone(), hex(&Sha256::digest(&zip)))).unwrap();
        assert!(!dir.join("translations").exists(), "nothing written before acceptance");
        assert_eq!(d.install(&mut lib).unwrap(), "test");
        let t = Library::open(&dir, Arc::new(|| {})).load("test").unwrap();
        assert_eq!(t.meta.abbrev, "TEST");
        assert_eq!(t.meta.license, entries()[0].license);
        assert_eq!(t.meta.source, url);
        assert_eq!(t.meta.copyright, "A test module of the King James text.\nPublic domain.");
        assert!(t.verse_count() >= 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rtf_escapes_are_decoded() {
        assert_eq!(rtf_text("P\\u228?iv\\u-28?x\\par\\pard y"), "Päiv\u{ffe4}x\ny");
        assert_eq!(rtf_text("a \\par\\par\\par b"), "a\n\nb");
    }
}

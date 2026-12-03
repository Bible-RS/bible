//! `cargo run -p xtask -- build-data`
//!
//! Downloads the public-domain USFM sources pinned below from eBible.org (into `.sources/`),
//! verifies their SHA-256, converts them with the same USFM importer users get, and writes
//! `data/translations/<id>.bbl`. Set `XTASK_ACCEPT_UPDATED_SOURCES=1` to accept a newer upstream
//! file (its new hash is printed so the pin can be updated). The SWORD modules in `sword.rs` come
//! from CrossWire instead and are pinned the same way, as are the sources of the data packs in
//! `packs.rs` (ids `xrefs` and `strongs`, written to `data/packs/`).

mod packs;
mod similar_eval;
mod sword;

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use bible_core::model::{Origin, TranslationBuilder, TranslationMeta};
use bible_core::usfm;
use bible_core::{Translation, format};
use sha2::{Digest, Sha256};

struct Source {
    id: &'static str,
    abbrev: &'static str,
    name: &'static str,
    ebible_id: &'static str,
    sha256: &'static str,
    license: &'static str,
    copyright: &'static str,
}

const SOURCES: &[Source] = &[
    Source {
        id: "kjv",
        abbrev: "KJV",
        name: "King James Version",
        ebible_id: "eng-kjv2006",
        sha256: "77bbe9c78f4f588b1465e49ddad986293a09e7f4b140abe7248232c8c5ae2a5b",
        license: "Public Domain (outside the United Kingdom)",
        copyright: "King James Version (1769 standardized text). Public domain outside the United Kingdom, where \
                    the Crown's letters patent apply.",
    },
    Source {
        id: "web",
        abbrev: "WEB",
        name: "World English Bible",
        ebible_id: "engwebp",
        sha256: "6b47e6553ce0bd71902fe4b4ba71a5d7d862928e2ce47936acdda345bc6c5dd0",
        license: "Public Domain",
        copyright: "The World English Bible is in the public domain. \u{201c}World English Bible\u{201d} is a \
                    trademark of eBible.org.",
    },
    Source {
        id: "asv",
        abbrev: "ASV",
        name: "American Standard Version",
        ebible_id: "eng-asv",
        sha256: "161ac2da2b0668cd7c6d3a2bffbf13aeb5c58b9a0ba3bfab0f576b232cb4adc8",
        license: "Public Domain",
        copyright: "American Standard Version (1901). Public domain.",
    },
    Source {
        id: "bsb",
        abbrev: "BSB",
        name: "Berean Standard Bible",
        ebible_id: "engbsb",
        sha256: "872c04668a29fe674c0013b6ebcbbcc81bc30dd0d9ae9f6e85bc53489749b37d",
        license: "Public Domain (dedicated April 30, 2023)",
        copyright: "The Holy Bible, Berean Standard Bible, BSB is produced in cooperation with Bible Hub, \
                    Discovery Bible, OpenBible.com, and the Berean Bible Translation Committee. This text of \
                    God's Word has been dedicated to the public domain.",
    },
    Source {
        id: "ylt",
        abbrev: "YLT",
        name: "Young's Literal Translation",
        ebible_id: "engylt",
        sha256: "987b38d903546e16af66caa69cab40c5abc1959db9ea64168531a497abc59d5c",
        license: "Public Domain",
        copyright: "Young's Literal Translation (Robert Young, 1898). Public domain.",
    },
    Source {
        id: "dby",
        abbrev: "DBY",
        name: "Darby Translation",
        ebible_id: "engDBY",
        sha256: "ebb1952e7ee657e6e45065178257009185ba89230de3c59d88e740ac60fd1a70",
        license: "Public Domain",
        copyright: "The Holy Scriptures, a New Translation from the Original Languages by J. N. Darby (1890). \
                    Public domain.",
    },
    Source {
        id: "wbs",
        abbrev: "WBS",
        name: "Webster Bible",
        ebible_id: "engwebster",
        sha256: "16748b10c224e0ec0acdf183b76741ba618e3b8f1c3a15f1a6464c04331a6b78",
        license: "Public Domain",
        copyright: "The Holy Bible, Containing the Old and New Testaments, in the Common Version, with \
                    Amendments of the Language by Noah Webster, LL.D. (1833). Public domain.",
    },
];

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    match args.first().map(String::as_str) {
        Some("build-data") => build_data(&root, &args[1..]),
        Some("similar-eval") => similar_eval::run(&root, &args[1..]),
        Some("missing") => {
            // Lists verses present in the first translation but absent from the others.
            let load = |id: &str| -> Result<bible_core::Translation> {
                format::decode(&std::fs::read(root.join(format!("data/translations/{id}.bbl")))?)
            };
            let base = load(&args[1])?;
            for other in &args[2..] {
                let t = load(other)?;
                let mut missing = Vec::new();
                for c in bible_core::ChapterIdx::all() {
                    for v in base.verses_in(c) {
                        if t.find(v.reference()).is_none() {
                            missing.push(v.reference().to_string());
                        }
                    }
                }
                println!("{other}: {} missing: {}", missing.len(), missing.join(", "));
            }
            Ok(())
        }
        Some("dump") => {
            let t = format::decode(&std::fs::read(root.join(format!("data/translations/{}.bbl", args[1])))?)?;
            let r = bible_core::reference::parse(&args[2]).context("bad reference")?;
            let c = r.chapter_idx();
            println!("{} — {:?}", c.display(), t.meta.books[c.book().index()]);
            for v in t.verses_in(c) {
                let marks: Vec<String> = v
                    .marks
                    .iter()
                    .map(|m| {
                        format!(
                            "{:?}{}@{}{}",
                            m.kind,
                            m.level,
                            m.offset,
                            if m.kind.has_text() {
                                format!("“{}”", t.mark_text(m))
                            } else {
                                String::new()
                            }
                        )
                    })
                    .collect();
                let spans: Vec<String> =
                    v.spans.iter().map(|s| format!("{:?}[{}..{}]", s.style, s.start, s.end)).collect();
                println!("{:>3} {}\n      marks {:?} spans {:?}", v.number, v.text, marks, spans);
            }
            Ok(())
        }
        Some("verse-table") => {
            let t = format::decode(&std::fs::read(root.join("data/translations/kjv.bbl"))?)?;
            let counts: Vec<String> =
                bible_core::ChapterIdx::all().map(|c| t.last_verse(c).to_string()).collect();
            for line in counts.chunks(30) {
                println!("    {},", line.join(", "));
            }
            Ok(())
        }
        Some("import") => {
            // Imports a file and compares it verse by verse with a bundled translation.
            let started = std::time::Instant::now();
            let imp = bible_core::import::import_path(Path::new(&args[1]), &Default::default())?;
            let t = imp.translation;
            println!(
                "{} — {} ({}) — {} verses in {:?}; {} warnings",
                imp.format.name(),
                t.meta.name,
                t.meta.abbrev,
                t.verse_count(),
                started.elapsed(),
                imp.warnings.len()
            );
            if let Some(base) = args.get(2) {
                let b = format::decode(&std::fs::read(root.join(format!("data/translations/{base}.bbl")))?)?;
                let (mut same, mut diff, mut missing) = (0, 0, 0);
                for c in bible_core::ChapterIdx::all() {
                    for v in b.verses_in(c) {
                        match t.find(v.reference()) {
                            Some(o) if o.plain_text() == v.plain_text() => same += 1,
                            Some(o) => {
                                if diff < 5 {
                                    println!(
                                        "  {}\n    {}\n    {}",
                                        v.reference(),
                                        v.plain_text(),
                                        o.plain_text()
                                    );
                                }
                                diff += 1
                            }
                            None => missing += 1,
                        }
                    }
                }
                println!("vs {base}: {same} identical, {diff} different, {missing} missing");
            }
            for r in ["ps 23:1", "jn 3:16", "gen 1:1", "rev 22:21"] {
                let r = bible_core::reference::parse(r).unwrap();
                if let Some(v) = t.find(r.verse_ref()) {
                    let marks: Vec<String> =
                        v.marks.iter().map(|m| format!("{:?}{}", m.kind, m.level)).collect();
                    let spans: Vec<String> = v.spans.iter().map(|s| format!("{:?}", s.style)).collect();
                    println!("{}: {} {marks:?} {spans:?}", r.display(), v.text);
                }
            }
            Ok(())
        }
        Some("fetch") => {
            for s in selected(&args[1..]) {
                fetch(&root, s)?;
            }
            for s in sword::selected(&args[1..]) {
                sword::fetch(&root, s)?;
            }
            for p in packs::selected(&args[1..]) {
                packs::fetch(&root, p)?;
            }
            Ok(())
        }
        _ => {
            eprintln!(
                "usage: cargo run -p xtask -- build-data [ids…] | fetch [ids…]\n\
                 | similar-eval [--display <id>] [--fuse <label,…>] <tsv|orig|bundled>…\n\
                 ids: translations (kjv web bsb asv ylt dby wbs kr38), data packs (xrefs strongs)"
            );
            std::process::exit(2)
        }
    }
}

fn selected(ids: &[String]) -> Vec<&'static Source> {
    SOURCES.iter().filter(|s| ids.is_empty() || ids.iter().any(|i| i == s.id)).collect()
}

fn fetch(root: &Path, s: &Source) -> Result<PathBuf> {
    let url = format!("https://ebible.org/Scriptures/{}_usfm.zip", s.ebible_id);
    download(root, &format!("{}_usfm.zip", s.ebible_id), &url, s.sha256, s.ebible_id)
}

/// `.sources/<file_name>`, downloaded from `url` unless already there, and checked against its pin.
fn download(root: &Path, file_name: &str, url: &str, sha256: &str, what: &str) -> Result<PathBuf> {
    let dir = root.join(".sources");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(file_name);
    if !file.exists() {
        eprintln!("downloading {url}");
        let status = Command::new("curl").args(["-fsSL", "-o"]).arg(&file).arg(url).status()?;
        if !status.success() {
            bail!("download failed: {url}");
        }
    }
    let digest = hex(&Sha256::digest(std::fs::read(&file)?));
    if digest != sha256 {
        if std::env::var_os("XTASK_ACCEPT_UPDATED_SOURCES").is_some() {
            eprintln!("warning: {what} changed upstream; new sha256 = {digest}");
        } else {
            bail!(
                "{} sha256 mismatch: expected {sha256}, got {digest}. The upstream file changed; review it, \
                 then update the pin (or set XTASK_ACCEPT_UPDATED_SOURCES=1).",
                file.display()
            );
        }
    }
    Ok(file)
}

fn build_data(root: &Path, ids: &[String]) -> Result<()> {
    let out_dir = root.join("data/translations");
    std::fs::create_dir_all(&out_dir)?;
    for s in selected(ids) {
        let zip_path = fetch(root, s)?;
        let digest = hex(&Sha256::digest(std::fs::read(&zip_path)?));
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&zip_path)?)?;
        let mut names: Vec<String> =
            archive.file_names().flatten().filter(|n| n.ends_with(".usfm")).map(|n| n.into_owned()).collect();
        names.sort();
        let meta = TranslationMeta {
            id: s.id.into(),
            abbrev: s.abbrev.into(),
            name: s.name.into(),
            language: "en".into(),
            license: s.license.into(),
            copyright: s.copyright.into(),
            source: format!(
                "https://ebible.org/Scriptures/{}_usfm.zip (sha256 {digest}); details: https://ebible.org/{}/",
                s.ebible_id, s.ebible_id
            ),
            origin: Origin::Bundled,
            ..Default::default()
        };
        let mut b = TranslationBuilder::new(meta);
        for name in &names {
            let mut f = archive.by_name(name)?;
            let mut text = String::new();
            std::io::Read::read_to_string(&mut f, &mut text).with_context(|| name.clone())?;
            usfm::UsfmParser::new(&mut b).parse(&text)?;
        }
        let warnings = std::mem::take(&mut b.warnings);
        write_translation(&out_dir, &b.finish(), &warnings)?;
    }
    for s in sword::selected(ids) {
        let (t, warnings) = sword::build(root, s)?;
        write_translation(&out_dir, &t, &warnings)?;
    }
    for p in packs::selected(ids) {
        packs::build(root, p)?;
    }
    Ok(())
}

fn write_translation(out_dir: &Path, t: &Translation, warnings: &[String]) -> Result<()> {
    let bytes = format::encode(t, 19)?;
    std::fs::write(out_dir.join(format!("{}.bbl", t.meta.id)), &bytes)?;
    println!(
        "{:<4} {:>6} verses  {:>5.2} MB text → {:>5.2} MB  ({} warnings){}",
        t.meta.abbrev,
        t.verse_count(),
        t.total_text_bytes() as f64 / 1e6,
        bytes.len() as f64 / 1e6,
        warnings.len(),
        if t.meta.red_letters { "  red letters" } else { "" }
    );
    for w in warnings.iter().take(5) {
        println!("      {w}");
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

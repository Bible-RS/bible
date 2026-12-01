//! Meaning search: the reader describes a verse in their own words, a small model
//! (Claude Haiku through the local `claude` command) answers with search words and verse
//! references, and the app shows the referenced verses that exist in the translation ("suggested")
//! followed by the word-form search run with the model's words ("found").
//!
//! Only the reader's query and the name and language of the translation being read leave the
//! machine, never verse text. The call runs with no tools, no MCP servers, no settings, CLAUDE.md,
//! skills or hooks (`--safe-mode`), no saved session, and in a fresh empty folder; the variables
//! of a surrounding Claude Code session are not passed on.
//! Claude Code itself still adds its environment block (the temporary folder, platform, shell, OS
//! version, date) and the signed-in account's email address; no option turns those off without
//! also turning off subscription sign-in (`--bare` accepts only an API key).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use bible_core::books::FIRST_NT_BOOK;
use bible_core::model::TranslationMeta;
use bible_core::reference;
use bible_core::search::{Query, Scope};
use bible_core::{Translation, VerseRef};
use serde::Deserialize;

use crate::word_search::{self, Module};

pub const PROGRAM: &str = "claude";
/// A path to the program, or `off`.
pub const ENV: &str = "BIBLE_RS_CLAUDE";
/// Most references taken from a reply.
pub const MAX_REFS: usize = 10;
/// Most verses the search with the model's words adds.
pub const MAX_FOUND: usize = 100;
pub const TIMEOUT: Duration = Duration::from_secs(30);
const HELP_TIMEOUT: Duration = Duration::from_secs(10);

/// The options that keep the call isolated; a `claude` whose help lacks any of them is not used.
const ISOLATION: [&str; 8] = [
    "--tools",
    "--strict-mcp-config",
    "--setting-sources",
    "--safe-mode",
    "--no-session-persistence",
    "--disable-slash-commands",
    "--system-prompt",
    "--output-format",
];

/// The instructions for the model while the reader reads `meta`'s translation: it names the
/// translation and its language and asks for search words in that language, whatever language the
/// reader writes in. With `base_forms` (the translation has a word-form module,
/// [`word_search::load`]) the words come in their dictionary form; otherwise spelled as the
/// translation's text has them, since the exact search does not inflect.
pub fn system_prompt(meta: &TranslationMeta, base_forms: bool) -> String {
    let title = match (meta.name.trim(), meta.abbrev.trim()) {
        ("", "") => meta.id.clone(),
        (name, "") => name.to_string(),
        ("", abbrev) => abbrev.to_string(),
        (name, abbrev) => format!("{name} ({abbrev})"),
    };
    let language = match meta.language.trim() {
        "" => String::new(),
        tag => format!(", language \"{tag}\""),
    };
    let form = if base_forms {
        "each in its dictionary form (lemma)"
    } else {
        "spelled exactly as this translation's own text has them, including old spellings and \
         wording, since the search matches words exactly and does not inflect them"
    };
    format!(
        "You help people find Bible verses by meaning. The user is reading the Bible translation \
         {title}{language}, and describes, in their own words, a verse or thought they half \
         remember. The user may write the description in any language; the terms are always in \
         the translation's language. Reply with only one JSON object, no prose and no code fence: \
         {{\"terms\": [...], \"refs\": [...]}}. \"terms\": 2 to 5 words in the translation's \
         language that the verse likely contains, {form}. \"refs\": at most 10 verse references, \
         the most likely first, with English book names and King James chapter and verse \
         numbering, for example \"John 3:16\", \"1 Corinthians 13:4\", or a short range such as \
         \"Romans 8:38-39\". Give fewer references rather than unlikely ones."
    )
}

/// The arguments after the program name, with the `system` prompt; the query goes on stdin.
pub fn args(system: &str) -> Vec<&str> {
    vec![
        "-p",
        "--model",
        "haiku",
        "--output-format",
        "json",
        "--tools",
        "",
        "--strict-mcp-config",
        "--setting-sources",
        "",
        "--safe-mode",
        "--no-session-persistence",
        "--disable-slash-commands",
        "--system-prompt",
        system,
    ]
}

/// What the model answered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    /// Search words in the translation's language: base forms when it has a word-form module,
    /// else as its text has them.
    pub terms: Vec<String>,
    /// Verse references in English book names and KJV numbering, best first.
    pub refs: Vec<String>,
}

/// Where a verse in the merged list came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Named by the model.
    Suggested,
    /// Found by the search with the model's words.
    Found,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Suggested => "suggested",
            Source::Found => "found",
        }
    }
}

/// The model's answer from `claude -p --output-format json` output.
pub fn parse_reply(stdout: &str) -> Result<Reply> {
    let out: CliOutput = serde_json::from_str(stdout.trim()).context("not the JSON output of claude")?;
    if out.is_error {
        bail!("claude: {}", out.result.trim());
    }
    // The object, even when the model wrapped it in a code fence or a sentence.
    let text = &out.result;
    let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) else {
        bail!("no JSON object in the reply: {}", text.trim());
    };
    let v: serde_json::Value =
        serde_json::from_str(text.get(start..=end).unwrap_or_default()).context("bad JSON in the reply")?;
    let obj = v.as_object().context("the reply is not an object")?;
    let list = |key: &str| -> Result<Vec<String>> {
        match obj.get(key) {
            None | Some(serde_json::Value::Null) => Ok(Vec::new()),
            Some(serde_json::Value::Array(a)) => Ok(a
                .iter()
                .filter_map(|x| x.as_str())
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()),
            Some(_) => bail!("\"{key}\" is not a list"),
        }
    };
    let mut refs = list("refs")?;
    refs.truncate(MAX_REFS);
    Ok(Reply { terms: list("terms")?, refs })
}

/// The verses of `refs` that exist in `t`, as verse indices in order, each once. A reference
/// that does not parse, names no verse, or points past the translation's verses is dropped; a
/// number inside a combined verse resolves to that verse. A range gives at most five verses.
pub fn resolve_refs(t: &Translation, refs: &[String]) -> Vec<u32> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for r in refs.iter().filter_map(|r| reference::parse(r)) {
        let Some(first) = r.verse else { continue };
        let last = r.verse_end.filter(|&e| e > first).unwrap_or(first).min(first.saturating_add(4));
        for n in first..=last {
            if let Some(v) = t.find(VerseRef::new(r.book, r.chapter, n))
                && seen.insert(v.index)
            {
                out.push(v.index);
            }
        }
    }
    out
}

/// The suggested verses first, then the found ones not already listed.
pub fn merge(suggested: &[u32], found: &[u32]) -> Vec<(u32, Source)> {
    let mut seen = HashSet::new();
    let tagged =
        suggested.iter().map(|&v| (v, Source::Suggested)).chain(found.iter().map(|&v| (v, Source::Found)));
    tagged.filter(|(v, _)| seen.insert(*v)).collect()
}

/// Where the program is: `BIBLE_RS_CLAUDE`, then `PATH`; and that it supports the isolation
/// options. `Err` says why the mode is not available.
pub fn available() -> Result<PathBuf, String> {
    let path = locate()?;
    let help = run(&path, &["--help"], "", HELP_TIMEOUT).map_err(|e| format!("{PROGRAM} --help: {e}"))?;
    match ISOLATION.iter().find(|f| !help.contains(*f)) {
        Some(f) => Err(format!("{} does not support {f}; update Claude Code", path.display())),
        None => Ok(path),
    }
}

fn locate() -> Result<PathBuf, String> {
    if let Some(v) = std::env::var_os(ENV).filter(|v| !v.is_empty()) {
        if v == "off" {
            return Err(format!("{PROGRAM} is turned off ({ENV}=off)"));
        }
        let p = PathBuf::from(v);
        return if p.is_file() { Ok(p) } else { Err(format!("{} not found ({ENV})", p.display())) };
    }
    let missing = || format!("{PROGRAM} not found (install Claude Code, or set {ENV} to its path)");
    let path = std::env::var_os("PATH").ok_or_else(missing)?;
    std::env::split_paths(&path).map(|d| d.join(PROGRAM)).find(|p| p.is_file()).ok_or_else(missing)
}

/// Asks the model about `query` with the `system` prompt.
pub fn ask(program: &Path, system: &str, query: &str) -> Result<Reply> {
    parse_reply(&run(program, &args(system), query, TIMEOUT)?)
}

/// Runs `program` in a fresh empty folder with `input` on stdin, without the variables of a
/// surrounding Claude Code session; its stdout, or why it failed.
fn run(program: &Path, args: &[&str], input: &str, timeout: Duration) -> Result<String> {
    let dir = std::env::temp_dir().join(format!(
        "bible-rs-meaning-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
    ));
    std::fs::create_dir(&dir).with_context(|| dir.display().to_string())?;
    let out = run_in(&dir, program, args, input, timeout);
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn run_in(dir: &Path, program: &Path, args: &[&str], input: &str, timeout: Duration) -> Result<String> {
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, _) in std::env::vars_os() {
        let k = k.to_string_lossy();
        if k.starts_with("CLAUDE") && k != "CLAUDE_CONFIG_DIR" {
            cmd.env_remove(&*k);
        }
    }
    let mut child = cmd.spawn().with_context(|| format!("starting {}", program.display()))?;
    let mut stdin = child.stdin.take().expect("piped");
    let input = input.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let read = |mut r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = r.read_to_string(&mut s);
            s
        })
    };
    let stdout = read(Box::new(child.stdout.take().expect("piped")));
    let stderr = read(Box::new(child.stderr.take().expect("piped")));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!("no answer in {} s", timeout.as_secs());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = writer.join();
    let out = stdout.join().unwrap_or_default();
    let err = stderr.join().unwrap_or_default();
    // With --output-format json a failure still prints its JSON (is_error); keep it for the reason.
    if !status.success() && !out.trim_start().starts_with('{') {
        bail!("{} exited with {status}: {}", program.display(), err.trim().lines().last().unwrap_or(""));
    }
    Ok(out)
}

/// A meaning search's verses: the suggested first, then the found.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub items: Vec<(u32, Source)>,
    pub terms: Vec<String>,
    /// The words to mark in found verses' plain text.
    pub ranges: HashMap<u32, Vec<Range<usize>>>,
    /// Why the search with the model's words was weaker than it could be.
    pub note: Option<String>,
}

/// The verse indices of `t` that `scope` covers, as the searches take them.
fn scope_verses(t: &Translation, scope: Scope) -> Range<u32> {
    let first_nt = t.book_verse_range(FIRST_NT_BOOK).start;
    match scope {
        Scope::All => 0..t.verse_count() as u32,
        Scope::OldTestament => 0..first_nt,
        Scope::NewTestament => first_nt..t.verse_count() as u32,
        Scope::Book(b) => t.book_verse_range(b),
    }
}

/// The reply's verses in `t`: its references that exist, then a search with its words, by word
/// form with the translation's search `module` ([`word_search::load`]) when it is ready, else
/// exact (each word alone, most words first).
pub fn find(t: &Translation, reply: &Reply, scope: Scope, module: &Module) -> Outcome {
    let in_scope = scope_verses(t, scope);
    let suggested: Vec<u32> =
        resolve_refs(t, &reply.refs).into_iter().filter(|v| in_scope.contains(v)).collect();
    let mut ranges = HashMap::new();
    let mut note = None;
    let terms: Vec<String> = reply.terms.iter().filter(|w| !w.contains('"')).cloned().collect();
    let found: Vec<u32> = if terms.is_empty() {
        Vec::new()
    } else if let Module::Ready(m) = module {
        let (q, why) = word_search::analyzed_query(&format!("{} ", terms.join(" ")));
        note = why.map(|w| format!("base forms from the search module only: {w}"));
        let mut verses = m.search(t, &q, scope).verses;
        verses.truncate(MAX_FOUND);
        let matcher = m.matcher(&q);
        for &v in &verses {
            ranges.insert(v, matcher.match_ranges(t, v));
        }
        verses
    } else {
        let mut hits: HashMap<u32, usize> = HashMap::new();
        for w in &terms {
            for v in bible_core::search::run(t, w, scope, false).verses {
                *hits.entry(v).or_default() += 1;
            }
        }
        let mut verses: Vec<u32> = hits.keys().copied().collect();
        verses.sort_by_key(|v| (std::cmp::Reverse(hits[v]), *v));
        verses.truncate(MAX_FOUND);
        let q = Query::parse(&terms.join(" "), false);
        for &v in &verses {
            let text = t.verse_view(v).map(|v| v.plain_text()).unwrap_or_default();
            ranges.insert(v, q.match_ranges(&text));
        }
        verses
    };
    Outcome { items: merge(&suggested, &found), terms, ranges, note }
}

/// `bible-rs meaning [-t <id>] "<query>"`: asks the model and prints the merged list.
pub fn cli(rest: &[String], data_dir: &Path) -> Result<()> {
    let flag = |n: &str| rest.iter().position(|a| a == n).and_then(|i| rest.get(i + 1)).cloned();
    let id = flag("-t").or_else(|| flag("--translation")).unwrap_or_else(|| "kjv".into());
    let mut words = Vec::new();
    let mut skip = false;
    for a in rest {
        if std::mem::take(&mut skip) {
            continue;
        }
        if a == "-t" || a == "--translation" {
            skip = true;
            continue;
        }
        words.push(a.as_str());
    }
    let query = words.join(" ");
    if query.trim().is_empty() {
        bail!("usage: bible-rs meaning [-t <translation>] \"<what the verse is about>\"");
    }
    let lib = bible_core::library::Library::open(data_dir, std::sync::Arc::new(|| {}));
    if !lib.contains(&id) {
        bail!("no translation {id:?} (see bible-rs list)");
    }
    let t = lib.load(&id)?;
    let program = available().map_err(|e| anyhow::anyhow!(e))?;
    let module = word_search::load(data_dir, &t);
    let system = system_prompt(&t.meta, matches!(module, Module::Ready(_)));
    let started = Instant::now();
    let reply = ask(&program, &system, &query)?;
    let asked = started.elapsed();
    let out = find(&t, &reply, Scope::All, &module);
    if let Some(n) = &out.note {
        eprintln!("note: {n}");
    }
    println!(
        "{} verses ({}; model {:.1} s): terms {}; refs {}",
        out.items.len(),
        t.meta.abbrev,
        asked.as_secs_f64(),
        reply.terms.join(", "),
        reply.refs.join(", ")
    );
    for &(vi, source) in out.items.iter().take(30) {
        let v = t.verse_view(vi).expect("in range");
        let at = format!("{} {}:{}", t.meta.ref_name(v.chapter.book()), v.chapter.chapter(), v.number);
        println!("{:<10} {at:<22} {}", source.label(), v.plain_text());
    }
    Ok(())
}

#[derive(Deserialize)]
struct CliOutput {
    #[serde(default)]
    result: String,
    #[serde(default)]
    is_error: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use bible_core::books::BookId;
    use bible_core::model::{TranslationBuilder, TranslationMeta};

    fn cli(result: &str) -> String {
        serde_json::json!({ "type": "result", "is_error": false, "result": result }).to_string()
    }

    fn strings(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    // Public-domain text: the Finnish Bible of 1933/38. John 3 has 16 and 17 as one verse here
    // (made up for the test) to stand for a translation that combines verses.
    fn kr38() -> Translation {
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "kr38".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(42));
        b.begin_chapter(3);
        b.begin_verse(16, 17);
        b.text("Sillä niin on Jumala maailmaa rakastanut, että hän antoi ainokaisen Poikansa, ettei yksikään, joka häneen uskoo, hukkuisi, vaan hänellä olisi iankaikkinen elämä.");
        b.begin_book(BookId(45));
        b.begin_chapter(13);
        b.begin_verse(4, 4);
        b.text("Rakkaus on pitkämielinen, rakkaus on lempeä;");
        b.begin_verse(5, 5);
        b.text(
            "se ei käyttäydy sopimattomasti, ei etsi omaansa, ei katkeroidu, ei muistele kärsimäänsä pahaa;",
        );
        b.finish()
    }

    fn index_of(t: &Translation, book: u8, chapter: u8, verse: u8) -> u32 {
        t.find(bible_core::VerseRef::new(BookId(book), chapter, verse)).unwrap().index
    }

    fn meta(id: &str, abbrev: &str, name: &str, language: &str) -> TranslationMeta {
        TranslationMeta {
            id: id.into(),
            abbrev: abbrev.into(),
            name: name.into(),
            language: language.into(),
            ..TranslationMeta::default()
        }
    }

    fn kjv_meta() -> TranslationMeta {
        meta("kjv", "KJV", "King James Version", "en")
    }

    fn kr38_meta() -> TranslationMeta {
        meta("kr38", "KR38", "Raamattu 1933/1938", "fi")
    }

    /// The as-written wording, which the base-form prompt does not have.
    const AS_WRITTEN: &str = "spelled exactly as this translation's own text has them";
    /// The sentence every prompt has: the description may be in any language.
    const ANY_LANGUAGE: &str = "The user may write the description in any language; the terms are always in the translation's language.";

    fn luther_meta() -> TranslationMeta {
        meta("luther1912", "Luther1912", "Lutherbibel 1912", "de")
    }

    #[test]
    fn the_prompt_for_an_english_translation_names_it_and_asks_for_its_words() {
        let system = system_prompt(&kjv_meta(), false);
        assert!(system.contains("King James Version (KJV)"), "{system}");
        assert!(system.contains("\"en\""), "{system}");
        // Exact search does not inflect: words as the text has them.
        assert!(system.contains(AS_WRITTEN), "{system}");
        assert!(!system.contains("dictionary form"), "{system}");
        assert!(!system.contains("Finnish") && !system.contains("1933/38"), "{system}");
        // The prompt goes to the program as its system prompt.
        assert!(args(&system).contains(&system.as_str()));
    }

    #[test]
    fn a_german_translation_without_a_module_gets_its_own_words_and_no_english_example() {
        let system = system_prompt(&luther_meta(), false);
        assert!(system.contains("Lutherbibel 1912 (Luther1912)"), "{system}");
        assert!(system.contains("\"de\""), "{system}");
        assert!(system.contains(AS_WRITTEN), "{system}");
        assert!(system.contains("old spellings and wording"), "{system}");
        assert!(system.contains("does not inflect them"), "{system}");
        // No fixed English example words, which would be wrong for any other language.
        assert!(!system.contains("loved") && !system.contains("\"world\""), "{system}");
        assert!(!system.contains("dictionary form"), "{system}");
    }

    #[test]
    fn a_translation_with_a_word_form_module_is_asked_for_dictionary_forms() {
        let system = system_prompt(&kr38_meta(), true);
        assert!(system.contains("Raamattu 1933/1938 (KR38)"), "{system}");
        assert!(system.contains("\"fi\""), "{system}");
        assert!(system.contains("dictionary form") && system.contains("lemma"), "{system}");
        // No grammar of one language.
        assert!(!system.contains("nominative") && !system.contains("infinitive"), "{system}");
        assert!(!system.contains(AS_WRITTEN), "{system}");
    }

    #[test]
    fn a_translation_without_a_word_form_module_is_asked_for_words_as_written() {
        let system = system_prompt(&kr38_meta(), false);
        assert!(system.contains("Raamattu 1933/1938 (KR38)"), "{system}");
        assert!(system.contains(AS_WRITTEN), "{system}");
        assert!(!system.contains("dictionary form"), "{system}");
    }

    #[test]
    fn every_prompt_takes_a_description_in_any_language_and_asks_english_kjv_references() {
        for (m, base_forms) in
            [(kjv_meta(), false), (luther_meta(), false), (kr38_meta(), true), (kr38_meta(), false)]
        {
            let system = system_prompt(&m, base_forms);
            assert!(system.contains(ANY_LANGUAGE), "{system}");
            assert!(
                system.contains("English book names and King James chapter and verse numbering"),
                "{system}"
            );
            assert!(system.contains("Give fewer references rather than unlikely ones."), "{system}");
            assert!(!system.contains("contains in it"), "{system}");
        }
    }

    #[test]
    fn a_good_reply_gives_terms_and_refs() {
        let r = parse_reply(&cli(
            r#"{"terms":["rakastaa","maailma"],"refs":["John 3:16","1 Corinthians 13:4"]}"#,
        ))
        .unwrap();
        assert_eq!(r.terms, strings(&["rakastaa", "maailma"]));
        assert_eq!(r.refs, strings(&["John 3:16", "1 Corinthians 13:4"]));
    }

    #[test]
    fn a_reply_in_a_code_fence_or_with_prose_still_parses() {
        let r = parse_reply(&cli(
            "Here you go:\n```json\n{\"terms\":[\"rakkaus\"],\"refs\":[\"1 Cor 13:4\"]}\n```",
        ))
        .unwrap();
        assert_eq!((r.terms, r.refs), (strings(&["rakkaus"]), strings(&["1 Cor 13:4"])));
    }

    #[test]
    fn missing_fields_are_empty_and_junk_items_are_dropped() {
        let r = parse_reply(&cli(r#"{"refs":["John 3:16", 7, "", null]}"#)).unwrap();
        assert_eq!((r.terms, r.refs), (vec![], strings(&["John 3:16"])));
    }

    #[test]
    fn refs_are_capped_at_ten() {
        let refs: Vec<String> = (1..=15).map(|v| format!("\"Psalms 119:{v}\"")).collect();
        let r = parse_reply(&cli(&format!(r#"{{"terms":[],"refs":[{}]}}"#, refs.join(",")))).unwrap();
        assert_eq!(r.refs.len(), MAX_REFS);
    }

    #[test]
    fn junk_is_an_error() {
        assert!(parse_reply("").is_err());
        assert!(parse_reply("not json").is_err());
        assert!(parse_reply(&cli("I cannot help with that.")).is_err());
        assert!(parse_reply(&cli(r#"{"terms": "rakastaa"}"#)).is_err());
        let failed = serde_json::json!({ "is_error": true, "result": "Not logged in" }).to_string();
        assert!(parse_reply(&failed).unwrap_err().to_string().contains("Not logged in"));
    }

    #[test]
    fn refs_that_do_not_exist_in_the_translation_are_dropped() {
        let t = kr38();
        let refs = strings(&[
            "John 3:16",
            "Genesis 1:1",  // no Genesis in this translation
            "John 3:99",    // past the chapter
            "John 3",       // no verse
            "Hezekiah 4:2", // no such book... or a typo-tolerant match that has no verse here
            "not a reference",
            "1 Corinthians 13:4-5",
        ]);
        let john = index_of(&t, 42, 3, 16);
        let (c4, c5) = (index_of(&t, 45, 13, 4), index_of(&t, 45, 13, 5));
        assert_eq!(resolve_refs(&t, &refs), vec![john, c4, c5]);
    }

    #[test]
    fn a_number_inside_a_combined_verse_resolves_to_it_once() {
        let t = kr38();
        let john = index_of(&t, 42, 3, 16);
        assert_eq!(resolve_refs(&t, &strings(&["John 3:17", "John 3:16"])), vec![john]);
    }

    #[test]
    fn suggested_verses_outside_the_scope_are_dropped() {
        let mut b =
            TranslationBuilder::new(TranslationMeta { id: "kr38".into(), ..TranslationMeta::default() });
        b.begin_book(BookId(0));
        b.begin_chapter(1);
        b.begin_verse(1, 1);
        b.text("Alussa loi Jumala taivaan ja maan.");
        b.begin_book(BookId(42));
        b.begin_chapter(3);
        b.begin_verse(16, 16);
        b.text("Sillä niin on Jumala maailmaa rakastanut.");
        let t = b.finish();
        let reply = Reply { terms: vec![], refs: strings(&["Genesis 1:1", "John 3:16"]) };
        let (gen1, john) = (index_of(&t, 0, 1, 1), index_of(&t, 42, 3, 16));
        let verses = |scope| -> Vec<u32> {
            find(&t, &reply, scope, &Module::None).items.iter().map(|&(v, _)| v).collect()
        };
        assert_eq!(verses(Scope::All), [gen1, john]);
        assert_eq!(verses(Scope::NewTestament), [john]);
        assert_eq!(verses(Scope::OldTestament), [gen1]);
        assert_eq!(verses(Scope::Book(BookId(42))), [john]);
    }

    #[test]
    fn merge_puts_suggested_first_and_lists_each_verse_once() {
        let m = merge(&[5, 2, 5], &[1, 2, 3, 1]);
        assert_eq!(
            m,
            vec![(5, Source::Suggested), (2, Source::Suggested), (1, Source::Found), (3, Source::Found),]
        );
    }
}

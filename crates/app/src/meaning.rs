//! Meaning search: the reader describes a verse in their own words, a model
//! answers with search words and verse references, and the app shows the referenced verses that
//! exist in the translation ("suggested") followed by the word-form search run with the model's
//! words ("found").
//!
//! The call goes straight to the provider over HTTPS with the reader's API key: the Anthropic
//! Messages API, or any OpenAI-compatible `chat/completions` endpoint (OpenAI, OpenRouter, a local
//! Ollama or LM Studio). The request holds the system prompt, which names the translation being
//! read and its language and asks for search words in that language, and the reader's query,
//! nothing else; no verse text, notes or highlights leave the machine.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use bible_core::books::FIRST_NT_BOOK;
use bible_core::model::TranslationMeta;
use bible_core::reference;
use bible_core::search::{Query, Scope};
use bible_core::{Translation, VerseRef};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::word_search::{self, Module};

/// Most references taken from a reply.
pub const MAX_REFS: usize = 10;
/// Most verses the search with the model's words adds.
pub const MAX_FOUND: usize = 100;
pub const TIMEOUT: Duration = Duration::from_secs(30);

pub const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
pub const ANTHROPIC_MODEL: &str = "claude-haiku-5-5";
pub const OPENAI_URL: &str = "https://api.openai.com/v1";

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

/// Who answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    #[default]
    Anthropic,
    /// Any `chat/completions` endpoint.
    OpenAi,
}

impl Provider {
    /// Where its key is kept in the [`bible_core::secrets::SecretStore`].
    pub fn secret(self) -> &'static str {
        match self {
            Provider::Anthropic => "meaning.anthropic",
            Provider::OpenAi => "meaning.openai",
        }
    }

    /// The variable the `bible-rs meaning` command reads a key from when none is stored.
    pub fn env(self) -> &'static str {
        match self {
            Provider::Anthropic => "ANTHROPIC_API_KEY",
            Provider::OpenAi => "OPENAI_API_KEY",
        }
    }
}

/// Settings › Reading › Meaning search: the provider and its model and address (keys are kept
/// apart, in the secret store).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiSettings {
    pub provider: Provider,
    pub anthropic_model: String,
    pub openai_model: String,
    pub openai_base_url: String,
}

impl Default for ApiSettings {
    fn default() -> Self {
        Self {
            provider: Provider::Anthropic,
            anthropic_model: ANTHROPIC_MODEL.into(),
            openai_model: String::new(),
            openai_base_url: OPENAI_URL.into(),
        }
    }
}

/// Where the address an OpenAI-compatible key was saved for is kept, beside the key.
pub const OPENAI_KEY_ADDRESS: &str = "meaning.openai.address";

impl ApiSettings {
    /// The chosen provider's saved key, read with `get` from the secret store. An
    /// OpenAI-compatible key only goes to the address it was saved for ([`OPENAI_KEY_ADDRESS`]):
    /// an OpenAI key must not reach a local server or another provider when the address changes.
    pub fn saved_key(&self, get: impl Fn(&'static str) -> Option<String>) -> Option<String> {
        let key = get(self.provider.secret())?;
        match self.provider {
            Provider::Anthropic => Some(key),
            Provider::OpenAi => {
                let base = |url: &str| url.trim().trim_end_matches('/').to_string();
                (base(&get(OPENAI_KEY_ADDRESS)?) == base(&self.openai_base_url)).then_some(key)
            }
        }
    }

    /// The chosen provider with `key`, or `None` while it lacks what it needs: Anthropic a key,
    /// an OpenAI-compatible endpoint an address and a model (a local server needs no key).
    pub fn endpoint(&self, key: Option<String>) -> Option<Endpoint> {
        let key = key.map(|k| k.trim().to_string()).unwrap_or_default();
        match self.provider {
            Provider::Anthropic => {
                let model = self.anthropic_model.trim();
                let model = if model.is_empty() { ANTHROPIC_MODEL } else { model };
                (!key.is_empty()).then(|| Endpoint {
                    provider: Provider::Anthropic,
                    url: ANTHROPIC_URL.into(),
                    model: model.into(),
                    key,
                })
            }
            Provider::OpenAi => {
                let (base, model) = (self.openai_base_url.trim(), self.openai_model.trim());
                (!base.is_empty() && !model.is_empty()).then(|| Endpoint {
                    provider: Provider::OpenAi,
                    url: format!("{}/chat/completions", base.trim_end_matches('/')),
                    model: model.into(),
                    key,
                })
            }
        }
    }
}

/// A configured provider: where to send the query, with which model and key. (No `Debug`: it
/// holds the key.)
#[derive(Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub provider: Provider,
    /// The full request URL.
    pub url: String,
    pub model: String,
    /// Empty for a local server that needs none.
    pub key: String,
}

impl Endpoint {
    /// The host the query goes to, for "Your query is sent to …".
    pub fn host(&self) -> &str {
        host(&self.url)
    }

    /// Who answers, for the sidebar: "Claude", or the model's name.
    pub fn name(&self) -> &str {
        match self.provider {
            Provider::Anthropic => "Claude",
            Provider::OpenAi => &self.model,
        }
    }
}

/// The host (and port) of `url`.
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// One HTTP request: its URL, headers and JSON body.
pub struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Value,
}

/// The request that asks `e` about `query`: the `system` prompt and the query, nothing else.
pub fn request(e: &Endpoint, system: &str, query: &str) -> Request {
    let mut headers = vec![("content-type", "application/json".to_string())];
    let body = match e.provider {
        Provider::Anthropic => {
            headers.push(("x-api-key", e.key.clone()));
            headers.push(("anthropic-version", ANTHROPIC_VERSION.into()));
            json!({
                "model": e.model,
                "max_tokens": 1024,
                "system": system,
                "messages": [{"role": "user", "content": query}],
                "output_config": {"effort": "low"},
            })
        }
        Provider::OpenAi => {
            if !e.key.is_empty() {
                headers.push(("authorization", format!("Bearer {}", e.key)));
            }
            json!({
                "model": e.model,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": query},
                ],
            })
        }
    };
    Request { url: e.url.clone(), headers, body }
}

/// The model's text from a response with HTTP `status` and `body`, or why there is none.
pub fn reply_text(provider: Provider, status: u16, body: &str) -> Result<String> {
    let v: Option<Value> = serde_json::from_str(body).ok();
    if !(200..300).contains(&status) {
        // Both providers put the reason in `error.message`.
        let message = v.as_ref().and_then(|v| v.pointer("/error/message")?.as_str().map(str::to_string));
        let message = message.unwrap_or_else(|| body.trim().chars().take(200).collect());
        bail!("HTTP {status}: {message}");
    }
    let v = v.context("the reply is not JSON")?;
    match provider {
        Provider::Anthropic => {
            match v["stop_reason"].as_str() {
                Some("refusal") => bail!("the model declined to answer"),
                Some("max_tokens") => bail!("the reply was cut off (max_tokens)"),
                _ => {}
            }
            let blocks = v["content"].as_array().context("no content in the reply")?;
            Ok(blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect())
        }
        Provider::OpenAi => v
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .map(str::to_string)
            .context("no choices[0].message.content in the reply"),
    }
}

/// Asks the model about `query` with the `system` prompt (blocking, at most [`TIMEOUT`]). A
/// redirect is not followed but an error, so that the key never goes to another address.
pub fn ask(e: &Endpoint, system: &str, query: &str) -> Result<Reply> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(concat!("bible-rs/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let r = request(e, system, query);
    let mut req = agent.post(&r.url);
    for (k, v) in &r.headers {
        req = req.header(*k, v);
    }
    let mut resp = req.send(r.body.to_string()).map_err(|err| match err {
        ureq::Error::Timeout(_) => anyhow::anyhow!("no answer in {} s", TIMEOUT.as_secs()),
        err => anyhow::anyhow!("{}: {err}", e.host()),
    })?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().context("reading the reply")?;
    parse_reply(&reply_text(e.provider, status, &body)?)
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

/// The model's answer from its reply text.
pub fn parse_reply(text: &str) -> Result<Reply> {
    // The object, even when the model wrapped it in a code fence or a sentence.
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

/// `bible-rs meaning [-t <id>] [--provider anthropic|openai] [--model <m>] [--base-url <url>]
/// "<query>"`: asks the model and prints the merged list. The key is the stored one (an
/// OpenAI-compatible one only for the address it was saved for), else `ANTHROPIC_API_KEY` or
/// `OPENAI_API_KEY`, which comes first with `--base-url`.
pub fn cli(rest: &[String], data_dir: &Path) -> Result<()> {
    const VALUED: [&str; 5] = ["-t", "--translation", "--provider", "--model", "--base-url"];
    const USAGE: &str = "usage: bible-rs meaning [-t <translation>] [--provider anthropic|openai] \
                         [--model <model>] [--base-url <url>] \"<what the verse is about>\"";
    let mut words = Vec::new();
    let mut skip = false;
    for a in rest {
        if std::mem::take(&mut skip) {
            continue;
        }
        if VALUED.contains(&a.as_str()) {
            skip = true;
            continue;
        }
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            option if option.starts_with('-') => bail!("unknown option {option:?}\n{USAGE}"),
            word => words.push(word),
        }
    }
    let flag = |n: &str| rest.iter().position(|a| a == n).and_then(|i| rest.get(i + 1)).cloned();
    let id = flag("-t").or_else(|| flag("--translation")).unwrap_or_else(|| "kjv".into());
    let provider = match flag("--provider").as_deref() {
        None | Some("anthropic") => Provider::Anthropic,
        Some("openai") => Provider::OpenAi,
        Some(p) => bail!("unknown provider {p:?} (anthropic or openai)"),
    };
    let mut api = ApiSettings { provider, ..ApiSettings::default() };
    if let Some(m) = flag("--model") {
        api.anthropic_model = m.clone();
        api.openai_model = m;
    }
    if let Some(u) = flag("--base-url") {
        api.openai_base_url = u;
    }
    let query = words.join(" ");
    if query.trim().is_empty() {
        bail!(USAGE);
    }
    let lib = bible_core::library::Library::open(data_dir, std::sync::Arc::new(|| {}));
    if !lib.contains(&id) {
        bail!("no translation {id:?} (see bible-rs list)");
    }
    let t = lib.load(&id)?;
    let saved = api.saved_key(|name| lib.secrets().get(name));
    let env = std::env::var(api.provider.env()).ok();
    let key = cli_key(flag("--base-url").is_some(), saved, env);
    let Some(endpoint) = api.endpoint(key) else {
        bail!(match api.provider {
            Provider::Anthropic =>
                format!("no API key (set one in Settings or {})", Provider::Anthropic.env()),
            Provider::OpenAi => "an OpenAI-compatible endpoint needs --model".to_string(),
        });
    };
    let module = word_search::load(data_dir, &t);
    let system = system_prompt(&t.meta, matches!(module, Module::Ready(_)));
    let started = Instant::now();
    let reply = ask(&endpoint, &system, &query)?;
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

/// The key the command sends: the saved one, else the variable's; the variable's first for an
/// address given with `--base-url`.
fn cli_key(custom_address: bool, saved: Option<String>, env: Option<String>) -> Option<String> {
    let key = if custom_address { env.or(saved) } else { saved.or(env) };
    key.filter(|k| !k.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bible_core::books::BookId;
    use bible_core::model::{TranslationBuilder, TranslationMeta};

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

    const QUERY: &str = "rakkaus joka ei etsi omaansa";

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

    fn anthropic() -> Endpoint {
        ApiSettings::default().endpoint(Some("sk-ant-test".into())).unwrap()
    }

    fn openai(base: &str, key: &str) -> Endpoint {
        let api = ApiSettings {
            provider: Provider::OpenAi,
            openai_model: "llama3.2".into(),
            openai_base_url: base.into(),
            ..ApiSettings::default()
        };
        api.endpoint(Some(key.into())).unwrap()
    }

    fn header<'a>(r: &'a Request, name: &str) -> Option<&'a str> {
        r.headers.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
    }

    /// Every string in a JSON value.
    fn strings_in(v: &Value) -> Vec<String> {
        match v {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a.iter().flat_map(strings_in).collect(),
            Value::Object(o) => o.values().flat_map(strings_in).collect(),
            _ => vec![],
        }
    }

    #[test]
    fn the_anthropic_request_holds_only_the_system_prompt_and_the_query() {
        let system = system_prompt(&kjv_meta(), false);
        let r = request(&anthropic(), &system, QUERY);
        assert_eq!(r.url, "https://api.anthropic.com/v1/messages");
        assert_eq!(header(&r, "x-api-key"), Some("sk-ant-test"));
        assert_eq!(header(&r, "anthropic-version"), Some("2026-10-21"));
        assert_eq!(header(&r, "content-type"), Some("application/json"));
        assert_eq!(header(&r, "authorization"), None);
        assert_eq!(
            r.body,
            json!({
                "model": "claude-haiku-5-5",
                "max_tokens": 1024,
                "system": system,
                "messages": [{"role": "user", "content": QUERY}],
                "output_config": {"effort": "low"},
            })
        );
        // No verse text: the only free text is the prompt and the query.
        let mut texts = strings_in(&r.body);
        texts.retain(|s| s.len() > 20);
        assert_eq!(texts.len(), 2, "{texts:?}");
    }

    #[test]
    fn the_openai_request_holds_only_the_system_prompt_and_the_query() {
        let system = system_prompt(&kr38_meta(), true);
        let r = request(&openai("https://openrouter.ai/api/v1/", "sk-or"), &system, QUERY);
        assert_eq!(r.url, "https://openrouter.ai/api/v1/chat/completions");
        assert_eq!(header(&r, "authorization"), Some("Bearer sk-or"));
        assert_eq!(header(&r, "content-type"), Some("application/json"));
        assert_eq!(header(&r, "x-api-key"), None);
        assert_eq!(
            r.body,
            json!({
                "model": "llama3.2",
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": QUERY},
                ],
            })
        );
    }

    /// The as-written wording, which the base-form prompt does not have.
    const AS_WRITTEN: &str = "spelled exactly as this translation's own text has them";
    /// The sentence every prompt has: the description may be in any language.
    const ANY_LANGUAGE: &str = "The user may write the description in any language; the terms are always in the translation's language.";

    fn luther_meta() -> TranslationMeta {
        meta("luther1912", "Luther1912", "Lutherbibel 1912", "de")
    }

    #[test]
    fn the_request_for_an_english_translation_names_it_and_asks_for_its_words() {
        let r = request(&anthropic(), &system_prompt(&kjv_meta(), false), QUERY);
        let system = r.body["system"].as_str().unwrap();
        assert!(system.contains("King James Version (KJV)"), "{system}");
        assert!(system.contains("\"en\""), "{system}");
        // Exact search does not inflect: words as the text has them.
        assert!(system.contains(AS_WRITTEN), "{system}");
        assert!(!system.contains("dictionary form"), "{system}");
        // Nothing Finnish in the request.
        for s in strings_in(&r.body).iter().filter(|s| s.as_str() != QUERY) {
            assert!(!s.contains("Finnish") && !s.contains("1933/38"), "{s}");
        }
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
    fn a_local_server_gets_no_authorization_header() {
        let r = request(&openai("http://localhost:11434/v1", ""), "system", QUERY);
        assert_eq!(r.url, "http://localhost:11434/v1/chat/completions");
        assert_eq!(header(&r, "authorization"), None);
    }

    #[test]
    fn a_provider_without_what_it_needs_is_not_configured() {
        assert!(ApiSettings::default().endpoint(None).is_none());
        assert!(ApiSettings::default().endpoint(Some("  ".into())).is_none());
        let no_model = ApiSettings { provider: Provider::OpenAi, ..ApiSettings::default() };
        assert!(no_model.endpoint(Some("k".into())).is_none());
        assert_eq!(openai("http://localhost:11434/v1", "").host(), "localhost:11434");
        assert_eq!(anthropic().host(), "api.anthropic.com");
    }

    #[test]
    fn the_anthropic_text_joins_text_blocks_and_skips_thinking() {
        let body = json!({
            "type": "message",
            "stop_reason": "end_turn",
            "content": [
                {"type": "thinking", "thinking": "hmm {\"x\": 1}"},
                {"type": "text", "text": "{\"terms\": [\"rakkaus\"],"},
                {"type": "text", "text": " \"refs\": [\"1 Corinthians 13:5\"]}"},
            ],
        });
        let text = reply_text(Provider::Anthropic, 200, &body.to_string()).unwrap();
        assert_eq!(text, "{\"terms\": [\"rakkaus\"], \"refs\": [\"1 Corinthians 13:5\"]}");
    }

    #[test]
    fn an_anthropic_refusal_or_cut_off_reply_is_an_error() {
        for (reason, says) in [("refusal", "declined"), ("max_tokens", "cut off")] {
            let body = json!({"stop_reason": reason, "content": [{"type": "text", "text": "{}"}]});
            let e = reply_text(Provider::Anthropic, 200, &body.to_string()).unwrap_err().to_string();
            assert!(e.contains(says), "{reason}: {e}");
        }
    }

    #[test]
    fn an_error_body_gives_its_message() {
        let anthropic = json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}});
        let e = reply_text(Provider::Anthropic, 401, &anthropic.to_string()).unwrap_err().to_string();
        assert!(e.contains("invalid x-api-key") && e.contains("401"), "{e}");
        let openai =
            json!({"error": {"message": "model 'llama9' not found", "type": "invalid_request_error"}});
        let e = reply_text(Provider::OpenAi, 404, &openai.to_string()).unwrap_err().to_string();
        assert!(e.contains("model 'llama9' not found"), "{e}");
        let e = reply_text(Provider::OpenAi, 502, "<html>Bad Gateway</html>").unwrap_err().to_string();
        assert!(e.contains("502") && e.contains("Bad Gateway"), "{e}");
    }

    #[test]
    fn the_openai_text_is_the_first_choice() {
        let body = json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": "{\"terms\": []}"}}]});
        assert_eq!(reply_text(Provider::OpenAi, 200, &body.to_string()).unwrap(), "{\"terms\": []}");
        assert!(reply_text(Provider::OpenAi, 200, r#"{"choices": []}"#).is_err());
    }

    #[test]
    fn a_good_reply_gives_terms_and_refs() {
        let r = parse_reply(r#"{"terms":["rakastaa","maailma"],"refs":["John 3:16","1 Corinthians 13:4"]}"#)
            .unwrap();
        assert_eq!(r.terms, strings(&["rakastaa", "maailma"]));
        assert_eq!(r.refs, strings(&["John 3:16", "1 Corinthians 13:4"]));
    }

    #[test]
    fn a_reply_in_a_code_fence_or_with_prose_still_parses() {
        let r =
            parse_reply("Here you go:\n```json\n{\"terms\":[\"rakkaus\"],\"refs\":[\"1 Cor 13:4\"]}\n```")
                .unwrap();
        assert_eq!((r.terms, r.refs), (strings(&["rakkaus"]), strings(&["1 Cor 13:4"])));
    }

    #[test]
    fn missing_fields_are_empty_and_junk_items_are_dropped() {
        let r = parse_reply(r#"{"refs":["John 3:16", 7, "", null]}"#).unwrap();
        assert_eq!((r.terms, r.refs), (vec![], strings(&["John 3:16"])));
    }

    #[test]
    fn refs_are_capped_at_ten() {
        let refs: Vec<String> = (1..=15).map(|v| format!("\"Psalms 119:{v}\"")).collect();
        let r = parse_reply(&format!(r#"{{"terms":[],"refs":[{}]}}"#, refs.join(","))).unwrap();
        assert_eq!(r.refs.len(), MAX_REFS);
    }

    #[test]
    fn junk_is_an_error() {
        assert!(parse_reply("").is_err());
        assert!(parse_reply("not json").is_err());
        assert!(parse_reply("I cannot help with that.").is_err());
        assert!(parse_reply(r#"{"terms": "rakastaa"}"#).is_err());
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

    /// A fake model server on this machine: answers each request with `response` and passes on
    /// the request it got (request line, headers and body). Its address is `http://127.0.0.1:<port>`.
    fn fake_server(response: String) -> (String, std::sync::mpsc::Receiver<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let complete = |buf: &[u8]| {
                    let text = String::from_utf8_lossy(buf);
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { return false };
                    let length = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse().ok()
                        })
                        .unwrap_or(0usize);
                    body.len() >= length
                };
                while !complete(&buf) {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let _ = stream.write_all(response.as_bytes());
                if tx.send(String::from_utf8_lossy(&buf).into_owned()).is_err() {
                    return;
                }
            }
        });
        (base, rx)
    }

    #[test]
    fn a_redirect_is_an_error_and_the_key_does_not_follow_it() {
        let (elsewhere, followed) = fake_server("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}".into());
        let redirect =
            format!("HTTP/1.1 302 Found\r\nlocation: {elsewhere}/v1/messages\r\ncontent-length: 0\r\n\r\n");
        let (base, asked) = fake_server(redirect);
        let anthropic = Endpoint { url: format!("{base}/v1/messages"), ..anthropic() };
        let openai = openai(&format!("{base}/v1"), "sk-openai-test");
        for e in [anthropic, openai] {
            let err = ask(&e, "system", QUERY).expect_err("a redirect is an error");
            assert!(err.to_string().contains("302"), "{err:#}");
            assert!(asked.recv_timeout(Duration::from_secs(5)).is_ok(), "the first server was asked");
            assert!(
                followed.recv_timeout(Duration::from_millis(300)).is_err(),
                "the redirect was followed to another server"
            );
        }
    }

    #[test]
    fn the_command_line_sends_no_help_request_or_unknown_option_to_the_model() {
        let (base, asked) = fake_server("HTTP/1.1 500 Oops\r\ncontent-length: 0\r\n\r\n".into());
        let data = std::env::temp_dir().join(format!("bible-rs-meaning-cli-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        let args = |last: &[&str]| {
            let mut a = strings(&["--provider", "openai", "--model", "m", "--base-url"]);
            a.push(format!("{base}/v1"));
            a.extend(strings(last));
            a
        };
        for help in ["--help", "-h"] {
            cli(&args(&[help]), &data).expect("help is not an error");
        }
        for unknown in [&["-x", "love"][..], &["love", "--exact"]] {
            let err = cli(&args(unknown), &data).expect_err("an unknown option is an error");
            assert!(err.to_string().contains("unknown option"), "{err:#}");
        }
        assert!(asked.recv_timeout(Duration::from_millis(300)).is_err(), "something was sent to the model");
        let _ = std::fs::remove_dir_all(&data);
    }

    fn openai_settings(base: &str) -> ApiSettings {
        ApiSettings {
            provider: Provider::OpenAi,
            openai_model: "llama3.2".into(),
            openai_base_url: base.into(),
            ..ApiSettings::default()
        }
    }

    #[test]
    fn a_saved_openai_compatible_key_goes_only_to_the_address_it_was_saved_for() {
        let store = |address: Option<&'static str>| {
            move |name: &'static str| match name {
                "meaning.openai" => Some("sk-saved-test".to_string()),
                OPENAI_KEY_ADDRESS => address.map(str::to_string),
                _ => None,
            }
        };
        let saved_for_openai = store(Some("https://api.openai.com/v1"));
        let ollama = openai_settings("http://localhost:11434/v1");
        assert_eq!(ollama.saved_key(saved_for_openai), None);
        let e = ollama.endpoint(ollama.saved_key(saved_for_openai)).unwrap();
        assert_eq!(header(&request(&e, "system", QUERY), "authorization"), None);
        assert_eq!(
            openai_settings(" https://api.openai.com/v1/ ").saved_key(saved_for_openai).as_deref(),
            Some("sk-saved-test")
        );
        // A key saved without its address goes nowhere.
        assert_eq!(openai_settings("https://api.openai.com/v1").saved_key(store(None)), None);
        // Anthropic has one address.
        let anthropic = ApiSettings::default();
        assert_eq!(anthropic.saved_key(|_| Some("sk-ant-test".into())).as_deref(), Some("sk-ant-test"));
    }

    #[test]
    fn the_command_line_prefers_the_variable_for_an_address_it_names() {
        let (saved, env) = (Some("saved".to_string()), Some("env".to_string()));
        assert_eq!(cli_key(true, saved.clone(), env.clone()).as_deref(), Some("env"));
        assert_eq!(cli_key(false, saved.clone(), env.clone()).as_deref(), Some("saved"));
        assert_eq!(cli_key(true, saved, None).as_deref(), Some("saved"));
        assert_eq!(cli_key(false, None, Some(" ".into())), None);
    }

    /// The file store keeps keys in the data folder; elsewhere they would be the system's.
    #[cfg(not(any(target_os = "macos", windows)))]
    #[test]
    fn the_command_line_sends_a_saved_key_only_to_its_address() {
        let ok = r#"{"choices":[{"message":{"content":"{\"terms\":[],\"refs\":[]}"}}]}"#;
        let (base, asked) =
            fake_server(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{ok}", ok.len()));
        let data = std::env::temp_dir().join(format!("bible-rs-meaning-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let lib = bible_core::library::Library::open(&data, std::sync::Arc::new(|| {}));
        lib.set_api_key("meaning.openai", "sk-saved-test").unwrap();
        lib.set_api_key(OPENAI_KEY_ADDRESS, "https://api.openai.com/v1").unwrap();
        let mut args = strings(&["--provider", "openai", "--model", "m", "--base-url"]);
        args.push(format!("{base}/v1"));
        args.push("love".into());
        cli(&args, &data).unwrap();
        let sent = asked.recv_timeout(Duration::from_secs(5)).expect("asked");
        assert!(!sent.contains("sk-saved-test"), "the key saved for api.openai.com went to {base}");
        lib.set_api_key(OPENAI_KEY_ADDRESS, &format!("{base}/v1")).unwrap();
        cli(&args, &data).unwrap();
        let sent = asked.recv_timeout(Duration::from_secs(5)).expect("asked");
        assert!(
            sent.contains("sk-saved-test") || std::env::var("OPENAI_API_KEY").is_ok(),
            "its own address gets the key"
        );
        let _ = std::fs::remove_dir_all(&data);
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

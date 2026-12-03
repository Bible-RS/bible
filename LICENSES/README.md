# Licences and provenance

bible-rs's own code is MIT-licensed (see `../LICENSE`). Everything else that ships inside the
binary is listed here with where it came from and why it may be redistributed, along with the
object specs, which are CC BY 4.0.

## Bundled Bible translations — all public domain

All are converted by `cargo run -p xtask -- build-data`. The download URL and SHA-256 of every
source archive are pinned (`xtask/src/main.rs` for eBible.org, `xtask/src/sword.rs` for CrossWire)
and recorded in each translation's metadata (shown in Settings → Translations). The seven English
translations come from eBible.org's USFM editions: footnotes, cross-references, Strong's numbers
and introductions are dropped; the verse text itself is unchanged. KR38 comes from a CrossWire
SWORD module (see below). The desktop and iOS apps carry all eight; the web reader leaves KR38 out.

| Id | Translation | Source | Status | Notes |
|---|---|---|---|---|
| `kjv` | King James Version (1769 Oxford standard text) | eBible.org `eng-kjv2006` | Public domain | Outside the UK. In the United Kingdom the KJV is under perpetual Crown letters patent (printing/importing printed copies needs permission from the Queen's/King's Printers: Cambridge UP, Oxford UP, Collins). eBible.org: "This royal decree has no effect outside of the UK, where this work is firmly in the Public Domain." |
| `web` | World English Bible (2020 stable text, 66 books) | eBible.org `engwebp` | Public domain | Dedicated to the public domain by its translators. "World English Bible" is a trademark of eBible.org; the name may only be used for unmodified text. bible-rs does not alter the words (it only omits footnotes), so the name is kept. |
| `bsb` | Berean Standard Bible | eBible.org `engbsb` | Public domain | Dedicated to the public domain by BSB Publishing / the Berean Bible Translation Committee on April 30, 2023 ("This text of God's Word has been dedicated to the public domain"). |
| `asv` | American Standard Version (1901) | eBible.org `eng-asv` | Public domain | Published 1901; copyright long expired. |
| `ylt` | Young's Literal Translation (1898) | eBible.org `engylt` | Public domain | Robert Young; published 1862/1898. |
| `dby` | Darby Translation (1890) | eBible.org `engDBY` | Public domain | J. N. Darby; published 1867/1890. |
| `wbs` | Webster Bible (1833) | eBible.org `engwebster` | Public domain | Noah Webster's revision of the KJV. |
| `kr38` | Pyhä Raamattu (1933/38), Finnish | CrossWire `FinPR` | Public domain | The Finnish translation authorized by the Evangelical Lutheran Church of Finland in 1933 (OT) and 1938 (NT). |

eBible.org's catalogue (`translations.csv`) and each archive's `copr.htm` state "Public Domain" for
every eBible.org source above; copies of those statements are reproduced in [`bibles.md`](bibles.md).

### KR38 (CrossWire FinPR)

* Source: <https://crosswire.org/ftpmirror/pub/sword/packages/rawzip/FinPR.zip>, SHA-256
  `a568258b7c809c1ad1c5dc7b3bdb7141d99c643919c77762488e0c83c0009314`.
* The module's `.conf` declares `DistributionLicense=Public Domain`. Its English description,
  stored as the translation's copyright line: "Finnish Bible authorized by Evangelical Lutheran
  Church of Finland in 1933 (OT) and 1938 (NT). In public domain."
* Converted with the same SWORD importer users get: `{chapter:verse}` references in the text are
  left out, and verses are placed on the app's KJV grid (the module is NRSV-numbered, with Psalm 13
  numbered the German way).

### Considered and not bundled

* **Bible in Basic English** — eBible.org lists it as public domain, but its status outside the
  United States is disputed (Cambridge University Press published the 1965 edition), so it is
  left out.
* **Translations with Apocrypha/Deuterocanon or non-KJV versification** (Douay–Rheims, Brenton
  Septuagint, …) — public domain, but they don't fit the 66-book KJV verse grid used for parallel
  and compare views. Users can import them; deuterocanonical books are skipped.
* **NLT, NASB, LSB, ESV, NIV, NKJV and any other copyrighted translation** — never bundled: no
  text, no derived index, no test fixtures. They can be imported from a file the user owns or
  fetched with the user's own API key (see the README).
* **KR92** (Pyhä Raamattu, 1992) — copyrighted; see below.

## KR92: never bundled

The Finnish 1992 translation is © Kirkon keskusrahasto (the Church Central Fund). The terms in
CrossWire's `FinPR92` module let a reader fetch the text for personal use and forbid copying and
redistributing it; permission to distribute was granted to CrossWire only. So neither the text nor
anything derived from it (word index, embeddings, similar-verse lists, test fixtures, release
files) is in this repository or in any build.

The user can fetch it: Settings → Translations → Install from CrossWire, or
`bible-rs install kr92`. Either downloads
<https://crosswire.org/ftpmirror/pub/sword/packages/rawzip/FinPR92.zip> from CrossWire into memory,
checks it against the SHA-256 pinned in `crates/core/src/catalog.rs`, shows the module's own terms
and imports it into the user's data folder only after they accept them. `bible-rs similar export`
refuses KR92.

## SWORD verse counts (German versification)

The SWORD importer ([`versification.rs`](../crates/core/src/import/sword/versification.rs)) needs
the number of verses in each chapter of a module's versification. The German counts
(`GERMAN_VERSES`: the chapters that differ from the KJV) are counted from Luther 1912, which is
in the public domain: the file `deu-luther1912.osis.xml` of
[open-bibles](https://github.com/seven1m/open-bibles), with Num 25, 1 Chr 12 and Ps 13 checked
against a [1922 Berlin printing of the 1912 text](https://archive.org/details/diebibeloderdie00luth).
Ps 13 has the printing's six verses; Num 25:19 and 1 Chr 12:41 follow the verse division of the
Westminster Leningrad Codex (public domain,
[morphhb](https://github.com/openscriptures/morphhb)). All counts are cross-checked against
`include/canon_german.h` in CrossWire's SWORD library (GPL-2.0); the KJV and NRSV counts match its
`canon.h` and `canon_nrsv.h`. Verse counts are facts about how the printed editions number their
text. No SWORD code or data file is included, and the mapping from German to KJV numbering
(`GERMAN_MOVES`) is bible-rs's own: `canon_german.h` carries none.

## Fonts — SIL Open Font License 1.1

| Font | Use | Source | Licence |
|---|---|---|---|
| Literata (variable, roman + italic) | Scripture text | github.com/google/fonts `ofl/literata` | [OFL-Literata.txt](../crates/app/assets/fonts/OFL-Literata.txt) |
| Inter (variable) | Interface | github.com/google/fonts `ofl/inter` | [OFL-Inter.txt](../crates/app/assets/fonts/OFL-Inter.txt) |
| Inter Medium, Inter SemiBold (static instances of the variable Inter, made with `fonttools varLib.instancer`, wght 500/600, opsz 14) | Interface, verse numbers | derived from the above | [OFL-Inter.txt](../crates/app/assets/fonts/OFL-Inter.txt) |

egui's default fonts (Ubuntu-Light, Hack, Noto Emoji, emoji-icon-font; OFL/Apache/MIT) remain as
fallbacks for symbols.

## Object specs and model images: CC BY 4.0

The object specs in `objects/` (`ark.json`, `cubits.json`, their schemas and docs) and the images
rendered from their 3D models (`site/static/ark-of-the-covenant/ark.jpg` and `og.jpg`; the app
carries `ark.jpg` and the specs) are licensed CC BY 4.0, unlike the MIT code that draws them. The
notice is [`objects/LICENSE`](../objects/LICENSE) and the legal code is
[`CC-BY-4.0.txt`](CC-BY-4.0.txt). Credit them as:

> Ark of the Covenant specs and 3D models © 2026 Micky (github.com/michaelshimeles) / bible-rs contributors, licensed CC BY 4.0, https://github.com/michaelshimeles/bible

## Data packs (desktop app)

The desktop app carries five data files in `data/packs/`. A module of the same kind in the user's
data folder (made by `bible-rs … import` or `bible-rs index`) takes the bundled one's place. The
iOS and web builds carry none of them.

| File | Contents | Licence | Pinned version |
|---|---|---|---|
| `openbible.xrefs.zst` | Cross-references | CC BY 4.0 | SHA-256 of the downloaded zip |
| `stepbible.strongs.zst` | Original-language words and lexicon | CC BY 4.0 | STEPBible-Data commit `5de0a47f` |
| `web.similar.zst` | WEB's similar verses | computed from public-domain text with an Apache-2.0 model | model revision `b33106f5` |
| `kr38.similar.zst` | KR38's similar verses | computed from public-domain text with an Apache-2.0 model | model revision `4328cf26` |
| `kr38.words.zst` | KR38's word forms and base forms | Voikko analysis output; no lexicon | bundled KR38, Voikko 4.3.3 |

The first two are rebuilt by `cargo run -p xtask -- build-data` from sources pinned in
[`xtask/src/packs.rs`](../xtask/src/packs.rs).

### Cross-references (OpenBible.info): CC BY 4.0

* Source: <https://a.openbible.info/data/cross-references.zip> (about:
  <https://www.openbible.info/labs/cross-references/>), SHA-256
  `bae14b4b409c00551173115e44c0376611739849a74f3837517a7792ec7141d9`. OpenBible.info regenerates
  the file as votes come in, so a newer download has another hash.
* Changes: the references and vote counts are re-encoded in bible-rs's binary format.
* Credit, shown with every list of related verses:

> Cross-references: OpenBible.info, CC BY 4.0

Licensed CC BY 4.0 ([`CC-BY-4.0.txt`](CC-BY-4.0.txt)).

### STEPBible-Data (original-language words and lexicon): CC BY 4.0

* Source: [STEPBible-Data](https://github.com/STEPBible/STEPBible-Data) at commit
  `5de0a47f35f0fc13dfe1430d104e5db8a4285f9c`: the TAHOT (4 files), TAGNT (2 files), TBESH and TBESG
  files, each pinned by SHA-256.
* Changes: parsed and re-encoded in bible-rs's format, keeping what the app shows; textual variants
  are left out and the HTML in lexicon definitions is reduced to plain text.
* Credit, shown with every listing:

> STEPBible-Data © Tyndale House Cambridge / STEPBible.org, CC BY 4.0

Licensed CC BY 4.0 ([`CC-BY-4.0.txt`](CC-BY-4.0.txt)). `bible-rs strong import <dir>` replaces the
bundled data with the user's own download.

The tests of `crates/core/src/strongs.rs` and `crates/app/src/strongs_cli.rs` contain a few rows
of that data, cut down and with shortened definitions, under the same licence.

### WEB similar verses

* Model: [`mixedbread-ai/mxbai-embed-large-v1`](https://huggingface.co/mixedbread-ai/mxbai-embed-large-v1),
  Apache-2.0, revision `b33106f585b9ce46904ad7443a3b52b7a63e231c` (pinned in
  `scripts/similar-verses.py`; the pack records it and the app shows it under the list).
* Input: the bundled World English Bible (public domain). The pack holds verse pairs and scores;
  no model weights or code are shipped. `WEB_FINGERPRINT` in `crates/app/src/packs.rs` ties it to
  the bundled text.
* The third Similar source, shared Hebrew and Greek words, is computed in the app from the
  STEPBible data above (CC BY 4.0, credited under the list); it needs no pack of its own.

### KR38 similar verses

* Model:
  [`sentence-transformers/paraphrase-multilingual-mpnet-base-v2`](https://huggingface.co/sentence-transformers/paraphrase-multilingual-mpnet-base-v2),
  Apache-2.0, revision `4328cf26390c98c5e3c738b4460a05b95f4911f5` (pinned in
  `scripts/similar-verses.py`; the pack records the model and revision, and the app shows them under
  the list).
* Input: the bundled KR38 text, without psalm titles.
* The pack holds verse pairs and their similarity scores. No model weights or code are shipped.

### KR38 word index

* The word forms that occur in the bundled KR38, with the base forms the Voikko helper
  (`voikko-morph`, then named `palette-lang-voikko`, 0.1.0, Voikko 4.3.3) returned for them: analysis output only.
* No Voikko dictionary, rules or code is in the pack, the repository or any build. libvoikko and
  voikko-fi are GPL; bible-rs reaches them only through the helper, a separate program.

### Building the two KR38 packs

They need the model and the Voikko helper, so a maintainer builds them by hand, under an empty
data folder, and rebuilds both when the bundled KR38 changes (`KR38_FINGERPRINT` in
[`crates/app/src/packs.rs`](../crates/app/src/packs.rs), checked by a test). The recipe:

```text
export BIBLE_RS_HOME=$(mktemp -d)
bible-rs similar export -t kr38 > "$BIBLE_RS_HOME/kr38.jsonl"
uv run scripts/similar-verses.py "$BIBLE_RS_HOME/kr38.jsonl" "$BIBLE_RS_HOME/similar.tsv"
bible-rs similar import "$BIBLE_RS_HOME/similar.tsv"
bible-rs index kr38
cp "$BIBLE_RS_HOME/similar/kr38.similar.zst" "$BIBLE_RS_HOME/search/kr38.words.zst" data/packs/
```

## Test fixtures

Every importer and online-provider test uses public-domain wording (mostly KJV) in the *format*
of the source being tested (OSIS, Zefania, SWORD, ESV API text, API.Bible JSON). No copyrighted
Bible text appears anywhere in this repository.

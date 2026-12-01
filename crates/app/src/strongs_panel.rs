//! The "Original words" inspector: a verse's Hebrew and Greek words from the Strong's data
//! ([`crate::strongs_cli`]). A click on a word shows its lexicon entry and the
//! verses tagged with exactly its number; a click on one goes there, and a click on the panel's
//! title goes back to the verse it was opened for. The app's fonts have no Hebrew and egui
//! writes left to right only, so no Hebrew script is shown: a Hebrew word appears as its
//! transliteration.

use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use bible_core::library::Library;
use bible_core::strongs::{Entry, Number, Strongs, Word};
use bible_core::{Translation, VerseRef};
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Align, Align2, FontId, Rect, ScrollArea, Sense, Stroke, Ui, pos2, vec2};

use crate::actions::Action;
use crate::app::Settings;
use crate::icons;
use crate::ref_label::ref_label;
use crate::related_panel::{heading, jump, row};
use crate::strongs_cli::{self, ATTRIBUTION, HOW_TO_IMPORT, LIMIT};
use crate::theme::{self, text};
use crate::widgets;

/// How much of a definition is shown, in characters.
const DEFINITION: usize = 400;

#[derive(Default)]
pub struct StrongsPanel {
    verse: Option<VerseRef>,
    /// The imported data, read on first use: `None` inside when there is none.
    data: Option<Option<Result<Strongs, String>>>,
    /// When the imported file `data` was read from was last changed (`None`: there was none).
    read_at: Option<SystemTime>,
    /// Whether to look for Strong's data imported since `data` was read, on the next draw.
    again: bool,
    /// The word opened: its number and the verses tagged with it. `None` shows the word list.
    opened: Option<(Number, Vec<VerseRef>)>,
    /// The view just changed: scroll back to its top.
    scroll: bool,
}

impl StrongsPanel {
    /// Opens the panel on `verse`'s word list.
    pub fn open(&mut self, verse: VerseRef) {
        self.verse = Some(verse);
        self.opened = None;
        self.scroll = true;
        // Look again for data imported since.
        self.again = true;
    }

    /// The Strong's data, read on first use and again when the panel opens after an import.
    fn read_strongs(&mut self, data_dir: &Path) {
        let file = strongs_cli::path(data_dir);
        if std::mem::take(&mut self.again) && crate::xrefs_cli::modified(&file) != self.read_at {
            self.data = None;
        }
        if self.data.is_none() {
            self.read_at = crate::xrefs_cli::modified(&file);
            self.data = Some(strongs_cli::load(data_dir).map(|r| r.map_err(|e| e.to_string())));
        }
    }

    pub fn close(&mut self) {
        self.verse = None;
    }

    pub fn is_open(&self) -> bool {
        self.verse.is_some()
    }

    /// A click on the title: back to the verse the panel was opened for.
    fn back(&self, t: &Translation, actions: &mut Vec<Action>) {
        let own = self.verse.and_then(|v| t.find(v)).map(|v| v.index);
        jump(t, own.as_ref(), actions);
    }

    /// Draws the panel in `ui` (its background already painted).
    pub fn show(
        &mut self,
        ui: &mut Ui,
        library: &Library,
        settings: &Settings,
        data_dir: &Path,
        actions: &mut Vec<Action>,
    ) {
        let Some(verse) = self.verse else { return };
        let p = settings.theme.palette();
        let rect = ui.max_rect();
        // The reading translation, or the KJV when it can't be read whole (an online one).
        let t: Option<Arc<Translation>> =
            library.load(&settings.translation).or_else(|_| library.load("kjv")).ok();

        // Header: title, the verse, close.
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), 66.0));
        let name = t.as_ref().map_or(verse.book.ref_name(), |t| t.meta.ref_name(verse.book)).to_string();
        let reference = format!("{name} {}:{}", verse.chapter, verse.verse);
        let title = ui.painter().layout_no_wrap("Original words".to_string(), text::UI_TITLE.font(), p.ink);
        let title_rect =
            Align2::LEFT_CENTER.anchor_size(pos2(header.left() + 16.0, header.top() + 26.0), title.size());
        let hit = title_rect.expand2(vec2(6.0, 2.0));
        let resp = ui.interact(hit, ui.scope_id().with("originals-back"), Sense::click());
        if let Some(fill) = widgets::hover_fill(ui, &resp, p, false) {
            ui.painter().rect_filled(hit, 6.0, fill);
        }
        widgets::pointer_on_hover(ui, &resp);
        ui.painter().galley(title_rect.min, title, p.ink);
        let back = resp.on_hover_text(format!("Back to {reference}")).clicked();
        ui.painter().text(
            pos2(header.left() + 16.0, header.top() + 46.0),
            Align2::LEFT_CENTER,
            &reference,
            text::SMALL.font(),
            p.ink_2,
        );
        let close =
            Rect::from_center_size(pos2(header.right() - 26.0, header.top() + 33.0), vec2(28.0, 28.0));
        let resp = ui.interact(close, ui.scope_id().with("originals-close"), Sense::click());
        if let Some(fill) = widgets::hover_fill(ui, &resp, p, false) {
            ui.painter().circle_filled(close.center(), 14.0, fill);
        }
        icons::heavy(|| {
            icons::close(ui.painter(), Rect::from_center_size(close.center(), vec2(16.0, 16.0)), p.ink_2)
        });
        if resp.on_hover_text("Close").clicked() {
            self.close();
        }
        ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1.0, p.separator));

        let body =
            Rect::from_min_max(pos2(rect.left(), header.bottom()), pos2(rect.right(), rect.bottom() - 40.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        if let Some(t) = &t {
            ScrollArea::vertical().id_salt("originals").auto_shrink(false).show(&mut child, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let width = ui.available_width();
                    self.content(ui, t, p, width, verse, data_dir, actions);
                });
            });
        } else {
            egui::Frame::NONE.inner_margin(egui::Margin::same(16)).show(&mut child, |ui| {
                let m = "No translation to show the verses in.";
                ui.label(egui::RichText::new(m).color(p.ink_2).font(text::SMALL.font()));
            });
        }

        if back && let Some(t) = &t {
            self.back(t, actions);
        }

        // Footer: how to use the panel.
        let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 40.0), rect.max);
        ui.painter().hline(footer.x_range(), footer.top() + 0.5, Stroke::new(1.0, p.separator));
        ui.painter().text(
            pos2(footer.left() + 16.0, footer.center().y),
            Align2::LEFT_CENTER,
            format!("Click a word for its entry · title returns to {reference}"),
            theme::ui_font(11.0),
            p.ink_3,
        );
    }

    /// The word list of `verse`, a reference in `t`, or the entry of the word opened.
    #[allow(clippy::too_many_arguments)]
    fn content(
        &mut self,
        ui: &mut Ui,
        t: &Translation,
        p: &theme::Palette,
        width: f32,
        verse: VerseRef,
        data_dir: &Path,
        actions: &mut Vec<Action>,
    ) {
        self.read_strongs(data_dir);
        let Some(data) = &self.data else { return };
        if std::mem::take(&mut self.scroll) {
            let top = Rect::from_min_size(ui.cursor().min, vec2(width, 0.0));
            ui.scroll_to_rect(top, Some(Align::TOP));
        }
        let s = match data {
            None => return note(ui, p, HOW_TO_IMPORT),
            Some(Err(e)) => return note(ui, p, &format!("Couldn't read the Strong's data: {e}")),
            Some(Ok(s)) => s,
        };
        let next = match &self.opened {
            None => word_list(ui, s, t, p, width, verse).map(|n| Some((n, exact_occurrences(s, n)))),
            Some((n, verses)) => entry_view(ui, s, t, p, width, *n, verses, actions).then_some(None),
        };
        ui.add_space(4.0);
        ui.label(egui::RichText::new(ATTRIBUTION).color(p.ink_3).font(theme::ui_font(11.0)));
        if let Some(next) = next {
            self.opened = next;
            self.scroll = true;
            ui.ctx().request_repaint();
        }
    }
}

fn note(ui: &mut Ui, p: &theme::Palette, m: &str) {
    ui.label(egui::RichText::new(m).color(p.ink_3).font(theme::ui_font(11.0)));
}

/// The words of `verse` in order, a row per number; the number of the row clicked.
fn word_list(
    ui: &mut Ui,
    s: &Strongs,
    t: &Translation,
    p: &theme::Palette,
    width: f32,
    verse: VerseRef,
) -> Option<Number> {
    let words = strongs_cli::verse_words(s, t, verse);
    if words.is_empty() {
        note(ui, p, "No original words for this verse.");
    }
    let mut clicked = None;
    for w in words {
        // A word written for two has a row for each number; a prefix with a suffix has none.
        let numbers: Vec<Option<Number>> = match w.numbers.as_slice() {
            [] => vec![None],
            numbers => numbers.iter().copied().map(Some).collect(),
        };
        for n in numbers {
            if word_row(ui, p, width, w, n) {
                clicked = n;
            }
        }
    }
    clicked
}

/// One word: itself and `number` in the corner, its translation below; true on a click, which
/// only a word with a number takes.
fn word_row(ui: &mut Ui, p: &theme::Palette, width: f32, w: &Word, number: Option<Number>) -> bool {
    let [word, gloss] = word_text(w);
    let number = number.map(|n| n.to_string()).unwrap_or_default();
    let number = ui.painter().layout_no_wrap(number, theme::ui_font(11.0), p.ink_3);
    let layout = |text: String, font: FontId, color, room: f32| {
        let mut job = LayoutJob::simple(text, font, color, room);
        job.wrap.max_rows = 2;
        ui.painter().layout_job(job)
    };
    let serif = FontId::new(text::SNIPPET_SM.size, theme::family(theme::SERIF));
    let word = layout(word, serif, p.ink, width - 24.0 - number.size().x);
    let gloss = layout(gloss, text::SMALL.font(), p.ink_2, width - 16.0);
    let h = 6.0 + word.size().y + 2.0 + gloss.size().y + 6.0;
    let sense = if number.is_empty() { Sense::hover() } else { Sense::click() };
    let (r, resp) = ui.allocate_exact_size(vec2(width, h), sense);
    if sense.senses_click()
        && let Some(fill) = widgets::hover_fill(ui, &resp, p, false)
    {
        ui.painter().rect_filled(r, 10.0, fill);
    }
    let below = r.top() + 8.0 + word.size().y;
    let corner = Align2::RIGHT_TOP.anchor_size(pos2(r.right() - 8.0, r.top() + 8.0), number.size());
    ui.painter().galley(corner.min, number, p.ink_3);
    ui.painter().galley(pos2(r.left() + 8.0, r.top() + 6.0), word, p.ink);
    ui.painter().galley(pos2(r.left() + 8.0, below), gloss, p.ink_2);
    resp.clicked()
}

/// A word's lexicon entry and the verses with its number; true when "← words" is clicked.
#[allow(clippy::too_many_arguments)]
fn entry_view(
    ui: &mut Ui,
    s: &Strongs,
    t: &Translation,
    p: &theme::Palette,
    width: f32,
    number: Number,
    verses: &[VerseRef],
    actions: &mut Vec<Action>,
) -> bool {
    let back = egui::RichText::new("← words").color(p.ink_2).font(theme::ui_semibold(text::SMALL.size));
    let resp = ui.add(egui::Label::new(back).sense(Sense::click()));
    widgets::pointer_on_hover(ui, &resp);
    let back = resp.clicked();

    ui.add_space(4.0);
    let small = |text: String, color| egui::RichText::new(text).color(color).font(text::SMALL.font());
    match s.entry(number).map(entry_text) {
        Some(e) => {
            if let Some(lemma) = e.lemma {
                let font = FontId::new(20.0, theme::family(theme::SERIF));
                ui.label(egui::RichText::new(lemma).color(p.ink).font(font));
            }
            ui.label(small(format!("{} · {number}", e.translit), p.ink_2));
            ui.label(egui::RichText::new(e.gloss).color(p.ink).font(theme::ui_semibold(text::SMALL.size)));
            ui.label(small(trimmed(&e.definition), p.ink_2));
        }
        None => note(ui, p, &format!("No lexicon entry for {number}.")),
    }

    ui.add_space(8.0);
    let noun = if verses.len() == 1 { "verse" } else { "verses" };
    let mut count = format!("{} {noun} with {number}", verses.len());
    if verses.len() > LIMIT {
        count += &format!(", showing first {LIMIT}");
    }
    heading(ui, p, &count);
    // Verses the translation joins make one row.
    let mut last = None;
    let views = verses.iter().filter_map(|&v| t.find(v)).filter(|v| last.replace(v.index) != Some(v.index));
    for v in views.take(LIMIT) {
        let mut label = ref_label(&t.meta, v.reference());
        if v.number_end > v.number {
            label += &format!("–{}", v.number_end);
        }
        if row(ui, t, p, width, label, String::new(), &[v.index]) {
            jump(t, Some(&v.index), actions);
        }
    }
    back
}

/// A definition cut to [`DEFINITION`] characters, at a word's end.
fn trimmed(s: &str) -> String {
    match s.char_indices().nth(DEFINITION) {
        None => s.to_string(),
        Some((end, _)) => {
            let head = &s[..end];
            let head = head.rfind(char::is_whitespace).map_or(head, |at| &head[..at]);
            format!("{}…", head.trim_end())
        }
    }
}

/// Hebrew letters, points and accents, and their presentation forms.
fn is_hebrew(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{05ff}' | '\u{fb1d}'..='\u{fb4f}')
}

/// `s` with each run of Hebrew replaced by "…".
fn elided(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !is_hebrew(c) {
            out.push(c);
        } else if !out.ends_with('…') {
            out.push('…');
        }
    }
    out
}

/// A transliteration without the stray Hebrew point a few have.
fn latin(s: &str) -> String {
    s.chars().filter(|&c| !is_hebrew(c)).collect()
}

/// The two lines of a word's row: the word (Greek as written with its transliteration, Hebrew as
/// its transliteration only) and its translation.
fn word_text(w: &Word) -> [String; 2] {
    let translit = latin(&w.translit);
    let word = if w.surface.contains(is_hebrew) { translit } else { format!("{}  {translit}", w.surface) };
    [word, elided(&w.gloss)]
}

/// What the panel shows of a lexicon entry.
struct EntryText {
    /// The dictionary form, when it is not Hebrew.
    lemma: Option<String>,
    translit: String,
    gloss: String,
    definition: String,
}

fn entry_text(e: &Entry) -> EntryText {
    EntryText {
        lemma: (!e.lemma.contains(is_hebrew)).then(|| e.lemma.clone()),
        translit: latin(&e.translit),
        gloss: elided(&e.gloss),
        definition: elided(&e.definition),
    }
}

/// The verses (KJV numbering) with a word tagged exactly `number`: for a base number,
/// [`Strongs::occurrences`] would find its extended forms too.
fn exact_occurrences(s: &Strongs, number: Number) -> Vec<VerseRef> {
    let mut verses = s.occurrences(number);
    verses.retain(|&v| s.words(v).iter().any(|w| w.numbers.contains(&number)));
    verses
}

#[cfg(test)]
mod tests {
    use super::*;
    use bible_core::books::BookId;
    use bible_core::strongs::Builder;

    #[test]
    fn opening_again_reads_strongs_data_imported_since() {
        let dir = std::env::temp_dir().join(format!("bible-rs-strongs-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let verse = VerseRef::new(BookId(42), 3, 16);
        let mut panel = StrongsPanel::default();
        let count = |panel: &StrongsPanel| match &panel.data {
            Some(Some(Ok(s))) => s.word_count(),
            _ => 0,
        };
        panel.open(verse);
        panel.read_strongs(&dir);
        assert!(count(&panel) > 0, "the bundled Strong's data");

        let mut builder = Builder::default();
        builder.lexicon("G0025\tG0025 =\tG0025\tἀγαπάω\tagapaō\tG:V\tmy own gloss\tto love\n");
        let path = strongs_cli::path(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, builder.finish().encode().unwrap()).unwrap();
        panel.read_strongs(&dir);
        assert!(count(&panel) > 0, "read again only when the panel opens");
        panel.open(verse);
        panel.read_strongs(&dir);
        assert_eq!(count(&panel), 0, "the imported Strong's data");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A few rows of STEPBible-Data (TAHOT, TAGNT, TBESH and TBESG, cut down; some references and
    // numbers changed for the test), © Tyndale House Cambridge / STEPBible.org, CC BY 4.0.
    const WORDS: &str = concat!(
        "Gen.1.1#01=L\tבְּ/רֵאשִׁ֖ית\tbe./re.Shit\tin/ beginning\tH9003/{H7225G}\tHR/Ncfsa\n",
        "Gen.16.7#02=L\tמַלְאַ֧ךְ\tmal.'Akh\t[the] angel of\t{H4397H}\tHNcmsc\n",
        "Gen.32.3#03=L\tמַלְאָכִ֖ים\tmal.'a.Khim\tmessengers\t{H4397}\tHNcmpa\n",
        "Mat.1.1#03=NKO\tἸησοῦ (Iēsou)\tof Jesus\tG2424G=N-GSM-P\t-\tNA28+NA27\n",
        "Mat.27.17#12=NKO\tἸησοῦν (Iēsoun)\tJesus\tG2424H=N-ASM-P\t-\tNA28+NA27\n",
        "Jhn.3.16#03=NKO\tἠγάπησεν (ēgapēsen)\tloved\tG0025=V-AAI-3S\t-\tNA28+NA27\n",
        "Jhn.11.35#02=NKO\tἸησοῦς. (Iēsous)\tJesus.\tG2424G=N-NSM-P\t-\tNA28+NA27\n",
    );
    const LEXICON: &str = concat!(
        "G0025\tG0025 =\tG0025\tἀγαπάω\tagapaō\tG:V\tto love\t[in LXX chiefly for אהב ;]<BR />to love\n",
        "H7225\tH7225G =\tH7225G\tרֵאשִׁית\tre.shit\tH:N-F\tfirst: beginning\tbeginning<br>Also: <i>re.shit</i> (רֵאשִׁית \"best\" H7225H)\n",
    );

    fn strongs() -> Strongs {
        let mut b = Builder::default();
        b.words(WORDS);
        b.lexicon(LEXICON);
        b.finish()
    }

    fn at(book: &str, chapter: u8, verse: u8) -> VerseRef {
        VerseRef::new(BookId::from_code(book).unwrap(), chapter, verse)
    }

    fn number(s: &str) -> Number {
        Number::parse(s).unwrap()
    }

    #[test]
    fn hebrew_script_stays_out_of_the_panel_and_greek_stays_in() {
        let s = strongs();
        assert_eq!(word_text(&s.words(at("GEN", 1, 1))[0]), ["be.re.Shit", "in beginning"]);
        assert_eq!(word_text(&s.words(at("JHN", 3, 16))[0]), ["ἠγάπησεν  ēgapēsen", "loved"]);

        // The lexicon's lemma is Hebrew for a Hebrew number, and definitions quote Hebrew.
        let first = entry_text(s.entry(number("H7225G")).unwrap());
        assert_eq!(first.lemma, None);
        assert_eq!((first.translit.as_str(), first.gloss.as_str()), ("re.shit", "first: beginning"));
        assert_eq!(first.definition, "beginning\nAlso: re.shit (… \"best\" H7225H)");
        let love = entry_text(s.entry(number("G0025")).unwrap());
        assert_eq!(love.lemma.as_deref(), Some("ἀγαπάω"));
        assert_eq!(love.definition, "[in LXX chiefly for … ;]\nto love");
    }

    #[test]
    fn a_word_finds_only_the_verses_with_its_exact_number() {
        let s = strongs();
        assert_eq!(exact_occurrences(&s, number("G2424G")), [at("MAT", 1, 1), at("JHN", 11, 35)]);
        // A few words are tagged with a base number that others extend.
        assert_eq!(exact_occurrences(&s, number("H4397")), [at("GEN", 32, 3)]);
    }
}

//! Settings › Reading › Search: Meaning search ([`crate::meaning`]). The opt-in, and while it is
//! on: the provider (Anthropic or any OpenAI-compatible endpoint), its model, its address and its
//! key. Keys go to the secret store, never into the settings file. Kept out of `settings_ui.rs`,
//! which only calls in here.

use bible_core::library::Library;
use eframe::egui::{self, Rect, Ui, pos2, vec2};

use super::{Trailing, footnote, group_title, key_field, row_label, rows_card};
use crate::meaning::{ANTHROPIC_MODEL, ApiSettings, OPENAI_KEY_ADDRESS, Provider};
use crate::theme::Palette;
use crate::widgets::{self, Kind};

/// `on` is the opt-in (`Settings::meaning_search`), `api` the rest (`Settings::meaning_api`).
pub(super) fn show(ui: &mut Ui, p: &Palette, library: &Library, on: &mut bool, api: &mut ApiSettings) {
    group_title(ui, p, "Search");
    let provider = api.provider;
    let secret = provider.secret();
    // An OpenAI-compatible key counts as saved only for the address it was saved for.
    let saved = api.saved_key(|name| library.api_key(name)).unwrap_or_default();
    // The key as typed, until it is saved.
    let draft_id = egui::Id::unique(("meaning-key-draft", secret));
    let mut draft = ui.data_mut(|d| d.get_temp::<String>(draft_id)).unwrap_or_else(|| saved.clone());
    let endpoint = api.endpoint(Some(saved.clone()));
    let mut rows = vec![48.0];
    if *on {
        rows.extend([44.0, 48.0]);
        if provider == Provider::OpenAi {
            rows.push(48.0);
        }
        rows.push(56.0);
    }
    let mut save = false;
    rows_card(ui, p, &rows, |ui, i, r| {
        let right = pos2(r.right() - 16.0, r.center().y);
        let field =
            |w: f32| Rect::from_min_size(pos2(r.right() - 16.0 - w, r.center().y - 16.0), vec2(w, 32.0));
        // Row 3 is the address for an OpenAI-compatible endpoint, else the key.
        let row = if i >= 3 && provider == Provider::Anthropic { i + 1 } else { i };
        match row {
            0 => {
                row_label(ui, p, r, "Meaning search", Some("Sends your query to a model you choose"));
                let id = ui.scope_id().with("meaning-search");
                widgets::toggle(ui, p, right, id, on);
            }
            1 => {
                row_label(ui, p, r, "Provider", None);
                let labels = ["Anthropic", "OpenAI-compatible"];
                let selected = usize::from(provider == Provider::OpenAi);
                let id = ui.scope_id().with("meaning-provider");
                if let Some(k) = widgets::segmented_fit(ui, p, right, id, &labels, selected) {
                    api.provider = if k == 0 { Provider::Anthropic } else { Provider::OpenAi };
                }
            }
            2 => {
                let (value, hint) = match provider {
                    Provider::Anthropic => (&mut api.anthropic_model, ANTHROPIC_MODEL),
                    Provider::OpenAi => (&mut api.openai_model, "e.g. gpt-5-mini, llama3.2"),
                };
                row_label(ui, p, r, "Model", None);
                let id = egui::Id::unique(("meaning-model", secret));
                widgets::text_field(ui, p, field(260.0), value, hint, None, true, false, id);
            }
            3 => {
                row_label(ui, p, r, "Address", Some("Ollama: http://localhost:11434/v1"));
                let id = egui::Id::unique("meaning-base-url");
                let value = &mut api.openai_base_url;
                widgets::text_field(
                    ui,
                    p,
                    field(260.0),
                    value,
                    crate::meaning::OPENAI_URL,
                    None,
                    true,
                    false,
                    id,
                );
            }
            _ => {
                let detail = match provider {
                    Provider::Anthropic => "console.anthropic.com · your own key",
                    Provider::OpenAi => "Optional for a local server",
                };
                row_label(ui, p, r, "API key", Some(detail));
                let trailing = if draft.trim() != saved {
                    Trailing::Button(Kind::Primary, "Save")
                } else if !saved.is_empty() {
                    Trailing::Badge("Saved")
                } else {
                    Trailing::None
                };
                let (x, clicked) = trailing.show(ui, p, right.x, right.y, "meaning-key");
                save = clicked;
                let at = Rect::from_min_size(pos2(x - 10.0 - 220.0, r.center().y - 16.0), vec2(220.0, 32.0));
                let placeholder = match provider {
                    Provider::Anthropic => "Paste your Anthropic API key",
                    Provider::OpenAi => "API key",
                };
                key_field(ui, p, at, &mut draft, placeholder, egui::Id::unique(("meaning-key", secret)));
            }
        }
    });
    let mut message = None;
    if save {
        let address = if draft.trim().is_empty() { "" } else { api.openai_base_url.trim() };
        let stored = library.set_api_key(secret, &draft).and_then(|()| match provider {
            Provider::Anthropic => Ok(()),
            Provider::OpenAi => library.set_api_key(OPENAI_KEY_ADDRESS, address),
        });
        match stored {
            Ok(()) => ui.data_mut(|d| d.remove::<String>(draft_id)),
            Err(e) => message = Some(format!("Couldn't save the key: {e:#}")),
        }
    } else if draft != saved {
        ui.data_mut(|d| d.insert_temp(draft_id, draft));
    } else {
        ui.data_mut(|d| d.remove::<String>(draft_id));
    }
    if *on {
        ui.add_space(8.0);
        let note = match &endpoint {
            Some(e) => format!(
                "Your query is sent to {}: only the query and the instructions, which name the \
                 translation you are reading and its language, never verse text. Keys live in the {}.",
                e.host(),
                library.secrets().backend_name()
            ),
            None => match provider {
                Provider::Anthropic => "Add your API key to use Meaning search.".to_string(),
                Provider::OpenAi => "Enter the address and the model to use Meaning search.".to_string(),
            },
        };
        footnote(ui, p, &note);
        if let Some(m) = message {
            ui.add_space(8.0);
            footnote(ui, p, &m);
        }
    }
    ui.add_space(24.0);
}

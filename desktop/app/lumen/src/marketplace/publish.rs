//! Veroeffentlichen aus dem Preset-Dialog (N9 Task 14, Spec „Veröffentlichen
//! aus der App“): Formular (Name, Genre, Beschreibung, ggf. Handle, Haken
//! zum Vorschaubild) als Modal ueber dem Dialog, und der Ablauf
//! Vorschaubild (Thread `lumen-export`) -> ggf. Handle setzen -> Veroeffent-
//! lichen. Das Formular zeichnet nur; jede Bedienung wird eine
//! [`FormAction`] fuer `logic()`. Der laufende Auftrag ([`Publishing`])
//! gehoert der App, damit ein geschlossener Dialog die Server-ID trotzdem
//! am Preset merkt.

use egui::accesskit::Role;
use egui::{Align, Button, ComboBox, Id, Label, Layout, RichText, Sense, TextEdit, Ui, UiBuilder};
use lumen_catalog::PresetId;
use lumen_net::wire::PublishRequest;

use crate::export_worker::PreviewJob;

use super::state::{GENRES, genre_label};
use crate::ui::help::card_frame;
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Mindestlaenge der Beschreibung (Server: `min_length=10` nach Trim).
pub const DESCRIPTION_MIN_CHARS: usize = 10;
/// Hoechstlaengen wie der Server.
pub const DESCRIPTION_MAX_CHARS: usize = 500;
pub const HANDLE_MAX_CHARS: usize = 40;
/// Handle-Regel des Servers (`ProfileIn.handle`: 3..40 Zeichen, `^[a-z0-9-]+$`).
pub const HANDLE_MIN_CHARS: usize = 3;
pub const NAME_MAX_CHARS: usize = 80;

/// Inhalt des Formulars.
#[derive(Clone, Debug, PartialEq)]
pub struct PublishForm {
    pub preset: PresetId,
    pub name: String,
    pub genre: Option<&'static str>,
    pub description: String,
    pub handle: String,
    pub consent: bool,
    /// Fehler des letzten Versuchs (Server-Text 1:1).
    pub error: Option<String>,
}

impl PublishForm {
    pub fn new(preset: PresetId, name: &str) -> Self {
        PublishForm {
            preset,
            name: name.to_owned(),
            genre: None,
            description: String::new(),
            handle: String::new(),
            consent: false,
            error: None,
        }
    }
}

/// Was das Formular gerade zulaesst (aus App-Zustand, je Frame).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormView {
    pub logged_in: bool,
    pub needs_handle: bool,
    /// Ein bearbeitbares Bild ist offen (Quelle der Vorschau).
    pub has_image: bool,
    /// Server verlangt eine neuere App.
    pub too_old: bool,
    /// Ein Auftrag laeuft.
    pub sending: bool,
    /// `Publish` ist gesendet: nicht mehr abbrechbar.
    pub locked: bool,
}

/// Bedienung im Formular.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormAction {
    Send,
    Cancel,
}

fn trimmed_chars(s: &str) -> usize {
    lumen_core::js::trim(s).chars().count()
}

/// Handle nach Trim gueltig wie auf dem Server (3..=40 Zeichen aus `a-z`,
/// `0-9` und `-`); die App sendet den getrimmten Text.
pub fn handle_valid(handle: &str) -> bool {
    let h = lumen_core::js::trim(handle);
    let n = h.chars().count();
    (HANDLE_MIN_CHARS..=HANDLE_MAX_CHARS).contains(&n)
        && h.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Alle Pflichtangaben da (ohne Bild/Anmeldung).
pub fn fields_valid(f: &PublishForm, needs_handle: bool) -> bool {
    trimmed_chars(&f.name) > 0
        && f.genre.is_some()
        && trimmed_chars(&f.description) >= DESCRIPTION_MIN_CHARS
        && f.consent
        && (!needs_handle || handle_valid(&f.handle))
}

/// „Veröffentlichen“ bedienbar.
pub fn can_send(f: &PublishForm, v: &FormView) -> bool {
    v.logged_in && v.has_image && !v.too_old && !v.sending && fields_valid(f, v.needs_handle)
}

/// Wire-Anfrage aus Formular, Body und Gruppen.
pub fn request(
    f: &PublishForm,
    body: serde_json::Value,
    groups: Vec<String>,
) -> Option<PublishRequest> {
    Some(PublishRequest {
        name: lumen_core::js::trim(&f.name).to_owned(),
        genre: Some(f.genre?.to_owned()),
        description: Some(lumen_core::js::trim(&f.description).to_owned()),
        schema_version: lumen_net::PRESET_SCHEMA_VERSION,
        groups,
        body,
    })
}

/// Zeichnet das Formular als Modal; `title_name` = Name des Presets.
pub fn show(ctx: &egui::Context, f: &mut PublishForm, v: &FormView) -> Vec<FormAction> {
    let mut out = Vec::new();
    let titel = format!(
        "{}{}{}",
        strings::PRESET_QUOTE_OPEN,
        f.name,
        strings::PRESET_PUBLISH_TITLE_SUFFIX
    );
    egui::Modal::new(Id::unique("lumen-preset-publish"))
        .frame(card_frame())
        .show(ctx, |ui| {
            ui.set_width(380.0);
            let r = ui.scope_builder(UiBuilder::new().sense(Sense::hover()), |ui| {
                ui.label(RichText::new(&titel).color(theme::STONE_200));
                ui.add_space(6.0);
                felder(ui, f, v);
                ui.add_space(6.0);
                hinweise(ui, f, v);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let an = can_send(f, v);
                    let text = if v.sending {
                        strings::PRESET_PUBLISH_SENDING
                    } else {
                        strings::PRESET_PUBLISH_SEND
                    };
                    let s = ui.add_enabled(an, Button::new(text));
                    a11y::set_test_id(ui.ctx(), s.id, ids::PRESET_PUBLISH_SEND);
                    if s.clicked() && an {
                        out.push(FormAction::Send);
                    }
                    let c = ui.add_enabled(!v.locked, Button::new(strings::PRESET_PUBLISH_CANCEL));
                    a11y::set_test_id(ui.ctx(), c.id, ids::PRESET_PUBLISH_CANCEL);
                    if c.clicked() {
                        out.push(FormAction::Cancel);
                    }
                });
            });
            r.response
                .widget_info(|| egui::WidgetInfo::labeled(Role::Dialog, true, titel.clone()));
            a11y::set_test_id(ui.ctx(), r.response.id, ids::PRESET_PUBLISH_PANEL);
            ui.ctx()
                .accesskit_node_builder(r.response.id, egui::accesskit::Node::set_modal);
        });
    out
}

fn felder(ui: &mut Ui, f: &mut PublishForm, v: &FormView) {
    let aus = v.sending;
    ui.label(RichText::new(strings::PRESET_PUBLISH_NAME).small());
    let n = ui.add_enabled(
        !aus,
        TextEdit::singleline(&mut f.name)
            .char_limit(NAME_MAX_CHARS)
            .desired_width(340.0),
    );
    a11y::set_test_id(ui.ctx(), n.id, ids::PRESET_PUBLISH_NAME);
    ui.label(RichText::new(strings::PRESET_PUBLISH_GENRE).small());
    let aktuell = f
        .genre
        .map_or(strings::PRESET_PUBLISH_GENRE_CHOOSE, genre_label);
    let mut wahl = None;
    let r = ui.add_enabled_ui(!aus, |ui| {
        ComboBox::from_id_salt("lumen-publish-genre")
            .selected_text(aktuell)
            .width(340.0)
            .show_ui(ui, |ui| {
                for g in GENRES {
                    if ui
                        .selectable_label(f.genre == Some(g), genre_label(g))
                        .clicked()
                    {
                        wahl = Some(g);
                    }
                }
            })
    });
    let id = r.inner.response.id;
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_label(strings::PRESET_PUBLISH_GENRE);
    });
    a11y::set_test_id(ui.ctx(), id, ids::PRESET_PUBLISH_GENRE);
    if let Some(g) = wahl {
        f.genre = Some(g);
    }
    ui.label(RichText::new(strings::PRESET_PUBLISH_DESCRIPTION).small());
    let d = ui.add_enabled(
        !aus,
        TextEdit::multiline(&mut f.description)
            .char_limit(DESCRIPTION_MAX_CHARS)
            .desired_rows(3)
            .desired_width(340.0),
    );
    a11y::set_test_id(ui.ctx(), d.id, ids::PRESET_PUBLISH_DESCRIPTION);
    if v.needs_handle {
        ui.label(RichText::new(strings::PRESET_PUBLISH_HANDLE).small());
        let h = ui.add_enabled(
            !aus,
            TextEdit::singleline(&mut f.handle)
                .char_limit(HANDLE_MAX_CHARS)
                .hint_text(strings::PRESET_PUBLISH_HANDLE)
                .desired_width(340.0),
        );
        a11y::set_test_id(ui.ctx(), h.id, ids::PRESET_PUBLISH_HANDLE);
        let farbe = if f.handle.is_empty() || handle_valid(&f.handle) {
            theme::STONE_400
        } else {
            theme::AMBER_300
        };
        ui.add(
            Label::new(
                RichText::new(strings::PRESET_PUBLISH_HANDLE_RULE)
                    .small()
                    .color(farbe),
            )
            .wrap(),
        );
    }
    let c = ui.add_enabled(
        !aus,
        egui::Checkbox::new(&mut f.consent, strings::PRESET_PUBLISH_CONSENT),
    );
    a11y::set_test_id(ui.ctx(), c.id, ids::PRESET_PUBLISH_CONSENT);
}

fn hinweise(ui: &mut Ui, f: &PublishForm, v: &FormView) {
    if v.too_old {
        ui.label(
            RichText::new(strings::MARKETPLACE_TOO_OLD)
                .small()
                .color(theme::AMBER_300),
        );
    }
    if !v.logged_in {
        ui.label(
            RichText::new(strings::PRESET_PUBLISH_LOGIN)
                .small()
                .color(theme::STONE_400),
        );
    }
    if !v.has_image {
        let r = ui.add(
            Label::new(
                RichText::new(strings::PRESET_PUBLISH_NO_IMAGE)
                    .small()
                    .color(theme::AMBER_300),
            )
            .wrap(),
        );
        a11y::set_test_id(ui.ctx(), r.id, ids::PRESET_PUBLISH_NO_IMAGE);
    }
    if v.locked {
        let r = ui.add(
            Label::new(
                RichText::new(strings::PRESET_PUBLISH_LOCKED)
                    .small()
                    .color(theme::STONE_400),
            )
            .wrap(),
        );
        a11y::set_test_id(ui.ctx(), r.id, ids::PRESET_PUBLISH_LOCKED);
        a11y::set_live(ui.ctx(), r.id, egui::accesskit::Live::Polite);
    }
    if let Some(e) = &f.error {
        let r = ui.add(Label::new(RichText::new(e).small().color(theme::RED_300)).wrap());
        a11y::set_test_id(ui.ctx(), r.id, ids::PRESET_PUBLISH_ERROR);
        a11y::set_live(ui.ctx(), r.id, egui::accesskit::Live::Assertive);
    }
}

/// Laufender Auftrag (App): Vorschau, Handle und Veroeffentlichen.
#[derive(Clone, Debug)]
pub struct Publishing {
    pub preset: PresetId,
    pub request: PublishRequest,
    /// Offener Vorschau-Auftrag (`ExportBackend::start_preview`).
    pub preview: Option<u64>,
    /// Vorschau wartet auf das Vollbild der Editor-Sitzung (Generation).
    pub waiting: Option<(u64, PreviewJob)>,
    /// Fuer diesen Auftrag wurde das Vollbild schon einmal neu dekodiert
    /// (hoechstens einmal, danach Fehler statt Endlosschleife).
    pub reload_tried: bool,
    pub jpeg: Option<Vec<u8>>,
    /// Offenes `SetHandle`; `None` = nicht noetig oder erledigt.
    pub handle_req: Option<u64>,
    pub publish_req: Option<u64>,
}

impl Publishing {
    /// Alles bereit fuers Veroeffentlichen?
    pub fn ready(&self) -> bool {
        self.preview.is_none()
            && self.waiting.is_none()
            && self.jpeg.is_some()
            && self.handle_req.is_none()
            && self.publish_req.is_none()
    }
}

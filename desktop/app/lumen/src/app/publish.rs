//! N9 Task 14: Veroeffentlichen aus dem Preset-Dialog (Spec „Veröffentlichen
//! aus der App“, M7.3/M7.4, Ruling R15). Ablauf nur aus `logic()`:
//! Formular oeffnen (Anmeldestand erfragen bzw. anmelden), Senden =
//! Vorschaubild auf `lumen-export` + ggf. `SetHandle`, danach `Publish`;
//! Erfolg merkt Server-ID, Datum und Konto-Merkmal am Preset
//! (`set_preset_remote`). Kein Bild und kein Netz ohne Nutzeraktion.

use lumen_catalog::{OwnRemote, PresetBodyState, PresetId};
use lumen_net::wire::PresetSummary;
use lumen_net::{NetError, NetEvent, NetRequest};

use super::{LumenApp, MainView};
use crate::export_worker::{PreviewDone, PreviewError, PreviewJob};
use crate::marketplace::preview_render::{self, BaseInfo};
use crate::marketplace::publish::{self, FormAction, FormView, PublishForm, Publishing, can_send};
use crate::marketplace::state::{error_text, rfc3339_to_ms};
use crate::render::Renderer;
use crate::session::Stage;
use crate::strings;
use crate::ui::preset_dialog::PresetDialog;
use lumen_raw::SourceFormat;

/// Zustand des Veroeffentlichens in der App.
#[derive(Debug, Default)]
pub(super) struct PublishUi {
    /// Laufender Auftrag (ueberlebt das Schliessen des Dialogs).
    pub(super) running: Option<Publishing>,
    /// Offene Profil-Abfrage beim Oeffnen des Formulars (Stand unbekannt).
    pub(super) probe: Option<u64>,
    /// Bedienung im Formular (`ui()`), abgearbeitet in `logic()`; je
    /// Aktion die Dialog-Nummer.
    pub(super) actions: Vec<(u64, FormAction)>,
    /// M7.4: nach dem Laden der Liste diese Zeile auswaehlen.
    pub(super) select: Option<PresetId>,
}

impl<R: Renderer> LumenApp<R> {
    /// Formularzustand fuer `ui()`.
    pub(super) fn publish_form_view(&self) -> FormView {
        let a = self.marketplace.account();
        FormView {
            logged_in: a.logged_in(),
            needs_handle: a.needs_handle(),
            has_image: self.export.is_some() && self.stage() == Stage::Editable,
            too_old: self.marketplace.too_old(),
            sending: self.publish.running.is_some(),
            locked: self
                .publish
                .running
                .as_ref()
                .is_some_and(|p| p.publish_req.is_some()),
        }
    }

    /// `PresetAction::OpenPublish`: Formular fuer `id`; Anmeldestand
    /// erfragen (Schluesselbund) bzw. anmelden.
    pub(super) fn open_publish(&mut self, id: PresetId) {
        let Some(d) = self.preset_dialog.as_mut() else {
            return;
        };
        let Some(row) = d.row(id).filter(|r| PresetDialog::publishable(r)) else {
            return;
        };
        d.publish = Some(PublishForm::new(id, &row.name));
        let Some(net) = self.net.as_deref_mut() else {
            return;
        };
        let a = self.marketplace.account();
        if !a.known() {
            if self.publish.probe.is_none() {
                self.publish.probe = Some(net.send(NetRequest::Profile));
            }
        } else if !a.logged_in() {
            self.marketplace.request_login();
        }
    }

    /// Ereignis fuer das Veroeffentlichen? Dann verbraucht (`None`).
    pub(super) fn publish_net_event(&mut self, e: NetEvent) -> Option<NetEvent> {
        match e {
            NetEvent::Profile { request_id, result } if self.publish.probe == Some(request_id) => {
                self.publish.probe = None;
                // Stand kam vorher als `LoginState`. Anmelden nur, wenn
                // wirklich abgemeldet; Netzfehler stehen im Formular.
                let abgemeldet = matches!(
                    self.marketplace.account().state(),
                    lumen_net::AccountState::LoggedOut
                );
                match result {
                    Err(NetError::NotLoggedIn) => self.marketplace.request_login(),
                    Ok(_) if abgemeldet => self.marketplace.request_login(),
                    Ok(_) => {}
                    Err(e) => self.form_error(error_text(&e)),
                }
                None
            }
            NetEvent::Profile { request_id, result }
                if self
                    .publish
                    .running
                    .as_ref()
                    .is_some_and(|p| p.handle_req == Some(request_id)) =>
            {
                match result {
                    Ok(_) => {
                        if let Some(p) = self.publish.running.as_mut() {
                            p.handle_req = None;
                        }
                        self.publish_if_ready();
                    }
                    Err(e) => self.publish_failed(error_text(&e)),
                }
                None
            }
            NetEvent::Published { request_id, result }
                if self
                    .publish
                    .running
                    .as_ref()
                    .is_some_and(|p| p.publish_req == Some(request_id)) =>
            {
                match result {
                    Ok(s) => self.published(s),
                    Err(e) => self.publish_failed(error_text(&e)),
                }
                None
            }
            e => Some(e),
        }
    }

    /// Formular-Aktionen (aus `ui()`) ausfuehren.
    pub(super) fn run_publish_actions(&mut self) {
        for (serial, a) in std::mem::take(&mut self.publish.actions) {
            if self.preset_dialog.as_ref().map(|d| d.serial) != Some(serial) {
                continue;
            }
            match a {
                FormAction::Cancel => {
                    // Nach dem Senden laesst es sich nicht mehr stoppen
                    // (Knopf aus); davor verwirft Abbrechen den Auftrag samt
                    // spaeter Vorschau.
                    if self
                        .publish
                        .running
                        .as_ref()
                        .is_some_and(|p| p.publish_req.is_some())
                    {
                        continue;
                    }
                    if let Some(d) = self.preset_dialog.as_mut() {
                        d.publish = None;
                    }
                    self.drop_unsent_publish();
                }
                FormAction::Send => self.start_publish(),
            }
        }
    }

    /// Fehlertext ins offene Formular.
    fn form_error(&mut self, text: String) {
        if let Some(f) = self.preset_dialog.as_mut().and_then(|d| d.publish.as_mut()) {
            f.error = Some(text);
        }
    }

    fn start_publish(&mut self) {
        let v = self.publish_form_view();
        let Some(d) = self.preset_dialog.as_mut() else {
            return;
        };
        let Some(f) = d.publish.as_mut() else {
            return;
        };
        if !can_send(f, &v) {
            return;
        }
        let body = match d
            .rows
            .as_ref()
            .and_then(|r| r.iter().find(|r| r.id == f.preset))
        {
            Some(r) => match &r.body {
                PresetBodyState::Ok(b) if PresetDialog::publishable(r) => Some(b.clone()),
                _ => None,
            },
            None => None,
        };
        f.error = None;
        let handle = v
            .needs_handle
            .then(|| lumen_core::js::trim(&f.handle).to_owned());
        let preset = f.preset;
        let form = f.clone();
        match self.prepare_publish(&form, body) {
            Some((request, job, generation)) => {
                self.launch_publish(preset, request, job, generation, handle)
            }
            None => self.form_error(strings::PRESET_PUBLISH_FAILED.to_owned()),
        }
    }

    /// Anfrage und Vorschau-Auftrag (noch ohne Vollbild) bauen; `None` =
    /// fester Fehlertext statt stillem Abbruch.
    fn prepare_publish(
        &self,
        f: &PublishForm,
        body: Option<lumen_core::presets::PresetBody>,
    ) -> Option<(lumen_net::wire::PublishRequest, PreviewJob, u64)> {
        let body = body?;
        let json = serde_json::to_value(&body).ok()?;
        let request = publish::request(f, json, preview_render::set_groups(&body))?;
        // Vorschau-Stand: Basis ohne Edit des offenen Bildes + Preset.
        let s = self.session.as_ref()?;
        let base = BaseInfo {
            is_raw: matches!(s.format, Some(SourceFormat::Raw(_))),
            make: s.meta.as_ref().map(|m| m.make.clone()),
            model: s.meta.as_ref().map(|m| m.model.clone()),
            focal_mm: s.meta.as_ref().and_then(|m| m.focal_len).map(f64::from),
        };
        let state = preview_render::preview_state(&body, &base)?;
        let preset_len = serde_json::to_vec(&request).ok()?.len();
        let job = PreviewJob {
            path: s.path.clone(),
            full: None,
            state,
            limit: lumen_export::preview_limit(preset_len),
        };
        Some((request, job, s.generation))
    }

    fn launch_publish(
        &mut self,
        preset: PresetId,
        request: lumen_net::wire::PublishRequest,
        job: PreviewJob,
        generation: u64,
        handle: Option<String>,
    ) {
        let (Some(_), Some(net)) = (self.export.as_ref(), self.net.as_deref_mut()) else {
            self.form_error(strings::PRESET_PUBLISH_FAILED.to_owned());
            return;
        };
        let handle_req = handle.map(|h| net.send(NetRequest::SetHandle(h)));
        self.publish.running = Some(Publishing {
            preset,
            request,
            preview: None,
            waiting: Some((generation, job)),
            reload_tried: false,
            jpeg: None,
            handle_req,
            publish_req: None,
        });
        self.start_waiting_preview();
    }

    /// Ist das Formular des laufenden Auftrags noch offen?
    fn publish_form_open(&self, preset: PresetId) -> bool {
        self.preset_dialog
            .as_ref()
            .and_then(|d| d.publish.as_ref())
            .is_some_and(|f| f.preset == preset)
    }

    /// Einziger Weg fuer „Formular weg vor dem Senden“ (Abbrechen, Esc,
    /// andere Zeile, Dialog zu, Bereichswechsel): ein noch nicht gesendeter
    /// Auftrag wird verworfen, eine wartende Vorschau aus der Warteschlange
    /// genommen. Nach dem Senden laeuft er weiter (Ergebnis wird gemerkt
    /// bzw. angesagt).
    fn drop_unsent_publish(&mut self) {
        let Some(p) = self.publish.running.as_ref() else {
            return;
        };
        if p.publish_req.is_some() || self.publish_form_open(p.preset) {
            return;
        }
        if let (Some(id), Some(e)) = (p.preview, self.export.as_ref()) {
            e.cancel_preview(id);
        }
        self.publish.running = None;
    }

    /// Je `logic()`: Sperre des Formulars nachfuehren, verwaiste Auftraege
    /// verwerfen, wartende Vorschau starten.
    pub(super) fn tick_publish(&mut self) {
        self.drop_unsent_publish();
        let locked = self
            .publish
            .running
            .as_ref()
            .is_some_and(|p| p.publish_req.is_some());
        if let Some(d) = self.preset_dialog.as_mut() {
            d.publish_locked = locked && d.publish.is_some();
        }
        self.start_waiting_preview();
        self.resolve_quit_question();
    }

    /// Vorschau starten, sobald das Vollbild des Editors da ist (kein zweiter
    /// voller Decode); fehlt es, wird es im Hintergrund neu dekodiert.
    pub(super) fn start_waiting_preview(&mut self) {
        let Some((generation, _)) = self
            .publish
            .running
            .as_ref()
            .and_then(|p| p.waiting.as_ref())
        else {
            return;
        };
        let generation = *generation;
        let Some(s) = self.session.as_ref().filter(|s| s.generation == generation) else {
            self.publish_failed(strings::PRESET_PUBLISH_NO_IMAGE.to_owned());
            return;
        };
        let Some(full) = self.loader.full_image(generation) else {
            let tried = self
                .publish
                .running
                .as_ref()
                .is_some_and(|p| p.reload_tried);
            if tried {
                // Neu-Dekodieren beendet ohne Vollbild (gescheitert): Fehler
                // statt erneuter Versuche je Frame.
                if !self.loader.refilling() {
                    self.publish_failed(strings::PRESET_PUBLISH_FULL_FAILED.to_owned());
                }
                return;
            }
            let no_mmap = self.loader.last_no_mmap().unwrap_or(false);
            let path = s.path.clone();
            let vorher = self.loader.reloads();
            // Laeuft noch der erste Decode, startet `reload_full` nichts;
            // dann zaehlt es nicht als Versuch.
            self.loader.reload_full(path, generation, no_mmap);
            if self.loader.reloads() != vorher
                && let Some(p) = self.publish.running.as_mut()
            {
                p.reload_tried = true;
            }
            return;
        };
        // Das Rauschmodell des Editors gilt fuer dieselben Pixel.
        let noise = self
            .noise
            .filter(|n| n.full && n.generation == generation)
            .map(|n| n.model);
        let (Some(export), Some(p)) = (self.export.as_ref(), self.publish.running.as_mut()) else {
            return;
        };
        let Some((_, mut job)) = p.waiting.take() else {
            return;
        };
        job.full = Some((full, noise));
        p.preview = Some(export.start_preview(job));
    }

    /// Fertige Vorschaubilder abholen (nur `logic()`).
    pub(super) fn poll_publish_previews(&mut self) {
        // Formular inzwischen zu (Esc, andere Zeile, Dialog zu): eine spaete
        // Vorschau darf nichts mehr senden.
        self.drop_unsent_publish();
        let Some(e) = self.export.as_ref() else {
            return;
        };
        for PreviewDone { id, result } in e.poll_previews() {
            let Some(p) = self.publish.running.as_mut() else {
                continue;
            };
            if p.preview != Some(id) {
                continue;
            }
            p.preview = None;
            match result {
                Ok(jpeg) => {
                    p.jpeg = Some(jpeg);
                    self.publish_if_ready();
                }
                Err(PreviewError::TooBig) => {
                    self.publish_failed(strings::PRESET_PUBLISH_TOO_BIG.to_owned());
                }
                Err(PreviewError::Failed(t)) => self.publish_failed(t),
            }
        }
    }

    fn publish_if_ready(&mut self) {
        self.drop_unsent_publish();
        let Some(p) = self.publish.running.as_mut() else {
            return;
        };
        if !p.ready() {
            return;
        }
        let Some(net) = self.net.as_deref_mut() else {
            return;
        };
        let jpeg = p.jpeg.take().unwrap_or_default();
        p.publish_req = Some(net.send(NetRequest::Publish {
            preset: p.request.clone(),
            preview_jpeg: jpeg,
        }));
    }

    /// Abbruch mit Text im Formular; ist es schon zu, Ansage und Meldung im
    /// Marketplace (nie still). Erneut senden geht.
    fn publish_failed(&mut self, text: String) {
        let Some(p) = self.publish.running.take() else {
            return;
        };
        if let Some(f) = self
            .preset_dialog
            .as_mut()
            .and_then(|d| d.publish.as_mut())
            .filter(|f| f.preset == p.preset)
        {
            f.error = Some(text);
        } else {
            self.marketplace.show_notice(text.clone(), true);
            self.announce(text);
        }
    }

    fn published(&mut self, s: PresetSummary) {
        let Some(p) = self.publish.running.take() else {
            return;
        };
        let remote_id = s.id.to_string();
        // Laufende und kuenftige Abgleiche lassen es stehen (R15).
        self.marketplace.note_published(&remote_id);
        let own = OwnRemote {
            remote_id,
            // Ohne lesbares Datum des Servers: Wanduhr (UTC), nicht die
            // monotone App-Uhr.
            published_at_ms: rfc3339_to_ms(&s.published_at)
                .unwrap_or_else(crate::io_worker::unix_ms),
            account: self.marketplace.account().key().map(str::to_owned),
        };
        let req = self.library.next_req();
        if let Some(c) = self.catalog.as_deref() {
            c.set_preset_remote(p.preset, Some(own.clone()), req);
        }
        if let Some(d) = self.preset_dialog.as_mut() {
            if d.publish.as_ref().is_some_and(|f| f.preset == p.preset) {
                d.publish = None;
            }
            // Sofort sichtbar; `PresetChanged` bestaetigt.
            if let Some(rows) = d.rows.as_mut() {
                for r in rows.iter_mut().filter(|r| r.id == p.preset) {
                    r.remote = Some(lumen_catalog::RemoteInfo {
                        id: own.remote_id.clone(),
                        genre: s.genre.clone(),
                        description: s.description.clone(),
                        author: None,
                        published_at_ms: Some(own.published_at_ms),
                        downloaded_at_ms: None,
                        account: own.account.clone(),
                    });
                }
            }
        }
        self.announce(strings::PRESET_PUBLISHED_DONE.to_owned());
    }

    /// Laeuft ein Veroeffentlichen (Netz nicht abbrechen, Frames bestellen)?
    /// `Publish` ist gesendet, die Antwort fehlt noch: zaehlt fuer die
    /// Rueckfrage beim Beenden wie ein Export-Stapel (Final-Review N9,
    /// app#3; ohne Antwort merkt die App die Server-ID nie am Preset).
    pub fn publish_sent(&self) -> bool {
        self.publish
            .running
            .as_ref()
            .is_some_and(|p| p.publish_req.is_some())
    }

    pub fn publishing(&self) -> bool {
        self.publish.running.is_some() || self.publish.probe.is_some()
    }

    /// M7.4: in den Editor, Preset-Dialog mit `id` ausgewaehlt.
    pub(super) fn show_in_presets(&mut self, id: PresetId) {
        self.set_view(MainView::Editor);
        if self.view != MainView::Editor {
            return;
        }
        if self.preset_dialog.is_none() {
            self.toggle_preset_dialog();
        }
        if let Some(d) = self.preset_dialog.as_mut() {
            if d.row(id).is_some() {
                d.selected = Some(id);
                d.scroll_to_selected = true;
            } else {
                self.publish.select = Some(id);
            }
        }
    }

    /// Testhaken: gestartete Neu-Dekodierungen des Vollbilds.
    #[doc(hidden)]
    pub fn __full_reloads(&self) -> u64 {
        self.loader.reloads()
    }

    /// Testhaken: hat die Editor-Sitzung ihr Vollbild?
    #[doc(hidden)]
    pub fn __has_full_image(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| self.loader.full_image(s.generation).is_some())
    }

    /// Testhaken: diese Server-ID gilt als eben veroeffentlicht (R15).
    #[doc(hidden)]
    pub fn __note_published(&mut self, remote_id: &str) {
        self.marketplace.note_published(remote_id);
    }
}

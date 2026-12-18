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
                // Stand kam vorher als `LoginState`.
                if result.is_err() && !self.marketplace.account().logged_in() {
                    self.marketplace.request_login();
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
                    Err(e) => self.publish_failed(publish_error_text(&e)),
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
                    if let Some(d) = self.preset_dialog.as_mut() {
                        d.publish = None;
                    }
                }
                FormAction::Send => self.start_publish(),
            }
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
                PresetBodyState::Ok(b) if PresetDialog::publishable(r) => b.clone(),
                _ => return,
            },
            None => return,
        };
        f.error = None;
        let Ok(json) = serde_json::to_value(&body) else {
            return;
        };
        let Some(request) = publish::request(f, json, preview_render::set_groups(&body)) else {
            return;
        };
        let handle = v
            .needs_handle
            .then(|| lumen_core::js::trim(&f.handle).to_owned());
        let preset = f.preset;
        // Vorschau-Stand: Basis ohne Edit des offenen Bildes + Preset.
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let base = BaseInfo {
            is_raw: matches!(s.format, Some(SourceFormat::Raw(_))),
            make: s.meta.as_ref().map(|m| m.make.clone()),
            model: s.meta.as_ref().map(|m| m.model.clone()),
            focal_mm: s.meta.as_ref().and_then(|m| m.focal_len).map(f64::from),
        };
        let Some(state) = preview_render::preview_state(&body, &base) else {
            return;
        };
        let full = self.loader.full_image(s.generation);
        let noise = self
            .noise
            .filter(|n| n.full && n.generation == s.generation)
            .map(|n| n.model);
        let preset_len = serde_json::to_vec(&request).map_or(0, |v| v.len());
        let job = PreviewJob {
            path: s.path.clone(),
            // Das Rauschmodell des Editors gilt fuer dieselben Pixel.
            full: full.map(|f| (f, noise)),
            state,
            limit: lumen_export::preview_limit(preset_len),
        };
        let (Some(export), Some(net)) = (self.export.as_ref(), self.net.as_deref_mut()) else {
            return;
        };
        let preview = export.start_preview(job);
        let handle_req = handle.map(|h| net.send(NetRequest::SetHandle(h)));
        self.publish.running = Some(Publishing {
            preset,
            request,
            preview: Some(preview),
            jpeg: None,
            handle_req,
            publish_req: None,
        });
    }

    /// Fertige Vorschaubilder abholen (nur `logic()`).
    pub(super) fn poll_publish_previews(&mut self) {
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

    /// Abbruch mit Text im Formular (falls noch offen); erneut senden geht.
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
            published_at_ms: rfc3339_to_ms(&s.published_at).unwrap_or_else(|| self.clock_ms()),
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

    fn clock_ms(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64)
    }

    /// Laeuft ein Veroeffentlichen (Netz nicht abbrechen, Frames bestellen)?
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

    /// Testhaken: diese Server-ID gilt als eben veroeffentlicht (R15).
    #[doc(hidden)]
    pub fn __note_published(&mut self, remote_id: &str) {
        self.marketplace.note_published(remote_id);
    }
}

/// Server-Fehler 1:1; `Offline`/`Timeout` fester Text.
fn publish_error_text(e: &NetError) -> String {
    error_text(e)
}

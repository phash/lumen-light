//! N7 Task 14: Batch-Apply aus der Bibliothek (Dialog, Toast, Rueckgaengig
//! der letzten Anwendung) und die Editor-Sitzung gegenueber dem Katalog
//! (Neuladen nach Batch, Konflikt, ueberholter eigener Stand). Spec
//! „Batch-Apply“, „Editor-Sitzung und Revision“, Rulings 18/19. Alle
//! Katalog-Aufrufe laufen hier aus `logic()`; `ui()` zeichnet nur und
//! sammelt Aktionen.

use lumen_catalog::{BatchUndoInfo, CatalogEvent, ImageId, PresetRow, UndoError};

use super::{LumenApp, MainView};
use crate::clock::Millis;
use crate::render::Renderer;
use crate::session::{Banner, BannerKind, CatalogEdit, ReloadAnswer, Stage};
use crate::strings;
use crate::ui::batch_apply::{
    self, BatchDialog, BatchDialogAction, STATUS_DEBOUNCE_MS, Toast, ToastOutput,
};
use lumen_core::editor::keys::cmd;
use lumen_core::history::Millis as CoreMillis;

/// Zustand von Batch-Dialog, Toast und Rueckgaengig.
#[derive(Debug, Default)]
pub(super) struct BatchUi {
    pub(super) dialog: Option<BatchDialog>,
    /// In `ui()` gesammelte Dialog-Aktionen (abgearbeitet in `logic()`).
    pub(super) actions: Vec<BatchDialogAction>,
    pub(super) toast: Option<Toast>,
    /// Ausgabe des letzten gezeichneten Toasts (Klick, Zeiger/Fokus).
    pub(super) toast_out: ToastOutput,
    /// Knopf `batch-apply-open` geklickt (in `ui()`).
    pub(super) open_wanted: bool,
    /// Der naechste `builtin.presets.batch_apply` kommt vom Knopf.
    pub(super) from_button: bool,
    /// Der offene Dialog kam vom Knopf `batch-apply-open`: Fokus-Rueckgabe
    /// dorthin (Spec „Dialoge“, Abschluss-Review R2 app-data 2).
    pub(super) return_button: bool,
    /// Gueltiger Rueckgaengig-Datensatz laut letzter Statusantwort.
    pub(super) undo: Option<BatchUndoInfo>,
    pub(super) status_req: Option<u64>,
    /// Entprellte Statusabfrage faellig ab (Ruling 18, 100 ms).
    pub(super) status_due: Option<Millis>,
    /// Laufendes `undo_batch`.
    pub(super) undo_req: Option<u64>,
    /// „Rückgängig“ im Toast vor der Statusantwort geklickt: laeuft mit der
    /// Antwort (Abschluss-Review R2 app-data 5).
    pub(super) undo_wanted: bool,
    /// Letztes Ergebnis (angewandt, ausgewaehlt) eines eigenen Auftrags
    /// (Selbsttest, N7 Task 16).
    pub(super) last_applied: Option<(usize, usize)>,
}

impl<R: Renderer> LumenApp<R> {
    // ----- Abfragen (Tests, Freischaltung) -----

    /// Offener Batch-Dialog.
    pub fn batch_dialog(&self) -> Option<&BatchDialog> {
        self.batch.dialog.as_ref()
    }

    /// Sichtbarer Toast.
    pub fn batch_toast(&self) -> Option<&Toast> {
        self.batch.toast.as_ref()
    }

    /// Testhaken (Selbsttest `--selftest-catalog`, N7 Task 16): offener
    /// Batch-Dialog zum Waehlen des Presets.
    pub fn __batch_dialog_mut(&mut self) -> Option<&mut BatchDialog> {
        self.batch.dialog.as_mut()
    }

    /// Testhaken: „Anwenden“ wie der Knopf (laeuft im naechsten `logic()`).
    pub fn __batch_confirm(&mut self) {
        self.batch.actions.push(BatchDialogAction::Confirm);
    }

    /// Testhaken: (angewandt, ausgewaehlt) des letzten eigenen Auftrags.
    pub fn __batch_last_applied(&self) -> Option<(usize, usize)> {
        self.batch.last_applied
    }

    /// Letzte Preset-Anwendung, die sich zuruecknehmen laesst.
    pub fn batch_undo_info(&self) -> Option<&BatchUndoInfo> {
        self.batch.undo.as_ref()
    }

    /// `builtin.presets.batch_apply`: Bibliothek, Katalog offen, Auswahl,
    /// keine andere Ebene.
    pub(super) fn batch_apply_enabled(&self) -> bool {
        self.view == MainView::Library
            && self.catalog.is_some()
            && self.library.is_open()
            && !self.library.selection().is_empty()
            && self.loupe.is_none()
            && self.compare.is_none()
            && !self.dialog_open()
    }

    /// `builtin.presets.batch_undo`: gueltiger Datensatz, kein Rueckgaengig
    /// unterwegs.
    pub(super) fn batch_undo_enabled(&self) -> bool {
        self.catalog.is_some()
            && self.library.is_open()
            && self.batch.undo.is_some()
            && self.batch.undo_req.is_none()
    }

    /// Titel des Menueeintrags „Preset-Anwendung rückgängig“.
    pub(super) fn batch_undo_title(&self) -> Option<String> {
        self.batch
            .undo
            .as_ref()
            .map(|u| batch_apply::undo_title(&u.preset_name, u.image_count))
    }

    // ----- Dialog -----

    /// `builtin.presets.batch_apply`: Dialog fuer die Auswahl oeffnen, Liste
    /// anfragen.
    pub(super) fn open_batch_dialog(&mut self) {
        let ids: Vec<ImageId> = self
            .library
            .selection()
            .ids()
            .into_iter()
            .map(ImageId)
            .collect();
        if ids.is_empty() {
            return;
        }
        let req = self.library.next_req();
        if let Some(port) = self.catalog.as_deref() {
            port.list_presets(req);
        }
        // Web: `setToast(null)` beim Oeffnen.
        self.batch.toast = None;
        self.batch.return_button = std::mem::take(&mut self.batch.from_button);
        self.batch.dialog = Some(BatchDialog::new(ids, req));
    }

    /// Antwort auf die Listenabfrage des Dialogs.
    pub(super) fn on_batch_presets(&mut self, req: u64, rows: &[PresetRow]) {
        if let Some(d) = self.batch.dialog.as_mut()
            && d.list_req == Some(req)
        {
            d.list_req = None;
            d.set_rows(rows);
        }
    }

    /// Listenabfrage des Dialogs gescheitert.
    pub(super) fn on_batch_preset_failed(&mut self, req: u64, text: String) {
        if let Some(d) = self.batch.dialog.as_mut()
            && d.list_req == Some(req)
        {
            d.list_req = None;
            if d.presets.is_none() {
                d.presets = Some(Vec::new());
            }
            d.error = Some(text);
        }
    }

    /// Esc bzw. „Abbrechen“: nur ohne laufenden Auftrag (die Transaktion
    /// laesst sich nicht abbrechen). Fokus zurueck auf den Ausloeser.
    pub(super) fn close_batch_dialog(&mut self) {
        if self
            .batch
            .dialog
            .as_ref()
            .is_some_and(|d| d.running.is_none())
        {
            self.batch.dialog = None;
            self.batch_focus_return();
        }
    }

    /// Fokus nach dem Batch-Dialog (Spec „Dialoge“, Abschluss-Review R2
    /// app-data 2): auf `batch-apply-open`, wenn er den Dialog oeffnete und
    /// noch bedienbar ist (Auswahl), sonst die aktive Kachel bzw. die
    /// Ueberschrift.
    fn batch_focus_return(&mut self) {
        let knopf = std::mem::take(&mut self.batch.return_button);
        if knopf && !self.library.selection().is_empty() {
            self.focus_wish = Some(crate::ui::ids::BATCH_APPLY_OPEN);
        } else {
            self.focus_library_fallback();
        }
    }

    /// Gesammelte Aktionen aus `ui()` (Dialog, Toast, Auswahlleiste).
    pub(super) fn run_batch_actions(&mut self, now: Millis) {
        if std::mem::take(&mut self.batch.open_wanted) {
            self.batch.from_button = true;
            self.dispatch(cmd::PRESETS_BATCH_APPLY);
            self.batch.from_button = false;
        }
        for a in std::mem::take(&mut self.batch.actions) {
            match a {
                BatchDialogAction::Cancel => self.close_batch_dialog(),
                BatchDialogAction::Confirm => self.confirm_batch(now),
            }
        }
        let out = std::mem::take(&mut self.batch.toast_out);
        if let Some(t) = self.batch.toast.as_mut() {
            t.held = out.held;
        }
        if out.undo {
            self.toast_undo_clicked(now);
        }
    }

    /// „Rückgängig“ im Toast: mit gueltigem Datensatz sofort; steht die
    /// Statusabfrage nach dem Anwenden noch aus, vorgemerkt bis zur Antwort
    /// (sonst bliebe der Klick ohne Wirkung, Abschluss-Review R2 app-data
    /// 5); ohne Datensatz und ohne Abfrage der Fehlertext.
    fn toast_undo_clicked(&mut self, now: Millis) {
        if self.batch.undo.is_some() || self.batch.undo_req.is_some() {
            self.dispatch(cmd::PRESETS_BATCH_UNDO);
        } else if self.batch.status_due.is_some() || self.batch.status_req.is_some() {
            self.batch.undo_wanted = true;
        } else {
            self.batch_notice(UndoError::Stale.text(), now);
        }
    }

    fn confirm_batch(&mut self, now: Millis) {
        let Some(d) = self.batch.dialog.as_ref() else {
            return;
        };
        if !d.can_confirm() {
            return;
        }
        let (Some(preset), ids, groups) = (d.preset, d.ids.clone(), d.groups.clone()) else {
            return;
        };
        let req = self.library.next_req();
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        // Writer beendet: keine Antwort kaeme, der Dialog hinge mit
        // gesperrten Knoepfen (Abschluss-Review Nachlauf app-data 6).
        let angenommen = port.apply_batch(ids, preset, groups, req);
        if let Some(d) = self.batch.dialog.as_mut() {
            if angenommen {
                d.running = Some((req, now));
                d.error = None;
            } else {
                d.error = Some(lumen_catalog::BatchDbError::Busy.text());
            }
        }
    }

    // ----- Rueckgaengig -----

    /// `builtin.presets.batch_undo` (Menue oder Toast). Nimmt der Katalog
    /// den Auftrag nicht an (Writer beendet), bleibt nichts unterwegs, der
    /// Fehlertext kommt als Toast (Abschluss-Review Nachlauf app-data 6).
    pub(super) fn start_batch_undo(&mut self) {
        let req = self.library.next_req();
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        if !port.undo_batch(req) {
            let now = self.clock.now();
            self.batch_notice(UndoError::Busy.text(), now);
            return;
        }
        self.batch.undo_req = Some(req);
        self.batch.toast = None;
    }

    /// Statusabfrage vormerken (Ruling 18: nach `Opened`, `ImagesChanged`,
    /// `ImagesRemoved`, `BatchApplied`, `BatchUndone`; entprellt 100 ms, die
    /// erste Frist gilt).
    fn note_batch_status(&mut self, now: Millis) {
        if self.batch.status_due.is_none() {
            self.batch.status_due = Some(now.saturating_add(STATUS_DEBOUNCE_MS));
        }
    }

    /// Zeit: faellige Statusabfrage, Toast.
    pub(super) fn tick_batch(&mut self, now: Millis) {
        if let Some(t) = self.batch.status_due
            && now >= t
            && self.library.is_open()
            && let Some(port) = self.catalog.as_deref()
        {
            self.batch.status_due = None;
            let req = self.library.next_req();
            // Ohne Annahme (Writer beendet) kommt keine Antwort: nichts
            // vormerken, sonst wartete ein Toast-Klick ewig.
            if port.batch_undo_status(req) {
                self.batch.status_req = Some(req);
            }
        }
        if let Some(t) = self.batch.toast.as_mut()
            && !t.tick(now)
        {
            self.batch.toast = None;
        }
    }

    /// Naechste Frist (Statusabfrage, Toast, Fortschritt).
    pub(super) fn batch_deadline(&self, now: Millis) -> Option<Millis> {
        let toast = self
            .batch
            .toast
            .as_ref()
            .filter(|t| !t.held)
            .map(|t| now.saturating_add(t.remaining_ms));
        let fortschritt = self.batch.dialog.as_ref().and_then(|d| {
            d.running
                .map(|(_, t)| t.saturating_add(batch_apply::PROGRESS_AFTER_MS))
                .filter(|t| *t > now)
        });
        [self.batch.status_due, toast, fortschritt]
            .into_iter()
            .flatten()
            .min()
    }

    /// Katalog-Ereignis vor der Bibliothek ansehen (es geht danach weiter).
    pub(super) fn peek_batch_event(&mut self, e: &CatalogEvent, now: Millis) {
        match e {
            CatalogEvent::Opened(_) => self.note_batch_status(now),
            CatalogEvent::ImagesChanged(ids) => {
                self.note_batch_status(now);
                // Sitzung dieses Bildes: im Editor (bzw. beim Zurueckwechseln)
                // Revision pruefen (`tick_reload`).
                if let Some(s) = self.session.as_mut()
                    && s.image_id.is_some_and(|i| ids.contains(&i))
                {
                    s.catalog_touched = true;
                }
            }
            CatalogEvent::ImagesRemoved(ids) => {
                self.note_batch_status(now);
                if let Some(d) = self.batch.dialog.as_mut() {
                    d.ids.retain(|i| !ids.contains(i));
                }
            }
            _ => {}
        }
    }

    /// Antworten auf Batch-Auftraege.
    pub(super) fn on_batch_event(&mut self, e: CatalogEvent, now: Millis) {
        match e {
            CatalogEvent::BatchApplied { req, outcome } => {
                // Der Datensatz ist neu: ein alter Stand (auch eine Antwort
                // auf eine schon laufende Abfrage) darf nicht mehr gelten,
                // sonst nahme „Rückgängig“ die vorige Anwendung zurueck.
                self.batch.undo = None;
                self.batch.status_req = None;
                self.batch.undo_wanted = false;
                self.note_batch_status(now);
                let Some(d) = self.batch.dialog.as_ref() else {
                    return;
                };
                if d.running.map(|(r, _)| r) != Some(req) {
                    return;
                }
                let total = d.ids.len();
                self.batch.last_applied = Some((outcome.applied, total));
                self.batch.dialog = None;
                let text = batch_apply::applied_text(outcome.applied, total);
                self.batch.toast = Some(Toast::new(text.clone(), true, now));
                self.library.announce(text);
                // Web `setSelected(remaining)` = leer.
                self.library.selection_mut().clear();
                self.selection_changed();
                // Der Knopf ist ohne Auswahl aus: Fokus auf die Kachel.
                self.batch_focus_return();
            }
            CatalogEvent::BatchFailed { req, err } => {
                if let Some(d) = self.batch.dialog.as_mut()
                    && d.running.map(|(r, _)| r) == Some(req)
                {
                    d.running = None;
                    d.error = Some(err.text());
                }
            }
            CatalogEvent::BatchUndoStatus { req, info } => {
                if self.batch.status_req == Some(req) {
                    self.batch.status_req = None;
                    self.batch.undo = info;
                    if self.batch.status_due.is_none()
                        && std::mem::take(&mut self.batch.undo_wanted)
                    {
                        if self.batch.undo.is_some() {
                            self.dispatch(cmd::PRESETS_BATCH_UNDO);
                        } else {
                            self.batch_notice(UndoError::Stale.text(), now);
                        }
                    }
                }
            }
            CatalogEvent::BatchUndone { req, n } => {
                self.note_batch_status(now);
                if self.batch.undo_req == Some(req) {
                    self.batch.undo_req = None;
                    self.batch_notice(batch_apply::undone_text(n), now);
                }
            }
            CatalogEvent::BatchUndoFailed { req, err } => {
                self.note_batch_status(now);
                if self.batch.undo_req == Some(req) {
                    self.batch.undo_req = None;
                    self.batch_notice(err.text(), now);
                }
            }
            _ => {}
        }
    }

    /// Toast ohne Knopf plus Ansage in der aktiven Ansicht.
    fn batch_notice(&mut self, text: String, now: Millis) {
        self.batch.toast = Some(Toast::new(text.clone(), false, now));
        if self.view == MainView::Library {
            self.library.announce(text);
        } else {
            self.announce(text);
        }
    }

    // ----- Zeichnen (nur sammeln) -----

    /// Dialog zeichnen; Aktionen fuer `logic()`.
    pub(super) fn draw_batch_dialog(&mut self, ctx: &egui::Context) {
        let now = self.clock.now();
        let Some(d) = self.batch.dialog.as_mut() else {
            return;
        };
        let aktionen = batch_apply::show(ctx, d, now);
        if d.running.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        if !aktionen.is_empty() {
            for a in aktionen {
                if !self.batch.actions.contains(&a) {
                    self.batch.actions.push(a);
                }
            }
            ctx.request_repaint();
        }
    }

    /// Toast unten mittig in `area` (Bibliothek bzw. Editor ueber der
    /// Werkzeugleiste).
    pub(super) fn draw_batch_toast(&mut self, ui: &mut egui::Ui, area: egui::Rect) {
        let Some(t) = self.batch.toast.as_ref() else {
            return;
        };
        let out = batch_apply::show_toast(ui, area, t);
        if out.undo || out.held != t.held {
            ui.ctx().request_repaint();
        }
        self.batch.toast_out = ToastOutput {
            undo: self.batch.toast_out.undo || out.undo,
            held: out.held,
        };
    }

    // ----- Editor-Sitzung gegenueber dem Katalog -----

    /// Katalog-Stand des offenen Bildes neu anfragen (`catalog_reload`);
    /// `conflict` = nach `EditConflict` (Banner, eigener Stand als
    /// Undo-Schritt).
    pub(super) fn request_reload(&mut self, conflict: bool) {
        let Some(id) = self
            .session
            .as_ref()
            .filter(|s| s.stage == Stage::Editable)
            .and_then(|s| s.image_id)
        else {
            return;
        };
        let req = self.library.next_req();
        if let Some(s) = self.session.as_mut() {
            s.catalog_reload = Some(req);
            s.reload_conflict |= conflict;
        }
        if let Some(port) = self.catalog.as_deref() {
            port.load_edit(id, req);
        }
    }

    /// `logic()`: Katalog-Aenderung des Bildes der Sitzung (Batch,
    /// Rueckgaengig) im Editor bzw. beim Zurueckwechseln in den Editor
    /// pruefen; Neuladen nach dem Ende einer Geste anwenden. Solange eigene
    /// Schreibauftraege unterwegs sind, wartet die Pruefung (ihre Antwort
    /// kaeme sonst vor dem eigenen `EditStored`; ein echter Konflikt kommt
    /// ohnehin als `EditConflict`).
    pub(super) fn tick_reload(&mut self) {
        let frei = self.session.as_ref().is_some_and(|s| {
            s.stage == Stage::Editable
                && s.catalog_touched
                && s.catalog_reload.is_none()
                && s.image_id.is_some_and(|i| {
                    !self.upserts.contains_key(&i) && !self.upsert_retry.contains_key(&i)
                })
        });
        if frei
            && self.view == MainView::Editor
            && let Some(s) = self.session.as_mut()
        {
            s.catalog_touched = false;
            self.request_reload(false);
        }
        if !self.drag
            && let Some(a) = self.session.as_mut().and_then(|s| s.reload_waiting.take())
        {
            // Waehrend der Geste galt ein Zwischenstand als ueberholt; nach
            // dem Loslassen ist es der Endstand (sonst kaeme der nie
            // losgelassene Zwischenwert als Undo-Schritt vor den
            // Katalog-Stand, Abschluss-Review Nachlauf app-data 4).
            if let Some(id) = self.session.as_ref().and_then(|s| s.image_id) {
                self.state.flush();
                let eigen = self.state.to_edit_state();
                self.keep_lost_own(id, wall_ms(), &eigen);
            }
            self.apply_reload(a);
        }
    }

    /// Antwort auf ein Neuladen (`catalog_reload`). Gleiche Revision ohne
    /// Konflikt: nichts zu tun. Waehrend einer Geste wartet sie bis zu deren
    /// Ende; der eigene Stand ist bis dahin als ueberholt abrufbar.
    pub(super) fn on_catalog_reload(&mut self, a: ReloadAnswer) {
        let Some((id, rev)) = self
            .session
            .as_ref()
            .and_then(|s| Some((s.image_id?, s.edit_revision)))
        else {
            return;
        };
        // Nichts Neues: gleiche Revision (z. B. hat nur der eigene Autosave
        // `ImagesChanged` ausgeloest). Batch und Rueckgaengig erhoehen die
        // Revision immer bzw. loeschen die Zeile (0).
        if !a.conflict && a.revision == rev {
            return;
        }
        if self.drag {
            let eigen = self.state.to_edit_state();
            self.keep_lost_own(id, wall_ms(), &eigen);
            if let Some(s) = self.session.as_mut() {
                s.reload_waiting = Some(a);
            }
            return;
        }
        self.apply_reload(a);
    }

    /// Katalog-Stand uebernehmen (Spec „Editor-Sitzung und Revision“): ein
    /// Undo-Schritt, Strg+Z holt den eigenen Stand davor zurueck; neue
    /// Baseline ohne `upsert_edit`; die Revision gilt ab jetzt, die Sitzung
    /// speichert danach wieder normal. Eigene, noch nicht gesendete Staende
    /// verfallen (sie liegen im Verlauf). Banner, wenn ein eigener Stand
    /// ueberholt wurde (Konflikt, ungespeicherte Aenderung, verworfener
    /// Stand). Hat der Katalog eine Zeile, schreibt der Autosave den Stand
    /// als reinen Datei-Auftrag neben das Foto (gestempelt mit der Revision,
    /// `sidecar_resync`): dort lag noch der Stand vor dem Batch bzw. der
    /// abgelehnte eigene (Abschluss-Review R2 app-data 1/4).
    fn apply_reload(&mut self, a: ReloadAnswer) {
        let Some((path, id)) = self
            .session
            .as_ref()
            .and_then(|s| Some((s.path.clone(), s.image_id?)))
        else {
            return;
        };
        let now = self.clock.now();
        // Aenderung aus dem letzten Frame in den Verlauf und den Autosave.
        self.state.flush();
        self.note_edit(now);
        let ungespeichert = self.autosave.get(&path).is_some_and(|e| e.unsaved());
        let eigen = self.state.to_edit_state();
        let start = match &a.state {
            Some(st) => (**st).clone(),
            None => self.default_state_for_open_image(),
        };
        let ueberholt = a.conflict || ungespeichert || self.lost_own.contains_key(&id);
        if ueberholt
            && let Some(alt) = self.lost_own.get(&id).map(|(_, s)| s.clone())
            && alt != eigen
        {
            // Verworfener Stand weicht vom Editor ab: er kommt als eigener
            // Schritt davor (aelteste zuerst).
            self.state.apply_external_edit(alt, CoreMillis(now));
            self.state.flush();
        }
        // Eigener Undo-Schritt (der Verlauf fasst sonst 250 ms zusammen).
        self.state.apply_external_edit(start, CoreMillis(now));
        self.state.flush();
        let neu = self.state.to_edit_state();
        let zeile = a.revision > 0 && a.state.is_some();
        if let Some(e) = self.autosave.entry(&path) {
            if zeile {
                e.rewrite(&neu);
            } else {
                // Keine Zeile (Rueckgaengig): die Batch-Datei loescht der
                // Katalog (`SidecarObsolete`), nichts zu schreiben.
                e.set_baseline(&neu);
            }
        }
        if zeile {
            self.sidecar_resync.insert(
                id,
                lumen_catalog::EditVersion {
                    revision: a.revision,
                    edit_hash: lumen_catalog::edit_hash::edit_hash(&neu),
                },
            );
        } else {
            self.sidecar_resync.remove(&id);
        }
        let verworfen = self.discard_own_queue(id, a.revision);
        self.lost_own.remove(&id);
        // Lupe aus dem Editor zeigt den neuen Stand (N7 Task 15).
        self.loupe_follow_editor(id, &neu);
        if let Some(s) = self.session.as_mut() {
            s.catalog_edit = CatalogEdit::Loaded {
                state: a.state,
                sidecar: a.sidecar,
            };
            s.edit_revision = a.revision;
        }
        if (ueberholt || verworfen) && neu != eigen {
            self.set_banner(Banner::new(
                BannerKind::Conflict,
                strings::EDIT_RELOADED_CONFLICT,
                true,
            ));
        } else {
            self.announce(strings::HISTORY_PRESET_FROM_LIBRARY.to_owned());
        }
        self.dirty = true;
    }

    /// Wartende und liegengebliebene eigene Staende von `id` verwerfen (nie
    /// senden): der Katalog-Stand (`revision`) gilt, der eigene liegt im
    /// Verlauf. Ihre Dateien meldet die App mit `revision` (der Writer
    /// stempelt nur einen gleichen Stand, sonst Neuversuch bzw. Loeschen,
    /// Abschluss-Review R2 app-data 1).
    fn discard_own_queue(&mut self, id: ImageId, revision: i64) -> bool {
        let mut tickets = Vec::new();
        if let Some(l) = self.upserts.get_mut(&id)
            && let Some(w) = l.waiting.take()
        {
            tickets.push(w.ticket);
        }
        if let Some(p) = self.upsert_retry.remove(&id) {
            tickets.push(p.ticket);
            self.clear_write_notice_if_settled();
        }
        let verworfen = !tickets.is_empty();
        for t in tickets {
            self.stamp_stored(t, revision);
        }
        verworfen
    }

    /// Beim Bearbeitbar-Werden: ein beim Oeffnen verworfener eigener Stand
    /// (Katalog gewann, Task 11) wird als Undo-Schritt vor den Katalog-Stand
    /// gelegt, mit Banner; danach ist der Eintrag leer.
    pub(super) fn offer_lost_own(&mut self) {
        let Some(id) = self.session.as_ref().and_then(|s| s.image_id) else {
            return;
        };
        let Some((_, eigen)) = self.lost_own.remove(&id) else {
            return;
        };
        let katalog = self.state.to_edit_state();
        if eigen == katalog {
            return;
        }
        let now = CoreMillis(self.clock.now());
        self.state.apply_edit_state(eigen);
        self.state.apply_external_edit(katalog, now);
        self.state.flush();
        self.set_banner(Banner::new(
            BannerKind::Conflict,
            strings::EDIT_RELOADED_CONFLICT,
            true,
        ));
        self.dirty = true;
    }

    /// Writer-Fehler beim Speichern einer Bearbeitung (`EditFailed`):
    /// Banner im Editor (offenes Bild) bzw. Hinweis in der Bibliothek.
    pub(super) fn show_edit_failed(&mut self, id: ImageId) {
        let offen = self.session.as_ref().and_then(|s| s.image_id) == Some(id);
        if offen && self.view == MainView::Editor {
            self.set_banner(Banner::new(
                BannerKind::CatalogWrite,
                strings::EDIT_CATALOG_WRITE_FAILED,
                true,
            ));
        } else {
            self.library_notice = Some(Banner::new(
                BannerKind::CatalogWrite,
                strings::EDIT_CATALOG_WRITE_FAILED,
                true,
            ));
        }
    }

    /// Ein Stand von `id` ist gespeichert: sein Schreibfehler-Banner ist
    /// erledigt. Der Hinweis der Bibliothek gilt allen Bildern: er bleibt,
    /// solange noch ein Stand nach einem Writer-Fehler liegt
    /// (`upsert_retry`, Abschluss-Review Nachlauf app-data 2).
    pub(super) fn clear_edit_failed(&mut self, id: ImageId) {
        if self.session.as_ref().and_then(|s| s.image_id) == Some(id) {
            self.remove_banner(BannerKind::CatalogWrite);
        }
        self.clear_write_notice_if_settled();
    }

    /// Hinweis „Katalog-Schreibfehler“ der Bibliothek weg, sobald kein Stand
    /// nach einem Writer-Fehler mehr liegt. Jeder Weg, der `upsert_retry`
    /// leert, ruft das: Speichern (`clear_edit_failed`), Verwerfen
    /// (`drop_unconfirmed`, `discard_own_queue`) und Katalog neu bzw.
    /// wiederhergestellt (`forget_catalog_writes`), sonst bliebe der Hinweis
    /// bis zum naechsten fremden Speichern (Abschluss-Review Nachlauf 2
    /// app-data 4). Ein schon neu gesendeter Stand liegt nicht mehr in
    /// `upsert_retry`: scheitert er wieder, kommt der Hinweis neu.
    pub(super) fn clear_write_notice_if_settled(&mut self) {
        if self.upsert_retry.is_empty()
            && self
                .library_notice
                .as_ref()
                .is_some_and(|b| b.kind == BannerKind::CatalogWrite)
        {
            self.library_notice = None;
        }
    }
}

/// Wandzeit in ms (Zeitstempel ueberholter Staende).
fn wall_ms() -> i64 {
    crate::io_worker::unix_ms()
}

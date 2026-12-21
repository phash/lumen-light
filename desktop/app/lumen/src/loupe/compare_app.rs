//! Verdrahtung des Vergleichs in `LumenApp` (Teilmodul von `app`, Plan N7
//! Task 7). Gleiche Bildquellen wie die Lupe (`loupe_app`): Sofortbild aus
//! Kachel-LRU und eigenem `ThumbIo`, Decode beider Bilder in einem Auftrag an
//! `lumen-loupe-open`, Upload auf `lumen-loupe-prep`, Live-Bild in den
//! festen Plaetzen `Loupe(0)`/`Loupe(1)`. Kein Zoom, keine Nachbarn, kein
//! Vorschaubild-Auffrischen. Speicherbudget wie die Lupe: hoechstens eine
//! GPU-Quelle zugleich, nach dem Render frei (der CPU-Proxy bleibt), ein
//! Develop je Frame. Alle Arbeit in `logic()` (`tick_compare`), `ui()`
//! merkt nur `LoupeReq`s vor. Schaerfe (Task 7c): Messung nach sigma wie in
//! der Lupe, Overlay je Bild mit derselben absoluten Farbskala.

use std::sync::Arc;

use lumen_catalog::ImageId;
use lumen_core::library::compare::compare_pair;
use lumen_core::library::loupe::NavDir;
use lumen_core::library::meta::ImageMetaPatch;

use super::LumenApp;
use super::loupe_app::embedded_instant;
use crate::loupe::compare::{COMPARE_SLOTS, CompareReturn, CompareTrigger, CompareView};
use crate::loupe::open::WindowEntry;
use crate::loupe::{EditWait, LoupeImage, LoupeOpenEvent, LoupePrepJob, LoupeReq, Reach};
use crate::render::{PrepareJob, Renderer};
use crate::strings;
use crate::ui::ids;
use crate::ui::library_compare::{self, CompareAction, CompareModel, PaneModel};

impl<R: Renderer> LumenApp<R> {
    /// Offener Vergleich (Tests).
    pub fn library_compare(&self) -> Option<&CompareView> {
        self.compare.as_ref()
    }

    /// Genau zwei ausgewaehlte Bilder in der Ergebnisliste, in
    /// Anzeige-Reihenfolge (`compare_pair`).
    pub(super) fn compare_pair_ids(&self) -> Option<(i64, i64)> {
        let order = self.library.order();
        compare_pair(&order, self.library.selection())
    }

    /// `builtin.library.compare_open`: mit Paar den Vergleich oeffnen, sonst
    /// „Zum Vergleichen genau zwei Bilder auswählen“ ansagen (Spec
    /// „Tastenbelegung“, Taste C). Gibt die GPU-Mittel des Editors frei.
    pub(super) fn open_compare(&mut self, trigger: CompareTrigger) {
        if self.compare.is_some() || self.loupe.is_some() || self.catalog.is_none() {
            return;
        }
        let Some((a, b)) = self.compare_pair_ids() else {
            self.library.announce(strings::COMPARE_NEED_TWO.to_owned());
            return;
        };
        let ret = match trigger {
            CompareTrigger::Button => CompareReturn::OpenButton,
            CompareTrigger::Command => self
                .library
                .active()
                .map_or(CompareReturn::Nothing, CompareReturn::Image),
        };
        self.release_editor_gpu_for_overlay();
        self.release_session_full(false);
        for s in COMPARE_SLOTS {
            self.renderer.drop_slot(s);
        }
        let mut bild = |id: i64, k: usize| {
            self.loupe_gen += 1;
            LoupeImage::new(id, self.loupe_gen, COMPARE_SLOTS[k])
        };
        let images = [bild(a, 0), bild(b, 1)];
        self.compare = Some(CompareView {
            images,
            ret,
            focus_close: true,
        });
        self.compare_pickers = Default::default();
        self.loupe_sent = None;
        self.loupe_thumb_log.clear();
        for id in [a, b] {
            self.loupe_new_image(id);
        }
        self.compare_request_window();
    }

    /// Vergleich schliessen: Decodes abbrechen, Plaetze frei; mit `focus`
    /// zurueck auf den Ausloeser (`compare-open` bzw. die Kachel/Zeile des
    /// beim Oeffnen aktiven Bildes).
    pub fn close_compare(&mut self, focus: bool) {
        let Some(c) = self.compare.take() else {
            return;
        };
        for i in &c.images {
            self.loupe_open.cancel(i.id);
        }
        drop(self.loupe_open.poll());
        for s in COMPARE_SLOTS {
            self.renderer.drop_slot(s);
        }
        self.loupe_prep_prune();
        self.drop_loupe_io();
        self.loupe_thumb_retry.clear();
        self.loupe_sent = None;
        self.trim_heap();
        if !focus {
            return;
        }
        match c.ret {
            CompareReturn::OpenButton => {
                self.library
                    .request_widget_focus(ids::COMPARE_OPEN.to_owned());
            }
            CompareReturn::Image(id) => {
                self.library.set_active(id);
                if let Some(i) = self.library.index_of(id)
                    && let Some(s) = self.library.scroll_to_show(i)
                {
                    self.library.request_scroll(s);
                }
                self.library.request_focus(id);
            }
            CompareReturn::Nothing => {
                self.library
                    .request_widget_focus(ids::LIBRARY_HEADING.to_owned());
            }
        }
    }

    /// Je `logic()` bei offenem Vergleich (aus `tick_loupe`): Liste, Zeilen,
    /// Decode-Ereignisse, Vorschaubilder, Live-Bild.
    pub(super) fn tick_compare(&mut self, ctx: &egui::Context) {
        // Ein Bild nicht mehr in der Liste (Entfernen, Neuladen): schliessen.
        let liste = self.library.ids();
        let weg = self
            .compare
            .as_ref()
            .is_some_and(|c| c.ids().iter().any(|id| !liste.contains(&ImageId(*id))));
        if weg {
            self.close_compare(false);
            self.library
                .request_widget_focus(ids::LIBRARY_HEADING.to_owned());
            return;
        }
        self.compare_rows();
        self.compare_decode_events(ctx);
        self.loupe_cache_thumbs(ctx);
        let gerendert = self.compare_render();
        self.compare_overlays();
        let Some(c) = self.compare.as_ref() else {
            return;
        };
        // Ein Develop je Frame: das andere Bild kommt im naechsten Frame.
        if gerendert {
            ctx.request_repaint();
        }
        // Warten auf Decode, Upload oder Edit; nie fuer gescheiterte oder
        // unerreichbare Bilder.
        let wartet = |i: &LoupeImage| {
            i.decoding
                || i.uploading
                || (!i.live
                    && i.failed.is_none()
                    && !i.gpu_failed
                    && matches!(i.reach, Reach::Ok { .. } | Reach::Unknown))
        };
        if c.images.iter().any(wartet) {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// Neue Zeilen: erste Zeile = Erreichbarkeit, Edit-Auftrag, Decode;
    /// anderer `edit_hash` = Edit neu lesen (das Live-Bild bleibt bis zum
    /// neuen Render stehen); Erreichbarkeit geaendert = neuer Auftrag.
    fn compare_rows(&mut self) {
        let Some(c) = self.compare.as_ref() else {
            return;
        };
        let neu: Vec<(bool, bool, lumen_catalog::schema::ImageRow)> = c
            .images
            .iter()
            .filter_map(|i| {
                let row = self.library.rows.peek(ImageId(i.id))?;
                let alt = i.row.as_ref();
                (alt != Some(row)).then(|| {
                    (
                        alt.is_none(),
                        alt.is_some_and(|a| a.edit_hash != row.edit_hash),
                        row.clone(),
                    )
                })
            })
            .collect();
        let mut fenster = false;
        for (erste, edit_neu, row) in neu {
            if erste {
                self.loupe_row(row);
                fenster = true;
                continue;
            }
            let reach = self.loupe_reach(&row);
            let req = if edit_neu { self.library.next_req() } else { 0 };
            let id = row.id;
            let own = if edit_neu {
                self.loupe_own_for(id)
            } else {
                None
            };
            let Some(i) = self.compare.as_mut().and_then(|c| c.image_mut(id.0)) else {
                continue;
            };
            i.row = Some(row);
            if edit_neu {
                i.edit = EditWait::Waiting(req);
                i.own = own;
                if let Some(port) = self.catalog.as_deref() {
                    port.read_edit(id, req);
                }
            }
            if i.reach != reach {
                i.reach = reach;
                fenster = true;
            }
        }
        if fenster {
            self.compare_request_window();
        }
    }

    /// Auftrag an `lumen-loupe-open`: beide Bilder (Anzeige-Reihenfolge),
    /// soweit Zeile da und Datei erreichbar; nur bei Aenderung.
    fn compare_request_window(&mut self) {
        let Some(c) = self.compare.as_mut() else {
            return;
        };
        let eintrag = |i: &LoupeImage| -> Option<WindowEntry> {
            let row = i.row.as_ref()?;
            match i.reach {
                Reach::Ok { no_mmap } => Some((i.id, row.path.clone(), no_mmap)),
                _ => None,
            }
        };
        let fenster: [Option<WindowEntry>; 3] =
            [eintrag(&c.images[0]), eintrag(&c.images[1]), None];
        // Bild ohne Eintrag (Datei fehlt, Laufwerk offline): der Thread
        // verwirft dessen Decode ohne Ereignis, also wartet es nicht mehr.
        for (i, e) in c.images.iter_mut().zip(&fenster) {
            i.decoding = e.is_some() && i.proxy.is_none() && i.failed.is_none();
        }
        let neu = (fenster, NavDir::Forward);
        if self.loupe_sent.as_ref() == Some(&neu) {
            return;
        }
        self.loupe_gen += 1;
        self.loupe_open
            .request(neu.0.clone(), NavDir::Forward, self.loupe_gen);
        self.loupe_sent = Some(neu);
    }

    /// Decode-Ereignisse fuer die beiden Bilder (aeltere Generationen
    /// verworfen). `Full` liefert nur das volle Rauschmodell (kein Zoom, das
    /// Vollbild wird nicht behalten).
    fn compare_decode_events(&mut self, ctx: &egui::Context) {
        for e in self.loupe_open.poll() {
            let Some(c) = self.compare.as_mut() else {
                break;
            };
            let Some(i) = c
                .images
                .iter_mut()
                .find(|i| i.id == e.id() && e.generation() >= i.generation)
            else {
                continue;
            };
            match e {
                LoupeOpenEvent::Preview {
                    width,
                    height,
                    rgba,
                    ..
                } => {
                    if i.instant.is_none() && width > 0 && height > 0 {
                        i.instant = Some(embedded_instant(ctx, width, height, &rgba));
                    }
                }
                LoupeOpenEvent::Editable { proxy, meta, .. } => {
                    i.meta = Some(meta);
                    i.decoding = false;
                    i.proxy = Some(proxy);
                    if i.installed {
                        self.renderer.release_slot_source(i.slot);
                    }
                    i.installed = false;
                    i.uploading = false;
                    // Neuer Proxy: neu entwickeln, auch nach einem GPU-Fehler.
                    i.rendered = None;
                    i.gpu_failed = false;
                }
                LoupeOpenEvent::Full { full, .. } => {
                    i.full_seen = true;
                    // Fuer die Schaerfemessung nach sigma (Task 7c); sonst
                    // wird `Full` im Vergleich nicht behalten.
                    if !i.sharp.sent {
                        i.sharp.full = Some(Arc::clone(&full));
                    }
                    let job = LoupePrepJob {
                        slot: i.slot,
                        generation: i.generation,
                        job: PrepareJob::Noise {
                            generation: i.generation,
                            image: Arc::clone(&full),
                        },
                    };
                    if let Err(e) = self.loupe_prep.send(job) {
                        eprintln!("lumen: Vergleich Rauschschaetzung: {e}");
                    }
                }
                LoupeOpenEvent::Failed { err, .. } => {
                    i.decoding = false;
                    i.failed = Some(err);
                }
            }
        }
    }

    /// Proxy eines Bildes hochladen, wenn keine andere Vergleichs-Quelle auf
    /// der GPU liegt oder unterwegs ist.
    fn compare_upload(&mut self, k: usize) {
        let Some(c) = self.compare.as_mut() else {
            return;
        };
        if c.images.iter().any(|i| i.installed || i.uploading) {
            return;
        }
        let nur_quelle = self.renderer.slot_texture(c.images[k].slot).is_some();
        let i = &mut c.images[k];
        if i.gpu_failed {
            return;
        }
        let Some(proxy) = i.proxy.as_ref() else {
            return;
        };
        let outputs = Self::slot_outputs(i, proxy, nur_quelle);
        let job = LoupePrepJob {
            slot: i.slot,
            generation: i.generation,
            job: PrepareJob::Proxy {
                generation: i.generation,
                proxy: Arc::clone(proxy),
                drag_edge: 0,
                denoise_drag_edge: 0,
                outputs,
            },
        };
        i.uploading = true;
        if let Err(e) = self.loupe_prep.send(job) {
            i.uploading = false;
            eprintln!("lumen: Vergleich hochladen: {e}");
        }
    }

    /// Hoechstens ein Develop je Frame (links zuerst): sobald Proxy und
    /// Edit-Stand da sind und sich etwas geaendert hat; danach die GPU-Quelle
    /// frei. `true` = in diesem Frame entwickelt.
    fn compare_render(&mut self) -> bool {
        for k in 0..2 {
            let Some(c) = self.compare.as_ref() else {
                return false;
            };
            let i = &c.images[k];
            let Some((stand, p)) = Self::loupe_stand(i) else {
                continue;
            };
            if !Self::loupe_needs_render(i, &stand, &p) {
                continue;
            }
            if !i.installed {
                self.compare_upload(k);
                continue;
            }
            let (slot, voll) = (i.slot, i.noise_full);
            let fehler = self.renderer.render_slot(slot, &p).err();
            self.renderer.release_slot_source(slot);
            if let Some(e) = &fehler {
                eprintln!("lumen: Vergleich rendern: {e}");
            }
            if let Some(i) = self.compare.as_mut().map(|c| &mut c.images[k]) {
                i.live |= fehler.is_none();
                // Kein neuer Versuch bis zum naechsten Proxy.
                i.gpu_failed |= fehler.is_some();
                i.installed = false;
                i.rendered = Some(stand);
                i.rendered_full_noise = voll;
            }
            if fehler.is_some_and(|e| e.oom) {
                self.loupe_shown_oom();
            }
            return true;
        }
        false
    }

    /// Aktion aus dem Vergleichs-Frame (in `logic()`).
    pub(super) fn on_compare_action(&mut self, a: CompareAction) {
        let patch = match a {
            CompareAction::Close => {
                self.dispatch(lumen_core::editor::keys::cmd::COMPARE_CLOSE);
                return;
            }
            CompareAction::SharpnessCycle => {
                self.dispatch(lumen_core::editor::keys::cmd::LOUPE_SHARPNESS_CYCLE);
                return;
            }
            CompareAction::Edit(id) => {
                self.compare_edit(id);
                return;
            }
            CompareAction::Rate(_, r) => ImageMetaPatch {
                rating: Some(r),
                ..ImageMetaPatch::default()
            },
            CompareAction::Flag(_, f) => ImageMetaPatch {
                flag: Some(f),
                ..ImageMetaPatch::default()
            },
            CompareAction::Label(_, l) => ImageMetaPatch {
                color_label: Some(l),
                ..ImageMetaPatch::default()
            },
        };
        let id = match a {
            CompareAction::Rate(id, _)
            | CompareAction::Flag(id, _)
            | CompareAction::Label(id, _) => id,
            CompareAction::Close | CompareAction::Edit(_) | CompareAction::SharpnessCycle => {
                return;
            }
        };
        // Nur Bilder des Vergleichs, eigene Bewertung je Bild (N6-Pfad,
        // optimistisch, Ansage, XMP nach N6 O1 = b).
        if self
            .compare
            .as_ref()
            .is_some_and(|c| c.image(id.0).is_some())
        {
            self.library_set_meta(vec![id], patch);
            self.loupe_interaction();
        }
    }

    /// „Bearbeiten“: Vergleich zu, Editor mit diesem Bild.
    fn compare_edit(&mut self, id: ImageId) {
        let erreichbar = self
            .compare
            .as_ref()
            .and_then(|c| c.image(id.0))
            .is_some_and(|i| matches!(i.reach, Reach::Ok { .. }));
        if !erreichbar {
            return;
        }
        self.close_compare(false);
        self.library.set_active(id);
        self.open_catalog_image(id);
    }

    /// Zeichnet den Vergleich (nur `ui()`); Aktionen gehen als `LoupeReq` an
    /// `logic()`. Bereich unter Menueleiste und Reitern (N11).
    pub(super) fn draw_compare(&mut self, ui: &mut egui::Ui) {
        let Some(c) = self.compare.as_ref() else {
            return;
        };
        let pane = |i: &LoupeImage| {
            let image = if i.live {
                self.renderer.slot_texture(i.slot)
            } else {
                None
            }
            .or_else(|| i.instant.as_ref().map(|x| (x.tex.id(), x.size)));
            let hint = match i.reach {
                Reach::Missing => Some(strings::LOUPE_FILE_MISSING),
                Reach::Offline => Some(strings::LOUPE_OFFLINE),
                Reach::Ok { .. } | Reach::Unknown => None,
            };
            let placeholder = match (&i.failed, i.reach) {
                (Some(err), _) => format!("{} {err}", strings::LOUPE_UNREADABLE),
                (None, Reach::Missing) => strings::LOUPE_MISSING_NO_PREVIEW.to_owned(),
                _ => strings::LOUPE_NO_PREVIEW.to_owned(),
            };
            let edit_off = match i.reach {
                Reach::Ok { .. } => None,
                Reach::Missing => Some(strings::LOUPE_FILE_MISSING),
                Reach::Offline => Some(strings::LOUPE_OFFLINE),
                Reach::Unknown => Some(strings::LOUPE_NO_PREVIEW),
            };
            PaneModel {
                id: ImageId(i.id),
                file_name: i
                    .row
                    .as_ref()
                    .map(|r| r.file_name.clone())
                    .unwrap_or_default(),
                image,
                stale: i.stale(),
                placeholder,
                hint,
                meta: i.row.as_ref().map(|r| r.meta),
                edit_off,
                overlay: self.overlay_for(i),
            }
        };
        let announce = self.library.announcement().to_owned();
        let model = CompareModel {
            panes: [pane(&c.images[0]), pane(&c.images[1])],
            announce: &announce,
            focus_close: c.focus_close,
            sharpness: self.sharpness,
        };
        let out = library_compare::show(ui, &model, &mut self.compare_pickers);
        if out.pane_px > 0 {
            self.compare_px = out.pane_px;
        }
        if out.focused
            && let Some(c) = self.compare.as_mut()
        {
            c.focus_close = false;
        }
        // Nur merken: ausgefuehrt in `logic()` (`tick_loupe`).
        self.loupe_reqs
            .extend(out.actions.into_iter().map(LoupeReq::CompareAction));
    }

    /// Ausloeser „Vergleichen“ der Auswahlleiste: Befehl ueber den Bus,
    /// Fokus-Rueckgabe auf den Knopf.
    pub(super) fn compare_from_button(&mut self) {
        self.compare_trigger = Some(CompareTrigger::Button);
        if self
            .dispatch(lumen_core::editor::keys::cmd::LIBRARY_COMPARE_OPEN)
            .is_none()
        {
            self.compare_trigger = None;
        }
    }
}

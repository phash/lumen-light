//! Verdrahtung der Lupe in `LumenApp` (Teilmodul von `app`, damit es die
//! Felder der App lesen darf). Alle Arbeit laeuft in `logic()`
//! (`tick_loupe`); `draw_loupe`, Kachel-Aktionen und `dispatch` merken sich
//! nur eine `LoupeReq`. Task 5: Fenster mit Nachbarn (`loupe_sync`),
//! Vorab-Entwickeln (`loupe_prefetch`), Rauschmodell aus `Full`. Task 6:
//! 1:1-Zoom (`loupe_zoom_tick`, Kachel ueber `RenderSlot::Tile`). Task 7:
//! der Vergleich (`compare_app`) teilt Decode, Upload, Vorschaubild-Lesen
//! und Edit-Lesen; die Wege hier finden seine Bilder ueber
//! `overlay_image_mut`. Task 7c: Schaerfemessung nach sigma
//! (`sharp_request`), Overlay je Platz nur bei Bedarf (`loupe_overlays`,
//! Nachbarn in Vorab-Frames), Kachel-Maske im Zoom.

use std::sync::Arc;

use lumen_catalog::schema::ImageRow;
use lumen_catalog::{EditRow, ImageId, VolumeKind};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::EditorState;
use lumen_core::editor::view_window::zoom_tile_plan;
use lumen_core::library::loupe::{ListChange, LoupeState};
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::library::view_prefs::LibraryView;
use lumen_core::library::zoom::{CENTER_ANCHOR, ZoomAnchor};
use lumen_gpu::{DevelopParams, RenderRef, denoise_active, output_size, source_window};

use super::LumenApp;
use crate::catalog_bridge::thumb_io::ThumbIo;
use crate::clock::Millis;
use crate::loupe::compare::CompareView;
use crate::loupe::open::WindowEntry;
use crate::loupe::prefetch;
use crate::loupe::sharpness::{self, OverlayKey, SharpFail, SharpnessView};
use crate::loupe::ui::{self as loupe_ui, LoupeAction, LoupeModel, ZoomModel};
use crate::loupe::zoom::{OomStage, TileKey, ZoomView, layout, upscaled_total};
use crate::loupe::{
    CURRENT_SLOT, EditWait, Instant, InstantSource, LoupeImage, LoupeOpenEvent, LoupePrep,
    LoupePrepJob, LoupeReq, LoupeView, NEIGHBOR_SLOTS, OpenedFrom, Reach, THUMB_REFRESH_MS,
    sidecar_text,
};
use crate::params::params_for_state;
use crate::render::{
    PrepareJob, PreparedKind, PreparedValue, ProxyOutputs, RenderSlot, Renderer, denoise_drag_edge,
};
use crate::strings;
use crate::thumb_jobs::EditorThumbReq;
use crate::ui::ids;

/// Runden je `take_loupe_reqs` (heute ist die laengste Kette 3: Aktion ->
/// Befehl -> `EnterEditor`).
const LOUPE_REQ_ROUNDS: usize = 8;

/// Alle Plaetze, die die Lupe belegen kann (aktuell, zwei Nachbarn, Kachel).
const LOUPE_SLOTS: [RenderSlot; 4] = [
    RenderSlot::Loupe(0),
    RenderSlot::Loupe(1),
    RenderSlot::Loupe(2),
    RenderSlot::Tile,
];

/// Bild mit dieser ID in der offenen Lupe bzw. im offenen Vergleich (es ist
/// hoechstens eins von beiden offen). Ueber die Felder statt `&mut self`,
/// damit der Renderer daneben ausleihbar bleibt.
pub(super) fn overlay_image_mut<'a>(
    loupe: &'a mut Option<LoupeView>,
    compare: &'a mut Option<CompareView>,
    id: i64,
) -> Option<&'a mut LoupeImage> {
    match (loupe.as_mut(), compare.as_mut()) {
        (Some(v), _) => v.image_mut(id),
        (None, Some(c)) => c.image_mut(id),
        (None, None) => None,
    }
}

/// Sofortbild aus der eingebetteten Vorschau des Decodes.
pub(super) fn embedded_instant(
    ctx: &egui::Context,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Instant {
    let tex = ctx.load_texture(
        "lumen-loupe-embedded",
        egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], rgba),
        egui::TextureOptions::LINEAR,
    );
    Instant {
        tex,
        size: [width, height],
        source: InstantSource::Embedded,
        kind: None,
        edit_hash: None,
        is_1600: false,
    }
}

impl<R: Renderer> LumenApp<R> {
    /// Ist die Lupe offen?
    pub fn loupe_is_open(&self) -> bool {
        self.loupe.is_some()
    }

    /// Zustand der offenen Lupe (Tests).
    pub fn loupe(&self) -> Option<&LoupeView> {
        self.loupe.as_ref()
    }

    /// Ziel von `builtin.library.loupe_open`: das aktive Bild, sonst das
    /// erste der Liste.
    pub(super) fn loupe_target(&self) -> Option<ImageId> {
        self.library
            .active()
            .filter(|a| self.library.index_of(*a).is_some())
            .or_else(|| self.library.ids().first().copied())
    }

    /// Ansage in `library-announce` (gleicher Text zweimal: siehe
    /// `LibraryState::announce`).
    pub(super) fn loupe_announce(&mut self, text: String) {
        self.library.announce(text);
    }

    /// Lupe auf `id` oeffnen (Knopf, Doppelklick, Befehl). Gibt die
    /// GPU-Mittel des Editors frei (Spec „Speicherbudget“).
    pub fn open_loupe(&mut self, id: ImageId, from: OpenedFrom) {
        let ids: Vec<i64> = self.library.ids().iter().map(|i| i.0).collect();
        self.open_loupe_in(id, from, ids, false);
    }

    /// Lupe auf `id` in der Liste `ids` oeffnen; `fixed` = eigene Liste,
    /// die der Bibliothek nicht folgt (Task 15: Bild des Editors steht
    /// nicht im Ergebnis). `false`, wenn nichts geoeffnet wurde.
    fn open_loupe_in(&mut self, id: ImageId, from: OpenedFrom, ids: Vec<i64>, fixed: bool) -> bool {
        if self.loupe.is_some() || self.compare.is_some() || self.catalog.is_none() {
            return false;
        }
        let Some(state) = LoupeState::open(&ids, id.0, from == OpenedFrom::Key) else {
            return false;
        };
        if !fixed {
            self.library.set_active(id);
        }
        self.release_editor_gpu_for_overlay();
        self.release_session_full(true);
        let now = self.clock.now();
        // Platzhalter-Eintrag: `loupe_show` legt das aktuelle Bild mit
        // eigener Generation an (ID 0 gibt es im Katalog nicht).
        let mut v = LoupeView::new(state, from, 0, now);
        v.img.id = 0;
        v.focus_close = true;
        v.fixed_list = fixed;
        self.loupe = Some(v);
        self.loupe_ids = ids;
        self.loupe_picker = Default::default();
        self.loupe_sent = None;
        self.loupe_thumb_log.clear();
        self.loupe_show();
        // Das `Full` der Sitzung lebt ab der Uebergabe nur noch, solange die
        // Lupe es haelt; bis dahin haelt `session_full_hold` es (auch wenn die
        // Zeile des Bildes erst nachkommt, `loupe_release_hold`).
        self.loupe_release_hold();
        true
    }

    /// `session_full_hold` freigeben, sobald die Uebergabe erledigt ist bzw.
    /// keine mehr kommt: das Bild der Sitzung steht nicht (mehr) im Fenster
    /// der Lupe, oder seine Zeile ist da (dann hat `loupe_request_window` es
    /// bereitgestellt oder es ist nicht lesbar). Abschluss-Review R1: fehlt
    /// die Zeile noch (RowCache), wartet die Uebergabe auf sie.
    pub(crate) fn loupe_release_hold(&mut self) {
        if self.session_full_hold.is_none() {
            return;
        }
        let sid = self.session.as_ref().and_then(|s| s.image_id);
        let wartet = sid.is_some_and(|sid| {
            self.loupe
                .as_ref()
                .and_then(|v| v.image(sid.0))
                .is_some_and(|i| i.row.is_none() && i.failed.is_none())
        });
        if !wartet {
            self.session_full_hold = None;
        }
    }

    /// `Full` der Sitzung kam bei offener Lupe (`LoaderEvent::Full`): steht
    /// ihr Bild im Fenster und hat sein Lupen-Decode noch kein `Full`, geht
    /// es an `lumen-loupe-open` (ersetzt einen laufenden Decode, Abschluss-
    /// Review R1), danach gibt die Sitzung es ab (Ruling A).
    pub(crate) fn loupe_on_session_full(&mut self) {
        self.release_session_full(true);
        let ziel = self
            .session
            .as_ref()
            .and_then(|s| s.image_id)
            .and_then(|sid| {
                let i = self.loupe.as_ref()?.image(sid.0)?;
                let frei =
                    !i.full_seen && i.failed.is_none() && matches!(i.reach, Reach::Ok { .. });
                frei.then(|| i.row.as_ref().map(|r| (sid.0, r.path.clone())))?
            });
        if let Some((id, path)) = ziel
            && let Some((full, meta)) = self.session_full_for(id, &path)
        {
            self.loupe_open.provide(id, path, full, meta);
            self.loupe_counters.session_full_provided += 1;
        }
        self.loupe_release_hold();
    }

    /// `builtin.view.loupe_1to1` (Task 15, Spec „Editor: Zoom ab 100 %“):
    /// Autosave flushen, Lupe am Bild des Editors oeffnen (Liste = Ergebnis
    /// der Bibliothek, wenn das Bild darin steht, sonst nur dieses Bild),
    /// sofort 1:1 mit dem Anker = Mitte des sichtbaren Ausschnitts in
    /// Ausgabe-UV. Die Lupe zeigt den Stand des Editors, auch solange sein
    /// Upsert unbestaetigt ist; die Undo-Historie bleibt unberuehrt.
    pub(super) fn loupe_from_editor(&mut self) {
        let Ok(id) = self.loupe_1to1_target() else {
            return;
        };
        if self.loupe.is_some() || self.compare.is_some() || self.catalog.is_none() {
            return;
        }
        let anker = self.editor_visible_anchor();
        // Vor `Editable` haelt der Editor noch den Standardstand (der
        // Katalog-Edit liegt erst in `CatalogEdit::Loaded`): dann nichts
        // flushen, die Lupe zeigt den Katalog-Stand wie aus der Bibliothek
        // (Fix-Runde 1, Important 1).
        let bearbeitbar = self
            .session
            .as_ref()
            .is_some_and(|s| s.stage == crate::session::Stage::Editable);
        let stand = if bearbeitbar {
            self.flush_editor_edits(self.clock.now());
            Some(self.state.to_edit_state())
        } else {
            None
        };
        let in_liste = self.library.index_of(id).is_some();
        let ids = if in_liste {
            self.library.ids().iter().map(|i| i.0).collect()
        } else {
            vec![id.0]
        };
        self.loupe_own = stand.map(|s| (id.0, s));
        if !self.open_loupe_in(id, OpenedFrom::Editor, ids, !in_liste) {
            self.loupe_own = None;
            return;
        }
        self.loupe_set_zoom(Some(anker));
    }

    /// GPU-Mittel des Editors freigeben, solange Lupe oder Vergleich offen
    /// sind (Spec „Speicherbudget“); der Neuaufbau folgt beim Wechsel in den
    /// Editor (`rebuild_editor_gpu`).
    pub(super) fn release_editor_gpu_for_overlay(&mut self) {
        if !self.editor_gpu_released {
            self.renderer.release_editor_gpu();
            self.editor_gpu_released = true;
            self.last_render = None;
            if let Some(s) = self.session.as_mut() {
                s.proxy_installed = false;
                // Statistik-Readback der Smart-Suggestion ist verworfen:
                // nach dem Neuaufbau neu anfragen.
                if s.suggest == crate::session::SuggestPhase::Reading {
                    s.suggest = crate::session::SuggestPhase::Waiting;
                }
            }
        }
    }

    /// Ruling A (Task 16 Fix-Runde 2, Spec „Speicherbudget“): die ruhende
    /// Sitzung gibt ihr `Full` ab, solange Lupe oder Vergleich offen sind.
    /// `hold`: bis zur Uebergabe an `lumen-loupe-open` stark halten (kein
    /// zweiter Decode; Ende in `loupe_release_hold`).
    pub(crate) fn release_session_full(&mut self, hold: bool) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let Some((g, full)) = self.loader.take_full() else {
            return;
        };
        s.full_available = false;
        if g == s.generation {
            self.session_full_weak = Some((g, Arc::downgrade(&full)));
            if hold {
                self.session_full_hold = Some(full);
            }
        }
    }

    /// Ruling B (Fix-Runde 2): nach dem Schliessen von Lupe bzw. Vergleich
    /// freien Speicher der Arenen zurueckgeben, auf eigenem Kurzlaeufer
    /// (`malloc_trim` sperrt jede Arena, nicht auf dem UI-Thread).
    pub(crate) fn trim_heap(&mut self) {
        self.loupe_counters.heap_trims += 1;
        let _ = std::thread::Builder::new()
            .name("lumen-trim".into())
            .spawn(lumen_raw::alloc::trim);
    }

    /// Ruling A, Rueckweg in den Editor: haelt die Lupe das `Full` der
    /// Sitzung noch, geht es zurueck an den Loader; sonst dekodiert der Loader
    /// es im Hintergrund neu (`reload_full`). Nur wenn es abgegeben war.
    fn restore_session_full(&mut self) {
        self.session_full_hold = None;
        let Some((g, weak)) = self.session_full_weak.take() else {
            return;
        };
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if g != s.generation || self.loader.full_available(g) {
            return;
        }
        if let Some(full) = weak.upgrade() {
            if self.loader.restore_full(g, full) {
                s.full_available = true;
                self.loupe_counters.session_full_restored += 1;
            }
            return;
        }
        let no_mmap = self.loader.last_no_mmap().unwrap_or(false);
        self.loader.reload_full(s.path.clone(), g, no_mmap);
    }

    /// Lupe schliessen; Fokus auf das zuletzt gezeigte Bild
    /// (`Library.tsx:312-324`), ausser die Liste ist leer. Alle Decodes
    /// abbrechen, alle Plaetze und Vollbilder frei.
    pub fn close_loupe(&mut self, focus: bool) {
        self.close_loupe_with(focus, true);
    }

    /// Wie `close_loupe`; `zurueck = false`: eine aus dem Editor geoeffnete
    /// Lupe baut die GPU-Mittel der alten Sitzung nicht wieder auf, weil
    /// gleich ein anderes Bild geoeffnet wird (dessen Ladeweg baut sie auf,
    /// Abschluss-Review R1).
    pub(super) fn close_loupe_with(&mut self, focus: bool, zurueck: bool) {
        let Some(v) = self.loupe.take() else {
            return;
        };
        for i in v.images() {
            self.loupe_open.cancel(i.id);
        }
        // Gemeldete Bilder (Proxy, `Full`) nicht im Kanal liegen lassen;
        // was der Thread vor dem `cancel` noch schickt, verwirft
        // `tick_loupe` bei geschlossener Lupe.
        drop(self.loupe_open.poll());
        for s in LOUPE_SLOTS {
            self.renderer.drop_slot(s);
        }
        self.loupe_prep_prune();
        self.drop_loupe_io();
        self.loupe_thumb_retry.clear();
        self.loupe_refresh_at = None;
        self.loupe_prefetch_at = None;
        self.loupe_sent = None;
        self.loupe_zoom_drawn = None;
        self.loupe_own = None;
        self.trim_heap();
        // Aus dem Editor geoeffnet (Task 15): zurueck in den Editor, seine
        // GPU-Mittel kommen zurueck; Sitzung und Verlauf blieben unberuehrt.
        // Der Fokus geht immer auf den Viewport (auch nach leerer Liste,
        // `close_loupe(false)`): sonst haette niemand den Fokus.
        if v.opened_from == OpenedFrom::Editor {
            if zurueck {
                self.rebuild_editor_gpu();
            }
            self.focus_viewport = true;
            return;
        }
        if !focus {
            return;
        }
        let id = ImageId(v.state.current);
        self.library.set_active(id);
        if let Some(i) = self.library.index_of(id)
            && let Some(s) = self.library.scroll_to_show(i)
        {
            self.library.request_scroll(s);
        }
        let liste = self.settings.library.view == LibraryView::List;
        if liste && v.opened_from != OpenedFrom::Key {
            self.library.request_widget_focus(ids::image_loupe(id));
        } else {
            self.library.request_focus(id);
        }
    }

    /// Das aktuelle Bild wechselte (Oeffnen, Blaettern, Auto-Weiter,
    /// verlorenes Bild): Zeitpunkt, Auswahlmenue, Fenster.
    fn loupe_show(&mut self) {
        let now = self.clock.now();
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        v.since = now;
        v.refreshed = false;
        self.loupe_picker = Default::default();
        self.loupe_stepped = true;
        self.loupe_sync();
    }

    /// Fenster {aktuell, Nachbar in Richtung, anderer} an Liste, Index und
    /// Richtung angleichen (Spec „Vorab laden und vorab entwickeln“):
    /// verlassene Bilder abbrechen und ihre Plaetze freigeben, ein schon
    /// geladener Nachbar wird per Platztausch zum aktuellen Bild (kein
    /// Develop), neue Bilder bekommen einen freien Platz, ihre Zeile, ihr
    /// Sofortbild und ihren Edit-Auftrag; zuletzt das Fenster an
    /// `lumen-loupe-open`.
    fn loupe_sync(&mut self) {
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        let mut want = prefetch::window_ids(&self.loupe_ids, v.state.index, v.state.direction);
        if v.prefetch_off {
            want = [want[0], None, None];
        }
        let Some(cur) = want[0] else {
            return;
        };
        // Jedes neue Fensterbild bekommt eine eigene Generation: Upload- und
        // sigma-Ergebnisse von `lumen-loupe-prep` finden ihr Bild daran.
        let start = self.loupe_gen;
        let gewollt = |id: i64| want.contains(&Some(id));
        // Plaetze 0..=2 als Feld (0 = aktuell).
        let platzhalter = LoupeImage::new(0, 0, CURRENT_SLOT);
        let mut platz: [Option<LoupeImage>; 3] = [
            Some(std::mem::replace(&mut v.img, platzhalter)).filter(|i| i.id != 0),
            v.neighbors[0].take(),
            v.neighbors[1].take(),
        ];
        const PLAETZE: [RenderSlot; 3] = [CURRENT_SLOT, NEIGHBOR_SLOTS[0], NEIGHBOR_SLOTS[1]];
        let slot = |k: usize| PLAETZE[k];
        let mut weg = Vec::new();
        for (k, p) in platz.iter_mut().enumerate() {
            if p.as_ref().is_some_and(|i| !gewollt(i.id)) {
                if let Some(i) = p.take() {
                    weg.push(i.id);
                }
                self.renderer.drop_slot(slot(k));
            }
        }
        // Aktuelles Bild nach Platz 0: vorhandener Nachbar per Tausch.
        match platz
            .iter()
            .position(|p| p.as_ref().is_some_and(|i| i.id == cur))
        {
            Some(0) => {}
            Some(k) => {
                self.renderer.swap_slots(CURRENT_SLOT, slot(k));
                platz.swap(0, k);
                // Ein Fehlschlag als Nachbar sperrt nicht dauerhaft: als
                // aktuelles Bild genau ein frischer Versuch (Re-Review 1).
                if let Some(i) = platz[0].as_mut() {
                    Self::loupe_gpu_retry(i);
                }
            }
            None => {
                if platz[0].is_some()
                    && let Some(k) = (1..3).find(|&k| platz[k].is_none())
                {
                    self.renderer.swap_slots(CURRENT_SLOT, slot(k));
                    platz.swap(0, k);
                }
                self.renderer.drop_slot(CURRENT_SLOT);
                self.loupe_gen += 1;
                platz[0] = Some(LoupeImage::new(cur, self.loupe_gen, CURRENT_SLOT));
            }
        }
        let mut neu = Vec::new();
        if platz[0].as_ref().is_some_and(|i| i.generation > start) {
            neu.push(cur);
        }
        for id in want[1..].iter().flatten() {
            if platz.iter().flatten().any(|i| i.id == *id) {
                continue;
            }
            if let Some(k) = (1..3).find(|&k| platz[k].is_none()) {
                self.renderer.drop_slot(slot(k));
                self.loupe_gen += 1;
                platz[k] = Some(LoupeImage::new(*id, self.loupe_gen, slot(k)));
                neu.push(*id);
            }
        }
        for (k, p) in platz.iter_mut().enumerate() {
            if let Some(i) = p.as_mut() {
                i.slot = slot(k);
            }
        }
        let [p0, p1, p2] = platz;
        // Platz 0 ist hier immer belegt (Tausch oder neu).
        v.img = p0.unwrap_or_else(|| LoupeImage::new(cur, start, CURRENT_SLOT));
        v.neighbors = [p1, p2];
        for id in weg {
            self.loupe_open.cancel(id);
        }
        // Rollen: nur aktuelles Bild und Nachbar in Richtung behalten `Full`
        // (die sigma-Schaetzung des anderen hat ihr `Arc` schon); Nachbarn
        // geben eine schon entwickelte GPU-Quelle frei.
        let richtung = want[1];
        let mut frei = Vec::new();
        for n in v.neighbors.iter_mut().flatten() {
            if Some(n.id) != richtung {
                n.full = None;
            }
            if n.installed && n.live {
                n.installed = false;
                frei.push(n.slot);
            }
        }
        for s in frei {
            self.renderer.release_slot_source(s);
        }
        for id in neu {
            self.loupe_new_image(id);
        }
        self.loupe_request_window();
    }

    /// Neues Bild im Fenster: Sofortbild aus der Kachel-LRU, Lesezugriff in
    /// Lupengroesse, Zeile (sonst nachladen), Edit.
    pub(super) fn loupe_new_image(&mut self, id: i64) {
        let iid = ImageId(id);
        // Sofortbild a: Kachel-Textur der Bibliothek (nicht die grauen
        // abgelehnter Bilder, H2c).
        let kachel = self
            .library
            .textures
            .get(iid)
            .filter(|t| !t.grey)
            .map(|t| Instant {
                tex: t.tex.clone(),
                size: [t.w, t.h],
                source: InstantSource::TileLru,
                kind: Some(t.kind),
                edit_hash: t.edit_hash,
                is_1600: t.is_1600,
            });
        if let Some(i) = overlay_image_mut(&mut self.loupe, &mut self.compare, id) {
            i.instant = kachel;
        }
        // Sofortbild b: eigener Lesezugriff in Lupengroesse (aktuelles Bild
        // und beide Nachbarn, Spec „Bildfläche und Quellen“).
        if self.loupe_io.is_none()
            && let Some(port) = self.catalog.as_deref()
        {
            self.loupe_io = Some(ThumbIo::with_threads(
                port.thumbs_path(),
                Arc::clone(&self.waker),
                1,
            ));
        }
        // Lupe und Vergleich merken ihre Bildflaeche getrennt (Review
        // Task 7: die halbe Vergleichsflaeche soll die Lupe nicht stoeren).
        let px = if self.compare.is_some() {
            self.compare_px
        } else {
            self.loupe_px
        };
        if let Some(io) = &self.loupe_io {
            io.request(iid, px);
            self.loupe_thumb_log.push((iid, px));
        }
        match self.library.rows.peek(iid).cloned() {
            Some(row) => self.loupe_row(row),
            None => {
                if let Some(port) = self.catalog.as_deref() {
                    self.library.fetch_rows(port, vec![iid]);
                }
            }
        }
    }

    /// Zeile eines Fensterbildes ist da: Erreichbarkeit und Edit-Auftrag
    /// (der Decode-Auftrag folgt mit `loupe_request_window`).
    pub(super) fn loupe_row(&mut self, row: ImageRow) {
        let reach = self.loupe_reach(&row);
        let req = self.library.next_req();
        let id = row.id;
        let own = self.loupe_own_for(id);
        let Some(i) = overlay_image_mut(&mut self.loupe, &mut self.compare, id.0) else {
            return;
        };
        i.own = own;
        i.reach = reach;
        i.row = Some(row);
        i.edit = EditWait::Waiting(req);
        if let Some(port) = self.catalog.as_deref() {
            port.read_edit(id, req);
        }
    }

    /// Eigener Stand eines Fensterbildes vor dem des Katalogs: der Stand des
    /// Editors (aus dem Editor geoeffnet, `loupe_own`), sonst der juengste
    /// eigene Stand, den der Katalog noch nicht sicher hat (wartend,
    /// unterwegs, liegengeblieben; wie beim erneuten Oeffnen im Editor,
    /// Review N2). Ohne ihn zeigte die Lupe den alten Katalog-Stand (Review
    /// R2 app-loupe, Finding 4).
    pub(super) fn loupe_own_for(&self, id: ImageId) -> Option<ImageEditState> {
        if let Some((_, s)) = self.loupe_own.as_ref().filter(|(k, _)| *k == id.0) {
            return Some(s.clone());
        }
        self.newest_unconfirmed(id).cloned()
    }

    /// Antwort des Writers auf einen eigenen Upsert von `id`: der eigene
    /// Stand der Fensterbilder (Lupe, Vergleich) folgt. Gibt es keinen
    /// unbestaetigten Stand mehr (gespeichert, Konflikt), gilt wieder der
    /// Katalog: Edit neu lesen, bis dahin bleibt das Bild stehen.
    pub(crate) fn loupe_sync_own(&mut self, id: ImageId) {
        let neu = self.loupe_own_for(id);
        let mut lesen = Vec::new();
        let bilder: Vec<&mut LoupeImage> = match (self.loupe.as_mut(), self.compare.as_mut()) {
            (Some(v), _) => v.images_mut().filter(|i| i.id == id.0).collect(),
            (None, Some(c)) => c.images.iter_mut().filter(|i| i.id == id.0).collect(),
            (None, None) => Vec::new(),
        };
        for i in bilder {
            if i.own == neu {
                continue;
            }
            let weg = neu.is_none() && i.row.is_some();
            i.own = neu.clone();
            if weg {
                lesen.push(i);
            }
        }
        for i in lesen {
            let req = self.library.next_req();
            i.edit = EditWait::Waiting(req);
            if let Some(port) = self.catalog.as_deref() {
                port.read_edit(id, req);
            }
        }
    }

    /// Fenster an `lumen-loupe-open` (nur bei Aenderung): Bilder mit Zeile
    /// und erreichbarer Datei, in der Reihenfolge aktuell, Richtung, anderer.
    fn loupe_request_window(&mut self) {
        self.loupe_request_window_inner();
        self.loupe_release_hold();
    }

    fn loupe_request_window_inner(&mut self) {
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        let mut want = prefetch::window_ids(&self.loupe_ids, v.state.index, v.state.direction);
        if v.prefetch_off {
            want = [want[0], None, None];
        }
        let fenster: [Option<WindowEntry>; 3] = want.map(|id| {
            let i = v.image(id?)?;
            let row = i.row.as_ref()?;
            match i.reach {
                Reach::Ok { no_mmap } => Some((i.id, row.path.clone(), no_mmap)),
                _ => None,
            }
        });
        // Jedes Fensterbild neu: ohne Eintrag (Datei fehlt, Laufwerk offline)
        // verwirft der Thread dessen Decode ohne Ereignis, es wartet also
        // nicht mehr (wie `compare_request_window`, Abschluss-Review R1).
        for (id, e) in want.iter().zip(&fenster) {
            if let Some(i) = id.and_then(|id| v.image_mut(id)) {
                i.decoding = e.is_some() && i.proxy.is_none() && i.failed.is_none();
            }
        }
        let dir = v.state.direction;
        let neu = (fenster, dir);
        if self.loupe_sent.as_ref() == Some(&neu) {
            return;
        }
        // Bild der ruhenden Editor-Sitzung mit geladenem `Full`: dieses statt
        // eines zweiten Decodes (Fix-Runde 1 Task 16, Spec „Speicherbudget“;
        // Task 15 Minor). Nur fuer Bilder, die noch nichts haben.
        let bereit: Vec<(i64, std::path::PathBuf)> = neu
            .0
            .iter()
            .flatten()
            .filter(|e| {
                v.image(e.0)
                    .is_some_and(|i| i.proxy.is_none() && !i.full_seen && i.failed.is_none())
            })
            .map(|e| (e.0, e.1.clone()))
            .collect();
        for (id, path) in bereit {
            if let Some((full, meta)) = self.session_full_for(id, &path) {
                self.loupe_open.provide(id, path, full, meta);
                self.loupe_counters.session_full_provided += 1;
            }
        }
        // Eigene Generation je Auftrag: Ereignisse tragen die letzte, ein
        // Fensterbild nimmt alle ab der Generation, mit der es ins Fenster
        // kam.
        self.loupe_gen += 1;
        self.loupe_open.request(neu.0.clone(), dir, self.loupe_gen);
        self.loupe_sent = Some(neu);
    }

    /// Vollbild und Metadaten der ruhenden Editor-Sitzung, wenn sie das Bild
    /// `id` unter `path` zeigt und ihr `Full` geladen ist.
    fn session_full_for(
        &self,
        id: i64,
        path: &std::path::Path,
    ) -> Option<(Arc<lumen_raw::Rgb16Image>, lumen_raw::RawMeta)> {
        let s = self.session.as_ref()?;
        if s.image_id != Some(ImageId(id)) || s.path != path {
            return None;
        }
        let abgegeben = || {
            self.session_full_hold.clone().or_else(|| {
                self.session_full_weak
                    .as_ref()
                    .filter(|(g, _)| *g == s.generation)
                    .and_then(|(_, w)| w.upgrade())
            })
        };
        let full = self.loader.full_image(s.generation).or_else(abgegeben)?;
        Some((full, s.meta.clone()?))
    }

    /// Wie `availability` des Editors, als Zustand der Lupe.
    pub(super) fn loupe_reach(&self, row: &ImageRow) -> Reach {
        let vol = self
            .library
            .volumes()
            .iter()
            .find(|v| v.id == row.volume_id);
        if vol.map_or(row.offline, |v| !v.online) {
            return Reach::Offline;
        }
        if row.missing {
            return Reach::Missing;
        }
        let no_mmap =
            vol.is_some_and(|v| matches!(v.kind, VolumeKind::Removable | VolumeKind::Network));
        Reach::Ok { no_mmap }
    }

    /// Eingabe in der Lupe (Blaettern, Meta): `AppEvent::Interaction`, der
    /// GPU-Scheduler pausiert den Hintergrund 250 ms (Spec „GPU und
    /// Hintergrundarbeit“).
    pub(super) fn loupe_interaction(&mut self) {
        let now = self.clock.now();
        self.events.emit(crate::events::AppEvent::Interaction(now));
        // `on_edit_change(_, false)` meldet nur die Interaktion an den
        // Scheduler (kein Editor-Vorschaubild).
        self.thumbs.on_edit_change(now, false);
    }

    /// Blaettern um einen Schritt (kein Umlauf).
    fn loupe_step(&mut self, forward: bool) {
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        let ids = &self.loupe_ids;
        let ziel = if forward {
            v.state.index + 1
        } else {
            match v.state.index.checked_sub(1) {
                Some(i) => i,
                None => return,
            }
        };
        let rows = &self.library.rows;
        let names = |i: i64| {
            rows.peek(ImageId(i))
                .map(|r| r.file_name.clone())
                .unwrap_or_default()
        };
        let Some(text) = v.state.go_to(ids, ziel, None, &names) else {
            return;
        };
        self.loupe_announce(text);
        self.loupe_interaction();
        self.loupe_show();
    }

    /// Meta aus der Leiste fuer das aktuelle Bild, danach Auto-Weiter.
    fn loupe_meta(&mut self, patch: ImageMetaPatch) {
        let Some(id) = self.loupe.as_ref().map(|v| ImageId(v.state.current)) else {
            return;
        };
        self.library_set_meta(vec![id], patch);
        self.loupe_interaction();
        let auto = self.settings.library.auto_advance;
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        let rows = &self.library.rows;
        let names = |i: i64| {
            rows.peek(ImageId(i))
                .map(|r| r.file_name.clone())
                .unwrap_or_default()
        };
        if let Some(text) = v.state.after_meta(&self.loupe_ids, &patch, auto, &names) {
            self.loupe_announce(text);
            self.loupe_show();
        }
    }

    /// „Im Editor öffnen“: Lupe zu, Editor mit dem aktuellen Bild.
    fn loupe_edit(&mut self) {
        let Some(v) = self.loupe.as_ref() else {
            return;
        };
        if !matches!(v.reach, Reach::Ok { .. }) {
            return;
        }
        let id = ImageId(v.state.current);
        // Aus dem Editor am Bild der Sitzung: zurueck wie Schliessen, nicht
        // neu oeffnen (sonst neuer Decode und Verlauf weg; Fix-Runde 1,
        // Important 2). Ein anderes (geblaettertes) Bild oeffnet normal.
        let eigenes = v.opened_from == OpenedFrom::Editor
            && self.session.as_ref().and_then(|s| s.image_id) == Some(id);
        if eigenes {
            self.close_loupe(true);
            return;
        }
        // Anderes Bild: ohne Rueckweg in die alte Sitzung (kein Neuaufbau
        // ihrer GPU-Mittel, kein Neu-Decode ihres `Full`; Abschluss-Review
        // R1). Oeffnet sich doch nichts (Laufwerk offline), kommt der Editor
        // der alten Sitzung zurueck.
        self.close_loupe_with(false, false);
        self.library.set_active(id);
        let generation = self.generation;
        self.open_catalog_image(id);
        if self.generation == generation && self.library_open_wait.is_none() {
            self.rebuild_editor_gpu();
        }
    }

    /// „Bearbeiten“ ist moeglich (Knopf `loupe-edit`, Reiter/Menue
    /// „Editor“, N11 Task 7): Lupe offen und ihr Bild erreichbar.
    pub(crate) fn loupe_can_edit(&self) -> bool {
        self.loupe
            .as_ref()
            .is_some_and(|v| matches!(v.reach, Reach::Ok { .. }))
    }

    /// Eine Lupe der Bibliothek (nicht aus dem Editor) zeigt das Bild der
    /// Editor-Sitzung: Reiter/Menue „Editor“ kehrt dann per `set_view` in die
    /// Sitzung zurueck (N11 Task 7), statt das Bild neu zu oeffnen.
    pub(crate) fn loupe_on_session_image(&self) -> bool {
        let Some(v) = self.loupe.as_ref() else {
            return false;
        };
        v.opened_from != OpenedFrom::Editor
            && self.session.as_ref().and_then(|s| s.image_id) == Some(ImageId(v.state.current))
    }

    /// Lupe bzw. Vergleich verlassen und in die Ansicht `v` wechseln (Reiter
    /// oder Menue „Bibliothek“/„Marketplace“, N11 Task 7). Fokus wie beim
    /// Schliessen nur fuer die Bibliothek; eine Lupe aus dem Editor baut die
    /// alte Editor-GPU nicht wieder auf (`zurueck = false`, das macht beim
    /// naechsten Betreten `EnterEditor`) und landet in der Bibliothek auf dem
    /// Bild der Sitzung (`set_view`).
    pub(super) fn leave_overlay_for(&mut self, v: crate::view::View) {
        let focus = v == crate::view::View::Library;
        self.close_loupe_with(focus, false);
        self.close_compare(focus);
        self.set_view(v);
    }

    /// Der Editor hat den Stand von `id` neu geladen (`apply_reload`): eine
    /// aus dem Editor geoeffnete Lupe zeigt ihn (Fix-Runde 1, Minor); der
    /// Render folgt ueber den geaenderten Stand.
    pub(crate) fn loupe_follow_editor(&mut self, id: ImageId, stand: &ImageEditState) {
        let Some((own_id, own)) = self.loupe_own.as_mut() else {
            return;
        };
        if *own_id != id.0 {
            return;
        }
        *own = stand.clone();
        if let Some(v) = self.loupe.as_mut() {
            for i in v.images_mut().filter(|i| i.id == id.0) {
                i.own = Some(stand.clone());
            }
        }
    }

    /// Antwort auf `read_edit` (Lesethread des Katalogs), fuer jedes Bild
    /// des Fensters.
    pub(super) fn on_loupe_edit_read(&mut self, req: u64, row: Option<Box<EditRow>>) {
        let warten = EditWait::Waiting(req);
        let bild = match (self.loupe.as_mut(), self.compare.as_mut()) {
            (Some(v), _) => v.images_mut().find(|i| i.edit == warten),
            (None, Some(c)) => c.images.iter_mut().find(|i| i.edit == warten),
            (None, None) => None,
        };
        if let Some(i) = bild {
            i.edit = EditWait::Loaded(row);
        }
    }

    /// Lupen-Decode des aktuellen Bildes laeuft (vom Start bis `Full` bzw.
    /// Fehler oder Schliessen): Hintergrund-Renderer und Hash-Job pausieren
    /// wie beim Editor-Decode (Spec „Speicherbudget“). Nachbar-Decodes
    /// zaehlen nicht.
    pub(super) fn loupe_foreground_decode(&self) -> bool {
        let laeuft = |i: &LoupeImage| {
            i.row.is_some()
                && matches!(i.reach, Reach::Ok { .. })
                && !i.full_seen
                && i.failed.is_none()
        };
        // Im Vergleich sind beide Bilder Vordergrund.
        self.loupe.as_ref().is_some_and(|v| laeuft(&v.img))
            || self
                .compare
                .as_ref()
                .is_some_and(|c| c.images.iter().any(laeuft))
    }

    /// Diagnosezaehler der Lupe.
    pub fn loupe_counters(&self) -> crate::diag::LoupeCounters {
        self.loupe_counters
    }

    /// Testhaken: Ausgabetextur eines Platzes.
    #[doc(hidden)]
    pub fn __slot_texture(&self, s: RenderSlot) -> Option<(egui::TextureId, [u32; 2])> {
        self.renderer.slot_texture(s)
    }

    /// Testhaken: Textur, die die Lupe gerade zeigt (Live-Bild bzw.
    /// Sofortbild).
    #[doc(hidden)]
    pub fn __loupe_image(&self) -> Option<(egui::TextureId, [u32; 2])> {
        let v = self.loupe.as_ref()?;
        if v.live {
            self.renderer.slot_texture(CURRENT_SLOT)
        } else {
            None
        }
        .or_else(|| v.instant.as_ref().map(|i| (i.tex.id(), i.size)))
    }

    /// Diagnose Speicher (Optimierungsrunde N7 Task 16): gehaltene `Full`
    /// (Rolle), fuer die Messung gehaltene `Full`, laufende Decodes,
    /// offene Auftraege auf `lumen-loupe-prep`/`lumen-loupe-sharp`.
    #[doc(hidden)]
    pub fn __loupe_mem_state(&self) -> [usize; 5] {
        let (mut voll, mut mess, mut dec) = (0, 0, 0);
        if let Some(v) = self.loupe.as_ref() {
            for i in v.images() {
                voll += usize::from(i.full.is_some());
                mess += usize::from(i.sharp.full.is_some());
                dec += usize::from(i.decoding);
            }
        }
        let [p, s] = self.loupe_prep.pending();
        [voll, mess, dec, p, s]
    }

    /// Testhaken: Zeile aus dem RowCache werfen (LRU verdraengt sie).
    #[doc(hidden)]
    pub fn __forget_row(&mut self, id: ImageId) {
        self.library.rows.remove(&[id]);
    }

    /// Testhaken: Vorschaubild-Anfragen der Lupe (Bild, Geraetepixel).
    #[doc(hidden)]
    pub fn __loupe_thumb_requests(&self) -> Vec<(ImageId, u32)> {
        self.loupe_thumb_log.clone()
    }

    /// Die GPU-Mittel des Editors neu aufbauen (Zurueckwechseln in den
    /// Editor nach der Lupe): Proxy der Sitzung ueber `lumen-loupe-prep`.
    pub(super) fn rebuild_editor_gpu(&mut self) {
        if self.loupe.is_some() || self.compare.is_some() {
            return;
        }
        // `Full` zurueck bzw. neu dekodieren (Ruling A), vor dem Neuaufbau:
        // ein wartender Neuaufbau aus `Full` laeuft dann sofort bzw. beim
        // Eintreffen.
        let vorgemerkt = self.loader.pending_rebuild().is_some();
        self.restore_session_full();
        if !self.editor_gpu_released {
            return;
        }
        // Der zurueckgegebene `Full` hat den wartenden Neuaufbau schon
        // gestellt: kein zweiter (Abschluss-Review R1); sein Proxy kommt
        // ueber `lumen-prepare` in den Editor.
        if vorgemerkt && self.loader.pending_rebuild().is_none() {
            self.editor_gpu_released = false;
            return;
        }
        let Some(s) = self.session.as_ref() else {
            self.editor_gpu_released = false;
            return;
        };
        // Fenstergroesse geaendert, seit der behaltene Proxy dekodiert wurde
        // (`check_rebuild` setzt `proxy_edge`): aus `Full` in der aktuellen
        // Kante neu bauen (`lumen-prepare`, wie der N3-Neuaufbau). Ohne `Full`
        // bleibt der Wunsch im Loader stehen; bis dahin der behaltene Proxy.
        let (generation, edge) = (s.generation, s.proxy_edge);
        if s.proxy_open_edge != edge {
            self.editor_gpu_released = false;
            if self.loader.rebuild(generation, edge) {
                return;
            }
        }
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let Some(proxy) = s.proxy.as_ref() else {
            // Noch kein Proxy: der Loader installiert ihn selbst.
            self.editor_gpu_released = false;
            return;
        };
        let drag_edge = lumen_raw::drag_proxy_long_edge(proxy.width.max(proxy.height));
        let job = LoupePrepJob {
            slot: RenderSlot::Editor,
            generation: s.generation,
            job: PrepareJob::Proxy {
                generation: s.generation,
                proxy: Arc::clone(proxy),
                drag_edge,
                denoise_drag_edge: denoise_drag_edge(drag_edge),
                outputs: ProxyOutputs::Editor,
            },
        };
        self.editor_gpu_released = false;
        if let Err(e) = self.loupe_prep.send(job) {
            eprintln!("lumen: Editor-Neuaufbau: {e}");
            self.editor_rebuild_failed(e);
        }
    }

    /// Neuaufbau des Editors nach der Lupe gescheitert (Upload, z. B.
    /// Grafikspeicher, oder `lumen-loupe-prep` weg): Fehlerbanner wie beim
    /// N3-Proxy-Upload; die GPU-Mittel gelten weiter als frei, der naechste
    /// Wechsel in den Editor (bzw. ein neues Bild) versucht es erneut
    /// (Abschluss-Review R1).
    fn editor_rebuild_failed(&mut self, e: crate::render::RenderError) {
        self.editor_gpu_released = true;
        self.set_banner(crate::session::Banner::error(e.text));
    }

    /// Je `logic()`: Ereignisse von Decode, Upload und Vorschaubild-Lesen,
    /// Zeilen nachholen, Live-Bild rendern, Nachbarn vorab entwickeln,
    /// Vorschaubild auffrischen.
    pub(super) fn tick_loupe(&mut self, ctx: &egui::Context, now: Millis) {
        self.loupe_stepped = false;
        self.take_loupe_reqs();
        self.loupe_prep_prune();
        self.loupe_prep_results();
        if self.compare.is_some() {
            self.tick_compare(ctx);
            return;
        }
        if self.loupe.is_none() {
            // Spaete Ereignisse abgebrochener Decodes freigeben.
            drop(self.loupe_open.poll());
            return;
        }
        // Zeilen nachgeladen bzw. neu (Meta, Edit-Hash, Begleitdatei).
        self.loupe_rows();
        // Liste der Bibliothek geaendert (Neuladen, Filter, Entfernen); eine
        // eigene Liste (Task 15) folgt ihr nicht.
        let fest = self.loupe.as_ref().is_some_and(|v| v.fixed_list);
        // Eigene Liste (Task 15): ihr Bild wurde aus dem Katalog entfernt.
        // Eine Zeile kommt nie mehr; ohne Schliessen bliebe die Lupe leer
        // und weckte alle 50 ms (Review R2 app-loupe, Finding 2).
        if fest
            && self
                .loupe_ids
                .iter()
                .any(|i| self.library.is_removed(ImageId(*i)))
        {
            self.close_loupe(false);
            return;
        }
        if !fest
            && (self.library.ids().len() != self.loupe_ids.len()
                || self
                    .library
                    .ids()
                    .iter()
                    .zip(&self.loupe_ids)
                    .any(|(a, b)| a.0 != *b))
        {
            self.loupe_ids = self.library.ids().iter().map(|i| i.0).collect();
            let rows = &self.library.rows;
            let names = |i: i64| {
                rows.peek(ImageId(i))
                    .map(|r| r.file_name.clone())
                    .unwrap_or_default()
            };
            let ids = &self.loupe_ids;
            let Some(v) = self.loupe.as_mut() else {
                return;
            };
            match v.state.on_list_changed(ids, &names) {
                // Nachbarn koennen sich trotzdem geaendert haben.
                ListChange::Kept => self.loupe_sync(),
                ListChange::Moved { announce } => {
                    self.loupe_announce(announce);
                    self.loupe_show();
                }
                ListChange::Empty => {
                    self.close_loupe(false);
                    if self.view == crate::view::View::Library {
                        self.library
                            .request_widget_focus(ids::LIBRARY_HEADING.to_owned());
                    }
                    return;
                }
            }
        }
        self.loupe_decode_events(ctx);
        self.loupe_cache_thumbs(ctx);
        self.loupe_zoom_tick();
        let eigener = self.loupe_render();
        // Overlay des aktuellen Bildes und der Kachel nur bei Bedarf.
        self.loupe_overlay_current();
        self.loupe_overlay_tile();
        self.loupe_prefetch_at = None;
        // Vorab nur in Frames ohne eigenen Render und nie im Blaetter-Frame.
        let mut wartet = if eigener || self.loupe_stepped {
            self.loupe_prefetch_ready(now)
        } else {
            self.loupe_prefetch(now)
        };
        // Overlays der Nachbarn ebenso nur in Vorab-Frames (Spec „Zeichnen“:
        // beim Vorab-Entwickeln, sobald ihre Messung fertig ist).
        if !eigener && !self.loupe_stepped {
            wartet |= self.loupe_overlay_neighbor();
        } else if self.loupe_overlay_neighbor_due() {
            wartet = true;
        }
        if wartet {
            ctx.request_repaint();
        }
        self.loupe_refresh_thumb(now);
        // Warten auf Decode, Upload oder Edit; nie fuer gescheiterte oder
        // unerreichbare Bilder (wie der Vergleich, Abschluss-Review R1).
        if self.loupe.as_ref().is_some_and(|v| {
            v.decoding
                || (!v.installed
                    && !v.live
                    && !v.gpu_failed
                    && v.failed.is_none()
                    && matches!(v.reach, Reach::Ok { .. } | Reach::Unknown))
                || v.zoom.pending.is_some()
        }) {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// `ThumbIo` der Lupe bzw. des Vergleichs beenden: sein `Drop` wartet auf
    /// das gerade laufende Lesen und Dekodieren, darum auf einem
    /// Kurzlaeufer statt auf dem UI-Thread (Abschluss-Review R1). Scheitert
    /// der Start des Threads, endet es hier.
    pub(super) fn drop_loupe_io(&mut self) {
        if let Some(io) = self.loupe_io.take() {
            let _ = std::thread::Builder::new()
                .name("lumen-thumb-io-end".into())
                .spawn(move || drop(io));
        }
    }

    /// Wartende Auftraege auf `lumen-loupe-prep`/`-sharp` nur noch fuer
    /// Bilder in Lupe bzw. Vergleich und die laufende Kachel (Abschluss-
    /// Review R1: veraltete laufen nicht und halten kein `Full`).
    pub(super) fn loupe_prep_prune(&self) {
        let mut gens: Vec<u64> = Vec::new();
        if let Some(v) = self.loupe.as_ref() {
            gens.extend(v.images().map(|i| i.generation));
            gens.extend(v.zoom.pending.as_ref().map(|(g, _)| *g));
        }
        if let Some(c) = self.compare.as_ref() {
            gens.extend(c.images.iter().map(|i| i.generation));
        }
        self.loupe_prep.retain_live(|g| gens.contains(&g));
    }

    /// Upload- und Rauschschaetzungs-Ergebnisse von `lumen-loupe-prep`
    /// (auch der Editor-Neuaufbau nach der Lupe). Ein Ergebnis gehoert dem
    /// Fensterbild mit genau dieser Generation (Platz egal: beim Blaettern
    /// wandert das Bild in einen anderen Platz); ohne passendes Bild wird es
    /// verworfen.
    fn loupe_prep_results(&mut self) {
        let mut oom_angezeigt = false;
        let mut oom_nachbar = false;
        for (slot, generation, kind, r) in self.loupe_prep.poll() {
            if slot == RenderSlot::Editor {
                match r {
                    Ok(p) => {
                        let passt = self
                            .session
                            .as_ref()
                            .is_some_and(|s| s.generation == generation)
                            && !self.editor_gpu_released
                            && self.loupe.is_none()
                            && self.compare.is_none();
                        if passt {
                            // Gleicher Ablauf wie der Proxy aus
                            // `lumen-prepare`: Vorher-Seite neu, `clear_stale`,
                            // Rauschmodell.
                            self.install_editor_proxy(generation, p, true);
                        }
                    }
                    Err(e) => {
                        eprintln!("lumen: Editor-Neuaufbau: {e}");
                        let passt = self
                            .session
                            .as_ref()
                            .is_some_and(|s| s.generation == generation)
                            && self.loupe.is_none()
                            && self.compare.is_none();
                        if passt {
                            self.editor_rebuild_failed(e);
                        }
                    }
                }
                continue;
            }
            if slot == RenderSlot::Tile {
                self.loupe_tile_result(generation, r);
                continue;
            }
            let im_vergleich = self.compare.is_some();
            // Bild der Lupe bzw. des Vergleichs mit genau dieser Generation.
            let bild = match (self.loupe.as_mut(), self.compare.as_mut()) {
                (Some(v), _) => v.images_mut().find(|i| i.generation == generation),
                (None, Some(c)) => c.images.iter_mut().find(|i| i.generation == generation),
                (None, None) => None,
            };
            let Some(i) = bild else {
                continue;
            };
            // Schaerfemessung (Task 7c): Ergebnis bzw. Fehler gehoeren nur
            // der Messung, nie dem Bild auf der GPU.
            if kind == PreparedKind::Sharpness {
                match r.map(|p| (p.sharpness(), p.sharpness_ms(), p)) {
                    Ok((Some(map), ms, p)) => {
                        i.sharp.map = Some(map);
                        if let Some(ms) = ms {
                            self.sharpness_diag.push(i.id, ms);
                        }
                        // Texturen sind im Preparer hochgeladen; sie haengen
                        // am Platz des Bildes (jetzt, nicht beim Auftrag).
                        let s = i.slot;
                        self.renderer.install_sharpness(s, p);
                    }
                    Ok((None, _, _)) => i.sharp.failed = Some(SharpFail::Measure),
                    Err(e) => {
                        eprintln!("lumen: Schaerfemessung: {e}");
                        i.sharp.failed = Some(SharpFail::Measure);
                    }
                }
                continue;
            }
            if kind == PreparedKind::Noise {
                // sigma ist reine CPU-Schaetzung: ein Fehler ist kein
                // GPU-Fehler des Bildes. Gemessen wird nur mit dem vollen
                // Modell (Spec „Messverfahren“); scheitert die Schaetzung,
                // gibt es keine Messung und kein Overlay („nicht messbar“).
                match r {
                    Ok(p) => {
                        // Volles Modell ersetzt das Proxy-Modell (N5
                        // Ruling 3). Ohne Modell (keine Klasse mit genug
                        // Proben) = sigma 0, die Untergrenze greift.
                        let voll = p.noise().map(|(_, m)| m);
                        if let Some(m) = voll {
                            i.noise = Some(m);
                        }
                        i.noise_full = true;
                        Self::sharp_request(&self.loupe_prep, i, voll);
                    }
                    Err(e) => {
                        eprintln!("lumen: Rauschschaetzung: {e}");
                        i.sharp.full = None;
                        i.sharp.failed = Some(SharpFail::Noise);
                    }
                }
                continue;
            }
            match r {
                Ok(p) => {
                    i.uploading = false;
                    if !i.noise_full {
                        i.noise = p.noise().map(|n| n.1);
                    }
                    i.installed = true;
                    let s = i.slot;
                    self.renderer.install_slot(s, p);
                }
                Err(e) => {
                    // Kein neuer Versuch mit derselben Quelle (sonst alle
                    // 50 ms ein neuer Upload, gerade bei vollem Speicher).
                    i.uploading = false;
                    i.gpu_failed = true;
                    eprintln!("lumen: Lupe hochladen: {e}");
                    if e.oom {
                        // Angezeigt = Vergleichsbild oder das Bild, das
                        // jetzt (nicht beim Auftrag) im aktuellen Platz liegt.
                        let angezeigt = im_vergleich || i.slot == CURRENT_SLOT;
                        if angezeigt {
                            oom_angezeigt = true;
                        } else {
                            oom_nachbar = true;
                        }
                    }
                }
            }
        }
        if oom_angezeigt {
            self.loupe_shown_oom();
        } else if oom_nachbar && self.loupe.as_ref().is_some_and(|v| !v.prefetch_off) {
            // Wie ein OOM beim Vorab-Entwickeln (Spec „Vorab laden …“).
            self.loupe_prefetch_disable();
        }
    }

    /// Neue Zeilen der Fensterbilder. Erste Zeile: Erreichbarkeit, Edit,
    /// Decode. Anderer `edit_hash` (Batch, Editor, Abgleich): Edit neu lesen;
    /// bei Nachbarn ist das vorab entwickelte Bild verworfen (Spec „Vorab
    /// laden …“), das aktuelle bleibt bis zum neuen Render stehen. Meta
    /// aendert nichts am Bild.
    fn loupe_rows(&mut self) {
        let Some(v) = self.loupe.as_ref() else {
            return;
        };
        let neu: Vec<(bool, ImageRow)> = v
            .images()
            .filter_map(|i| {
                let row = self.library.rows.peek(ImageId(i.id))?;
                (i.row.as_ref() != Some(row)).then(|| (i.row.is_none(), row.clone()))
            })
            .collect();
        let mut fenster = false;
        for (erste, row) in neu {
            if erste {
                self.loupe_row(row);
                fenster = true;
                continue;
            }
            let id = row.id.0;
            let Some(v) = self.loupe.as_ref() else {
                return;
            };
            let edit_neu = v
                .image(id)
                .is_some_and(|i| i.row.as_ref().map(|r| r.edit_hash) != Some(row.edit_hash));
            let req = if edit_neu { self.library.next_req() } else { 0 };
            let own = if edit_neu {
                self.loupe_own_for(row.id)
            } else {
                None
            };
            let Some(v) = self.loupe.as_mut() else {
                return;
            };
            let aktuell = v.img.id == id;
            if aktuell && edit_neu {
                v.refreshed = false;
            }
            let Some(i) = v.image_mut(id) else {
                continue;
            };
            i.row = Some(row.clone());
            if edit_neu {
                i.edit = EditWait::Waiting(req);
                i.own = own;
                if !aktuell {
                    i.live = false;
                    i.installed = false;
                    i.rendered = None;
                    i.rendered_full_noise = false;
                    let slot = i.slot;
                    self.renderer.drop_slot(slot);
                }
                if let Some(port) = self.catalog.as_deref() {
                    port.read_edit(row.id, req);
                }
            }
            // Datei fehlt bzw. Laufwerk weg oder wieder da.
            let reach = self.loupe_reach(&row);
            if let Some(i) = self.loupe.as_mut().and_then(|v| v.image_mut(id))
                && i.reach != reach
            {
                i.reach = reach;
                fenster = true;
            }
        }
        if fenster {
            self.loupe_request_window();
        }
    }

    /// Decode-Ereignisse: zaehlen fuer das Fensterbild mit der ID, wenn sie
    /// nicht aelter als sein Eintritt ins Fenster sind (spaete Ergebnisse
    /// alter Bilder bzw. eines frueheren Aufenthalts im Fenster verworfen,
    /// Review Focus 2).
    fn loupe_decode_events(&mut self, ctx: &egui::Context) {
        for e in self.loupe_open.poll() {
            let Some(v) = self.loupe.as_mut() else {
                break;
            };
            let richtung =
                prefetch::window_ids(&self.loupe_ids, v.state.index, v.state.direction)[1];
            let aktuell = v.img.id;
            let zoom_aktiv = v.zoom.active();
            let Some(i) = v
                .images_mut()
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
                    // Neuer Proxy: neuer Versuch nach einem GPU-Fehler;
                    // `rendered` steht nach einem gescheiterten Render auf
                    // dem Stand, also neu entwickeln (wie der Vergleich,
                    // Review R2 app-loupe, Finding 3).
                    if i.gpu_failed {
                        i.rendered = None;
                    }
                    i.gpu_failed = false;
                    // Nachbarn laden ihre Quelle erst hoch, wenn sie als
                    // naechste rendern duerfen (`loupe_prefetch`); im Zoom
                    // (neuer Decode fuer die Kachel) bleibt das Live-Bild
                    // stehen und die Quelle frei.
                    let gezoomt = zoom_aktiv && i.live;
                    if i.id == aktuell && !gezoomt {
                        self.loupe_upload(aktuell);
                    }
                }
                LoupeOpenEvent::Full { full, .. } => {
                    // sigma auf dem vollen Decode fuer jedes Fensterbild
                    // (`lumen-loupe-prep`); behalten wird `Full` nur fuer das
                    // aktuelle Bild und den Nachbarn in Richtung.
                    i.full_seen = true;
                    let job = LoupePrepJob {
                        slot: i.slot,
                        generation: i.generation,
                        job: PrepareJob::Noise {
                            generation: i.generation,
                            image: Arc::clone(&full),
                        },
                    };
                    // Die Schaerfemessung folgt nach sigma; bis dahin haelt
                    // das Bild `Full` dafuer fest (auch der dritte Nachbar).
                    if !i.sharp.sent {
                        i.sharp.full = Some(Arc::clone(&full));
                    }
                    if i.id == aktuell || Some(i.id) == richtung {
                        i.full = Some(full);
                    }
                    if let Err(e) = self.loupe_prep.send(job) {
                        eprintln!("lumen: Lupe Rauschschaetzung: {e}");
                    }
                }
                LoupeOpenEvent::Failed { err, .. } => {
                    i.decoding = false;
                    i.failed = Some(err);
                }
            }
        }
    }

    /// Proxy eines Fensterbildes (wieder) hochladen, wenn er gebraucht wird
    /// und weder hochgeladen ist noch unterwegs.
    fn loupe_upload(&mut self, id: i64) {
        // Hat der Platz seine Ausgabe noch (Neuaufbau nach dem Zoom, erneuter
        // Upload), bestellt der Auftrag nur die Quelle (Task 16, Uebertrag
        // Task 5 Minor 3).
        let slot = self
            .loupe
            .as_ref()
            .and_then(|v| v.images().find(|i| i.id == id).map(|i| i.slot));
        let nur_quelle = slot.is_some_and(|s| self.renderer.slot_texture(s).is_some());
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        // Hoechstens eine Nachbar-Quelle auf der GPU (Spec-Speicherbudget:
        // eine Lupen-Quelle; der Nachbar kurz bis zu seinem Render dazu).
        let anderer_nachbar = v
            .neighbors
            .iter()
            .flatten()
            .any(|n| n.id != id && (n.installed || n.uploading));
        let Some(i) = v.image_mut(id) else {
            return;
        };
        if i.installed || i.uploading || i.gpu_failed || (i.slot != CURRENT_SLOT && anderer_nachbar)
        {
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
            eprintln!("lumen: Lupe hochladen: {e}");
        }
    }

    /// Vorschaubilder aus dem Cache in Lupengroesse (aktuelles Bild und
    /// Nachbarn); ersetzt das Sofortbild nur, wenn es groesser ist.
    pub(super) fn loupe_cache_thumbs(&mut self, ctx: &egui::Context) {
        let Some(io) = &self.loupe_io else {
            return;
        };
        while let Some(l) = io.try_recv() {
            let Some(i) = overlay_image_mut(&mut self.loupe, &mut self.compare, l.id.0) else {
                continue;
            };
            if i.live {
                continue;
            }
            // 1600er statt 400er der Kachel.
            let besser = i
                .instant
                .as_ref()
                .is_none_or(|x| l.w.max(l.h) > x.size[0].max(x.size[1]));
            if besser {
                let tex = ctx.load_texture(
                    "lumen-loupe-cache",
                    egui::ColorImage::from_rgba_unmultiplied([l.w as usize, l.h as usize], &l.rgba),
                    egui::TextureOptions::LINEAR,
                );
                i.instant = Some(Instant {
                    tex,
                    size: [l.w, l.h],
                    source: InstantSource::Cache,
                    kind: Some(l.kind),
                    edit_hash: l.edit_hash,
                    is_1600: l.is_1600,
                });
            }
        }
        while io.try_recv_missing().is_some() {}
        let mut retry = Vec::new();
        while let Some(id) = io.try_recv_retry() {
            retry.push(id);
        }
        while io.try_recv_dropped().is_some() {}
        self.loupe_thumb_retries(ctx, retry);
    }

    /// Cache-Datei war nicht lesbar (gesperrt, noch nicht da): nach
    /// `THUMB_RETRY_MS` erneut lesen, solange das Bild in Lupe bzw.
    /// Vergleich steht und kein Live-Bild hat (wie die Bibliothek,
    /// Abschluss-Review R1).
    fn loupe_thumb_retries(&mut self, ctx: &egui::Context, neu: Vec<ImageId>) {
        let now = self.clock.now();
        for id in neu {
            if !self.loupe_thumb_retry.iter().any(|(i, _)| *i == id) {
                let frist = now.saturating_add(crate::library::state::THUMB_RETRY_MS);
                self.loupe_thumb_retry.push((id, frist));
            }
        }
        let (faellig, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.loupe_thumb_retry)
            .into_iter()
            .partition(|(_, t)| *t <= now);
        self.loupe_thumb_retry = rest;
        let px = if self.compare.is_some() {
            self.compare_px
        } else {
            self.loupe_px
        };
        for (id, _) in faellig {
            let gewollt = overlay_image_mut(&mut self.loupe, &mut self.compare, id.0)
                .is_some_and(|i| !i.live);
            if gewollt && let Some(io) = &self.loupe_io {
                io.request(id, px);
                self.loupe_thumb_log.push((id, px));
            }
        }
        if let Some(t) = self.loupe_thumb_retry.iter().map(|(_, t)| *t).min() {
            ctx.request_repaint_after(std::time::Duration::from_millis(t.saturating_sub(now)));
        }
    }

    /// Ausgaben eines Platz-Uploads: nur die Quelle, wenn der Platz seine
    /// Ausgabe noch hat; sonst die Ausgabe gleich in der Groesse des
    /// Edit-Stands (Zuschnitt), damit `render_slot` sie nicht sofort neu
    /// anlegt (Abschluss-Review R1).
    pub(super) fn slot_outputs(
        i: &LoupeImage,
        proxy: &lumen_raw::Rgb16Image,
        nur_quelle: bool,
    ) -> ProxyOutputs {
        if nur_quelle {
            return ProxyOutputs::SourceOnly;
        }
        ProxyOutputs::Slot(
            Self::loupe_stand(i).map(|(_, p)| output_size(proxy.width, proxy.height, &p)),
        )
    }

    /// Edit-Stand eines Fensterbildes wie im Editor beim Laden
    /// (`apply_edit_state`: Klemmen, Spec-Autor 9) und die Parameter dazu;
    /// `None`, solange Zeile oder Edit fehlen.
    pub(super) fn loupe_stand(i: &LoupeImage) -> Option<(ImageEditState, DevelopParams)> {
        let stand = i.edit_state()?;
        let mut st = EditorState::new();
        st.apply_edit_state(stand);
        let stand = st.to_edit_state();
        let p = params_for_state(&stand, i.noise);
        Some((stand, p))
    }

    /// Muss das Bild (neu) entwickelt werden? Neuer Stand, oder das volle
    /// Rauschmodell kam nach einem Render mit Entrauschen (ohne Entrauschen
    /// bleibt es beim ersten Render).
    pub(super) fn loupe_needs_render(
        i: &LoupeImage,
        stand: &ImageEditState,
        p: &DevelopParams,
    ) -> bool {
        // Nach einem GPU-Fehler kein neuer Versuch bis zum naechsten Proxy.
        !i.gpu_failed
            && (i.rendered.as_ref() != Some(stand)
                || (i.noise_full && !i.rendered_full_noise && denoise_active(&p.adjustments)))
    }

    /// Live-Bild des aktuellen Bildes rendern, sobald Proxy und Edit-Stand
    /// da sind und sich etwas geaendert hat; eine freigegebene Quelle wird
    /// erst dann wieder hochgeladen. `true` = dieser Frame hat einen eigenen
    /// Render (dann kein Vorab-Render).
    fn loupe_render(&mut self) -> bool {
        let Some(v) = self.loupe.as_mut() else {
            return false;
        };
        // Im Zoom bleibt ein Live-Bild stehen (Quelle frei, Spec „Speicher
        // beim Einschalten“); neu entwickelt wird beim Verlassen.
        if v.zoom.active() && v.live {
            return false;
        }
        let Some((stand, p)) = Self::loupe_stand(&v.img) else {
            return false;
        };
        if !Self::loupe_needs_render(&v.img, &stand, &p) {
            return false;
        }
        if !v.installed {
            let id = v.img.id;
            self.loupe_upload(id);
            return false;
        }
        let voll = v.noise_full;
        let oom = match self.renderer.render_slot(CURRENT_SLOT, &p) {
            Ok(()) => {
                v.live = true;
                false
            }
            Err(e) => {
                eprintln!("lumen: Lupe rendern: {e}");
                v.img.gpu_failed = true;
                e.oom
            }
        };
        v.rendered = Some(stand);
        v.rendered_full_noise = voll;
        if oom {
            self.loupe_shown_oom();
        }
        true
    }

    /// Grafikspeicher voll beim angezeigten Bild (Lupe oder Vergleich):
    /// Zaehler; in der Lupe zusaetzlich Vorab-Entwickeln aus (Spec „Vorab
    /// laden …“: nur noch das aktuelle Bild, kein Banner).
    pub(super) fn loupe_shown_oom(&mut self) {
        self.loupe_counters.shown_oom += 1;
        if self.loupe.as_ref().is_some_and(|v| !v.prefetch_off) {
            self.loupe_prefetch_disable();
            // Nachbar-Plaetze frei: das aktuelle Bild bekommt genau einen
            // weiteren Versuch; scheitert auch der, bleibt es gesperrt
            // (Vorab-Entwickeln ist dann schon aus, Re-Review 1).
            if let Some(v) = self.loupe.as_mut() {
                Self::loupe_gpu_retry(&mut v.img);
            }
        }
    }

    /// Hebt die Sperre nach einem GPU-Fehler fuer genau einen neuen Versuch
    /// auf (Upload bzw. Render des aktuellen Stands).
    fn loupe_gpu_retry(i: &mut LoupeImage) {
        if i.gpu_failed {
            i.gpu_failed = false;
            i.rendered = None;
        }
        // Frischer Versuch auch fuer das Schaerfe-Overlay (Task 7c).
        i.sharp.overlay_err = false;
    }

    /// Nachbar, der als naechster vorab entwickelt wird (Richtung zuerst):
    /// Index in `neighbors`, Stand und Parameter.
    fn loupe_prefetch_next(&self) -> Vec<(usize, ImageEditState, DevelopParams)> {
        let Some(v) = self.loupe.as_ref() else {
            return Vec::new();
        };
        if v.prefetch_off {
            return Vec::new();
        }
        let want = prefetch::window_ids(&self.loupe_ids, v.state.index, v.state.direction);
        let mut out = Vec::new();
        for id in want[1..].iter().flatten() {
            let Some(k) = v
                .neighbors
                .iter()
                .position(|n| n.as_ref().is_some_and(|n| n.id == *id))
            else {
                continue;
            };
            let Some(n) = v.neighbors[k].as_ref() else {
                continue;
            };
            let Some((stand, p)) = Self::loupe_stand(n) else {
                continue;
            };
            if Self::loupe_needs_render(n, &stand, &p) {
                out.push((k, stand, p));
            }
        }
        out
    }

    /// Wartet ein hochgeladener Nachbar auf seinen Render (der naechste
    /// Frame soll laufen)? Fehlende Quellen werden hochgeladen.
    fn loupe_prefetch_ready(&mut self, now: Millis) -> bool {
        let mut bereit = false;
        for (k, _, p) in self.loupe_prefetch_next() {
            let Some(n) = self.loupe.as_ref().and_then(|v| v.neighbors[k].as_ref()) else {
                continue;
            };
            let (id, slot, installed) = (n.id, n.slot, n.installed);
            if installed {
                bereit = true;
            } else if self.loupe_prefetch_allowed(slot, &p, now) {
                self.loupe_upload(id);
            }
        }
        bereit
    }

    /// Darf ein Nachbar jetzt rendern (Vorhersage, Ruhe)? Sonst Frist
    /// fuer den Weckruf merken.
    fn loupe_prefetch_allowed(&mut self, slot: RenderSlot, p: &DevelopParams, now: Millis) -> bool {
        let vorhersage = self.renderer.predict_slot_ms(slot, p);
        match prefetch::may_start(vorhersage, now, self.events.last_interaction()) {
            Ok(()) => true,
            Err(frist) => {
                self.loupe_prefetch_at =
                    Some(self.loupe_prefetch_at.map_or(frist, |t| t.min(frist)));
                false
            }
        }
    }

    /// Hoechstens ein Nachbar-Render je Frame (Spec „GPU und
    /// Hintergrundarbeit“): Richtung zuerst; vorhergesagt schwere Renders
    /// erst nach `PREFETCH_IDLE_MS` ohne Eingabe; danach die GPU-Quelle des
    /// Nachbarn frei (Ausgabe und CPU-Proxy bleiben). Grafikspeicher voll ->
    /// Vorab-Entwickeln aus, nur noch das aktuelle Bild, kein Banner.
    /// `true` = ein weiterer Nachbar wartet (naechster Frame).
    fn loupe_prefetch(&mut self, now: Millis) -> bool {
        let kandidaten = self.loupe_prefetch_next();
        let mut weiter = false;
        let mut gerendert = false;
        for (k, stand, p) in kandidaten {
            let Some(n) = self.loupe.as_ref().and_then(|v| v.neighbors[k].as_ref()) else {
                continue;
            };
            let (id, slot, installed, voll) = (n.id, n.slot, n.installed, n.noise_full);
            if gerendert {
                weiter = true;
                break;
            }
            // Schwer und keine Ruhe: warten, ohne Quelle auf der GPU.
            if !self.loupe_prefetch_allowed(slot, &p, now) {
                continue;
            }
            if !installed {
                self.loupe_upload(id);
                continue;
            }
            let r = self.renderer.render_slot(slot, &p);
            gerendert = true;
            match r {
                Ok(()) => {
                    self.renderer.release_slot_source(slot);
                    if let Some(n) = self.loupe.as_mut().and_then(|v| v.neighbors[k].as_mut()) {
                        n.live = true;
                        n.installed = false;
                        n.rendered = Some(stand);
                        n.rendered_full_noise = voll;
                    }
                }
                Err(e) if e.oom => {
                    self.loupe_prefetch_disable();
                    return false;
                }
                Err(e) => {
                    // Kein neuer Versuch mit demselben Stand; Quelle frei.
                    eprintln!("lumen: Lupe vorab entwickeln: {e}");
                    self.renderer.release_slot_source(slot);
                    if let Some(n) = self.loupe.as_mut().and_then(|v| v.neighbors[k].as_mut()) {
                        // Als aktuelles Bild bekommt es einen frischen
                        // Versuch (`loupe_gpu_retry` beim Tausch).
                        n.gpu_failed = true;
                        n.installed = false;
                        n.rendered = Some(stand);
                        n.rendered_full_noise = voll;
                    }
                }
            }
        }
        weiter
    }

    /// Grafikspeicher voll beim Vorab-Entwickeln: Nachbarn abbrechen und
    /// freigeben, ab jetzt nur noch das aktuelle Bild (bis zum Schliessen).
    fn loupe_prefetch_disable(&mut self) {
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        v.prefetch_off = true;
        self.loupe_counters.prefetch_disabled_oom += 1;
        for (n, s) in v.neighbors.iter_mut().zip(NEIGHBOR_SLOTS) {
            if let Some(n) = n.take() {
                self.loupe_open.cancel(n.id);
            }
            self.renderer.drop_slot(s);
        }
        self.loupe_request_window();
    }

    /// Bearbeitetes Bild mit veraltetem Cache-Eintrag: nach 2 s auf dem Bild
    /// ein Vorschaubild aus dem Platz der Lupe (Spec „Vorschaubild
    /// auffrischen“). Unbearbeitete Bilder schreiben nie in den Cache. Eine
    /// freigegebene Quelle (vorab entwickelter Nachbar) wird dafuer wieder
    /// hochgeladen.
    fn loupe_refresh_thumb(&mut self, now: Millis) {
        // Frist nur, solange ein Auffrischen wirklich aussteht (`schedule`
        // weckt `logic()` dann ohne Eingabe).
        self.loupe_refresh_at = None;
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        // Mit dem Stand des Editors (Task 15) kein Vorschaubild: sein
        // Edit-Hash ist noch nicht der des Katalogs.
        if v.refreshed
            || !v.live
            || v.state.zoom.is_some()
            || v.own.is_some()
            || self.thumbs.editor_pending()
        {
            return;
        }
        let Some(hash) = v.catalog_edit_hash() else {
            return;
        };
        if !matches!(v.edit, EditWait::Loaded(Some(_))) {
            return;
        }
        let aktuell = v.instant.as_ref().is_some_and(|i| {
            i.kind == Some(lumen_catalog::ThumbKind::Developed) && i.edit_hash == Some(hash)
        });
        if aktuell {
            v.refreshed = true;
            return;
        }
        let rest = (v.since + THUMB_REFRESH_MS).saturating_sub(now);
        if rest > 0 {
            self.loupe_refresh_at = Some(v.since + THUMB_REFRESH_MS);
            return;
        }
        if !v.installed {
            // Ergebnis des Uploads weckt `logic()` (Waker).
            let id = v.img.id;
            self.loupe_upload(id);
            return;
        }
        // Ueber `img` statt `Deref`, damit `refreshed` daneben schreibbar ist.
        let Some(row) = v.img.row.as_ref() else {
            return;
        };
        let Some(stand) = v.img.rendered.clone() else {
            return;
        };
        v.refreshed = true;
        let src_sig = lumen_catalog::thumbs::src_sig_stat(row.size, row.mtime_ns);
        let id = row.id;
        let p = params_for_state(&stand, v.img.noise);
        if self
            .renderer
            .request_thumb_slot(CURRENT_SLOT, &p, lumen_gpu::thumb::THUMB_RENDER_EDGE)
        {
            self.thumbs.editor_started(Some(EditorThumbReq {
                id,
                src_sig,
                edit_hash: hash,
            }));
        }
    }

    /// Ein Grafikfehler schliesst die Lupe (alle Plaetze frei), der
    /// N3-Neustart folgt.
    pub(super) fn loupe_device_lost(&mut self) {
        if self.loupe.is_some() {
            self.close_loupe(false);
        }
        if self.compare.is_some() {
            self.close_compare(false);
        }
    }

    /// Aktion aus dem Frame.
    fn on_loupe_action(&mut self, a: LoupeAction) {
        match a {
            LoupeAction::Close => {
                self.dispatch(lumen_core::editor::keys::cmd::LOUPE_CLOSE);
            }
            LoupeAction::Prev => {
                self.dispatch(lumen_core::editor::keys::cmd::LOUPE_PREV);
            }
            LoupeAction::Next => {
                self.dispatch(lumen_core::editor::keys::cmd::LOUPE_NEXT);
            }
            LoupeAction::Edit => self.loupe_edit(),
            LoupeAction::AutoAdvance(an) => {
                if an != self.settings.library.auto_advance {
                    self.dispatch(lumen_core::editor::keys::cmd::LIBRARY_AUTO_ADVANCE);
                }
            }
            LoupeAction::Rate(r) => self.loupe_meta(ImageMetaPatch {
                rating: Some(r),
                ..ImageMetaPatch::default()
            }),
            LoupeAction::Flag(f) => self.loupe_meta(ImageMetaPatch {
                flag: Some(f),
                ..ImageMetaPatch::default()
            }),
            LoupeAction::Label(l) => self.loupe_meta(ImageMetaPatch {
                color_label: Some(l),
                ..ImageMetaPatch::default()
            }),
            LoupeAction::ZoomToggle => {
                self.dispatch(lumen_core::editor::keys::cmd::LOUPE_ZOOM_TOGGLE);
            }
            LoupeAction::ZoomAt(a) => {
                if self.loupe_can_zoom() {
                    self.loupe_set_zoom(Some(a));
                }
            }
            // Klick im Zoom bzw. Esc: wie der Knopf ueber den Befehl.
            LoupeAction::ZoomOut => {
                if self.loupe.as_ref().is_some_and(|v| v.state.zoom.is_some()) {
                    self.dispatch(lumen_core::editor::keys::cmd::LOUPE_ZOOM_TOGGLE);
                }
            }
            LoupeAction::SharpnessCycle => {
                self.dispatch(lumen_core::editor::keys::cmd::LOUPE_SHARPNESS_CYCLE);
            }
            LoupeAction::ZoomPan(a) => {
                // Verschieben ist kein Wechsel: keine Ansage.
                if let Some(v) = self.loupe.as_mut()
                    && v.state.zoom.is_some()
                {
                    v.state.zoom = Some(a);
                }
            }
        }
    }

    /// Irgendein Bild ist sichtbar (Ruling 15): Live-Bild oder Sofortbild.
    pub(super) fn loupe_can_zoom(&self) -> bool {
        self.loupe
            .as_ref()
            .is_some_and(|v| v.live || v.instant.is_some())
    }

    /// Zoom an/aus; Ansage nur bei einem Wechsel (`LoupeState::set_zoom`).
    fn loupe_set_zoom(&mut self, z: Option<ZoomAnchor>) {
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        if let Some(text) = v.state.set_zoom(z) {
            self.loupe_announce(text.to_owned());
        }
    }

    /// Ganze Ausgabe in physischen Pixeln: mit `Full` exakt, sonst das
    /// Live- bzw. Sofortbild auf die lange Kante des Originals vergroessert
    /// (Ruling 15).
    fn loupe_zoom_total(
        i: &LoupeImage,
        live: Option<[u32; 2]>,
        p: Option<&DevelopParams>,
    ) -> Option<[u32; 2]> {
        if let (Some(full), Some(p)) = (i.full.as_ref(), p) {
            return Some(output_size(full.width, full.height, p));
        }
        let lang = i
            .row
            .as_ref()
            .and_then(|r| Some(r.width?.max(r.height?)))
            .filter(|&l| l > 0);
        if let Some(size) = live {
            // Live-Ausgabe des Proxys: Faktor Original / Proxy (Zuschnitt
            // bleibt erhalten).
            if let (Some(proxy), Some(l)) = (i.proxy.as_ref(), lang) {
                let pl = proxy.width.max(proxy.height).max(1);
                if l > pl {
                    let s = f64::from(l) / f64::from(pl);
                    return Some([
                        ((f64::from(size[0]) * s).round() as u32).max(1),
                        ((f64::from(size[1]) * s).round() as u32).max(1),
                    ]);
                }
            }
            return Some(size);
        }
        i.instant.as_ref().map(|x| upscaled_total(x.size, lang))
    }

    /// 1:1-Zoom in `logic()` (Spec „1:1-Zoom“): Ein- und Ausschalten
    /// (Proxy-Quelle frei bzw. ein Develop beim Verlassen), neuer Decode,
    /// wenn das Bild `Full` abgegeben hatte, Kachelplan und hoechstens ein
    /// Kachel-Auftrag unterwegs.
    fn loupe_zoom_tick(&mut self) {
        let live_size = self.renderer.slot_texture(CURRENT_SLOT).map(|t| t.1);
        let anzeige = self.sharpness;
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        let an = v.state.zoom.is_some();
        // Verlassen bzw. anderes Bild (Blaettern setzt den Zoom zurueck).
        if v.zoom.active() && (!an || v.zoom.image != v.img.id) {
            let gleich = v.zoom.image == v.img.id;
            let frei = v.zoom.released;
            v.zoom = ZoomView {
                view_px: v.zoom.view_px,
                ..ZoomView::default()
            };
            v.zoom_sharp = sharpness::ZoomSharpness::default();
            self.renderer.drop_slot(RenderSlot::Tile);
            if gleich && frei {
                // Ein Develop aus dem CPU-Proxy.
                v.img.rendered = None;
            }
        }
        if !an {
            return;
        }
        if !v.zoom.active() {
            v.zoom.image = v.img.id;
            v.zoom.released = true;
            // Proxy-GPU-Quelle samt N5-Caches frei, die Ausgabe bleibt.
            self.renderer.release_slot_source(CURRENT_SLOT);
            v.img.installed = false;
        } else if v.img.installed && v.img.live {
            // Erst im Zoom entwickeltes Live-Bild: Quelle wieder frei.
            self.renderer.release_slot_source(CURRENT_SLOT);
            v.img.installed = false;
        }
        // `Full` abgegeben (anderer Nachbar, Task 5): neu dekodieren.
        let neu_dekodieren = v.img.full.is_none()
            && v.img.full_seen
            && v.img.failed.is_none()
            && matches!(v.img.reach, Reach::Ok { .. });
        if neu_dekodieren {
            v.img.full_seen = false;
            v.img.decoding = true;
            let id = v.img.id;
            self.loupe_open.cancel(id);
            self.loupe_sent = None;
            self.loupe_request_window();
        }
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        let stand = Self::loupe_stand(&v.img);
        let p = stand.as_ref().map(|x| &x.1);
        // Mit `Full`, aber Edit wird gerade neu gelesen: Groesse halten (sonst
        // spraenge das Bild kurz auf die Naeherung ohne `Full`).
        let halten = v.img.full.is_some() && p.is_none() && v.zoom.total.is_some();
        if !halten {
            v.zoom.total = Self::loupe_zoom_total(&v.img, if v.live { live_size } else { None }, p);
        }
        v.zoom.visible = None;
        let (Some(full), Some((_, p)), Some(anker)) = (v.img.full.clone(), stand, v.state.zoom)
        else {
            return;
        };
        let denoise = denoise_active(&p.adjustments);
        if denoise && !v.img.noise_full {
            // sigma aus `Full` zuerst (N5 Ruling 3).
            return;
        }
        let src = [full.width, full.height];
        let out = output_size(src[0], src[1], &p);
        let view = v.zoom.view_px;
        if view[0] == 0 || view[1] == 0 {
            return;
        }
        let lage = layout(anker, out, view);
        let plan = zoom_tile_plan(lage.scroll, view, out, denoise);
        let edit_hash = v.img.catalog_edit_hash().unwrap_or([0; 32]);
        let sichtbar = TileKey {
            image: v.img.id,
            edit_hash,
            out_size: out,
            out_tile: plan.visible.to_array(),
        };
        v.zoom.visible = Some(sichtbar.clone());
        // Kachel-Maske (Task 7c): bei eingeschalteter Anzeige und fertiger
        // Messung misst der Kachel-Auftrag die Kanten in voller Aufloesung
        // mit; eine Kachel ohne Maske wird dann neu angefordert (bis dahin
        // gilt die verkleinerte Maske).
        let schwellen = v
            .img
            .sharp
            .map
            .as_ref()
            .filter(|_| anzeige != SharpnessView::Off)
            .map(|m| m.thresholds);
        if v.zoom.failed
            || v.zoom.oom == OomStage::Preview
            || v.zoom.pending.is_some()
            || v.zoom.cache.get().is_some_and(|k| {
                k.covers_key(&sichtbar) && (schwellen.is_none() || v.zoom_sharp.mask)
            })
        {
            return;
        }
        let r = if v.zoom.oom == OomStage::Half {
            plan.visible
        } else {
            plan.render
        };
        let tile = r.to_array();
        let rr = RenderRef {
            src_size: src,
            window: source_window(&p, src, out, tile),
            out_size: out,
            out_tile: tile,
        };
        self.loupe_gen += 1;
        let generation = self.loupe_gen;
        v.zoom.pending = Some((
            generation,
            TileKey {
                out_tile: tile,
                ..sichtbar
            },
        ));
        v.zoom_sharp.pending_mask = schwellen.is_some();
        let job = LoupePrepJob {
            slot: RenderSlot::Tile,
            generation,
            job: PrepareJob::Tile {
                generation,
                full,
                r: rr,
                thresholds: schwellen,
            },
        };
        if let Err(e) = self.loupe_prep.send(job) {
            v.zoom.pending = None;
            v.zoom.failed = true;
            eprintln!("lumen: Lupe Kachel: {e}");
        }
    }

    /// Ergebnis eines Kachel-Auftrags: nur der zuletzt gestellte zaehlt und
    /// nur, solange er den sichtbaren Bereich noch deckt (sonst stellt der
    /// naechste Frame einen neuen); dann einsetzen, entwickeln, Quelle frei.
    /// Fehlender Grafikspeicher: erst R ohne Erweiterung, dann die Vorschau.
    fn loupe_tile_result(
        &mut self,
        generation: u64,
        r: Result<R::Prepared, crate::render::RenderError>,
    ) {
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        let Some((g, key)) = v.zoom.pending.clone() else {
            return;
        };
        if g != generation {
            return;
        }
        v.zoom.pending = None;
        let fehler = match r {
            Ok(p) => {
                let passt = v.zoom.active()
                    && v.zoom.image == key.image
                    && v.zoom.visible.as_ref().is_some_and(|s| key.covers_key(s));
                if !passt {
                    return;
                }
                let Some((_, params)) = Self::loupe_stand(&v.img) else {
                    return;
                };
                self.renderer.install_slot(RenderSlot::Tile, p);
                let ergebnis = self.renderer.render_slot(RenderSlot::Tile, &params);
                // Quelle in jedem Fall frei: nach Erfolg bleibt die Kachel
                // sichtbar, nach einem Fehler laedt der Rueckfall nie, solange
                // die gescheiterte Quelle noch auf der GPU liegt.
                self.renderer.release_slot_source(RenderSlot::Tile);
                match ergebnis {
                    Ok(()) => {
                        v.zoom.cache.put(key);
                        // Neue Kachel: ihr Overlay entsteht im selben Frame
                        // (`loupe_overlay_tile`).
                        v.zoom_sharp.mask = v.zoom_sharp.pending_mask;
                        v.zoom_sharp.overlay = None;
                        return;
                    }
                    Err(e) => e,
                }
            }
            Err(e) => e,
        };
        if fehler.oom {
            v.zoom.oom = match v.zoom.oom {
                OomStage::Normal => OomStage::Half,
                OomStage::Half | OomStage::Preview => OomStage::Preview,
            };
            if v.zoom.oom == OomStage::Preview {
                v.zoom.cache.clear();
                v.zoom_sharp = sharpness::ZoomSharpness::default();
                self.renderer.drop_slot(RenderSlot::Tile);
            }
        } else {
            eprintln!("lumen: Lupe Kachel: {}", fehler.text);
            v.zoom.failed = true;
            v.zoom.cache.clear();
            v.zoom_sharp = sharpness::ZoomSharpness::default();
            self.renderer.drop_slot(RenderSlot::Tile);
        }
    }

    /// Befehle der Lupe (aus `dispatch`).
    pub(super) fn loupe_command(&mut self, c: &str) {
        use lumen_core::editor::keys::cmd;
        match c {
            cmd::LIBRARY_LOUPE_OPEN => {
                if let Some(id) = self.loupe_target() {
                    self.open_loupe(id, OpenedFrom::Key);
                }
            }
            cmd::LOUPE_PREV => self.loupe_step(false),
            cmd::LOUPE_NEXT => self.loupe_step(true),
            cmd::LOUPE_CLOSE => self.close_loupe(true),
            cmd::LOUPE_ZOOM_TOGGLE => {
                let an = self.loupe.as_ref().is_some_and(|v| v.state.zoom.is_some());
                if an {
                    self.loupe_set_zoom(None);
                } else if self.loupe_can_zoom() {
                    self.loupe_set_zoom(Some(CENTER_ANCHOR));
                }
            }
            cmd::LIBRARY_AUTO_ADVANCE => {
                let an = !self.settings.library.auto_advance;
                self.update_settings(|s| s.library.auto_advance = an);
            }
            cmd::COMPARE_CLOSE => self.close_compare(true),
            c if sharpness::is_command(c) => {
                if let Some(v) = self.sharpness.after_command(c) {
                    self.set_sharpness(v);
                }
            }
            _ => {}
        }
    }

    /// Kachel- bzw. Zeilenaktion „Lupe“ (Knopf) oder Doppelklick.
    pub(super) fn loupe_from_tile(&mut self, id: ImageId, double: bool) {
        let liste = self.settings.library.view == LibraryView::List;
        let from = if double && !liste {
            OpenedFrom::Tile
        } else {
            OpenedFrom::Button
        };
        self.open_loupe(id, from);
    }

    /// Zeichnet die Lupe (nur `ui()`) als Bereich unter Menueleiste und
    /// Reitern (N11).
    pub(super) fn draw_loupe(&mut self, ui: &mut egui::Ui) {
        let Some(v) = self.loupe.as_ref() else {
            self.loupe_zoom_drawn = None;
            return;
        };
        let n = self.loupe_ids.len();
        let row = v.row.as_ref();
        let image = if v.live {
            self.renderer.slot_texture(CURRENT_SLOT)
        } else {
            None
        }
        .or_else(|| v.instant.as_ref().map(|i| (i.tex.id(), i.size)));
        let hint = match v.reach {
            Reach::Missing => Some(strings::LOUPE_FILE_MISSING),
            Reach::Offline => Some(strings::LOUPE_OFFLINE),
            Reach::Ok { .. } | Reach::Unknown => None,
        };
        let placeholder = match (&v.failed, v.reach) {
            (Some(err), _) => format!("{} {err}", strings::LOUPE_UNREADABLE),
            (None, Reach::Missing) => strings::LOUPE_MISSING_NO_PREVIEW.to_owned(),
            _ => strings::LOUPE_NO_PREVIEW.to_owned(),
        };
        let edit_off = match v.reach {
            Reach::Ok { .. } => None,
            Reach::Missing => Some(strings::LOUPE_FILE_MISSING),
            Reach::Offline => Some(strings::LOUPE_OFFLINE),
            Reach::Unknown => Some(strings::LOUPE_NO_PREVIEW),
        };
        let announce = self.library.announcement().to_owned();
        let zoom = self.loupe_zoom_model(v, image);
        let can_zoom = v.live || v.instant.is_some();
        let overlay = self.overlay_for(&v.img);
        let model = LoupeModel {
            file_name: v.file_name(),
            position: v.state.position_text(n),
            image,
            stale: v.stale(),
            sidecar: row.and_then(|r| sidecar_text(r.sidecar_state)),
            hint,
            placeholder,
            at_start: v.state.index == 0,
            at_end: v.state.index + 1 >= n,
            meta: row.map(|r| r.meta),
            edit_off,
            auto_advance: self.settings.library.auto_advance,
            announce: &announce,
            focus_close: v.focus_close,
            can_zoom,
            zoom,
            sharpness: self.sharpness,
            sharpness_status: sharpness::status(self.sharpness, &v.img),
            overlay,
        };
        let mut swipe = v.swipe;
        // Flaeche des Bereichs (Rest unter Menueleiste und Reitern).
        let rect = ui.available_rect_before_wrap();
        let out = loupe_ui::show(ui, &model, &mut self.loupe_picker, &mut swipe);
        // Lupengroesse in Geraetepixeln (Vorschaubild aus dem Cache).
        let ppp = ui.ctx().pixels_per_point();
        self.loupe_px = (rect.width().max(rect.height()) * ppp) as u32;
        self.loupe_zoom_drawn = out.drawn;
        self.loupe_sharp_drawn = out.overlay_drawn;
        if let Some(v) = self.loupe.as_mut() {
            v.swipe = swipe;
            v.zoom.view_px = out.view_px;
            if out.focused {
                v.focus_close = false;
            }
        }
        // Nur merken: ausgefuehrt in `logic()` (`tick_loupe`).
        self.loupe_reqs
            .extend(out.actions.into_iter().map(LoupeReq::Action));
    }

    /// Was der Zoom zeigt (`None` = eingepasst): Bild darunter, Kachel,
    /// Hinweis bzw. Status.
    fn loupe_zoom_model(
        &self,
        v: &LoupeView,
        image: Option<(egui::TextureId, [u32; 2])>,
    ) -> Option<ZoomModel> {
        let anchor = v.state.zoom?;
        let total = v.zoom.total?;
        let tile = v
            .zoom
            .cache
            .get()
            .filter(|k| k.image == v.img.id && k.out_size == total)
            // Anderer Edit-Stand (z. B. Batch, `.lumen`-Uebernahme): alte
            // Kachel weg, darunter bleibt das Basisbild bis zur neuen.
            .filter(|k| {
                v.zoom
                    .visible
                    .as_ref()
                    .is_some_and(|s| s.edit_hash == k.edit_hash)
            })
            .filter(|_| v.zoom.oom != OomStage::Preview)
            .and_then(|k| {
                self.renderer
                    .slot_texture(RenderSlot::Tile)
                    .map(|t| (t.0, k.out_tile))
            });
        let hint = match v.reach {
            Reach::Missing => Some(strings::LOUPE_ZOOM_MISSING),
            Reach::Offline => Some(strings::LOUPE_ZOOM_NO_ORIGINAL),
            _ if v.failed.is_some() || v.zoom.failed => Some(strings::LOUPE_ZOOM_NO_ORIGINAL),
            _ if v.zoom.oom == OomStage::Preview => Some(strings::LOUPE_ZOOM_OOM),
            _ if tile.is_some() => Some(strings::LOUPE_ZOOM_EDITED),
            _ => None,
        };
        // „Original wird dekodiert …“ nur, solange `Full` fehlt (Spec „1:1-Zoom
        // → Ablauf beim Einschalten“ Schritt 2); mit `Full` rendert nur noch
        // die Kachel (Abschluss-Review R1).
        let loading = (hint.is_none() && tile.is_none() && v.img.full.is_none())
            .then_some(strings::LOUPE_ZOOM_LOADING);
        // Overlay ueber dem Basisbild (verkleinerte Maske, nur ueber dem
        // Live-Bild) und ueber der Kachel (Kachel-Maske).
        let base_overlay = self.overlay_for(&v.img);
        let tile_overlay = tile
            .filter(|_| self.sharpness != SharpnessView::Off && v.img.sharp.map.is_some())
            .filter(|(_, t)| {
                v.zoom_sharp
                    .overlay
                    .as_ref()
                    .is_some_and(|(_, ot)| ot == t && !v.zoom_sharp.mask_err)
            })
            .and_then(|_| self.renderer.overlay_texture(RenderSlot::Tile).map(|t| t.0));
        Some(ZoomModel {
            anchor,
            total,
            base: image.map(|i| i.0),
            tile,
            hint,
            loading,
            base_overlay,
            tile_overlay,
        })
    }

    /// Was der letzte Frame im 1:1-Zoom gezeichnet hat (`None` = kein Zoom).
    pub fn __loupe_zoom_drawn(&self) -> Option<crate::loupe::zoom::ZoomDrawn> {
        self.loupe_zoom_drawn
    }

    /// Offene Anforderungen ausfuehren (Anfang von `tick_loupe`). Eine
    /// Anforderung kann eine weitere nachreichen (Aktion -> `dispatch` ->
    /// Befehl, „Im Editor öffnen“ -> `set_view` -> `EnterEditor`); die laufen
    /// im selben Durchgang. Hoechstens `LOUPE_REQ_ROUNDS` Runden als Schutz
    /// gegen eine Schleife, die sich selbst immer neu anfordert; was dann
    /// noch offen ist, bleibt in der Liste und `schedule()` bestellt den
    /// naechsten Frame.
    fn take_loupe_reqs(&mut self) {
        for _ in 0..LOUPE_REQ_ROUNDS {
            let reqs = std::mem::take(&mut self.loupe_reqs);
            if reqs.is_empty() {
                return;
            }
            for r in reqs {
                match r {
                    LoupeReq::Command(c) => self.loupe_command(c),
                    LoupeReq::Action(a) => self.on_loupe_action(a),
                    LoupeReq::Tile(id, double) => self.loupe_from_tile(id, double),
                    LoupeReq::EnterEditor => {
                        self.close_loupe(false);
                        self.close_compare(false);
                        self.rebuild_editor_gpu();
                    }
                    LoupeReq::FromEditor => self.loupe_from_editor(),
                    LoupeReq::LeaveFor(v) => self.leave_overlay_for(v),
                    LoupeReq::CompareOpen(t) => self.open_compare(t),
                    LoupeReq::CompareAction(a) => self.on_compare_action(a),
                }
            }
        }
    }
}

/// Schaerfe-Overlay (Task 7c): Zustand, Messauftrag, Overlays je Platz.
impl<R: Renderer> LumenApp<R> {
    /// Schaerfe-Anzeige (ein Zustand fuer Lupe und Vergleich).
    pub fn sharpness_view(&self) -> SharpnessView {
        self.sharpness
    }

    /// Messzeiten der Schaerfemessung je Bild (Diagnose `sharpness_ms`).
    pub fn sharpness_diag(&self) -> &crate::diag::SharpnessDiag {
        &self.sharpness_diag
    }

    /// Testhaken: Overlay-Textur eines Platzes.
    #[doc(hidden)]
    pub fn __overlay_texture(&self, s: RenderSlot) -> Option<(egui::TextureId, [u32; 2])> {
        self.renderer.overlay_texture(s)
    }

    /// Testhaken: was der letzte Frame der Lupe vom Overlay zeichnete
    /// (Basis = Overlay des Live-Bildes, Kachel = Overlay der Zoom-Kachel).
    #[doc(hidden)]
    pub fn __loupe_sharpness_drawn(&self) -> [bool; 2] {
        self.loupe_sharp_drawn
    }

    /// Neuer Zustand (Befehl, Knopf, Menue); Ansage nur bei einem Wechsel.
    /// Aus gibt alle Overlay-Texturen frei (Speicher nur bei eingeschaltetem
    /// Overlay, Spec „Leistung“).
    pub(super) fn set_sharpness(&mut self, v: SharpnessView) {
        if v == self.sharpness {
            return;
        }
        self.sharpness = v;
        self.library.announce(v.announcement().to_owned());
        if v != SharpnessView::Off {
            return;
        }
        for s in LOUPE_SLOTS {
            self.renderer.drop_overlay_slot(s);
        }
        if let Some(lv) = self.loupe.as_mut() {
            lv.zoom_sharp.overlay = None;
        }
        let bilder: Vec<&mut LoupeImage> = match (self.loupe.as_mut(), self.compare.as_mut()) {
            (Some(lv), _) => lv.images_mut().collect(),
            (None, Some(c)) => c.images.iter_mut().collect(),
            (None, None) => Vec::new(),
        };
        for i in bilder {
            i.sharp.overlay = None;
            i.sharp.overlay_err = false;
        }
    }

    /// Messauftrag nach sigma (Spec „Messverfahren“: gleicher Zeitpunkt,
    /// gleicher Speicher; hoechstens einer je Bild im Fenster): auf dem
    /// gehaltenen `Full`, mit dem vollen Rauschmodell (ohne Modell die
    /// Untergrenze), Kanten-Maske auf die Proxy-Kante (<= 2560).
    pub(super) fn sharp_request(
        prep: &LoupePrep<R::Prepared>,
        i: &mut LoupeImage,
        noise: Option<lumen_gpu::NoiseModel>,
    ) {
        if i.sharp.sent {
            return;
        }
        let Some(full) = i.sharp.full.take().or_else(|| i.full.clone()) else {
            return;
        };
        let lang = full.width.max(full.height);
        let noise = noise.unwrap_or_else(|| sharpness::floor_noise(lang));
        let edges_long_edge = i
            .proxy
            .as_ref()
            .map_or(lumen_raw::PROXY_MAX_LONG_EDGE, |p| p.width.max(p.height))
            .min(lumen_raw::PROXY_MAX_LONG_EDGE)
            .min(lang);
        let job = LoupePrepJob {
            slot: i.slot,
            generation: i.generation,
            job: PrepareJob::Sharpness {
                full,
                noise,
                edges_long_edge,
            },
        };
        i.sharp.sent = true;
        if let Err(e) = prep.send(job) {
            eprintln!("lumen: Schaerfemessung: {e}");
            i.sharp.failed = Some(SharpFail::Measure);
        }
    }

    /// Schluessel und Parameter des Overlays eines Bildes, wenn es eins
    /// haben soll: Anzeige an, Live-Bild, Messung da. Geometrie aus dem
    /// zuletzt entwickelten Stand (das Overlay liegt ueber genau diesem
    /// Bild).
    fn overlay_wanted(
        view: SharpnessView,
        i: &LoupeImage,
        out: Option<[u32; 2]>,
    ) -> Option<(OverlayKey, DevelopParams, Arc<lumen_gpu::SharpnessMap>)> {
        let mode = view.mode()?;
        if !i.live {
            return None;
        }
        let map = i.sharp.map.clone()?;
        let out = out?;
        let p = match &i.rendered {
            Some(stand) => params_for_state(stand, i.noise),
            None => Self::loupe_stand(i)?.1,
        };
        let key = OverlayKey::new(mode, out, &p.geometry, &map);
        Some((key, p, map))
    }

    /// Braucht der Platz ein neues Overlay? Anderer Schluessel, oder die
    /// Textur fehlt (Platz frei geworden) und der letzte Versuch scheiterte
    /// nicht.
    fn overlay_due(&self, i: &LoupeImage, key: &OverlayKey) -> bool {
        i.sharp.overlay.as_ref() != Some(key)
            || (!i.sharp.overlay_err && self.renderer.overlay_texture(i.slot).is_none())
    }

    /// Overlay-Pass fuer ein Bild; merkt den Schluessel auch bei einem
    /// Fehler (kein neuer Versuch je Frame, erst bei neuem Schluessel).
    fn overlay_render(
        renderer: &mut R,
        i: &mut LoupeImage,
        key: OverlayKey,
        p: &DevelopParams,
        map: &Arc<lumen_gpu::SharpnessMap>,
    ) -> bool {
        let r = renderer.render_overlay_slot(i.slot, map, p, key.mode);
        if let Err(e) = &r {
            // Kein altes Overlay (alte Darstellung/Geometrie) ueber dem Bild.
            eprintln!("lumen: Schaerfe-Overlay: {e}");
            renderer.drop_overlay_slot(i.slot);
        }
        i.sharp.overlay_err = r.is_err();
        i.sharp.overlay = Some(key);
        r.err().is_some_and(|e| e.oom)
    }

    /// Grafikspeicher voll beim Overlay-Pass (Abschluss-Review R1): wie beim
    /// Develop schaltet das Vorab-Entwickeln ab (Spec „Vorab laden …“);
    /// `angezeigt` = aktuelles Bild bzw. Kachel (zaehlt als `shown_oom`).
    /// Kein neuer Versuch fuer das Overlay selbst (`overlay_err` bleibt).
    fn loupe_overlay_oom(&mut self, angezeigt: bool) {
        if angezeigt {
            self.loupe_counters.shown_oom += 1;
        }
        if self.loupe.as_ref().is_some_and(|v| !v.prefetch_off) {
            self.loupe_prefetch_disable();
        }
    }

    /// Overlay des aktuellen Lupenbildes (auch im Zoom ueber dem Basisbild).
    fn loupe_overlay_current(&mut self) {
        let out = self.renderer.slot_texture(CURRENT_SLOT).map(|t| t.1);
        let Some(v) = self.loupe.as_ref() else {
            return;
        };
        let Some((key, p, map)) = Self::overlay_wanted(self.sharpness, &v.img, out) else {
            return;
        };
        if !self.overlay_due(&v.img, &key) {
            return;
        }
        let oom = self
            .loupe
            .as_mut()
            .is_some_and(|v| Self::overlay_render(&mut self.renderer, &mut v.img, key, &p, &map));
        if oom {
            self.loupe_overlay_oom(true);
        }
    }

    /// Overlay der Zoom-Kachel: mit Kachel-Maske, sobald sie da ist, sonst
    /// aus der verkleinerten Maske (nie keins).
    fn loupe_overlay_tile(&mut self) {
        let Some(mode) = self.sharpness.mode() else {
            return;
        };
        let tile_tex = self.renderer.overlay_texture(RenderSlot::Tile).is_some();
        let kachel = self.renderer.slot_texture(RenderSlot::Tile).is_some();
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        if !v.zoom.active() || !kachel {
            return;
        }
        let (Some(map), Some(k)) = (v.img.sharp.map.clone(), v.zoom.cache.get().cloned()) else {
            return;
        };
        if k.image != v.img.id {
            return;
        }
        let Some((_, p)) = Self::loupe_stand(&v.img) else {
            return;
        };
        let key = (
            OverlayKey::new(mode, k.out_size, &p.geometry, &map),
            k.out_tile,
        );
        if v.zoom_sharp.overlay.as_ref() == Some(&key) && tile_tex {
            return;
        }
        if v.zoom_sharp.overlay.as_ref() == Some(&key) && v.zoom_sharp.mask_err {
            return;
        }
        let r = self
            .renderer
            .render_overlay_slot(RenderSlot::Tile, &map, &p, mode);
        if let Err(e) = &r {
            eprintln!("lumen: Schaerfe-Overlay Kachel: {e}");
            self.renderer.drop_overlay_slot(RenderSlot::Tile);
        }
        v.zoom_sharp.mask_err = r.is_err();
        v.zoom_sharp.overlay = Some(key);
        if r.err().is_some_and(|e| e.oom) {
            self.loupe_overlay_oom(true);
        }
    }

    /// Wartet ein Nachbar auf sein Overlay?
    fn loupe_overlay_neighbor_due(&self) -> bool {
        let Some(v) = self.loupe.as_ref() else {
            return false;
        };
        v.neighbors.iter().flatten().any(|n| {
            let out = self.renderer.slot_texture(n.slot).map(|t| t.1);
            Self::overlay_wanted(self.sharpness, n, out)
                .is_some_and(|(k, _, _)| self.overlay_due(n, &k))
        })
    }

    /// Hoechstens ein Nachbar-Overlay je Vorab-Frame (Richtung zuerst).
    /// `true` = ein weiterer wartet.
    fn loupe_overlay_neighbor(&mut self) -> bool {
        let Some(v) = self.loupe.as_ref() else {
            return false;
        };
        let want = prefetch::window_ids(&self.loupe_ids, v.state.index, v.state.direction);
        let mut offen: Vec<(
            usize,
            OverlayKey,
            DevelopParams,
            Arc<lumen_gpu::SharpnessMap>,
        )> = Vec::new();
        for id in want[1..].iter().flatten() {
            let Some(k) = v
                .neighbors
                .iter()
                .position(|n| n.as_ref().is_some_and(|n| n.id == *id))
            else {
                continue;
            };
            let Some(n) = v.neighbors[k].as_ref() else {
                continue;
            };
            let out = self.renderer.slot_texture(n.slot).map(|t| t.1);
            if let Some((key, p, map)) = Self::overlay_wanted(self.sharpness, n, out)
                && self.overlay_due(n, &key)
            {
                offen.push((k, key, p, map));
            }
        }
        let mut it = offen.into_iter();
        let Some((k, key, p, map)) = it.next() else {
            return false;
        };
        let oom = self
            .loupe
            .as_mut()
            .and_then(|v| v.neighbors[k].as_mut())
            .is_some_and(|n| Self::overlay_render(&mut self.renderer, n, key, &p, &map));
        if oom {
            self.loupe_overlay_oom(false);
            return false;
        }
        it.next().is_some()
    }

    /// Overlays beider Vergleichsbilder (dieselbe absolute Farbskala, keine
    /// Normierung je Bild).
    pub(super) fn compare_overlays(&mut self) {
        for k in 0..2 {
            let Some(c) = self.compare.as_ref() else {
                return;
            };
            let i = &c.images[k];
            let out = self.renderer.slot_texture(i.slot).map(|t| t.1);
            let Some((key, p, map)) = Self::overlay_wanted(self.sharpness, i, out) else {
                continue;
            };
            if !self.overlay_due(i, &key) {
                continue;
            }
            let oom = self.compare.as_mut().is_some_and(|c| {
                Self::overlay_render(&mut self.renderer, &mut c.images[k], key, &p, &map)
            });
            if oom {
                self.loupe_counters.shown_oom += 1;
            }
        }
    }

    /// Overlay-Textur eines Bildes zum Zeichnen (nur ueber dem Live-Bild).
    pub(super) fn overlay_for(&self, i: &LoupeImage) -> Option<egui::TextureId> {
        if self.sharpness == SharpnessView::Off || !i.live || i.sharp.map.is_none() {
            return None;
        }
        self.renderer.overlay_texture(i.slot).map(|t| t.0)
    }
}

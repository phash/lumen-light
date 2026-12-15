//! Verdrahtung der Lupe in `LumenApp` (Teilmodul von `app`, damit es die
//! Felder der App lesen darf). Alle Arbeit laeuft in `logic()`
//! (`tick_loupe`); `draw_loupe`, Kachel-Aktionen und `dispatch` merken sich
//! nur eine `LoupeReq`.

use std::sync::Arc;

use lumen_catalog::schema::ImageRow;
use lumen_catalog::{EditRow, ImageId, VolumeKind};
use lumen_core::editor::EditorState;
use lumen_core::library::loupe::{ListChange, LoupeState};
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::library::view_prefs::LibraryView;

use super::LumenApp;
use crate::catalog_bridge::thumb_io::ThumbIo;
use crate::clock::Millis;
use crate::loupe::ui::{self as loupe_ui, LoupeAction, LoupeModel};
use crate::loupe::{
    CURRENT_SLOT, EditWait, Instant, InstantSource, LoupeOpenEvent, LoupePrepJob, LoupeReq,
    LoupeView, OpenedFrom, Reach, THUMB_REFRESH_MS, sidecar_text,
};
use crate::params::params_for_state;
use crate::render::{PrepareJob, PreparedValue, RenderSlot, Renderer, denoise_drag_edge};
use crate::strings;
use crate::thumb_jobs::EditorThumbReq;
use crate::ui::ids;

/// Runden je `take_loupe_reqs` (heute ist die laengste Kette 3: Aktion ->
/// Befehl -> `EnterEditor`).
const LOUPE_REQ_ROUNDS: usize = 8;

/// Alle Plaetze, die die Lupe belegen kann (Task 5 nutzt 1 und 2).
const LOUPE_SLOTS: [RenderSlot; 4] = [
    RenderSlot::Loupe(0),
    RenderSlot::Loupe(1),
    RenderSlot::Loupe(2),
    RenderSlot::Tile,
];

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
        if self.loupe.is_some() || self.catalog.is_none() {
            return;
        }
        let ids: Vec<i64> = self.library.ids().iter().map(|i| i.0).collect();
        let Some(state) = LoupeState::open(&ids, id.0, from == OpenedFrom::Key) else {
            return;
        };
        self.library.set_active(id);
        if !self.editor_gpu_released {
            self.renderer.release_editor_gpu();
            self.editor_gpu_released = true;
            self.last_render = None;
            if let Some(s) = self.session.as_mut() {
                s.proxy_installed = false;
            }
        }
        self.loupe_gen += 1;
        let now = self.clock.now();
        let mut v = LoupeView::new(state, from, self.loupe_gen, now);
        v.focus_close = true;
        self.loupe = Some(v);
        self.loupe_ids = ids;
        self.loupe_picker = Default::default();
        self.loupe_show();
    }

    /// Lupe schliessen; Fokus auf das zuletzt gezeigte Bild
    /// (`Library.tsx:312-324`), ausser die Liste ist leer.
    pub fn close_loupe(&mut self, focus: bool) {
        let Some(v) = self.loupe.take() else {
            return;
        };
        self.loupe_open.cancel(v.state.current);
        for s in LOUPE_SLOTS {
            self.renderer.drop_slot(s);
        }
        self.loupe_io = None;
        self.loupe_refresh_at = None;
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

    /// Generation, Zeile und Auftraege fuer das aktuelle Bild der Lupe.
    fn loupe_show(&mut self) {
        let now = self.clock.now();
        self.loupe_gen += 1;
        let generation = self.loupe_gen;
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        v.reset_image(generation, now);
        self.renderer.drop_slot(CURRENT_SLOT);
        self.loupe_picker = Default::default();
        let id = ImageId(v.state.current);
        // Sofortbild a: Kachel-Textur der Bibliothek (nicht die grauen
        // abgelehnter Bilder, H2c).
        if let Some(t) = self.library.textures.get(id).filter(|t| !t.grey) {
            v.instant = Some(Instant {
                tex: t.tex.clone(),
                size: [t.w, t.h],
                source: InstantSource::TileLru,
                kind: Some(t.kind),
                edit_hash: t.edit_hash,
                is_1600: t.is_1600,
            });
        }
        // Sofortbild b: eigener Lesezugriff in Lupengroesse.
        if self.loupe_io.is_none()
            && let Some(port) = self.catalog.as_deref()
        {
            self.loupe_io = Some(ThumbIo::with_threads(
                port.thumbs_path(),
                Arc::clone(&self.waker),
                1,
            ));
        }
        if let Some(io) = &self.loupe_io {
            io.request(id, self.loupe_px);
        }
        match self.library.rows.peek(id).cloned() {
            Some(row) => self.loupe_row(row),
            None => {
                if let Some(port) = self.catalog.as_deref() {
                    self.library.fetch_rows(port, vec![id]);
                }
            }
        }
    }

    /// Zeile des aktuellen Bildes ist da: Erreichbarkeit, Decode, Edit.
    fn loupe_row(&mut self, row: ImageRow) {
        let reach = self.loupe_reach(&row);
        let req = self.library.next_req();
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        v.reach = reach;
        let id = row.id;
        let path = row.path.clone();
        v.row = Some(row);
        if let Reach::Ok { no_mmap } = reach {
            v.decoding = true;
            self.loupe_open.request(
                [Some((id.0, path, no_mmap)), None, None],
                v.state.direction,
                v.generation,
            );
        }
        v.edit = EditWait::Waiting(req);
        if let Some(port) = self.catalog.as_deref() {
            port.read_edit(id, req);
        }
    }

    /// Wie `availability` des Editors, als Zustand der Lupe.
    fn loupe_reach(&self, row: &ImageRow) -> Reach {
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
        let alt = v.state.current;
        let Some(text) = v.state.go_to(ids, ziel, None, &names) else {
            return;
        };
        self.loupe_open.cancel(alt);
        self.loupe_announce(text);
        self.events
            .emit(crate::events::AppEvent::Interaction(self.clock.now()));
        self.loupe_show();
    }

    /// Meta aus der Leiste fuer das aktuelle Bild, danach Auto-Weiter.
    fn loupe_meta(&mut self, patch: ImageMetaPatch) {
        let Some(id) = self.loupe.as_ref().map(|v| ImageId(v.state.current)) else {
            return;
        };
        self.library_set_meta(vec![id], patch);
        self.events
            .emit(crate::events::AppEvent::Interaction(self.clock.now()));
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
        let alt = v.state.current;
        if let Some(text) = v.state.after_meta(&self.loupe_ids, &patch, auto, &names) {
            self.loupe_open.cancel(alt);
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
        self.close_loupe(false);
        self.library.set_active(id);
        self.open_catalog_image(id);
    }

    /// Antwort auf `read_edit` (Lesethread des Katalogs).
    pub(super) fn on_loupe_edit_read(&mut self, req: u64, row: Option<Box<EditRow>>) {
        if let Some(v) = self.loupe.as_mut()
            && v.edit == EditWait::Waiting(req)
        {
            v.edit = EditWait::Loaded(row);
        }
    }

    /// Die GPU-Mittel des Editors neu aufbauen (Zurueckwechseln in den
    /// Editor nach der Lupe): Proxy der Sitzung ueber `lumen-loupe-prep`.
    pub(super) fn rebuild_editor_gpu(&mut self) {
        if !self.editor_gpu_released || self.loupe.is_some() {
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
            },
        };
        self.editor_gpu_released = false;
        if let Err(e) = self.loupe_prep.send(job) {
            eprintln!("lumen: Editor-Neuaufbau: {e}");
        }
    }

    /// Je `logic()`: Ereignisse von Decode, Upload und Vorschaubild-Lesen,
    /// Zeile nachholen, Live-Bild rendern, Vorschaubild auffrischen.
    pub(super) fn tick_loupe(&mut self, ctx: &egui::Context, now: Millis) {
        self.take_loupe_reqs();
        // Upload-Ergebnisse (auch der Editor-Neuaufbau nach der Lupe).
        for (slot, generation, r) in self.loupe_prep.poll() {
            match (slot, r) {
                (RenderSlot::Editor, Ok(p)) => {
                    let passt = self
                        .session
                        .as_ref()
                        .is_some_and(|s| s.generation == generation)
                        && !self.editor_gpu_released
                        && self.loupe.is_none();
                    if passt {
                        // Gleicher Ablauf wie der Proxy aus `lumen-prepare`:
                        // Vorher-Seite neu, `clear_stale`, Rauschmodell.
                        self.install_editor_proxy(generation, p, true);
                    }
                }
                (s, Ok(p)) => {
                    if let Some(v) = self.loupe.as_mut()
                        && s == CURRENT_SLOT
                        && v.generation == generation
                    {
                        v.noise = p.noise().map(|n| n.1);
                        self.renderer.install_slot(s, p);
                        v.installed = true;
                    }
                }
                (_, Err(e)) => eprintln!("lumen: Lupe hochladen: {e}"),
            }
        }
        let Some(gen_jetzt) = self.loupe.as_ref().map(|v| v.generation) else {
            return;
        };
        // Zeile nachgeladen bzw. neu (Meta, Edit-Hash, Begleitdatei).
        if let Some(v) = self.loupe.as_ref()
            && let Some(row) = self.library.rows.peek(ImageId(v.state.current))
            && v.row.as_ref() != Some(row)
        {
            let row = row.clone();
            if v.row.is_none() {
                self.loupe_row(row);
            } else if let Some(v) = self.loupe.as_mut() {
                v.row = Some(row);
            }
        }
        // Liste der Bibliothek geaendert (Neuladen, Filter, Entfernen).
        if self.library.ids().len() != self.loupe_ids.len()
            || self
                .library
                .ids()
                .iter()
                .zip(&self.loupe_ids)
                .any(|(a, b)| a.0 != *b)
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
            let alt = v.state.current;
            match v.state.on_list_changed(ids, &names) {
                ListChange::Kept => {}
                ListChange::Moved { announce } => {
                    self.loupe_open.cancel(alt);
                    self.loupe_announce(announce);
                    self.loupe_show();
                }
                ListChange::Empty => {
                    self.close_loupe(false);
                    self.library
                        .request_widget_focus(ids::LIBRARY_HEADING.to_owned());
                    return;
                }
            }
        }
        // Decode-Ereignisse.
        for e in self.loupe_open.poll() {
            let Some(v) = self.loupe.as_mut() else {
                break;
            };
            if e.generation() != v.generation || e.id() != v.state.current {
                continue;
            }
            match e {
                LoupeOpenEvent::Preview {
                    width,
                    height,
                    rgba,
                    ..
                } => {
                    if v.instant.is_none() && width > 0 && height > 0 {
                        let tex = ctx.load_texture(
                            "lumen-loupe-embedded",
                            egui::ColorImage::from_rgba_unmultiplied(
                                [width as usize, height as usize],
                                &rgba,
                            ),
                            egui::TextureOptions::LINEAR,
                        );
                        v.instant = Some(Instant {
                            tex,
                            size: [width, height],
                            source: InstantSource::Embedded,
                            kind: None,
                            edit_hash: None,
                            is_1600: false,
                        });
                    }
                }
                LoupeOpenEvent::Editable {
                    proxy,
                    meta,
                    generation,
                    ..
                } => {
                    v.meta = Some(meta);
                    v.decoding = false;
                    let job = LoupePrepJob {
                        slot: CURRENT_SLOT,
                        generation,
                        job: PrepareJob::Proxy {
                            generation,
                            proxy: Arc::clone(&proxy),
                            drag_edge: 0,
                            denoise_drag_edge: 0,
                        },
                    };
                    v.proxy = Some(proxy);
                    if let Err(e) = self.loupe_prep.send(job) {
                        eprintln!("lumen: Lupe hochladen: {e}");
                    }
                }
                // Vollbild braucht erst der Zoom (Task 6).
                LoupeOpenEvent::Full { .. } => {}
                LoupeOpenEvent::Failed { err, .. } => {
                    v.decoding = false;
                    v.failed = Some(err);
                }
            }
        }
        // Vorschaubild aus dem Cache in Lupengroesse.
        if let Some(io) = &self.loupe_io {
            while let Some(l) = io.try_recv() {
                let Some(v) = self.loupe.as_mut() else {
                    break;
                };
                if l.id.0 != v.state.current || v.live {
                    continue;
                }
                // Ersetzt das Sofortbild nur, wenn es groesser ist (1600er
                // statt 400er der Kachel).
                let besser = v
                    .instant
                    .as_ref()
                    .is_none_or(|i| l.w.max(l.h) > i.size[0].max(i.size[1]));
                if besser {
                    let tex = ctx.load_texture(
                        "lumen-loupe-cache",
                        egui::ColorImage::from_rgba_unmultiplied(
                            [l.w as usize, l.h as usize],
                            &l.rgba,
                        ),
                        egui::TextureOptions::LINEAR,
                    );
                    v.instant = Some(Instant {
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
            while io.try_recv_retry().is_some() {}
            while io.try_recv_dropped().is_some() {}
        }
        self.loupe_render();
        self.loupe_refresh_thumb(now);
        if self
            .loupe
            .as_ref()
            .is_some_and(|v| v.generation == gen_jetzt && (v.decoding || !v.installed))
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// Live-Bild rendern, sobald Proxy und Edit-Stand da sind und sich der
    /// Stand geaendert hat. Der Stand geht wie im Editor durch
    /// `apply_edit_state` (Klemmen, Spec-Autor 9).
    fn loupe_render(&mut self) {
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        if !v.installed {
            return;
        }
        let Some(stand) = v.edit_state() else {
            return;
        };
        let mut st = EditorState::new();
        st.apply_edit_state(stand);
        let stand = st.to_edit_state();
        if v.rendered.as_ref() == Some(&stand) {
            return;
        }
        let p = params_for_state(&stand, v.noise);
        match self.renderer.render_slot(CURRENT_SLOT, &p) {
            Ok(()) => {
                v.live = true;
                v.rendered = Some(stand);
            }
            Err(e) => {
                eprintln!("lumen: Lupe rendern: {e}");
                v.rendered = Some(stand);
            }
        }
    }

    /// Bearbeitetes Bild mit veraltetem Cache-Eintrag: nach 2 s auf dem Bild
    /// ein Vorschaubild aus dem Platz der Lupe (Spec „Vorschaubild
    /// auffrischen“). Unbearbeitete Bilder schreiben nie in den Cache.
    fn loupe_refresh_thumb(&mut self, now: Millis) {
        // Frist nur, solange ein Auffrischen wirklich aussteht (`schedule`
        // weckt `logic()` dann ohne Eingabe).
        self.loupe_refresh_at = None;
        let Some(v) = self.loupe.as_mut() else {
            return;
        };
        if v.refreshed || !v.live || v.state.zoom.is_some() || self.thumbs.editor_pending() {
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
        let Some(row) = v.row.as_ref() else {
            return;
        };
        let Some(stand) = v.rendered.clone() else {
            return;
        };
        v.refreshed = true;
        let src_sig = lumen_catalog::thumbs::src_sig_stat(row.size, row.mtime_ns);
        let id = row.id;
        let p = params_for_state(&stand, v.noise);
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
            cmd::LIBRARY_AUTO_ADVANCE => {
                let an = !self.settings.library.auto_advance;
                self.update_settings(|s| s.library.auto_advance = an);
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

    /// Zeichnet die Lupe (nur `ui()`).
    pub(super) fn draw_loupe(&mut self, ctx: &egui::Context) {
        let Some(v) = self.loupe.as_ref() else {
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
        };
        let mut swipe = v.swipe;
        let out = loupe_ui::show(ctx, &model, &mut self.loupe_picker, &mut swipe);
        // Lupengroesse in Geraetepixeln (Vorschaubild aus dem Cache).
        let ppp = ctx.pixels_per_point();
        let rect = ctx.content_rect();
        self.loupe_px = (rect.width().max(rect.height()) * ppp) as u32;
        if let Some(v) = self.loupe.as_mut() {
            v.swipe = swipe;
            if out.focused {
                v.focus_close = false;
            }
        }
        // Nur merken: ausgefuehrt in `logic()` (`tick_loupe`).
        self.loupe_reqs
            .extend(out.actions.into_iter().map(LoupeReq::Action));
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
                        self.rebuild_editor_gpu();
                    }
                }
            }
        }
    }
}

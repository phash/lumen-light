//! Vorschaubild-Auftraege der App (Plan N6 Task 20, Spec „Vorschaubild-
//! Cache“, A15, A16, A42, A54).
//!
//! Der Katalog kennt keine GPU (A15): `CatalogEvent::ThumbWanted` wird hier
//! zu einem `ThumbJob` fuer den Hintergrund-Renderer (`lumen_gpu::thumb`,
//! hinter dem Trait `ThumbBackend`, damit kittests eine Attrappe nutzen);
//! fertige Pixel kodiert `lumen-io` zu JPEG (`RawThumb::encode`), die App
//! reicht sie mit der `src_sig` des Auftrags an `store_thumb`.
//!
//! Dazu der Zustand des Editor-Vorschaubilds (nach Verlassen eines
//! bearbeiteten Bildes bzw. `EDITOR_THUMB_QUIET_MS` ohne Edit-Aenderung,
//! nie waehrend eines Zugs) und die Anbindung an den `GpuScheduler`: jede
//! Edit-Aenderung pausiert den Hintergrund (`on_interaction`), der Editor-
//! Decode ebenso (`set_foreground_decode`), die GPU-Zeiten der letzten
//! `diag::INTERACTIVE_FRAMES` Editor-Frames bestimmen das Budget.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use lumen_catalog::edit_hash::edit_hash;
use lumen_catalog::thumbs::encode_thumb;
use lumen_catalog::{ImageId, RenderedThumb, ThumbKind};
use lumen_core::edit_state::ImageEditState;
use lumen_gpu::thumb::{THUMB_RENDER_EDGE, THUMB_SMALL_EDGE};
use lumen_gpu::{GpuScheduler, SchedClock, ThumbJob, ThumbOutput, ThumbRenderer};
use lumen_raw::ThumbPixels;

use crate::clock::{Clock, Millis};
use crate::diag::InteractiveWindow;
use crate::params::params_for_state;

/// Editor-Vorschaubild nach so langer Ruhe ohne Edit-Aenderung.
pub const EDITOR_THUMB_QUIET_MS: u64 = 2_000;

/// Editor-Frames aelter als das zaehlen nicht mehr fuer das Budget
/// (Review r2 GPU-6 App-Teil, APPEDITOR-8/APPLIBRARY-6): ruht der Editor,
/// gilt p95 = 0, sonst sperrte ein alter Wert den Hintergrund unbegrenzt.
pub const EDITOR_FRAMES_MAX_AGE_MS: u64 = 1_000;

/// So lange Budget 0, dann zeigt die Jobleiste „wartet auf GPU-Budget“.
pub const GPU_WAIT_HINT_MS: u64 = 2_000;

/// Hintergrund-Renderer aus Sicht der App (`ThumbRenderer`, in Tests eine
/// Attrappe).
pub trait ThumbBackend: Send {
    fn enqueue(&self, job: ThumbJob);
    fn prioritize(&self, ids: &[i64]);
    fn try_recv(&self) -> Option<ThumbOutput>;
    fn device_lost(&self);
}

impl ThumbBackend for ThumbRenderer {
    fn enqueue(&self, job: ThumbJob) {
        ThumbRenderer::enqueue(self, job);
    }
    fn prioritize(&self, ids: &[i64]) {
        ThumbRenderer::prioritize(self, ids);
    }
    fn try_recv(&self) -> Option<ThumbOutput> {
        ThumbRenderer::try_recv(self)
    }
    fn device_lost(&self) {
        ThumbRenderer::device_lost(self);
    }
}

/// Uhr des Schedulers = Uhr der App (Tests: `FakeClock`).
pub struct AppSchedClock(pub Arc<dyn Clock>);

impl SchedClock for AppSchedClock {
    fn now_ms(&self) -> u64 {
        self.0.now()
    }
}

/// Von aussen: Scheduler (geteilt mit dem Hintergrund-Renderer) und der
/// Renderer selbst (`None` = keine Hintergrund-Renders, z. B. ohne Katalog).
pub struct ThumbDeps {
    pub sched: Arc<GpuScheduler>,
    pub backend: Option<Box<dyn ThumbBackend>>,
}

/// Fertige Pixel eines Vorschaubilds, bevor `lumen-io` sie kodiert.
#[derive(Debug, Clone, PartialEq)]
pub struct RawThumb {
    pub kind: ThumbKind,
    pub src_sig: [u8; 32],
    pub edit_hash: Option<[u8; 32]>,
    /// Schon verkleinerte 400er (Hintergrund); `None` = aus `large`.
    pub small: Option<(u32, u32, Vec<u8>)>,
    /// Render in voller Groesse (lange Kante bis 1600).
    pub large: Option<(u32, u32, Vec<u8>)>,
    /// `true`: `large` ist die 1600er des Hintergrund-Renderers (der sie nur
    /// liefert, wenn er bei Zielkante 1600 gerendert hat, A52); `false`
    /// (Editor): eine 1600er-Datei nur, wenn die lange Kante 1600 erreicht
    /// (kleiner Proxy = keine 1600er).
    pub large_is_1600: bool,
}

impl RawThumb {
    /// JPEG 400 (und 1600) wie die eingebetteten Vorschaubilder
    /// (`encode_thumb`: Box-Verkleinerung, Qualitaet 85). Laeuft auf
    /// `lumen-io`. `None`, wenn keine brauchbaren Pixel da sind.
    pub fn encode(self) -> Option<RenderedThumb> {
        let px = |(w, h, rgba): (u32, u32, Vec<u8>)| ThumbPixels {
            w,
            h,
            rgba,
            from_embedded: false,
        };
        let large = self.large.map(px);
        let small = self.small.map(px);
        let quelle400 = small.as_ref().or(large.as_ref())?;
        let (w400, h400, jpeg400) = encode_thumb(quelle400, THUMB_SMALL_EDGE);
        if jpeg400.is_empty() {
            return None;
        }
        let jpeg1600 = large
            .as_ref()
            .filter(|l| self.large_is_1600 || l.w.max(l.h) >= THUMB_RENDER_EDGE)
            .map(|l| encode_thumb(l, THUMB_RENDER_EDGE))
            .filter(|(_, _, j)| !j.is_empty());
        Some(RenderedThumb {
            kind: self.kind,
            src_sig: self.src_sig,
            edit_hash: self.edit_hash,
            w400,
            h400,
            jpeg400,
            jpeg1600,
        })
    }
}

/// Auftrag aus `ThumbWanted`: `Developed` mit `params_for_state(edit,
/// None)` (der Renderer schaetzt das Rauschmodell auf dem vollen Decode,
/// Ruling 5) und dem Edit-Hash; `Decoded`/`Embedded` ohne Parameter (PV2-
/// Standard im Renderer).
pub fn job_from_wanted(
    id: ImageId,
    kind: ThumbKind,
    path: PathBuf,
    no_mmap: bool,
    src_sig: [u8; 32],
    edit: Option<&ImageEditState>,
) -> ThumbJob {
    let edit = edit.filter(|_| kind == ThumbKind::Developed);
    ThumbJob {
        image_id: id.0,
        path,
        no_mmap,
        src_sig,
        params: edit.map(|e| params_for_state(e, None)),
        edit_hash: edit.map(edit_hash),
    }
}

/// Ergebnis des Hintergrund-Renderers → Pixel fuer `lumen-io`; `None` bei
/// Fehler (die eingebettete Vorschau bleibt).
pub fn raw_from_output(o: ThumbOutput) -> Option<(ImageId, RawThumb)> {
    if let Some(e) = &o.error {
        eprintln!("lumen: Vorschaubild {} nicht gerendert: {e}", o.image_id);
        return None;
    }
    let kind = if o.edit_hash.is_some() {
        ThumbKind::Developed
    } else {
        ThumbKind::Decoded
    };
    let small = Some(o.rgba400).filter(|(w, h, px)| *w > 0 && *h > 0 && !px.is_empty());
    let raw = RawThumb {
        kind,
        src_sig: o.src_sig,
        edit_hash: o.edit_hash,
        small,
        large: o.rgba1600,
        large_is_1600: true,
    };
    (raw.small.is_some() || raw.large.is_some()).then_some((ImageId(o.image_id), raw))
}

/// Ein beauftragtes Editor-Vorschaubild (Readback laeuft).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorThumbReq {
    pub id: ImageId,
    pub src_sig: [u8; 32],
    pub edit_hash: [u8; 32],
}

/// Zustand der Vorschaubild-Auftraege in der App.
pub struct ThumbJobs {
    sched: Option<Arc<GpuScheduler>>,
    backend: Option<Box<dyn ThumbBackend>>,
    frames: InteractiveWindow,
    prio: Vec<ImageId>,
    /// Edit-Aenderung im Editor seit dem letzten Editor-Vorschaubild.
    editor_changed: Option<Millis>,
    /// Edit-Hash des zuletzt beauftragten Editor-Vorschaubilds je Bild.
    editor_done: HashMap<ImageId, [u8; 32]>,
    editor_pending: Option<EditorThumbReq>,
    /// Zeitpunkt des letzten Editor-Frames mit GPU-Zeit.
    last_frame_at: Option<Millis>,
    /// Seit wann das Hintergrund-Budget 0 ist.
    budget_zero_since: Option<Millis>,
}

impl ThumbJobs {
    pub fn new(deps: Option<ThumbDeps>) -> ThumbJobs {
        let (sched, backend) = match deps {
            Some(d) => (Some(d.sched), d.backend),
            None => (None, None),
        };
        ThumbJobs {
            sched,
            backend,
            frames: InteractiveWindow::default(),
            prio: Vec::new(),
            editor_changed: None,
            editor_done: HashMap::new(),
            editor_pending: None,
            last_frame_at: None,
            budget_zero_since: None,
        }
    }

    /// Edit-Aenderung im Editor (Regler, Taste, Undo/Redo, Maske):
    /// Hintergrund pausiert; `editor_thumb` merkt sie fuer das Editor-
    /// Vorschaubild (nur Katalog-Bilder).
    pub fn on_edit_change(&mut self, now: Millis, editor_thumb: bool) {
        if let Some(s) = &self.sched {
            s.on_interaction();
        }
        if editor_thumb {
            self.editor_changed = Some(now);
        }
    }

    /// Editor dekodiert (Oeffnen bis `Full`).
    pub fn set_foreground_decode(&self, on: bool) {
        if let Some(s) = &self.sched
            && s.foreground_decode() != on
        {
            s.set_foreground_decode(on);
        }
    }

    /// GPU-Zeiten neuer Editor-Frames; ohne Editor-Sitzung zaehlt 0,
    /// ebenso nach `EDITOR_FRAMES_MAX_AGE_MS` ohne neuen Frame (das
    /// Fenster wird dann geleert).
    pub fn note_frames(&mut self, ms: &[f64], editor_active: bool, now: Millis) {
        if !ms.is_empty() {
            self.last_frame_at = Some(now);
        }
        for v in ms {
            self.frames.push(*v);
        }
        let frisch = self
            .last_frame_at
            .is_some_and(|t| now.saturating_sub(t) <= EDITOR_FRAMES_MAX_AGE_MS);
        if !frisch && !self.frames.is_empty() {
            self.frames = InteractiveWindow::default();
        }
        let Some(s) = &self.sched else {
            return;
        };
        s.set_interactive_p95(if editor_active && frisch {
            self.frames.p95()
        } else {
            0.0
        });
        if s.budget_ms() <= 0.0 {
            self.budget_zero_since.get_or_insert(now);
        } else {
            self.budget_zero_since = None;
        }
    }

    /// Wann das p95 altert (`logic()` muss dann laufen, sonst bliebe das
    /// Budget bis zur naechsten Eingabe 0). `None` = nichts zu altern.
    pub fn p95_deadline(&self) -> Option<Millis> {
        if self.frames.is_empty() {
            return None;
        }
        self.last_frame_at
            .map(|t| t.saturating_add(EDITOR_FRAMES_MAX_AGE_MS + 1))
    }

    /// Hintergrund wartet seit `GPU_WAIT_HINT_MS` auf Budget (Jobleiste).
    pub fn gpu_budget_waiting(&self, now: Millis) -> bool {
        self.budget_zero_since
            .is_some_and(|t| now.saturating_sub(t) >= GPU_WAIT_HINT_MS)
    }

    /// Restzeit, bis `gpu_budget_waiting` wahr wird (Frame bestellen).
    pub fn gpu_wait_hint_deadline(&self) -> Option<Millis> {
        self.budget_zero_since
            .map(|t| t.saturating_add(GPU_WAIT_HINT_MS))
    }

    /// `ThumbWanted` → Auftrag an den Hintergrund-Renderer.
    pub fn on_wanted(&mut self, job: ThumbJob) {
        if let Some(b) = &self.backend {
            b.enqueue(job);
        }
    }

    /// Sichtbare Bilder zuerst (nur bei Aenderung weitergereicht).
    pub fn prioritize(&mut self, visible: &[ImageId]) {
        if self.prio == visible {
            return;
        }
        self.prio = visible.to_vec();
        if let Some(b) = &self.backend {
            let ids: Vec<i64> = visible.iter().map(|i| i.0).collect();
            b.prioritize(&ids);
        }
    }

    /// Fertige Hintergrund-Ergebnisse (nicht blockierend).
    pub fn take_outputs(&mut self) -> Vec<(ImageId, RawThumb)> {
        let Some(b) = &self.backend else {
            return Vec::new();
        };
        std::iter::from_fn(|| b.try_recv())
            .filter_map(raw_from_output)
            .collect()
    }

    /// Geraet verloren: Hintergrund haelt an, die Auftraege bleiben.
    pub fn device_lost(&self) {
        if let Some(b) = &self.backend {
            b.device_lost();
        }
    }

    /// Wartet eine Edit-Aenderung auf ein Editor-Vorschaubild?
    pub fn editor_changed(&self) -> Option<Millis> {
        self.editor_changed
    }

    /// Ruhezeit abgelaufen? `None` = nichts offen; `Some(0)` = jetzt.
    pub fn editor_quiet_rest(&self, now: Millis) -> Option<u64> {
        let t = self.editor_changed?;
        Some(t.saturating_add(EDITOR_THUMB_QUIET_MS).saturating_sub(now))
    }

    /// Gleicher Stand schon beauftragt? Dann nichts tun (und die Aenderung
    /// vergessen).
    pub fn editor_already(&mut self, id: ImageId, hash: [u8; 32]) -> bool {
        let gleich = self.editor_done.get(&id) == Some(&hash);
        if gleich {
            self.editor_changed = None;
        }
        gleich
    }

    /// Editor-Vorschaubild beauftragt (bzw. aufgegeben: `req = None`).
    pub fn editor_started(&mut self, req: Option<EditorThumbReq>) {
        self.editor_changed = None;
        if let Some(r) = req {
            self.editor_done.insert(r.id, r.edit_hash);
            self.editor_pending = Some(r);
        }
    }

    /// Readback des Editor-Vorschaubilds fertig → Pixel fuer `lumen-io`.
    pub fn editor_finished(
        &mut self,
        w: u32,
        h: u32,
        rgba: Vec<u8>,
    ) -> Option<(ImageId, RawThumb)> {
        let r = self.editor_pending.take()?;
        Some((
            r.id,
            RawThumb {
                kind: ThumbKind::Developed,
                src_sig: r.src_sig,
                edit_hash: Some(r.edit_hash),
                small: None,
                large: Some((w, h, rgba)),
                large_is_1600: false,
            },
        ))
    }

    /// Wartet ein Readback?
    pub fn editor_pending(&self) -> bool {
        self.editor_pending.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grau(w: u32, h: u32) -> (u32, u32, Vec<u8>) {
        (w, h, [100u8, 110, 120, 255].repeat((w * h) as usize))
    }

    #[test]
    fn editor_1600_gibt_beide_groessen() {
        let t = RawThumb {
            kind: ThumbKind::Developed,
            src_sig: [1; 32],
            edit_hash: Some([2; 32]),
            small: None,
            large: Some(grau(1600, 1000)),
            large_is_1600: false,
        }
        .encode()
        .unwrap();
        assert_eq!((t.w400, t.h400), (400, 250));
        let (w, h, j) = t.jpeg1600.unwrap();
        assert_eq!((w, h), (1600, 1000));
        assert!(!j.is_empty());
    }

    #[test]
    fn kleiner_proxy_ohne_1600() {
        let t = RawThumb {
            kind: ThumbKind::Developed,
            src_sig: [1; 32],
            edit_hash: None,
            small: None,
            large: Some(grau(1200, 800)),
            large_is_1600: false,
        }
        .encode()
        .unwrap();
        assert_eq!((t.w400, t.h400), (400, 267));
        assert!(t.jpeg1600.is_none());
    }

    fn mit_sched() -> (ThumbJobs, Arc<GpuScheduler>) {
        let uhr = Arc::new(crate::clock::FakeClock::new(0));
        let sched = GpuScheduler::new(Arc::new(AppSchedClock(uhr)));
        let t = ThumbJobs::new(Some(ThumbDeps {
            sched: Arc::clone(&sched),
            backend: None,
        }));
        (t, sched)
    }

    /// GPU-6 App-Teil: ruht der Editor > 1 s, zaehlt sein p95 nicht mehr.
    #[test]
    fn p95_altert_nach_ruhe() {
        let (mut t, sched) = mit_sched();
        t.note_frames(&[15.0; 120], true, 0);
        assert_eq!(sched.budget_ms(), 0.0);
        assert_eq!(t.p95_deadline(), Some(EDITOR_FRAMES_MAX_AGE_MS + 1));
        t.note_frames(&[], true, 900);
        assert_eq!(sched.budget_ms(), 0.0, "noch frisch");
        t.note_frames(&[], true, 1_500);
        assert!(sched.budget_ms() > 0.0, "altes p95 sperrt weiter");
        assert_eq!(t.p95_deadline(), None);
        // Neue Frames zaehlen wieder, ohne die alten.
        t.note_frames(&[1.0; 10], true, 1_600);
        assert!(sched.budget_ms() > 0.0);
    }

    /// Budget 0 ueber 2 s: Hinweis „wartet auf GPU-Budget“.
    #[test]
    fn hinweis_nach_zwei_sekunden_budget_null() {
        let (mut t, _sched) = mit_sched();
        t.note_frames(&[15.0; 120], true, 0);
        assert!(!t.gpu_budget_waiting(0));
        t.note_frames(&[15.0], true, 800);
        t.note_frames(&[15.0], true, 1_600);
        assert!(!t.gpu_budget_waiting(1_600));
        t.note_frames(&[15.0], true, 2_000);
        assert!(t.gpu_budget_waiting(2_000));
        assert_eq!(t.gpu_wait_hint_deadline(), Some(GPU_WAIT_HINT_MS));
        t.note_frames(&[], false, 2_100);
        assert!(!t.gpu_budget_waiting(2_100));
    }

    #[test]
    fn fehler_ergibt_nichts() {
        let o = ThumbOutput {
            image_id: 3,
            src_sig: [0; 32],
            edit_hash: None,
            rgba1600: None,
            rgba400: (0, 0, Vec::new()),
            reduced_edge: None,
            error: Some("x".into()),
        };
        assert!(raw_from_output(o).is_none());
    }

    #[test]
    fn decoded_ohne_parameter() {
        let e: ImageEditState = serde_json::from_value(serde_json::json!({
            "adjustments": serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap()
        }))
        .unwrap();
        let j = job_from_wanted(
            ImageId(1),
            ThumbKind::Decoded,
            PathBuf::from("/a"),
            false,
            [0; 32],
            Some(&e),
        );
        assert!(j.params.is_none() && j.edit_hash.is_none());
    }
}

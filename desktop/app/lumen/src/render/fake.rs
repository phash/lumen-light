//! Attrappe des Renderers fuer kittest-Tests: keine GPU, zeichnet Aufrufe
//! auf, Ergebnisse (Histogramm, Readback, Aufbereitungsfehler, Verlust,
//! Adapter) gibt der Test ueber `FakeHandle` vor. Die Zielgroessen folgen wie
//! beim `WgpuRenderer` `lumen_gpu::output_size` der gerenderten Parameter;
//! `FakeHandle::script_target_oom` laesst die naechste Neuanlage scheitern
//! (bzw. den naechsten `render_slot` eines Lupen- oder Kachel-Platzes; mehrere
//! Aufrufe zaehlen hoch). Kachel-Auftraege (`PrepareJob::Tile`, N7 Task 6)
//! zeichnet sie auf (`tile_jobs`) und haelt sie auf Wunsch an (`hold_tile`).
//! Rauschmodelle (N5 Task 9) liefert sie nur, wenn der Test eine Funktion
//! setzt (`FakeHandle::set_noise`); `hold_noise` haelt `Noise`-Auftraege auf
//! `lumen-prepare` an, `script_noise_error` laesst den naechsten scheitern.
//!
//! Schaerfemessungen (`PrepareJob::Sharpness`, N7 Task 7c) liefern eine
//! kleine synthetische Messung (`fake_sharpness_map`), zeichnen sich auf
//! (`sharpness_jobs`) und lassen sich anhalten (`hold_sharpness`); Overlays
//! (`render_overlay_slot`) zaehlt `overlay_calls`, `overlay_log` haelt die
//! uebergebene Messung fest.
//!
//! Anlegen im Builder von kittest:
//! `Harness::new_eframe(|cc| { let (r, h) = FakeRenderer::new(&cc.egui_ctx); … })`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, TextureHandle, TextureId, TextureOptions};
use lumen_core::histogram::HistogramBins;
use lumen_gpu::{
    AdapterSummary, DevelopParams, HEAT_BLOCK_PX, NoiseModel, OverlayMode, ReadbackData, RenderRef,
    SharpnessMap, Thresholds, output_size,
};

use super::{
    FrameTimings, PrepareJob, PreparedKind, PreparedValue, Preparer, ProxyOutputs, ReadbackRequest,
    RenderError, RenderSlot, Renderer, Target,
};

/// Ein aufgezeichneter (gelungener) `render`-Aufruf.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderCall {
    pub target: Target,
    pub params: DevelopParams,
    /// Groesse des beschriebenen Ziels nach der Anpassung (`Drag` ohne
    /// eigene Textur = `out_full`).
    pub size: [u32; 2],
}

/// Aufbereitetes Bild der Attrappe: Art und Groesse, `drag` = Groesse der
/// Drag-Textur (nur Proxy, `None` bei Drag-Kante = Proxy-Kante),
/// `denoise_drag` = Groesse des Entrauschen-Ziehbilds (nur Proxy, `None`,
/// wenn seine Kante nicht kleiner als die Drag-Kante ist), `noise` =
/// Rauschmodell (Proxy, Noise).
#[derive(Debug, Clone, PartialEq)]
pub struct FakePrepared {
    pub kind: PreparedKind,
    pub generation: u64,
    pub size: [u32; 2],
    pub drag: Option<[u32; 2]>,
    pub denoise_drag: Option<[u32; 2]>,
    pub noise: Option<NoiseModel>,
    /// Bezug der Zoom-Kachel (nur `PreparedKind::Tile`).
    pub tile: Option<RenderRef>,
    /// Kachel mit Kanten-Maske in voller Aufloesung (`thresholds` gesetzt).
    pub tile_mask: bool,
    /// Schaerfemessung (nur `PreparedKind::Sharpness`).
    pub sharp: Option<Arc<SharpnessMap>>,
    /// Groesse der mitgelieferten Platz-Ausgabe (`ProxyOutputs::Slot(Some)`).
    pub slot_out: Option<[u32; 2]>,
}

impl FakePrepared {
    /// Leerer Wert der Art (Felder fuer die Unit-Tests).
    pub fn of(kind: PreparedKind, generation: u64, size: [u32; 2]) -> Self {
        FakePrepared {
            kind,
            generation,
            size,
            drag: None,
            denoise_drag: None,
            noise: None,
            tile: None,
            tile_mask: false,
            sharp: None,
            slot_out: None,
        }
    }

    /// Dasselbe mit Rauschmodell.
    pub fn with_noise(self, noise: Option<NoiseModel>) -> Self {
        FakePrepared { noise, ..self }
    }
}

impl PreparedValue for FakePrepared {
    fn kind(&self) -> PreparedKind {
        self.kind
    }

    fn noise(&self) -> Option<(u64, NoiseModel)> {
        match self.kind {
            PreparedKind::Preview | PreparedKind::Tile | PreparedKind::Sharpness => None,
            PreparedKind::Proxy | PreparedKind::Noise => self.noise.map(|m| (self.generation, m)),
        }
    }

    fn sharpness(&self) -> Option<Arc<SharpnessMap>> {
        self.sharp.clone()
    }

    fn sharpness_ms(&self) -> Option<f64> {
        self.sharp.as_ref().map(|_| 1.0)
    }
}

/// Synthetische Messung der Attrappe: Quellgroesse wie `full`, Kanten auf
/// `edges_long_edge`, ein Heatmap-Block je `HEAT_BLOCK_PX` mit dem Wert
/// `erster Pixel / 10 000` (verschiedene Bilder = verschiedene Werte,
/// keine Normierung).
pub fn fake_sharpness_map(
    full: &lumen_raw::Rgb16Image,
    noise: &NoiseModel,
    edges_long_edge: u32,
) -> SharpnessMap {
    let (w, h) = (full.width, full.height);
    let edges_size = verkleinert(w, h, edges_long_edge, u32::MAX).unwrap_or([w, h]);
    let heat_grid = [w.div_ceil(HEAT_BLOCK_PX), h.div_ceil(HEAT_BLOCK_PX)];
    let wert = f32::from(full.data.first().copied().unwrap_or(0)) / 10_000.0;
    SharpnessMap {
        edges: vec![0; (edges_size[0] * edges_size[1]) as usize],
        edges_size,
        heat: vec![wert; (heat_grid[0] * heat_grid[1]) as usize],
        heat_grid,
        block_px: HEAT_BLOCK_PX,
        src_size: [w, h],
        thresholds: Thresholds::from_noise(noise, w.max(h)),
    }
}

/// Ein begonnener `Sharpness`-Auftrag der Attrappe.
#[derive(Debug, Clone, PartialEq)]
pub struct SharpnessJob {
    /// Groesse des vollen Decodes.
    pub size: [u32; 2],
    /// Erster Pixelwert (unterscheidet die Testbilder).
    pub first: u16,
    pub edges_long_edge: u32,
    pub noise: NoiseModel,
}

/// Ein gelungener `render_overlay_slot`-Aufruf.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayCall {
    pub slot: RenderSlot,
    pub mode: OverlayMode,
    pub params: DevelopParams,
    /// Heatmap der uebergebenen Messung (unveraendert, absolute Skala).
    pub heat: Vec<f32>,
    /// Kachel mit Kanten-Maske in voller Aufloesung (nur `Tile`).
    pub tile_mask: bool,
    /// Groesse der Overlay-Textur.
    pub size: [u32; 2],
}

/// Rauschmodell der Attrappe je Art (Proxy, Noise) und Generation.
pub type FakeNoise = Arc<dyn Fn(PreparedKind, u64) -> NoiseModel + Send + Sync>;

/// Laengste Wartezeit eines angehaltenen `Noise`-Auftrags (Sicherung gegen
/// haengende Tests).
const NOISE_HOLD_MAX: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Zustand {
    calls: Vec<RenderCall>,
    installs: Vec<PreparedKind>,
    histogram_requests: Vec<Target>,
    readback_requests: Vec<(Target, ReadbackRequest)>,
    readbacks: VecDeque<Result<ReadbackData, RenderError>>,
    /// N7 Task 12: Statistik-Readbacks (Ziel je Anfrage) und Antworten.
    stats_requests: Vec<Target>,
    stats_readbacks: VecDeque<Result<ReadbackData, RenderError>>,
    histograms: VecDeque<HistogramBins>,
    prepare_errors: VecDeque<RenderError>,
    /// Generationen der begonnenen `Proxy`-Auftraege (N7 Task 7, Fix 1).
    proxy_jobs: Vec<u64>,
    /// N7 Task 16: Generation und `ProxyOutputs` je `Proxy`-Auftrag.
    proxy_outputs: Vec<(u64, ProxyOutputs)>,
    /// Ein Histogramm-Lauf ist unterwegs.
    histogramm_offen: bool,
    /// Anfrage waehrend eines Laufs: wird nach dessen Abholung neu gestellt
    /// (wie `WgpuRenderer`).
    histogramm_nachlauf: bool,
    lost: Option<String>,
    adapter: Option<AdapterSummary>,
    timings: FrameTimings,
    /// Aufrufe von `reset_timings`.
    timing_resets: usize,
    /// So viele naechste Ziel-Neuanlagen bzw. Platz-Renders scheitern mit
    /// `RenderError::oom`.
    target_oom: u32,
    /// Rauschmodelle; `None` = Proxy und Noise ohne Modell.
    noise: Option<FakeNoise>,
    /// `Noise`-Auftraege warten, solange gesetzt.
    noise_hold: bool,
    /// Fehler fuer die naechsten `Noise`-Auftraege.
    noise_errors: VecDeque<RenderError>,
    /// Generationen der begonnenen `Noise`-Auftraege.
    noise_jobs: Vec<u64>,
    /// N6: `request_thumb`-Aufrufe (Parameter, lange Kante).
    thumb_requests: Vec<(DevelopParams, u32)>,
    /// Ein Editor-Vorschaubild wartet auf `poll_thumb`.
    thumb_offen: bool,
    /// `poll_thumb` liefert erst, wenn freigegeben (Standard: sofort).
    thumb_hold: bool,
    /// Werte fuer das naechste `drain_frame_ms`.
    frame_ms: Vec<f64>,
    /// N7: gelungene `render_slot`-Aufrufe der Plaetze ausser `Editor`.
    slot_calls: Vec<(RenderSlot, DevelopParams)>,
    /// N7: `request_thumb_slot`-Aufrufe (Platz, lange Kante).
    thumb_slot_requests: Vec<(RenderSlot, u32)>,
    /// N7: `drop_slot`-Aufrufe.
    slot_drops: Vec<RenderSlot>,
    /// N7: `install_slot`-Aufrufe.
    slot_installs: Vec<RenderSlot>,
    /// N7: Aufrufe von `release_editor_gpu`.
    editor_releases: usize,
    /// N7 Task 5: `release_slot_source`-Aufrufe der Plaetze ausser `Editor`.
    slot_releases: Vec<RenderSlot>,
    /// N7 Task 5: `swap_slots`-Aufrufe.
    slot_swaps: Vec<(RenderSlot, RenderSlot)>,
    /// N7 Task 5: vorgegebene Vorhersage fuer `predict_slot_ms` (sonst die
    /// Regel der Spec).
    predict_ms: Option<f64>,
    /// N7 Task 6: begonnene Kachel-Auftraege (Bezug) in Reihenfolge.
    tile_jobs: Vec<RenderRef>,
    /// N7 Task 6: Kachel-Auftraege warten, solange gesetzt.
    tile_hold: bool,
    /// N7 Task 7c: Kachel-Auftraege mit Schwellen (Kachel-Maske).
    tile_masks: Vec<bool>,
    /// N7 Task 7c: begonnene Schaerfemessungen.
    sharpness_jobs: Vec<SharpnessJob>,
    /// N7 Task 7c: Schaerfemessungen warten, solange gesetzt.
    sharpness_hold: bool,
    /// N7 Task 7c: gelungene Overlay-Aufrufe.
    overlay_calls: Vec<OverlayCall>,
    /// N7 Task 7c: Schaerfe-Uploads auf dem UI-Thread (wie `WgpuRenderer`:
    /// nur der Rueckfall, wenn keine eingehaengte Messung passt; die
    /// Kachel-Maske laedt der Preparer).
    overlay_uploads: u64,
}

/// Zugriff des Tests auf die Attrappe, auch nachdem der Renderer in die App
/// gewandert ist.
#[derive(Clone, Default)]
pub struct FakeHandle(Arc<Mutex<Zustand>>);

impl FakeHandle {
    fn z(&self) -> MutexGuard<'_, Zustand> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn calls(&self) -> Vec<RenderCall> {
        self.z().calls.clone()
    }

    pub fn installs(&self) -> Vec<PreparedKind> {
        self.z().installs.clone()
    }

    pub fn histogram_requests(&self) -> Vec<Target> {
        self.z().histogram_requests.clone()
    }

    /// Histogramm-Lauf oder Nachlauf offen (wie `Renderer::histogram_pending`).
    pub fn histogram_pending(&self) -> bool {
        let z = self.z();
        z.histogramm_offen || z.histogramm_nachlauf
    }

    pub fn readback_requests(&self) -> Vec<(Target, ReadbackRequest)> {
        self.z().readback_requests.clone()
    }

    /// Ergebnis fuer den naechsten offenen Readback (der Reihe nach).
    pub fn script_readback(&self, r: Result<ReadbackData, RenderError>) {
        self.z().readbacks.push_back(r);
    }

    /// Ziele der Statistik-Readbacks (N7 Task 12) in Reihenfolge.
    pub fn stats_readback_requests(&self) -> Vec<Target> {
        self.z().stats_requests.clone()
    }

    /// Antwort auf den aeltesten offenen Statistik-Readback (auch einen
    /// verworfenen: der schluckt sie wie `WgpuRenderer`).
    pub fn script_stats_readback(&self, r: Result<ReadbackData, RenderError>) {
        self.z().stats_readbacks.push_back(r);
    }

    /// Ergebnis fuer das naechste `take_histogram` nach einer Anfrage.
    pub fn script_histogram(&self, h: HistogramBins) {
        self.z().histograms.push_back(h);
    }

    /// Der naechste Aufbereitungsauftrag scheitert mit diesem Fehler.
    pub fn script_prepare_error(&self, e: RenderError) {
        self.z().prepare_errors.push_back(e);
    }

    /// Die naechste Neuanlage der Ziele (Groessenwechsel) bzw. der naechste
    /// Render eines Lupen- oder Kachel-Platzes scheitert mit
    /// `RenderError { oom: true, .. }`; die Ziele bleiben, nichts wird
    /// aufgezeichnet. Jeder Aufruf gilt fuer einen weiteren Fehlschlag.
    pub fn script_target_oom(&self) {
        self.z().target_oom += 1;
    }

    /// Nimmt einen vorgemerkten OOM-Fehlschlag.
    fn oom_nehmen(z: &mut Zustand) -> bool {
        if z.target_oom > 0 {
            z.target_oom -= 1;
            true
        } else {
            false
        }
    }

    /// N7 Task 7: Generationen der begonnenen `Proxy`-Auftraege (auch
    /// gescheiterte).
    pub fn proxy_jobs(&self) -> Vec<u64> {
        self.z().proxy_jobs.clone()
    }

    /// N7 Task 16: Generation und angeforderte Ausgaben je `Proxy`-Auftrag.
    pub fn proxy_outputs(&self) -> Vec<(u64, ProxyOutputs)> {
        self.z().proxy_outputs.clone()
    }

    /// N7 Task 6: Bezuege der begonnenen Kachel-Auftraege.
    pub fn tile_jobs(&self) -> Vec<RenderRef> {
        self.z().tile_jobs.clone()
    }

    /// N7 Task 6: haelt Kachel-Auftraege an (hoechstens 60 s), bis
    /// `hold_tile(false)`.
    pub fn hold_tile(&self, on: bool) {
        self.z().tile_hold = on;
    }

    fn tile_warten(&self) {
        let bis = Instant::now() + NOISE_HOLD_MAX;
        while self.z().tile_hold && Instant::now() < bis {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// N7 Task 7c: je Kachel-Auftrag, ob er die Kachel-Maske misst.
    pub fn tile_masks(&self) -> Vec<bool> {
        self.z().tile_masks.clone()
    }

    /// N7 Task 7c: begonnene Schaerfemessungen in Reihenfolge.
    pub fn sharpness_jobs(&self) -> Vec<SharpnessJob> {
        self.z().sharpness_jobs.clone()
    }

    /// N7 Task 7c: haelt Schaerfemessungen an (hoechstens 60 s), bis
    /// `hold_sharpness(false)`.
    pub fn hold_sharpness(&self, on: bool) {
        self.z().sharpness_hold = on;
    }

    fn sharpness_warten(&self) {
        let bis = Instant::now() + NOISE_HOLD_MAX;
        while self.z().sharpness_hold && Instant::now() < bis {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// N7 Task 7c: Schaerfe-Uploads auf dem UI-Thread seit dem Start.
    pub fn overlay_uploads(&self) -> u64 {
        self.z().overlay_uploads
    }

    /// N7 Task 7c: Zahl der Overlay-Passes des Platzes.
    pub fn overlay_calls(&self, s: RenderSlot) -> u64 {
        self.z()
            .overlay_calls
            .iter()
            .filter(|c| c.slot == s)
            .count() as u64
    }

    /// N7 Task 7c: alle Overlay-Passes in Reihenfolge.
    pub fn overlay_log(&self) -> Vec<OverlayCall> {
        self.z().overlay_calls.clone()
    }

    /// Rauschmodelle fuer Proxy- und Noise-Auftraege.
    pub fn set_noise(&self, f: impl Fn(PreparedKind, u64) -> NoiseModel + Send + Sync + 'static) {
        self.z().noise = Some(Arc::new(f));
    }

    /// Haelt `Noise`-Auftraege auf `lumen-prepare` an (hoechstens 60 s),
    /// bis `hold_noise(false)`.
    pub fn hold_noise(&self, on: bool) {
        self.z().noise_hold = on;
    }

    /// Der naechste `Noise`-Auftrag scheitert mit diesem Fehler.
    pub fn script_noise_error(&self, e: RenderError) {
        self.z().noise_errors.push_back(e);
    }

    /// Generationen der begonnenen `Noise`-Auftraege (in Reihenfolge).
    pub fn noise_jobs(&self) -> Vec<u64> {
        self.z().noise_jobs.clone()
    }

    /// Wartet, solange `Noise`-Auftraege angehalten sind.
    fn noise_warten(&self) {
        let bis = Instant::now() + NOISE_HOLD_MAX;
        while self.z().noise_hold && Instant::now() < bis {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn set_lost(&self, grund: String) {
        self.z().lost = Some(grund);
    }

    pub fn set_adapter(&self, a: AdapterSummary) {
        self.z().adapter = Some(a);
    }

    pub fn set_timings(&self, t: FrameTimings) {
        self.z().timings = t;
    }

    /// Wie oft die App die Messfenster geleert hat (`reset_timings`).
    pub fn timing_resets(&self) -> usize {
        self.z().timing_resets
    }

    /// N6: `request_thumb`-Aufrufe (Parameter, lange Kante).
    pub fn thumb_requests(&self) -> Vec<(DevelopParams, u32)> {
        self.z().thumb_requests.clone()
    }

    /// Haelt das Ergebnis von `request_thumb` zurueck, bis `hold_thumb(false)`.
    pub fn hold_thumb(&self, on: bool) {
        self.z().thumb_hold = on;
    }

    /// Werte, die das naechste `drain_frame_ms` liefert.
    pub fn script_frame_ms(&self, v: Vec<f64>) {
        self.z().frame_ms.extend(v);
    }

    /// N7: Zahl der Develop-Aufrufe des Platzes (`Editor` = jedes `render`).
    pub fn develop_calls(&self, s: RenderSlot) -> u64 {
        let z = self.z();
        let n = match s {
            RenderSlot::Editor => z.calls.len(),
            _ => z.slot_calls.iter().filter(|(t, _)| *t == s).count(),
        };
        n as u64
    }

    /// N7: Parameter der Develop-Aufrufe der Plaetze ausser `Editor`.
    pub fn slot_calls(&self) -> Vec<(RenderSlot, DevelopParams)> {
        self.z().slot_calls.clone()
    }

    /// N7: Filter, mit dem der Platz angemeldet ist (wie `WgpuRenderer`).
    pub fn slot_filter(&self, s: RenderSlot) -> wgpu::FilterMode {
        s.filter()
    }

    /// N7: `request_thumb_slot`-Aufrufe (Platz, lange Kante).
    pub fn thumb_slot_requests(&self) -> Vec<(RenderSlot, u32)> {
        self.z().thumb_slot_requests.clone()
    }

    /// N7: `drop_slot`-Aufrufe in Reihenfolge.
    pub fn slot_drops(&self) -> Vec<RenderSlot> {
        self.z().slot_drops.clone()
    }

    /// N7: `install_slot`-Aufrufe in Reihenfolge.
    pub fn slot_installs(&self) -> Vec<RenderSlot> {
        self.z().slot_installs.clone()
    }

    /// N7: Aufrufe von `release_editor_gpu`.
    pub fn editor_releases(&self) -> usize {
        self.z().editor_releases
    }

    /// N7: `release_slot_source`-Aufrufe (ohne `Editor`) in Reihenfolge.
    pub fn slot_releases(&self) -> Vec<RenderSlot> {
        self.z().slot_releases.clone()
    }

    /// N7: `swap_slots`-Aufrufe in Reihenfolge.
    pub fn slot_swaps(&self) -> Vec<(RenderSlot, RenderSlot)> {
        self.z().slot_swaps.clone()
    }

    /// N7: `predict_slot_ms` liefert diesen Wert (`None` = Regel der Spec).
    pub fn script_predict_ms(&self, ms: Option<f64>) {
        self.z().predict_ms = ms;
    }
}

/// Festes Editor-Vorschaubild der Attrappe (8x6, mittelgrau).
pub const FAKE_THUMB: (u32, u32) = (8, 6);

/// Readback-Ergebnis mit einem um `tilt_deg` geneigten Horizont (oben
/// hell, unten dunkel, weiche Kante ueber etwa zwei Pixel) fuer die
/// Auto-Begradigen-Tests.
pub fn tilted_horizon(w: u32, h: u32, tilt_deg: f64) -> ReadbackData {
    let steigung = tilt_deg.to_radians().tan();
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let kante = f64::from(h) / 2.0 + steigung * (f64::from(x) - f64::from(w) / 2.0);
            // 0 oben (hell) .. 1 unten (dunkel), linear ueber +-1 Pixel.
            let t = ((f64::from(y) + 0.5 - kante) / 2.0 + 0.5).clamp(0.0, 1.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let v = (220.0 - 180.0 * t).round() as u8;
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    ReadbackData {
        width: w,
        height: h,
        rgba,
    }
}

/// Standard-Adapter der Attrappe.
pub fn fake_adapter() -> AdapterSummary {
    AdapterSummary {
        name: "Fake".to_string(),
        device_type: wgpu::DeviceType::DiscreteGpu,
        backend: wgpu::Backend::Vulkan,
        software: false,
    }
}

/// Aktuelle Zielgroessen der Attrappe (wie `ProxySatz` im `WgpuRenderer`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ziele {
    full: [u32; 2],
    drag: Option<[u32; 2]>,
    denoise_drag: Option<[u32; 2]>,
    before: [u32; 2],
}

/// Groesse eines auf `edge` verkleinerten Bildes `w x h` (wie
/// `box_downscale`), `None`, wenn `edge` nicht kleiner als `kleiner_als`.
fn verkleinert(w: u32, h: u32, edge: u32, kleiner_als: u32) -> Option<[u32; 2]> {
    let kante = w.max(h);
    (edge > 0 && edge < kleiner_als.min(kante)).then(|| {
        let s = f64::from(edge) / f64::from(kante);
        [
            ((f64::from(w) * s).round() as u32).max(1),
            ((f64::from(h) * s).round() as u32).max(1),
        ]
    })
}

/// Renderer ohne GPU mit festen 1x1-Texturen je Ziel.
pub struct FakeRenderer {
    handle: FakeHandle,
    /// Full, Drag, Before, Vorschau, Entrauschen-Ziehbild (Handles halten
    /// die Texturen am Leben).
    texturen: [TextureHandle; 5],
    proxy: Option<FakePrepared>,
    ziele: Option<Ziele>,
    preview: Option<FakePrepared>,
    readback_offen: bool,
    /// N7 Task 12: Statistik-Readback offen bzw. verworfen (Bildwechsel).
    stats_offen: bool,
    stats_verwerfen: bool,
    /// N7: Plaetze ausser `Editor`: Quelle (Groesse, `None` = frei),
    /// Ausgabegroesse und feste Textur.
    slots: HashMap<RenderSlot, FakeSlot>,
    ctx: egui::Context,
}

/// Platz der Attrappe.
struct FakeSlot {
    source: Option<[u32; 2]>,
    out: Option<[u32; 2]>,
    /// Bezug der Kachel (nur `RenderSlot::Tile`).
    tile: Option<RenderRef>,
    /// Kachel-Maske der eingesetzten Kachel (nur `RenderSlot::Tile`).
    tile_mask: bool,
    tex: TextureHandle,
    /// Schaerfe-Overlay (Groesse) und seine feste Textur.
    overlay: Option<[u32; 2]>,
    overlay_tex: TextureHandle,
    /// Messung (Adresse), deren Texturen der Platz haelt.
    sharp: Option<usize>,
}

impl FakeRenderer {
    pub fn new(ctx: &egui::Context) -> (FakeRenderer, FakeHandle) {
        let handle = FakeHandle::default();
        let farben = [
            Color32::from_rgb(128, 128, 128),
            Color32::from_rgb(96, 96, 96),
            Color32::from_rgb(64, 64, 64),
            Color32::from_rgb(160, 160, 160),
            Color32::from_rgb(112, 112, 112),
        ];
        let texturen = std::array::from_fn(|i| {
            ctx.load_texture(
                format!("lumen-fake-{i}"),
                ColorImage::filled([1, 1], farben[i]),
                TextureOptions::LINEAR,
            )
        });
        (
            FakeRenderer {
                handle: handle.clone(),
                texturen,
                proxy: None,
                ziele: None,
                preview: None,
                readback_offen: false,
                stats_offen: false,
                stats_verwerfen: false,
                slots: HashMap::new(),
                ctx: ctx.clone(),
            },
            handle,
        )
    }

    fn id(&self, i: usize) -> TextureId {
        self.texturen[i].id()
    }
}

impl Renderer for FakeRenderer {
    type Prepared = FakePrepared;

    fn preparer(&self) -> Preparer<FakePrepared> {
        let handle = self.handle.clone();
        Arc::new(move |job: PrepareJob| {
            let kind = job.kind();
            let generation = job.generation();
            if kind == PreparedKind::Noise {
                handle.z().noise_jobs.push(generation);
                handle.noise_warten();
                if let Some(e) = handle.z().noise_errors.pop_front() {
                    return Err(e);
                }
            } else if let PrepareJob::Sharpness {
                full,
                noise,
                edges_long_edge,
            } = &job
            {
                handle.z().sharpness_jobs.push(SharpnessJob {
                    size: [full.width, full.height],
                    first: full.data.first().copied().unwrap_or(0),
                    edges_long_edge: *edges_long_edge,
                    noise: *noise,
                });
                handle.sharpness_warten();
                if let Some(e) = handle.z().prepare_errors.pop_front() {
                    return Err(e);
                }
            } else if let PrepareJob::Tile { r, thresholds, .. } = &job {
                {
                    let mut z = handle.z();
                    z.tile_jobs.push(*r);
                    z.tile_masks.push(thresholds.is_some());
                }
                handle.tile_warten();
                if let Some(e) = handle.z().prepare_errors.pop_front() {
                    return Err(e);
                }
            } else {
                let mut z = handle.z();
                if let PrepareJob::Proxy { outputs, .. } = &job {
                    z.proxy_jobs.push(generation);
                    z.proxy_outputs.push((generation, *outputs));
                }
                if let Some(e) = z.prepare_errors.pop_front() {
                    return Err(e);
                }
            }
            let modell = handle.z().noise.clone().map(|f| f(kind, generation));
            Ok(match job {
                PrepareJob::Preview { width, height, .. } => {
                    FakePrepared::of(kind, generation, [width, height])
                }
                PrepareJob::Proxy {
                    proxy,
                    drag_edge,
                    denoise_drag_edge,
                    outputs,
                    ..
                } => {
                    let (w, h) = (proxy.width, proxy.height);
                    FakePrepared {
                        drag: verkleinert(w, h, drag_edge, u32::MAX),
                        denoise_drag: verkleinert(w, h, denoise_drag_edge, drag_edge),
                        slot_out: match outputs {
                            ProxyOutputs::Slot(g) => g,
                            _ => None,
                        },
                        ..FakePrepared::of(kind, generation, [w, h])
                    }
                    .with_noise(modell)
                }
                PrepareJob::Noise { image, .. } => {
                    FakePrepared::of(kind, generation, [image.width, image.height])
                        .with_noise(modell)
                }
                PrepareJob::Tile { r, thresholds, .. } => FakePrepared {
                    tile: Some(r),
                    tile_mask: thresholds.is_some(),
                    ..FakePrepared::of(kind, generation, [r.window[2], r.window[3]])
                },
                PrepareJob::Sharpness {
                    full,
                    noise,
                    edges_long_edge,
                } => FakePrepared {
                    sharp: Some(Arc::new(fake_sharpness_map(&full, &noise, edges_long_edge))),
                    ..FakePrepared::of(kind, generation, [full.width, full.height])
                },
            })
        })
    }

    fn install(&mut self, p: FakePrepared) {
        self.handle.z().installs.push(p.kind);
        match p.kind {
            PreparedKind::Preview => self.preview = Some(p),
            PreparedKind::Proxy => {
                self.ziele = Some(Ziele {
                    full: p.size,
                    drag: p.drag,
                    denoise_drag: p.denoise_drag,
                    before: p.size,
                });
                self.proxy = Some(p);
            }
            // Wie `WgpuRenderer`: nichts einzutauschen.
            PreparedKind::Noise | PreparedKind::Tile | PreparedKind::Sharpness => {}
        }
    }

    fn clear(&mut self) {
        self.proxy = None;
        self.ziele = None;
        self.preview = None;
        // Offene Anfragen gehoeren zum alten Bild (wie `WgpuRenderer`).
        self.readback_offen = false;
        self.stats_verwerfen = self.stats_offen;
        let mut z = self.handle.z();
        z.histogramm_offen = false;
        z.histogramm_nachlauf = false;
    }

    fn render(&mut self, t: Target, p: &DevelopParams) -> Result<(), RenderError> {
        let (Some(proxy), Some(alt)) = (self.proxy.as_ref(), self.ziele) else {
            return Err(RenderError::gpu("render ohne Proxy"));
        };
        let voll = output_size(proxy.size[0], proxy.size[1], p);
        let neu = Ziele {
            full: voll,
            drag: proxy.drag.map(|d| output_size(d[0], d[1], p)),
            denoise_drag: proxy.denoise_drag.map(|d| output_size(d[0], d[1], p)),
            before: voll,
        };
        let mut z = self.handle.z();
        if neu != alt {
            if FakeHandle::oom_nehmen(&mut z) {
                return Err(RenderError::oom("Attrappe"));
            }
            self.ziele = Some(neu);
        }
        let drag = neu.drag.unwrap_or(neu.full);
        let size = match t {
            Target::Full => neu.full,
            Target::Drag => drag,
            Target::DenoiseDrag => neu.denoise_drag.unwrap_or(drag),
            Target::Before => neu.before,
        };
        z.calls.push(RenderCall {
            target: t,
            params: p.clone(),
            size,
        });
        Ok(())
    }

    fn texture(&self, t: Target) -> Option<(TextureId, [u32; 2])> {
        let z = self.ziele.as_ref()?;
        match t {
            Target::Full => Some((self.id(0), z.full)),
            Target::Drag => z.drag.map(|d| (self.id(1), d)),
            Target::DenoiseDrag => z.denoise_drag.map(|d| (self.id(4), d)),
            Target::Before => Some((self.id(2), z.before)),
        }
    }

    fn preview_texture(&self) -> Option<(TextureId, [u32; 2])> {
        self.preview.as_ref().map(|p| (self.id(3), p.size))
    }

    fn source_size(&self) -> Option<[u32; 2]> {
        self.proxy.as_ref().map(|p| p.size)
    }

    fn request_histogram(&mut self, t: Target) {
        let mut z = self.handle.z();
        z.histogram_requests.push(t);
        if z.histogramm_offen {
            z.histogramm_nachlauf = true;
        } else {
            z.histogramm_offen = true;
        }
    }

    fn take_histogram(&mut self) -> Option<HistogramBins> {
        let mut z = self.handle.z();
        if !z.histogramm_offen {
            return None;
        }
        let h = z.histograms.pop_front();
        if h.is_some() {
            // Der wartende Nachlauf startet jetzt.
            z.histogramm_offen = std::mem::take(&mut z.histogramm_nachlauf);
        }
        h
    }

    fn histogram_pending(&self) -> bool {
        self.handle.histogram_pending()
    }

    fn request_readback(&mut self, t: Target, r: ReadbackRequest) -> bool {
        if self.readback_offen {
            return false;
        }
        self.handle.z().readback_requests.push((t, r));
        self.readback_offen = true;
        true
    }

    fn take_readback(&mut self) -> Option<Result<ReadbackData, RenderError>> {
        if !self.readback_offen {
            return None;
        }
        let r = self.handle.z().readbacks.pop_front();
        if r.is_some() {
            self.readback_offen = false;
        }
        r
    }

    fn request_stats_readback(&mut self, t: Target) -> bool {
        if self.stats_offen {
            return false;
        }
        self.handle.z().stats_requests.push(t);
        self.stats_offen = true;
        true
    }

    fn take_stats_readback(&mut self) -> Option<Result<ReadbackData, RenderError>> {
        if !self.stats_offen {
            return None;
        }
        let r = self.handle.z().stats_readbacks.pop_front()?;
        self.stats_offen = false;
        if std::mem::take(&mut self.stats_verwerfen) {
            return None;
        }
        Some(r)
    }

    fn poll(&mut self) {}

    fn timings(&self) -> FrameTimings {
        self.handle.z().timings
    }

    /// Zaehlt nur; die Zeiten setzt der Test (`set_timings`).
    fn reset_timings(&mut self) {
        self.handle.z().timing_resets += 1;
    }

    fn lost(&self) -> Option<String> {
        self.handle.z().lost.clone()
    }

    fn adapter(&self) -> AdapterSummary {
        self.handle.z().adapter.clone().unwrap_or_else(fake_adapter)
    }

    fn request_thumb(&mut self, p: &DevelopParams, long_edge: u32) -> Result<(), RenderError> {
        if self.proxy.is_none() {
            return Err(RenderError::gpu("Vorschaubild ohne Proxy"));
        }
        let mut z = self.handle.z();
        z.thumb_requests.push((p.clone(), long_edge));
        z.thumb_offen = true;
        Ok(())
    }

    fn poll_thumb(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        let mut z = self.handle.z();
        if !z.thumb_offen || z.thumb_hold {
            return None;
        }
        z.thumb_offen = false;
        let (w, h) = FAKE_THUMB;
        Some((w, h, [128u8, 128, 128, 255].repeat((w * h) as usize)))
    }

    fn drain_frame_ms(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.handle.z().frame_ms)
    }

    fn install_slot(&mut self, s: RenderSlot, p: FakePrepared) {
        if s == RenderSlot::Editor {
            self.handle.z().slot_installs.push(s);
            self.install(p);
            return;
        }
        let kachel = s == RenderSlot::Tile;
        let passt = match p.kind {
            PreparedKind::Proxy => !kachel,
            PreparedKind::Tile => kachel,
            PreparedKind::Preview | PreparedKind::Noise | PreparedKind::Sharpness => false,
        };
        if !passt {
            return;
        }
        self.handle.z().slot_installs.push(s);
        let ctx = self.ctx.clone();
        let e = self.slots.entry(s).or_insert_with(|| fake_slot(&ctx, s));
        e.source = Some(p.size);
        if kachel {
            // Ausgabe entsteht erst beim Render (Kachelgroesse).
            e.tile = p.tile;
            e.tile_mask = p.tile_mask;
            return;
        }
        // Wie `WgpuRenderer`: eine vorhandene Ausgabe bleibt sichtbar.
        if e.out.is_none() {
            e.out = Some(p.slot_out.unwrap_or(p.size));
        }
    }

    fn render_slot(&mut self, s: RenderSlot, p: &DevelopParams) -> Result<(), RenderError> {
        match s {
            RenderSlot::Editor => self.render(Target::Full, p),
            RenderSlot::Tile => {
                let Some(x) = self.slots.get_mut(&s) else {
                    return Err(RenderError::gpu("Kachel-Platz ohne Kachel"));
                };
                let (Some(_), Some(r)) = (x.source, x.tile) else {
                    return Err(RenderError::gpu("Kachel-Platz ohne Kachel"));
                };
                let mut z = self.handle.z();
                if FakeHandle::oom_nehmen(&mut z) {
                    return Err(RenderError::oom("Attrappe"));
                }
                x.out = Some([r.out_tile[2], r.out_tile[3]]);
                z.slot_calls.push((s, p.clone()));
                Ok(())
            }
            RenderSlot::Loupe(_) => {
                let Some(x) = self.slots.get_mut(&s) else {
                    return Err(RenderError::gpu("render ohne Quelle"));
                };
                let Some(src) = x.source else {
                    return Err(RenderError::gpu("render ohne Quelle"));
                };
                let mut z = self.handle.z();
                if FakeHandle::oom_nehmen(&mut z) {
                    return Err(RenderError::oom("Attrappe"));
                }
                x.out = Some(output_size(src[0], src[1], p));
                z.slot_calls.push((s, p.clone()));
                Ok(())
            }
        }
    }

    fn slot_texture(&self, s: RenderSlot) -> Option<(TextureId, [u32; 2])> {
        if s == RenderSlot::Editor {
            return self.texture(Target::Full);
        }
        let x = self.slots.get(&s)?;
        x.out.map(|o| (x.tex.id(), o))
    }

    fn request_thumb_slot(&mut self, s: RenderSlot, p: &DevelopParams, long_edge: u32) -> bool {
        if s == RenderSlot::Editor {
            return self.request_thumb(p, long_edge).is_ok();
        }
        if self.slots.get(&s).and_then(|x| x.source).is_none() {
            return false;
        }
        let mut z = self.handle.z();
        z.thumb_slot_requests.push((s, long_edge));
        z.thumb_offen = true;
        true
    }

    fn release_slot_source(&mut self, s: RenderSlot) {
        if s == RenderSlot::Editor {
            self.release_editor_gpu();
            return;
        }
        self.handle.z().slot_releases.push(s);
        if let Some(x) = self.slots.get_mut(&s) {
            x.source = None;
        }
    }

    fn swap_slots(&mut self, a: RenderSlot, b: RenderSlot) {
        if a == b || !matches!((a, b), (RenderSlot::Loupe(_), RenderSlot::Loupe(_))) {
            return;
        }
        self.handle.z().slot_swaps.push((a, b));
        let x = self.slots.remove(&a);
        let y = self.slots.remove(&b);
        if let Some(y) = y {
            self.slots.insert(a, y);
        }
        if let Some(x) = x {
            self.slots.insert(b, x);
        }
    }

    fn predict_slot_ms(&self, _s: RenderSlot, p: &DevelopParams) -> f64 {
        self.handle
            .z()
            .predict_ms
            .unwrap_or_else(|| crate::loupe::prefetch::rule_predict_ms(p))
    }

    fn drop_slot(&mut self, s: RenderSlot) {
        self.handle.z().slot_drops.push(s);
        if s == RenderSlot::Editor {
            self.clear();
            return;
        }
        if let Some(x) = self.slots.get_mut(&s) {
            x.source = None;
            x.out = None;
            x.overlay = None;
            x.tile_mask = false;
            x.sharp = None;
        }
    }

    fn install_sharpness(&mut self, s: RenderSlot, p: FakePrepared) {
        if s == RenderSlot::Editor {
            return;
        }
        if let Some(m) = p.sharp {
            let ctx = self.ctx.clone();
            let e = self.slots.entry(s).or_insert_with(|| fake_slot(&ctx, s));
            e.sharp = Some(Arc::as_ptr(&m) as usize);
        }
    }

    fn render_overlay_slot(
        &mut self,
        s: RenderSlot,
        map: &Arc<SharpnessMap>,
        p: &DevelopParams,
        mode: OverlayMode,
    ) -> Result<(), RenderError> {
        let adresse = Arc::as_ptr(map) as usize;
        // Wie `WgpuRenderer`: Texturen einer Messung teilen sich alle Plaetze.
        let geteilt = self.slots.values().any(|x| x.sharp == Some(adresse));
        let Some(x) = self.slots.get_mut(&s) else {
            return Err(RenderError::gpu("Overlay ohne Platz"));
        };
        let size = match (s, x.tile, x.out) {
            (RenderSlot::Tile, Some(r), _) => [r.out_tile[2], r.out_tile[3]],
            (RenderSlot::Loupe(_), _, Some(o)) => o,
            _ => return Err(RenderError::gpu("Overlay ohne Ausgabe")),
        };
        let mut z = self.handle.z();
        if FakeHandle::oom_nehmen(&mut z) {
            return Err(RenderError::oom("Attrappe"));
        }
        if !geteilt {
            z.overlay_uploads += 1;
        }
        x.sharp = Some(adresse);
        x.overlay = Some(size);
        z.overlay_calls.push(OverlayCall {
            slot: s,
            mode,
            params: p.clone(),
            heat: map.heat.clone(),
            tile_mask: s == RenderSlot::Tile && x.tile_mask,
            size,
        });
        Ok(())
    }

    fn overlay_texture(&self, s: RenderSlot) -> Option<(TextureId, [u32; 2])> {
        let x = self.slots.get(&s)?;
        x.overlay.map(|o| (x.overlay_tex.id(), o))
    }

    fn drop_overlay_slot(&mut self, s: RenderSlot) {
        if let Some(x) = self.slots.get_mut(&s) {
            x.overlay = None;
        }
    }

    fn release_editor_gpu(&mut self) {
        self.proxy = None;
        self.ziele = None;
        self.readback_offen = false;
        self.stats_verwerfen = self.stats_offen;
        let mut z = self.handle.z();
        z.editor_releases += 1;
        z.histogramm_offen = false;
        z.histogramm_nachlauf = false;
    }
}

/// Neuer Platz der Attrappe mit festen Texturen.
fn fake_slot(ctx: &egui::Context, s: RenderSlot) -> FakeSlot {
    let kachel = s == RenderSlot::Tile;
    let optionen = if kachel {
        TextureOptions::NEAREST
    } else {
        TextureOptions::LINEAR
    };
    FakeSlot {
        source: None,
        out: None,
        tile: None,
        tile_mask: false,
        tex: ctx.load_texture(
            format!("lumen-fake-slot-{s:?}"),
            ColorImage::filled([1, 1], Color32::from_rgb(140, 120, 100)),
            optionen,
        ),
        overlay: None,
        overlay_tex: ctx.load_texture(
            format!("lumen-fake-overlay-{s:?}"),
            ColorImage::filled([1, 1], Color32::from_rgba_premultiplied(40, 40, 0, 80)),
            optionen,
        ),
        sharp: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::adjustments::Adjustments;
    use lumen_raw::Rgb16Image;

    fn proxy(w: u32, h: u32) -> PrepareJob {
        PrepareJob::Proxy {
            generation: 3,
            proxy: Arc::new(Rgb16Image {
                width: w,
                height: h,
                data: vec![0; (w * h * 3) as usize],
            }),
            drag_edge: 960,
            denoise_drag_edge: 960,
            outputs: ProxyOutputs::Editor,
        }
    }

    #[test]
    fn attrappe_zeichnet_auf() {
        let ctx = egui::Context::default();
        let (mut r, h) = FakeRenderer::new(&ctx);
        assert_eq!(r.texture(Target::Full), None);
        assert_eq!(r.adapter(), fake_adapter());
        let prep = r.preparer();
        let p = prep(proxy(1200, 800)).unwrap();
        assert_eq!((p.kind(), p.generation), (PreparedKind::Proxy, 3));
        r.install(p);
        let (full, s) = r.texture(Target::Full).unwrap();
        assert_eq!(s, [1200, 800]);
        assert_eq!(r.texture(Target::Drag).map(|d| d.1), Some([960, 640]));
        let params = DevelopParams::from_adjustments(&Adjustments::new_image());
        r.render(Target::Drag, &params).unwrap();
        assert_eq!(
            h.calls(),
            vec![RenderCall {
                target: Target::Drag,
                params,
                size: [960, 640],
            }]
        );
        assert_eq!(h.installs(), vec![PreparedKind::Proxy]);
        r.install(prep(proxy(900, 600)).unwrap());
        assert_eq!(r.texture(Target::Full), Some((full, [900, 600])));
        assert_eq!(r.texture(Target::Drag), None, "Kante 900 <= 960");
    }

    #[test]
    fn attrappe_entrauschen_und_modell() {
        let ctx = egui::Context::default();
        let (mut r, h) = FakeRenderer::new(&ctx);
        let prep = r.preparer();
        let job = |w: u32, hh: u32, drag_edge: u32| PrepareJob::Proxy {
            generation: 5,
            proxy: Arc::new(Rgb16Image {
                width: w,
                height: hh,
                data: vec![0; (w * hh * 3) as usize],
            }),
            drag_edge,
            denoise_drag_edge: super::super::denoise_drag_edge(drag_edge),
            outputs: ProxyOutputs::Editor,
        };
        // Ohne Modellfunktion kein Modell.
        assert_eq!(prep(job(2400, 1600, 1200)).unwrap().noise(), None);
        let m = |k: PreparedKind, g: u64| NoiseModel {
            sigma: [[if k == PreparedKind::Noise { 0.2 } else { 0.1 }; 8]; 3],
            ref_long_edge: u32::try_from(g).unwrap(),
        };
        h.set_noise(m);
        let p = prep(job(2400, 1600, 1200)).unwrap();
        assert_eq!(p.noise(), Some((5, m(PreparedKind::Proxy, 5))));
        assert_eq!(
            (p.drag, p.denoise_drag),
            (Some([1200, 800]), Some([960, 640]))
        );
        r.install(p);
        assert_eq!(
            r.texture(Target::DenoiseDrag).map(|t| t.1),
            Some([960, 640])
        );
        let params = DevelopParams::from_adjustments(&Adjustments::new_image());
        r.render(Target::DenoiseDrag, &params).unwrap();
        assert_eq!(h.calls()[0].size, [960, 640]);
        // Drag-Kante 960: kein eigenes Entrauschen-Ziehbild, rendert wie Drag.
        r.install(prep(job(1600, 1200, 960)).unwrap());
        assert_eq!(r.texture(Target::DenoiseDrag), None);
        r.render(Target::DenoiseDrag, &params).unwrap();
        assert_eq!(h.calls()[1].size, [960, 720]);
        let n = prep(PrepareJob::Noise {
            generation: 6,
            image: Arc::new(Rgb16Image {
                width: 2,
                height: 2,
                data: vec![0; 12],
            }),
        })
        .unwrap();
        assert_eq!(n.noise(), Some((6, m(PreparedKind::Noise, 6))));
        r.install(n);
        assert_eq!(h.installs().last(), Some(&PreparedKind::Noise));
        assert_eq!(h.noise_jobs(), vec![6]);
        h.script_noise_error(RenderError::new("weg"));
        let fehler = prep(PrepareJob::Noise {
            generation: 7,
            image: Arc::new(Rgb16Image {
                width: 1,
                height: 1,
                data: vec![0; 3],
            }),
        });
        assert_eq!(fehler.unwrap_err(), RenderError::new("weg"));
    }

    #[test]
    fn attrappe_skript() {
        let ctx = egui::Context::default();
        let (mut r, h) = FakeRenderer::new(&ctx);
        h.script_prepare_error(RenderError::new("kaputt"));
        let prep = r.preparer();
        assert_eq!(prep(proxy(10, 10)).unwrap_err(), RenderError::new("kaputt"));
        assert!(prep(proxy(10, 10)).is_ok(), "Fehler gilt einmal");

        assert!(r.request_readback(Target::Full, ReadbackRequest::Whole));
        assert!(!r.request_readback(Target::Full, ReadbackRequest::Texel([1, 2])));
        assert_eq!(r.take_readback(), None, "noch kein Ergebnis");
        h.script_readback(Err(RenderError::new("x")));
        assert_eq!(r.take_readback(), Some(Err(RenderError::new("x"))));
        assert_eq!(
            h.readback_requests(),
            vec![(Target::Full, ReadbackRequest::Whole)]
        );

        r.request_histogram(Target::Before);
        assert_eq!(r.take_histogram(), None);
        let bins = HistogramBins {
            r: vec![1],
            g: vec![2],
            b: vec![3],
            max: 3,
        };
        h.script_histogram(bins.clone());
        assert_eq!(r.take_histogram(), Some(bins.clone()));
        assert_eq!(h.histogram_requests(), vec![Target::Before]);

        // Anfrage waehrend eines Laufs: nach Abholung neu gestellt.
        let zweite = HistogramBins {
            r: vec![4],
            g: vec![5],
            b: vec![6],
            max: 6,
        };
        r.request_histogram(Target::Drag);
        r.request_histogram(Target::Full);
        h.script_histogram(bins.clone());
        h.script_histogram(zweite.clone());
        assert!(r.histogram_pending());
        assert_eq!(r.take_histogram(), Some(bins));
        assert!(r.histogram_pending(), "Nachlauf laeuft");
        assert_eq!(r.take_histogram(), Some(zweite));
        assert!(!r.histogram_pending());
        assert_eq!(r.take_histogram(), None);

        h.set_lost("weg".into());
        assert_eq!(r.lost(), Some("weg".into()));
    }

    #[test]
    fn attrappe_zielgroesse_und_oom() {
        let ctx = egui::Context::default();
        let (mut r, h) = FakeRenderer::new(&ctx);
        let prep = r.preparer();
        r.install(prep(proxy(1200, 800)).unwrap());
        let full = r.texture(Target::Full).unwrap().0;
        let crop = lumen_gpu::Geometry {
            crop: lumen_core::transform::CropRect {
                x0: 0.0,
                y0: 0.0,
                x1: 0.5,
                y1: 0.5,
            },
            ..Default::default()
        };
        let p = DevelopParams::from_adjustments(&Adjustments::new_image()).with_geometry(crop);
        h.script_target_oom();
        let e = r.render(Target::Full, &p).unwrap_err();
        assert!(e.oom);
        assert_eq!(
            r.texture(Target::Full),
            Some((full, [1200, 800])),
            "Ziele bleiben"
        );
        assert!(h.calls().is_empty());
        r.render(Target::Full, &p).unwrap();
        assert_eq!(r.texture(Target::Full), Some((full, [600, 400])));
        assert_eq!(r.texture(Target::Drag).map(|d| d.1), Some([480, 320]));
        assert_eq!(r.texture(Target::Before).map(|d| d.1), Some([600, 400]));
        assert_eq!(h.calls()[0].size, [600, 400]);
        // Gleiche Groesse: keine Neuanlage, das OOM-Skript bleibt stehen.
        h.script_target_oom();
        r.render(Target::Drag, &p).unwrap();
        assert_eq!(h.calls()[1].size, [480, 320]);
    }

    #[test]
    fn attrappe_clear_verwirft_offenes() {
        let ctx = egui::Context::default();
        let (mut r, h) = FakeRenderer::new(&ctx);
        assert!(r.request_readback(Target::Full, ReadbackRequest::Whole));
        r.request_histogram(Target::Full);
        r.clear();
        h.script_histogram(HistogramBins {
            r: vec![1],
            g: vec![1],
            b: vec![1],
            max: 1,
        });
        assert_eq!(r.take_histogram(), None, "Histogramm des alten Bildes weg");
        assert_eq!(r.take_readback(), None, "Readback des alten Bildes weg");
        assert!(
            r.request_readback(Target::Full, ReadbackRequest::Texel([0, 0])),
            "neue Anfrage frei"
        );
    }
}

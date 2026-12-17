//! GPU-Anbindung hinter dem Trait `Renderer` (Spec „GPU-Anbindung“).
//!
//! `WgpuRenderer` besitzt genau einen `Developer` (alle Develop-Submits auf
//! dem UI-Thread), die Ausgabeziele `out_full`, `out_drag`, `out_before`
//! (`Rgba8Unorm`, `RENDER_ATTACHMENT | TEXTURE_BINDING | COPY_SRC`), zwei
//! `GpuTimer` (`core_p95` fuer `out_full`, `drag_p95` fuer Drag-Frames), das
//! Histogramm und den asynchronen Readback. Jedes Ziel und die eingebettete
//! Vorschau haben eine feste egui-`TextureId`, die beim Bildwechsel per
//! `update_egui_texture_from_wgpu_texture` umgehaengt wird. Seit N4 folgen
//! die Zielgroessen `lumen_gpu::output_size` der Parameter (Zuschnitt):
//! `render` legt die Ziele bei Groessenwechsel neu an (OutOfMemory-Bereich,
//! Fehler = `RenderError { oom: true, .. }`, alte Ziele bleiben), haengt die
//! IDs um und leert die Messfenster.
//!
//! Hochladen laeuft ueber `preparer()` auf `lumen-prepare` (Gpu ist
//! `Send + Sync`); das Ergebnis tauscht `install` im naechsten `logic()` ein.
//! N5 (Task 9): der Proxy-Auftrag schaetzt vor dem Upload das Rauschmodell
//! (`estimate_noise`, Schrittweite 2), der `Noise`-Auftrag nach `Full`
//! dasselbe auf dem vollen Decode (ohne GPU, kein `install`). Das
//! Entrauschen-Ziehbild `out_denoise_drag` (Ruling 15) gibt es nur, wenn
//! seine Kante kleiner als die des Drag-Proxys ist.
//! `FakeRenderer` (Modul `fake`) zeichnet fuer kittest-Tests nur auf.

pub mod fake;

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use lumen_gpu::{NoiseModel, estimate_noise};

use egui::TextureId;
use egui::mutex::RwLock;
use lumen_core::histogram::{HISTOGRAM_BIN_COUNT, HistogramBins};
use lumen_gpu::{
    AdapterSummary, DevelopParams, Developer, Gpu, GpuError, GpuTimer, HistogramPass, OverlayMode,
    ReadbackData, ReadbackPass, RenderRef, SharpnessMap, SharpnessTextures, SourceTexture,
    Thresholds, TileEdges, output_size,
};
use lumen_raw::{Rgb16Image, box_downscale};

use crate::strings;

pub use fake::{FakeHandle, FakePrepared, FakeRenderer, RenderCall};

/// Format aller Ausgabeziele und der Vorschau (Werte sind sRGB-kodiert,
/// `*Srgb` wuerde ein zweites Mal kodieren).
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Ausgabeziel eines Renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// `out_full`, Proxy-Groesse.
    Full,
    /// `out_drag`, Drag-Proxy-Groesse; ohne eigene Textur `out_full`.
    Drag,
    /// `out_before`, Vorher-Seite des Vergleichs (Bypass).
    Before,
    /// `out_denoise_drag`, Entrauschen-Ziehbild `min(960, Drag-Kante)`
    /// (Ruling 15); ohne eigene Textur wie `Drag`.
    DenoiseDrag,
}

/// Render-Platz (N7 Ruling 6): Editor (die Ziele oben), je ein Platz der
/// Lupe bzw. des Vergleichs (`Loupe(k)`) und die Zoom-Kachel (`Tile`). Jeder
/// Platz hat eine eigene Quelle und eine eigene Ausgabetextur mit fester
/// egui-`TextureId`; gerendert wird mit dem einen `Developer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RenderSlot {
    Editor,
    Loupe(u8),
    Tile,
}

impl RenderSlot {
    /// Filter der egui-Anmeldung: Kachel `Nearest` (1:1-Pixel), sonst
    /// `Linear`.
    pub fn filter(self) -> wgpu::FilterMode {
        match self {
            RenderSlot::Tile => wgpu::FilterMode::Nearest,
            RenderSlot::Editor | RenderSlot::Loupe(_) => wgpu::FilterMode::Linear,
        }
    }
}

/// Lange Kante des Entrauschen-Ziehbilds hoechstens (Ruling 15).
pub const DENOISE_DRAG_MAX_EDGE: u32 = 960;

/// Schrittweite der Rauschschaetzung auf Proxy und vollem Decode (Ruling 3).
pub const NOISE_STRIDE: u32 = 2;

/// Kante des Entrauschen-Ziehbilds zur Drag-Kante.
pub fn denoise_drag_edge(drag_edge: u32) -> u32 {
    DENOISE_DRAG_MAX_EDGE.min(drag_edge)
}

/// Art eines aufbereiteten Bildes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreparedKind {
    /// Eingebettete Vorschau (RGBA8, schon sRGB).
    Preview,
    /// Proxy samt Drag-Proxy und Ausgabezielen.
    Proxy,
    /// Rauschmodell aus dem vollen Decode (kein `install`).
    Noise,
    /// Zoom-Kachel der Lupe: Quellfenster samt `RenderRef` (nur
    /// `install_slot(RenderSlot::Tile, …)`, N7 Task 6).
    Tile,
    /// Schaerfemessung auf dem vollen Decode (N7 Task 7c, kein `install`);
    /// die Messung liefert `PreparedValue::sharpness`.
    Sharpness,
}

/// Aufbereitetes Bild, das `Renderer::install` eintauscht (`Noise` nie).
pub trait PreparedValue {
    fn kind(&self) -> PreparedKind;
    /// Rauschmodell samt Generation: Proxy = Schaetzung auf dem Proxy,
    /// Noise = auf dem vollen Decode, Vorschau `None`.
    fn noise(&self) -> Option<(u64, NoiseModel)>;
    /// Schaerfemessung (nur `PreparedKind::Sharpness`, N7 Task 7c).
    fn sharpness(&self) -> Option<Arc<SharpnessMap>>;
    /// Dauer der Schaerfemessung in ms (Diagnose `sharpness_ms`).
    fn sharpness_ms(&self) -> Option<f64> {
        None
    }
}

/// Ausgaben, die `lumen-prepare` zu einem Proxy anlegt (N7 Task 16,
/// Uebertrag Task 5 Minor 3): ein Lupen-Platz, der seine Ausgabe schon hat,
/// bekommt nur die Quelle; vorher entstand dort eine Ausgabe (~17,5 MB beim
/// Z6III-Proxy) und wurde beim Einsetzen sofort verworfen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyOutputs {
    /// Editor: `Full`, `Before` und die Ziehbilder.
    Editor,
    /// Lupen-Platz ohne Ausgabe: die Ausgabe des Platzes in dieser Groesse
    /// (`output_size` des Edit-Stands, Abschluss-Review R1; `None` =
    /// Quellgroesse, solange der Stand fehlt). Weicht sie beim Rendern ab,
    /// legt `render_slot` sie neu an.
    Slot(Option<[u32; 2]>),
    /// Lupen-Platz mit Ausgabe: nur die Quelle (Neuaufbau nach dem Zoom,
    /// erneuter Upload). Fehlt die Ausgabe beim Einsetzen doch, legt
    /// `render_slot` sie an.
    SourceOnly,
}

/// Auftrag an `lumen-prepare`.
#[derive(Debug, Clone, PartialEq)]
pub enum PrepareJob {
    /// RGBA8 der eingebetteten Vorschau, `width * height * 4` Bytes.
    Preview {
        generation: u64,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    /// Proxy; `drag_edge` = `drag_proxy_long_edge(proxy-kante)`. Gleich der
    /// Proxy-Kante: keine eigene Drag-Textur (Ruling 4).
    /// `denoise_drag_edge` = `denoise_drag_edge(drag_edge)`; nicht kleiner
    /// als `drag_edge`: kein eigenes Entrauschen-Ziehbild (Ruling 15).
    Proxy {
        generation: u64,
        /// Geteilt mit der Sitzung (Neuaufbau nach der Lupe, N7 Ruling 5).
        proxy: Arc<Rgb16Image>,
        drag_edge: u32,
        denoise_drag_edge: u32,
        /// Welche Ausgaben der Preparer dazu anlegt (N7 Task 16).
        outputs: ProxyOutputs,
    },
    /// Rauschschaetzung auf dem vollen Decode (nach `Full`, Ruling 3).
    Noise {
        generation: u64,
        image: Arc<Rgb16Image>,
    },
    /// Zoom-Kachel der Lupe (N7 Ruling 5, C-M7): `r.window` wird direkt aus
    /// `full` per `SourceTexture::upload_window` hochgeladen (Task 16); `render_slot(RenderSlot::Tile, …)` liest `r` aus dem
    /// installierten Platz. `thresholds` = `Some` nur bei aktivem
    /// Schaerfe-Overlay: dann misst der Auftrag zusaetzlich die Kanten in
    /// voller Aufloesung fuer `r.window` (`measure_tile`, Task 7c).
    Tile {
        generation: u64,
        full: Arc<Rgb16Image>,
        r: RenderRef,
        thresholds: Option<Thresholds>,
    },
    /// Schaerfemessung auf dem unbearbeiteten vollen Decode (N7 Task 7c,
    /// Spec „Schärfe-Overlay“): `lumen_gpu::sharpness::measure` mit dem
    /// vollen Rauschmodell, Kanten-Maske auf `edges_long_edge` (Proxy-Kante).
    /// Platz und Generation traegt der Auftrag `LoupePrepJob` (Ruling 4).
    Sharpness {
        full: Arc<Rgb16Image>,
        noise: NoiseModel,
        edges_long_edge: u32,
    },
}

impl PrepareJob {
    /// Bildgeneration, fuer die der Auftrag gestellt wurde (`Sharpness`
    /// traegt keine: 0, die Generation steht im `LoupePrepJob`).
    pub fn generation(&self) -> u64 {
        match self {
            PrepareJob::Preview { generation, .. }
            | PrepareJob::Proxy { generation, .. }
            | PrepareJob::Noise { generation, .. }
            | PrepareJob::Tile { generation, .. } => *generation,
            PrepareJob::Sharpness { .. } => 0,
        }
    }

    pub fn kind(&self) -> PreparedKind {
        match self {
            PrepareJob::Preview { .. } => PreparedKind::Preview,
            PrepareJob::Proxy { .. } => PreparedKind::Proxy,
            PrepareJob::Noise { .. } => PreparedKind::Noise,
            PrepareJob::Tile { .. } => PreparedKind::Tile,
            PrepareJob::Sharpness { .. } => PreparedKind::Sharpness,
        }
    }
}

/// Was der Readback liest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadbackRequest {
    /// Ganzes Ziel (Auto-Ton/WB).
    Whole,
    /// Ein Texel `[x, y]`, Zeile 0 oben (Pipette).
    Texel([u32; 2]),
}

/// GPU-Zeiten fuer Diagnose und Gate.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameTimings {
    /// Das Geraet hat Zeitstempel (`TIMESTAMP_QUERY`).
    pub timestamps: bool,
    /// p95 ueber die letzten 30 `Full`-Frames, `None` bis das Fenster voll ist.
    pub core_p95_ms: Option<f64>,
    /// Dasselbe fuer Drag-Frames (nur Diagnose).
    pub drag_p95_ms: Option<f64>,
}

/// Fehler des Renderers als Anzeigetext (deutsch, Details angehaengt).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderError {
    /// Anzeigetext fuer das Fehlerbanner.
    pub text: String,
    /// Die Neuanlage eines Ausgabeziels scheiterte am Grafikspeicher
    /// (`GpuError::OutOfMemory`); die alten Ziele sind unveraendert.
    pub oom: bool,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for RenderError {}

impl From<GpuError> for RenderError {
    /// `TextureTooLarge` und `OutOfMemory` bekommen den Text aus `strings`
    /// (Spec „Fehlerbehandlung“), Masse bzw. Grund als Details; sonst der
    /// Text von `lumen-gpu`.
    fn from(e: GpuError) -> Self {
        match e {
            GpuError::TextureTooLarge { width, height, max } => RenderError::new(format!(
                "{}{}{width}x{height}, max {max}{}",
                strings::ERR_TEXTURE_TOO_LARGE,
                strings::DETAILS_PREFIX,
                strings::DETAILS_SUFFIX
            )),
            GpuError::OutOfMemory(grund) => RenderError::oom(grund),
            e => RenderError::new(e.to_string()),
        }
    }
}

impl RenderError {
    /// Fehler mit fertigem Anzeigetext.
    pub fn new(text: impl Into<String>) -> Self {
        RenderError {
            text: text.into(),
            oom: false,
        }
    }

    /// Allgemeiner Grafikfehler mit technischem Detail.
    pub fn gpu(detail: impl fmt::Display) -> Self {
        RenderError::new(format!(
            "{}{}{detail}{}",
            strings::ERR_GPU,
            strings::DETAILS_PREFIX,
            strings::DETAILS_SUFFIX
        ))
    }

    /// Ziel-Neuanlage ohne Grafikspeicher: `strings::CROP_OOM` + Details.
    pub fn oom(detail: impl fmt::Display) -> Self {
        RenderError {
            text: format!(
                "{}{}{detail}{}",
                strings::CROP_OOM,
                strings::DETAILS_PREFIX,
                strings::DETAILS_SUFFIX
            ),
            oom: true,
        }
    }
}

/// Aufbereitungsfunktion fuer `lumen-prepare`.
pub type Preparer<P> = Arc<dyn Fn(PrepareJob) -> Result<P, RenderError> + Send + Sync>;

/// GPU-Seite der App. Alle Methoden laufen auf dem UI-Thread (`logic()`),
/// nur die Funktion aus `preparer()` laeuft auf `lumen-prepare`.
pub trait Renderer: 'static {
    type Prepared: PreparedValue + Send + 'static;

    /// Funktion, die einen Auftrag auf einem anderen Thread hochlaedt.
    fn preparer(&self) -> Preparer<Self::Prepared>;
    /// Tauscht Vorschau bzw. Proxy samt Zielen ein; ein Proxy leert die
    /// Messfenster (`GpuTimer::invalidate`).
    fn install(&mut self, p: Self::Prepared);
    /// Vergisst Vorschau, Proxy und Ziele (Bildwechsel, Fehler). Ein offenes
    /// Histogramm, sein Nachlauf und ein offener Readback (auch ein
    /// Anfragefehler) gehoeren zum alten Bild und werden verworfen:
    /// `take_*` liefert sie nie, der Aufrufer vergisst seine offene Anfrage
    /// selbst. Jeder Bildwechsel geht ueber `clear`; `install` eines Proxys
    /// allein (Neuaufbau desselben Bildes) verwirft nichts.
    fn clear(&mut self);
    /// Rendert in `t`. `Drag` ohne eigene Textur rendert `Full` und misst im
    /// Drag-Fenster, `DenoiseDrag` ohne eigene Textur rendert wie `Drag`;
    /// `Before` rendert immer mit Bypass.
    ///
    /// Vorher passt es alle Ziele an `output_size(quelle, p)` an (`Full` und
    /// `Before` aus dem Proxy, `Drag` aus dem Drag-Proxy): bei Abweichung neue
    /// Texturen, dieselben `TextureId`s, Messfenster leer. Scheitert die
    /// Anlage, kommt `RenderError { oom: true, .. }` und alle Ziele bleiben
    /// wie sie waren (nichts gerendert).
    fn render(&mut self, t: Target, p: &DevelopParams) -> Result<(), RenderError>;
    /// Feste Textur-ID und Groesse des Ziels, `None` ohne Proxy bzw. ohne
    /// eigene Drag-Textur.
    fn texture(&self, t: Target) -> Option<(TextureId, [u32; 2])>;
    fn preview_texture(&self) -> Option<(TextureId, [u32; 2])>;
    /// Groesse des installierten Proxys (Quelle der Develop-Passes), `None`
    /// ohne Proxy. Overlays rechnen damit das Seitenverhaeltnis der Quelle.
    fn source_size(&self) -> Option<[u32; 2]>;
    /// Histogramm von `t`. Hoechstens einer unterwegs; eine Anfrage waehrend
    /// eines Laufs wird nach dessen Abholung einmal neu gestellt.
    fn request_histogram(&mut self, t: Target);
    /// 64 Klassen je Kanal, sobald ein Lauf fertig ist.
    fn take_histogram(&mut self) -> Option<HistogramBins>;
    /// Ein Lauf ist unterwegs oder eine Anfrage wartet auf dessen Ende (nach
    /// `take_histogram` neu gestellt): die App braucht weitere Frames, bis
    /// das Ergebnis der letzten Anfrage da ist.
    fn histogram_pending(&self) -> bool;
    /// `false`, wenn ein Readback offen ist. Ein Fehler beim Anfragen gibt
    /// `true` und kommt beim naechsten `take_readback` als `Some(Err)`.
    fn request_readback(&mut self, t: Target, r: ReadbackRequest) -> bool;
    fn take_readback(&mut self) -> Option<Result<ReadbackData, RenderError>>;
    /// N7 Task 12: ganzes Ziel `t` fuer die Statistik der Smart-Suggestion
    /// lesen, auf eigenem Puffer (blockiert Auto-Ton/Pipette nicht). Regeln
    /// wie `request_readback`: `false`, solange einer offen ist (auch ein
    /// von `clear`/`release_editor_gpu` verworfener, bis er fertig ist).
    fn request_stats_readback(&mut self, t: Target) -> bool;
    fn take_stats_readback(&mut self) -> Option<Result<ReadbackData, RenderError>>;
    /// Nicht blockierender Geraete-Poll; holt Timer-Ergebnisse ab.
    fn poll(&mut self);
    fn timings(&self) -> FrameTimings;
    /// Leert die Messfenster beider Timer (`GpuTimer::invalidate`; Messungen
    /// unterwegs verfallen). Die Diagnose trennt so das N3-Set von
    /// `FRAME_EDIT`.
    fn reset_timings(&mut self);
    /// Grund eines Geraeteverlusts oder unbehandelten wgpu-Fehlers.
    fn lost(&self) -> Option<String>;
    fn adapter(&self) -> AdapterSummary;
    /// N6: Editor-Vorschaubild des installierten Proxys mit `p` auf lange
    /// Kante `long_edge` (ohne die Editor-Caches zu verdraengen,
    /// `Developer::render_uncached`), danach asynchroner Readback; Ergebnis
    /// per `poll_thumb`, auch nach `clear` (das Bild wurde vorher
    /// gerendert). Hoechstens einer offen: ein neuer verwirft den alten.
    fn request_thumb(&mut self, p: &DevelopParams, long_edge: u32) -> Result<(), RenderError>;
    /// RGBA8 des zuletzt angeforderten Editor-Vorschaubilds, sobald fertig.
    fn poll_thumb(&mut self) -> Option<(u32, u32, Vec<u8>)>;

    // ----- N7 Render-Plaetze (Ruling 6) -----

    /// Aufbereitetes Bild in den Platz `s` eintauschen (`Editor` = `install`).
    /// Hat der Platz schon eine Ausgabe, bleibt sie bis zum naechsten
    /// `render_slot` sichtbar (Neu-Upload nach freigegebener Quelle, Task 5).
    fn install_slot(&mut self, s: RenderSlot, p: Self::Prepared);
    /// Rendert den Platz in Proxy-Ausgabegroesse (`output_size` der
    /// Parameter) bzw. Kachelgroesse (`Tile`, `RenderRef` aus dem Platz).
    fn render_slot(&mut self, s: RenderSlot, p: &DevelopParams) -> Result<(), RenderError>;
    /// Ausgabetextur des Platzes samt Groesse.
    fn slot_texture(&self, s: RenderSlot) -> Option<(TextureId, [u32; 2])>;
    /// Filter, mit dem der Platz bei egui angemeldet ist.
    fn slot_filter(&self, s: RenderSlot) -> wgpu::FilterMode {
        s.filter()
    }
    /// Vorschaubild aus der Quelle des Platzes (`render_uncached`, RGBA8,
    /// Ergebnis ueber `poll_thumb`); `false`, wenn der Platz keine Quelle hat
    /// oder ein Readback offen ist.
    fn request_thumb_slot(&mut self, s: RenderSlot, p: &DevelopParams, long_edge: u32) -> bool;
    /// Quelle des Platzes frei (`Developer::evict_source`), die Ausgabe
    /// bleibt.
    fn release_slot_source(&mut self, s: RenderSlot);
    /// Quelle und Ausgabe des Platzes frei.
    fn drop_slot(&mut self, s: RenderSlot);
    /// Tauscht Quelle, Ausgabe und egui-ID zweier Lupen-Plaetze (Blaettern
    /// ohne Develop, Task 5); andere Plaetze bleiben unberuehrt.
    fn swap_slots(&mut self, a: RenderSlot, b: RenderSlot);
    /// Vorhergesagte GPU-Zeit (ms) eines Renders in den Platz (Vorab-
    /// Entwickeln, Spec „GPU und Hintergrundarbeit“). Standard ist die
    /// Regel der Spec (`prefetch::rule_predict_ms`).
    fn predict_slot_ms(&self, _s: RenderSlot, p: &DevelopParams) -> f64 {
        crate::loupe::prefetch::rule_predict_ms(p)
    }
    /// Quelle, Ziele und Caches des Editors frei (Lupe offen); die
    /// eingebettete Vorschau bleibt.
    fn release_editor_gpu(&mut self);
    /// Schaerfe-Overlay des Platzes (N7 Task 7c, Pass `sharpness-overlay`)
    /// in der Groesse seiner Ausgabe (`Loupe(_)`) bzw. Kachel (`Tile`, mit
    /// der Kachel-Maske aus `PrepareJob::Tile`, sonst der verkleinerten
    /// Maske) aus der Messung `map` mit der Geometrie von `p`. Braucht keine
    /// Quelle, nur eine Ausgabe; die Overlay-Textur zieht mit `swap_slots`
    /// mit und faellt mit `drop_slot` weg.
    fn render_overlay_slot(
        &mut self,
        s: RenderSlot,
        map: &Arc<SharpnessMap>,
        p: &DevelopParams,
        mode: OverlayMode,
    ) -> Result<(), RenderError>;
    /// Overlay-Textur des Platzes samt Groesse (`None` ohne Overlay).
    fn overlay_texture(&self, s: RenderSlot) -> Option<(TextureId, [u32; 2])>;
    /// Messung des Bildes im Platz `s` (Ergebnis von `PrepareJob::Sharpness`,
    /// Texturen schon im Preparer hochgeladen) an den Platz haengen; zieht
    /// mit `swap_slots` mit, faellt mit `drop_slot` weg.
    fn install_sharpness(&mut self, _s: RenderSlot, _p: Self::Prepared) {}
    /// Overlay des Platzes frei (Schaerfe-Anzeige aus); Quelle und Ausgabe
    /// bleiben.
    fn drop_overlay_slot(&mut self, s: RenderSlot);
    /// N6: GPU-Zeiten (ms) der seit dem letzten Aufruf gemessenen Editor-
    /// Frames (`Full` und `Drag`), fuer `interactive_p95` des GPU-
    /// Schedulers. Ohne Zeitstempel leer.
    fn drain_frame_ms(&mut self) -> Vec<f64> {
        Vec::new()
    }
}

/// Zielgroesse eines Editor-Vorschaubilds: `output_size` auf lange Kante
/// `long_edge` verkleinert (nie vergroessert).
pub fn thumb_size(out: [u32; 2], long_edge: u32) -> [u32; 2] {
    let lang = out[0].max(out[1]);
    if lang <= long_edge || lang == 0 {
        return out;
    }
    let s = f64::from(long_edge) / f64::from(lang);
    [
        ((f64::from(out[0]) * s).round() as u32).max(1),
        ((f64::from(out[1]) * s).round() as u32).max(1),
    ]
}

/// Eine Textur samt View und Groesse.
struct Ziel {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: [u32; 2],
}

impl Ziel {
    fn neu(gpu: &Gpu, size: [u32; 2], usage: wgpu::TextureUsages, label: &str) -> Ziel {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ziel {
            texture,
            view,
            size,
        }
    }

    /// Ausgabeziel des Develop-Passes (Histogramm und Readback lesen es).
    fn ausgabe(gpu: &Gpu, size: [u32; 2], label: &str) -> Ziel {
        Ziel::neu(
            gpu,
            size,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            label,
        )
    }
}

/// Proxy mit Drag-Proxy, Entrauschen-Ziehbild und den Ausgabezielen.
struct ProxySatz {
    generation: u64,
    /// Schaetzung auf dem Proxy (vor dem Upload).
    noise: NoiseModel,
    source: SourceTexture,
    drag_source: Option<SourceTexture>,
    denoise_drag_source: Option<SourceTexture>,
    full: Ziel,
    drag: Option<Ziel>,
    denoise_drag: Option<Ziel>,
    before: Ziel,
}

enum Inhalt {
    Preview(Ziel),
    Proxy(Box<ProxySatz>),
    /// Proxy fuer einen Lupen-Platz (`ProxyOutputs::Slot(_)`/`SourceOnly`):
    /// Generation, Schaetzung, Quelle, Ausgabe nur bei `Slot`.
    SlotProxy(u64, NoiseModel, SourceTexture, Option<Ziel>),
    /// Rauschmodell aus dem vollen Decode samt Generation.
    Noise(u64, NoiseModel),
    /// Quellfenster der Zoom-Kachel samt Bezug und Kachel-Maske
    /// (`measure_tile`, nur bei aktivem Schaerfe-Overlay, schon als Textur).
    Tile(SourceTexture, RenderRef, Option<TileEdges>),
    /// Schaerfemessung samt Dauer (ms) und ihren Texturen (im Preparer
    /// hochgeladen, Review 7c: nicht auf dem UI-Thread).
    Sharpness(Arc<SharpnessMap>, f64, SharpnessTextures),
}

/// Ergebnis von `WgpuRenderer::preparer`.
pub struct WgpuPrepared(Inhalt);

impl PreparedValue for WgpuPrepared {
    fn kind(&self) -> PreparedKind {
        match self.0 {
            Inhalt::Preview(_) => PreparedKind::Preview,
            Inhalt::Proxy(_) | Inhalt::SlotProxy(..) => PreparedKind::Proxy,
            Inhalt::Noise(..) => PreparedKind::Noise,
            Inhalt::Tile(..) => PreparedKind::Tile,
            Inhalt::Sharpness(..) => PreparedKind::Sharpness,
        }
    }

    fn noise(&self) -> Option<(u64, NoiseModel)> {
        match &self.0 {
            Inhalt::Preview(_) | Inhalt::Tile(..) | Inhalt::Sharpness(..) => None,
            Inhalt::Proxy(s) => Some((s.generation, s.noise)),
            Inhalt::SlotProxy(g, m, ..) => Some((*g, *m)),
            Inhalt::Noise(g, m) => Some((*g, *m)),
        }
    }

    fn sharpness(&self) -> Option<Arc<SharpnessMap>> {
        match &self.0 {
            Inhalt::Sharpness(m, ..) => Some(Arc::clone(m)),
            _ => None,
        }
    }

    fn sharpness_ms(&self) -> Option<f64> {
        match &self.0 {
            Inhalt::Sharpness(_, ms, _) => Some(*ms),
            _ => None,
        }
    }
}

/// Render-Platz der Lupe bzw. Kachel im `WgpuRenderer`.
struct SlotSatz {
    /// Feste egui-ID (Filter nach `RenderSlot::filter`).
    id: TextureId,
    /// Filter, mit dem `id` zuletzt angemeldet wurde.
    filter: wgpu::FilterMode,
    source: Option<SourceTexture>,
    out: Option<Ziel>,
    /// Bezug der Kachel (nur `RenderSlot::Tile`).
    tile: Option<RenderRef>,
    /// Kachel-Maske (`measure_tile`) der eingesetzten Kachel, als Textur.
    tile_edges: Option<TileEdges>,
    /// Hochgeladene Messung fuer das Overlay; der `Arc` haelt die Messung
    /// fest, damit ihre Adresse nicht wiederverwendet wird (Vergleich per
    /// `Arc::ptr_eq`).
    sharp: Option<(Arc<SharpnessMap>, SharpnessTextures)>,
    /// Schaerfe-Overlay und seine feste egui-ID (einmal angemeldet).
    overlay: Option<Ziel>,
    overlay_id: Option<TextureId>,
}

impl SlotSatz {
    fn leer(id: TextureId, filter: wgpu::FilterMode) -> SlotSatz {
        SlotSatz {
            id,
            filter,
            source: None,
            out: None,
            tile: None,
            tile_edges: None,
            sharp: None,
            overlay: None,
            overlay_id: None,
        }
    }
}

/// Indizes in `WgpuRenderer::ids`.
const ID_FULL: usize = 0;
const ID_DRAG: usize = 1;
const ID_BEFORE: usize = 2;
const ID_PREVIEW: usize = 3;
const ID_DENOISE_DRAG: usize = 4;

/// Renderer auf dem wgpu-Geraet von eframe (oder headless in Tests).
pub struct WgpuRenderer {
    gpu: Arc<Gpu>,
    egui: Arc<RwLock<egui_wgpu::Renderer>>,
    developer: Developer,
    histogram: HistogramPass,
    readback: ReadbackPass,
    full_timer: Option<GpuTimer>,
    drag_timer: Option<GpuTimer>,
    /// Full, Drag, Before, Vorschau, Entrauschen-Ziehbild: einmal
    /// registriert, danach umgehaengt.
    ids: [TextureId; 5],
    /// 1x1-Platzhalter fuer IDs ohne Inhalt (gibt alte Texturen frei).
    platzhalter: Ziel,
    proxy: Option<Box<ProxySatz>>,
    preview: Option<Ziel>,
    /// Ziel einer Histogramm-Anfrage, die waehrend eines Laufs kam.
    histogramm_nachlauf: Option<Target>,
    /// Fehler beim Anfragen eines Readbacks, abzuholen per `take_readback`.
    readback_fehler: Option<RenderError>,
    /// Der offene Readback gehoert zu einem Bild vor `clear` (verwerfen).
    readback_verwerfen: bool,
    /// Dasselbe fuer das offene Histogramm.
    histogramm_verwerfen: bool,
    /// Unbehandelte wgpu-Fehler (`device::install_error_hook`).
    unbehandelt: Arc<Mutex<Option<String>>>,
    /// N7 Task 12: Readback fuer die Statistik der Smart-Suggestion (eigener
    /// Puffer), Anfragefehler und Verwerfen wie beim Readback oben.
    stats_readback: ReadbackPass,
    stats_fehler: Option<RenderError>,
    stats_verwerfen: bool,
    /// N6: Readback des Editor-Vorschaubilds (eigener Puffer, unabhaengig
    /// vom Readback fuer Auto-Ton/Pipette) samt Textur, bis er fertig ist.
    thumb_readback: ReadbackPass,
    thumb_tex: Option<wgpu::Texture>,
    /// N7: Plaetze ausser dem Editor.
    slots: HashMap<RenderSlot, SlotSatz>,
    /// N7 Task 7c: Schaerfe-Uploads auf dem UI-Thread (Messung bzw.
    /// Kachel-Maske), nur Tests.
    overlay_uploads: u64,
    /// Testhaken: so viele weitere Kachel-Kanten-Uploads scheitern
    /// (`__fail_tile_edges`, Review R2 app-loupe, Finding 5).
    tile_edges_fail: Arc<AtomicU32>,
}

impl WgpuRenderer {
    /// RGBA8-Pixel der Ausgabe eines Lupen-Platzes bzw. der Kachel (Test und
    /// Selbsttest `--selftest-catalog`, N7 Task 16), `None` ohne Ausgabe.
    /// Wartet auf die GPU.
    pub fn __read_slot(&self, s: RenderSlot) -> Option<Vec<u8>> {
        let out = self.slots.get(&s)?.out.as_ref()?;
        lumen_gpu::__read_texture(&self.gpu, &out.texture, 4)
    }

    /// Testhaken: die naechsten `n` Uploads der Kachel-Kanten (`PrepareJob::
    /// Tile` mit Schwellen) scheitern wie bei fehlendem Grafikspeicher.
    pub fn __fail_tile_edges(&self, n: u32) {
        self.tile_edges_fail.store(n, Ordering::SeqCst);
    }

    /// Hat die Kachel eine Kanten-Maske in voller Aufloesung? (Test)
    pub fn __has_tile_edges(&self) -> bool {
        self.slots
            .get(&RenderSlot::Tile)
            .is_some_and(|x| x.tile_edges.is_some())
    }

    /// `egui` ist `RenderState::renderer` von eframe (bzw. in Tests ein
    /// eigener auf demselben Geraet). Setzt den Handler fuer unbehandelte
    /// wgpu-Fehler des Geraets.
    pub fn new(gpu: Arc<Gpu>, egui: Arc<RwLock<egui_wgpu::Renderer>>) -> Self {
        let unbehandelt = crate::device::install_error_hook(&gpu.device);
        let platzhalter = Ziel::neu(
            &gpu,
            [1, 1],
            wgpu::TextureUsages::TEXTURE_BINDING,
            "lumen-platzhalter",
        );
        let ids = {
            let mut e = egui.write();
            std::array::from_fn(|_| {
                e.register_native_texture(&gpu.device, &platzhalter.view, wgpu::FilterMode::Linear)
            })
        };
        WgpuRenderer {
            developer: Developer::new(&gpu, TARGET_FORMAT),
            histogram: HistogramPass::new(&gpu),
            readback: ReadbackPass::new(&gpu),
            thumb_readback: ReadbackPass::new(&gpu),
            stats_readback: ReadbackPass::new(&gpu),
            stats_fehler: None,
            stats_verwerfen: false,
            thumb_tex: None,
            slots: HashMap::new(),
            overlay_uploads: 0,
            tile_edges_fail: Arc::new(AtomicU32::new(0)),
            full_timer: GpuTimer::new(&gpu),
            drag_timer: GpuTimer::new(&gpu),
            gpu,
            egui,
            ids,
            platzhalter,
            proxy: None,
            preview: None,
            histogramm_nachlauf: None,
            readback_fehler: None,
            readback_verwerfen: false,
            histogramm_verwerfen: false,
            unbehandelt,
        }
    }

    /// Das Geraet (Diagnose, Selbsttest).
    pub fn gpu(&self) -> &Arc<Gpu> {
        &self.gpu
    }

    /// Nur Tests: Schaerfe-Uploads auf dem UI-Thread (Messung bzw.
    /// Kachel-Maske) seit dem Start (N7 Task 7c).
    #[doc(hidden)]
    pub fn __overlay_uploads(&self) -> u64 {
        self.overlay_uploads
    }

    /// Nur Tests: Eintraege im Overlay-Bindungsgruppen-Cache des
    /// `Developer` (Abschluss-Review R1 gpu-raw).
    #[doc(hidden)]
    pub fn __overlay_bind_groups(&self) -> usize {
        self.developer.__overlay_bind_groups()
    }

    /// Nur Tests: belegte Eintraege des Masken-Caches des `Developer`.
    #[doc(hidden)]
    pub fn __mask_effect_entries(&self) -> usize {
        self.developer.__mask_effect_entries()
    }

    fn haenge_um(&self, id: usize, view: &wgpu::TextureView) {
        self.egui.write().update_egui_texture_from_wgpu_texture(
            &self.gpu.device,
            view,
            wgpu::FilterMode::Linear,
            self.ids[id],
        );
    }

    /// Holt einen fertigen, verworfenen Readback ab und gibt den Pass frei.
    fn alten_readback_abraeumen(&mut self) {
        if self.readback_verwerfen {
            let _ = self.readback.try_take();
            self.readback_verwerfen = self.readback.is_pending();
        }
    }

    /// Dasselbe fuer den Statistik-Readback.
    fn alten_stats_abraeumen(&mut self) {
        if self.stats_verwerfen {
            let _ = self.stats_readback.try_take();
            self.stats_verwerfen = self.stats_readback.is_pending();
        }
    }

    /// Passt die Ausgabeziele an die Ausgabegroesse von `p` an (Spec
    /// „Ausgabegröße und Ziele“). Alle drei gemeinsam, damit Layout-Groesse
    /// (`out_full`), Drag-Bild und Vorher-Seite dasselbe Seitenverhaeltnis
    /// haben. Anlage in einem `OutOfMemory`-Fehlerbereich (gilt je Thread,
    /// hier der UI-Thread); bei Fehler bleibt alles beim Alten. Nach dem
    /// Tausch wird der Masken-Cache des `Developer` geleert.
    fn ziele_anpassen(&mut self, p: &DevelopParams) -> Result<(), RenderError> {
        let Some(satz) = self.proxy.as_deref() else {
            return Ok(());
        };
        let voll = output_size(satz.source.width, satz.source.height, p);
        let neue_groesse = |src: &Option<SourceTexture>, ziel: &Option<Ziel>| {
            let s = src.as_ref().map(|d| output_size(d.width, d.height, p));
            match (ziel, s) {
                (Some(z), Some(s)) => (z.size != s).then_some(s),
                _ => None,
            }
        };
        let full_neu = satz.full.size != voll;
        let before_neu = satz.before.size != voll;
        let drag_neu = neue_groesse(&satz.drag_source, &satz.drag);
        let denoise_neu = neue_groesse(&satz.denoise_drag_source, &satz.denoise_drag);
        if !full_neu && !before_neu && drag_neu.is_none() && denoise_neu.is_none() {
            return Ok(());
        }
        let gpu = &self.gpu;
        let bereich = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let full = full_neu.then(|| Ziel::ausgabe(gpu, voll, "lumen-out-full"));
        let before = before_neu.then(|| Ziel::ausgabe(gpu, voll, "lumen-out-before"));
        let drag = drag_neu.map(|s| Ziel::ausgabe(gpu, s, "lumen-out-drag"));
        let denoise = denoise_neu.map(|s| Ziel::ausgabe(gpu, s, "lumen-out-denoise-drag"));
        if let Some(e) = pollster::block_on(bereich.pop()) {
            return Err(GpuError::OutOfMemory(e.to_string()).into());
        }
        if let Some(satz) = self.proxy.as_deref_mut() {
            if let Some(z) = full {
                satz.full = z;
            }
            if let Some(z) = before {
                satz.before = z;
            }
            if let Some(z) = drag {
                satz.drag = Some(z);
            }
            if let Some(z) = denoise {
                satz.denoise_drag = Some(z);
            }
        }
        if let Some(satz) = self.proxy.as_deref() {
            self.haenge_um(ID_FULL, &satz.full.view);
            self.haenge_um(ID_BEFORE, &satz.before.view);
            if let Some(d) = &satz.drag {
                self.haenge_um(ID_DRAG, &d.view);
            }
            if let Some(d) = &satz.denoise_drag {
                self.haenge_um(ID_DENOISE_DRAG, &d.view);
            }
        }
        // Masken-Wirkungen der alten Zielgroesse und Detail-Caches der alten
        // Quellen sind ab jetzt tot (N4 Plan Task 10, N5 Task 3: Caches
        // leeren bei Neuanlage der Ziele).
        self.developer.invalidate_caches();
        self.timer_leeren();
        Ok(())
    }

    fn timer_leeren(&mut self) {
        for t in [&mut self.full_timer, &mut self.drag_timer]
            .into_iter()
            .flatten()
        {
            t.invalidate();
        }
    }

    /// Platz `s` mit neuer Quelle und Ausgabe belegen; die egui-ID wird beim
    /// ersten Mal mit dem Filter des Platzes angemeldet, danach umgehaengt.
    /// Setzt Quelle und Ausgabe des Platzes; ohne Ausgabe
    /// (`ProxyOutputs::SourceOnly` in einen Platz, der keine mehr hat) zeigt
    /// die ID den Platzhalter, bis `platz_rendern` die Ausgabe anlegt.
    fn platz_neu(&mut self, s: RenderSlot, source: SourceTexture, out: Option<Ziel>) {
        if let Some(alt) = self.slots.get_mut(&s).and_then(|x| x.source.take()) {
            self.developer.evict_source(alt.id);
        }
        let filter = s.filter();
        let view = out.as_ref().map_or(&self.platzhalter.view, |z| &z.view);
        let id = match self.slots.get(&s) {
            Some(x) => {
                self.egui.write().update_egui_texture_from_wgpu_texture(
                    &self.gpu.device,
                    view,
                    filter,
                    x.id,
                );
                x.id
            }
            None => self
                .egui
                .write()
                .register_native_texture(&self.gpu.device, view, filter),
        };
        let mut satz = self
            .slots
            .remove(&s)
            .unwrap_or_else(|| SlotSatz::leer(id, filter));
        satz.id = id;
        satz.filter = filter;
        satz.source = Some(source);
        satz.out = out;
        satz.tile = None;
        self.slots.insert(s, satz);
    }

    /// Kachel-Quelle in den Platz `Tile`; eine vorhandene Ausgabe bleibt bis
    /// zum naechsten `render_slot` sichtbar.
    fn kachel_einsetzen(&mut self, source: SourceTexture, r: RenderRef, edges: Option<TileEdges>) {
        let s = RenderSlot::Tile;
        if let Some(x) = self.slots.get_mut(&s) {
            if let Some(alt) = x.source.replace(source) {
                self.developer.evict_source(alt.id);
            }
            x.tile = Some(r);
            // Bindungsgruppen der alten Kachel-Maske halten sonst deren
            // Textur im Overlay-Cache (Abschluss-Review R1 gpu-raw).
            if let Some(alt) = std::mem::replace(&mut x.tile_edges, edges) {
                self.developer.release_overlay_tile(&alt);
            }
            return;
        }
        let filter = s.filter();
        let id = self.egui.write().register_native_texture(
            &self.gpu.device,
            &self.platzhalter.view,
            filter,
        );
        let mut satz = SlotSatz::leer(id, filter);
        satz.source = Some(source);
        satz.tile = Some(r);
        satz.tile_edges = edges;
        self.slots.insert(s, satz);
    }

    /// Platz `s`, bei Bedarf neu (egui-ID auf dem Platzhalter).
    fn satz_mut(&mut self, s: RenderSlot) -> &mut SlotSatz {
        if !self.slots.contains_key(&s) {
            let filter = s.filter();
            let id = self.egui.write().register_native_texture(
                &self.gpu.device,
                &self.platzhalter.view,
                filter,
            );
            self.slots.insert(s, SlotSatz::leer(id, filter));
        }
        self.slots
            .get_mut(&s)
            .unwrap_or_else(|| unreachable!("Platz eben angelegt"))
    }

    /// Messung `map` fuer den Platz `s` als Texturen: im Preparer
    /// hochgeladen und per `install_sharpness` an einen Platz gehaengt
    /// (gleiche Messung) -> geteilt; sonst Rueckfall Upload hier (z. B.
    /// nach `drop_slot` und neuem Upload desselben Bildes).
    fn messung_texturen(
        &mut self,
        s: RenderSlot,
        map: &Arc<SharpnessMap>,
    ) -> Result<SharpnessTextures, RenderError> {
        let vorhanden = self
            .slots
            .values()
            .filter_map(|x| x.sharp.as_ref())
            .find(|(m, _)| Arc::ptr_eq(m, map))
            .map(|(_, t)| t.clone());
        let t = match vorhanden {
            Some(t) => t,
            None => {
                self.overlay_uploads += 1;
                SharpnessTextures::upload(&self.gpu, map)?
            }
        };
        if let Some(x) = self.slots.get_mut(&s)
            && !x.sharp.as_ref().is_some_and(|(m, _)| Arc::ptr_eq(m, map))
        {
            x.sharp = Some((Arc::clone(map), t.clone()));
        }
        Ok(t)
    }

    /// Overlay-Pass fuer den Platz in OOM-/Validation-Bereichen.
    fn overlay_rendern(
        &mut self,
        s: RenderSlot,
        map: &Arc<SharpnessMap>,
        p: &DevelopParams,
        mode: OverlayMode,
    ) -> Result<(), RenderError> {
        let Some(satz) = self.slots.get(&s) else {
            return Err(RenderError::gpu("Overlay ohne Platz"));
        };
        // Bezug = die gemessene volle Quelle (die Messung kennt ihre
        // Groesse), die Geometrie arbeitet in UV.
        let r = match (s, satz.tile, satz.out.as_ref()) {
            (RenderSlot::Tile, Some(r), _) => r,
            (RenderSlot::Loupe(_), _, Some(out)) => {
                RenderRef::whole(map.src_size[0], map.src_size[1], out.size)
            }
            _ => return Err(RenderError::gpu("Overlay ohne Ausgabe")),
        };
        // Kachel-Maske: schon Textur (Preparer), hier nur Verweise.
        let kanten = satz.tile_edges.clone();
        // Vorhandene Overlay-Textur des Platzes wiederverwenden (gleiche
        // Groesse; N7 Task 16, Optimierungsrunde).
        let alt = satz.overlay.as_ref().map(|z| z.texture.clone());
        let ganz = self.messung_texturen(s, map)?;
        let tex = match (&kanten, s) {
            (Some(k), RenderSlot::Tile) => ganz.with_tile(k)?,
            _ => ganz,
        };
        let gpu = &self.gpu;
        let oom = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let ergebnis = self.developer.render_sharpness_overlay_into(
            gpu,
            &tex,
            p,
            r,
            mode,
            alt.as_ref(),
            &mut |cmd, _| {
                gpu.queue.submit([cmd]);
                None
            },
        );
        let fehler_validation = pollster::block_on(validation.pop());
        let fehler_oom = pollster::block_on(oom.pop());
        if let Some(e) = fehler_oom {
            return Err(GpuError::OutOfMemory(e.to_string()).into());
        }
        if let Some(e) = fehler_validation {
            return Err(RenderError::gpu(e));
        }
        let texture = ergebnis?;
        let alt_id = self.slots.get(&s).and_then(|x| x.overlay_id);
        if alt_id.is_some() && alt.as_ref() == Some(&texture) {
            // Gleiche Textur: egui zeigt sie schon an.
            return Ok(());
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let size = [texture.width(), texture.height()];
        let filter = s.filter();
        let id = match alt_id {
            Some(id) => {
                self.egui.write().update_egui_texture_from_wgpu_texture(
                    &self.gpu.device,
                    &view,
                    filter,
                    id,
                );
                id
            }
            None => self
                .egui
                .write()
                .register_native_texture(&self.gpu.device, &view, filter),
        };
        if let Some(x) = self.slots.get_mut(&s) {
            x.overlay_id = Some(id);
            x.overlay = Some(Ziel {
                texture,
                view,
                size,
            });
        }
        Ok(())
    }

    /// Overlay des Platzes frei, die egui-ID zeigt auf den Platzhalter.
    fn overlay_weg(&mut self, s: RenderSlot) {
        if let Some(x) = self.slots.get_mut(&s) {
            x.overlay = None;
            if let Some(id) = x.overlay_id {
                self.egui.write().update_egui_texture_from_wgpu_texture(
                    &self.gpu.device,
                    &self.platzhalter.view,
                    s.filter(),
                    id,
                );
            }
        }
    }

    /// Rendert die Kachel ueber den ungecachten Weg (`render_uncached_ref`,
    /// Ausgabe im `out_format` des Developers) in Kachelgroesse und haengt
    /// die egui-ID mit `Nearest` auf die neue Textur.
    fn kachel_rendern(&mut self, p: &DevelopParams) -> Result<(), RenderError> {
        let s = RenderSlot::Tile;
        let Some(satz) = self.slots.get(&s) else {
            return Err(RenderError::gpu("Kachel-Platz ohne Kachel"));
        };
        let (Some(src), Some(r)) = (satz.source.as_ref(), satz.tile) else {
            return Err(RenderError::gpu("Kachel-Platz ohne Kachel"));
        };
        let gpu = &self.gpu;
        let oom = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let ergebnis = self
            .developer
            .render_uncached_ref(gpu, src, p, r, &mut |cmd, _| {
                gpu.queue.submit([cmd]);
                None
            });
        let fehler_validation = pollster::block_on(validation.pop());
        let fehler_oom = pollster::block_on(oom.pop());
        if let Some(e) = fehler_oom {
            return Err(GpuError::OutOfMemory(e.to_string()).into());
        }
        if let Some(e) = fehler_validation {
            return Err(RenderError::gpu(e));
        }
        let texture = ergebnis?;
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let size = [texture.width(), texture.height()];
        let id = satz.id;
        let filter = s.filter();
        self.egui.write().update_egui_texture_from_wgpu_texture(
            &self.gpu.device,
            &view,
            filter,
            id,
        );
        if let Some(x) = self.slots.get_mut(&s) {
            x.filter = filter;
            x.out = Some(Ziel {
                texture,
                view,
                size,
            });
        }
        Ok(())
    }

    /// Rendert die Quelle des Platzes in seine Ausgabe (Groesse nach
    /// `output_size`, bei Wechsel neu angelegt und umgehaengt).
    fn platz_rendern(&mut self, s: RenderSlot, p: &DevelopParams) -> Result<(), RenderError> {
        let Some(satz) = self.slots.get(&s) else {
            return Err(RenderError::gpu("render ohne Quelle"));
        };
        let Some(src) = satz.source.as_ref() else {
            return Err(RenderError::gpu("render ohne Quelle"));
        };
        let groesse = output_size(src.width, src.height, p);
        if satz.out.as_ref().map(|z| z.size) != Some(groesse) {
            let bereich = self
                .gpu
                .device
                .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let z = Ziel::ausgabe(&self.gpu, groesse, "lumen-out-slot");
            if let Some(e) = pollster::block_on(bereich.pop()) {
                return Err(GpuError::OutOfMemory(e.to_string()).into());
            }
            let id = satz.id;
            self.egui.write().update_egui_texture_from_wgpu_texture(
                &self.gpu.device,
                &z.view,
                s.filter(),
                id,
            );
            if let Some(x) = self.slots.get_mut(&s) {
                x.out = Some(z);
            }
        }
        let Some(satz) = self.slots.get(&s) else {
            return Err(RenderError::gpu("render ohne Quelle"));
        };
        let (Some(src), Some(out)) = (satz.source.as_ref(), satz.out.as_ref()) else {
            return Err(RenderError::gpu("render ohne Quelle"));
        };
        let oom = self
            .gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let ergebnis = self
            .developer
            .render(&self.gpu, src, p, &out.view, out.size);
        if let Some(e) = pollster::block_on(oom.pop()) {
            self.developer.invalidate_caches();
            return Err(GpuError::OutOfMemory(e.to_string()).into());
        }
        ergebnis.map_err(RenderError::from)
    }

    /// Rendert `t` ohne eigene Fehlerbereiche (die setzt `render`).
    fn render_ohne_bereich(&mut self, t: Target, p: &DevelopParams) -> Result<(), RenderError> {
        let Some(satz) = self.proxy.as_ref() else {
            return Err(RenderError::gpu("render ohne Proxy"));
        };
        let gpu = &self.gpu;
        let dev = &self.developer;
        let timed = |src: &SourceTexture, ziel: &Ziel, timer: Option<&mut GpuTimer>| match timer {
            Some(timer) => dev.render_timed(gpu, src, p, &ziel.view, ziel.size, timer),
            None => dev.render(gpu, src, p, &ziel.view, ziel.size),
        };
        let drag = |timer: Option<&mut GpuTimer>| match (&satz.drag_source, &satz.drag) {
            (Some(src), Some(ziel)) => timed(src, ziel, timer),
            _ => timed(&satz.source, &satz.full, timer),
        };
        match t {
            Target::Full => timed(&satz.source, &satz.full, self.full_timer.as_mut())?,
            Target::Drag => drag(self.drag_timer.as_mut())?,
            Target::DenoiseDrag => match (&satz.denoise_drag_source, &satz.denoise_drag) {
                (Some(src), Some(ziel)) => timed(src, ziel, self.drag_timer.as_mut())?,
                _ => drag(self.drag_timer.as_mut())?,
            },
            Target::Before => {
                let bypass = p.clone().with_bypass(true);
                dev.render(
                    gpu,
                    &satz.source,
                    &bypass,
                    &satz.before.view,
                    satz.before.size,
                )?;
            }
        }
        Ok(())
    }
}

/// Vorschaubild aus `src` rendern und den Readback stellen (Editor und
/// Render-Plaetze teilen den Puffer `thumb_readback`).
fn thumb_rendern(
    gpu: &Gpu,
    developer: &Developer,
    readback: &mut ReadbackPass,
    src: &SourceTexture,
    p: &DevelopParams,
    long_edge: u32,
) -> Result<wgpu::Texture, RenderError> {
    // Ein offener Readback gehoert zum vorigen Auftrag: abholen und
    // verwerfen (der Pass nimmt sonst keinen neuen an).
    if readback.is_pending() {
        let _ = readback.try_take();
        if readback.is_pending() {
            return Err(RenderError::gpu("Vorschaubild-Readback offen"));
        }
    }
    let ziel = thumb_size(output_size(src.width, src.height, p), long_edge);
    let tex = developer.render_uncached(gpu, src, p, ziel, &mut |cmd, _| {
        gpu.queue.submit([cmd]);
        None
    })?;
    let _ = readback.request_whole(gpu, &tex)?;
    Ok(tex)
}

/// Textur, die Histogramm und Readback fuer `t` lesen (Drag ohne eigene
/// Textur = `out_full`, Entrauschen-Ziehbild ohne eigene Textur = Drag, wie
/// beim Rendern).
fn lese_textur(proxy: Option<&ProxySatz>, t: Target) -> Option<&wgpu::Texture> {
    let p = proxy?;
    let drag = p.drag.as_ref().unwrap_or(&p.full);
    Some(match t {
        Target::Full => &p.full.texture,
        Target::Drag => &drag.texture,
        Target::DenoiseDrag => &p.denoise_drag.as_ref().unwrap_or(drag).texture,
        Target::Before => &p.before.texture,
    })
}

/// Laedt einen Auftrag hoch; Puffer und Texturen in Fehlerbereichen
/// (OutOfMemory, Validation, Spec „Fehlerbehandlung“). Die Bereiche gelten
/// je Thread, hier also fuer `lumen-prepare`.
fn vorbereiten(
    gpu: &Gpu,
    job: PrepareJob,
    kanten_fehler: &AtomicU32,
) -> Result<WgpuPrepared, RenderError> {
    let kachel = job.kind() == PreparedKind::Tile;
    let oom = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let ergebnis = vorbereiten_ohne_bereich(gpu, job, kanten_fehler);
    let fehler_validation = pollster::block_on(validation.pop());
    let fehler_oom = pollster::block_on(oom.pop());
    let ergebnis = ergebnis?;
    // Kachel: fehlender Grafikspeicher ist ein Fall fuer den Rueckfall der
    // Lupe (halbe Kachel, dann Vorschau), kein allgemeiner Grafikfehler.
    if kachel
        && gpu.lost_reason().is_none()
        && let Some(e) = &fehler_oom
    {
        return Err(RenderError::oom(e));
    }
    if let Some(e) = fehler_oom.or(fehler_validation) {
        return Err(match gpu.lost_reason() {
            Some(grund) => GpuError::DeviceLost(grund).into(),
            None => RenderError::gpu(e),
        });
    }
    Ok(ergebnis)
}

/// Kanten-Maske einer Zoom-Kachel in voller Aufloesung (Spec „1:1-Zoom“
/// beim Overlay) messen und hochladen, in eigenen Fehlerbereichen: scheitert
/// nur sie (z. B. Grafikspeicher), bleibt die Kachel und das Overlay nimmt
/// die Maske der Bild-Messung (Review R2 app-loupe, Finding 5, Task 7c
/// aufgeschoben). Nur ein Geraeteverlust ist ein Fehler.
fn kachel_kanten(
    gpu: &Gpu,
    full: &Rgb16Image,
    window: [u32; 4],
    t: &Thresholds,
    kanten_fehler: &AtomicU32,
) -> Result<Option<TileEdges>, RenderError> {
    let k = lumen_gpu::sharpness::measure_tile(full, window, t);
    let oom = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let haken = kanten_fehler
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
        .is_ok();
    let ergebnis = if haken {
        Err(GpuError::OutOfMemory("Testhaken Kachel-Kanten".into()))
    } else {
        TileEdges::upload(gpu, &k, window)
    };
    let fehler_validation = pollster::block_on(validation.pop());
    let fehler_oom = pollster::block_on(oom.pop());
    let fehler = match (ergebnis, fehler_oom.or(fehler_validation)) {
        (Ok(kanten), None) => return Ok(Some(kanten)),
        (Err(e), _) => e.to_string(),
        (Ok(_), Some(e)) => e.to_string(),
    };
    if let Some(grund) = gpu.lost_reason() {
        return Err(GpuError::DeviceLost(grund).into());
    }
    eprintln!("lumen: Kachel-Kanten nicht hochgeladen, Overlay mit Bild-Messung: {fehler}");
    Ok(None)
}

fn vorbereiten_ohne_bereich(
    gpu: &Gpu,
    job: PrepareJob,
    kanten_fehler: &AtomicU32,
) -> Result<WgpuPrepared, RenderError> {
    if let Some(grund) = gpu.lost_reason() {
        return Err(GpuError::DeviceLost(grund).into());
    }
    match job {
        PrepareJob::Preview {
            width,
            height,
            rgba,
            ..
        } => {
            if width == 0 || height == 0 {
                return Err(GpuError::EmptyImage.into());
            }
            let max = gpu.limits.max_texture_dimension_2d;
            if width > max || height > max {
                return Err(GpuError::TextureTooLarge { width, height, max }.into());
            }
            let expected = width as usize * height as usize * 4;
            if rgba.len() != expected {
                return Err(GpuError::BadLength {
                    expected,
                    got: rgba.len(),
                }
                .into());
            }
            let z = Ziel::neu(
                gpu,
                [width, height],
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                "lumen-vorschau",
            );
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &z.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            Ok(WgpuPrepared(Inhalt::Preview(z)))
        }
        PrepareJob::Proxy {
            generation,
            proxy,
            drag_edge,
            denoise_drag_edge,
            outputs,
        } => {
            // Ruling 3: Schaetzung im selben Auftrag vor dem Upload.
            let noise = estimate_noise(&proxy, NOISE_STRIDE);
            let source = SourceTexture::upload(gpu, &proxy)?;
            if outputs != ProxyOutputs::Editor {
                let out = match outputs {
                    ProxyOutputs::Slot(groesse) => Some(Ziel::ausgabe(
                        gpu,
                        groesse.unwrap_or([source.width, source.height]),
                        "lumen-out-slot",
                    )),
                    _ => None,
                };
                return Ok(WgpuPrepared(Inhalt::SlotProxy(
                    generation, noise, source, out,
                )));
            }
            let kante = proxy.width.max(proxy.height);
            let drag_source = if drag_edge > 0 && drag_edge < kante {
                Some(SourceTexture::upload(
                    gpu,
                    &box_downscale(&proxy, drag_edge),
                )?)
            } else {
                None
            };
            let denoise_drag_source =
                if denoise_drag_edge > 0 && denoise_drag_edge < drag_edge.min(kante) {
                    Some(SourceTexture::upload(
                        gpu,
                        &box_downscale(&proxy, denoise_drag_edge),
                    )?)
                } else {
                    None
                };
            let size = [source.width, source.height];
            let ausgabe = |s: &Option<SourceTexture>, label: &str| {
                s.as_ref()
                    .map(|d| Ziel::ausgabe(gpu, [d.width, d.height], label))
            };
            let drag = ausgabe(&drag_source, "lumen-out-drag");
            let denoise_drag = ausgabe(&denoise_drag_source, "lumen-out-denoise-drag");
            Ok(WgpuPrepared(Inhalt::Proxy(Box::new(ProxySatz {
                generation,
                noise,
                full: Ziel::ausgabe(gpu, size, "lumen-out-full"),
                before: Ziel::ausgabe(gpu, size, "lumen-out-before"),
                source,
                drag_source,
                denoise_drag_source,
                drag,
                denoise_drag,
            }))))
        }
        // Schaetzung auf dem vollen Decode, ohne GPU (Ruling 3).
        PrepareJob::Noise { generation, image } => Ok(WgpuPrepared(Inhalt::Noise(
            generation,
            estimate_noise(&image, NOISE_STRIDE),
        ))),
        PrepareJob::Tile {
            full,
            r,
            thresholds,
            ..
        } => {
            r.check().map_err(GpuError::BadRenderRef)?;
            if r.src_size != [full.width, full.height] {
                return Err(GpuError::BadRenderRef(format!(
                    "Quelle {:?} ist nicht {}x{}",
                    r.src_size, full.width, full.height
                ))
                .into());
            }
            // Fenster direkt aus `full` hochladen (Optimierungsrunde N7
            // Task 16: ohne Ausschnitt-Kopie, Upload in Streifen).
            let source = SourceTexture::upload_window(gpu, &full, r.window)?;
            // Kanten in voller Aufloesung mit der Schwelle der Bild-Messung
            // (Spec „1:1-Zoom“ beim Overlay).
            // Als Textur hier hochgeladen (Ruling 5), nicht im Overlay-Pass.
            let kanten = match thresholds {
                Some(t) => kachel_kanten(gpu, &full, r.window, &t, kanten_fehler)?,
                None => None,
            };
            Ok(WgpuPrepared(Inhalt::Tile(source, r, kanten)))
        }
        PrepareJob::Sharpness {
            full,
            noise,
            edges_long_edge,
        } => {
            // CPU-Messung, danach die Texturen (Review 7c: Upload hier auf
            // `lumen-loupe-sharp`, nicht auf dem UI-Thread).
            let start = std::time::Instant::now();
            let map = lumen_gpu::sharpness::measure(&full, &noise, edges_long_edge);
            let ms = start.elapsed().as_secs_f64() * 1_000.0;
            let tex = SharpnessTextures::upload(gpu, &map)?;
            Ok(WgpuPrepared(Inhalt::Sharpness(Arc::new(map), ms, tex)))
        }
    }
}

impl Renderer for WgpuRenderer {
    type Prepared = WgpuPrepared;

    fn preparer(&self) -> Preparer<WgpuPrepared> {
        let gpu = Arc::clone(&self.gpu);
        let kanten_fehler = Arc::clone(&self.tile_edges_fail);
        Arc::new(move |job| vorbereiten(&gpu, job, &kanten_fehler))
    }

    fn install(&mut self, p: WgpuPrepared) {
        match p.0 {
            Inhalt::Preview(z) => {
                self.haenge_um(ID_PREVIEW, &z.view);
                self.preview = Some(z);
            }
            Inhalt::Proxy(s) => {
                self.haenge_um(ID_FULL, &s.full.view);
                self.haenge_um(ID_BEFORE, &s.before.view);
                let drag = s.drag.as_ref().map_or(&self.platzhalter.view, |d| &d.view);
                self.haenge_um(ID_DRAG, drag);
                let denoise = s
                    .denoise_drag
                    .as_ref()
                    .map_or(&self.platzhalter.view, |d| &d.view);
                self.haenge_um(ID_DENOISE_DRAG, denoise);
                self.proxy = Some(s);
                self.timer_leeren();
            }
            // Die App tauscht kein Rauschmodell und keine Messung ein (sie
            // liest `noise()`/`sharpness()`), eine Kachel gehoert nur in den
            // Platz `Tile`, ein Platz-Proxy nur in einen Lupen-Platz.
            Inhalt::Noise(..)
            | Inhalt::Tile(..)
            | Inhalt::Sharpness(..)
            | Inhalt::SlotProxy(..) => {}
        }
    }

    fn clear(&mut self) {
        for id in [ID_FULL, ID_DRAG, ID_BEFORE, ID_PREVIEW, ID_DENOISE_DRAG] {
            self.haenge_um(id, &self.platzhalter.view);
        }
        self.proxy = None;
        self.preview = None;
        self.histogramm_nachlauf = None;
        self.histogramm_verwerfen = self.histogram.is_pending();
        self.readback_fehler = None;
        self.readback_verwerfen = self.readback.is_pending();
        self.stats_fehler = None;
        self.stats_verwerfen = self.stats_readback.is_pending();
        self.timer_leeren();
    }

    fn render(&mut self, t: Target, p: &DevelopParams) -> Result<(), RenderError> {
        if self.proxy.is_none() {
            return Err(RenderError::gpu("render ohne Proxy"));
        }
        self.ziele_anpassen(p)?;
        // Ein Cache-Fehlschlag legt im Render die Masken-Wirkungs-Textur
        // (Rgba16Float, Zielgroesse) an. Ihr OOM gehoert in denselben Pfad
        // wie das der Ziele (Banner statt unbehandeltem Fehler); die
        // Folgefehler des Encoders mit der ungueltigen Textur faengt der
        // Validation-Bereich. Danach wird der Cache geleert, damit der
        // Platz mit der ungueltigen Textur nie wieder getroffen wird.
        let oom = self
            .gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = self
            .gpu
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let ergebnis = self.render_ohne_bereich(t, p);
        let fehler_validation = pollster::block_on(validation.pop());
        let fehler_oom = pollster::block_on(oom.pop());
        if let Some(e) = fehler_oom {
            self.developer.invalidate_caches();
            return Err(GpuError::OutOfMemory(e.to_string()).into());
        }
        if let Some(e) = fehler_validation {
            // Ohne OOM wie bisher: unbehandelter Fehler (`lost()`).
            let mut s = self
                .unbehandelt
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if s.is_none() {
                *s = Some(e.to_string());
            }
        }
        ergebnis
    }

    fn texture(&self, t: Target) -> Option<(TextureId, [u32; 2])> {
        let p = self.proxy.as_ref()?;
        match t {
            Target::Full => Some((self.ids[ID_FULL], p.full.size)),
            Target::Drag => p.drag.as_ref().map(|d| (self.ids[ID_DRAG], d.size)),
            Target::DenoiseDrag => p
                .denoise_drag
                .as_ref()
                .map(|d| (self.ids[ID_DENOISE_DRAG], d.size)),
            Target::Before => Some((self.ids[ID_BEFORE], p.before.size)),
        }
    }

    fn preview_texture(&self) -> Option<(TextureId, [u32; 2])> {
        self.preview
            .as_ref()
            .map(|z| (self.ids[ID_PREVIEW], z.size))
    }

    fn source_size(&self) -> Option<[u32; 2]> {
        self.proxy
            .as_ref()
            .map(|p| [p.source.width, p.source.height])
    }

    fn request_histogram(&mut self, t: Target) {
        if self.histogram.is_pending() {
            self.histogramm_nachlauf = Some(t);
            return;
        }
        if let Some(tex) = lese_textur(self.proxy.as_deref(), t) {
            // Fehler hier (Geraet verloren) meldet `lost()`; das Histogramm
            // bleibt dann einfach stehen.
            let _ = self.histogram.request(&self.gpu, tex);
        }
    }

    fn take_histogram(&mut self) -> Option<HistogramBins> {
        let h = self.histogram.try_take();
        let veraltet = self.histogramm_verwerfen;
        if !self.histogram.is_pending() {
            self.histogramm_verwerfen = false;
            if let Some(t) = self.histogramm_nachlauf.take() {
                self.request_histogram(t);
            }
        }
        if veraltet {
            return None;
        }
        h.map(|h| h.to_bins(HISTOGRAM_BIN_COUNT))
    }

    fn histogram_pending(&self) -> bool {
        self.histogram.is_pending() || self.histogramm_nachlauf.is_some()
    }

    fn request_readback(&mut self, t: Target, r: ReadbackRequest) -> bool {
        self.alten_readback_abraeumen();
        if self.readback_fehler.is_some() || self.readback.is_pending() {
            return false;
        }
        let Some(tex) = lese_textur(self.proxy.as_deref(), t) else {
            self.readback_fehler = Some(RenderError::gpu("readback ohne Proxy"));
            return true;
        };
        let antwort = match r {
            ReadbackRequest::Whole => self.readback.request_whole(&self.gpu, tex),
            ReadbackRequest::Texel([x, y]) => self.readback.request_texel(&self.gpu, tex, x, y),
        };
        match antwort {
            Ok(angenommen) => angenommen,
            Err(e) => {
                self.readback_fehler = Some(e.into());
                true
            }
        }
    }

    fn take_readback(&mut self) -> Option<Result<ReadbackData, RenderError>> {
        if let Some(e) = self.readback_fehler.take() {
            return Some(Err(e));
        }
        self.alten_readback_abraeumen();
        if self.readback_verwerfen {
            return None;
        }
        self.readback
            .try_take()
            .map(|r| r.map_err(RenderError::from))
    }

    fn request_stats_readback(&mut self, t: Target) -> bool {
        self.alten_stats_abraeumen();
        if self.stats_fehler.is_some() || self.stats_readback.is_pending() {
            return false;
        }
        let Some(tex) = lese_textur(self.proxy.as_deref(), t) else {
            self.stats_fehler = Some(RenderError::gpu("readback ohne Proxy"));
            return true;
        };
        match self.stats_readback.request_whole(&self.gpu, tex) {
            Ok(angenommen) => angenommen,
            Err(e) => {
                self.stats_fehler = Some(e.into());
                true
            }
        }
    }

    fn take_stats_readback(&mut self) -> Option<Result<ReadbackData, RenderError>> {
        if let Some(e) = self.stats_fehler.take() {
            return Some(Err(e));
        }
        self.alten_stats_abraeumen();
        if self.stats_verwerfen {
            return None;
        }
        self.stats_readback
            .try_take()
            .map(|r| r.map_err(RenderError::from))
    }

    fn poll(&mut self) {
        let _ = self.gpu.device.poll(wgpu::PollType::Poll);
        for t in [&mut self.full_timer, &mut self.drag_timer]
            .into_iter()
            .flatten()
        {
            t.poll_results();
        }
    }

    fn reset_timings(&mut self) {
        self.timer_leeren();
    }

    fn timings(&self) -> FrameTimings {
        FrameTimings {
            timestamps: self.full_timer.is_some(),
            core_p95_ms: self.full_timer.as_ref().and_then(GpuTimer::core_p95),
            drag_p95_ms: self.drag_timer.as_ref().and_then(GpuTimer::core_p95),
        }
    }

    fn lost(&self) -> Option<String> {
        self.gpu.lost_reason().or_else(|| {
            self.unbehandelt
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        })
    }

    fn adapter(&self) -> AdapterSummary {
        self.gpu.adapter_summary()
    }

    fn request_thumb(&mut self, p: &DevelopParams, long_edge: u32) -> Result<(), RenderError> {
        let Some(satz) = self.proxy.as_deref() else {
            return Err(RenderError::gpu("Vorschaubild ohne Proxy"));
        };
        let tex = thumb_rendern(
            &self.gpu,
            &self.developer,
            &mut self.thumb_readback,
            &satz.source,
            p,
            long_edge,
        )?;
        self.thumb_tex = Some(tex);
        Ok(())
    }

    fn poll_thumb(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        self.thumb_tex.as_ref()?;
        match self.thumb_readback.try_take()? {
            Ok(d) => {
                self.thumb_tex = None;
                Some((d.width, d.height, d.rgba))
            }
            Err(e) => {
                eprintln!("lumen: Editor-Vorschaubild nicht lesbar: {e}");
                self.thumb_tex = None;
                None
            }
        }
    }

    fn install_slot(&mut self, s: RenderSlot, p: WgpuPrepared) {
        if s == RenderSlot::Editor {
            self.install(p);
            return;
        }
        let (source, full) = match p.0 {
            Inhalt::Proxy(satz) if s != RenderSlot::Tile => {
                let ProxySatz { source, full, .. } = *satz;
                (source, Some(full))
            }
            Inhalt::SlotProxy(_, _, source, out) if s != RenderSlot::Tile => (source, out),
            Inhalt::Tile(source, r, edges) if s == RenderSlot::Tile => {
                self.kachel_einsetzen(source, r, edges);
                return;
            }
            // Vorschau und Rauschmodell haben keinen Platz; Kachel und Proxy
            // nur ihren eigenen.
            _ => return,
        };
        // Vorhandene Ausgabe bleibt sichtbar, bis neu gerendert wird.
        if let Some(x) = self.slots.get_mut(&s)
            && x.out.is_some()
        {
            if let Some(alt) = x.source.replace(source) {
                self.developer.evict_source(alt.id);
            }
            return;
        }
        self.platz_neu(s, source, full);
    }

    fn render_slot(&mut self, s: RenderSlot, p: &DevelopParams) -> Result<(), RenderError> {
        match s {
            RenderSlot::Editor => self.render(Target::Full, p),
            // Die Kachel bringt ihren `RenderRef` mit `PrepareJob::Tile`.
            RenderSlot::Tile => self.kachel_rendern(p),
            RenderSlot::Loupe(_) => self.platz_rendern(s, p),
        }
    }

    fn slot_texture(&self, s: RenderSlot) -> Option<(TextureId, [u32; 2])> {
        if s == RenderSlot::Editor {
            return self.texture(Target::Full);
        }
        let satz = self.slots.get(&s)?;
        satz.out.as_ref().map(|z| (satz.id, z.size))
    }

    fn slot_filter(&self, s: RenderSlot) -> wgpu::FilterMode {
        self.slots.get(&s).map_or_else(|| s.filter(), |x| x.filter)
    }

    fn request_thumb_slot(&mut self, s: RenderSlot, p: &DevelopParams, long_edge: u32) -> bool {
        if s == RenderSlot::Editor {
            return self.request_thumb(p, long_edge).is_ok();
        }
        let Some(src) = self.slots.get(&s).and_then(|x| x.source.as_ref()) else {
            return false;
        };
        match thumb_rendern(
            &self.gpu,
            &self.developer,
            &mut self.thumb_readback,
            src,
            p,
            long_edge,
        ) {
            Ok(tex) => {
                self.thumb_tex = Some(tex);
                true
            }
            Err(e) => {
                eprintln!("lumen: Vorschaubild aus der Lupe: {e}");
                false
            }
        }
    }

    fn release_slot_source(&mut self, s: RenderSlot) {
        if s == RenderSlot::Editor {
            self.release_editor_gpu();
            return;
        }
        if let Some(src) = self.slots.get_mut(&s).and_then(|x| x.source.take()) {
            self.developer.evict_source(src.id);
        }
    }

    fn drop_slot(&mut self, s: RenderSlot) {
        if s == RenderSlot::Editor {
            self.clear();
            return;
        }
        self.release_slot_source(s);
        self.overlay_weg(s);
        if let Some(x) = self.slots.get_mut(&s) {
            x.out = None;
            x.tile = None;
            // Overlay-Bindungsgruppen des Platzes mit freigeben, sonst
            // halten sie Kanten/Heatmap im VRAM (Abschluss-Review R1 gpu-raw).
            if let Some(k) = x.tile_edges.take() {
                self.developer.release_overlay_tile(&k);
            }
            if let Some((_, t)) = x.sharp.take() {
                self.developer.release_overlay(&t);
            }
            let id = x.id;
            self.egui.write().update_egui_texture_from_wgpu_texture(
                &self.gpu.device,
                &self.platzhalter.view,
                s.filter(),
                id,
            );
        }
    }

    fn swap_slots(&mut self, a: RenderSlot, b: RenderSlot) {
        if a == b || !matches!((a, b), (RenderSlot::Loupe(_), RenderSlot::Loupe(_))) {
            return;
        }
        // Gleicher Filter (`Linear`) in beiden: die egui-IDs wandern mit.
        let x = self.slots.remove(&a);
        let y = self.slots.remove(&b);
        if let Some(y) = y {
            self.slots.insert(a, y);
        }
        if let Some(x) = x {
            self.slots.insert(b, x);
        }
    }

    fn release_editor_gpu(&mut self) {
        for id in [ID_FULL, ID_DRAG, ID_BEFORE, ID_DENOISE_DRAG] {
            self.haenge_um(id, &self.platzhalter.view);
        }
        if let Some(satz) = self.proxy.take() {
            for src in [
                Some(&satz.source),
                satz.drag_source.as_ref(),
                satz.denoise_drag_source.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                self.developer.evict_source(src.id);
            }
        }
        // Masken-Wirkung und Entrauschen-Pool gehoeren der Editor-Groesse.
        self.developer.invalidate_caches();
        self.histogramm_nachlauf = None;
        self.histogramm_verwerfen = self.histogram.is_pending();
        self.readback_verwerfen = self.readback.is_pending();
        self.stats_fehler = None;
        self.stats_verwerfen = self.stats_readback.is_pending();
        self.timer_leeren();
    }

    fn install_sharpness(&mut self, s: RenderSlot, p: WgpuPrepared) {
        if s == RenderSlot::Editor {
            return;
        }
        if let Inhalt::Sharpness(map, _, tex) = p.0 {
            self.satz_mut(s).sharp = Some((map, tex));
        }
    }

    fn render_overlay_slot(
        &mut self,
        s: RenderSlot,
        map: &Arc<SharpnessMap>,
        p: &DevelopParams,
        mode: OverlayMode,
    ) -> Result<(), RenderError> {
        if s == RenderSlot::Editor {
            return Err(RenderError::gpu("Overlay im Editor"));
        }
        self.overlay_rendern(s, map, p, mode)
    }

    fn overlay_texture(&self, s: RenderSlot) -> Option<(TextureId, [u32; 2])> {
        let x = self.slots.get(&s)?;
        Some((x.overlay_id?, x.overlay.as_ref()?.size))
    }

    fn drop_overlay_slot(&mut self, s: RenderSlot) {
        self.overlay_weg(s);
    }

    fn drain_frame_ms(&mut self) -> Vec<f64> {
        let mut v = Vec::new();
        for t in [&mut self.full_timer, &mut self.drag_timer]
            .into_iter()
            .flatten()
        {
            v.extend(t.drain_recorded());
        }
        v
    }
}

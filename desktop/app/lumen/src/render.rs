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
//! `FakeRenderer` (Modul `fake`) zeichnet fuer kittest-Tests nur auf.

pub mod fake;

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use egui::TextureId;
use egui::mutex::RwLock;
use lumen_core::histogram::{HISTOGRAM_BIN_COUNT, HistogramBins};
use lumen_gpu::{
    AdapterSummary, DevelopParams, Developer, Gpu, GpuError, GpuTimer, HistogramPass, ReadbackData,
    ReadbackPass, SourceTexture, output_size,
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
}

/// Art eines aufbereiteten Bildes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreparedKind {
    /// Eingebettete Vorschau (RGBA8, schon sRGB).
    Preview,
    /// Proxy samt Drag-Proxy und Ausgabezielen.
    Proxy,
}

/// Aufbereitetes Bild, das `Renderer::install` eintauscht.
pub trait PreparedValue {
    fn kind(&self) -> PreparedKind;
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
    Proxy {
        generation: u64,
        proxy: Rgb16Image,
        drag_edge: u32,
    },
}

impl PrepareJob {
    /// Bildgeneration, fuer die der Auftrag gestellt wurde.
    pub fn generation(&self) -> u64 {
        match self {
            PrepareJob::Preview { generation, .. } | PrepareJob::Proxy { generation, .. } => {
                *generation
            }
        }
    }

    pub fn kind(&self) -> PreparedKind {
        match self {
            PrepareJob::Preview { .. } => PreparedKind::Preview,
            PrepareJob::Proxy { .. } => PreparedKind::Proxy,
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
    /// Drag-Fenster; `Before` rendert immer mit Bypass.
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

/// Proxy mit Drag-Proxy und den drei Ausgabezielen.
struct ProxySatz {
    source: SourceTexture,
    drag_source: Option<SourceTexture>,
    full: Ziel,
    drag: Option<Ziel>,
    before: Ziel,
}

enum Inhalt {
    Preview(Ziel),
    Proxy(Box<ProxySatz>),
}

/// Ergebnis von `WgpuRenderer::preparer`.
pub struct WgpuPrepared(Inhalt);

impl PreparedValue for WgpuPrepared {
    fn kind(&self) -> PreparedKind {
        match self.0 {
            Inhalt::Preview(_) => PreparedKind::Preview,
            Inhalt::Proxy(_) => PreparedKind::Proxy,
        }
    }
}

/// Indizes in `WgpuRenderer::ids`.
const ID_FULL: usize = 0;
const ID_DRAG: usize = 1;
const ID_BEFORE: usize = 2;
const ID_PREVIEW: usize = 3;

/// Renderer auf dem wgpu-Geraet von eframe (oder headless in Tests).
pub struct WgpuRenderer {
    gpu: Arc<Gpu>,
    egui: Arc<RwLock<egui_wgpu::Renderer>>,
    developer: Developer,
    histogram: HistogramPass,
    readback: ReadbackPass,
    full_timer: Option<GpuTimer>,
    drag_timer: Option<GpuTimer>,
    /// Full, Drag, Before, Vorschau: einmal registriert, danach umgehaengt.
    ids: [TextureId; 4],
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
}

impl WgpuRenderer {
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
        let drag = satz
            .drag_source
            .as_ref()
            .map(|d| output_size(d.width, d.height, p));
        let full_neu = satz.full.size != voll;
        let before_neu = satz.before.size != voll;
        let drag_neu = match (&satz.drag, drag) {
            (Some(z), Some(s)) => (z.size != s).then_some(s),
            _ => None,
        };
        if !full_neu && !before_neu && drag_neu.is_none() {
            return Ok(());
        }
        let gpu = &self.gpu;
        let bereich = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let full = full_neu.then(|| Ziel::ausgabe(gpu, voll, "lumen-out-full"));
        let before = before_neu.then(|| Ziel::ausgabe(gpu, voll, "lumen-out-before"));
        let drag = drag_neu.map(|s| Ziel::ausgabe(gpu, s, "lumen-out-drag"));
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
        }
        if let Some(satz) = self.proxy.as_deref() {
            self.haenge_um(ID_FULL, &satz.full.view);
            self.haenge_um(ID_BEFORE, &satz.before.view);
            if let Some(d) = &satz.drag {
                self.haenge_um(ID_DRAG, &d.view);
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
        match t {
            Target::Full => timed(&satz.source, &satz.full, self.full_timer.as_mut())?,
            Target::Drag => match (&satz.drag_source, &satz.drag) {
                (Some(src), Some(ziel)) => timed(src, ziel, self.drag_timer.as_mut())?,
                _ => timed(&satz.source, &satz.full, self.drag_timer.as_mut())?,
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

/// Textur, die Histogramm und Readback fuer `t` lesen (Drag ohne eigene
/// Textur = `out_full`, wie beim Rendern).
fn lese_textur(proxy: Option<&ProxySatz>, t: Target) -> Option<&wgpu::Texture> {
    let p = proxy?;
    Some(match t {
        Target::Full => &p.full.texture,
        Target::Drag => &p.drag.as_ref().unwrap_or(&p.full).texture,
        Target::Before => &p.before.texture,
    })
}

/// Laedt einen Auftrag hoch; Puffer und Texturen in Fehlerbereichen
/// (OutOfMemory, Validation, Spec „Fehlerbehandlung“). Die Bereiche gelten
/// je Thread, hier also fuer `lumen-prepare`.
fn vorbereiten(gpu: &Gpu, job: PrepareJob) -> Result<WgpuPrepared, RenderError> {
    let oom = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let ergebnis = vorbereiten_ohne_bereich(gpu, job);
    let fehler_validation = pollster::block_on(validation.pop());
    let fehler_oom = pollster::block_on(oom.pop());
    let ergebnis = ergebnis?;
    if let Some(e) = fehler_oom.or(fehler_validation) {
        return Err(match gpu.lost_reason() {
            Some(grund) => GpuError::DeviceLost(grund).into(),
            None => RenderError::gpu(e),
        });
    }
    Ok(ergebnis)
}

fn vorbereiten_ohne_bereich(gpu: &Gpu, job: PrepareJob) -> Result<WgpuPrepared, RenderError> {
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
            proxy, drag_edge, ..
        } => {
            let source = SourceTexture::upload(gpu, &proxy)?;
            let kante = proxy.width.max(proxy.height);
            let drag_source = if drag_edge > 0 && drag_edge < kante {
                Some(SourceTexture::upload(
                    gpu,
                    &box_downscale(&proxy, drag_edge),
                )?)
            } else {
                None
            };
            let size = [source.width, source.height];
            let drag = drag_source
                .as_ref()
                .map(|d| Ziel::ausgabe(gpu, [d.width, d.height], "lumen-out-drag"));
            Ok(WgpuPrepared(Inhalt::Proxy(Box::new(ProxySatz {
                full: Ziel::ausgabe(gpu, size, "lumen-out-full"),
                before: Ziel::ausgabe(gpu, size, "lumen-out-before"),
                source,
                drag_source,
                drag,
            }))))
        }
    }
}

impl Renderer for WgpuRenderer {
    type Prepared = WgpuPrepared;

    fn preparer(&self) -> Preparer<WgpuPrepared> {
        let gpu = Arc::clone(&self.gpu);
        Arc::new(move |job| vorbereiten(&gpu, job))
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
                self.proxy = Some(s);
                self.timer_leeren();
            }
        }
    }

    fn clear(&mut self) {
        for id in [ID_FULL, ID_DRAG, ID_BEFORE, ID_PREVIEW] {
            self.haenge_um(id, &self.platzhalter.view);
        }
        self.proxy = None;
        self.preview = None;
        self.histogramm_nachlauf = None;
        self.histogramm_verwerfen = self.histogram.is_pending();
        self.readback_fehler = None;
        self.readback_verwerfen = self.readback.is_pending();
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
}

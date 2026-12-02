//! Render-Pipeline fuer `develop.wgsl`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use lumen_core::adjustments::Adjustments;
use lumen_core::tone_curve::{TONE_CURVE_LUT_SIZE, compute_tone_curve_lut};
use wgpu::util::DeviceExt;

use crate::device::{Gpu, SourceTexture};
use crate::error::GpuError;
use crate::masks::{Masks, pack_masks};
use crate::params::{DevelopParams, Geo, HslLut, Uniforms, output_size};
use crate::shader::develop_wgsl;
use crate::timer::GpuTimer;
use crate::variant::Variant;

const READBACK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Hoechstens so lange wartet `render_to_rgba8` auf die GPU und danach auf
/// den Abbild-Callback (Spec N4 „`render_to_rgba8`“, Entscheidung 18).
pub const READBACK_TIMEOUT: Duration = Duration::from_secs(10);

/// Name des Threads, der die uebrigen Varianten baut.
const PIPELINE_THREAD: &str = "lumen-pipelines";

/// Develop-Pipelines je Variante, Index `Variant::index()`.
type Slots = [Option<wgpu::RenderPipeline>; Variant::COUNT];

/// Ergebnis von `poll(Wait)` und Abbild-Kanal -> Readback-Ergebnis.
///
/// `PollError::Timeout` und ein Kanal, der nach `timeout` nichts geliefert
/// hat, werden `GpuError::ReadbackTimeout`; sonst `Readback` mit Text. Nur
/// fuer `render_to_rgba8` und dessen Test (`readback_timeout_ist_fehler`).
#[doc(hidden)]
pub fn __warte_auf_abbildung<E: std::fmt::Display>(
    poll: Result<wgpu::PollStatus, wgpu::PollError>,
    rx: &mpsc::Receiver<Result<(), E>>,
    timeout: Duration,
) -> Result<(), GpuError> {
    match poll {
        Ok(_) => {}
        Err(wgpu::PollError::Timeout) => return Err(GpuError::ReadbackTimeout),
        Err(e) => return Err(GpuError::Readback(format!("Warten auf die GPU: {e}"))),
    }
    match rx.recv_timeout(timeout) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(GpuError::Readback(format!("Puffer nicht abbildbar: {e}"))),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(GpuError::ReadbackTimeout),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(GpuError::Readback("Puffer wurde nicht abgebildet".into()))
        }
    }
}

/// Gesperrt lesen; ein Panik-Abbruch hinterlaesst hier nur Kopien/Zaehler.
fn sperre<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Nur Tests: haelt den Thread `lumen-pipelines` an, bis `release` (oder
/// das Ende dieses Werts) ihn freigibt (`Developer::__new_paused`).
#[doc(hidden)]
pub struct PipelineGate(Arc<(Mutex<bool>, Condvar)>);

impl PipelineGate {
    fn new() -> PipelineGate {
        PipelineGate(Arc::new((Mutex::new(false), Condvar::new())))
    }

    /// Gibt den Thread frei (mehrfach aufrufbar).
    pub fn release(&self) {
        *sperre(&self.0.0) = true;
        self.0.1.notify_all();
    }
}

impl Drop for PipelineGate {
    /// Ein vergessenes `release` darf den Thread nicht ewig blockieren.
    fn drop(&mut self) {
        self.release();
    }
}

/// Wartet im Thread `lumen-pipelines` auf die Freigabe.
fn warte_auf_freigabe(gate: &(Mutex<bool>, Condvar)) {
    let mut frei = sperre(&gate.0);
    while !*frei {
        frei = gate.1.wait(frei).unwrap_or_else(PoisonError::into_inner);
    }
}

/// Eine Develop-Pipeline aus `module` mit den Override-Konstanten
/// `constants` (nur Fragment-Stufe; der Vertex-Shader liest keine).
fn develop_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    label: &str,
    constants: &[(&str, f64)],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants,
                ..Default::default()
            },
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Pipeline einer Variante (Override-Konstanten `Variant::overrides` plus
/// `extra`). Override-Konstanten sind seit N4 Produktion.
fn varianten_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    v: Variant,
    extra: &[(&str, f64)],
) -> wgpu::RenderPipeline {
    let mut c = v.overrides();
    c.extend_from_slice(extra);
    develop_pipeline(device, layout, module, format, v.label(), &c)
}

/// Alles, was der Thread `lumen-pipelines` braucht (wgpu-Objekte sind
/// `Clone + Send + Sync`).
struct Hintergrund {
    device: wgpu::Device,
    layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    slots: Arc<Mutex<Slots>>,
    notes: Arc<Mutex<Vec<String>>>,
    gate: Option<Arc<(Mutex<bool>, Condvar)>>,
    /// Fehlerinjektion (`__new_failing`): diese Variante scheitert.
    fail: Option<Variant>,
}

impl Hintergrund {
    /// Baut alle Varianten ausser Uber nacheinander. Ein Fehler (wgpu-
    /// Validierung, Treiber) laesst den Platz leer; dann rendert Uber.
    fn run(self) {
        if let Some(g) = &self.gate {
            warte_auf_freigabe(g);
        }
        for v in Variant::ALL {
            if v == Variant::UBER {
                continue;
            }
            match self.baue(v) {
                Ok(p) => sperre(&self.slots)[v.index()] = Some(p),
                Err(e) => notiere(&self.notes, v, &e),
            }
        }
    }

    fn baue(&self, v: Variant) -> Result<wgpu::RenderPipeline, String> {
        if self.fail == Some(v) {
            return Err("Fehlerinjektion (Test)".into());
        }
        // Fehler-Scopes gelten je Thread: Validierung innen, Treiber aussen.
        let intern = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validierung = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let p = varianten_pipeline(
            &self.device,
            &self.layout,
            &self.module,
            self.format,
            v,
            &[],
        );
        let fehler_v = pollster::block_on(validierung.pop());
        let fehler_i = pollster::block_on(intern.pop());
        match fehler_v.or(fehler_i) {
            None => Ok(p),
            Some(e) => Err(e.to_string()),
        }
    }
}

/// Baufehler auf stderr und in `pipeline_notes` (fuer `LUMEN_DIAG`).
fn notiere(notes: &Mutex<Vec<String>>, v: Variant, grund: &str) {
    let text = format!(
        "Pipeline {} nicht gebaut, Uber-Variante bleibt: {grund}",
        v.label()
    );
    eprintln!("lumen-gpu: {text}");
    sperre(notes).push(text);
}

/// Was beim Hochladen von `Geo`/`Masks` zuletzt geschrieben wurde.
#[derive(Default)]
struct UploadState {
    geo: Option<Geo>,
    masks: Option<Masks>,
    geo_uploads: u64,
    mask_uploads: u64,
}

/// Identitaets-LUT (Eintrag i = i), wie die WebGL-Textur beim Anlegen.
fn identity_lut() -> [u8; TONE_CURVE_LUT_SIZE] {
    std::array::from_fn(|i| i as u8)
}

/// Breite der Tonkurven-Textur: 257 Texel fuer `floor(x) + 1` in 0..=256.
const CURVE_TEXELS: usize = TONE_CURVE_LUT_SIZE + 1;

/// Tonkurven-LUT als 257x1 `Rg8Unorm` (Task 9, F10-Muster): Texel k haelt
/// `(lut[clamp(k-1)], lut[clamp(k)])`. Stufe 7c liest so mit einem
/// `textureLoad` an `floor(x) + 1` beide Nachbarn, die die GLES-Formel
/// (LINEAR + CLAMP_TO_EDGE) mischt; ein zweiter Load kostete auf der UHD 630
/// 0,24 ms je Proxy-Frame. Gleiche Werte wie zwei Loads aus der R8-LUT.
fn packed_curve_lut(lut: &[u8; TONE_CURVE_LUT_SIZE]) -> [u8; CURVE_TEXELS * 2] {
    let last = TONE_CURVE_LUT_SIZE - 1;
    std::array::from_fn(|i| {
        let k = i / 2;
        if i % 2 == 0 {
            lut[k.saturating_sub(1)]
        } else {
            lut[k.min(last)]
        }
    })
}

/// Groesse der gepackten Tonkurven-Textur.
fn curve_extent() -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: CURVE_TEXELS as u32,
        height: 1,
        depth_or_array_layers: 1,
    }
}

/// Zuletzt hochgeladene Tonkurven-LUT und Zahl der Uploads seit `new`.
struct LutState {
    last: [u8; TONE_CURVE_LUT_SIZE],
    uploads: u64,
}

/// Entwickelt eine Quelltextur mit `DevelopParams` in ein Ziel.
///
/// Der Shader schreibt sRGB-kodierte Werte (wie WebGL in den RGBA8-
/// Drawingbuffer). Ziel-Formate mit `*Srgb` wuerden ein zweites Mal kodieren.
///
/// Pipelines je `Variant` (N4, Spec „Pipeline-Varianten“): `new` baut nur
/// `Variant::UBER` im Ausgabeformat synchron; die uebrigen
/// `Variant::COUNT - 1` baut der Thread `lumen-pipelines`. Jeder Render
/// nimmt die spezifischste **fertige** Variante (`Variant::for_params`),
/// sonst Uber. `render_to_rgba8` mit abweichendem Ausgabeformat baut beim
/// ersten Aufruf nur Uber im Readback-Format dazu.
pub struct Developer {
    /// Develop-Pipelines im Ausgabeformat, Index `Variant::index()`.
    /// `None` = (noch) nicht gebaut; dann rendert die Uber-Variante.
    pipelines: Arc<Mutex<Slots>>,
    /// Thread `lumen-pipelines`, bis `wait_variants` ihn abholt.
    builder: Mutex<Option<JoinHandle<()>>>,
    /// Baufehler des Threads (`pipeline_notes`).
    notes: Arc<Mutex<Vec<String>>>,
    /// Uber-Variante fuer `render_to_rgba8`, falls `out_format` abweicht;
    /// beim ersten Bedarf gebaut.
    readback_pipeline: OnceLock<wgpu::RenderPipeline>,
    out_format: wgpu::TextureFormat,
    module: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    /// Bindungsnummern des Layouts (`__layout_bindings`).
    layout_bindings: Vec<u32>,
    /// Nur Tests/Statistik: immer genau diese Variante (`__with_variant`,
    /// `__with_overrides`, `__from_wgsl`).
    forced: Option<Variant>,
    /// Index der Variante des letzten Renders (`__last_variant`).
    last_variant: AtomicUsize,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    /// Geometrie (`Geo`, Binding 5, Vertex + Fragment).
    geo: wgpu::Buffer,
    /// Lokale Masken (`Masks`, Binding 6).
    masks: wgpu::Buffer,
    /// Zuletzt hochgeladene `Geo`/`Masks`; geschrieben wird nur bei
    /// geaenderten Bytes (Entscheidung des Spec-Autors 6).
    upload_state: Mutex<UploadState>,
    /// Raster-Naht (Binding 7): 1x1x1 `R8Unorm`, Wert 0, als `D2Array`-
    /// Sicht. Nicht gelesen; spaeter die Rastermasken-Layer.
    _raster: wgpu::Texture,
    raster_view: wgpu::TextureView,
    /// HSL-Mischer-Tabelle (`HslLut`, Binding 3).
    hsl_lut: wgpu::Buffer,
    /// Tonkurven-LUT gepackt als 257x1 `Rg8Unorm` (`packed_curve_lut`,
    /// Binding 4). Kein Sampler: der Shader liest per `textureLoad` beide
    /// Nachbarn und interpoliert selbst (LINEAR, CLAMP_TO_EDGE).
    curve_lut: wgpu::Texture,
    curve_view: wgpu::TextureView,
    /// Inhalt von `curve_lut`; hochgeladen wird nur bei Aenderung (wie
    /// `webgl.ts:uploadToneCurveLut`). Mutex, damit `render*` `&self` bleibt.
    curve_state: Mutex<LutState>,
}

/// Was `build` an Pipelines anlegt.
enum Bau<'a> {
    /// Uber sofort, die uebrigen Varianten im Thread `lumen-pipelines`
    /// (`new`); `gate` haelt den Thread an, `fail` laesst eine scheitern.
    Alle {
        gate: Option<Arc<(Mutex<bool>, Condvar)>>,
        fail: Option<Variant>,
    },
    /// Genau eine Pipeline im Readback-Format, immer benutzt; `extra` sind
    /// zusaetzliche Override-Konstanten (z. B. `HSL_STAGE`).
    Eine {
        variante: Variant,
        extra: &'a [(&'a str, f64)],
    },
    /// Genau eine Pipeline aus fremdem WGSL ohne Override-Konstanten
    /// (`__from_wgsl`), im Platz der Uber-Variante.
    Quelle(&'a str),
}

impl Developer {
    pub fn new(gpu: &Gpu, out_format: wgpu::TextureFormat) -> Developer {
        Self::build(
            gpu,
            out_format,
            Bau::Alle {
                gate: None,
                fail: None,
            },
        )
    }

    /// Nur Tests/Bench: wartet, bis der Thread `lumen-pipelines` fertig ist
    /// (alle Varianten gebaut oder gescheitert). Danach waehlt jeder Render
    /// die spezifische Variante, wie die App im eingeschwungenen Zustand.
    pub fn wait_variants(&self) {
        let handle = sperre(&self.builder).take();
        if let Some(h) = handle
            && h.join().is_err()
        {
            sperre(&self.notes).push(format!("Thread {PIPELINE_THREAD} abgebrochen"));
        }
    }

    /// Baufehler der Varianten seit `new` (Text je Variante, auch auf
    /// stderr); leer = alles gebaut. Fuer `LUMEN_DIAG`.
    pub fn pipeline_notes(&self) -> Vec<String> {
        sperre(&self.notes).clone()
    }

    /// Nur Tests: wie `new` im Ausgabeformat `Rgba8Unorm`, aber der Thread
    /// `lumen-pipelines` wartet auf `PipelineGate::release`.
    #[doc(hidden)]
    pub fn __new_paused(gpu: &Gpu) -> (Developer, PipelineGate) {
        let gate = PipelineGate::new();
        let dev = Self::build(
            gpu,
            READBACK_FORMAT,
            Bau::Alle {
                gate: Some(Arc::clone(&gate.0)),
                fail: None,
            },
        );
        (dev, gate)
    }

    /// Nur Tests (Fehlerinjektion): wie `new` im Ausgabeformat
    /// `Rgba8Unorm`, aber der Bau von `fail` scheitert. Uber wird synchron
    /// gebaut und kann nicht scheitern.
    #[doc(hidden)]
    pub fn __new_failing(gpu: &Gpu, fail: Variant) -> Developer {
        assert_ne!(fail, Variant::UBER, "Uber wird synchron gebaut");
        Self::build(
            gpu,
            READBACK_FORMAT,
            Bau::Alle {
                gate: None,
                fail: Some(fail),
            },
        )
    }

    /// Nur Tests: Zahl der gebauten Develop-Pipelines (Varianten im
    /// Ausgabeformat plus ggf. die Readback-Uber).
    #[doc(hidden)]
    pub fn __pipeline_count(&self) -> usize {
        let varianten = sperre(&self.pipelines).iter().flatten().count();
        varianten + usize::from(self.readback_pipeline.get().is_some())
    }

    /// Nur Tests: Bindungsnummern des Bind-Group-Layouts.
    #[doc(hidden)]
    pub fn __layout_bindings(&self) -> Vec<u32> {
        self.layout_bindings.clone()
    }

    /// Nur Tests: wie oft `Geo` und `Masks` seit `new` hochgeladen wurden.
    #[doc(hidden)]
    pub fn __uniform_uploads(&self) -> (u64, u64) {
        let st = sperre(&self.upload_state);
        (st.geo_uploads, st.mask_uploads)
    }

    /// Nur fuer Tests: Uber-Variante mit zusaetzlich gesetzten WGSL-
    /// `override`-Konstanten (z. B. `("HSL_STAGE", 0.0)` schaltet Stufe
    /// 7/7b ab). Ausgabeformat `Rgba8Unorm`. Die Produktion setzt nur die
    /// Varianten-Schalter (`Variant::overrides`), nie `HSL_STAGE`.
    #[doc(hidden)]
    pub fn __with_overrides(gpu: &Gpu, constants: &[(&str, f64)]) -> Developer {
        Self::build(
            gpu,
            READBACK_FORMAT,
            Bau::Eine {
                variante: Variant::UBER,
                extra: constants,
            },
        )
    }

    /// Nur fuer Tests: baut genau die Variante `v` (Ausgabeformat
    /// `Rgba8Unorm`) und rendert immer mit ihr, auch wenn die Parameter
    /// eine andere verlangen.
    #[doc(hidden)]
    pub fn __with_variant(gpu: &Gpu, v: Variant) -> Developer {
        Self::build(
            gpu,
            READBACK_FORMAT,
            Bau::Eine {
                variante: v,
                extra: &[],
            },
        )
    }

    /// Nur fuer `tests/shader_stats.rs`: eine Pipeline aus `wgsl` (statt
    /// `develop_wgsl()`) ohne Override-Konstanten, Ausgabeformat
    /// `Rgba8Unorm`. `__last_variant` meldet dann `Variant::UBER`.
    #[doc(hidden)]
    pub fn __from_wgsl(gpu: &Gpu, wgsl: &str) -> Developer {
        Self::build(gpu, READBACK_FORMAT, Bau::Quelle(wgsl))
    }

    /// Nur fuer Tests und Messung: Variante des letzten `render*`.
    #[doc(hidden)]
    pub fn __last_variant(&self) -> Variant {
        Variant::ALL[self.last_variant.load(Ordering::Relaxed)]
    }

    fn build(gpu: &Gpu, out_format: wgpu::TextureFormat, bau: Bau<'_>) -> Developer {
        let device = &gpu.device;
        let quelle = match bau {
            Bau::Quelle(wgsl) => wgsl.to_owned(),
            _ => develop_wgsl(),
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("develop.wgsl"),
            source: wgpu::ShaderSource::Wgsl(quelle.into()),
        });
        let entries = [
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Uniforms>() as u64),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<HslLut>() as u64),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            // Geo: der Vertex-Shader liest die UV-Matrix, der Fragment-
            // Shader Linse und Flags.
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Geo>() as u64),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Masks>() as u64),
                },
                count: None,
            },
            // Raster-Naht (N4): Platzhalter, nicht gelesen.
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
        ];
        let layout_bindings = entries.iter().map(|e| e.binding).collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("develop-bgl"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("develop-pl"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let slots: Arc<Mutex<Slots>> = Arc::default();
        let notes: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut builder = None;
        let mut forced = None;
        match bau {
            Bau::Alle { gate, fail } => {
                // Uber sofort: korrekt fuer jede Eingabe.
                sperre(&slots)[Variant::UBER.index()] = Some(varianten_pipeline(
                    device,
                    &pipeline_layout,
                    &module,
                    out_format,
                    Variant::UBER,
                    &[],
                ));
                let hintergrund = Hintergrund {
                    device: device.clone(),
                    layout: pipeline_layout.clone(),
                    module: module.clone(),
                    format: out_format,
                    slots: Arc::clone(&slots),
                    notes: Arc::clone(&notes),
                    gate,
                    fail,
                };
                match std::thread::Builder::new()
                    .name(PIPELINE_THREAD.into())
                    .spawn(move || hintergrund.run())
                {
                    Ok(h) => builder = Some(h),
                    Err(e) => {
                        let text = format!("Thread {PIPELINE_THREAD} nicht gestartet: {e}");
                        eprintln!("lumen-gpu: {text}");
                        sperre(&notes).push(text);
                    }
                }
            }
            Bau::Eine { variante, extra } => {
                sperre(&slots)[variante.index()] = Some(varianten_pipeline(
                    device,
                    &pipeline_layout,
                    &module,
                    out_format,
                    variante,
                    extra,
                ));
                forced = Some(variante);
            }
            Bau::Quelle(_) => {
                sperre(&slots)[Variant::UBER.index()] = Some(develop_pipeline(
                    device,
                    &pipeline_layout,
                    &module,
                    out_format,
                    "develop-wgsl",
                    &[],
                ));
                forced = Some(Variant::UBER);
            }
        }
        // Wie WebGL: CLAMP_TO_EDGE, LINEAR fuer Min- und Mag-Filter, keine Mipmaps.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("develop-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("develop-uniforms"),
            contents: bytemuck::bytes_of(&Uniforms::new(
                &DevelopParams::from_adjustments(&Adjustments::new_image()),
                [1, 1],
            )),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let geo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("develop-geo"),
            size: std::mem::size_of::<Geo>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let masks = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("develop-masks"),
            size: std::mem::size_of::<Masks>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let hsl_lut = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("develop-hsl-lut"),
            size: std::mem::size_of::<HslLut>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Wie die WebGL-LUT beim Anlegen Identitaet, aber gepackt (RG8).
        let curve_lut = device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("develop-curve-lut"),
                size: curve_extent(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rg8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &packed_curve_lut(&identity_lut()),
        );
        let curve_view = curve_lut.create_view(&wgpu::TextureViewDescriptor::default());
        // Raster-Naht: 1x1x1 R8Unorm mit 0. Die Standardsicht einer
        // 1-Layer-Textur waere D2 und passte nicht zu texture_2d_array.
        let raster = device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("develop-mask-raster"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[0],
        );
        let raster_view = raster.create_view(&wgpu::TextureViewDescriptor {
            label: Some("develop-mask-raster"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Developer {
            pipelines: slots,
            builder: Mutex::new(builder),
            notes,
            readback_pipeline: OnceLock::new(),
            out_format,
            module,
            pipeline_layout,
            layout_bindings,
            upload_state: Mutex::new(UploadState::default()),
            _raster: raster,
            raster_view,
            forced,
            last_variant: AtomicUsize::new(Variant::UBER.index()),
            layout,
            sampler,
            uniforms,
            geo,
            masks,
            hsl_lut,
            curve_lut,
            curve_view,
            curve_state: Mutex::new(LutState {
                last: identity_lut(),
                uploads: 0,
            }),
        }
    }

    /// Nur fuer Tests: wie oft die Tonkurven-LUT seit `new` hochgeladen wurde.
    #[doc(hidden)]
    pub fn __lut_uploads(&self) -> u64 {
        self.lut_state().uploads
    }

    fn lut_state(&self) -> std::sync::MutexGuard<'_, LutState> {
        // Ein Panik-Abbruch waehrend eines Uploads hinterlaesst einen
        // gueltigen Zustand (nur Kopie + Zaehler), daher Vergiftung ignorieren.
        self.curve_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Laedt die LUT fuer `a` hoch, wenn sie sich von der letzten
    /// unterscheidet. Ohne Kurve gilt die Identitaet.
    fn upload_curve_lut(&self, gpu: &Gpu, a: &Adjustments) {
        let lut = match &a.tone_curve {
            Some(k) => compute_tone_curve_lut(k),
            None => identity_lut(),
        };
        let mut state = self.lut_state();
        if state.last == lut {
            return;
        }
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.curve_lut,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &packed_curve_lut(&lut),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((CURVE_TEXELS * 2) as u32),
                rows_per_image: Some(1),
            },
            curve_extent(),
        );
        state.last = lut;
        state.uploads += 1;
    }

    /// Rendert in `target` (Format = `out_format` aus `new`), Groesse `size`.
    ///
    /// Wartet nicht auf die GPU. Ein Verlust des Geraets waehrend dieses
    /// Aufrufs faellt erst beim naechsten `render*`/`upload` auf.
    pub fn render(
        &self,
        gpu: &Gpu,
        src: &SourceTexture,
        p: &DevelopParams,
        target: &wgpu::TextureView,
        size: [u32; 2],
    ) -> Result<(), GpuError> {
        gpu.check_lost()?;
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("develop"),
            });
        self.encode(gpu, None, &mut encoder, src, p, target, size, None);
        gpu.queue.submit([encoder.finish()]);
        Ok(())
    }

    /// Wie `render`, misst aber Anfang und Ende des Develop-Passes mit
    /// Zeitstempeln im naechsten freien Platz von `timer`. Sind alle Plaetze
    /// unterwegs, wird ungemessen gerendert; es wird nie gewartet. Das
    /// Ergebnis holt `GpuTimer::poll_results` nach einem `device.poll` ab.
    pub fn render_timed(
        &self,
        gpu: &Gpu,
        src: &SourceTexture,
        p: &DevelopParams,
        target: &wgpu::TextureView,
        size: [u32; 2],
        timer: &mut GpuTimer,
    ) -> Result<(), GpuError> {
        gpu.check_lost()?;
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("develop-timed"),
            });
        let platz = timer.freier_platz();
        let writes = platz.map(|i| timer.timestamp_writes(i));
        self.encode(gpu, None, &mut encoder, src, p, target, size, writes);
        if let Some(i) = platz {
            timer.resolve(i, &mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
        if let Some(i) = platz {
            timer.submitted(i);
        }
        Ok(())
    }

    /// Rendert in `output_size(src, p)` (Crop-Groesse) und liest RGBA8
    /// zurueck (Zeilen von oben). Weicht das Ausgabeformat von `Rgba8Unorm`
    /// ab, rendert die Uber-Variante im Readback-Format (beim ersten Aufruf
    /// gebaut), sonst die spezifischste fertige Variante.
    ///
    /// Wartet hoechstens `READBACK_TIMEOUT` auf die GPU und danach auf den
    /// Abbild-Callback (`ReadbackTimeout`). Andere Fehler beim Abbilden oder
    /// Warten werden `Readback`; ist das Geraet inzwischen verloren, gewinnt
    /// `DeviceLost`.
    pub fn render_to_rgba8(
        &self,
        gpu: &Gpu,
        src: &SourceTexture,
        p: &DevelopParams,
    ) -> Result<Vec<u8>, GpuError> {
        gpu.check_lost()?;
        let [w, h] = output_size(src.width, src.height, p);
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("develop-readback-target"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: READBACK_FORMAT,
            // TEXTURE_BINDING: das Histogramm darf jede Ausgabe lesen.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let row = w * 4;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("develop-readback"),
            size: u64::from(padded) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("develop-readback"),
            });
        let readback = (self.out_format != READBACK_FORMAT).then(|| {
            self.readback_pipeline.get_or_init(|| {
                varianten_pipeline(
                    &gpu.device,
                    &self.pipeline_layout,
                    &self.module,
                    READBACK_FORMAT,
                    Variant::UBER,
                    &[],
                )
            })
        });
        self.encode(gpu, readback, &mut encoder, src, p, &view, [w, h], None);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let submission = gpu.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            // Der Empfaenger lebt bis nach dem Poll; ein Fehler hier waere egal.
            let _ = tx.send(r);
        });
        // Bevorzugt DeviceLost, wenn der Callback den Verlust inzwischen meldet.
        let fehler = |e: GpuError| gpu.check_lost().err().unwrap_or(e);
        // Nie unbegrenzt: ein verlorener Callback oder eine haengende GPU
        // wird nach READBACK_TIMEOUT ein Fehler (vorher `wait_indefinitely`
        // plus `try_recv`, Wettlauf aus dem N3-Ledger).
        let poll = gpu.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(READBACK_TIMEOUT),
        });
        __warte_auf_abbildung(poll, &rx, READBACK_TIMEOUT).map_err(fehler)?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| fehler(GpuError::Readback(format!("Puffer nicht lesbar: {e}"))))?;
        let mut out = Vec::with_capacity((row * h) as usize);
        for y in 0..h as usize {
            let start = y * padded as usize;
            out.extend_from_slice(&mapped[start..start + row as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(out)
    }

    /// Pipeline fuer gepackte Parameter: die erzwungene Variante, sonst die
    /// spezifischste fertige (`Variant::for_params`), sonst Uber. Merkt
    /// sich die Wahl fuer `__last_variant`.
    fn pipeline_fuer(&self, geo: &Geo, masks: &Masks) -> wgpu::RenderPipeline {
        let wunsch = self
            .forced
            .unwrap_or_else(|| Variant::for_params(geo, masks));
        let slots = sperre(&self.pipelines);
        let (v, pipeline) = match &slots[wunsch.index()] {
            Some(p) => (wunsch, p.clone()),
            None => (
                Variant::UBER,
                slots[Variant::UBER.index()]
                    .clone()
                    .expect("Uber-Variante ist immer gebaut"),
            ),
        };
        self.last_variant.store(v.index(), Ordering::Relaxed);
        pipeline
    }

    /// Schreibt `Geo`/`Masks` nur, wenn sich ihre Bytes geaendert haben.
    fn upload_geo_masks(&self, gpu: &Gpu, geo: &Geo, masks: &Masks) {
        let mut st = sperre(&self.upload_state);
        if st.geo.as_ref().map(bytemuck::bytes_of) != Some(bytemuck::bytes_of(geo)) {
            gpu.queue
                .write_buffer(&self.geo, 0, bytemuck::bytes_of(geo));
            st.geo = Some(*geo);
            st.geo_uploads += 1;
        }
        if st.masks.as_ref().map(bytemuck::bytes_of) != Some(bytemuck::bytes_of(masks)) {
            gpu.queue
                .write_buffer(&self.masks, 0, bytemuck::bytes_of(masks));
            st.masks = Some(*masks);
            st.mask_uploads += 1;
        }
    }

    /// `readback`: Uber-Pipeline im Readback-Format (`render_to_rgba8` bei
    /// abweichendem Ausgabeformat), sonst die Variante nach `pipeline_fuer`.
    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        gpu: &Gpu,
        readback: Option<&wgpu::RenderPipeline>,
        encoder: &mut wgpu::CommandEncoder,
        src: &SourceTexture,
        p: &DevelopParams,
        target: &wgpu::TextureView,
        size: [u32; 2],
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let uniforms = Uniforms::new(p, size);
        gpu.queue
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));
        let geo = Geo::new(p, src.width, src.height);
        let masks = pack_masks(&p.masks);
        self.upload_geo_masks(gpu, &geo, &masks);
        let pipeline = match readback {
            Some(r) => {
                self.last_variant
                    .store(Variant::UBER.index(), Ordering::Relaxed);
                r.clone()
            }
            None => self.pipeline_fuer(&geo, &masks),
        };
        gpu.queue.write_buffer(
            &self.hsl_lut,
            0,
            bytemuck::bytes_of(&HslLut::new(&uniforms)),
        );
        self.upload_curve_lut(gpu, &p.adjustments);
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("develop-bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&src.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.hsl_lut.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.curve_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: self.geo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.masks.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&self.raster_view),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("develop"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gepackte_lut_wie_zwei_texel() {
        // Texel k = (lut[clamp(k-1)], lut[clamp(k)]): ein Load an
        // k = floor(x) + 1 liefert genau die beiden Texel, die die
        // GLES-Formel LINEAR + CLAMP_TO_EDGE fuer floor(x) = j mischt.
        let lut: [u8; TONE_CURVE_LUT_SIZE] = std::array::from_fn(|i| (i * 7 % 251) as u8);
        let p = packed_curve_lut(&lut);
        assert_eq!(p.len(), CURVE_TEXELS * 2);
        let n = TONE_CURVE_LUT_SIZE as i64;
        for j in -1..n {
            let k = (j + 1) as usize;
            let a = lut[j.clamp(0, n - 1) as usize];
            let b = lut[(j + 1).clamp(0, n - 1) as usize];
            assert_eq!((p[2 * k], p[2 * k + 1]), (a, b), "j = {j}");
        }
    }
}

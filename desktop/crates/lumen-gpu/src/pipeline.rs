//! Render-Pipeline fuer `develop.wgsl`.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use lumen_core::adjustments::Adjustments;
use lumen_core::tone_curve::{TONE_CURVE_LUT_SIZE, compute_tone_curve_lut};
use wgpu::util::DeviceExt;

use crate::denoise::{DENOISE_LEVELS, DenoiseKey, level_uniforms};
use crate::denoise_pass::{self, DenoisePipelines, SCRATCH_POOL, Scratch};
use crate::detail::{DETAIL_CACHE_FORMAT, DetailFilter, DetailKey, detail_cache_size};
use crate::device::{Gpu, SourceTexture};
use crate::error::GpuError;
use crate::lru::{Lookup, Lru};
use crate::mask_effect::{MASK_EFFECT_FORMAT, MaskEffectCache, MaskEffectKey, half_to_f32};
use crate::masks::{Masks, pack_masks};
use crate::params::{DevelopParams, Geo, HslLut, RenderRef, Uniforms, output_size};
use crate::shader::{detail_cache_wgsl, develop_wgsl_for, mask_effect_wgsl};
use crate::sharpness_overlay::{
    OVERLAY_FORMAT, OVERLAY_LABEL, OVERLAY_USAGE, OverlayMode, OverlayPipelines, SharpnessTextures,
    TileEdges, predict_ms,
};
use crate::timer::GpuTimer;
use crate::variant::Variant;

const READBACK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Hoechstens so lange wartet `render_to_rgba8` auf die GPU und danach auf
/// den Abbild-Callback (Spec N4 „`render_to_rgba8`“, Entscheidung 18).
pub const READBACK_TIMEOUT: Duration = Duration::from_secs(10);

/// Name des Threads, der die uebrigen Varianten baut.
const PIPELINE_THREAD: &str = "lumen-pipelines";

/// Pass eines Renders, fuer die Vorhersage der GPU-Zeit je Pass (N6
/// `render_uncached`, ein Command-Buffer je Pass). N5-Namen: die elf
/// Entrauschen-Paesse heissen `denoise-h1..5`, `denoise-v1..5`,
/// `denoise-compose`, der Detail-Pass `detail-cache`, der Masken-Pass
/// `mask-effect`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PassKind {
    MaskEffect,
    DenoiseH,
    DenoiseV,
    DenoiseCompose,
    DetailCache,
    Develop,
}

impl PassKind {
    pub const COUNT: usize = 6;
    pub const ALL: [PassKind; PassKind::COUNT] = [
        PassKind::MaskEffect,
        PassKind::DenoiseH,
        PassKind::DenoiseV,
        PassKind::DenoiseCompose,
        PassKind::DetailCache,
        PassKind::Develop,
    ];

    fn index(self) -> usize {
        self as usize
    }

    /// Startwert in ns je Pixel (UHD 630: Develop aus `core_p95` 7,4 ms
    /// bei 2560x1706, Entrauschen-Paesse aus dem N5-Ledger „Zeit je Pass“
    /// am Ziehbild 960x640, Detail- und Masken-Pass geschaetzt), danach
    /// gleitend aus Messungen.
    pub fn start_ns_per_px(self) -> f64 {
        match self {
            PassKind::MaskEffect => 0.6,
            PassKind::DenoiseH => 1.4,
            PassKind::DenoiseV => 2.4,
            PassKind::DenoiseCompose => 1.0,
            PassKind::DetailCache => 1.5,
            PassKind::Develop => 1.7,
        }
    }

    /// Pass zum Label eines Entrauschen-Passes.
    fn aus_denoise_label(label: &str) -> PassKind {
        if label.starts_with("denoise-h") {
            PassKind::DenoiseH
        } else if label.starts_with("denoise-v") {
            PassKind::DenoiseV
        } else {
            PassKind::DenoiseCompose
        }
    }
}

/// Gewicht eines neuen Messwerts im gleitenden Mittel der ns/px.
const VORHERSAGE_GEWICHT: f64 = 0.25;

/// Treffer und Fehlschlaege der drei Vorpass-Caches seit `new` (nur Tests:
/// `render_uncached` laesst sie unveraendert, Ruling 4 / A51).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheCounters {
    pub mask_hits: u64,
    pub mask_misses: u64,
    pub denoise_hits: u64,
    pub denoise_misses: u64,
    pub detail_hits: u64,
    pub detail_misses: u64,
}

/// Rueckmeldung je Pass in `encode` (nur `render_uncached`): Encoder mit
/// genau diesem Pass, Art, Pixelzahl.
type NachPass<'a> = &'a mut dyn FnMut(&mut wgpu::CommandEncoder, PassKind, u64);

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

/// Bind-Group-Layout-Eintraege von Develop (Bindungen 0..=9).
fn develop_eintraege(detail: DetailFilter) -> [wgpu::BindGroupLayoutEntry; 10] {
    let uniform = |binding, visibility, size: usize| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(size as u64),
        },
        count: None,
    };
    let textur = |binding, sample_type, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    let filterbar = wgpu::TextureSampleType::Float { filterable: true };
    let fragment = wgpu::ShaderStages::FRAGMENT;
    [
        uniform(0, fragment, std::mem::size_of::<Uniforms>()),
        textur(1, filterbar, wgpu::TextureViewDimension::D2),
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: fragment,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        uniform(3, fragment, std::mem::size_of::<HslLut>()),
        textur(4, filterbar, wgpu::TextureViewDimension::D2),
        // Geo: der Vertex-Shader liest die UV-Matrix, der Fragment-
        // Shader Linse und Flags.
        uniform(
            5,
            wgpu::ShaderStages::VERTEX | fragment,
            std::mem::size_of::<Geo>(),
        ),
        // Masken: nur der Masken-Pass liest sie; Develop prueft seit E3 (a)
        // das Bit `flag::MASK_EFFECT` in Bindung 0 statt `counts`.
        uniform(6, fragment, std::mem::size_of::<Masks>()),
        // Raster-Naht (N4): Platzhalter, nicht gelesen.
        textur(7, filterbar, wgpu::TextureViewDimension::D2Array),
        // Masken-Wirkung (Task 10): textureLoad, kein Filter.
        textur(
            8,
            wgpu::TextureSampleType::Float { filterable: false },
            wgpu::TextureViewDimension::D2,
        ),
        // Detail-Cache (N5 Task 3, Rgba32Float): filterbar nur mit
        // FLOAT32_FILTERABLE (Hardware-Bilinear, Task 8b), sonst textureLoad
        // mit eigener bilinearer Interpolation.
        textur(
            9,
            wgpu::TextureSampleType::Float {
                filterable: detail.filterable(),
            },
            wgpu::TextureViewDimension::D2,
        ),
    ]
}

/// Eintraege des Masken-Passes: dieselben Bindungen 2, 5, 6, 7 wie Develop
/// (gemeinsamer Deklarationsblock `shared.wgsl`).
fn masken_eintraege() -> Vec<wgpu::BindGroupLayoutEntry> {
    develop_eintraege(DetailFilter::Load4)
        .into_iter()
        .filter(|e| matches!(e.binding, 2 | 5 | 6 | 7))
        .collect()
}

/// Layouts des Masken-Passes.
fn masken_layouts(device: &wgpu::Device) -> (wgpu::BindGroupLayout, wgpu::PipelineLayout) {
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("mask-effect-bgl"),
        entries: &masken_eintraege(),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("mask-effect-pl"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    (bgl, pl)
}

/// Pipeline `mask-effect` (`mask_effect_wgsl`, Ziel `MASK_EFFECT_FORMAT`,
/// ohne Blending). Eine je `Developer`, keine Variante.
fn masken_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("mask_effect.wgsl"),
        source: wgpu::ShaderSource::Wgsl(mask_effect_wgsl().into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mask-effect"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_mask"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: MASK_EFFECT_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Layouts des Detail-Cache-Passes: Bindung 0 = Eingangstextur (Quelle,
/// ab Task 6 auch das Entrauschen-Ergebnis), nur `textureLoad`.
fn detail_layouts(device: &wgpu::Device) -> (wgpu::BindGroupLayout, wgpu::PipelineLayout) {
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("detail-cache-bgl"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("detail-cache-pl"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    (bgl, pl)
}

/// Pipeline `detail-cache` (`detail_cache_wgsl`, Ziel `DETAIL_CACHE_FORMAT`,
/// ohne Blending). Eine je `Developer`, keine Variante.
fn detail_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("detail_cache.wgsl"),
        source: wgpu::ShaderSource::Wgsl(detail_cache_wgsl().into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("detail-cache"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_detail"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_detail"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: DETAIL_CACHE_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Nur fuer `tests/shader_stats.rs` (Variante `detail-cache`): baut genau
/// die Pipeline des Detail-Cache-Passes, keine Develop-Pipeline.
#[doc(hidden)]
pub fn __build_detail_cache_pipeline(gpu: &Gpu) -> wgpu::RenderPipeline {
    let (_, pl) = detail_layouts(&gpu.device);
    detail_pipeline(&gpu.device, &pl)
}

/// Nur fuer `tests/shader_stats.rs` (Variante `denoise`): baut genau die
/// fuenf Pipelines des Entrauschen-Vorpasses, keine Develop-Pipeline.
#[doc(hidden)]
pub fn __build_denoise_pipelines(gpu: &Gpu) {
    let (_, pl) = denoise_pass::layouts(&gpu.device);
    let _ = denoise_pass::pipelines(&gpu.device, &pl);
}

/// Detail-Cache zur Quellgroesse `size` passt ins Texturlimit (Review r1
/// GPU-4: er ist 2 * `DETAIL_BORDER` groesser als die Quelle, die bis genau
/// zum Limit gross sein darf). Sonst `TextureTooLarge` statt eines
/// unbehandelten Validierungsfehlers.
fn detail_textur_pruefen(gpu: &Gpu, size: [u32; 2]) -> Result<(), GpuError> {
    let [w, h] = detail_cache_size(size);
    let max = gpu.limits.max_texture_dimension_2d;
    if w > max || h > max {
        return Err(GpuError::TextureTooLarge {
            width: w,
            height: h,
            max,
        });
    }
    Ok(())
}

/// Detail-Cache-Textur zur Quellgroesse `size`, je Seite um `DETAIL_BORDER`
/// erweitert (Task 8b; `RENDER_ATTACHMENT` fuer den Pass, `TEXTURE_BINDING`
/// fuer Develop, `COPY_SRC` fuer den Test-Readback).
fn detail_textur(gpu: &Gpu, size: [u32; 2]) -> (wgpu::Texture, wgpu::TextureView) {
    let [w, h] = detail_cache_size(size);
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("detail-cache"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DETAIL_CACHE_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let v = t.create_view(&wgpu::TextureViewDescriptor::default());
    (t, v)
}

/// Nur fuer `tests/shader_stats.rs` (Variante `mask-effect`): baut genau
/// die Pipeline des Masken-Passes, keine Develop-Pipeline.
#[doc(hidden)]
pub fn __build_mask_effect_pipeline(gpu: &Gpu) -> wgpu::RenderPipeline {
    let (_, pl) = masken_layouts(&gpu.device);
    masken_pipeline(&gpu.device, &pl)
}

/// Masken-Wirkungs-Textur in Zielgroesse (`RENDER_ATTACHMENT` fuer den
/// Masken-Pass, `TEXTURE_BINDING` fuer Develop, `COPY_SRC` fuer den Test-
/// Readback).
fn wirkungs_textur(gpu: &Gpu, size: [u32; 2]) -> (wgpu::Texture, wgpu::TextureView) {
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("mask-effect"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: MASK_EFFECT_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let v = t.create_view(&wgpu::TextureViewDescriptor::default());
    (t, v)
}

/// Teilt die Zeitstempel eines Frames auf: laeuft ein Vorpass (Entrauschen,
/// Detail-Cache, Masken-Pass), misst der erste aufgezeichnete den Anfang und
/// Develop das Ende, sonst Develop beide (N4 Task 10, N5 Tasks 3 und 6).
#[allow(clippy::type_complexity)]
fn zeitstempel_teilen(
    writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    vorpass: bool,
) -> (
    Option<wgpu::RenderPassTimestampWrites<'_>>,
    Option<wgpu::RenderPassTimestampWrites<'_>>,
) {
    match writes {
        Some(w) if vorpass => (
            Some(wgpu::RenderPassTimestampWrites {
                query_set: w.query_set,
                beginning_of_pass_write_index: w.beginning_of_pass_write_index,
                end_of_pass_write_index: None,
            }),
            Some(wgpu::RenderPassTimestampWrites {
                query_set: w.query_set,
                beginning_of_pass_write_index: None,
                end_of_pass_write_index: w.end_of_pass_write_index,
            }),
        ),
        w => (None, w),
    }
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
        baue_variante(&self.device, &self.layout, &self.module, self.format, v)
    }
}

/// Baut die Variante `v` in eigenen Fehlerbereichen (gelten je Thread:
/// Validierung innen, Treiber aussen).
fn baue_variante(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    v: Variant,
) -> Result<wgpu::RenderPipeline, String> {
    let intern = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validierung = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let p = varianten_pipeline(device, layout, module, format, v, &[]);
    let fehler_v = pollster::block_on(validierung.pop());
    let fehler_i = pollster::block_on(intern.pop());
    match fehler_v.or(fehler_i) {
        None => Ok(p),
        Some(e) => Err(e.to_string()),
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
///
/// Masken (N4 Task 10, Manuel E2 = A): die gemeinsame Wirkung der gepackten
/// Masken rendert der Masken-Pass (`mask-effect`) in eine `Rgba16Float`-
/// Textur in Zielgroesse, nur wenn Masken, Crop/Begradigen oder Zielgroesse
/// sich geaendert haben (`MaskEffectCache`, zwei Eintraege); der Develop-Pass
/// liest sie an Bindung 8.
///
/// Detail (N5 Task 3): mit Schaerfen oder lokalem Kontrast rendert der Pass
/// `detail-cache` vor dem Masken-Pass `avg4`/`gauss5x5(Y)` der Quelle in eine
/// `Rgba32Float`-Textur in Quellgroesse plus 2 Texel Rand je Seite (Task 8b),
/// nur bei neuer Quelle oder Groesse (`Lru<DetailKey, _>`, zwei Eintraege);
/// Develop liest sie an Bindung 9 bilinear (Hardware mit
/// `FLOAT32_FILTERABLE`, sonst 4 `textureLoad`, `DetailFilter`).
///
/// Entrauschen (N5 Task 6): mit aktivem Entrauschen und Rauschmodell rechnet
/// der Starlet-Vorpass (`denoise-h1` … `denoise-compose`) vor allen anderen
/// Paessen die Quelle in `denoised` (`Rgba16Float`, Quellgroesse), nur bei
/// neuem Schluessel (`Lru<DenoiseKey, _>`, zwei Eintraege). `denoised`
/// ersetzt die Quelle an Bindung 1 und im Detail-Cache; Bypass bindet immer
/// die Quelle.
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
    /// Leseweg des Detail-Caches (Task 8b): Hardware-Bilinear mit
    /// `FLOAT32_FILTERABLE`, sonst 4 `textureLoad`. Bestimmt Quelle und
    /// Layout (Bindung 9 filterbar) aller Develop-Pipelines.
    detail_filter: DetailFilter,
    /// Nur Tests/Statistik: immer genau diese Variante (`__with_variant`,
    /// `__with_overrides`, `__from_wgsl`).
    forced: Option<Variant>,
    /// Index der Variante des letzten Renders (`__last_variant`).
    last_variant: AtomicUsize,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// `anisotropy_clamp` und `mipmap_filter` aus dem Deskriptor von
    /// `sampler` (`__sampler_desc`; `wgpu::Sampler` gibt ihn nicht heraus).
    sampler_desc: (u16, wgpu::MipmapFilterMode),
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
    /// Layout des Masken-Passes (Bindungen 2, 5, 6, 7).
    mask_pipeline_layout: wgpu::PipelineLayout,
    /// Pipeline `mask-effect`; `new` baut sie sofort, die Test-
    /// Konstruktoren beim ersten Fehlschlag (dann baut `shader_stats` nur
    /// die gefragte Develop-Pipeline).
    mask_pipeline: OnceLock<wgpu::RenderPipeline>,
    /// Bindungen des Masken-Passes (feste Puffer, Sampler, Raster-Platzhalter).
    mask_bind_group: wgpu::BindGroup,
    /// 1x1-`Rgba16Float`-Nullplatzhalter fuer Bindung 8 ohne Maske.
    _effect_placeholder: wgpu::Texture,
    effect_placeholder_view: wgpu::TextureView,
    /// Masken-Wirkungs-Texturen je Schluessel (LRU, zwei Eintraege).
    mask_cache: Mutex<MaskEffectCache<(wgpu::Texture, wgpu::TextureView)>>,
    /// Aufgezeichnete Masken-Paesse seit `new` (`__mask_passes`).
    mask_passes: AtomicU64,
    /// Layout des Detail-Cache-Passes (Bindung 0 = Eingangstextur).
    detail_bgl: wgpu::BindGroupLayout,
    detail_pipeline_layout: wgpu::PipelineLayout,
    /// Pipeline `detail-cache`; `new` baut sie sofort, die Test-
    /// Konstruktoren beim ersten Fehlschlag (wie `mask_pipeline`).
    detail_pipeline: OnceLock<wgpu::RenderPipeline>,
    /// 1x1-`Rgba32Float`-Nullplatzhalter fuer Bindung 9 ohne Detail.
    _detail_placeholder: wgpu::Texture,
    detail_placeholder_view: wgpu::TextureView,
    /// Detail-Cache-Texturen je Schluessel (LRU, zwei Eintraege).
    detail_cache: Mutex<Lru<DetailKey, (wgpu::Texture, wgpu::TextureView)>>,
    /// Aufgezeichnete Detail-Cache-Paesse seit `new` (`__detail_passes`).
    detail_passes: AtomicU64,
    /// Layout des Entrauschen-Vorpasses (Uniform + drei Texturen).
    denoise_bgl: wgpu::BindGroupLayout,
    denoise_pipeline_layout: wgpu::PipelineLayout,
    /// Pipelines des Vorpasses; `new` baut sie sofort, die Test-
    /// Konstruktoren beim ersten Fehlschlag (wie `mask_pipeline`).
    denoise_pipelines: OnceLock<DenoisePipelines>,
    /// Stufen-Uniforms (`DenoiseLevel`), je Stufe ein Puffer.
    denoise_levels: [wgpu::Buffer; DENOISE_LEVELS],
    /// Zwischenpuffer je Groesse, zuletzt benutzter hinten
    /// (hoechstens `SCRATCH_POOL`).
    denoise_pool: Mutex<Vec<Scratch>>,
    /// `denoised` je Schluessel (LRU, zwei Eintraege).
    denoise_cache: Mutex<Lru<DenoiseKey, (wgpu::Texture, wgpu::TextureView)>>,
    /// Aufgezeichnete Vorpaesse (je elf Paesse) seit `new` (`__denoise_passes`).
    denoise_passes: AtomicU64,
    /// Passes im Zeitbereich des letzten `render_timed`.
    last_pass_labels: Mutex<Vec<&'static str>>,
    /// Testhaken (`__fail_next_alloc`): so viele naechste Anlagen in
    /// `anlegen` melden `OutOfMemory`, ohne anzulegen.
    fail_allocs: AtomicU32,
    /// `new_lazy` (N6): kein Thread `lumen-pipelines`; fehlende Varianten
    /// baut `pipeline_fuer` beim ersten Bedarf auf dem aufrufenden Thread.
    lazy: bool,
    /// Varianten, deren Bau `new_lazy` schon versucht hat (gescheitert =
    /// nicht erneut).
    lazy_tried: Mutex<[bool; Variant::COUNT]>,
    /// Treffer/Fehlschlaege der Vorpass-Caches (`__cache_counters`).
    counters: Mutex<CacheCounters>,
    /// ns je Pixel je `PassKind` (`predict_pass_ms`), gleitend gemittelt.
    ns_per_px: Mutex<[f64; PassKind::COUNT]>,
    /// Schaerfe-Overlay (N7 Task 7b, `render_sharpness_overlay`); `new`
    /// baut es sofort, die uebrigen Konstruktoren beim ersten Bedarf.
    overlay: OnceLock<OverlayPipelines>,
    /// Bindungsgruppen des Overlays (N7 Task 16, Optimierungsrunde): je
    /// gleichem Eingang (Kanten-/Heatmap-View, Geo, Ov) wiederverwendet,
    /// hoechstens `OVERLAY_BG_CAP`, aelteste fliegt.
    overlay_bgs: Mutex<std::collections::VecDeque<OverlayBg>>,
}

/// Hoechstens so viele Overlay-Bindungsgruppen im Cache (Lupe: 3 Plaetze +
/// Kachel, je zwei Darstellungen teilen sich eine Gruppe).
const OVERLAY_BG_CAP: usize = 6;

/// Eine gecachte Overlay-Bindungsgruppe samt Schluessel.
struct OverlayBg {
    edges: wgpu::TextureView,
    heat: wgpu::TextureView,
    uniforms: Vec<u8>,
    bind_group: wgpu::BindGroup,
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
    /// Nur Uber sofort, kein Thread; Vorpass-Pipelines und weitere
    /// Varianten beim ersten Bedarf auf dem aufrufenden Thread (`new_lazy`).
    Lazy,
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

    /// Wie `new`, aber ohne Thread `lumen-pipelines` (N6, A52): nur
    /// `Variant::UBER` sofort; weitere Varianten und die Vorpass-Pipelines
    /// baut der erste Render, der sie braucht, auf dem aufrufenden Thread
    /// (Hintergrund-Renderer `lumen-thumb-gpu`).
    pub fn new_lazy(gpu: &Gpu, out_format: wgpu::TextureFormat) -> Developer {
        Self::build(gpu, out_format, Bau::Lazy)
    }

    /// Nur Tests: laeuft (noch) ein Thread `lumen-pipelines` fuer diesen
    /// `Developer` bzw. wurde einer gestartet und nicht abgeholt?
    #[doc(hidden)]
    pub fn __has_pipeline_thread(&self) -> bool {
        sperre(&self.builder).is_some()
    }

    /// Nur Tests: Treffer/Fehlschlaege der Masken-, Entrauschen- und
    /// Detail-Caches seit `new`.
    #[doc(hidden)]
    pub fn __cache_counters(&self) -> CacheCounters {
        *sperre(&self.counters)
    }

    /// Vorhergesagte GPU-Zeit eines Passes in ms fuer `pixels` Zielpixel
    /// (ns/px aus Startwerten, gleitend aus Messungen von `render_uncached`).
    pub fn predict_pass_ms(&self, pass: PassKind, pixels: u64) -> f64 {
        sperre(&self.ns_per_px)[pass.index()] * pixels as f64 / 1e6
    }

    /// Nimmt eine gemessene Pass-Zeit ins gleitende Mittel auf.
    pub fn record_pass_ms(&self, pass: PassKind, pixels: u64, ms: f64) {
        if pixels == 0 || !ms.is_finite() || ms < 0.0 {
            return;
        }
        let neu = ms * 1e6 / pixels as f64;
        let mut t = sperre(&self.ns_per_px);
        let alt = t[pass.index()];
        t[pass.index()] = alt * (1.0 - VORHERSAGE_GEWICHT) + neu * VORHERSAGE_GEWICHT;
    }

    /// Nur Tests: setzt die ns/px eines Passes (z. B. kuenstlich hoch).
    #[doc(hidden)]
    pub fn __set_pass_ns_per_px(&self, pass: PassKind, ns: f64) {
        sperre(&self.ns_per_px)[pass.index()] = ns;
    }

    /// Nur Tests: wie `new` im Ausgabeformat `Rgba8Unorm` (alle Varianten),
    /// aber mit erzwungenem Leseweg des Detail-Caches. `Hardware` verlangt
    /// `FLOAT32_FILTERABLE` am Geraet (sonst Panik).
    #[doc(hidden)]
    pub fn __with_detail_filter(gpu: &Gpu, filter: DetailFilter) -> Developer {
        Self::build_mit(
            gpu,
            READBACK_FORMAT,
            Bau::Alle {
                gate: None,
                fail: None,
            },
            filter,
        )
    }

    /// Nur Tests: wie `__from_wgsl`, mit erzwungenem Leseweg (Layout von
    /// Bindung 9 passend zu `filter`).
    #[doc(hidden)]
    pub fn __from_wgsl_with_filter(gpu: &Gpu, wgsl: &str, filter: DetailFilter) -> Developer {
        Self::build_mit(gpu, READBACK_FORMAT, Bau::Quelle(wgsl), filter)
    }

    /// Nur Tests: Leseweg des Detail-Caches.
    #[doc(hidden)]
    pub fn __detail_filter(&self) -> DetailFilter {
        self.detail_filter
    }

    /// Nur Tests: ob Bindung 9 im Layout filterbar ist.
    #[doc(hidden)]
    pub fn __detail_cache_filterable(&self) -> bool {
        self.detail_filter.filterable()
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

    /// `build_mit` mit dem Leseweg nach den Geraete-Features.
    fn build(gpu: &Gpu, out_format: wgpu::TextureFormat, bau: Bau<'_>) -> Developer {
        let filter = DetailFilter::for_features(gpu.device.features());
        Self::build_mit(gpu, out_format, bau, filter)
    }

    fn build_mit(
        gpu: &Gpu,
        out_format: wgpu::TextureFormat,
        bau: Bau<'_>,
        detail_filter: DetailFilter,
    ) -> Developer {
        assert!(
            detail_filter == DetailFilter::Load4
                || gpu
                    .device
                    .features()
                    .contains(wgpu::Features::FLOAT32_FILTERABLE),
            "Hardware-Bilinear auf dem Detail-Cache braucht FLOAT32_FILTERABLE"
        );
        let device = &gpu.device;
        let quelle = match bau {
            Bau::Quelle(wgsl) => wgsl.to_owned(),
            _ => develop_wgsl_for(detail_filter),
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("develop.wgsl"),
            source: wgpu::ShaderSource::Wgsl(quelle.into()),
        });
        let entries = develop_eintraege(detail_filter);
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
        let (mask_bgl, mask_pipeline_layout) = masken_layouts(device);
        let mask_pipeline = OnceLock::new();
        let (detail_bgl, detail_pipeline_layout) = detail_layouts(device);
        let detail_pipeline_slot = OnceLock::new();
        let (denoise_bgl, denoise_pipeline_layout) = denoise_pass::layouts(device);
        let denoise_pipelines = OnceLock::new();
        let overlay = OnceLock::new();
        let lazy = matches!(bau, Bau::Lazy);
        if matches!(bau, Bau::Alle { .. }) {
            // Entrauschen ebenso synchron (Plan Task 6), keine Variante.
            let _ =
                denoise_pipelines.set(denoise_pass::pipelines(device, &denoise_pipeline_layout));
            // Eine Pipeline, billig: sofort wie Uber (Spec „Masken-Pass“).
            let _ = mask_pipeline.set(masken_pipeline(device, &mask_pipeline_layout));
            // Detail-Cache ebenso synchron, keine Variante (Plan Task 3).
            let _ = detail_pipeline_slot.set(detail_pipeline(device, &detail_pipeline_layout));
            // Schaerfe-Overlay: zwei kleine Pipelines, sofort (N7 Task 7b).
            let _ = overlay.set(OverlayPipelines::new(device));
        }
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
            Bau::Lazy => {
                sperre(&slots)[Variant::UBER.index()] = Some(varianten_pipeline(
                    device,
                    &pipeline_layout,
                    &module,
                    out_format,
                    Variant::UBER,
                    &[],
                ));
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
        // Wie WebGL: CLAMP_TO_EDGE, LINEAR fuer Min- und Mag-Filter, keine
        // Mipmaps, keine Anisotropie (Detail-Cache-Paritaet, N5 Task 3).
        let sampler_deskriptor = wgpu::SamplerDescriptor {
            label: Some("develop-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        };
        let sampler_desc = (
            sampler_deskriptor.anisotropy_clamp,
            sampler_deskriptor.mipmap_filter,
        );
        let sampler = device.create_sampler(&sampler_deskriptor);
        let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("develop-uniforms"),
            contents: bytemuck::bytes_of(&Uniforms::new(&DevelopParams::from_adjustments(
                &Adjustments::new_image(),
            ))),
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
        // Masken-Wirkung ohne Maske: 1x1 Rgba16Float mit 0 (8 Byte).
        let effect_placeholder = device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("mask-effect-platzhalter"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: MASK_EFFECT_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[0; 8],
        );
        let effect_placeholder_view =
            effect_placeholder.create_view(&wgpu::TextureViewDescriptor::default());
        // Detail-Cache ohne Detail: 1x1 Rgba32Float mit 0 (16 Byte).
        let detail_placeholder = device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("detail-cache-platzhalter"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DETAIL_CACHE_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[0; 16],
        );
        let detail_placeholder_view =
            detail_placeholder.create_view(&wgpu::TextureViewDescriptor::default());
        let mask_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mask-effect-bg"),
            layout: &mask_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: geo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: masks.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&raster_view),
                },
            ],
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
            detail_filter,
            upload_state: Mutex::new(UploadState::default()),
            _raster: raster,
            raster_view,
            forced,
            last_variant: AtomicUsize::new(Variant::UBER.index()),
            layout,
            sampler,
            sampler_desc,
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
            mask_pipeline_layout,
            mask_pipeline,
            mask_bind_group,
            _effect_placeholder: effect_placeholder,
            effect_placeholder_view,
            mask_cache: Mutex::new(MaskEffectCache::default()),
            mask_passes: AtomicU64::new(0),
            detail_bgl,
            detail_pipeline_layout,
            detail_pipeline: detail_pipeline_slot,
            _detail_placeholder: detail_placeholder,
            detail_placeholder_view,
            detail_cache: Mutex::new(Lru::default()),
            detail_passes: AtomicU64::new(0),
            denoise_bgl,
            denoise_pipeline_layout,
            denoise_pipelines,
            denoise_levels: denoise_pass::stufen_puffer(device),
            denoise_pool: Mutex::new(Vec::new()),
            denoise_cache: Mutex::new(Lru::default()),
            denoise_passes: AtomicU64::new(0),
            last_pass_labels: Mutex::new(Vec::new()),
            fail_allocs: AtomicU32::new(0),
            lazy,
            lazy_tried: Mutex::new([false; Variant::COUNT]),
            counters: Mutex::new(CacheCounters::default()),
            ns_per_px: Mutex::new(PassKind::ALL.map(PassKind::start_ns_per_px)),
            overlay,
            overlay_bgs: Mutex::new(std::collections::VecDeque::new()),
        }
    }

    /// Verwirft alle gecachten Vorpass-Texturen (Masken-Wirkung,
    /// Detail-Cache, `denoised`) und die Entrauschen-Zwischenpuffer; der
    /// naechste Render rechnet sie neu. Fuer die App nach der Neuanlage der
    /// Ziele (OOM); bei Geraeteverlust leert `render*` die Caches selbst.
    pub fn invalidate_caches(&self) {
        sperre(&self.mask_cache).clear();
        sperre(&self.detail_cache).clear();
        sperre(&self.denoise_cache).clear();
        sperre(&self.denoise_pool).clear();
        sperre(&self.overlay_bgs).clear();
    }

    /// Gibt die gecachten Vorpass-Texturen einer Quelle frei (N7 Lupe:
    /// Proxy-Quelle im Zoom freigeben): nur die Entrauschen- (`denoised`)
    /// und Detail-Cache-Eintraege mit dieser `SourceTexture::id` (auch
    /// Detail aus `denoised` dieser Quelle); Eintraege anderer Quellen
    /// bleiben samt Alter. Die Masken-Wirkung ist quellunabhaengig
    /// (`MaskEffectKey` ohne Quell-ID) und bleibt, ebenso die
    /// Entrauschen-Zwischenpuffer (nach Groesse). Alles leert
    /// `invalidate_caches`.
    pub fn evict_source(&self, source_id: u64) {
        sperre(&self.denoise_cache).remove_where(|k| k.source() == source_id);
        sperre(&self.detail_cache).remove_where(|k| k.source() == source_id);
    }

    /// Gibt die Overlay-Bindungsgruppen einer Messung frei (Abschluss-Review
    /// R1 gpu-raw): jeder Eintrag, dessen Kanten- oder Heatmap-View zu `tex`
    /// gehoert, auch Kachel-Eintraege (`with_tile` teilt die Heatmap). Die
    /// Eintraege halten die Texturen sonst ueber `drop_slot` hinaus im
    /// VRAM. Eintraege anderer Messungen bleiben.
    pub fn release_overlay(&self, tex: &SharpnessTextures) {
        sperre(&self.overlay_bgs)
            .retain(|e| &e.edges != tex.edges_view() && &e.heat != tex.heat_view());
    }

    /// Gibt die Overlay-Bindungsgruppen frei, die die Kachel-Maske `t` lesen
    /// (Kachelwechsel beim Verschieben, Abschluss-Review R1 gpu-raw).
    pub fn release_overlay_tile(&self, t: &TileEdges) {
        sperre(&self.overlay_bgs).retain(|e| &e.edges != t.view());
    }

    /// Nur Tests (Review r1 GPU-1/2/9): die naechsten `n` Anlagen ueber
    /// `anlegen` (Vorpass-Texturen, Puffersatz, Export-Fenster und
    /// -Readback-Puffer) melden `GpuError::OutOfMemory`, ohne anzulegen.
    #[doc(hidden)]
    pub fn __fail_next_alloc(&self, n: u32) {
        self.fail_allocs.store(n, Ordering::Relaxed);
    }

    /// Fuehrt `f` (GPU-Anlagen) in einem `ErrorFilter::OutOfMemory`-Bereich
    /// aus; meldet der Bereich einen Fehler, kommt `GpuError::OutOfMemory`
    /// (Review r1 GPU-1/2: sonst ein unbehandelter wgpu-Fehler, in der App =
    /// Geraeteverlust).
    pub(crate) fn anlegen<T>(&self, gpu: &Gpu, f: impl FnOnce() -> T) -> Result<T, GpuError> {
        if self
            .fail_allocs
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(GpuError::OutOfMemory("Testhaken __fail_next_alloc".into()));
        }
        let bereich = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let t = f();
        match pollster::block_on(bereich.pop()) {
            Some(e) => Err(GpuError::OutOfMemory(e.to_string())),
            None => Ok(t),
        }
    }

    /// Nur Tests/Bench: aufgezeichnete Entrauschen-Vorpaesse seit `new`
    /// (ein Vorpass = elf Paesse).
    #[doc(hidden)]
    pub fn __denoise_passes(&self) -> u64 {
        self.denoise_passes.load(Ordering::Relaxed)
    }

    /// Nur Tests: belegte Eintraege des Entrauschen-Caches.
    #[doc(hidden)]
    pub fn __denoise_cache_entries(&self) -> usize {
        sperre(&self.denoise_cache).len()
    }

    /// Nur Tests: liest `denoised` der Groesse `size` (juengster Eintrag) als
    /// f32 zurueck, Zeilen von oben. `None` ohne Eintrag oder bei einem
    /// Fehler. Wartet auf die GPU.
    #[doc(hidden)]
    pub fn __read_denoised(&self, gpu: &Gpu, size: [u32; 2]) -> Option<Vec<[f32; 4]>> {
        let texture = sperre(&self.denoise_cache).newest_of_size(size)?.0.clone();
        lies_half(gpu, &texture)
    }

    /// Nur Tests (Qualitaet, Paritaet): rechnet nur den Entrauschen-Vorpass
    /// auf `src` mit `p` (ueber den Cache) und liest `denoised` zurueck.
    /// `None`, wenn `p` kein Entrauschen verlangt (Bypass, Regler unter der
    /// Schwelle, kein Rauschmodell) oder bei einem Fehler. Wartet auf die GPU.
    #[doc(hidden)]
    pub fn __denoise_only(
        &self,
        gpu: &Gpu,
        src: &SourceTexture,
        p: &DevelopParams,
    ) -> Option<Vec<[f32; 4]>> {
        let key = DenoiseKey::new(p, src)?;
        let e = self.entrauschen_suchen(gpu, p, Some(key)).ok()??;
        if e.fehlschlag {
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("denoise-only"),
                });
            self.entrauschen_aufzeichnen(
                gpu,
                &mut encoder,
                src,
                &e.view,
                None,
                None,
                &mut |_, _| {},
            );
            gpu.queue.submit([encoder.finish()]);
        }
        lies_half(gpu, &e.texture)
    }

    /// Nur Bench (Diagnose `denoise_pass_*`, Plan Task 8): zeichnet nur den
    /// Entrauschen-Vorpass von `src` mit `p` auf, mit Zeitstempeln im
    /// naechsten freien Platz von `timer` (Anfang `denoise-h1`, Ende
    /// `denoise-compose`). Gleiche Semantik wie `render_timed`: sind alle
    /// Plaetze unterwegs, laeuft der Vorpass ungemessen; es wird nie
    /// gewartet, das Ergebnis holt `GpuTimer::poll_results`. Rechnet den
    /// Vorpass immer, auch wenn `denoised` fuer `p` schon im Cache liegt (dann
    /// in denselben Eintrag, gleiche Pixel). Ohne Entrauschen (Bypass, Regler
    /// unter der Schwelle, kein Rauschmodell) passiert nichts.
    #[doc(hidden)]
    pub fn __time_denoise_only(
        &self,
        gpu: &Gpu,
        src: &SourceTexture,
        p: &DevelopParams,
        timer: &mut GpuTimer,
    ) -> Result<(), GpuError> {
        use crate::lru::CacheKey;
        self.verlust_pruefen(gpu)?;
        let Some(key) = DenoiseKey::new(p, src) else {
            return Ok(());
        };
        let size = key.size();
        let Some(e) = self.entrauschen_suchen(gpu, p, Some(key))? else {
            return Ok(());
        };
        if !e.fehlschlag {
            // Treffer: Stufen-Uniforms und Puffersatz trotzdem fuer genau
            // diese Quelle und diese Regler.
            self.puffersatz_sichern(gpu, size)?;
            let Some(model) = p.noise.as_ref() else {
                unreachable!("DenoiseKey ohne Rauschmodell")
            };
            let levels = level_uniforms(model, size[0].max(size[1]), &p.adjustments);
            denoise_pass::schreibe_stufen(gpu, &self.denoise_levels, &levels);
        }
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("denoise-timed"),
            });
        let platz = timer.freier_platz();
        let writes = platz.map(|i| timer.timestamp_writes(i));
        self.entrauschen_aufzeichnen(
            gpu,
            &mut encoder,
            src,
            &e.view,
            writes,
            None,
            &mut |_, _| {},
        );
        if let Some(i) = platz {
            timer.resolve(i, &mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
        if let Some(i) = platz {
            timer.submitted(i);
        }
        Ok(())
    }

    /// Legt den Puffersatz der Groesse `size` an, falls er nicht im Pool
    /// liegt (OOM-Bereich wie `entrauschen_suchen`), und schiebt ihn nach
    /// hinten (zuletzt benutzt).
    fn puffersatz_sichern(&self, gpu: &Gpu, size: [u32; 2]) -> Result<(), GpuError> {
        let mut pool = sperre(&self.denoise_pool);
        let sc = match pool.iter().position(|sc| sc.size == size) {
            Some(j) => pool.remove(j),
            None => {
                let sc = self.anlegen(gpu, || Scratch::new(gpu, size))?;
                if pool.len() >= SCRATCH_POOL {
                    pool.remove(0);
                }
                sc
            }
        };
        pool.push(sc);
        Ok(())
    }

    /// Sucht `denoised` fuer `key`. Bei einem Fehlschlag legt sie die Textur
    /// (bzw. nimmt die verdraengte gleicher Groesse) und den Puffersatz der
    /// Groesse an, beides in einem `OutOfMemory`-Bereich: scheitert die
    /// Anlage, kommt `GpuError::OutOfMemory` und Cache und Pool bleiben wie
    /// sie waren. Danach sind die Stufen-Uniforms beschrieben; der Aufrufer
    /// zeichnet die Paesse mit `entrauschen_aufzeichnen` auf.
    fn entrauschen_suchen(
        &self,
        gpu: &Gpu,
        p: &DevelopParams,
        key: Option<DenoiseKey>,
    ) -> Result<Option<Entrauscht>, GpuError> {
        use crate::lru::CacheKey;
        let Some(key) = key else {
            return Ok(None);
        };
        let mut cache = sperre(&self.denoise_cache);
        let antwort = cache.lookup(&key);
        {
            let mut z = sperre(&self.counters);
            match antwort {
                Lookup::Hit(_) => z.denoise_hits += 1,
                Lookup::Miss(_) => z.denoise_misses += 1,
            }
        }
        let i = match antwort {
            Lookup::Hit(i) => {
                let Some((texture, view)) = cache.value(i) else {
                    unreachable!("Treffer ohne Eintrag")
                };
                return Ok(Some(Entrauscht {
                    texture: texture.clone(),
                    view: view.clone(),
                    fehlschlag: false,
                }));
            }
            Lookup::Miss(i) => i,
        };
        let size = key.size();
        let wiederverwenden = cache.key(i).is_some_and(|k| k.size() == size);
        let mut pool = sperre(&self.denoise_pool);
        let im_pool = pool.iter().position(|sc| sc.size == size);
        let (neu_textur, neu_satz) = if wiederverwenden && im_pool.is_some() {
            (None, None)
        } else {
            self.anlegen(gpu, || {
                let t = (!wiederverwenden).then(|| denoise_pass::denoised_textur(gpu, size));
                let sc = im_pool.is_none().then(|| Scratch::new(gpu, size));
                (t, sc)
            })?
        };
        // Zuletzt benutzter Puffersatz hinten, verdraengt wird vorne.
        match (neu_satz, im_pool) {
            (Some(sc), _) => {
                if pool.len() >= SCRATCH_POOL {
                    pool.remove(0);
                }
                pool.push(sc);
            }
            (None, Some(j)) => {
                let sc = pool.remove(j);
                pool.push(sc);
            }
            (None, None) => unreachable!("Puffersatz fehlt"),
        }
        drop(pool);
        let (texture, view) = match neu_textur {
            Some(tv) => tv,
            None => match cache.take(i) {
                Some((_, tv)) => tv,
                None => unreachable!("wiederverwendbarer Platz leer"),
            },
        };
        let Some(model) = p.noise.as_ref() else {
            unreachable!("DenoiseKey ohne Rauschmodell")
        };
        let levels = level_uniforms(model, size[0].max(size[1]), &p.adjustments);
        denoise_pass::schreibe_stufen(gpu, &self.denoise_levels, &levels);
        cache.store(i, key, (texture.clone(), view.clone()));
        Ok(Some(Entrauscht {
            texture,
            view,
            fehlschlag: true,
        }))
    }

    /// Zeichnet den Vorpass von `src` nach `ziel` auf (nach einem Fehlschlag
    /// in `entrauschen_suchen`, Puffersatz der Quellgroesse im Pool).
    #[allow(clippy::too_many_arguments)]
    fn entrauschen_aufzeichnen(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        src: &SourceTexture,
        ziel: &wgpu::TextureView,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
        eigen: Option<&Scratch>,
        nach_pass: &mut dyn FnMut(&mut wgpu::CommandEncoder, &'static str),
    ) -> Vec<&'static str> {
        let pipelines = self
            .denoise_pipelines
            .get_or_init(|| denoise_pass::pipelines(&gpu.device, &self.denoise_pipeline_layout));
        let pool = sperre(&self.denoise_pool);
        let sc = match eigen {
            Some(sc) => sc,
            None => match pool.iter().find(|sc| sc.size == [src.width, src.height]) {
                Some(sc) => sc,
                None => unreachable!("Puffersatz der Quellgroesse fehlt"),
            },
        };
        let res = denoise_pass::Ressourcen {
            bgl: &self.denoise_bgl,
            pipelines,
            levels: &self.denoise_levels,
            // 1x1 Rgba16Float (Masken-Platzhalter) fuer ungenutzte Bindungen.
            platzhalter: &self.effect_placeholder_view,
        };
        let labels = denoise_pass::encode(
            gpu,
            encoder,
            &res,
            &src.view,
            sc,
            ziel,
            timestamp_writes,
            nach_pass,
        );
        self.denoise_passes.fetch_add(1, Ordering::Relaxed);
        labels
    }

    /// `check_lost`; bei Verlust auch die Caches leeren.
    fn verlust_pruefen(&self, gpu: &Gpu) -> Result<(), GpuError> {
        gpu.check_lost().inspect_err(|_| self.invalidate_caches())
    }

    /// Nur Tests/Bench: aufgezeichnete Detail-Cache-Paesse seit `new`.
    #[doc(hidden)]
    pub fn __detail_passes(&self) -> u64 {
        self.detail_passes.load(Ordering::Relaxed)
    }

    /// Nur Tests: belegte Eintraege des Detail-Caches.
    #[doc(hidden)]
    pub fn __detail_cache_entries(&self) -> usize {
        sperre(&self.detail_cache).len()
    }

    /// Nur Tests: `anisotropy_clamp` und `mipmap_filter` des Develop-Samplers.
    #[doc(hidden)]
    pub fn __sampler_desc(&self) -> (u16, wgpu::MipmapFilterMode) {
        self.sampler_desc
    }

    /// Nur Tests: liest den Detail-Cache zur Quellgroesse `size` (juengster
    /// Eintrag; Textur `detail_cache_size(size)` mit Rand) als f32 zurueck,
    /// Zeilen von oben. `None` ohne Eintrag oder
    /// bei einem Fehler. Wartet auf die GPU.
    #[doc(hidden)]
    pub fn __read_detail_cache(&self, gpu: &Gpu, size: [u32; 2]) -> Option<Vec<[f32; 4]>> {
        let texture = sperre(&self.detail_cache).newest_of_size(size)?.0.clone();
        let bytes = lies_textur(gpu, &texture, 16)?;
        Some(
            bytes
                .as_chunks::<16>()
                .0
                .iter()
                .map(|t| {
                    std::array::from_fn(|c| {
                        f32::from_le_bytes([t[4 * c], t[4 * c + 1], t[4 * c + 2], t[4 * c + 3]])
                    })
                })
                .collect(),
        )
    }

    /// Sicht des Detail-Caches fuer `key` (Bindung 9) und, bei einem
    /// Fehlschlag, das Ziel des Detail-Passes. Ohne Schluessel der
    /// Platzhalter. Eine verdraengte Textur gleicher Groesse wird
    /// wiederverwendet, sonst wird im OOM-Bereich angelegt (Review r1
    /// GPU-1); scheitert das, kommt `OutOfMemory` und der Platz bleibt leer.
    fn detail_wirkung(
        &self,
        gpu: &Gpu,
        key: Option<DetailKey>,
    ) -> Result<(wgpu::TextureView, Option<wgpu::TextureView>), GpuError> {
        use crate::lru::CacheKey;
        let Some(key) = key else {
            return Ok((self.detail_placeholder_view.clone(), None));
        };
        detail_textur_pruefen(gpu, key.size())?;
        let mut cache = sperre(&self.detail_cache);
        let antwort = cache.lookup(&key);
        {
            let mut z = sperre(&self.counters);
            match antwort {
                Lookup::Hit(_) => z.detail_hits += 1,
                Lookup::Miss(_) => z.detail_misses += 1,
            }
        }
        match antwort {
            Lookup::Hit(i) => match cache.value(i) {
                Some((_, view)) => Ok((view.clone(), None)),
                None => unreachable!("Treffer ohne Eintrag"),
            },
            Lookup::Miss(i) => {
                let (texture, view) = match cache.take(i) {
                    Some((alt, wert)) if alt.size() == key.size() => wert,
                    _ => self.anlegen(gpu, || detail_textur(gpu, key.size()))?,
                };
                cache.store(i, key, (texture, view.clone()));
                Ok((view.clone(), Some(view)))
            }
        }
    }

    /// Nur Tests/Bench: aufgezeichnete Masken-Paesse seit `new`.
    #[doc(hidden)]
    pub fn __mask_passes(&self) -> u64 {
        self.mask_passes.load(Ordering::Relaxed)
    }

    /// Nur Tests: belegte Eintraege des Masken-Caches.
    #[doc(hidden)]
    pub fn __mask_effect_entries(&self) -> usize {
        sperre(&self.mask_cache).len()
    }

    /// Nur Tests: Passes im Zeitbereich des letzten `render_timed`.
    #[doc(hidden)]
    pub fn __last_pass_labels(&self) -> Vec<&'static str> {
        sperre(&self.last_pass_labels).clone()
    }

    /// Nur Tests: liest die Masken-Wirkungs-Textur der Groesse `size`
    /// (juengster Eintrag) als f32 zurueck, Zeilen von oben. `None` ohne
    /// Eintrag oder bei einem Fehler. Wartet auf die GPU.
    #[doc(hidden)]
    pub fn __read_mask_effect(&self, gpu: &Gpu, size: [u32; 2]) -> Option<Vec<[f32; 4]>> {
        let texture = sperre(&self.mask_cache).newest_of_size(size)?.0.clone();
        let bytes = lies_textur(gpu, &texture, 8)?;
        Some(
            bytes
                .as_chunks::<8>()
                .0
                .iter()
                .map(|t| {
                    std::array::from_fn(|c| {
                        half_to_f32(u16::from_le_bytes([t[2 * c], t[2 * c + 1]]))
                    })
                })
                .collect(),
        )
    }

    /// Sicht der Masken-Wirkung fuer `key` (Bindung 8) und, bei einem
    /// Fehlschlag, das Ziel des Masken-Passes. Ohne Schluessel der
    /// Platzhalter. Eine verdraengte Textur gleicher Groesse wird
    /// wiederverwendet (Maskenzug auf dem Drag-Proxy: keine Neuanlage je Frame).
    fn masken_wirkung(
        &self,
        gpu: &Gpu,
        key: Option<MaskEffectKey>,
    ) -> Result<(wgpu::TextureView, Option<wgpu::TextureView>), GpuError> {
        let Some(key) = key else {
            return Ok((self.effect_placeholder_view.clone(), None));
        };
        let mut cache = sperre(&self.mask_cache);
        let antwort = cache.lookup(&key);
        {
            let mut z = sperre(&self.counters);
            match antwort {
                Lookup::Hit(_) => z.mask_hits += 1,
                Lookup::Miss(_) => z.mask_misses += 1,
            }
        }
        match antwort {
            Lookup::Hit(i) => match cache.value(i) {
                Some((_, view)) => Ok((view.clone(), None)),
                None => unreachable!("Treffer ohne Eintrag"),
            },
            Lookup::Miss(i) => {
                let (texture, view) = match cache.take(i) {
                    Some((alt, wert)) if alt.size == key.size => wert,
                    _ => self.anlegen(gpu, || wirkungs_textur(gpu, key.size))?,
                };
                cache.store(i, key, (texture, view.clone()));
                Ok((view.clone(), Some(view)))
            }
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
    /// Mit Masken zeichnet der Aufruf vorher im selben Encoder den Masken-
    /// Pass auf, falls die Masken-Wirkung fuer Masken, UV-Matrix und `size`
    /// nicht im Cache liegt (Bypass: nie); mit Schaerfen/lokalem Kontrast
    /// davor den Detail-Cache-Pass, falls die Quelle nicht im Cache liegt.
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
        self.verlust_pruefen(gpu)?;
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("develop"),
            });
        let r = RenderRef::whole(src.width, src.height, size);
        self.encode(gpu, None, &mut encoder, src, p, target, &r, None, None)?;
        gpu.queue.submit([encoder.finish()]);
        Ok(())
    }

    /// Wie `render`, misst aber mit Zeitstempeln im naechsten freien Platz
    /// von `timer`: vom Anfang des ersten Vorpasses (Detail-Cache bzw.
    /// Masken-Pass, falls einer in diesem Frame laeuft, sonst des Develop-
    /// Passes) bis zum Ende des Develop-Passes.
    /// Sind alle Plaetze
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
        self.verlust_pruefen(gpu)?;
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("develop-timed"),
            });
        let platz = timer.freier_platz();
        let writes = platz.map(|i| timer.timestamp_writes(i));
        let r = RenderRef::whole(src.width, src.height, size);
        let passes = self.encode(gpu, None, &mut encoder, src, p, target, &r, writes, None)?;
        *sperre(&self.last_pass_labels) = if platz.is_some() { passes } else { Vec::new() };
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
        self.verlust_pruefen(gpu)?;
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
        self.encode(
            gpu,
            readback,
            &mut encoder,
            src,
            p,
            &view,
            &RenderRef::whole(src.width, src.height, [w, h]),
            None,
            None,
        )?;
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
    fn pipeline_fuer(
        &self,
        gpu: &Gpu,
        geo: &Geo,
        masks: &Masks,
        u: &Uniforms,
    ) -> wgpu::RenderPipeline {
        let wunsch = self
            .forced
            .unwrap_or_else(|| Variant::for_params(geo, masks, u));
        if self.lazy {
            self.lazy_bauen(gpu, wunsch);
        }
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

    /// `new_lazy`: baut die Variante `v` beim ersten Bedarf auf diesem
    /// Thread; ein Fehlschlag wird notiert und nicht wiederholt (dann Uber).
    fn lazy_bauen(&self, gpu: &Gpu, v: Variant) {
        if sperre(&self.pipelines)[v.index()].is_some() {
            return;
        }
        {
            let mut tried = sperre(&self.lazy_tried);
            if tried[v.index()] {
                return;
            }
            tried[v.index()] = true;
        }
        match baue_variante(
            &gpu.device,
            &self.pipeline_layout,
            &self.module,
            self.out_format,
            v,
        ) {
            Ok(p) => sperre(&self.pipelines)[v.index()] = Some(p),
            Err(e) => notiere(&self.notes, v, &e),
        }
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
    /// Bei einem Fehlschlag im Entrauschen-, Detail- bzw. Masken-Cache zuerst
    /// diese Paesse (in dieser Reihenfolge); Rueckgabe: Labels der
    /// aufgezeichneten Passes in Reihenfolge. Fehler nur aus der Anlage der
    /// Vorpass-Texturen (Entrauschen samt Puffersatz, Detail-Cache, Masken-
    /// Wirkung: `OutOfMemory`; Detail-Cache ueber dem Texturlimit:
    /// `TextureTooLarge`, Review r1 GPU-1/4). Dann ist nichts aufgezeichnet
    /// und Geo, Masken und Uniforms sind nicht beschrieben; im gecachten Pfad sind die Caches
    /// geleert (ein schon angelegter Eintrag waere ungerechnet).
    ///
    /// `r` (N8 Task 5): `src` ist das Fenster `r.window` der ganzen Quelle,
    /// `target` die Kachel `r.out_tile` (Groesse = Kachelgroesse) der ganzen
    /// Ausgabe. Gecachte Pfade rufen nur mit `RenderRef::whole`.
    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        gpu: &Gpu,
        readback: Option<&wgpu::RenderPipeline>,
        encoder: &mut wgpu::CommandEncoder,
        src: &SourceTexture,
        p: &DevelopParams,
        target: &wgpu::TextureView,
        r: &RenderRef,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
        mut frisch: Option<NachPass<'_>>,
    ) -> Result<Vec<&'static str>, GpuError> {
        // Entrauschen (N5 Task 6): nur mit aktivem Regler und Rauschmodell,
        // nie bei Bypass; vor allem anderen, damit eine gescheiterte Anlage
        // keinen anderen Cache veraendert. `frisch` (N6 `render_uncached`):
        // alle Vorpass-Texturen nur fuer diesen Render, kein Cache.
        let denoise_key = DenoiseKey::new(p, src);
        let detail_input = denoise_key.clone();
        let detail_key = DetailKey::new(p, src, detail_input.as_ref());
        let size = [r.out_tile[2], r.out_tile[3]];
        // UV-Matrix und Seitenverhaeltnis der ganzen Ausgabe/Quelle, Fenster
        // ueber `src_win` (Identitaet ohne Fenster: bytegleich N7).
        let geo = Geo::for_ref(p, r);
        let masks = pack_masks(&p.masks);
        // Bypass liest keine Masken: kein Pass, Cache bleibt.
        let key = (!p.bypass)
            .then(|| MaskEffectKey::new(&geo, &masks, size))
            .flatten();
        let (masken_an, detail_an) = (key.is_some(), detail_key.is_some());
        let (entrauscht, eigen_satz, ((wirkung, masken_ziel), (detail, detail_ziel))) =
            if frisch.is_some() {
                let f = self.frisch_anlegen(
                    gpu,
                    p,
                    r.src_long_edge(),
                    denoise_key,
                    detail_key.as_ref(),
                    key.as_ref(),
                )?;
                let w = match f.wirkung {
                    Some(v) => (v.clone(), Some(v)),
                    None => (self.effect_placeholder_view.clone(), None),
                };
                let d = match f.detail {
                    Some(v) => (v.clone(), Some(v)),
                    None => (self.detail_placeholder_view.clone(), None),
                };
                (f.entrauscht, f.satz, (w, d))
            } else {
                // Texturlimit des Detail-Caches vor jeder Anlage (Review r2
                // GPU-3): sonst wuerden Entrauschen und Masken-Wirkung erst
                // angelegt und gespeichert, dann verworfen.
                if let Some(k) = &detail_key {
                    use crate::lru::CacheKey;
                    detail_textur_pruefen(gpu, k.size())?;
                }
                // Alle Anlagen vor dem ersten Schreiben; scheitert eine, sind
                // die Caches geleert (Review r1 GPU-1), ausser beim
                // Texturlimit: das laesst gueltige Eintraege stehen.
                let gecacht = self.entrauschen_suchen(gpu, p, denoise_key).and_then(|e| {
                    let w = self.masken_wirkung(gpu, key)?;
                    let d = self.detail_wirkung(gpu, detail_key)?;
                    Ok((e, w, d))
                });
                match gecacht {
                    Ok((e, w, d)) => (e, None, (w, d)),
                    Err(e) => {
                        if !matches!(e, GpuError::TextureTooLarge { .. }) {
                            self.invalidate_caches();
                        }
                        return Err(e);
                    }
                }
            };
        self.upload_geo_masks(gpu, &geo, &masks);
        // Detail-Cache (N5 Task 3): nur mit Schaerfen/lokalem Kontrast, nie
        // bei Bypass; Schluessel = Eingang (Quell-ID bzw. `denoised`) + Groesse.
        // Schalter fuer Develop (E3 a): Bindung 8 bzw. 9 ist ein Cache-Eintrag.
        let uniforms = Uniforms::new(p)
            .mit_masken_wirkung(masken_an)
            .mit_detail_cache(detail_an);
        gpu.queue
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));
        let pipeline = match readback {
            Some(r) => {
                self.last_variant
                    .store(Variant::UBER.index(), Ordering::Relaxed);
                r.clone()
            }
            None => self.pipeline_fuer(gpu, &geo, &masks, &uniforms),
        };
        gpu.queue.write_buffer(
            &self.hsl_lut,
            0,
            bytemuck::bytes_of(&HslLut::new(&uniforms)),
        );
        self.upload_curve_lut(gpu, &p.adjustments);
        let src_px = u64::from(src.width) * u64::from(src.height);
        let ziel_px = u64::from(size[0]) * u64::from(size[1]);
        let entrauschen_neu = entrauscht.as_ref().is_some_and(|e| e.fehlschlag);
        let (mut ts_vorpass, ts_develop) = zeitstempel_teilen(
            timestamp_writes,
            entrauschen_neu || masken_ziel.is_some() || detail_ziel.is_some(),
        );
        let mut labels = Vec::with_capacity(2 * DENOISE_LEVELS + 4);
        // Entrauschen zuerst (Plan Task 6): Quelle -> `denoised`.
        if let Some(e) = entrauscht.as_ref().filter(|e| e.fehlschlag) {
            let mut nach = |enc: &mut wgpu::CommandEncoder, label: &'static str| {
                if let Some(f) = frisch.as_mut() {
                    f(enc, PassKind::aus_denoise_label(label), src_px);
                }
            };
            labels.extend(self.entrauschen_aufzeichnen(
                gpu,
                encoder,
                src,
                &e.view,
                ts_vorpass.take(),
                eigen_satz.as_ref(),
                &mut nach,
            ));
        }
        // Eingang von Detail-Cache und Develop-Bindung 1.
        let eingang = entrauscht.as_ref().map_or(&src.view, |e| &e.view);
        // Detail-Cache vor dem Masken-Pass (Plan Task 3), aus dem Eingang.
        if let Some(ziel) = detail_ziel {
            let dp = self
                .detail_pipeline
                .get_or_init(|| detail_pipeline(&gpu.device, &self.detail_pipeline_layout));
            let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("detail-cache-bg"),
                layout: &self.detail_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(eingang),
                }],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("detail-cache"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &ziel,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: ts_vorpass.take(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(dp);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            self.detail_passes.fetch_add(1, Ordering::Relaxed);
            labels.push("detail-cache");
            if let Some(f) = frisch.as_mut() {
                let [w, h] = detail_cache_size([src.width, src.height]);
                f(encoder, PassKind::DetailCache, u64::from(w) * u64::from(h));
            }
        }
        if let Some(ziel) = masken_ziel {
            let mp = self
                .mask_pipeline
                .get_or_init(|| masken_pipeline(&gpu.device, &self.mask_pipeline_layout));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mask-effect"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &ziel,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: ts_vorpass.take(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(mp);
            pass.set_bind_group(0, &self.mask_bind_group, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            self.mask_passes.fetch_add(1, Ordering::Relaxed);
            labels.push("mask-effect");
            if let Some(f) = frisch.as_mut() {
                f(encoder, PassKind::MaskEffect, ziel_px);
            }
        }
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
                    resource: wgpu::BindingResource::TextureView(eingang),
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
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(&wirkung),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(&detail),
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
            timestamp_writes: ts_develop,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        labels.push("develop");
        if let Some(f) = frisch.as_mut() {
            f(encoder, PassKind::Develop, ziel_px);
        }
        Ok(labels)
    }

    /// `render_uncached`: legt `denoised` samt Puffersatz, Detail-Cache und
    /// Masken-Wirkung nur fuer diesen Render an (in einem `OutOfMemory`-
    /// Bereich), Caches, Pool und Zaehler bleiben unberuehrt. Schreibt die
    /// Stufen-Uniforms fuer `denoised` mit der langen Kante `long_edge` der
    /// ganzen Quelle (N8 Task 5: nie die des Fensters).
    fn frisch_anlegen(
        &self,
        gpu: &Gpu,
        p: &DevelopParams,
        long_edge: u32,
        denoise: Option<DenoiseKey>,
        detail: Option<&DetailKey>,
        maske: Option<&MaskEffectKey>,
    ) -> Result<Frisch, GpuError> {
        use crate::lru::CacheKey;
        if let Some(k) = detail {
            detail_textur_pruefen(gpu, k.size())?;
        }
        let (dn, dt, mw) = self.anlegen(gpu, || {
            let dn = denoise.as_ref().map(|k| {
                let size = k.size();
                (
                    denoise_pass::denoised_textur(gpu, size),
                    Scratch::new(gpu, size),
                )
            });
            let dt = detail.map(|k| detail_textur(gpu, k.size()));
            let mw = maske.map(|k| wirkungs_textur(gpu, k.size));
            (dn, dt, mw)
        })?;
        let (entrauscht, satz) = match (dn, denoise) {
            (Some(((texture, view), sc)), Some(_)) => {
                let Some(model) = p.noise.as_ref() else {
                    unreachable!("DenoiseKey ohne Rauschmodell")
                };
                let levels = level_uniforms(model, long_edge, &p.adjustments);
                denoise_pass::schreibe_stufen(gpu, &self.denoise_levels, &levels);
                (
                    Some(Entrauscht {
                        texture,
                        view,
                        fehlschlag: true,
                    }),
                    Some(sc),
                )
            }
            _ => (None, None),
        };
        Ok(Frisch {
            entrauscht,
            satz,
            detail: dt.map(|(_, v)| v),
            wirkung: mw.map(|(_, v)| v),
        })
    }

    /// Rendert `p` aus `src` in eine neue Textur der Groesse `target`
    /// (Ausgabeformat aus `new`, `RENDER_ATTACHMENT | TEXTURE_BINDING |
    /// COPY_SRC`) fuer Vorschaubilder (N6, Ruling 4 / A51): Entrauschen,
    /// Detail-Cache und Masken-Wirkung entstehen nur fuer diesen Render,
    /// keiner der drei Caches (und kein Treffer-/Fehlschlag-Zaehler) aendert
    /// sich. Je Pass ein Command-Buffer in N5-`encode`-Reihenfolge
    /// (Entrauschen je Stufe → Detail → Masken-Wirkung → Develop), jeweils an
    /// `encoders` mit der vorhergesagten GPU-Zeit in ms (`predict_pass_ms`);
    /// gibt `encoders` die gemessene Zeit zurueck, fliesst sie in die
    /// Vorhersage ein. Der Aufrufer reicht die Buffer in Reihenfolge ein
    /// (`GpuScheduler::submit_background` bzw. direkt `queue.submit`).
    /// = `render_uncached_ref` mit `RenderRef::whole`.
    pub fn render_uncached(
        &self,
        gpu: &Gpu,
        src: &SourceTexture,
        params: &DevelopParams,
        target: [u32; 2],
        encoders: &mut dyn FnMut(wgpu::CommandBuffer, f64) -> Option<f64>,
    ) -> Result<wgpu::Texture, GpuError> {
        let r = RenderRef::whole(src.width, src.height, target);
        self.render_uncached_ref(gpu, src, params, r, encoders)
    }

    /// Wie `render_uncached`, aber fuer eine Kachel (N8 Task 5, Export):
    /// `src` ist der Ausschnitt `r.window` der ganzen Quelle `r.src_size`
    /// (Textur genau `window.wh`), die Rueckgabe die Kachel `r.out_tile` der
    /// ganzen Ausgabe `r.out_size` (Textur `out_tile.wh`). Aufloesungs-
    /// abhaengiges aus dem Ganzen: Entrauschen-Stufen aus der langen Kante
    /// von `src_size`, UV-Matrix der ganzen Ausgabe mal Kachel-UV ->
    /// Ausgabe-UV, Seitenverhaeltnis der ganzen Quelle. Entrauschen und
    /// Detail-Cache laufen auf dem Fenster (Nachbarschaften in Quelltexeln).
    /// Das Fenster muss alle Lesepunkte der Kachel mit Rand umschliessen:
    /// Bild der Kachel in der Quelle unter UV-Matrix und Linse
    /// (Verzeichnung, TCA; Crop und Winkel verschieben und drehen es), plus
    /// mindestens 64 Texel, damit die Filter innen wie im Ganzen rechnen; bei
    /// Identitaets-Geometrie ist das Kachel + 64 (`export::source_window`).
    /// Fehler `BadRenderRef`, wenn Fenster oder Kachel nicht passen oder bei
    /// Teil-Fenster bzw. Teil-Kachel `out_size` nicht
    /// `output_size(src_size, params)` ist (die Kachelmatrix verzerrte sonst
    /// still).
    pub fn render_uncached_ref(
        &self,
        gpu: &Gpu,
        src: &SourceTexture,
        params: &DevelopParams,
        r: RenderRef,
        encoders: &mut dyn FnMut(wgpu::CommandBuffer, f64) -> Option<f64>,
    ) -> Result<wgpu::Texture, GpuError> {
        self.verlust_pruefen(gpu)?;
        let target = [r.out_tile[2], r.out_tile[3]];
        if target[0] == 0 || target[1] == 0 {
            return Err(GpuError::EmptyImage);
        }
        r.check().map_err(GpuError::BadRenderRef)?;
        if !(r.window_is_whole() && r.tile_is_whole()) {
            let soll = output_size(r.src_size[0], r.src_size[1], params);
            if r.out_size != soll {
                return Err(GpuError::BadRenderRef(format!(
                    "Ausgabe {:?} ist nicht output_size {:?} der Quelle",
                    r.out_size, soll
                )));
            }
        }
        if [r.window[2], r.window[3]] != [src.width, src.height] {
            return Err(GpuError::BadRenderRef(format!(
                "Fenster {:?} passt nicht zur Textur {}x{}",
                r.window, src.width, src.height
            )));
        }
        let bereich = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("develop-uncached"),
            size: wgpu::Extent3d {
                width: target[0],
                height: target[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.out_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        if let Some(e) = pollster::block_on(bereich.pop()) {
            return Err(GpuError::OutOfMemory(e.to_string()));
        }
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let neuer_encoder = || {
            gpu.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("develop-uncached"),
                })
        };
        let mut encoder = neuer_encoder();
        let mut nach = |enc: &mut wgpu::CommandEncoder, pass: PassKind, px: u64| {
            let fertig = std::mem::replace(enc, neuer_encoder());
            let vorhergesagt = self.predict_pass_ms(pass, px);
            if let Some(ms) = encoders(fertig.finish(), vorhergesagt) {
                self.record_pass_ms(pass, px, ms);
            }
        };
        self.encode(
            gpu,
            None,
            &mut encoder,
            src,
            params,
            &view,
            &r,
            None,
            Some(&mut nach),
        )?;
        Ok(tex)
    }
}

impl Developer {
    /// Schaerfe-Overlay (N7 Task 7b, Pass `sharpness-overlay`): zeichnet die
    /// Messung `tex` in der Darstellung `mode` in eine neue RGBA8-Textur
    /// (`OVERLAY_FORMAT`, vormultipliziertes Alpha, sRGB-kodiert; Usage
    /// `RENDER_ATTACHMENT | TEXTURE_BINDING | COPY_SRC`) in der Groesse
    /// `r.out_tile`. Geometrie wie `render_uncached_ref`: `Geo::for_ref(params,
    /// r)` (UV-Matrix der ganzen Ausgabe, bei einer Kachel mal Kachel-UV,
    /// Verzeichnung ueber `lens_uv`, TCA nicht). `r.window` und `r.src_size`
    /// bestimmen nur die Geometrie; welche Kanten gelesen werden, sagt
    /// `tex` (`edges_window`, `with_tile_edges`). Quell-UV ausserhalb der
    /// Quelle bleibt durchsichtig. Ein Command-Buffer an `encoders` mit der
    /// vorhergesagten GPU-Zeit (Zeitmess-Haken wie bei `render_uncached_ref`;
    /// die Rueckgabe wird nicht in `predict_pass_ms` verrechnet). Uniforms
    /// liegen in eigenen Puffern je Aufruf, ein spaeter eingereichter Buffer
    /// sieht also seine eigenen Werte.
    /// Fehler `BadRenderRef` wie `render_uncached_ref` (Kachel ausserhalb
    /// oder bei Teil-Kachel `out_size` nicht `output_size(src_size, params)`).
    pub fn render_sharpness_overlay(
        &self,
        gpu: &Gpu,
        tex: &SharpnessTextures,
        params: &DevelopParams,
        r: RenderRef,
        mode: OverlayMode,
        encoders: &mut dyn FnMut(wgpu::CommandBuffer, f64) -> Option<f64>,
    ) -> Result<wgpu::Texture, GpuError> {
        self.render_sharpness_overlay_into(gpu, tex, params, r, mode, None, encoders)
    }

    /// Wie `render_sharpness_overlay`, zeichnet aber in `reuse`, wenn dessen
    /// Groesse und Format passen, sonst in eine neue Textur (N7 Task 16,
    /// Optimierungsrunde: wie der Spike keine Textur und keine Bindungsgruppe
    /// je Pass; auf UHD 630 brachte das allein nur ~0,05 ms, der Rest kam aus
    /// dem Shader). Liefert die beschriebene Textur (bei Wiederverwendung
    /// dieselbe).
    #[allow(clippy::too_many_arguments)]
    pub fn render_sharpness_overlay_into(
        &self,
        gpu: &Gpu,
        tex: &SharpnessTextures,
        params: &DevelopParams,
        r: RenderRef,
        mode: OverlayMode,
        reuse: Option<&wgpu::Texture>,
        encoders: &mut dyn FnMut(wgpu::CommandBuffer, f64) -> Option<f64>,
    ) -> Result<wgpu::Texture, GpuError> {
        self.verlust_pruefen(gpu)?;
        let target = [r.out_tile[2], r.out_tile[3]];
        if target[0] == 0 || target[1] == 0 {
            return Err(GpuError::EmptyImage);
        }
        r.check().map_err(GpuError::BadRenderRef)?;
        if !r.tile_is_whole() {
            let soll = output_size(r.src_size[0], r.src_size[1], params);
            if r.out_size != soll {
                return Err(GpuError::BadRenderRef(format!(
                    "Ausgabe {:?} ist nicht output_size {:?} der Quelle",
                    r.out_size, soll
                )));
            }
        }
        let device = &gpu.device;
        let pipes = self.overlay.get_or_init(|| OverlayPipelines::new(device));
        let out = match reuse.filter(|t| {
            [t.width(), t.height()] == target
                && t.format() == OVERLAY_FORMAT
                && t.usage().contains(OVERLAY_USAGE)
        }) {
            Some(t) => t.clone(),
            None => {
                let bereich = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                let t = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(OVERLAY_LABEL),
                    size: wgpu::Extent3d {
                        width: target[0],
                        height: target[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: OVERLAY_FORMAT,
                    usage: OVERLAY_USAGE,
                    view_formats: &[],
                });
                if let Some(e) = pollster::block_on(bereich.pop()) {
                    return Err(GpuError::OutOfMemory(e.to_string()));
                }
                t
            }
        };
        let view = out.create_view(&wgpu::TextureViewDescriptor::default());
        let geo = Geo::for_ref(params, &r);
        let ov = tex.uniform();
        let bind_group = self.overlay_bind_group(device, pipes, tex, &geo, &ov);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some(OVERLAY_LABEL),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(OVERLAY_LABEL),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipes.for_mode(mode));
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        let px = u64::from(target[0]) * u64::from(target[1]);
        let _ = encoders(encoder.finish(), predict_ms(px));
        Ok(out)
    }

    /// Bindungsgruppe des Overlays aus dem Cache bzw. neu (Uniform-Puffer
    /// mit festem Inhalt, gehoeren zur Gruppe).
    fn overlay_bind_group(
        &self,
        device: &wgpu::Device,
        pipes: &OverlayPipelines,
        tex: &SharpnessTextures,
        geo: &Geo,
        ov: &crate::sharpness_overlay::OvUniform,
    ) -> wgpu::BindGroup {
        let mut uniforms = bytemuck::bytes_of(geo).to_vec();
        uniforms.extend_from_slice(bytemuck::bytes_of(ov));
        let mut cache = sperre(&self.overlay_bgs);
        if let Some(e) = cache.iter().find(|e| {
            &e.edges == tex.edges_view() && &e.heat == tex.heat_view() && e.uniforms == uniforms
        }) {
            return e.bind_group.clone();
        }
        let geo_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sharpness-overlay-geo"),
            contents: bytemuck::bytes_of(geo),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let ov_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sharpness-overlay-ov"),
            contents: bytemuck::bytes_of(ov),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sharpness-overlay-bg"),
            layout: &pipes.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: geo_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: ov_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(tex.edges_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: wgpu::BindingResource::TextureView(tex.heat_view()),
                },
            ],
        });
        if cache.len() >= OVERLAY_BG_CAP {
            cache.pop_front();
        }
        cache.push_back(OverlayBg {
            edges: tex.edges_view().clone(),
            heat: tex.heat_view().clone(),
            uniforms,
            bind_group: bind_group.clone(),
        });
        bind_group
    }

    /// Testhaken: Eintraege im Overlay-Bindungsgruppen-Cache.
    #[doc(hidden)]
    pub fn __overlay_bind_groups(&self) -> usize {
        sperre(&self.overlay_bgs).len()
    }
}

/// Vorpass-Texturen eines `render_uncached` (`frisch_anlegen`).
struct Frisch {
    entrauscht: Option<Entrauscht>,
    satz: Option<Scratch>,
    detail: Option<wgpu::TextureView>,
    wirkung: Option<wgpu::TextureView>,
}

/// `denoised` eines Renders (`Developer::entrauschen_suchen`).
struct Entrauscht {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// `true`: neu angelegt bzw. neuer Schluessel, die Paesse muessen laufen.
    fehlschlag: bool,
}

/// Nur Test-Readbacks: `Rgba16Float`-Textur als f32, Zeilen von oben.
fn lies_half(gpu: &Gpu, texture: &wgpu::Texture) -> Option<Vec<[f32; 4]>> {
    let bytes = lies_textur(gpu, texture, 8)?;
    Some(
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|t| {
                std::array::from_fn(|c| half_to_f32(u16::from_le_bytes([t[2 * c], t[2 * c + 1]])))
            })
            .collect(),
    )
}

/// Test-/Selbsttest-Readback (N7 Task 16, Kachel-Hash): `lies_textur`.
#[doc(hidden)]
pub fn __read_texture(gpu: &Gpu, texture: &wgpu::Texture, texel: u32) -> Option<Vec<u8>> {
    lies_textur(gpu, texture, texel)
}

/// Nur Test-Readbacks: kopiert `texture` (Mip 0, `texel` Byte je Texel) in
/// einen abbildbaren Puffer und liefert die Bytes zeilenweise ohne Polster.
/// `None` bei einem Fehler. Wartet auf die GPU.
fn lies_textur(gpu: &Gpu, texture: &wgpu::Texture, texel: u32) -> Option<Vec<u8>> {
    let (w, h) = (texture.width(), texture.height());
    let row = w * texel;
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cache-readback"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cache-readback"),
        });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        texture.size(),
    );
    let submission = gpu.queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    let (tx, rx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let poll = gpu.device.poll(wgpu::PollType::Wait {
        submission_index: Some(submission),
        timeout: Some(READBACK_TIMEOUT),
    });
    __warte_auf_abbildung(poll, &rx, READBACK_TIMEOUT).ok()?;
    let mapped = slice.get_mapped_range().ok()?;
    let mut out = Vec::with_capacity((row * h) as usize);
    for y in 0..h as usize {
        let start = y * padded as usize;
        out.extend_from_slice(&mapped[start..start + row as usize]);
    }
    drop(mapped);
    buffer.unmap();
    Some(out)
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

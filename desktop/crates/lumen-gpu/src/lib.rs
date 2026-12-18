//! GPU-Entwicklung fuer Lumen Desktop ueber wgpu.
//!
//! WGSL-Port des Fragment-Shaders aus `frontend/src/editor/shaders.ts`.
//! Eingang ist `lumen_core::adjustments::Adjustments` ueber `DevelopParams`;
//! seit N5 Task 9 kann das WGSL alle Stufen (die Tonkurve ist Stufe 7c ueber
//! eine LUT-Textur, die Lichterrettung seit N5 Task 2 Stufe 7c2; das
//! Starlet-Entrauschen ersetzt den Web-Bilateral). Schalter stehen im
//! Bitfeld `Uniforms::flags` (`flag::*`).
//! `HistogramPass` zaehlt die Ausgabetextur per Compute-Shader,
//! `GpuTimer` misst die GPU-Zeit des Develop-Passes (`core_p95`),
//! `ReadbackPass` liest Ausgabe oder ein Texel asynchron zurueck (Auto-Ton/WB,
//! Pipette). `DevelopParams::bypass` zeigt das Original (Ausgabe = Quelle).
//! `frame_sets` haelt die N4-Frame-Sets `FRAME_EDIT` und `heavy` fuer
//! `lumen-bench` und `LUMEN_DIAG=frames`. Geometrie (Crop, Winkel, Linse)
//! und lokale Masken gehen als eigene Uniform-Puffer `Geo` (Bindung 5) und
//! `Masks` (Bindung 6, `pack_masks`) in den Shader; `Variant` waehlt je
//! Render die spezifischste fertige Pipeline (`MASK_STAGE`, `TCA_STAGE`,
//! `LENS_STAGE`); `Developer::new` baut nur die Uber-Variante sofort, die
//! uebrigen der Thread `lumen-pipelines`. Bindung 7 (`mask_raster`) ist die reservierte
//! Raster-Naht fuer spaetere KI-Masken (Platzhalter, nicht gelesen).
//! Seit N4 Task 10 (Manuel E2 = A) rechnet ein eigener Masken-Pass die
//! gemeinsame Wirkung der Masken in eine gecachte `Rgba16Float`-Textur
//! (`mask_effect`), die Develop an Bindung 8 liest. Seit N5 Task 3 schreibt
//! der Pass `detail-cache` je Quelle `avg4` und `gauss5x5(Y)` in einen
//! gecachten `Rgba32Float`-Detail-Cache (`detail`, Bindung 9) fuer Schaerfen
//! (7d) und lokalen Kontrast (7e); beide Caches teilen den LRU aus `lru`.
//! Seit N5 Task 5 schaetzt `denoise::estimate_noise` auf der CPU das
//! Rauschmodell (`NoiseModel`, sigma je Helligkeitsklasse und Kanal) fuer das
//! Starlet-Entrauschen; `DevelopParams::noise` traegt es in den Render.
//! Seit N5 Task 6 rechnet der gecachte Vorpass `denoise-*` (`denoise_pass`,
//! `shaders/denoise.wgsl`, elf Fragment-Paesse) die Quelle in `denoised`, das
//! die Quelle an Develop-Bindung 1 und im Detail-Cache ersetzt (nicht bei
//! Bypass).
//! Seit N8 Task 6 rendert `ExportRenderer` (`export`) ganze Bilder in
//! Kacheln mit Quellfenster und 16-bit-Readback ueber den `GpuScheduler`.
//! Seit N7 Task 2 gibt `Developer::evict_source` die Entrauschen- und
//! Detail-Cache-Eintraege einer Quelle frei (Lupe im Zoom); die
//! quellunabhaengige Masken-Wirkung bleibt.
//! Seit N7 Task 7a misst `sharpness::measure` (CPU, rein) auf dem vollen
//! Decode Kanten und Heatmap fuer das Schaerfe-Overlay der Lupe;
//! `measure_tile` liefert die Kantenmaske einer Zoom-Kachel.
//! Seit N7 Task 7b zeichnet `Developer::render_sharpness_overlay` (Pass
//! `sharpness-overlay`, `shaders/sharpness_overlay.wgsl`) die Messung aus
//! `SharpnessTextures` als Kanten oder Heatmap mit der Develop-Geometrie;
//! die Linsenabbildung `lens_uv` liegt dafuer in `shared.wgsl`.

pub mod adapter;
pub mod denoise;
mod denoise_pass;
mod detail;
mod device;
mod error;
mod export;
pub mod frame_sets;
mod half;
mod histogram;
mod lru;
mod mask_effect;
mod masks;
mod params;
mod pipeline;
mod readback;
pub mod sched;
pub mod shader;
pub mod sharpness;
mod sharpness_overlay;
pub mod thumb;
mod timer;
mod variant;

pub use adapter::{AdapterSummary, is_software_adapter};
pub use denoise::{
    DENOISE_FORMAT, DENOISE_LEVELS, MIN_CLASS_SAMPLES, NOISE_CLASSES, NoiseModel, class_of,
    estimate_noise, starlet_guide_factors, starlet_noise_factors,
};
pub use detail::{DETAIL_BORDER, DETAIL_CACHE_FORMAT, DetailFilter, detail_cache_size};
pub use device::{
    __last_upload_phases, __quelltexel, Gpu, OPTIONAL_FEATURES, SourceTexture, TIMER_FEATURES,
};
pub use error::GpuError;
pub use export::{
    EXPORT_FORMAT, EXPORT_NOISE_STRIDE, EXPORT_TILE_BORDER, EXPORT_TILE_MIN, EXPORT_TILE_START,
    ExportRenderer, ExportStats, WINDOW_SAMPLE_STEP, half_to_u16, source_window,
};
pub use half::__upload_per_f16c;
pub use histogram::{GPU_HISTOGRAM_BINS, GPU_HISTOGRAM_BYTES, GpuHistogram, HistogramPass};
pub use mask_effect::{MASK_EFFECT_ENTRIES, MASK_EFFECT_FORMAT};
pub use masks::{LINEAR_BASE, MASK_SLOTS, MaskSlot, Masks, RADIAL_BASE, RASTER_BASE, pack_masks};
pub use params::{
    DevelopParams, Geo, Geometry, HSL_CENTERS, HSL_LUT_SIZE, HslLut, RenderRef, SRC_WIN_IDENTITY,
    STAGE_THRESHOLD, Uniforms, denoise_active, detail_active, flag, output_size,
};
pub use pipeline::{
    __build_denoise_pipelines, __build_detail_cache_pipeline, __build_mask_effect_pipeline,
    __read_texture, __warte_auf_abbildung, CacheCounters, Developer, PassKind, PipelineGate,
    READBACK_TIMEOUT,
};
pub use readback::{ReadbackData, ReadbackPass};
pub use sched::{Admit, GpuScheduler, MAX_BG_SUBMIT_MS, PAUSE_AFTER_INTERACTION_MS, SchedClock};
pub use sharpness::{
    EDGE_MIN, EDGE_RAND, HEAT_BLOCK_PX, HEAT_HI, HEAT_LO, HEAT_NO_STRUCTURE, K_EDGE,
    MIN_EDGE_FRACTION, SIGMA_FLOOR, SOBEL_NOISE_GAIN, SharpnessMap, Thresholds, edge_code,
};
pub use sharpness_overlay::{
    CIVIDIS, EDGE_RAND_ALPHA, EDGE_RGB, HEAT_ALPHA, NO_STRUCTURE_ALPHA, NO_STRUCTURE_GRAY,
    OVERLAY_FORMAT, OVERLAY_LABEL, OverlayMode, SharpnessTextures, TileEdges,
};
pub use thumb::{ThumbJob, ThumbOutput, ThumbRenderer};
pub use timer::{CORE_WINDOW, CoreWindow, GpuTimer, p95_nearest_rank};
pub use variant::Variant;

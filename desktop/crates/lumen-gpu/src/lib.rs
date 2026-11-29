//! GPU-Entwicklung fuer Lumen Desktop ueber wgpu.
//!
//! WGSL-Port des Fragment-Shaders aus `frontend/src/editor/shaders.ts`.
//! Eingang ist `lumen_core::adjustments::Adjustments` ueber `DevelopParams`;
//! welche Stufen das WGSL noch nicht kann, sagt `pending_stages`.
//! `HistogramPass` zaehlt die Ausgabetextur per Compute-Shader.

mod device;
mod error;
mod half;
mod histogram;
mod params;
mod pipeline;
pub mod shader;

pub use device::{Gpu, SourceTexture};
pub use error::GpuError;
pub use histogram::{GPU_HISTOGRAM_BINS, GPU_HISTOGRAM_BYTES, GpuHistogram, HistogramPass};
pub use params::{DevelopParams, PendingStage, Uniforms, pending_stages};
pub use pipeline::Developer;

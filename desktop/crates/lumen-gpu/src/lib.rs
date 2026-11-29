//! GPU-Entwicklung fuer Lumen Desktop ueber wgpu.
//!
//! WGSL-Port des Fragment-Shaders aus `frontend/src/editor/shaders.ts`.
//! Eingang ist `lumen_core::adjustments::Adjustments` ueber `DevelopParams`;
//! welche Stufen das WGSL noch nicht kann, sagt `pending_stages`.

mod device;
mod error;
mod half;
mod params;
mod pipeline;
pub mod shader;

pub use device::{Gpu, SourceTexture};
pub use error::GpuError;
pub use params::{DevelopParams, PendingStage, Uniforms, pending_stages};
pub use pipeline::Developer;

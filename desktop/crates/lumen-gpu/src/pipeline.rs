//! Render-Pipeline fuer `develop.wgsl`.

use std::sync::{Mutex, mpsc};

use lumen_core::adjustments::Adjustments;
use lumen_core::tone_curve::{TONE_CURVE_LUT_SIZE, compute_tone_curve_lut};
use wgpu::util::DeviceExt;

use crate::device::{Gpu, SourceTexture};
use crate::error::GpuError;
use crate::params::{DevelopParams, HslLut, Uniforms};
use crate::shader::develop_wgsl;
use crate::timer::GpuTimer;

const READBACK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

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
pub struct Developer {
    pipeline: wgpu::RenderPipeline,
    /// Eigene Pipeline fuer `render_to_rgba8`, falls `out_format` abweicht.
    readback_pipeline: Option<wgpu::RenderPipeline>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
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

impl Developer {
    pub fn new(gpu: &Gpu, out_format: wgpu::TextureFormat) -> Developer {
        Self::build(gpu, out_format, &[])
    }

    /// Nur fuer Tests: Pipeline mit gesetzten WGSL-`override`-Konstanten
    /// (z. B. `("HSL_STAGE", 0.0)` schaltet Stufe 7/7b ab). Ausgabeformat
    /// `Rgba8Unorm`. Produktionscode setzt nie eine Override-Konstante.
    #[doc(hidden)]
    pub fn __with_overrides(gpu: &Gpu, constants: &[(&str, f64)]) -> Developer {
        Self::build(gpu, READBACK_FORMAT, constants)
    }

    fn build(gpu: &Gpu, out_format: wgpu::TextureFormat, constants: &[(&str, f64)]) -> Developer {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("develop.wgsl"),
            source: wgpu::ShaderSource::Wgsl(develop_wgsl().into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("develop-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<Uniforms>() as u64
                        ),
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
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<HslLut>() as u64
                        ),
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
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("develop-pl"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("develop"),
                layout: Some(&pipeline_layout),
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
        };
        let pipeline = make(out_format);
        let readback_pipeline = (out_format != READBACK_FORMAT).then(|| make(READBACK_FORMAT));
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
        Developer {
            pipeline,
            readback_pipeline,
            layout,
            sampler,
            uniforms,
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
        self.encode(
            gpu,
            &self.pipeline,
            &mut encoder,
            src,
            p,
            target,
            size,
            None,
        );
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
        self.encode(
            gpu,
            &self.pipeline,
            &mut encoder,
            src,
            p,
            target,
            size,
            writes,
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

    /// Rendert in Quellgroesse und liest RGBA8 zurueck (Zeilen von oben).
    ///
    /// Fehler beim Abbilden oder Warten werden `Readback`, ausser das Geraet
    /// ist inzwischen verloren (`DeviceLost`).
    pub fn render_to_rgba8(
        &self,
        gpu: &Gpu,
        src: &SourceTexture,
        p: &DevelopParams,
    ) -> Result<Vec<u8>, GpuError> {
        gpu.check_lost()?;
        let (w, h) = (src.width, src.height);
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
        let pipeline = self.readback_pipeline.as_ref().unwrap_or(&self.pipeline);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("develop-readback"),
            });
        self.encode(gpu, pipeline, &mut encoder, src, p, &view, [w, h], None);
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
        gpu.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            // Der Empfaenger lebt bis nach dem Poll; ein Fehler hier waere egal.
            let _ = tx.send(r);
        });
        // Bevorzugt DeviceLost, wenn der Callback den Verlust inzwischen meldet.
        let fehler = |text: String| gpu.check_lost().err().unwrap_or(GpuError::Readback(text));
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| fehler(format!("Warten auf die GPU: {e}")))?;
        match rx.try_recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(fehler(format!("Puffer nicht abbildbar: {e}"))),
            Err(_) => return Err(fehler("Puffer wurde nicht abgebildet".into())),
        }
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| fehler(format!("Puffer nicht lesbar: {e}")))?;
        let mut out = Vec::with_capacity((row * h) as usize);
        for y in 0..h as usize {
            let start = y * padded as usize;
            out.extend_from_slice(&mapped[start..start + row as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        gpu: &Gpu,
        pipeline: &wgpu::RenderPipeline,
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
        pass.set_pipeline(pipeline);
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

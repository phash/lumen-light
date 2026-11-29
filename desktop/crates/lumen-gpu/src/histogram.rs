//! Histogramm der Ausgabetextur per Compute-Shader, asynchroner Readback.
//!
//! Ein Lauf: Speicherpuffer leeren, `histogram.wgsl` dispatchen (16x16 pro
//! Workgroup, Zaehler im Workgroup-Speicher, am Ende in den Speicherpuffer
//! addiert), 4 KB in einen abbildbaren Puffer kopieren, `map_async`. Das
//! Ergebnis holt `try_take` ab, sobald die App das Geraet gepollt hat.

use std::sync::{Arc, Mutex, PoisonError};

use lumen_core::histogram::HistogramBins;

use crate::device::Gpu;
use crate::error::GpuError;

/// Bins pro Kanal auf der GPU (volle 8-bit-Aufloesung).
pub const GPU_HISTOGRAM_BINS: usize = 256;

/// Groesse des Readbacks: 256 Bins x 4 Kanaele (R, G, B, Luminanz) x u32.
pub const GPU_HISTOGRAM_BYTES: u64 = (GPU_HISTOGRAM_BINS * 4 * 4) as u64;

const HISTOGRAM_WGSL: &str = include_str!("shaders/histogram.wgsl");

/// Kante einer Workgroup in Pixeln (muss zu `@workgroup_size` passen).
const WORKGROUP: u32 = 16;

/// Format, das der Shader liest (`textureLoad` auf `texture_2d<f32>`).
const EINGANG_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Zaehler pro 8-bit-Wert und Kanal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuHistogram {
    pub r: [u32; GPU_HISTOGRAM_BINS],
    pub g: [u32; GPU_HISTOGRAM_BINS],
    pub b: [u32; GPU_HISTOGRAM_BINS],
    pub luma: [u32; GPU_HISTOGRAM_BINS],
}

impl GpuHistogram {
    /// Fasst je `256 / bin_count` Bins zusammen, wie `computeHistogram` mit
    /// ganzzahligem Schritt. `max` nur ueber R, G, B, mindestens 1.
    ///
    /// Panikt, wenn `bin_count` 256 nicht teilt (Aufrufer nutzen 64).
    pub fn to_bins(&self, bin_count: usize) -> HistogramBins {
        assert!(
            bin_count > 0 && GPU_HISTOGRAM_BINS.is_multiple_of(bin_count),
            "bin_count {bin_count} muss 256 teilen"
        );
        let schritt = GPU_HISTOGRAM_BINS / bin_count;
        let fasse = |kanal: &[u32; GPU_HISTOGRAM_BINS]| -> Vec<u32> {
            kanal
                .chunks_exact(schritt)
                .map(|c| c.iter().fold(0u32, |a, &n| a.wrapping_add(n)))
                .collect()
        };
        let (r, g, b) = (fasse(&self.r), fasse(&self.g), fasse(&self.b));
        let max = r.iter().chain(&g).chain(&b).copied().max().unwrap_or(0);
        HistogramBins {
            r,
            g,
            b,
            max: max.max(1),
        }
    }

    fn aus_u32(werte: &[u32]) -> GpuHistogram {
        let kanal = |i: usize| -> [u32; GPU_HISTOGRAM_BINS] {
            let mut out = [0u32; GPU_HISTOGRAM_BINS];
            out.copy_from_slice(&werte[i * GPU_HISTOGRAM_BINS..(i + 1) * GPU_HISTOGRAM_BINS]);
            out
        };
        GpuHistogram {
            r: kanal(0),
            g: kanal(1),
            b: kanal(2),
            luma: kanal(3),
        }
    }
}

/// Zustand des Readback-Puffers.
enum Zustand {
    /// Kein Lauf offen, der Puffer ist nicht abgebildet.
    Frei,
    /// Abgeschickt, `map_async` wartet auf einen Poll.
    Offen,
    /// Map-Callback ist gekommen; Ergebnis noch nicht abgeholt.
    Fertig(Result<(), wgpu::BufferAsyncError>),
}

/// Compute-Pass fuer das Histogramm mit einem Readback-Puffer.
///
/// Es ist hoechstens ein Lauf gleichzeitig unterwegs. Eine Anfrage, waehrend
/// einer offen ist oder sein Ergebnis noch nicht abgeholt wurde, wird
/// ignoriert: das Histogramm darf einen Frame hinterherhinken, wie im Web.
pub struct HistogramPass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    /// Zaehler auf der GPU (STORAGE), vor jedem Lauf geleert.
    zaehler: wgpu::Buffer,
    /// Abbildbare Kopie von `zaehler`.
    readback: wgpu::Buffer,
    zustand: Arc<Mutex<Zustand>>,
}

impl HistogramPass {
    pub fn new(gpu: &Gpu) -> HistogramPass {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("histogram.wgsl"),
            source: wgpu::ShaderSource::Wgsl(HISTOGRAM_WGSL.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("histogram-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(GPU_HISTOGRAM_BYTES),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("histogram-pl"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("histogram"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("cs_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let zaehler = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("histogram-zaehler"),
            size: GPU_HISTOGRAM_BYTES,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("histogram-readback"),
            size: GPU_HISTOGRAM_BYTES,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        HistogramPass {
            pipeline,
            layout,
            zaehler,
            readback,
            zustand: Arc::new(Mutex::new(Zustand::Frei)),
        }
    }

    /// Groesse des abbildbaren Puffers in Bytes (immer `GPU_HISTOGRAM_BYTES`).
    pub fn readback_bytes(&self) -> u64 {
        self.readback.size()
    }

    /// Startet einen Lauf ueber `output` und kehrt sofort zurueck.
    ///
    /// `output` braucht `TEXTURE_BINDING` und Format `Rgba8Unorm` (2D, ohne
    /// Multisampling), sonst `BadTexture`. Ist ein Lauf offen oder nicht
    /// abgeholt, passiert nichts (`Ok`).
    pub fn request(&self, gpu: &Gpu, output: &wgpu::Texture) -> Result<(), GpuError> {
        gpu.check_lost()?;
        pruefe_textur(output)?;
        let mut zustand = self.zustand.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(*zustand, Zustand::Frei) {
            return Ok(());
        }
        let view = output.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("histogram-bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.zaehler.as_entire_binding(),
                },
            ],
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("histogram"),
            });
        encoder.clear_buffer(&self.zaehler, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("histogram"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(
                output.width().div_ceil(WORKGROUP),
                output.height().div_ceil(WORKGROUP),
                1,
            );
        }
        encoder.copy_buffer_to_buffer(&self.zaehler, 0, &self.readback, 0, GPU_HISTOGRAM_BYTES);
        gpu.queue.submit([encoder.finish()]);
        *zustand = Zustand::Offen;
        drop(zustand);
        let slot = Arc::clone(&self.zustand);
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Zustand::Fertig(r);
            });
        Ok(())
    }

    /// Nicht blockierend: `Some`, sobald der Map-Callback gekommen ist (die
    /// App pollt das Geraet einmal pro Frame). Ein fehlgeschlagenes Abbilden
    /// (z. B. Geraet verloren) gibt `None` und gibt den Pass wieder frei.
    pub fn try_take(&self) -> Option<GpuHistogram> {
        let mut zustand = self.zustand.lock().unwrap_or_else(PoisonError::into_inner);
        let ergebnis = match &*zustand {
            Zustand::Fertig(r) => r.is_ok(),
            Zustand::Frei | Zustand::Offen => return None,
        };
        *zustand = Zustand::Frei;
        if !ergebnis {
            return None;
        }
        let slice = self.readback.slice(..);
        let hist = slice
            .get_mapped_range()
            .ok()
            .map(|daten| GpuHistogram::aus_u32(&bytemuck::pod_collect_to_vec::<u8, u32>(&daten)));
        self.readback.unmap();
        hist
    }

    /// Ob ein Lauf unterwegs ist oder sein Ergebnis noch abgeholt werden muss.
    pub fn is_pending(&self) -> bool {
        !matches!(
            *self.zustand.lock().unwrap_or_else(PoisonError::into_inner),
            Zustand::Frei
        )
    }
}

fn pruefe_textur(t: &wgpu::Texture) -> Result<(), GpuError> {
    if !t.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING) {
        return Err(GpuError::BadTexture(format!(
            "TEXTURE_BINDING fehlt (Nutzung {:?})",
            t.usage()
        )));
    }
    if t.format() != EINGANG_FORMAT {
        return Err(GpuError::BadTexture(format!(
            "Format {:?} statt Rgba8Unorm",
            t.format()
        )));
    }
    if t.dimension() != wgpu::TextureDimension::D2 || t.sample_count() != 1 {
        return Err(GpuError::BadTexture(format!(
            "{:?} mit {} Samples statt 2D ohne Multisampling",
            t.dimension(),
            t.sample_count()
        )));
    }
    Ok(())
}

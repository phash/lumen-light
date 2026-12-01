//! Asynchroner Readback einer Ausgabetextur fuer Auto-Ton/WB (Ganzbild) und
//! die WB-Pipette (ein Texel).
//!
//! Muster wie `HistogramPass`: `request_*` kopiert die Textur bzw. ein Texel
//! in einen abbildbaren Puffer (Zeilen auf 256 Byte aufgefuellt), ruft
//! `map_async` auf und kehrt sofort zurueck. Die App pollt das Geraet einmal
//! pro `logic()` (`device.poll(Poll)`) und holt das Ergebnis mit `try_take`
//! ab. Es ist hoechstens ein Readback gleichzeitig unterwegs.

use std::sync::{Arc, Mutex, PoisonError};

use crate::device::Gpu;
use crate::error::GpuError;

/// Format, das der Readback kopiert (wie `out_full` und `render_to_rgba8`).
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Ergebnis eines Readbacks: RGBA8, Zeilen ohne Fuellung, oberste zuerst.
/// Beim Texel ist `width = height = 1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadbackData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Zustand des abbildbaren Puffers.
enum Zustand {
    /// Kein Readback offen, kein Puffer abgebildet.
    Frei,
    /// Abgeschickt, `map_async` wartet auf einen Poll.
    Offen,
    /// Map-Callback ist gekommen; Ergebnis noch nicht abgeholt.
    Fertig(Result<(), wgpu::BufferAsyncError>),
}

/// Der laufende Readback: welcher Puffer, welche Groesse.
struct Auftrag {
    puffer: wgpu::Buffer,
    width: u32,
    height: u32,
    /// Zeilenlaenge im Puffer (auf `COPY_BYTES_PER_ROW_ALIGNMENT` aufgefuellt).
    zeile: u32,
}

/// Asynchroner Readback von `Rgba8Unorm`-Texturen.
///
/// Eine Anfrage, waehrend ein Readback offen ist oder sein Ergebnis noch
/// nicht abgeholt wurde, wird nicht angenommen (`Ok(false)`).
pub struct ReadbackPass {
    /// 256 Byte fuer ein Texel, einmal angelegt.
    texel: wgpu::Buffer,
    /// Puffer des letzten Ganzbilds; wiederverwendet bei gleicher Groesse
    /// (Auto-Ton mehrmals hintereinander auf demselben `out_full`).
    ganz: Option<wgpu::Buffer>,
    auftrag: Option<Auftrag>,
    zustand: Arc<Mutex<Zustand>>,
}

impl ReadbackPass {
    pub fn new(gpu: &Gpu) -> ReadbackPass {
        let texel = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback-texel"),
            size: u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ReadbackPass {
            texel,
            ganz: None,
            auftrag: None,
            zustand: Arc::new(Mutex::new(Zustand::Frei)),
        }
    }

    /// Liest die ganze Textur (Mip 0) zurueck. `Ok(false)`: ein Readback ist
    /// noch offen, nichts wurde abgeschickt.
    ///
    /// `tex` braucht `COPY_SRC`, Format `Rgba8Unorm`, 2D ohne Multisampling,
    /// sonst `Readback`. Puffer anlegen, Kopie und Submit laufen in
    /// Fehlerbereichen (OutOfMemory, Validation); ein Treffer wird `Readback`.
    pub fn request_whole(&mut self, gpu: &Gpu, tex: &wgpu::Texture) -> Result<bool, GpuError> {
        gpu.check_lost()?;
        pruefe_textur(tex)?;
        self.anfrage(gpu, tex, 0, 0, tex.width(), tex.height())
    }

    /// Liest genau das Texel `(x, y)` (Zeile 0 oben) zurueck; Ergebnis 1x1.
    /// Sonst wie `request_whole`; ein Texel ausserhalb gibt `Readback`.
    pub fn request_texel(
        &mut self,
        gpu: &Gpu,
        tex: &wgpu::Texture,
        x: u32,
        y: u32,
    ) -> Result<bool, GpuError> {
        gpu.check_lost()?;
        pruefe_textur(tex)?;
        if x >= tex.width() || y >= tex.height() {
            return Err(GpuError::Readback(format!(
                "Texel ({x}, {y}) liegt außerhalb der Textur {}×{}",
                tex.width(),
                tex.height()
            )));
        }
        self.anfrage(gpu, tex, x, y, 1, 1)
    }

    fn anfrage(
        &mut self,
        gpu: &Gpu,
        tex: &wgpu::Texture,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    ) -> Result<bool, GpuError> {
        if self.is_pending() {
            return Ok(false);
        }
        let zeile = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let groesse = u64::from(zeile) * u64::from(height);
        let device = &gpu.device;
        // Bereiche sind ein Stapel: Validation innen, zuerst wieder geholt.
        let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let puffer = if width == 1 && height == 1 {
            self.texel.clone()
        } else {
            match &self.ganz {
                Some(p) if p.size() == groesse => p.clone(),
                _ => device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("readback-ganzbild"),
                    size: groesse,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
            }
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("readback"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &puffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(zeile),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        let fehler_validation = pollster::block_on(validation.pop());
        let fehler_oom = pollster::block_on(oom.pop());
        if let Some(e) = fehler_oom.or(fehler_validation) {
            // Ein Puffer aus einem fehlgeschlagenen Bereich wird nicht behalten.
            if width != 1 || height != 1 {
                self.ganz = None;
            }
            return Err(gpu
                .check_lost()
                .err()
                .unwrap_or_else(|| GpuError::Readback(e.to_string())));
        }
        if width != 1 || height != 1 {
            self.ganz = Some(puffer.clone());
        }
        *self.zustand.lock().unwrap_or_else(PoisonError::into_inner) = Zustand::Offen;
        let slot = Arc::clone(&self.zustand);
        puffer
            .slice(..groesse)
            .map_async(wgpu::MapMode::Read, move |r| {
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Zustand::Fertig(r);
            });
        self.auftrag = Some(Auftrag {
            puffer,
            width,
            height,
            zeile,
        });
        Ok(true)
    }

    /// Nicht blockierend: `Some`, sobald der Map-Callback gekommen ist (nach
    /// einem `device.poll` der App). Danach ist der Pass wieder frei. Ein
    /// fehlgeschlagenes Abbilden (z. B. Geraet verloren) wird `Readback`.
    pub fn try_take(&mut self) -> Option<Result<ReadbackData, GpuError>> {
        let mut zustand = self.zustand.lock().unwrap_or_else(PoisonError::into_inner);
        let ergebnis = match &*zustand {
            Zustand::Fertig(r) => r.clone(),
            Zustand::Frei | Zustand::Offen => return None,
        };
        *zustand = Zustand::Frei;
        drop(zustand);
        let auftrag = self.auftrag.take()?;
        if let Err(e) = ergebnis {
            return Some(Err(GpuError::Readback(format!(
                "Puffer nicht abbildbar: {e}"
            ))));
        }
        let groesse = u64::from(auftrag.zeile) * u64::from(auftrag.height);
        let slice = auftrag.puffer.slice(..groesse);
        let daten = match slice.get_mapped_range() {
            Ok(mapped) => {
                let (zeile, nutz) = (auftrag.zeile as usize, auftrag.width as usize * 4);
                let mut rgba = Vec::with_capacity(nutz * auftrag.height as usize);
                for y in 0..auftrag.height as usize {
                    rgba.extend_from_slice(&mapped[y * zeile..y * zeile + nutz]);
                }
                Ok(ReadbackData {
                    width: auftrag.width,
                    height: auftrag.height,
                    rgba,
                })
            }
            Err(e) => Err(GpuError::Readback(format!("Puffer nicht lesbar: {e}"))),
        };
        auftrag.puffer.unmap();
        Some(daten)
    }

    /// Ob ein Readback unterwegs ist oder sein Ergebnis noch abgeholt werden muss.
    pub fn is_pending(&self) -> bool {
        !matches!(
            *self.zustand.lock().unwrap_or_else(PoisonError::into_inner),
            Zustand::Frei
        )
    }
}

fn pruefe_textur(t: &wgpu::Texture) -> Result<(), GpuError> {
    if !t.usage().contains(wgpu::TextureUsages::COPY_SRC) {
        return Err(GpuError::Readback(format!(
            "Textur ohne COPY_SRC (Nutzung {:?})",
            t.usage()
        )));
    }
    if t.format() != FORMAT {
        return Err(GpuError::Readback(format!(
            "Textur hat Format {:?} statt Rgba8Unorm",
            t.format()
        )));
    }
    if t.dimension() != wgpu::TextureDimension::D2 || t.sample_count() != 1 {
        return Err(GpuError::Readback(format!(
            "Textur ist {:?} mit {} Samples statt 2D ohne Multisampling",
            t.dimension(),
            t.sample_count()
        )));
    }
    Ok(())
}

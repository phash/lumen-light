//! GPU-Geraet und Quelltextur.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use lumen_raw::Rgb16Image;

use crate::error::GpuError;
use crate::half::{HALF_ONE, unorm16_half_lut};

/// Features fuer `GpuTimer`, angefordert, soweit der Adapter sie hat.
/// `TIMESTAMP_QUERY` reicht fuer Zeitstempel am Pass-Anfang und -Ende;
/// `TIMESTAMP_QUERY_INSIDE_ENCODERS` erlaubt spaeter Stempel zwischen Passes.
/// Wer ein eigenes Geraet anlegt (eframe), fordert dieselben an.
pub const TIMER_FEATURES: wgpu::Features =
    wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);

/// Alle optionalen Features, angefordert, soweit der Adapter sie hat:
/// `TIMER_FEATURES` und `FLOAT32_FILTERABLE` (Hardware-Bilinear auf dem
/// `Rgba32Float`-Detail-Cache, N5 Task 8b; ohne liest Develop selbst aus
/// 4 `textureLoad`). Wer ein eigenes Geraet anlegt (eframe), fordert
/// dieselben an.
pub const OPTIONAL_FEATURES: wgpu::Features =
    TIMER_FEATURES.union(wgpu::Features::FLOAT32_FILTERABLE);

/// Geraet, Queue und die Eckdaten des gewaehlten Adapters.
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_info: wgpu::AdapterInfo,
    /// Features, die der Adapter anbietet (nicht alle angefordert).
    pub adapter_features: wgpu::Features,
    pub limits: wgpu::Limits,
    /// Grund des Geraeteverlusts, gesetzt vom Device-lost-Callback.
    lost: Arc<Mutex<Option<String>>>,
}

impl Gpu {
    /// Geraet ohne Fenster. Backends: alle, ueberschreibbar per `WGPU_BACKEND`.
    pub fn headless() -> Result<Gpu, GpuError> {
        Self::headless_with(wgpu::Backends::all().with_env())
    }

    /// Geraet ohne Fenster auf genau den angegebenen Backends (ohne Env).
    /// Fordert die vollen Adapter-Limits an, nicht die WebGPU-Defaults.
    pub fn headless_with(backends: wgpu::Backends) -> Result<Gpu, GpuError> {
        if backends.is_empty() {
            return Err(GpuError::NoAdapter);
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))
        .map_err(|_| GpuError::NoAdapter)?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("lumen-gpu"),
            required_features: adapter.features() & OPTIONAL_FEATURES,
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|e| GpuError::RequestDevice(e.to_string()))?;
        Ok(Self::from_parts(device, queue, &adapter))
    }

    /// Aus einem bestehenden Geraet (z. B. von egui-wgpu).
    ///
    /// Setzt den Device-lost-Callback des Geraets (ein vorher gesetzter wird
    /// ersetzt, wgpu kennt nur einen).
    pub fn from_parts(device: wgpu::Device, queue: wgpu::Queue, adapter: &wgpu::Adapter) -> Gpu {
        let limits = device.limits();
        let lost = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&lost);
        device.set_device_lost_callback(move |reason, message| {
            let grund = if message.is_empty() {
                format!("{reason:?}")
            } else {
                format!("{reason:?}: {message}")
            };
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(grund);
        });
        Gpu {
            device,
            queue,
            adapter_info: adapter.get_info(),
            adapter_features: adapter.features(),
            limits,
            lost,
        }
    }

    /// Zweiter Griff auf dasselbe Geraet (N6: `ThumbRenderer` auf dem
    /// Geraet von eframe, A42). Klont `device`, `queue` und den Verlust-Platz,
    /// setzt aber **keinen** neuen Device-lost-Callback: ein zweites
    /// `from_parts` ersetzte den Callback des App-`Gpu`, und der N3-
    /// Neustartpfad saehe nie `is_lost()`. Beide Griffe melden denselben
    /// Verlust.
    pub fn share(&self) -> Gpu {
        Gpu {
            device: self.device.clone(),
            queue: self.queue.clone(),
            adapter_info: self.adapter_info.clone(),
            adapter_features: self.adapter_features,
            limits: self.limits.clone(),
            lost: Arc::clone(&self.lost),
        }
    }

    /// Ob wgpu den Verlust des Geraets gemeldet hat. Der Callback kommt
    /// erst bei einem `poll`/`submit` nach dem Verlust an.
    pub fn is_lost(&self) -> bool {
        self.lost_reason().is_some()
    }

    /// Grund des Geraeteverlusts (`Unknown: <Treibertext>`, `Destroyed`).
    pub fn lost_reason(&self) -> Option<String> {
        self.lost
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// `Err(DeviceLost)`, falls das Geraet verloren ist.
    pub(crate) fn check_lost(&self) -> Result<(), GpuError> {
        match self.lost_reason() {
            Some(grund) => Err(GpuError::DeviceLost(grund)),
            None => Ok(()),
        }
    }
}

/// Naechste Quell-ID (`SourceTexture::id`), Start 1.
static NAECHSTE_QUELLE: AtomicU64 = AtomicU64::new(1);

/// Quellbild als `Rgba16Float`-Textur (Half-Bits wie `float16.ts`, Alpha 1).
pub struct SourceTexture {
    /// Eindeutig je `upload` (N5 Task 3): Teil der Schluessel von Detail-
    /// Cache und Entrauschen, damit ein neues Bild gleicher Groesse nie die
    /// Pixel des alten zeigt.
    pub id: u64,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

impl SourceTexture {
    /// Rechnet unorm16 auf der CPU in Half um und laedt die Textur hoch.
    ///
    /// Reihenfolge der Pruefungen: Geraet verloren, leeres Bild, Texturlimit,
    /// Datenlaenge.
    pub fn upload(gpu: &Gpu, img: &Rgb16Image) -> Result<SourceTexture, GpuError> {
        gpu.check_lost()?;
        if img.width == 0 || img.height == 0 {
            return Err(GpuError::EmptyImage);
        }
        let max = gpu.limits.max_texture_dimension_2d;
        if img.width > max || img.height > max {
            return Err(GpuError::TextureTooLarge {
                width: img.width,
                height: img.height,
                max,
            });
        }
        let (w, h) = (img.width as usize, img.height as usize);
        // Beide Kanten liegen hier unter dem Texturlimit, das Produkt passt.
        let expected = w * h * 3;
        if img.data.len() != expected {
            return Err(GpuError::BadLength {
                expected,
                got: img.data.len(),
            });
        }
        Ok(hochladen(gpu, img, [0, 0, img.width, img.height]))
    }

    /// Wie `upload` des Ausschnitts `f` (x, y, w, h) von `img`, aber ohne
    /// Zwischenkopie: liest die Zeilen direkt aus `img` (N7 Task 16,
    /// Optimierungsrunde: Zoom-Kachel ohne 50-MB-Ausschnitt). Leeres oder
    /// nicht ganz in `img` liegendes Fenster = `EmptyImage` bzw. `BadLength`.
    pub fn upload_window(
        gpu: &Gpu,
        img: &Rgb16Image,
        f: [u32; 4],
    ) -> Result<SourceTexture, GpuError> {
        gpu.check_lost()?;
        if f[2] == 0 || f[3] == 0 {
            return Err(GpuError::EmptyImage);
        }
        let max = gpu.limits.max_texture_dimension_2d;
        if f[2] > max || f[3] > max {
            return Err(GpuError::TextureTooLarge {
                width: f[2],
                height: f[3],
                max,
            });
        }
        let expected = img.width as usize * img.height as usize * 3;
        let innen = u64::from(f[0]) + u64::from(f[2]) <= u64::from(img.width)
            && u64::from(f[1]) + u64::from(f[3]) <= u64::from(img.height);
        if !innen || img.data.len() != expected {
            return Err(GpuError::BadLength {
                expected,
                got: img.data.len(),
            });
        }
        Ok(hochladen(gpu, img, f))
    }
}

std::thread_local! {
    /// Phasen des letzten `hochladen` auf diesem Thread in ns: Textur anlegen,
    /// CPU-Umrechnung, `write_texture` (Summe), Streifen (Diagnose N7 Task 16
    /// Fix-Runde 3, `lumen-bench upload-trace`).
    static UPLOAD_PHASEN: std::cell::Cell<[u64; 4]> = const { std::cell::Cell::new([0; 4]) };
}

/// Testhaken: Phasen des letzten Uploads auf diesem Thread
/// `[anlegen_ns, umrechnen_ns, write_texture_ns, streifen]`.
#[doc(hidden)]
pub fn __last_upload_phases() -> [u64; 4] {
    UPLOAD_PHASEN.with(std::cell::Cell::get)
}

/// Bytes je Upload-Streifen (Half-RGBA auf der CPU): haelt den
/// Umrechnungspuffer klein statt ein Half-Bild in voller Groesse (N7 Task 16).
const UPLOAD_STREIFEN_BYTES: usize = 4 << 20;

/// Legt die Textur fuer das (gepruefte) Fenster `f` von `img` an und laedt
/// es streifenweise hoch (unorm16 -> Half per LUT, Alpha 1).
fn hochladen(gpu: &Gpu, img: &Rgb16Image, f: [u32; 4]) -> SourceTexture {
    let t0 = std::time::Instant::now();
    let mut phasen = [0u64; 4];
    let size = wgpu::Extent3d {
        width: f[2],
        height: f[3],
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lumen-source"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    phasen[0] = t0.elapsed().as_nanos() as u64;
    let lut = unorm16_half_lut();
    let (x0, breite, w) = (f[0] as usize, img.width as usize, f[2] as usize);
    let zeilen = (UPLOAD_STREIFEN_BYTES / (w * 8)).max(1);
    let mut rgba: Vec<u16> = Vec::with_capacity(zeilen.min(f[3] as usize) * w * 4);
    let mut y = 0usize;
    while y < f[3] as usize {
        let n = zeilen.min(f[3] as usize - y);
        let tc = std::time::Instant::now();
        rgba.clear();
        for z in 0..n {
            let s = ((f[1] as usize + y + z) * breite + x0) * 3;
            for px in img.data[s..s + w * 3].as_chunks::<3>().0 {
                rgba.extend_from_slice(&[
                    lut[px[0] as usize],
                    lut[px[1] as usize],
                    lut[px[2] as usize],
                    HALF_ONE,
                ]);
            }
        }
        let tw = std::time::Instant::now();
        phasen[1] += (tw - tc).as_nanos() as u64;
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: y as u32,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&rgba),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(f[2] * 8),
                rows_per_image: Some(n as u32),
            },
            wgpu::Extent3d {
                width: f[2],
                height: n as u32,
                depth_or_array_layers: 1,
            },
        );
        phasen[2] += tw.elapsed().as_nanos() as u64;
        phasen[3] += 1;
        y += n;
    }
    UPLOAD_PHASEN.with(|c| c.set(phasen));
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    SourceTexture {
        id: NAECHSTE_QUELLE.fetch_add(1, Ordering::Relaxed),
        texture,
        view,
        width: f[2],
        height: f[3],
    }
}

/// Nur Tests: der Wert, den die Quelltextur fuer den unorm16-Wert `v`
/// haelt (Half wie `float16.ts`, als f32), fuer CPU-Referenzen.
#[doc(hidden)]
pub fn __quelltexel(v: u16) -> f32 {
    crate::mask_effect::half_to_f32(unorm16_half_lut()[v as usize])
}

//! Schaerfe-Overlay der Lupe auf der GPU (N7 Task 7b, Spec „Schärfe-Overlay“
//! → „Zeichnen“).
//!
//! `SharpnessTextures` haelt die Messung aus `sharpness::measure` als Texturen
//! (Kanten `R8Unorm` in `edges_size`, Maskenformat aus Task 7a; Heatmap
//! `Rg16Float` in `heat_grid`, r = gueltig * t, g = gueltig, Fix-Runde 1
//! statt `R16Float`); `with_tile_edges` ersetzt die Kanten fuer eine
//! Zoom-Kachel durch die ungepoolte Maske aus `sharpness::measure_tile`
//! (Heatmap geteilt). `Developer::render_sharpness_overlay` zeichnet daraus
//! in einem eigenen Pass `sharpness-overlay` eine RGBA8-Textur in
//! Kachelgroesse (`RenderRef::out_tile`), vormultipliziertes Alpha,
//! sRGB-kodiert wie die Develop-Ausgabe, mit derselben Geometrie wie Develop
//! (UV-Matrix, Verzeichnung; TCA nicht).
//!
//! Farben (Spec): Kante `EDGE_RGB` mit Alpha = Staerke, Saum (`EDGE_RAND`)
//! Schwarz mit `EDGE_RAND_ALPHA`; Heatmap „cividis“ (`CIVIDIS`) mit
//! `HEAT_ALPHA`, bilinear zwischen Blockmitten, „keine Struktur“ Grau
//! `NO_STRUCTURE_GRAY` mit `NO_STRUCTURE_ALPHA`.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::device::Gpu;
use crate::error::GpuError;
use crate::half::f64_to_half_bits;
use crate::params::Geo;
use crate::shader::sharpness_overlay_wgsl;
use crate::sharpness::{HEAT_HI, HEAT_LO, SharpnessMap};

/// Kantenfarbe `#33FF66` (sRGB-Bytes).
pub const EDGE_RGB: [u8; 3] = [0x33, 0xFF, 0x66];
/// Deckkraft des dunklen 1-px-Saums (Maskenwert `EDGE_RAND`).
pub const EDGE_RAND_ALPHA: f32 = 0.6;
/// Deckkraft der Heatmap-Farbe.
pub const HEAT_ALPHA: f32 = 0.45;
/// Grauwert (sRGB 0..1) fuer „keine Struktur“.
pub const NO_STRUCTURE_GRAY: f32 = 0.5;
/// Deckkraft des Graus „keine Struktur“.
pub const NO_STRUCTURE_ALPHA: f32 = 0.25;
/// Stuetzpunkte der Farbskala „cividis“ bei t = 0, 0,5, 1 (sRGB 0..1,
/// dazwischen linear; Prototyp Task 1). Helligkeit steigt streng.
pub const CIVIDIS: [[f32; 3]; 3] = [
    [0.0, 0.135, 0.304],
    [0.486, 0.486, 0.471],
    [0.995, 0.909, 0.217],
];
/// Format der Overlay-Textur (sRGB-kodierte Werte wie die Develop-Ausgabe).
pub const OVERLAY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Nutzung der Overlay-Textur (Ziel, Anzeige, Readback in Tests).
pub const OVERLAY_USAGE: wgpu::TextureUsages = wgpu::TextureUsages::RENDER_ATTACHMENT
    .union(wgpu::TextureUsages::TEXTURE_BINDING)
    .union(wgpu::TextureUsages::COPY_SRC);
/// Label von Pipeline und Pass.
pub const OVERLAY_LABEL: &str = "sharpness-overlay";
/// Vorhergesagte GPU-Zeit je Ausgabepixel (Task 1: 1,64 ms auf 2560x1706,
/// UHD 630) fuer den `encoders`-Haken.
const OVERLAY_NS_PER_PX: f64 = 0.4;

/// Darstellung des Overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayMode {
    /// Scharfe Kanten gruen, mit dunklem Saum.
    Edges,
    /// Bloecke in der Farbskala „cividis“.
    Heatmap,
}

/// Uniform des Overlays (`struct Ov`, Bindung 10), 48 Byte.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct OvUniform {
    /// Quellgroesse in Pixeln.
    pub src_px: [f32; 2],
    /// Ursprung der Kanten-Textur in Quellpixeln (Fenster x, y).
    pub edge_origin: [f32; 2],
    /// Kanten-Texel je Quellpixel (`edges_size / Fenstergroesse`; 1 bei der
    /// Kachelmaske und der ungepoolten Maske).
    pub edge_scale: [f32; 2],
    /// 1 / Blockgroesse.
    pub inv_block: f32,
    pub _reserve: f32,
    /// Groesste Kanten-Texel-Koordinate (`edges_size - 1`); ersetzt
    /// `textureDimensions` im Shader (Optimierungsrunde Task 16).
    pub edges_max: [f32; 2],
    /// 1 / Heatmap-Texturgroesse (ebenso).
    pub heat_inv_size: [f32; 2],
}

const _: () = assert!(std::mem::size_of::<OvUniform>() == 48);

/// Messung einer Lupe als Texturen (siehe Modulkommentar).
#[derive(Debug, Clone)]
pub struct SharpnessTextures {
    _edges: wgpu::Texture,
    edges_view: wgpu::TextureView,
    edges_size: [u32; 2],
    /// x, y, w, h der Kanten-Textur in der ganzen Quelle (ganze Maske:
    /// `[0, 0, src_w, src_h]`, auch wenn gepoolt).
    edges_window: [u32; 4],
    heat: wgpu::Texture,
    heat_view: wgpu::TextureView,
    src_size: [u32; 2],
    block_px: u32,
}

/// Kachel-Maske (`measure_tile`) als `R8Unorm`-Textur fuer das Quellfenster
/// `window = [x, y, w, h]`; ohne Heatmap, damit sie ohne die Bild-Messung
/// hochgeladen werden kann (N7 Task 7c, im Preparer der Zoom-Kachel).
#[derive(Debug, Clone)]
pub struct TileEdges {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    window: [u32; 4],
}

impl TileEdges {
    /// Laedt `edges` (Laenge `w * h`) hoch.
    pub fn upload(gpu: &Gpu, edges: &[u8], window: [u32; 4]) -> Result<TileEdges, GpuError> {
        gpu.check_lost()?;
        let [_, _, w, h] = window;
        if w == 0 || h == 0 {
            return Err(GpuError::BadRenderRef(format!(
                "Kanten-Fenster {window:?} ist leer"
            )));
        }
        let (tex, view) = textur(
            gpu,
            "sharpness-tile-edges",
            [w, h],
            wgpu::TextureFormat::R8Unorm,
            edges,
            1,
        )?;
        Ok(TileEdges { tex, view, window })
    }

    /// Fenster der Maske in der ganzen Quelle.
    pub fn window(&self) -> [u32; 4] {
        self.window
    }

    /// View der Maske (Overlay-Bindungsgruppen-Cache).
    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

impl SharpnessTextures {
    /// Laedt `map` hoch: Kanten `R8Unorm` in `edges_size`, Heatmap
    /// `Rg16Float` in `heat_grid` (`heat_texel`: t auf der CPU, gueltig 0/1).
    pub fn upload(gpu: &Gpu, map: &SharpnessMap) -> Result<SharpnessTextures, GpuError> {
        gpu.check_lost()?;
        let [sw, sh] = map.src_size;
        if sw == 0 || sh == 0 || map.block_px == 0 {
            return Err(GpuError::EmptyImage);
        }
        let (edges, edges_view) = textur(
            gpu,
            "sharpness-edges",
            map.edges_size,
            wgpu::TextureFormat::R8Unorm,
            &map.edges,
            1,
        )?;
        let heat_bytes: Vec<u8> = map
            .heat
            .iter()
            .flat_map(|h| {
                let (rg, g) = heat_texel(*h);
                [rg, g].map(|v| f64_to_half_bits(f64::from(v)).to_le_bytes())
            })
            .flatten()
            .collect();
        let (heat, heat_view) = textur(
            gpu,
            "sharpness-heat",
            map.heat_grid,
            HEAT_FORMAT,
            &heat_bytes,
            4,
        )?;
        Ok(SharpnessTextures {
            _edges: edges,
            edges_view,
            edges_size: map.edges_size,
            edges_window: [0, 0, sw, sh],
            heat,
            heat_view,
            src_size: map.src_size,
            block_px: map.block_px,
        })
    }

    /// Gleiche Heatmap, Kanten = `edges` (ungepoolt, `measure_tile`) fuer das
    /// Quellfenster `window = [x, y, w, h]` der ganzen Quelle.
    pub fn with_tile_edges(
        &self,
        gpu: &Gpu,
        edges: &[u8],
        window: [u32; 4],
    ) -> Result<SharpnessTextures, GpuError> {
        gpu.check_lost()?;
        self.fenster_pruefen(window)?;
        self.with_tile(&TileEdges::upload(gpu, edges, window)?)
    }

    /// Gleiche Heatmap, Kanten aus der schon hochgeladenen Kachel-Maske
    /// `t` (kein Upload, nur Verweise; N7 Task 7c: die App laedt die Maske
    /// im Preparer hoch).
    pub fn with_tile(&self, t: &TileEdges) -> Result<SharpnessTextures, GpuError> {
        self.fenster_pruefen(t.window)?;
        Ok(SharpnessTextures {
            _edges: t.tex.clone(),
            edges_view: t.view.clone(),
            edges_size: [t.window[2], t.window[3]],
            edges_window: t.window,
            heat: self.heat.clone(),
            heat_view: self.heat_view.clone(),
            src_size: self.src_size,
            block_px: self.block_px,
        })
    }

    fn fenster_pruefen(&self, window: [u32; 4]) -> Result<(), GpuError> {
        let [x, y, w, h] = window;
        let innen = |a: u32, b: u32, ganz: u32| a.checked_add(b).is_some_and(|e| e <= ganz);
        if w == 0 || h == 0 || !innen(x, w, self.src_size[0]) || !innen(y, h, self.src_size[1]) {
            return Err(GpuError::BadRenderRef(format!(
                "Kanten-Fenster {window:?} liegt nicht in der Quelle {:?}",
                self.src_size
            )));
        }
        Ok(())
    }

    /// Groesse der gemessenen Quelle.
    pub fn src_size(&self) -> [u32; 2] {
        self.src_size
    }

    /// Fenster der Kanten in der ganzen Quelle.
    pub fn edges_window(&self) -> [u32; 4] {
        self.edges_window
    }

    /// Groesse der Kanten-Textur.
    pub fn edges_size(&self) -> [u32; 2] {
        self.edges_size
    }

    pub(crate) fn edges_view(&self) -> &wgpu::TextureView {
        &self.edges_view
    }

    pub(crate) fn heat_view(&self) -> &wgpu::TextureView {
        &self.heat_view
    }

    /// Uniform zu diesen Texturen.
    pub(crate) fn uniform(&self) -> OvUniform {
        let [sw, sh] = self.src_size.map(f64::from);
        let [x, y, w, h] = self.edges_window.map(f64::from);
        let [ew, eh] = self.edges_size.map(f64::from);
        let b = f64::from(self.block_px);
        OvUniform {
            src_px: [sw as f32, sh as f32],
            edge_origin: [x as f32, y as f32],
            edge_scale: [(ew / w) as f32, (eh / h) as f32],
            inv_block: (1.0 / b) as f32,
            _reserve: 0.0,
            edges_max: [(ew - 1.0) as f32, (eh - 1.0) as f32],
            heat_inv_size: [
                (1.0 / f64::from(self.heat.width())) as f32,
                (1.0 / f64::from(self.heat.height())) as f32,
            ],
        }
    }
}

/// Format der Heatmap-Textur: r = gueltig * t, g = gueltig (Fix-Runde 1,
/// ein bilinearer Lesezugriff im Shader).
pub(crate) const HEAT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

/// Heatmap-Texel zu einem Blockwert `h` (Gradient/T): gueltig (`h > 0`) ->
/// (t, 1) mit t = logarithmische Skala `HEAT_LO..HEAT_HI`, geklemmt auf
/// 0..1; sonst („keine Struktur“) (0, 0).
pub(crate) fn heat_texel(h: f32) -> (f32, f32) {
    if h > 0.0 {
        let (lo, hi) = (f64::from(HEAT_LO).ln(), f64::from(HEAT_HI).ln());
        let t = ((f64::from(h).ln() - lo) / (hi - lo)).clamp(0.0, 1.0);
        (t as f32, 1.0)
    } else {
        (0.0, 0.0)
    }
}

/// Vorhergesagte GPU-Zeit des Passes fuer `px` Ausgabepixel in ms.
pub(crate) fn predict_ms(px: u64) -> f64 {
    px as f64 * OVERLAY_NS_PER_PX / 1e6
}

/// Layout und die zwei Pipelines (`fs_edges`, `fs_heat`) des Overlays.
#[derive(Debug)]
pub(crate) struct OverlayPipelines {
    pub bgl: wgpu::BindGroupLayout,
    pub edges: wgpu::RenderPipeline,
    pub heat: wgpu::RenderPipeline,
}

impl OverlayPipelines {
    pub fn new(device: &wgpu::Device) -> OverlayPipelines {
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
        // Kanten nur textureLoad; Heatmap linear gesampelt (Bindung 2).
        let textur = |binding, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sharpness-overlay-bgl"),
            entries: &[
                // Geo (shared.wgsl): Vertex liest die UV-Matrix, Fragment Linse.
                uniform(
                    5,
                    wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    std::mem::size_of::<Geo>(),
                ),
                uniform(
                    10,
                    wgpu::ShaderStages::FRAGMENT,
                    std::mem::size_of::<OvUniform>(),
                ),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                textur(11, false),
                textur(12, true),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sharpness-overlay-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sharpness_overlay.wgsl"),
            source: wgpu::ShaderSource::Wgsl(sharpness_overlay_wgsl().into()),
        });
        let pipeline = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(OVERLAY_LABEL),
                layout: Some(&layout),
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
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: OVERLAY_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        OverlayPipelines {
            edges: pipeline("fs_edges"),
            heat: pipeline("fs_heat"),
            bgl,
        }
    }

    pub fn for_mode(&self, mode: OverlayMode) -> &wgpu::RenderPipeline {
        match mode {
            OverlayMode::Edges => &self.edges,
            OverlayMode::Heatmap => &self.heat,
        }
    }
}

/// Textur `size` im Format `format` aus `bytes` (`bpp` Bytes je Texel),
/// `TEXTURE_BINDING`, in einem `OutOfMemory`-Bereich.
fn textur(
    gpu: &Gpu,
    label: &str,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    bytes: &[u8],
    bpp: usize,
) -> Result<(wgpu::Texture, wgpu::TextureView), GpuError> {
    let [w, h] = size;
    if w == 0 || h == 0 {
        return Err(GpuError::EmptyImage);
    }
    let max = gpu.limits.max_texture_dimension_2d;
    if w > max || h > max {
        return Err(GpuError::TextureTooLarge {
            width: w,
            height: h,
            max,
        });
    }
    let expected = w as usize * h as usize * bpp;
    if bytes.len() != expected {
        return Err(GpuError::BadLength {
            expected,
            got: bytes.len(),
        });
    }
    let bereich = gpu.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let t = gpu.device.create_texture_with_data(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytes,
    );
    if let Some(e) = pollster::block_on(bereich.pop()) {
        return Err(GpuError::OutOfMemory(e.to_string()));
    }
    let v = t.create_view(&wgpu::TextureViewDescriptor::default());
    Ok((t, v))
}

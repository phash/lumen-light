//! GPU-Teil des Starlet-Entrauschens (N5 Task 6, Rulings 2, 4, 5).
//!
//! Elf Fragment-Paesse (`denoise-h1`, `denoise-v1`, … `denoise-h5`,
//! `denoise-v5`, `denoise-compose`) aus `shaders/denoise.wgsl` rechnen die
//! Quelle in `denoised` (`DENOISE_FORMAT`, Quellgroesse). Die Zwischenpuffer
//! T, A, B, Akkumulator (`Rgba16Float`) und `class_y` (`R16Float`) liegen in
//! einem `Scratch` je Groesse (Pool im `Developer`, hoechstens
//! `SCRATCH_POOL` Groessen); `denoised` selbst haelt der LRU-Cache. Der
//! `Developer` zeichnet die Paesse synchron im Render-Encoder auf, nur bei
//! einem Cache-Fehlschlag (Ruling 2).

use crate::denoise::{DENOISE_FORMAT, DENOISE_LEVELS, DenoiseLevel};
use crate::device::Gpu;
use crate::shader::denoise_wgsl;

/// Format der Zwischenpuffer T, A, B und des Akkumulators (YCbCr linear).
pub(crate) const SCRATCH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Format von `class_y` (`Y(c_1)` linear, Ruling 5).
pub(crate) const CLASS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
/// Hoechstens so viele Puffersaetze (Groessen) haelt der Pool: Proxy und
/// ein Ziehbild.
pub(crate) const SCRATCH_POOL: usize = 2;

/// Labels der horizontalen Paesse je Stufe.
pub(crate) const LABELS_H: [&str; DENOISE_LEVELS] = [
    "denoise-h1",
    "denoise-h2",
    "denoise-h3",
    "denoise-h4",
    "denoise-h5",
];
/// Labels der vertikalen Paesse je Stufe.
pub(crate) const LABELS_V: [&str; DENOISE_LEVELS] = [
    "denoise-v1",
    "denoise-v2",
    "denoise-v3",
    "denoise-v4",
    "denoise-v5",
];
/// Label des letzten Passes.
pub(crate) const LABEL_COMPOSE: &str = "denoise-compose";

/// Pipelines des Vorpasses (ein Layout fuer alle).
pub(crate) struct DenoisePipelines {
    h1: wgpu::RenderPipeline,
    h: wgpu::RenderPipeline,
    v1: wgpu::RenderPipeline,
    v: wgpu::RenderPipeline,
    compose: wgpu::RenderPipeline,
}

/// Bindung 0 = Stufen-Uniform, 1..=3 = Texturen (nur `textureLoad`).
pub(crate) fn layouts(device: &wgpu::Device) -> (wgpu::BindGroupLayout, wgpu::PipelineLayout) {
    let tex = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("denoise-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<DenoiseLevel>() as u64
                    ),
                },
                count: None,
            },
            tex(1),
            tex(2),
            tex(3),
        ],
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("denoise-pl"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    (bgl, pl)
}

/// Farbziel; `add` = additives Blending `One + One` (Akkumulator).
fn ziel(format: wgpu::TextureFormat, add: bool) -> Option<wgpu::ColorTargetState> {
    let summe = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    Some(wgpu::ColorTargetState {
        format,
        blend: add.then_some(wgpu::BlendState {
            color: summe,
            alpha: summe,
        }),
        write_mask: wgpu::ColorWrites::ALL,
    })
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
    label: &str,
    targets: &[Option<wgpu::ColorTargetState>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_denoise"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Baut die fuenf Pipelines (`denoise-h1`, `denoise-h`, `denoise-v1`,
/// `denoise-v`, `denoise-compose`).
pub(crate) fn pipelines(device: &wgpu::Device, layout: &wgpu::PipelineLayout) -> DenoisePipelines {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("denoise.wgsl"),
        source: wgpu::ShaderSource::Wgsl(denoise_wgsl().into()),
    });
    let s = SCRATCH_FORMAT;
    DenoisePipelines {
        h1: pipeline(
            device,
            layout,
            &module,
            "fs_h1",
            "denoise-h1",
            &[ziel(s, false)],
        ),
        h: pipeline(
            device,
            layout,
            &module,
            "fs_h",
            "denoise-h",
            &[ziel(s, false)],
        ),
        v1: pipeline(
            device,
            layout,
            &module,
            "fs_v1",
            "denoise-v1",
            &[ziel(s, false), ziel(s, true), ziel(CLASS_FORMAT, false)],
        ),
        v: pipeline(
            device,
            layout,
            &module,
            "fs_v",
            "denoise-v",
            &[ziel(s, false), ziel(s, true)],
        ),
        compose: pipeline(
            device,
            layout,
            &module,
            "fs_compose",
            "denoise-compose",
            &[ziel(DENOISE_FORMAT, false)],
        ),
    }
}

/// Textur samt Standardsicht.
pub(crate) fn textur(
    gpu: &Gpu,
    label: &str,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> (wgpu::Texture, wgpu::TextureView) {
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let v = t.create_view(&wgpu::TextureViewDescriptor::default());
    (t, v)
}

/// `denoised` in Quellgroesse (Ziel des Compose-Passes, Develop-Bindung 1,
/// Eingang des Detail-Caches, `COPY_SRC` fuer Test-Readbacks).
pub(crate) fn denoised_textur(gpu: &Gpu, size: [u32; 2]) -> (wgpu::Texture, wgpu::TextureView) {
    textur(
        gpu,
        "denoised",
        size,
        DENOISE_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    )
}

/// Zwischenpuffer einer Groesse (Ruling 4: T, A, B, Akkumulator, `class_y`).
pub(crate) struct Scratch {
    pub(crate) size: [u32; 2],
    t: (wgpu::Texture, wgpu::TextureView),
    a: (wgpu::Texture, wgpu::TextureView),
    b: (wgpu::Texture, wgpu::TextureView),
    acc: (wgpu::Texture, wgpu::TextureView),
    class_y: (wgpu::Texture, wgpu::TextureView),
}

impl Scratch {
    pub(crate) fn new(gpu: &Gpu, size: [u32; 2]) -> Scratch {
        let u = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        Scratch {
            size,
            t: textur(gpu, "denoise-t", size, SCRATCH_FORMAT, u),
            a: textur(gpu, "denoise-a", size, SCRATCH_FORMAT, u),
            b: textur(gpu, "denoise-b", size, SCRATCH_FORMAT, u),
            acc: textur(gpu, "denoise-acc", size, SCRATCH_FORMAT, u),
            class_y: textur(gpu, "denoise-class-y", size, CLASS_FORMAT, u),
        }
    }
}

/// Was `encode` braucht: Layout, Pipelines, die fuenf Stufen-Puffer (schon
/// beschrieben) und ein 1x1-Platzhalter fuer ungenutzte Texturbindungen.
pub(crate) struct Ressourcen<'a> {
    pub(crate) bgl: &'a wgpu::BindGroupLayout,
    pub(crate) pipelines: &'a DenoisePipelines,
    pub(crate) levels: &'a [wgpu::Buffer; DENOISE_LEVELS],
    pub(crate) platzhalter: &'a wgpu::TextureView,
}

fn anhang(view: &wgpu::TextureView, clear: bool) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: if clear {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            } else {
                wgpu::LoadOp::Load
            },
            store: wgpu::StoreOp::Store,
        },
    })
}

#[allow(clippy::too_many_arguments)]
fn pass(
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    res: &Ressourcen<'_>,
    label: &'static str,
    pipe: &wgpu::RenderPipeline,
    level: usize,
    tex: [&wgpu::TextureView; 3],
    targets: &[Option<wgpu::RenderPassColorAttachment<'_>>],
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) {
    let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("denoise-bg"),
        layout: res.bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: res.levels[level].as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(tex[0]),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(tex[1]),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(tex[2]),
            },
        ],
    });
    let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: targets,
        depth_stencil_attachment: None,
        timestamp_writes,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    p.set_pipeline(pipe);
    p.set_bind_group(0, &bg, &[]);
    p.draw(0..3, 0..1);
}

/// Zeichnet die elf Paesse von `src` (Quelle, sRGB) nach `ziel` (`denoised`)
/// auf. Der Anfangs-Zeitstempel aus `timestamp_writes` geht an den ersten
/// Pass, der End-Zeitstempel (falls gesetzt, `__time_denoise_only`) an
/// `denoise-compose`. `nach_pass` laeuft nach jedem Pass mit dessen Label
/// (N6 `render_uncached`: ein Command-Buffer je Pass). Rueckgabe: Labels in
/// Reihenfolge.
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode(
    gpu: &Gpu,
    encoder: &mut wgpu::CommandEncoder,
    res: &Ressourcen<'_>,
    src: &wgpu::TextureView,
    sc: &Scratch,
    ziel: &wgpu::TextureView,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    nach_pass: &mut dyn FnMut(&mut wgpu::CommandEncoder, &'static str),
) -> Vec<&'static str> {
    let (mut timestamp_writes, mut ts_ende) = match timestamp_writes {
        Some(w) => (
            Some(wgpu::RenderPassTimestampWrites {
                query_set: w.query_set,
                beginning_of_pass_write_index: w.beginning_of_pass_write_index,
                end_of_pass_write_index: None,
            }),
            w.end_of_pass_write_index
                .map(|i| wgpu::RenderPassTimestampWrites {
                    query_set: w.query_set,
                    beginning_of_pass_write_index: None,
                    end_of_pass_write_index: Some(i),
                }),
        ),
        None => (None, None),
    };
    let leer = res.platzhalter;
    let pl = res.pipelines;
    let mut labels = Vec::with_capacity(2 * DENOISE_LEVELS + 1);
    for i in 0..DENOISE_LEVELS {
        // Stufe i+1 liest c_i aus `prev`, schreibt c_{i+1} nach `next`;
        // nach Stufe 5 liegt c_5 in A.
        let (prev, next) = match i {
            0 => (src, &sc.a.1),
            _ if i % 2 == 1 => (&sc.a.1, &sc.b.1),
            _ => (&sc.b.1, &sc.a.1),
        };
        let h = if i == 0 { &pl.h1 } else { &pl.h };
        pass(
            gpu,
            encoder,
            res,
            LABELS_H[i],
            h,
            i,
            [prev, leer, leer],
            &[anhang(&sc.t.1, false)],
            timestamp_writes.take(),
        );
        nach_pass(encoder, LABELS_H[i]);
        if i == 0 {
            pass(
                gpu,
                encoder,
                res,
                LABELS_V[i],
                &pl.v1,
                i,
                [&sc.t.1, src, leer],
                &[
                    anhang(next, false),
                    anhang(&sc.acc.1, true),
                    anhang(&sc.class_y.1, false),
                ],
                None,
            );
        } else {
            pass(
                gpu,
                encoder,
                res,
                LABELS_V[i],
                &pl.v,
                i,
                [&sc.t.1, prev, &sc.class_y.1],
                &[anhang(next, false), anhang(&sc.acc.1, false)],
                None,
            );
        }
        nach_pass(encoder, LABELS_V[i]);
        labels.push(LABELS_H[i]);
        labels.push(LABELS_V[i]);
    }
    pass(
        gpu,
        encoder,
        res,
        LABEL_COMPOSE,
        &pl.compose,
        0,
        [&sc.a.1, &sc.acc.1, src],
        &[anhang(ziel, false)],
        ts_ende.take(),
    );
    nach_pass(encoder, LABEL_COMPOSE);
    labels.push(LABEL_COMPOSE);
    labels
}

/// Schreibt die Stufen-Uniforms in die fuenf Puffer.
pub(crate) fn schreibe_stufen(
    gpu: &Gpu,
    buffers: &[wgpu::Buffer; DENOISE_LEVELS],
    levels: &[DenoiseLevel; DENOISE_LEVELS],
) {
    for (b, l) in buffers.iter().zip(levels) {
        gpu.queue.write_buffer(b, 0, bytemuck::bytes_of(l));
    }
}

/// Die fuenf Stufen-Puffer (einmal je `Developer` angelegt).
pub(crate) fn stufen_puffer(device: &wgpu::Device) -> [wgpu::Buffer; DENOISE_LEVELS] {
    std::array::from_fn(|i| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(LABELS_V[i]),
            size: std::mem::size_of::<DenoiseLevel>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    })
}

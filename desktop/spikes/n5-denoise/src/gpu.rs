//! GPU-Teil des Spikes: Starlet-Vorpass (Fragment nach Ruling 4 und
//! Compute-Variante), Detail-Cache-Prototyp, Zeitstempel, Readback.

use lumen_gpu::{Gpu, SourceTexture};

use crate::starlet::{DnParams, LEVELS, LevelTable, level_factors};

pub const DENOISED: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const SCRATCH: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const CLASS16: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
pub const CLASS32: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
pub const DETAIL: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// Uniform einer Stufe (160 B), gleiches Layout wie `struct Level` im WGSL.
/// Runde 3: `sigma[k]` = (s_Y, s_Cb, s_Cr, 0) der Stufe fuer Klasse k
/// (Stufentabelle statt eines sigma fuer alle Stufen).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Level {
    pub sigma: [[f32; 4]; 8],
    pub gains: [f32; 4],
    pub step: u32,
    pub level: u32,
    /// `_pad[0]` = Schwellenform (1 Garrote, 0 Soft), Runde 2.
    pub _pad: [u32; 2],
}

pub fn level_uniforms(table: &LevelTable, p: &DnParams) -> [Level; LEVELS] {
    let g = crate::starlet::guide_factors();
    let k = crate::starlet::noise_factors();
    std::array::from_fn(|i| {
        let (fl, fc) = level_factors(p, i + 1);
        let t = &table[i];
        Level {
            sigma: std::array::from_fn(|c| [t[0][c], t[1][c], t[2][c], 0.0]),
            // z = k_i/g_i (Fuehrung gegen g_i * s_i/k_i), w = E0 (0 = aus).
            gains: [fl, fc, (k[i] / g[i]) as f32, p.cp_e0],
            step: 1 << i,
            level: i as u32 + 1,
            _pad: [u32::from(p.garrote), 0],
        }
    })
}

pub struct Tex {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
}

pub fn tex(
    gpu: &Gpu,
    label: &str,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> Tex {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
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
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Tex { texture, view }
}

/// Zwischenpuffer einer Groesse. `t, a, b, acc, class16, denoised, detail`
/// = Fragment-Pfad (Speicherrechnung); `acc2, class32` nur Compute.
pub struct Scratch {
    pub w: u32,
    pub h: u32,
    pub t: Tex,
    pub a: Tex,
    pub b: Tex,
    pub acc: Tex,
    pub class16: Tex,
    /// Variante B (Runde 3): sRGB-Position von Y(c_1) je Pixel (R16Float),
    /// einmal in Stufe 1 gerechnet statt `linear_to_srgb` je Stufe.
    pub sigma_map: Tex,
    pub denoised: Tex,
    pub detail: Tex,
    pub acc2: Option<Tex>,
    pub class32: Option<Tex>,
}

impl Scratch {
    pub fn new(gpu: &Gpu, w: u32, h: u32, compute: bool) -> Scratch {
        use wgpu::TextureUsages as U;
        let base = U::TEXTURE_BINDING | U::RENDER_ATTACHMENT | U::COPY_SRC;
        let st = if compute {
            U::STORAGE_BINDING
        } else {
            U::empty()
        };
        Scratch {
            w,
            h,
            t: tex(gpu, "dn-t", w, h, SCRATCH, base | st),
            a: tex(gpu, "dn-a", w, h, SCRATCH, base | st),
            b: tex(gpu, "dn-b", w, h, SCRATCH, base | st),
            acc: tex(gpu, "dn-acc", w, h, SCRATCH, base | st),
            class16: tex(gpu, "dn-class16", w, h, CLASS16, base),
            sigma_map: tex(gpu, "dn-srgb-pos", w, h, CLASS16, base),
            denoised: tex(gpu, "denoised", w, h, DENOISED, base),
            detail: tex(gpu, "detail-cache", w, h, DETAIL, base),
            acc2: compute.then(|| tex(gpu, "dn-acc2", w, h, SCRATCH, base | st)),
            class32: compute
                .then(|| tex(gpu, "dn-class32", w, h, CLASS32, U::TEXTURE_BINDING | st)),
        }
    }

    /// Zusaetzlicher GPU-Speicher des Fragment-Pfads in Byte (Ruling 13).
    pub fn fragment_bytes(&self) -> u64 {
        let px = u64::from(self.w) * u64::from(self.h);
        px * (8 * 4 + 2 + 8 + 16)
    }

    /// Variante B Runde 2 (sigma-Karte Rgba16Float statt R16Float), nur
    /// Vergleich; Runde 3 nutzt R16Float wie `fragment_bytes`.
    pub fn fragment_b_bytes(&self) -> u64 {
        let px = u64::from(self.w) * u64::from(self.h);
        px * (8 * 4 + 8 + 8 + 16)
    }
}

pub struct Denoiser {
    bgl: wgpu::BindGroupLayout,
    h1: wgpu::RenderPipeline,
    h: wgpu::RenderPipeline,
    v1: wgpu::RenderPipeline,
    v: wgpu::RenderPipeline,
    compose: wgpu::RenderPipeline,
    v1b: wgpu::RenderPipeline,
    vb: wgpu::RenderPipeline,
    detail_bgl: wgpu::BindGroupLayout,
    detail: wgpu::RenderPipeline,
    cs_bgl: wgpu::BindGroupLayout,
    cs_h1: wgpu::ComputePipeline,
    cs_h: wgpu::ComputePipeline,
    cs_v1: wgpu::ComputePipeline,
    cs_v: wgpu::ComputePipeline,
    bufs: Vec<wgpu::Buffer>,
    dummy: Tex,
    dummy_st16: Tex,
    dummy_st32: Tex,
}

fn tex_entry(binding: u32, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Level>() as u64),
        },
        count: None,
    }
}

fn storage_entry(binding: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

fn target(format: wgpu::TextureFormat, add: bool) -> Option<wgpu::ColorTargetState> {
    let blend = add.then_some(wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    });
    Some(wgpu::ColorTargetState {
        format,
        blend,
        write_mask: wgpu::ColorWrites::ALL,
    })
}

fn render_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
    targets: &[Option<wgpu::ColorTargetState>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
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
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn compute_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: Some(layout),
        module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

/// Zeitstempel: 0 Anfang des ersten Vorpasses, 1 Ende `compose`,
/// 2 Anfang `detail-cache`, 3 Ende `detail-cache`.
pub struct Stamps {
    pub set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period_ns: f64,
}

impl Stamps {
    pub fn new(gpu: &Gpu) -> Stamps {
        Stamps {
            set: gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("spike-ts"),
                ty: wgpu::QueryType::Timestamp,
                count: 4,
            }),
            resolve: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("spike-ts-resolve"),
                size: 32,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("spike-ts-read"),
                size: 32,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            period_ns: f64::from(gpu.queue.get_timestamp_period()),
        }
    }

    pub fn resolve(&self, enc: &mut wgpu::CommandEncoder) {
        enc.resolve_query_set(&self.set, 0..4, &self.resolve, 0);
        enc.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, 32);
    }

    /// (Vorpass ms, Detail-Cache ms, Vorpass + Detail ms); wartet auf die GPU.
    pub fn read(&self, gpu: &Gpu) -> (f64, f64, f64) {
        self.read
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll");
        let t: Vec<u64> = {
            let d = self.read.slice(..).get_mapped_range().expect("range");
            bytemuck::pod_collect_to_vec(&d)
        };
        self.read.unmap();
        let ms = |a: u64, b: u64| b.saturating_sub(a) as f64 * self.period_ns / 1e6;
        (ms(t[0], t[1]), ms(t[2], t[3]), ms(t[0], t[3]))
    }
}

fn ts_writes(
    st: Option<&Stamps>,
    begin: Option<u32>,
    end: Option<u32>,
) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
    st.map(|s| wgpu::RenderPassTimestampWrites {
        query_set: &s.set,
        beginning_of_pass_write_index: begin,
        end_of_pass_write_index: end,
    })
}

fn stamp_of<'a>(
    pp: Option<&'a wgpu::QuerySet>,
    st: Option<&'a Stamps>,
    j: &mut u32,
    first: bool,
    last: bool,
) -> Option<wgpu::RenderPassTimestampWrites<'a>> {
    if let Some(q) = pp {
        let w = wgpu::RenderPassTimestampWrites {
            query_set: q,
            beginning_of_pass_write_index: Some(2 * *j),
            end_of_pass_write_index: Some(2 * *j + 1),
        };
        *j += 1;
        return Some(w);
    }
    match (first, last) {
        (true, _) => ts_writes(st, Some(0), None),
        (_, true) => ts_writes(st, None, Some(1)),
        _ => None,
    }
}

fn cs_ts_writes(
    st: Option<&Stamps>,
    begin: Option<u32>,
) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
    st.and_then(|s| {
        begin.map(|b| wgpu::ComputePassTimestampWrites {
            query_set: &s.set,
            beginning_of_pass_write_index: Some(b),
            end_of_pass_write_index: None,
        })
    })
}

fn att(view: &wgpu::TextureView, clear: bool) -> Option<wgpu::RenderPassColorAttachment<'_>> {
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

impl Denoiser {
    pub fn new(gpu: &Gpu) -> Denoiser {
        let device = &gpu.device;
        let frag = wgpu::ShaderStages::FRAGMENT;
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dn-bgl"),
            entries: &[
                uniform_entry(0, frag),
                tex_entry(1, frag),
                tex_entry(2, frag),
                tex_entry(3, frag),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dn-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("denoise.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("denoise.wgsl").into()),
        });
        let h1 = render_pipeline(device, &pl, &module, "fs_h1", &[target(SCRATCH, false)]);
        let h = render_pipeline(device, &pl, &module, "fs_h", &[target(SCRATCH, false)]);
        let v1 = render_pipeline(
            device,
            &pl,
            &module,
            "fs_v1",
            &[
                target(SCRATCH, false),
                target(SCRATCH, true),
                target(CLASS16, false),
            ],
        );
        let v = render_pipeline(
            device,
            &pl,
            &module,
            "fs_v",
            &[target(SCRATCH, false), target(SCRATCH, true)],
        );
        let compose = render_pipeline(
            device,
            &pl,
            &module,
            "fs_compose",
            &[target(DENOISED, false)],
        );
        let v1b = render_pipeline(
            device,
            &pl,
            &module,
            "fs_v1b",
            &[
                target(SCRATCH, false),
                target(SCRATCH, true),
                target(CLASS16, false),
            ],
        );
        let vb = render_pipeline(
            device,
            &pl,
            &module,
            "fs_vb",
            &[target(SCRATCH, false), target(SCRATCH, true)],
        );

        let detail_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("detail-bgl"),
            entries: &[tex_entry(0, frag)],
        });
        let dpl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("detail-pl"),
            bind_group_layouts: &[Some(&detail_bgl)],
            immediate_size: 0,
        });
        let dmod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("detail_cache.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("detail_cache.wgsl").into()),
        });
        let detail = render_pipeline(device, &dpl, &dmod, "fs_detail", &[target(DETAIL, false)]);

        let comp = wgpu::ShaderStages::COMPUTE;
        let cs_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("dn-cs-bgl"),
            entries: &[
                uniform_entry(0, comp),
                tex_entry(1, comp),
                tex_entry(2, comp),
                tex_entry(3, comp),
                tex_entry(4, comp),
                storage_entry(5, SCRATCH),
                storage_entry(6, SCRATCH),
                storage_entry(7, CLASS32),
            ],
        });
        let cpl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dn-cs-pl"),
            bind_group_layouts: &[Some(&cs_bgl)],
            immediate_size: 0,
        });
        let cmod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("denoise_cs.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("denoise_cs.wgsl").into()),
        });
        let bufs = (0..LEVELS)
            .map(|i| {
                gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&format!("dn-level-{}", i + 1)),
                    size: std::mem::size_of::<Level>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .collect();
        use wgpu::TextureUsages as U;
        Denoiser {
            bgl,
            h1,
            h,
            v1,
            v,
            compose,
            v1b,
            vb,
            detail_bgl,
            detail,
            cs_h1: compute_pipeline(device, &cpl, &cmod, "cs_h1"),
            cs_h: compute_pipeline(device, &cpl, &cmod, "cs_h"),
            cs_v1: compute_pipeline(device, &cpl, &cmod, "cs_v1"),
            cs_v: compute_pipeline(device, &cpl, &cmod, "cs_v"),
            cs_bgl,
            bufs,
            dummy: tex(gpu, "dummy", 1, 1, SCRATCH, U::TEXTURE_BINDING),
            dummy_st16: tex(gpu, "dummy-st16", 1, 1, SCRATCH, U::STORAGE_BINDING),
            dummy_st32: tex(gpu, "dummy-st32", 1, 1, CLASS32, U::STORAGE_BINDING),
        }
    }

    pub fn write_levels(&self, gpu: &Gpu, levels: &[Level; LEVELS]) {
        for (b, l) in self.bufs.iter().zip(levels) {
            gpu.queue.write_buffer(b, 0, bytemuck::bytes_of(l));
        }
    }

    fn bg(
        &self,
        gpu: &Gpu,
        level: usize,
        a: &wgpu::TextureView,
        b: &wgpu::TextureView,
        c: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("dn-bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.bufs[level].as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(a),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(b),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(c),
                },
            ],
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(
        enc: &mut wgpu::CommandEncoder,
        label: &str,
        pipe: &wgpu::RenderPipeline,
        bg: &wgpu::BindGroup,
        targets: &[Option<wgpu::RenderPassColorAttachment<'_>>],
        ts: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: targets,
            depth_stencil_attachment: None,
            timestamp_writes: ts,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        p.set_pipeline(pipe);
        p.set_bind_group(0, bg, &[]);
        p.draw(0..3, 0..1);
    }

    /// Fragment-Vorpass (11 Paesse) von `src` nach `sc.denoised`.
    /// `b`: Variante B (sigma-Karte statt Y(c_1), Messung). `pp`: Zeitstempel
    /// je Pass (Anfang 2j, Ende 2j+1; ersetzt `st`).
    #[allow(clippy::too_many_arguments)]
    pub fn encode_fragment(
        &self,
        gpu: &Gpu,
        enc: &mut wgpu::CommandEncoder,
        src: &wgpu::TextureView,
        sc: &Scratch,
        st: Option<&Stamps>,
        b: bool,
        pp: Option<&wgpu::QuerySet>,
    ) {
        let d = &self.dummy.view;
        let mut j = 0u32;
        let mut stamp = |first: bool, last: bool| stamp_of(pp, st, &mut j, first, last);
        let class = if b {
            &sc.sigma_map.view
        } else {
            &sc.class16.view
        };
        for i in 0..LEVELS {
            // Stufe i+1 liest c_i aus prev, schreibt c_{i+1} nach next.
            let (prev, next) = match i {
                0 => (src, &sc.a.view),
                _ if i % 2 == 1 => (&sc.a.view, &sc.b.view),
                _ => (&sc.b.view, &sc.a.view),
            };
            let bg_h = self.bg(gpu, i, prev, d, d);
            let (pipe_h, label_h) = if i == 0 {
                (&self.h1, "denoise-h1")
            } else {
                (&self.h, "denoise-h")
            };
            Self::pass(
                enc,
                label_h,
                pipe_h,
                &bg_h,
                &[att(&sc.t.view, false)],
                stamp(i == 0, false),
            );
            if i == 0 {
                let bg_v = self.bg(gpu, i, &sc.t.view, src, d);
                Self::pass(
                    enc,
                    "denoise-v1",
                    if b { &self.v1b } else { &self.v1 },
                    &bg_v,
                    &[att(next, false), att(&sc.acc.view, true), att(class, false)],
                    stamp(false, false),
                );
            } else {
                let bg_v = self.bg(gpu, i, &sc.t.view, prev, class);
                Self::pass(
                    enc,
                    "denoise-v",
                    if b { &self.vb } else { &self.v },
                    &bg_v,
                    &[att(next, false), att(&sc.acc.view, false)],
                    stamp(false, false),
                );
            }
        }
        // Nach Stufe 5 liegt c_5 in a.
        let bg_c = self.bg(gpu, 0, &sc.a.view, &sc.acc.view, src);
        Self::pass(
            enc,
            "denoise-compose",
            &self.compose,
            &bg_c,
            &[att(&sc.denoised.view, false)],
            stamp(false, true),
        );
    }

    /// Compute-Vorpass (10 Dispatches + Fragment-compose).
    pub fn encode_compute(
        &self,
        gpu: &Gpu,
        enc: &mut wgpu::CommandEncoder,
        src: &wgpu::TextureView,
        sc: &Scratch,
        st: Option<&Stamps>,
    ) {
        let d = &self.dummy.view;
        let acc2 = &sc.acc2.as_ref().expect("compute-Scratch").view;
        let class32 = &sc.class32.as_ref().expect("compute-Scratch").view;
        let (w, h) = (sc.w, sc.h);
        for i in 0..LEVELS {
            let (prev, next) = match i {
                0 => (src, &sc.a.view),
                _ if i % 2 == 1 => (&sc.a.view, &sc.b.view),
                _ => (&sc.b.view, &sc.a.view),
            };
            // Akkumulator: Stufe 1 -> acc, 2 -> acc2, 3 -> acc, ...
            let (acc_in, acc_out) = if i % 2 == 0 {
                (acc2, &sc.acc.view)
            } else {
                (&sc.acc.view, acc2)
            };
            let cs_bg = |a: &wgpu::TextureView,
                         b: &wgpu::TextureView,
                         c: &wgpu::TextureView,
                         dd: &wgpu::TextureView,
                         oc: &wgpu::TextureView,
                         oa: &wgpu::TextureView,
                         ok: &wgpu::TextureView| {
                let views = [a, b, c, dd, oc, oa, ok];
                let mut entries = vec![wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.bufs[i].as_entire_binding(),
                }];
                for (j, v) in views.iter().enumerate() {
                    entries.push(wgpu::BindGroupEntry {
                        binding: j as u32 + 1,
                        resource: wgpu::BindingResource::TextureView(v),
                    });
                }
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("dn-cs-bg"),
                    layout: &self.cs_bgl,
                    entries: &entries,
                })
            };
            let bg_h = cs_bg(
                prev,
                d,
                d,
                d,
                &sc.t.view,
                &self.dummy_st16.view,
                &self.dummy_st32.view,
            );
            {
                let mut p = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("denoise-cs-h"),
                    timestamp_writes: cs_ts_writes(st, (i == 0).then_some(0)),
                });
                p.set_pipeline(if i == 0 { &self.cs_h1 } else { &self.cs_h });
                p.set_bind_group(0, &bg_h, &[]);
                p.dispatch_workgroups(w.div_ceil(64), h.div_ceil(4), 1);
            }
            let bg_v = if i == 0 {
                cs_bg(&sc.t.view, src, d, d, next, acc_out, class32)
            } else {
                cs_bg(
                    &sc.t.view,
                    prev,
                    class32,
                    acc_in,
                    next,
                    acc_out,
                    &self.dummy_st32.view,
                )
            };
            {
                let mut p = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("denoise-cs-v"),
                    timestamp_writes: None,
                });
                p.set_pipeline(if i == 0 { &self.cs_v1 } else { &self.cs_v });
                p.set_bind_group(0, &bg_v, &[]);
                p.dispatch_workgroups(w.div_ceil(4), h.div_ceil(64), 1);
            }
        }
        // Stufe 5 (i = 4) schreibt acc und a.
        let bg_c = self.bg(gpu, 0, &sc.a.view, &sc.acc.view, src);
        Self::pass(
            enc,
            "denoise-compose",
            &self.compose,
            &bg_c,
            &[att(&sc.denoised.view, false)],
            ts_writes(st, None, Some(1)),
        );
    }

    /// Detail-Cache-Prototyp aus `sc.denoised`.
    pub fn encode_detail(
        &self,
        gpu: &Gpu,
        enc: &mut wgpu::CommandEncoder,
        sc: &Scratch,
        st: Option<&Stamps>,
    ) {
        let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("detail-bg"),
            layout: &self.detail_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&sc.denoised.view),
            }],
        });
        Self::pass(
            enc,
            "detail-cache",
            &self.detail,
            &bg,
            &[att(&sc.detail.view, false)],
            ts_writes(st, Some(2), Some(3)),
        );
    }
}

/// `sc.denoised` als Quelle fuer `Developer` (gleiches Format wie die
/// Quelltextur, `Rgba16Float`).
pub fn as_source(sc: &Scratch) -> SourceTexture {
    SourceTexture {
        texture: sc.denoised.texture.clone(),
        view: sc.denoised.view.clone(),
        width: sc.w,
        height: sc.h,
    }
}

fn half_to_f32(h: u16) -> f32 {
    let s = u32::from(h >> 15);
    let e = u32::from((h >> 10) & 0x1f);
    let m = u32::from(h & 0x3ff);
    let bits = if e == 0 {
        if m == 0 {
            s << 31
        } else {
            // Subnormal: normalisieren.
            let mut e2 = 127 - 15 + 1;
            let mut m2 = m;
            while m2 & 0x400 == 0 {
                m2 <<= 1;
                e2 -= 1;
            }
            (s << 31) | ((e2 as u32) << 23) | ((m2 & 0x3ff) << 13)
        }
    } else if e == 31 {
        (s << 31) | (0xff << 23) | (m << 13)
    } else {
        (s << 31) | ((e + 127 - 15) << 23) | (m << 13)
    };
    f32::from_bits(bits)
}

/// Liest eine `Rgba16Float`-Textur zurueck (wartet).
pub fn read_rgba16f(gpu: &Gpu, t: &wgpu::Texture, w: u32, h: u32) -> Vec<[f32; 4]> {
    let row = w * 8;
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("spike-read"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: t,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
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
    gpu.queue.submit([enc.finish()]);
    buf.slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let data = buf.slice(..).get_mapped_range().expect("range");
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h as usize {
        let r = &data[y * padded as usize..y * padded as usize + row as usize];
        for px in r.chunks_exact(8) {
            let v: [u16; 4] =
                std::array::from_fn(|i| u16::from_le_bytes([px[2 * i], px[2 * i + 1]]));
            out.push(v.map(half_to_f32));
        }
    }
    out
}

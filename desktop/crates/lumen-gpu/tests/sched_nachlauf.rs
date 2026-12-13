//! Review r2 GPU-1: `submit_background` wartet in kurzen Scheiben auf die
//! GPU. Ein langes `device.poll(Wait)` haelt in wgpu-core eine Lesesperre,
//! die `Texture::destroy` (und `SurfaceTexture::present` auf dem UI-Thread)
//! als Schreibsperre brauchen: der UI-Thread hing dann so lange wie der
//! Hintergrund-Pass. Im Nachlauf fragt das Warten `stop()` je Scheibe.
//!
//! Der lange Pass besteht aus vielen kurzen Compute-Dispatches (je ~5 ms,
//! zusammen ~750 ms), damit kein einzelner Dispatch in die
//! Hang-Erkennung des Treibers laeuft.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use lumen_gpu::sched::{GpuScheduler, SystemSchedClock};
use lumen_gpu::{Gpu, GpuError, is_software_adapter};

/// Laengste erlaubte Blockade des „UI-Threads“.
const MAX_BLOCK: Duration = Duration::from_millis(200);
/// Gesamtdauer des Hintergrund-Passes.
const PASS_ZIEL: Duration = Duration::from_millis(750);

const SHADER: &str = r"
@group(0) @binding(0) var<storage, read_write> buf: array<u32>;
@group(0) @binding(1) var<uniform> n: vec4<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var x = id.x;
    for (var i = 0u; i < n.x; i++) {
        x = x * 1664525u + 1013904223u;
    }
    buf[id.x] = x;
}
";

const INVOCATIONS: u32 = 64 * 256;

fn gpu() -> &'static Gpu {
    static GPU: OnceLock<Gpu> = OnceLock::new();
    GPU.get_or_init(|| Gpu::headless().expect("GPU fuer den Test noetig"))
}

/// Die Tests messen Zeiten auf demselben Geraet: nacheinander.
fn seriell() -> std::sync::MutexGuard<'static, ()> {
    static M: Mutex<()> = Mutex::new(());
    M.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct Last {
    pipeline: wgpu::ComputePipeline,
    bind: wgpu::BindGroup,
    uniform: wgpu::Buffer,
}

impl Last {
    fn neu(gpu: &Gpu) -> Last {
        let d = &gpu.device;
        let modul = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("last"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("last"),
            layout: None,
            module: &modul,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("last-buf"),
            size: u64::from(INVOCATIONS) * 4,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let uniform = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("last-n"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("last"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        Last {
            pipeline,
            bind,
            uniform,
        }
    }

    fn befehle(&self, gpu: &Gpu, iterationen: u32, dispatches: u32) -> wgpu::CommandBuffer {
        gpu.queue.write_buffer(
            &self.uniform,
            0,
            bytemuck_u32x4([iterationen, 0, 0, 0]).as_slice(),
        );
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("last"),
            });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            for _ in 0..dispatches {
                pass.dispatch_workgroups(INVOCATIONS / 64, 1, 1);
            }
        }
        enc.finish()
    }

    /// Dauer eines Laufs, direkt eingereicht und abgewartet.
    fn messen(&self, gpu: &Gpu, iterationen: u32, dispatches: u32) -> Duration {
        let cmd = self.befehle(gpu, iterationen, dispatches);
        let t = Instant::now();
        let idx = gpu.queue.submit([cmd]);
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(idx),
                timeout: Some(Duration::from_secs(30)),
            })
            .expect("Messlauf");
        t.elapsed()
    }

    /// Iterationen je Dispatch fuer ~5 ms und Anzahl Dispatches fuer
    /// `PASS_ZIEL`. Erst ein Aufwaermlauf (Pipeline-Anlage im Treiber),
    /// dann je Stufe 10 Dispatches gemessen.
    fn kalibrieren(&self, gpu: &Gpu) -> (u32, u32) {
        let _ = self.messen(gpu, 1, 1);
        let mut it = 256u32;
        loop {
            let je = self.messen(gpu, it, 10) / 10;
            if je >= Duration::from_millis(5) || it >= 1 << 24 {
                let dispatches = (PASS_ZIEL.as_secs_f64() / je.as_secs_f64()).ceil() as u32;
                return (it, dispatches.clamp(1, 4000));
            }
            it *= 2;
        }
    }
}

fn bytemuck_u32x4(v: [u32; 4]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Laengste Dauer eines `Texture::destroy` (Schreibsperre in wgpu-core),
/// solange `laeuft` gesetzt ist.
fn laengste_blockade(gpu: &Gpu, laeuft: &AtomicBool) -> (Duration, usize) {
    let mut max = Duration::ZERO;
    let mut n = 0;
    while laeuft.load(Ordering::SeqCst) {
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui"),
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let t = Instant::now();
        tex.destroy();
        max = max.max(t.elapsed());
        n += 1;
        std::thread::sleep(Duration::from_millis(2));
    }
    (max, n)
}

/// Fuehrt `f` mit Waechter aus: haengt es, scheitert der Test nach 120 s.
fn mit_waechter(f: impl FnOnce() + Send + 'static) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        f();
        let _ = tx.send(());
    });
    match rx.recv_timeout(Duration::from_secs(120)) {
        Ok(()) => {}
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("Testthread abgebrochen"),
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("Test haengt (> 120 s)"),
    }
}

fn software() -> bool {
    let sw = is_software_adapter(&gpu().adapter_info);
    if sw {
        eprintln!("SKIP sched_nachlauf (Software-Adapter)");
    }
    sw
}

/// Ein langer Hintergrund-Pass blockiert `Texture::destroy` auf einem
/// anderen Thread hoechstens eine Poll-Scheibe lang (vor dem Fix: den
/// ganzen Pass).
#[test]
fn langer_pass_blockiert_ui_nicht() {
    let _s = seriell();
    if software() {
        return;
    }
    mit_waechter(|| {
        let gpu = gpu();
        let last = Last::neu(gpu);
        let (it, dispatches) = last.kalibrieren(gpu);
        let sched = GpuScheduler::new(Arc::new(SystemSchedClock::new()));
        let laeuft = Arc::new(AtomicBool::new(true));
        let cmd = last.befehle(gpu, it, dispatches);
        let l = Arc::clone(&laeuft);
        let s = Arc::clone(&sched);
        let hg = std::thread::spawn(move || {
            let t = Instant::now();
            let r = s.submit_background(&gpu.device, &gpu.queue, cmd, 1.0);
            l.store(false, Ordering::SeqCst);
            (r, t.elapsed())
        });
        let (max, n) = laengste_blockade(gpu, &laeuft);
        let (r, dauer) = hg.join().expect("Hintergrund-Thread");
        eprintln!("Pass {dauer:?} ({dispatches} x {it}), {n} destroy, laengste {max:?}");
        assert!(r.is_ok(), "{r:?}");
        assert!(
            dauer >= Duration::from_millis(300),
            "Pass zu kurz: {dauer:?}"
        );
        assert!(max < MAX_BLOCK, "UI blockiert {max:?}");
    });
}

// --- ab hier Testhaken `__set_submit_timeout` (neu mit dem Fix) ---

/// Im Nachlauf (Grenze 0) blockiert das Warten den UI-Thread ebenfalls
/// hoechstens eine Scheibe; das Ergebnis bleibt „nach 5 s nicht fertig“.
#[test]
fn nachlauf_blockiert_ui_nicht() {
    let _s = seriell();
    if software() {
        return;
    }
    mit_waechter(|| {
        let gpu = gpu();
        let last = Last::neu(gpu);
        let (it, dispatches) = last.kalibrieren(gpu);
        let sched = GpuScheduler::new(Arc::new(SystemSchedClock::new()));
        sched.__set_submit_timeout(Duration::ZERO);
        let laeuft = Arc::new(AtomicBool::new(true));
        let cmd = last.befehle(gpu, it, dispatches);
        let l = Arc::clone(&laeuft);
        let s = Arc::clone(&sched);
        let hg = std::thread::spawn(move || {
            let t = Instant::now();
            let r = s.submit_background(&gpu.device, &gpu.queue, cmd, 1.0);
            l.store(false, Ordering::SeqCst);
            (r, t.elapsed(), s.in_flight())
        });
        let (max, n) = laengste_blockade(gpu, &laeuft);
        let (r, dauer, belegt) = hg.join().expect("Hintergrund-Thread");
        eprintln!("Nachlauf {dauer:?}, {n} destroy, laengste {max:?}");
        assert!(matches!(r, Err(GpuError::Readback(_))), "{r:?}");
        assert!(
            dauer >= Duration::from_millis(300),
            "Pass zu kurz: {dauer:?}"
        );
        assert!(!belegt, "Platz nach dem Nachlauf frei");
        assert!(max < MAX_BLOCK, "UI blockiert {max:?}");
    });
}

/// `stop()` im Nachlauf beendet das Warten nach hoechstens einer Scheibe;
/// der Platz „in Arbeit“ bleibt belegt, bis die Einreichung fertig ist.
#[test]
fn nachlauf_fragt_stop() {
    let _s = seriell();
    if software() {
        return;
    }
    mit_waechter(|| {
        let gpu = gpu();
        let last = Last::neu(gpu);
        let (it, dispatches) = last.kalibrieren(gpu);
        let sched = GpuScheduler::new(Arc::new(SystemSchedClock::new()));
        sched.__set_submit_timeout(Duration::ZERO);
        let cmd = last.befehle(gpu, it, dispatches);
        let stop = Arc::new(AtomicBool::new(false));
        let st = Arc::clone(&stop);
        let s = Arc::clone(&sched);
        let hg = std::thread::spawn(move || {
            let r = s.submit_background_or_stop(&gpu.device, &gpu.queue, cmd, 1.0, &|| {
                st.load(Ordering::SeqCst)
            });
            (r, Instant::now(), s.in_flight())
        });
        std::thread::sleep(Duration::from_millis(50));
        let gesetzt = Instant::now();
        stop.store(true, Ordering::SeqCst);
        let (r, ende, belegt) = hg.join().expect("Hintergrund-Thread");
        let nach_stop = ende.saturating_duration_since(gesetzt);
        eprintln!("Rueckkehr {nach_stop:?} nach stop");
        assert!(matches!(r, Err(GpuError::Cancelled)), "{r:?}");
        assert!(nach_stop < Duration::from_millis(500), "{nach_stop:?}");
        assert!(belegt, "Platz belegt, solange die Einreichung laeuft");
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(30)),
            })
            .expect("Einreichung fertig");
        assert!(!sched.in_flight(), "Platz nach dem Abschluss frei");
    });
}

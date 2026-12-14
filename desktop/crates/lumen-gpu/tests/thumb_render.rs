//! N6 Task 20: Hintergrund-Renderer (`render_uncached`, `new_lazy`,
//! `ThumbRenderer`) auf der D7100-Quelle aus dem Korpus.
//!
//! - `gleich_render_to_rgba8`: `render_uncached` == `render_to_rgba8` bei
//!   gleicher Quelle und Groesse (max 2/255).
//! - `editor_gegen_hintergrund`: Editor-Proxy (2560) gegen Hintergrund
//!   (1600), beide auf 400 verkleinert; ohne N5-Ortsfilter (Schaerfen,
//!   lokaler Kontrast, Entrauschen) hart dE-Mittel <= 1,0 und hoechstens
//!   0,1 % der Pixel mit einer Kanalabweichung > 8/255 (A54, Manuel
//!   2026-12-07 Option B; das blanke max nur berichtet), mit nur berichtet.
//! - `renderer_gleich_render_to_rgba8`: echte `ThumbRenderer`-Auftraege
//!   (Decode, `box_downscale`, Upload, Submits ueber den Scheduler, eigener
//!   Readback) == `render_to_rgba8` (max 2/255), auch Hochformat mit
//!   Zeilenbreite ungleich Vielfachem von 256 Byte.
//! - `beenden_*`/`geraeteverlust_waehrend_submit_wartet`: ein im Scheduler-
//!   Tor wartender Render-Thread haelt `Drop` bzw. den Verlust nicht auf.
//! - weitere: kein Pipeline-Thread, Cache-Zaehler unveraendert, Zielkante
//!   sinkt, Geraeteverlust, Warten ohne UI-Frames, Rauschmodell unskaliert.

#[path = "common/golden.rs"]
mod golden;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use golden::{GoldenSet, golden_root, gpu_fuer_test, load_sets, vergleiche};
use lumen_core::adjustments::Adjustments;
use lumen_gpu::GpuError;
use lumen_gpu::sched::{GpuScheduler, SystemSchedClock};
use lumen_gpu::thumb::{ThumbJob, ThumbOutput, ThumbRenderer, rgba8_auf_kante, thumb_noise};
use lumen_gpu::{
    DevelopParams, Developer, Gpu, PassKind, SourceTexture, denoise_active, detail_active,
    output_size,
};
use lumen_raw::{DecodeMode, DecoderRegistry, Rgb16Image, box_downscale, decode, testutil};

const DATEI: &str = "Nikon_D7100.NEF";
const HOCHFORMAT: &str = "Nikon_1_S2_portrait.NEF";
/// Alle Paesse mit diesen ns/px vorhersagen: Zielkante bleibt sicher 1600.
const NS_KLEIN: f64 = 0.01;
/// So schnell muss `Drop` bzw. der Verlust einen wartenden Thread beenden.
const MAX_BEENDEN: Duration = Duration::from_secs(2);
const SETS_GLEICH: [&str; 4] = ["neutral-pv2", "combo-pv2", "geo-combo-pv1", "masks-max"];
const EDITOR_KANTE: u32 = 2560;
const MAX_DE_MITTEL: f64 = 1.0;
const MAX_ABW_EDITOR: u8 = 8;
/// Hoechstens dieser Anteil der Pixel darf eine Kanalabweichung > 8/255
/// haben (0,1 %, A54 Option B).
const MAX_ANTEIL_UEBER8_PROMILLE: usize = 1;

/// Die Tests zaehlen Threads des Prozesses: nacheinander laufen lassen.
fn sperre() -> MutexGuard<'static, ()> {
    static L: Mutex<()> = Mutex::new(());
    L.lock().unwrap_or_else(PoisonError::into_inner)
}

fn pfad() -> Option<PathBuf> {
    testutil::fixture(DATEI)
}

/// Voller Decode der D7100 (einmal je Prozess).
fn voll() -> Option<&'static Rgb16Image> {
    static V: OnceLock<Option<Rgb16Image>> = OnceLock::new();
    V.get_or_init(|| pfad().map(|p| decode(&p, DecodeMode::Full).expect("Decode").0))
        .as_ref()
}

fn sets() -> Vec<GoldenSet> {
    load_sets(&golden_root())
}

fn set(id: &str) -> GoldenSet {
    sets()
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt"))
}

/// RGBA8-Textur lesen (Testhilfe).
fn lies(gpu: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = w * 4;
    let padded = row.div_ceil(256) * 256;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test-lies"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        tex.size(),
    );
    gpu.queue.submit([enc.finish()]);
    let (tx, rx) = mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().expect("map").expect("map ok");
    let m = buf.slice(..).get_mapped_range().expect("mapped");
    let mut out = Vec::with_capacity((row * h) as usize);
    for y in 0..h as usize {
        let s = y * padded as usize;
        out.extend_from_slice(&m[s..s + row as usize]);
    }
    out
}

/// `render_uncached` mit direktem `queue.submit` je Pass. Rueckgabe:
/// RGBA8 und Anzahl Command-Buffer.
fn uncached(
    gpu: &Gpu,
    dev: &Developer,
    src: &SourceTexture,
    p: &DevelopParams,
) -> (Vec<u8>, usize) {
    uncached_n(gpu, dev, src, p, output_size(src.width, src.height, p))
}

/// Lange Kante auf `edge` (wie `render::thumb_size` der App).
fn kante(out: [u32; 2], edge: u32) -> [u32; 2] {
    let lang = out[0].max(out[1]);
    if lang <= edge {
        return out;
    }
    let s = f64::from(edge) / f64::from(lang);
    [
        ((f64::from(out[0]) * s).round() as u32).max(1),
        ((f64::from(out[1]) * s).round() as u32).max(1),
    ]
}

/// `render_uncached` in Zielgroesse `ziel`.
fn uncached_n(
    gpu: &Gpu,
    dev: &Developer,
    src: &SourceTexture,
    p: &DevelopParams,
    ziel: [u32; 2],
) -> (Vec<u8>, usize) {
    let mut n = 0;
    let tex = dev
        .render_uncached(gpu, src, p, ziel, &mut |cmd, vorhergesagt| {
            assert!(vorhergesagt.is_finite() && vorhergesagt >= 0.0);
            n += 1;
            gpu.queue.submit([cmd]);
            None
        })
        .expect("render_uncached");
    assert_eq!([tex.width(), tex.height()], ziel);
    (lies(gpu, &tex), n)
}

fn system_sched() -> Arc<GpuScheduler> {
    GpuScheduler::new(Arc::new(SystemSchedClock::new()))
}

fn job(id: i64, params: Option<DevelopParams>) -> ThumbJob {
    ThumbJob {
        image_id: id,
        path: pfad().expect("Korpus"),
        no_mmap: id % 2 == 0,
        src_sig: [id as u8; 32],
        params,
        edit_hash: Some([7; 32]),
    }
}

/// Wartezeit fuer ein Ergebnis: `s` Sekunden auf echter Hardware, auf einem
/// Software-Adapter (WARP, lavapipe) 180 s (Task 22, Windows-VM).
fn frist(gpu: &Gpu, s: u64) -> Duration {
    if gpu.adapter_info.device_type == wgpu::DeviceType::Cpu {
        Duration::from_secs(180)
    } else {
        Duration::from_secs(s)
    }
}

/// Scheduler fuer Tests, die per `NS_KLEIN` am Budget vorbei ganze Paesse
/// in voller Vorschaubildgroesse einreichen (auch Entrauschen). Auf einem
/// Software-Adapter dauert so ein einzelner Submit (samt erstem Einsatz der
/// Pipelines) mehrere Sekunden und reisst je nach Last der VM die
/// Haenger-Grenze `BG_SUBMIT_TIMEOUT` (5 s, fuer echte GPUs; in der App
/// teilt das Budget solche Paesse vorher, `zielkante`). Dort gilt hier
/// dieselbe Frist wie fuer das ganze Ergebnis (`frist`), auf echter
/// Hardware bleibt es bei 5 s.
fn sched_fuer_volle_paesse(gpu: &Gpu) -> Arc<GpuScheduler> {
    let s = system_sched();
    if gpu.adapter_info.device_type == wgpu::DeviceType::Cpu {
        s.__set_submit_timeout(frist(gpu, 5));
    }
    s
}

fn warte(r: &ThumbRenderer, max: Duration) -> ThumbOutput {
    let t = Instant::now();
    loop {
        if let Some(o) = r.try_recv() {
            return o;
        }
        assert!(t.elapsed() < max, "kein Ergebnis nach {max:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Flaechenmittel auf genau `tw x th` (Testhilfe, f64, beide Seiten gleich).
fn flaeche(w: u32, h: u32, rgba: &[u8], tw: u32, th: u32) -> Vec<u8> {
    let achse = |n: u32, t: u32| -> Vec<Vec<(usize, f64)>> {
        let s = f64::from(n) / f64::from(t);
        (0..t)
            .map(|i| {
                let a = f64::from(i) * s;
                let b = (f64::from(i + 1) * s).min(f64::from(n));
                (a.floor() as usize..(b.ceil() as usize).min(n as usize))
                    .map(|j| (j, ((j + 1) as f64).min(b) - (j as f64).max(a)))
                    .collect()
            })
            .collect()
    };
    let (xs, ys) = (achse(w, tw), achse(h, th));
    let mut out = Vec::with_capacity((tw * th * 4) as usize);
    for y in &ys {
        for x in &xs {
            let mut acc = [0.0f64; 3];
            let mut sum = 0.0;
            for &(yj, wy) in y {
                for &(xj, wx) in x {
                    let o = (yj * w as usize + xj) * 4;
                    for c in 0..3 {
                        acc[c] += f64::from(rgba[o + c]) * wx * wy;
                    }
                    sum += wx * wy;
                }
            }
            out.extend(acc.map(|v| (v / sum).round() as u8));
            out.push(255);
        }
    }
    out
}

/// Threads dieses Prozesses mit diesem Namensanfang (Linux).
fn threads_mit(praefix: &str) -> Option<usize> {
    let dir = std::fs::read_dir("/proc/self/task").ok()?;
    Some(
        dir.filter_map(Result::ok)
            .filter_map(|e| std::fs::read_to_string(e.path().join("comm")).ok())
            .filter(|n| n.trim_end().starts_with(praefix))
            .count(),
    )
}

/// Regler mit allen N5-Vorpaessen plus Masken (`masks-max`).
fn voller_vorpass() -> DevelopParams {
    let mut a = set("masks-max").adjustments;
    a.sharpness = 0.8;
    a.local_contrast = 0.4;
    a.noise_reduction = 0.6;
    a.noise_reduction_color = 0.3;
    let p = set("masks-max").params();
    DevelopParams {
        adjustments: a,
        ..p
    }
}

#[test]
fn gleich_render_to_rgba8() {
    let _l = sperre();
    let Some(full) = voll() else {
        return;
    };
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let quelle = box_downscale(full, 1600);
    let src = SourceTexture::upload(gpu, &quelle).expect("Upload");
    let mut geprueft = 0;
    for id in SETS_GLEICH {
        let p = set(id).params();
        let soll = dev.render_to_rgba8(gpu, &src, &p).expect("render_to_rgba8");
        let (ist, n) = uncached(gpu, &dev, &src, &p);
        let r = vergleiche("Nikon_D7100", id, &ist, &soll);
        eprintln!(
            "{id}: {n} Command-Buffer, max {} dE mittel {:.4}",
            r.max, r.mean_de
        );
        assert!(r.max <= 2, "{id}: max {} > 2/255", r.max);
        assert!(n >= 1);
        geprueft += 1;
    }
    // Mit allen Vorpaessen: 11 Entrauschen + Detail + Masken + Develop.
    let p = voller_vorpass().with_noise(Some(thumb_noise(full)));
    let soll = dev.render_to_rgba8(gpu, &src, &p).expect("render_to_rgba8");
    let (ist, n) = uncached(gpu, &dev, &src, &p);
    let r = vergleiche("Nikon_D7100", "voller-vorpass", &ist, &soll);
    eprintln!("voller-vorpass: {n} Command-Buffer, max {}", r.max);
    assert_eq!(n, 14, "ein Command-Buffer je Pass");
    assert!(r.max <= 2, "voller-vorpass: max {} > 2/255", r.max);
    eprintln!("gleich_render_to_rgba8: geprueft {}", geprueft + 1);
}

#[test]
fn editor_gegen_hintergrund() {
    let _l = sperre();
    let Some(full) = voll() else {
        return;
    };
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let modell = thumb_noise(full);
    let editor = SourceTexture::upload(gpu, &box_downscale(full, EDITOR_KANTE)).expect("Upload");
    let hinten = SourceTexture::upload(gpu, &box_downscale(full, 1600)).expect("Upload");
    let (mut hart, mut info) = (0, 0);
    let mut verletzt = Vec::new();
    for s in sets() {
        let p = s.params().with_noise(Some(modell));
        // Editor-Thumb wie die App (`Renderer::request_thumb`): Proxy als
        // Quelle, Ziel = output_size auf lange Kante 1600.
        let [ew, eh] = kante(output_size(editor.width, editor.height, &p), 1600);
        let e = uncached_n(gpu, &dev, &editor, &p, [ew, eh]).0;
        let (h, _) = uncached(gpu, &dev, &hinten, &p);
        let [hw, hh] = output_size(hinten.width, hinten.height, &p);
        // Gemeinsame Zielgroesse: die 400er des Hintergrunds (die Editor-
        // Ausgabe kann um 1 px abweichen, Rundung von output_size).
        let (tw, th, _) = rgba8_auf_kante(hw, hh, &h, 400);
        let e400 = flaeche(ew, eh, &e, tw, th);
        let h400 = flaeche(hw, hh, &h, tw, th);
        let r = vergleiche("Nikon_D7100", &s.id, &h400, &e400);
        let ortsfilter = detail_active(&p.adjustments) || denoise_active(&p.adjustments);
        let ueber8 = h400
            .as_chunks::<4>()
            .0
            .iter()
            .zip(e400.as_chunks::<4>().0)
            .filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > MAX_ABW_EDITOR))
            .count();
        eprintln!(
            "{:<26} max {:>3} >8: {:>4} von {:>6} dE mittel {:.3} max {:.2} {}",
            s.id,
            r.max,
            ueber8,
            h400.len() / 4,
            r.mean_de,
            r.max_de,
            if ortsfilter { "(nur Bericht)" } else { "" }
        );
        if ortsfilter {
            info += 1;
        } else {
            hart += 1;
            let pixel = h400.len() / 4;
            // ueber8 / pixel <= 0,1 %, ganzzahlig ohne Rundung.
            if ueber8 * 1000 > pixel * MAX_ANTEIL_UEBER8_PROMILLE || r.mean_de > MAX_DE_MITTEL {
                verletzt.push(format!(
                    "{} >8: {ueber8} von {pixel} (max {}) dE {:.3}",
                    s.id, r.max, r.mean_de
                ));
            }
        }
    }
    eprintln!("editor_gegen_hintergrund: hart {hart}, nur Bericht {info}");
    assert!(verletzt.is_empty(), "verletzt: {verletzt:?}");
    if testutil::require_fixtures() {
        assert_eq!(hart + info, sets().len());
    }
}

#[test]
fn new_lazy_ohne_thread() {
    let _l = sperre();
    let gpu = gpu_fuer_test();
    let vorher = threads_mit("lumen-pipeline");
    let dev = Developer::new_lazy(gpu, wgpu::TextureFormat::Rgba8Unorm);
    assert!(
        !dev.__has_pipeline_thread(),
        "new_lazy startet lumen-pipelines"
    );
    assert_eq!(threads_mit("lumen-pipeline"), vorher);
    // Ein Render mit Masken und Linse braucht eine andere Variante: sie
    // entsteht auf diesem Thread, das Bild stimmt mit `new` ueberein.
    let img = Rgb16Image {
        width: 64,
        height: 48,
        data: (0..64 * 48 * 3).map(|i| (i * 37 % 65536) as u16).collect(),
    };
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let p = set("masks-max").params();
    let (ist, _) = uncached(gpu, &dev, &src, &p);
    assert!(
        dev.pipeline_notes().is_empty(),
        "{:?}",
        dev.pipeline_notes()
    );
    assert!(!dev.__has_pipeline_thread());
    assert_eq!(threads_mit("lumen-pipeline"), vorher);
    let voll = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    voll.wait_variants();
    let soll = voll.render_to_rgba8(gpu, &src, &p).expect("Rendern");
    let r = vergleiche("synthetisch", "masks-max", &ist, &soll);
    assert!(r.max <= 2, "max {}", r.max);
}

#[test]
fn cache_zaehler_unveraendert() {
    let _l = sperre();
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    let img = Rgb16Image {
        width: 320,
        height: 200,
        data: (0..320 * 200 * 3)
            .map(|i| (i * 7919 % 65536) as u16)
            .collect(),
    };
    let modell = thumb_noise(&img);
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let p = voller_vorpass().with_noise(Some(modell));
    dev.render_to_rgba8(gpu, &src, &p).expect("Editor-Render");
    let c1 = dev.__cache_counters();
    assert_eq!(
        (c1.mask_misses, c1.denoise_misses, c1.detail_misses),
        (1, 1, 1)
    );
    let (_, n) = uncached(gpu, &dev, &src, &p);
    assert_eq!(n, 14);
    assert_eq!(
        dev.__cache_counters(),
        c1,
        "render_uncached aendert Zaehler"
    );
    // Die Editor-Eintraege sind noch da: der naechste Editor-Render trifft.
    dev.render_to_rgba8(gpu, &src, &p).expect("Editor-Render 2");
    let c2 = dev.__cache_counters();
    assert_eq!(c2.mask_hits, c1.mask_hits + 1);
    assert_eq!(c2.denoise_hits, c1.denoise_hits + 1);
    assert_eq!(c2.detail_hits, c1.detail_hits + 1);
    assert_eq!(
        (c2.mask_misses, c2.denoise_misses, c2.detail_misses),
        (1, 1, 1)
    );
}

#[test]
fn zielkante_sinkt_bei_budget() {
    let _l = sperre();
    if voll().is_none() {
        return;
    }
    let gpu = gpu_fuer_test();
    let r = ThumbRenderer::spawn(
        gpu.share(),
        system_sched(),
        Arc::new(DecoderRegistry::with_builtin()),
        Arc::new(|| {}),
    );
    // 1600x1063 = 1,70 Mpx: 3 ns/px = 5,1 ms > 4; 1280x850 = 3,3 ms.
    r.__set_pass_ns_per_px(PassKind::Develop, 3.0);
    r.enqueue(job(1, None));
    let o = warte(&r, Duration::from_secs(60));
    assert_eq!(o.error, None);
    assert_eq!(o.reduced_edge, Some(1280));
    assert!(o.rgba1600.is_none(), "kein 1600er bei gesenkter Kante");
    assert_eq!(o.rgba400.0.max(o.rgba400.1), 400);
    // Viel zu teuer: 1024 und 800 auch nicht -> eingebettete Vorschau.
    r.__set_pass_ns_per_px(PassKind::Develop, 100.0);
    r.enqueue(job(2, None));
    let o = warte(&r, Duration::from_secs(60));
    assert!(o.error.is_some());
    assert_eq!(r.too_expensive(), 1);
    // Mittel: 800 passt (0,43 Mpx), 1024 nicht (0,70 Mpx).
    r.__set_pass_ns_per_px(PassKind::Develop, 7.0);
    r.enqueue(job(3, None));
    let o = warte(&r, Duration::from_secs(60));
    assert_eq!(o.reduced_edge, Some(800));
}

/// Manuel 2026-12-09 (5A): unter Last (Editor-Frames) mit
/// `ERR_TOO_EXPENSIVE` abgelehnte Auftraege werden nicht verworfen, sondern
/// zurueckgestellt (kein Ergebnis, Zaehler `too_expensive` bleibt) und ohne
/// Last erneut versucht.
#[test]
fn zu_teuer_unter_last_zurueckgestellt() {
    let _l = sperre();
    if voll().is_none() {
        return;
    }
    let gpu = gpu_fuer_test();
    let sched = system_sched();
    sched.set_interactive_p95(5.0);
    let r = ThumbRenderer::spawn(
        gpu.share(),
        Arc::clone(&sched),
        Arc::new(DecoderRegistry::with_builtin()),
        Arc::new(|| {}),
    );
    r.__set_pass_ns_per_px(PassKind::Develop, 100.0);
    r.enqueue(job(1, None));
    let t = Instant::now();
    while r.deferred() != vec![1] {
        assert!(t.elapsed() < frist(gpu, 60), "nicht zurueckgestellt");
        assert!(r.try_recv().is_none(), "unter Last kein Fehlerergebnis");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(r.too_expensive(), 0);
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        r.try_recv().is_none(),
        "bleibt zurueckgestellt, solange Last"
    );
    // Last vorbei (und guenstige Vorhersage): erneut versucht und gerendert.
    for p in ALLE_PAESSE {
        r.__set_pass_ns_per_px(p, NS_KLEIN);
    }
    sched.set_interactive_p95(0.0);
    let o = warte(&r, frist(gpu, 60));
    assert_eq!(o.image_id, 1);
    assert_eq!(o.error, None);
    assert!(r.deferred().is_empty());
    // Ohne Last zu teuer: wie bisher Fehlerergebnis (eingebettete Vorschau).
    r.__set_pass_ns_per_px(PassKind::Develop, 100.0);
    r.enqueue(job(2, None));
    let o = warte(&r, frist(gpu, 60));
    assert!(o.error.is_some());
    assert_eq!(r.too_expensive(), 1);
}

/// Manuel 2026-12-09 (5A): Kostenschaetzungen nur aus unbelasteten
/// Paessen. Unter Last gemessene Passzeiten aendern die Vorhersage nicht.
#[test]
fn schaetzung_nur_aus_unbelasteten_paessen() {
    let _l = sperre();
    if voll().is_none() {
        return;
    }
    let gpu = gpu_fuer_test();
    let sched = system_sched();
    sched.set_interactive_p95(5.0);
    let r = ThumbRenderer::spawn(
        gpu.share(),
        Arc::clone(&sched),
        Arc::new(DecoderRegistry::with_builtin()),
        Arc::new(|| {}),
    );
    for p in ALLE_PAESSE {
        r.__set_pass_ns_per_px(p, NS_KLEIN);
    }
    r.enqueue(job(1, None));
    let o = warte(&r, frist(gpu, 60));
    assert_eq!(o.error, None);
    assert_eq!(
        r.__ns_per_px(PassKind::Develop),
        Some(NS_KLEIN),
        "unter Last gemessen: Vorhersage unveraendert"
    );
    sched.set_interactive_p95(0.0);
    r.enqueue(job(2, None));
    let o = warte(&r, frist(gpu, 60));
    assert_eq!(o.error, None);
    let ns = r.__ns_per_px(PassKind::Develop).expect("ns/px");
    assert!(
        ns != NS_KLEIN,
        "ohne Last gemessen: Vorhersage gleitet ({ns})"
    );
}

#[test]
fn geraeteverlust_auftraege_bleiben() {
    let _l = sperre();
    if voll().is_none() {
        return;
    }
    let gpu = gpu_fuer_test();
    let sched = system_sched();
    // Vordergrund-Decode: nichts startet, bis der Verlust gemeldet ist.
    sched.set_foreground_decode(true);
    let r = ThumbRenderer::spawn(
        gpu.share(),
        Arc::clone(&sched),
        Arc::new(DecoderRegistry::with_builtin()),
        Arc::new(|| {}),
    );
    for id in 1..=3 {
        r.enqueue(job(id, None));
    }
    std::thread::sleep(Duration::from_millis(100));
    r.device_lost();
    let t = Instant::now();
    while r.current().is_some() {
        assert!(t.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    sched.set_foreground_decode(false);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        r.queued(),
        vec![1, 2, 3],
        "Auftraege bleiben in Reihenfolge"
    );
    assert!(r.try_recv().is_none(), "nach Verlust kein Ergebnis");
}

#[test]
fn wartet_ohne_ui_frames() {
    let _l = sperre();
    if voll().is_none() {
        return;
    }
    let gpu = gpu_fuer_test();
    let weckrufe = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&weckrufe);
    let r = ThumbRenderer::spawn(
        gpu.share(),
        system_sched(),
        Arc::new(DecoderRegistry::with_builtin()),
        Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }),
    );
    // Task 22 (Windows-VM): auf einem Software-Adapter (WARP) dauern Decode
    // und Render laenger, und gemessene Passzeiten machten den Auftrag „zu
    // teuer“. Geprueft wird hier nur, dass ohne UI-Frames ein Ergebnis kommt.
    // Task 23: Frist 60 s wie die anderen Auftraege; mit 5 s riss der Test im
    // vollen ci.sh auf belasteter testbox (Decode allein ~2,6 s auf einem Thread).
    for p in ALLE_PAESSE {
        r.__set_pass_ns_per_px(p, NS_KLEIN);
    }
    let t = Instant::now();
    // Kein UI-Thread pollt das Geraet: der Render-Thread treibt es selbst.
    r.enqueue(job(1, Some(set("combo-pv2").params())));
    let o = warte(&r, frist(gpu, 60));
    eprintln!("Auftrag fertig nach {:?}", t.elapsed());
    assert_eq!(o.error, None);
    assert_eq!(o.image_id, 1);
    assert_eq!(o.src_sig, [1; 32]);
    assert_eq!(o.edit_hash, Some([7; 32]));
    let (w16, h16, px) = o.rgba1600.expect("1600er");
    assert_eq!(w16.max(h16), 1600);
    assert_eq!(px.len(), (w16 * h16 * 4) as usize);
    assert_eq!(o.rgba400.0.max(o.rgba400.1), 400);
    assert_eq!(weckrufe.load(Ordering::SeqCst), 1);
}

#[test]
fn rauschmodell_unskaliert() {
    let _l = sperre();
    let Some(full) = voll() else {
        return;
    };
    let gpu = gpu_fuer_test();
    let r = ThumbRenderer::spawn(
        gpu.share(),
        system_sched(),
        Arc::new(DecoderRegistry::with_builtin()),
        Arc::new(|| {}),
    );
    // Task 22: auf WARP machten die gemessenen Passzeiten von Auftrag 1 den
    // zweiten „zu teuer“ (kein Render, `__last_params` blieb stehen).
    for p in ALLE_PAESSE {
        r.__set_pass_ns_per_px(p, NS_KLEIN);
    }
    let mut a = Adjustments::new_image();
    a.noise_reduction = 0.5;
    r.enqueue(job(1, Some(DevelopParams::from_adjustments(&a))));
    let o = warte(&r, frist(gpu, 60));
    assert_eq!(o.error, None);
    let p = r.__last_params().expect("Parameter");
    assert_eq!(
        p.noise,
        Some(thumb_noise(full)),
        "Modell des vollen Decodes, unveraendert"
    );
    // Ohne Entrauschen kein Modell.
    for p in ALLE_PAESSE {
        r.__set_pass_ns_per_px(p, NS_KLEIN);
    }
    r.enqueue(job(2, None));
    let o = warte(&r, frist(gpu, 60));
    assert_eq!(o.error, None, "Auftrag 2");
    assert_eq!(r.__last_params().expect("Parameter").noise, None);
}

const ALLE_PAESSE: [PassKind; 6] = [
    PassKind::MaskEffect,
    PassKind::DenoiseH,
    PassKind::DenoiseV,
    PassKind::DenoiseCompose,
    PassKind::DetailCache,
    PassKind::Develop,
];

fn renderer(sched: Arc<GpuScheduler>) -> ThumbRenderer {
    ThumbRenderer::spawn(
        gpu_fuer_test().share(),
        sched,
        Arc::new(DecoderRegistry::with_builtin()),
        Arc::new(|| {}),
    )
}

#[test]
fn renderer_gleich_render_to_rgba8() {
    let _l = sperre();
    let (Some(quer), Some(hoch)) = (pfad(), testutil::fixture(HOCHFORMAT)) else {
        return;
    };
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let r = renderer(sched_fuer_volle_paesse(gpu));
    for p in ALLE_PAESSE {
        r.__set_pass_ns_per_px(p, NS_KLEIN);
    }
    let faelle: Vec<(&str, PathBuf, String, DevelopParams)> = SETS_GLEICH
        .iter()
        .map(|id| {
            (
                "Nikon_D7100",
                quer.clone(),
                (*id).to_owned(),
                set(id).params(),
            )
        })
        .chain(std::iter::once((
            "Nikon_D7100",
            quer.clone(),
            "voller-vorpass".to_owned(),
            voller_vorpass(),
        )))
        .chain(["neutral-pv2", "geo-combo-pv1"].map(|id| {
            (
                "Nikon_1_S2_portrait",
                hoch.clone(),
                id.to_owned(),
                set(id).params(),
            )
        }))
        .collect();
    let mut ungerade_zeile = false;
    let mut geprueft = 0;
    for (i, (fixture, datei, id, p)) in faelle.into_iter().enumerate() {
        let id_job = i as i64 + 1;
        r.enqueue(ThumbJob {
            image_id: id_job,
            path: datei.clone(),
            no_mmap: false,
            src_sig: [1; 32],
            params: Some(p.clone()),
            edit_hash: None,
        });
        let o = warte(&r, Duration::from_secs(120));
        assert_eq!(o.error, None, "{fixture}/{id}");
        assert_eq!(o.image_id, id_job);
        assert_eq!(o.reduced_edge, None, "{fixture}/{id}: Zielkante gesenkt");
        let (w, h, ist) = o.rgba1600.expect("1600er");
        // Referenz: gleiche Quelle (voller Decode, box_downscale 1600) und
        // gleiches Rauschmodell wie der Renderer (Ruling 5).
        let full = decode(&datei, DecodeMode::Full).expect("Decode").0;
        let p = if denoise_active(&p.adjustments) {
            p.with_noise(Some(thumb_noise(&full)))
        } else {
            p
        };
        let src = SourceTexture::upload(gpu, &box_downscale(&full, 1600)).expect("Upload");
        drop(full);
        assert_eq!(
            [w, h],
            output_size(src.width, src.height, &p),
            "{fixture}/{id}: Groesse"
        );
        let soll = dev.render_to_rgba8(gpu, &src, &p).expect("render_to_rgba8");
        let v = vergleiche(fixture, &id, &ist, &soll);
        eprintln!(
            "{fixture}/{id}: {w}x{h} (Zeile {} B) max {} dE mittel {:.4}",
            w * 4,
            v.max,
            v.mean_de
        );
        assert!(v.max <= 2, "{fixture}/{id}: max {} > 2/255", v.max);
        ungerade_zeile |= (w * 4) % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT != 0;
        geprueft += 1;
    }
    assert!(
        ungerade_zeile,
        "kein Fall mit Zeilenbreite ungleich Vielfachem von 256 Byte"
    );
    eprintln!("renderer_gleich_render_to_rgba8: geprueft {geprueft}");
}

/// Startet einen Auftrag und wartet, bis der Render-Thread im Scheduler-
/// Tor haengt (Budget 0: `interactive_p95` 15 ms).
fn im_tor_geparkt(sched: &Arc<GpuScheduler>) -> ThumbRenderer {
    sched.set_interactive_p95(15.0);
    assert_eq!(sched.budget_ms(), 0.0);
    let r = renderer(Arc::clone(sched));
    r.enqueue(job(1, Some(set("combo-pv2").params())));
    let t = Instant::now();
    while sched.__waiting() == 0 {
        assert!(
            t.elapsed() < Duration::from_secs(60),
            "Render-Thread erreicht das Tor nicht"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(r.current(), Some(1));
    r
}

/// `drop(r)` auf einem Hilfsthread, Rueckgabe: Dauer (None = haengt
/// laenger als `MAX_BEENDEN`). Haengt es, wartet die Diagnose bis 60 s
/// weiter und druckt die wirkliche Dauer.
fn drop_mit_frist(r: ThumbRenderer) -> Option<Duration> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let t = Instant::now();
        drop(r);
        let _ = tx.send(t.elapsed());
    });
    match rx.recv_timeout(MAX_BEENDEN) {
        Ok(d) => Some(d),
        Err(_) => {
            let spaeter = rx.recv_timeout(Duration::from_secs(60)).ok();
            eprintln!("DIAG Drop ueber {MAX_BEENDEN:?}, fertig nach {spaeter:?} (None = > 60 s)");
            None
        }
    }
}

#[test]
fn beenden_waehrend_vordergrund_decode() {
    let _l = sperre();
    if voll().is_none() {
        return;
    }
    let sched = system_sched();
    let r = im_tor_geparkt(&sched);
    // Fall (a): der Editor-Decode laeuft noch, als das Fenster schliesst;
    // nur der Vordergrund-Decode haelt das Tor zu.
    sched.set_foreground_decode(true);
    sched.set_interactive_p95(0.0);
    let d = drop_mit_frist(r);
    assert!(d.is_some(), "Drop haengt im Scheduler-Tor");
    eprintln!("Drop nach {d:?}");
    assert_eq!(sched.__waiting(), 0);
    assert!(!sched.in_flight());
}

#[test]
fn beenden_bei_budget_null() {
    let _l = sperre();
    if voll().is_none() {
        return;
    }
    let sched = system_sched();
    // Fall (b): interactive_p95 >= 14,7 ms, Budget bleibt 0.
    let r = im_tor_geparkt(&sched);
    let d = drop_mit_frist(r);
    assert!(d.is_some(), "Drop haengt im Scheduler-Tor");
    eprintln!("Drop nach {d:?}");
    assert_eq!(sched.__waiting(), 0);
    assert!(!sched.in_flight());
}

#[test]
fn geraeteverlust_waehrend_submit_wartet() {
    let _l = sperre();
    if voll().is_none() {
        return;
    }
    let sched = system_sched();
    let r = im_tor_geparkt(&sched);
    r.device_lost();
    let t = Instant::now();
    while r.current().is_some() {
        assert!(
            t.elapsed() < MAX_BEENDEN,
            "Verlust beendet das Warten nicht"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(r.queued(), vec![1], "Auftrag bleibt");
    assert_eq!(sched.__waiting(), 0);
    assert!(r.try_recv().is_none());
    assert!(drop_mit_frist(r).is_some());
}

#[test]
fn submit_abbruch_reicht_nicht_ein() {
    let _l = sperre();
    let gpu = gpu_fuer_test();
    let sched = system_sched();
    sched.set_foreground_decode(true);
    let halt = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let h = Arc::clone(&halt);
    let s = Arc::clone(&sched);
    let device = gpu.device.clone();
    let queue = gpu.queue.clone();
    let cmd = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None })
        .finish();
    let t = std::thread::spawn(move || {
        s.submit_background_or_stop(&device, &queue, cmd, 1.0, &|| h.load(Ordering::SeqCst))
    });
    // Warten, bis der Auftrag am Tor steht (Windows-VM: 100 ms reichten
    // nicht immer).
    let bis = Instant::now() + Duration::from_secs(10);
    while sched.__waiting() == 0 && Instant::now() < bis {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(sched.__waiting(), 1);
    halt.store(true, Ordering::SeqCst);
    let e = t.join().expect("Thread");
    assert_eq!(e, Err(GpuError::Cancelled));
    assert!(!sched.in_flight(), "Platz nicht belegt");
    assert_eq!(sched.__waiting(), 0);
}

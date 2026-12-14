//! N8 Task 6: `ExportRenderer` in Kacheln mit 16-bit-Readback.
//!
//! - `kachel_paritaet_alle_stufen`: alle Stufen (Ton, Kurve, HSL,
//!   Lichterrettung, Schaerfen, Klarheit, Entrauschen, Winkel 7 Grad, Crop,
//!   Verzeichnung, TCA, Vignette, Verlauf + Radial), Kachel 256 und 128
//!   gegen eine Kachel = ganzes Bild, nach 8-bit-Rundung hoechstens 0,01 %
//!   der Werte ueber 1/255 (Software-Adapter 0,1 %, siehe `ANTEIL_SW`) und
//!   je innerer Kachelkante hoechstens 2.
//! - `kachel_paritaet_ausserhalb_der_quelle`: ohne Crop, Verzeichnung +1,
//!   Kante 100 (12 px Restkachel): Lesepunkte ausserhalb der Quelle. Die Kacheln
//!   liegen auch an den Bildecken, wo Verzeichnung und TCA am staerksten
//!   sind.
//! - `export_wie_render_to_rgba8`: ganze Ausgabe (eine Kachel) auf 8 bit
//!   gerundet gegen `Developer::render_to_rgba8`, max. 1/255.
//! - `goldens_export`: beide Voll-Fixtures, alle Sets aus `UMSETZBAR_N5` ohne
//!   Detail-Stufen (Schaerfen/Klarheit), Export gegen die Golden-PNGs
//!   (2/255, dE nach `LUMEN_DE_MODE`).
//! - `abbruch`: `stop` nach der ersten Kachel = `Cancelled`.
//! - `budget_haelt`: kuenstlich teure Paesse; jede an den Scheduler gegebene
//!   Vorhersage <= `MAX_BG_SUBMIT_MS`, Kacheln halbiert; die Zaehl-Uhr
//!   zeigt, dass das Tor (Pause nach Interaktion) gefragt wurde.

#[path = "common/golden.rs"]
mod golden;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use golden::{
    GoldenSet, de_aus_env, drucke_tabelle, golden_root, gpu_fuer_test, load_sets, max_de_pixel,
    pruefe_gates, read_png, read_source, vergleiche,
};
use lumen_core::adjustments::{HslAdjustments, HslAxis, ToneCurve, ToneCurvePoint};
use lumen_core::lens::LensCorrection;
use lumen_core::mask::{
    LinearMask, LocalAdjustments, MaskId, MaskInstance, MaskShape, PointUv, RadialMask,
};
use lumen_core::transform::CropRect;
use lumen_gpu::{
    DevelopParams, Developer, EXPORT_TILE_START, ExportRenderer, Geometry, GpuError, GpuScheduler,
    MAX_BG_SUBMIT_MS, PassKind, SchedClock, SourceTexture, detail_active, estimate_noise,
    output_size,
};
use lumen_raw::Rgb16Image;

const FIXTURE: &str = "Nikon_D7100";
const VOLL: [&str; 2] = ["Nikon_D7100", "Nikon_1_S2_portrait"];

/// Kopie von `UMSETZBAR_N5` aus `goldens.rs`.
const UMSETZBAR_N5: [&str; 29] = [
    "neutral-pv2",
    "neutral-pv1",
    "exposure-p2",
    "exposure-m2",
    "contrast-p100",
    "contrast-m100",
    "highlights-m100",
    "shadows-p100",
    "whites-p100",
    "blacks-m100",
    "temperature-p100",
    "temperature-m100",
    "tint-p100",
    "combo-pv2",
    "combo-pv1",
    "vibrance-p100",
    "saturation-m100",
    "hsl-mix",
    "curve-s",
    "crop-rotate",
    "lens-distortion-vignette",
    "lens-tca",
    "mask-linear",
    "mask-radial",
    "masks-max",
    "geo-combo-pv1",
    "highlight-recovery-max",
    "sharpness-max",
    "local-contrast-max",
];

/// Uhr, die bei jedem Ablesen um 1 ms weiterlaeuft (zaehlt die Abfragen).
struct ZaehlUhr(AtomicU64);

impl SchedClock for ZaehlUhr {
    fn now_ms(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst)
    }
}

fn sched() -> Arc<GpuScheduler> {
    GpuScheduler::new(Arc::new(ZaehlUhr(AtomicU64::new(0))))
}

fn quelle() -> Rgb16Image {
    read_source(&golden_root().join(FIXTURE))
}

fn achse(r: f64, b: f64) -> HslAxis {
    HslAxis {
        red: r,
        blue: b,
        ..HslAxis::default()
    }
}

/// Alle Stufen an (Brief Task 6), Rauschmodell der ganzen Quelle.
fn alle_stufen(img: &Rgb16Image) -> DevelopParams {
    let set = load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == "combo-pv2")
        .expect("combo-pv2");
    let mut a = set.adjustments.clone();
    a.exposure = 0.4;
    a.tone_curve = Some(ToneCurve {
        points: [(0.0, 0.0), (0.25, 0.18), (0.75, 0.85), (1.0, 1.0)]
            .into_iter()
            .map(|(x, y)| ToneCurvePoint { x, y })
            .collect(),
    });
    a.hsl = Some(HslAdjustments {
        hue: achse(0.2, -0.3),
        saturation: achse(0.4, 0.3),
        luminance: achse(-0.2, 0.1),
    });
    a.highlight_recovery = 0.3;
    a.sharpness = 0.6;
    // „Klarheit“ ist im Desktop der lokale Kontrast (ein Regler).
    a.local_contrast = 0.4;
    a.noise_reduction = 0.5;
    a.noise_reduction_color = 0.5;
    a.noise_reduction_detail = 0.5;
    let lokal = LocalAdjustments {
        exposure: 0.5,
        contrast: 0.3,
        saturation: -0.4,
        temperature: 0.3,
    };
    let masken = vec![
        MaskInstance {
            id: MaskId("m0".into()),
            shape: MaskShape::Linear(LinearMask {
                p1: PointUv { u: 0.3, v: 0.35 },
                p2: PointUv { u: 0.7, v: 0.65 },
                feather: 0.5,
            }),
            local_adj: lokal,
        },
        MaskInstance {
            id: MaskId("m1".into()),
            shape: MaskShape::Radial(RadialMask {
                center: PointUv { u: 0.5, v: 0.5 },
                rx: 0.3,
                ry: 0.2,
                feather: 0.4,
            }),
            local_adj: LocalAdjustments {
                exposure: -0.6,
                ..lokal
            },
        },
    ];
    DevelopParams::from_adjustments(&a)
        .with_geometry(Geometry {
            crop: CropRect {
                x0: 0.1,
                y0: 0.1,
                x1: 0.9,
                y1: 0.9,
            },
            straighten_angle: 7f64.to_radians(),
            lens: LensCorrection {
                distortion: 0.4,
                vignette: 0.3,
                tca_r: 0.5,
                tca_b: -0.5,
            },
        })
        .with_masks(masken)
        .with_noise(Some(estimate_noise(img, 2)))
}

fn exportieren(
    gpu: &lumen_gpu::Gpu,
    ex: &ExportRenderer,
    img: &Rgb16Image,
    p: &DevelopParams,
) -> Rgb16Image {
    ex.render(gpu, img, p, &|| false, &mut |_, _| {})
        .expect("Export")
}

fn max_abw16(a: &Rgb16Image, b: &Rgb16Image) -> (u16, usize) {
    assert_eq!([a.width, a.height], [b.width, b.height]);
    let mut max = 0u16;
    let mut anders = 0usize;
    for (x, y) in a.data.iter().zip(&b.data) {
        let d = x.abs_diff(*y);
        max = max.max(d);
        if d != 0 {
            anders += 1;
        }
    }
    (max, anders)
}

/// 16 -> 8 bit: `(v / 65535 * 255).round()` (einzige Rundung dieser Datei).
fn acht(v: u16) -> u8 {
    (f64::from(v) / 65535.0 * 255.0).round() as u8
}

/// RGB16 -> RGBA8 ueber `acht`.
fn auf_rgba8(img: &Rgb16Image) -> Vec<u8> {
    let mut out = Vec::with_capacity(img.data.len() / 3 * 4);
    for px in img.data.as_chunks::<3>().0 {
        for c in px {
            out.push(acht(*c));
        }
        out.push(255);
    }
    out
}

/// Hoechstens so viele Kanalwerte > 1/255 je Kachelkante (Naht-Pruefung).
const NAHT_MAX: usize = 2;

/// Anteil der Kanalwerte > 1/255 in 1/10 000: Hardware 1 (0,01 %).
const ANTEIL_HW: usize = 1;
/// Software-Adapter (WARP, lavapipe): 10 (0,1 %). Fixrunde Task 10,
/// `diagnose_software`: WARP rundet die Lesepunkte des Samplers anders
/// (Subtexel-Genauigkeit), gemessen 0,0375 % (Kachel 256) und 0,0244 %
/// (Kachel 100 ausserhalb); bei Identitaets-Geometrie sind Kacheln und
/// Ganzes auf WARP bitgleich (alle Stufen), die Abweichung kommt nur aus
/// Lesepunkten zwischen Texeln. lavapipe misst 0.
const ANTEIL_SW: usize = 10;

/// Paritaetsregel (Ruling Task 6, Option A und Fixrunde 1; die Spec
/// ueberlaesst die 16-bit-Toleranz dem Builder). Bitgleich sind Kachel und
/// Ganzes nicht: die Kachel-UV-Matrix und `src_win` werden je Kachel in f32
/// neu gerechnet (wenige ULP Abstand), anv filtert bilinear nur mit 8 Bit
/// Subtexel-Genauigkeit (ein ULP kann die Gewichte um 1/256 springen lassen),
/// und die Lichterrettung ist unstetig (einzelne Ausreisser beliebiger
/// Groesse, deshalb keine harte Obergrenze; ein einzelner roter Wert ist
/// zuerst dort zu suchen). Nach 8-bit-Rundung gilt:
/// - hoechstens 0,01 % aller Kanalwerte weichen um mehr als 1/255 ab;
/// - Naht: an jeder inneren Kachelkante (die anliegende Zeile bzw. Spalte
///   der Kachel, also beide Seiten jeder Grenze) hoechstens `NAHT_MAX`
///   Werte > 1/255.
///
/// Software-Adapter: hoechstens 0,1 % statt 0,01 % (`ANTEIL_SW`), die
/// Naht-Pruefung bleibt.
///
/// Gedruckt werden max 16 bit, max 8 bit und die Ausreisser (Ledger).
fn pruefe_paritaet(
    gpu: &lumen_gpu::Gpu,
    name: &str,
    ganz: &Rgb16Image,
    k: &Rgb16Image,
    rects: &[[u32; 4]],
) {
    let (max16, anders) = max_abw16(ganz, k);
    let w = ganz.width as usize;
    let (bw, bh) = (ganz.width, ganz.height);
    let abw = |x: u32, y: u32, c: usize| {
        let i = (y as usize * w + x as usize) * 3 + c;
        acht(ganz.data[i]).abs_diff(acht(k.data[i]))
    };
    let mut max8 = 0u8;
    let mut ausreisser = 0usize;
    for (a, b) in ganz.data.iter().zip(&k.data) {
        let d = acht(*a).abs_diff(acht(*b));
        max8 = max8.max(d);
        if d > 1 {
            ausreisser += 1;
        }
    }
    let mut naht_max = 0usize;
    let mut naehte = Vec::new();
    for t in rects {
        let [x, y, tw, th] = *t;
        // (Name, Pixel der Kante) je innerer Kante der Kachel.
        let mut kanten: Vec<(&str, Vec<(u32, u32)>)> = Vec::new();
        if x > 0 {
            kanten.push(("links", (y..y + th).map(|j| (x, j)).collect()));
        }
        if x + tw < bw {
            kanten.push(("rechts", (y..y + th).map(|j| (x + tw - 1, j)).collect()));
        }
        if y > 0 {
            kanten.push(("oben", (x..x + tw).map(|i| (i, y)).collect()));
        }
        if y + th < bh {
            kanten.push(("unten", (x..x + tw).map(|i| (i, y + th - 1)).collect()));
        }
        for (seite, px) in kanten {
            let n = px
                .iter()
                .flat_map(|&(i, j)| (0..3).map(move |c| (i, j, c)))
                .filter(|&(i, j, c)| abw(i, j, c) > 1)
                .count();
            naht_max = naht_max.max(n);
            if n > NAHT_MAX {
                naehte.push(format!("{t:?} {seite}: {n}"));
            }
        }
    }
    let n = ganz.data.len();
    eprintln!(
        "{name}: {} Kacheln; max |d| 16 bit = {max16}/65535, {anders} Werte ungleich; \
         max |d| 8 bit = {max8}/255, {ausreisser} von {n} Werten > 1/255, \
         max je Kachelkante {naht_max}",
        rects.len()
    );
    let software = gpu.adapter_info.device_type == wgpu::DeviceType::Cpu;
    let anteil = if software { ANTEIL_SW } else { ANTEIL_HW };
    assert!(
        ausreisser * 10_000 <= n * anteil,
        "{name}: {ausreisser} von {n} Werten > 1/255 (Grenze {anteil}/10 000, Software {software})"
    );
    assert!(
        naehte.is_empty(),
        "{name}: Kachelkanten mit mehr als {NAHT_MAX} Werten > 1/255: {}",
        naehte.join(", ")
    );
}

#[test]
fn kachel_paritaet_alle_stufen() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let out = output_size(img.width, img.height, &p);
    let ex = ExportRenderer::new(gpu, sched());
    ex.__export_tile_size(Some(1 << 20));
    let ganz = exportieren(gpu, &ex, &img, &p);
    assert_eq!(ex.__last_stats().tiles, 1);
    assert_eq!([ganz.width, ganz.height], out);
    for kante in [256u32, 128] {
        ex.__export_tile_size(Some(kante));
        let k = exportieren(gpu, &ex, &img, &p);
        let st = ex.__last_stats();
        // Kacheln an allen vier Bildecken dabei.
        assert!(st.tiles >= 4, "Kante {kante}: {} Kacheln", st.tiles);
        pruefe_paritaet(gpu, &format!("Kachel {kante}"), &ganz, &k, &st.rects);
    }
}

/// Review Task 6, I1: ohne Crop mit Verzeichnung +1 lesen die Randkacheln
/// ganz ausserhalb der Quelle (der Sampler klemmt an den Kantentexel); mit
/// Kante 100 bleibt rechts eine 12 px schmale Restkachel (512 = 5 * 100 +
/// 12). Das Fenster muss auch dort 64 Texel um den Kantentexel enthalten.
#[test]
fn kachel_paritaet_ausserhalb_der_quelle() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let mut p = alle_stufen(&img);
    p.geometry = Geometry {
        lens: LensCorrection {
            distortion: 1.0,
            vignette: 0.3,
            tca_r: 0.5,
            tca_b: -0.5,
        },
        ..Geometry::default()
    };
    let out = output_size(img.width, img.height, &p);
    assert_eq!(out, [512, 341]);
    let ex = ExportRenderer::new(gpu, sched());
    ex.__export_tile_size(Some(1 << 20));
    let ganz = exportieren(gpu, &ex, &img, &p);
    assert_eq!(ex.__last_stats().tiles, 1);
    ex.__export_tile_size(Some(100));
    let k = exportieren(gpu, &ex, &img, &p);
    let st = ex.__last_stats();
    assert!(
        st.rects.iter().any(|t| t[2] == 12),
        "schmale Restkachel fehlt"
    );
    // Restkachel rechts: Fenster mindestens 64 Texel breit an der Kante.
    for (t, f) in st.rects.iter().zip(&st.windows) {
        if t[0] + t[2] == out[0] {
            assert_eq!(f[0] + f[2], img.width, "{t:?} {f:?}");
            assert!(f[2] > 64, "{t:?}: Fenster {f:?} zu schmal");
        }
    }
    pruefe_paritaet(gpu, "Kachel 100 ausserhalb", &ganz, &k, &st.rects);
}

#[test]
fn export_wie_render_to_rgba8() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let ex = ExportRenderer::new(gpu, sched());
    // Eine Kachel auf jedem Adapter: verglichen wird der Exportpfad mit dem
    // Editor-Render, die Kachel-Paritaet pruefen die Tests oben. Ohne
    // Festlegung halbiert der Scheduler auf langsamen Adaptern (WARP: 16
    // Kacheln) und der Test wuerde still zur Kachelpruefung (Fixrunde Task 10).
    ex.__export_tile_size(Some(1 << 20));
    // Erster Lauf baut die Pipelines (new_lazy), gemessen wird der zweite.
    exportieren(gpu, &ex, &img, &p);
    let t0 = std::time::Instant::now();
    let e = exportieren(gpu, &ex, &img, &p);
    eprintln!(
        "Export {}x{} ({} Kacheln): {:.1} ms",
        e.width,
        e.height,
        ex.__last_stats().tiles,
        t0.elapsed().as_secs_f64() * 1e3
    );
    assert_eq!(ex.__last_stats().tiles, 1);
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let ref8 = dev.render_to_rgba8(gpu, &src, &p).expect("render_to_rgba8");
    let e8 = auf_rgba8(&e);
    assert_eq!(e8.len(), ref8.len());
    let max = e8
        .as_chunks::<4>()
        .0
        .iter()
        .zip(ref8.as_chunks::<4>().0)
        .flat_map(|(a, b)| (0..3).map(move |c| a[c].abs_diff(b[c])))
        .max()
        .unwrap_or(0);
    eprintln!("Export 8 bit gegen render_to_rgba8: max |d| = {max}/255");
    assert!(max <= 1, "max |d| {max}/255 > 1");
}

#[test]
fn goldens_export() {
    let gpu = gpu_fuer_test();
    let root = golden_root();
    let sets: Vec<GoldenSet> = load_sets(&root)
        .into_iter()
        .filter(|s| UMSETZBAR_N5.contains(&s.id.as_str()))
        .filter(|s| !detail_active(&s.params().adjustments))
        .collect();
    assert_eq!(
        sets.len(),
        UMSETZBAR_N5.len() - 2,
        "Sets ohne Detail-Stufen"
    );
    let require = lumen_raw::testutil::require_fixtures();
    let (modus, grenze) = de_aus_env();
    let ex = ExportRenderer::new(gpu, sched());
    // Kacheln erzwingen, damit auch die Fixture-Groesse in Kacheln laeuft.
    ex.__export_tile_size(Some(256));
    let mut results = Vec::new();
    let mut fehlt = Vec::new();
    for fixture in VOLL {
        let dir = root.join(fixture);
        let img = read_source(&dir);
        for s in &sets {
            let png = dir.join(format!("{}.png", s.id));
            if !png.is_file() {
                eprintln!("SKIP {fixture}/{}: PNG fehlt", s.id);
                fehlt.push(format!("{fixture}/{}", s.id));
                continue;
            }
            let (gw, gh, ref8) = read_png(&png);
            let p = s.params();
            let e = exportieren(gpu, &ex, &img, &p);
            assert_eq!([e.width, e.height], [gw, gh], "{fixture}/{}: Groesse", s.id);
            results.push(vergleiche(fixture, &s.id, &auf_rgba8(&e), &ref8));
        }
    }
    drucke_tabelle(&results, modus, grenze);
    eprintln!(
        "goldens_export: geprueft {}, PNG fehlt {}, max dE pixel {:.3}",
        results.len(),
        fehlt.len(),
        max_de_pixel(&results)
    );
    if require {
        assert!(fehlt.is_empty(), "Golden-PNGs fehlen: {}", fehlt.join(", "));
        assert_eq!(results.len(), 2 * sets.len());
    }
    pruefe_gates(&results, modus, grenze);
}

#[test]
fn abbruch() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let ex = ExportRenderer::new(gpu, sched());
    ex.__export_tile_size(Some(128));
    let fertig = AtomicU32::new(0);
    let mut letzte = (0, 0);
    let e = ex.render(
        gpu,
        &img,
        &p,
        &|| fertig.load(Ordering::SeqCst) >= 1,
        &mut |f, g| {
            fertig.store(f, Ordering::SeqCst);
            letzte = (f, g);
        },
    );
    assert!(matches!(e, Err(GpuError::Cancelled)), "{e:?}");
    assert_eq!(letzte.0, 1, "genau eine Kachel fertig");
    assert!(letzte.1 > 1, "mehr als eine Kachel geplant");
    assert_eq!(ex.__last_stats().tiles, 1);
}

#[test]
fn budget_haelt() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let uhr = Arc::new(ZaehlUhr(AtomicU64::new(0)));
    let s = GpuScheduler::new(uhr.clone());
    // Pause nach Interaktion: das Tor muss die Uhr fragen, bis sie vorbei
    // ist.
    s.on_interaction();
    let ex = ExportRenderer::new(gpu, Arc::clone(&s));
    // Develop so teuer, dass die ganze Ausgabe (409 x 273) nicht in einen
    // Pass passt, eine 256er-Kachel aber schon.
    let ns = MAX_BG_SUBMIT_MS * 1e6 / (300.0 * 300.0);
    ex.__set_pass_ns_per_px(PassKind::Develop, ns);
    let mut schritte = Vec::new();
    let e = ex
        .render(gpu, &img, &p, &|| false, &mut |f, g| schritte.push((f, g)))
        .expect("Export");
    let st = ex.__last_stats();
    eprintln!(
        "budget_haelt: {} Kacheln, Kante {}..{}, max Vorhersage {:.3} ms, Uhr {} Abfragen",
        st.tiles,
        st.min_edge,
        st.max_edge,
        st.predicted_ms.iter().copied().fold(0.0, f64::max),
        uhr.0.load(Ordering::SeqCst)
    );
    assert!(!st.predicted_ms.is_empty());
    for v in &st.predicted_ms {
        assert!(
            *v <= MAX_BG_SUBMIT_MS,
            "Vorhersage {v} ms > {MAX_BG_SUBMIT_MS}"
        );
    }
    assert!(st.tiles > 1, "Kachel nicht halbiert");
    assert!(st.max_edge < EXPORT_TILE_START);
    assert!(uhr.0.load(Ordering::SeqCst) > 0, "Uhr nie gefragt");
    assert_eq!(schritte.last().map(|s| s.0), Some(st.tiles));
    assert_eq!([e.width, e.height], output_size(img.width, img.height, &p));
}

/// Nur Diagnose (Task 6): Kachel-gegen-Ganzes-Abweichung je abgeschalteter
/// Stufe, mit ganzer Quelle (`__full_window`) und mit Quellfenster.
#[test]
#[ignore]
fn diagnose_paritaet() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let basis = alle_stufen(&img);
    let mut faelle: Vec<(&str, DevelopParams)> = vec![("alle", basis.clone())];
    let mut p = basis.clone();
    p.adjustments.noise_reduction = 0.0;
    p.adjustments.noise_reduction_color = 0.0;
    faelle.push(("ohne-entrauschen", p.clone()));
    p.adjustments.sharpness = 0.0;
    p.adjustments.local_contrast = 0.0;
    faelle.push(("ohne-entrauschen-detail", p.clone()));
    p.masks.clear();
    faelle.push(("dazu-ohne-masken", p.clone()));
    p.geometry.lens = LensCorrection::default();
    faelle.push(("dazu-ohne-linse", p.clone()));
    p.geometry.straighten_angle = 0.0;
    faelle.push(("dazu-ohne-winkel", p.clone()));
    let mut q = basis.clone();
    q.geometry = Geometry::default();
    faelle.push(("alle-ohne-geometrie", q));
    let ohne_hsl: Vec<(String, DevelopParams)> = faelle
        .iter()
        .map(|(n, p)| {
            let mut q = p.clone();
            q.adjustments.hsl = None;
            q.adjustments.highlight_recovery = 0.0;
            (format!("{n}+ohne-hsl-hr"), q)
        })
        .collect();
    let mut faelle: Vec<(String, DevelopParams)> =
        faelle.into_iter().map(|(n, p)| (n.to_owned(), p)).collect();
    faelle.extend(ohne_hsl);
    let ex = ExportRenderer::new(gpu, sched());
    for (name, p) in &faelle {
        for voll in [true, false] {
            ex.__full_window(voll);
            ex.__export_tile_size(Some(1 << 20));
            let ganz = exportieren(gpu, &ex, &img, p);
            ex.__export_tile_size(Some(256));
            let k = exportieren(gpu, &ex, &img, p);
            let (max, anders) = max_abw16(&ganz, &k);
            eprintln!("DIAG {name} ganzes-fenster={voll}: max {max}/65535, {anders} ungleich");
            let ueber = ganz
                .data
                .iter()
                .zip(&k.data)
                .filter(|(a, b)| a.abs_diff(**b) > 257)
                .count();
            eprintln!("DIAG   > 1/255: {ueber}");
            if max > 1000 {
                eprintln!("DIAG fenster {:?}", ex.__last_stats().windows);
                let w = ganz.width as usize;
                let mut n = 0;
                for (i, (a, b)) in ganz.data.iter().zip(&k.data).enumerate() {
                    if a.abs_diff(*b) > 1000 && n < 15 {
                        n += 1;
                        let px = i / 3;
                        eprintln!("DIAG px ({}, {}) {a} {b}", px % w, px / w);
                    }
                }
            }
        }
    }
}

/// Nur Diagnose (Fixrunde Task 10): Kachel gegen Ganzes je Fall, mit
/// 8-bit-Kennzahlen, und Export (1 Kachel) gegen `render_to_rgba8`.
/// Trennt Rasterizer-/Filter-Genauigkeit (nur bei Lesepunkten zwischen
/// Texeln) von Codepfad-Unterschieden (auch bei Identitaets-Geometrie).
#[test]
#[ignore]
fn diagnose_software() {
    let gpu = gpu_fuer_test();
    eprintln!(
        "DIAG2 Adapter {:?} {:?}, FLOAT32_FILTERABLE {}",
        gpu.adapter_info.name,
        gpu.adapter_info.device_type,
        gpu.device
            .features()
            .contains(wgpu::Features::FLOAT32_FILTERABLE)
    );
    let img = quelle();
    let alle = alle_stufen(&img);
    let neutral =
        DevelopParams::from_adjustments(&lumen_core::adjustments::Adjustments::new_image());
    let mut crop = neutral.clone();
    crop.geometry.crop = CropRect {
        x0: 0.1,
        y0: 0.1,
        x1: 0.9,
        y1: 0.9,
    };
    let mut winkel = neutral.clone();
    winkel.geometry.straighten_angle = 7f64.to_radians();
    let mut ohne_geo = alle.clone();
    ohne_geo.geometry = Geometry::default();
    let mut ohne_geo_hr = ohne_geo.clone();
    ohne_geo_hr.adjustments.highlight_recovery = 0.0;
    let mut alle_ohne_hr = alle.clone();
    alle_ohne_hr.adjustments.highlight_recovery = 0.0;
    let faelle = [
        ("neutral", neutral),
        ("neutral-crop", crop),
        ("neutral-winkel", winkel),
        ("alle-ohne-geometrie", ohne_geo),
        ("alle-ohne-geometrie-ohne-hr", ohne_geo_hr),
        ("alle-ohne-hr", alle_ohne_hr),
        ("alle", alle.clone()),
    ];
    let ex = ExportRenderer::new(gpu, sched());
    let kennzahlen = |a: &Rgb16Image, b: &Rgb16Image| {
        let (max16, anders) = max_abw16(a, b);
        let mut max8 = 0u8;
        let mut ueber = 0usize;
        for (x, y) in a.data.iter().zip(&b.data) {
            let d = acht(*x).abs_diff(acht(*y));
            max8 = max8.max(d);
            if d > 1 {
                ueber += 1;
            }
        }
        format!(
            "max16 {max16}, ungleich {anders} von {}, max8 {max8}, >1/255 {ueber}",
            a.data.len()
        )
    };
    for (name, p) in &faelle {
        for voll in [true, false] {
            ex.__full_window(voll);
            ex.__export_tile_size(Some(1 << 20));
            let ganz = exportieren(gpu, &ex, &img, p);
            ex.__export_tile_size(Some(256));
            let k = exportieren(gpu, &ex, &img, p);
            eprintln!(
                "DIAG2 {name} ganzes-fenster={voll} Kachel 256 ({} Kacheln): {}",
                ex.__last_stats().tiles,
                kennzahlen(&ganz, &k)
            );
            // Zweimal dasselbe: ist der Export ueberhaupt deterministisch?
            let k2 = exportieren(gpu, &ex, &img, p);
            eprintln!(
                "DIAG2 {name} ganzes-fenster={voll} Wiederholung: {}",
                kennzahlen(&k, &k2)
            );
        }
    }
    ex.__full_window(false);
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    for (name, p) in &faelle {
        ex.__export_tile_size(Some(1 << 20));
        let e = exportieren(gpu, &ex, &img, p);
        let ref8 = dev.render_to_rgba8(gpu, &src, p).expect("render_to_rgba8");
        let e8 = auf_rgba8(&e);
        let mut max = 0u8;
        let mut ueber = 0usize;
        for (a, b) in e8.as_chunks::<4>().0.iter().zip(ref8.as_chunks::<4>().0) {
            for c in 0..3 {
                let d = a[c].abs_diff(b[c]);
                max = max.max(d);
                if d > 1 {
                    ueber += 1;
                }
            }
        }
        eprintln!("DIAG2 {name} Export 1 Kachel gegen render_to_rgba8: max {max}, >1/255 {ueber}");
    }
}

/// Alle Paesse so billig vorhersagen, dass das Budget nie teilt; gemessene
/// Zeiten fliessen dann nicht in die Vorhersage. Sonst teilt nach dem
/// ersten Export auf langsamen Adaptern (WARP) schon das Budget bis zur
/// Mindestkachel, und Halbieren wegen OOM bzw. Texturlimit waere nicht
/// mehr zu sehen.
fn ohne_budget_teilung(ex: &ExportRenderer) {
    for pass in PassKind::ALL {
        ex.__set_pass_ns_per_px(pass, 1e-6);
    }
}

/// Review r1 GPU-2: scheitert der Upload des Quellfensters (OOM), halbiert
/// der Export die Kachel statt abzubrechen.
#[test]
fn export_halbiert_bei_upload_oom() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let ex = ExportRenderer::new(gpu, sched());
    ohne_budget_teilung(&ex);
    let ganz = exportieren(gpu, &ex, &img, &p);
    let kante = ex.__last_stats().max_edge;
    assert_eq!(ex.__last_stats().tiles, 1, "ohne OOM eine Kachel");
    ex.__fail_next_alloc(1);
    let halb = exportieren(gpu, &ex, &img, &p);
    let st = ex.__last_stats();
    assert!(st.tiles > 1, "nicht halbiert");
    assert!(st.max_edge < kante, "{} >= {kante}", st.max_edge);
    assert_eq!([halb.width, halb.height], [ganz.width, ganz.height]);
}

/// Review r1 GPU-9: mehrere OOM hintereinander halbieren bis unter die
/// Startkante; der letzte Fortschritt ist `(tiles, tiles)`.
#[test]
fn oom_halbiert_bis_min() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let ex = ExportRenderer::new(gpu, sched());
    // Zwei Anlagen scheitern: die ganze Kachel und die erste Haelfte.
    ex.__fail_next_alloc(2);
    let mut schritte = Vec::new();
    let e = ex
        .render(gpu, &img, &p, &|| false, &mut |f, g| schritte.push((f, g)))
        .expect("Export");
    let st = ex.__last_stats();
    eprintln!(
        "oom_halbiert_bis_min: {} Kacheln, Kante {}..{}",
        st.tiles, st.min_edge, st.max_edge
    );
    assert!(st.min_edge < EXPORT_TILE_START);
    assert!(st.min_edge < st.max_edge, "zweimal halbiert");
    assert_eq!(schritte.last().copied(), Some((st.tiles, st.tiles)));
    assert_eq!([e.width, e.height], output_size(img.width, img.height, &p));
}

/// Review r1 GPU-9: Abbruch zwischen zwei Paessen einer Kachel: `Cancelled`,
/// niemand wartet mehr am Tor, kein Platz in Arbeit.
#[test]
fn abbruch_mitten_in_kachel() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let s = sched();
    let ex = ExportRenderer::new(gpu, Arc::clone(&s));
    let fragen = AtomicU32::new(0);
    // Frage 1 = vor der Kachel, 2 = vor dem ersten Pass, 3 = vor dem zweiten.
    let e = ex.render(
        gpu,
        &img,
        &p,
        &|| fragen.fetch_add(1, Ordering::SeqCst) >= 2,
        &mut |_, _| {},
    );
    assert!(matches!(e, Err(GpuError::Cancelled)), "{:?}", e.err());
    assert_eq!(ex.__last_stats().tiles, 0);
    assert!(
        ex.__last_stats().predicted_ms.len() >= 2,
        "mitten in der Kachel"
    );
    assert_eq!(s.__waiting(), 0);
    assert!(!s.in_flight());
}

/// Review r2 GPU-4: anhaltender Speichermangel endet an der Mindestkachel
/// mit `OutOfMemory`, ohne Kachel und in endlicher Zeit.
#[test]
fn oom_an_mindestkachel_endet_mit_fehler() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let ex = ExportRenderer::new(gpu, sched());
    ex.__fail_next_alloc(u32::MAX);
    let t = std::time::Instant::now();
    let r = ex.render(gpu, &img, &p, &|| false, &mut |_, _| {});
    ex.__fail_next_alloc(0);
    let st = ex.__last_stats();
    eprintln!(
        "OOM bis Mindestkachel: {} Versuche, {:?}",
        st.attempts,
        t.elapsed()
    );
    assert!(
        matches!(r, Err(lumen_gpu::GpuError::OutOfMemory(_))),
        "{:?}",
        r.err()
    );
    assert_eq!(st.tiles, 0);
    assert!(st.attempts > 1, "halbiert vor dem Fehler");
}

/// Review r2 GPU-4: ein Quellfenster ueber dem Texturlimit halbiert die
/// Kachel; der Export gelingt mit kleineren Kacheln.
#[test]
fn texture_too_large_halbiert() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let ex = ExportRenderer::new(gpu, sched());
    ohne_budget_teilung(&ex);
    let ganz = exportieren(gpu, &ex, &img, &p);
    let st = ex.__last_stats();
    let fenster = st
        .windows
        .iter()
        .map(|w| w[2].max(w[3]))
        .max()
        .expect("Fenster");
    ex.__window_limit(Some(fenster - 1));
    let halb = exportieren(gpu, &ex, &img, &p);
    ex.__window_limit(None);
    let st2 = ex.__last_stats();
    assert!(st2.tiles > st.tiles, "nicht halbiert");
    assert!(
        st2.max_edge < st.max_edge,
        "{} >= {}",
        st2.max_edge,
        st.max_edge
    );
    assert!(st2.max_edge < EXPORT_TILE_START);
    assert_eq!([halb.width, halb.height], [ganz.width, ganz.height]);
}

/// Review r2 GPU-4: mit dem ganzen Quellfenster (`__full_window`) macht
/// Halbieren das Fenster nicht kleiner: `TextureTooLarge` sofort, ohne
/// weitere Versuche.
#[test]
fn texture_too_large_ganzes_fenster_sofort() {
    let gpu = gpu_fuer_test();
    let img = quelle();
    let p = alle_stufen(&img);
    let ex = ExportRenderer::new(gpu, sched());
    ex.__full_window(true);
    ex.__window_limit(Some(img.width.max(img.height) - 1));
    let r = ex.render(gpu, &img, &p, &|| false, &mut |_, _| {});
    let st = ex.__last_stats();
    assert!(
        matches!(r, Err(lumen_gpu::GpuError::TextureTooLarge { .. })),
        "{:?}",
        r.err()
    );
    assert_eq!((st.tiles, st.attempts), (0, 1));
}

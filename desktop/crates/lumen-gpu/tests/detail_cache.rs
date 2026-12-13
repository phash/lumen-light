//! Detail-Cache (N5 Task 3, Spec „Detail-Cache“, Manuel 3, Ruling 14; Task 8b
//! nach Manuel 1, 2026-12-05).
//!
//! - Bindung 9 im Layout; der Pass `detail-cache` schreibt `avg4` und
//!   `gauss5x5(Y)` der Quelle in einen um `DETAIL_BORDER` = 2 Texel je Seite
//!   erweiterten Cache (Texel `j + 2` = Filter am Quelltexel `j`, Indizes der
//!   Taps geklemmt wie CLAMP_TO_EDGE; CPU-Referenz).
//! - Develop liest den Cache auf beiden Wegen (Hardware-Bilinear mit
//!   `FLOAT32_FILTERABLE`, Rueckfall 4 `textureLoad`) gleich der CPU-Referenz
//!   des direkten GLSL-Filters (25 Taps, jeder bilinear und geklemmt) bis
//!   1/255, im Inneren, am Rand und ausserhalb des Bildes (Sonde gibt
//!   `detail_at` aus).
//! - Ganzer Develop-Pfad gleich dem direkten Pfad (Test-Shader, 25 Taps)
//!   mit derselben Interpolation bis 1/255, auch unter Crop, Rotation,
//!   Verzeichnung und TCA: `Load4` gegen eigene bilineare Interpolation
//!   (exakt in f32), `Hardware` gegen Hardware-Bilinear je Tap (wie GLSL;
//!   die Gewichte der Hardware haben nur 8 Bit Subtexel-Genauigkeit, an
//!   harten Kanten mit Schaerfen + lokalem Kontrast bis 3/255 gegen exakt).
//!   Die jeweils andere Referenz wird nur berichtet. Auf DX12-WARP gilt fuer
//!   `Hardware` die exakte Referenz bis 3/255 (Task 11, `hw_gegen_exakt`).
//! - Der Pass laeuft nur bei neuer Quelle (Quell-ID) oder Groesse; Regler
//!   und Bypass loesen ihn nicht aus.

#[path = "common/golden.rs"]
mod golden;

use golden::{golden_root, gpu_fuer_test, load_sets, read_source};
use lumen_core::lens::LensCorrection;
use lumen_core::transform::{CropRect, uv_transform_matrix};
use lumen_gpu::shader::{__develop_wgsl_mit_detail_at, develop_wgsl_for};
use lumen_gpu::{
    __quelltexel, DETAIL_BORDER, DetailFilter, DevelopParams, Developer, Geometry, Gpu,
    SourceTexture, output_size,
};
use lumen_raw::{Rgb16Image, box_downscale};

const FIXTURE: &str = "Nikon_D7100";
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn set_params(id: &str) -> DevelopParams {
    load_sets(&golden_root())
        .into_iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("Set {id} fehlt in sets.json"))
        .params()
}

fn golden_bild() -> Rgb16Image {
    read_source(&golden_root().join(FIXTURE))
}

fn hochladen(gpu: &Gpu, img: &Rgb16Image) -> SourceTexture {
    SourceTexture::upload(gpu, img).expect("Upload")
}

fn entwickler(gpu: &Gpu) -> Developer {
    let dev = Developer::new(gpu, FORMAT);
    dev.wait_variants();
    dev
}

/// Ziel im Ausgabeformat, Groesse `size`.
fn ziel(gpu: &Gpu, size: [u32; 2]) -> wgpu::TextureView {
    gpu.device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("detail-cache-test-ziel"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn render(gpu: &Gpu, dev: &Developer, src: &SourceTexture, p: &DevelopParams) {
    let size = output_size(src.width, src.height, p);
    dev.render(gpu, src, p, &ziel(gpu, size), size)
        .expect("Rendern");
}

fn warte(gpu: &Gpu) {
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

/// Quelltexel (Half als f32) an geklemmten Indizes.
fn texel(img: &Rgb16Image, x: i64, y: i64) -> [f64; 3] {
    let xi = x.clamp(0, i64::from(img.width) - 1) as usize;
    let yi = y.clamp(0, i64::from(img.height) - 1) as usize;
    let i = (yi * img.width as usize + xi) * 3;
    std::array::from_fn(|c| f64::from(__quelltexel(img.data[i + c])))
}

fn luminanz(c: [f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Gewichtssumme des Gauss-Kerns `exp(-r²/4.5)` (5x5).
fn gauss_wsum() -> f64 {
    let mut wsum = 0.0;
    for oy in -2i64..=2 {
        for ox in -2i64..=2 {
            wsum += (-((ox * ox + oy * oy) as f64) / 4.5).exp();
        }
    }
    wsum
}

/// `avg4` und `gauss5x5(Y)` am Quelltexel `(x, y)`, Taps geklemmt (wie
/// `shaders.ts:394-418` an einer Texelmitte).
fn filter_am_texel(img: &Rgb16Image, x: i64, y: i64, wsum: f64) -> [f64; 4] {
    let mut avg = [0.0; 3];
    for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
        let t = texel(img, x + dx, y + dy);
        for c in 0..3 {
            avg[c] += t[c] * 0.25;
        }
    }
    let mut g = 0.0;
    for oy in -2i64..=2 {
        for ox in -2i64..=2 {
            let w = (-((ox * ox + oy * oy) as f64) / 4.5).exp();
            g += luminanz(texel(img, x + ox, y + oy)) * w;
        }
    }
    [avg[0], avg[1], avg[2], g / wsum]
}

/// CPU-Referenz des erweiterten Caches: Groesse `(w + 4) x (h + 4)`,
/// Texel `(i, k)` = Filter am Quelltexel `(i - 2, k - 2)`.
fn cpu_cache(img: &Rgb16Image) -> Vec<[f64; 4]> {
    let wsum = gauss_wsum();
    let b = i64::from(DETAIL_BORDER);
    let mut out = Vec::new();
    for k in 0..i64::from(img.height) + 2 * b {
        for i in 0..i64::from(img.width) + 2 * b {
            out.push(filter_am_texel(img, i - b, k - b, wsum));
        }
    }
    out
}

#[test]
fn cache_wie_cpu() {
    assert_eq!(DETAIL_BORDER, 2, "Rand des Caches (Manuel 1)");
    let gpu = gpu_fuer_test();
    for img in [
        golden_bild(),
        randbild(64, 48),
        randbild(1, 37),
        randbild(37, 1),
    ] {
        let src = hochladen(gpu, &img);
        let dev = entwickler(gpu);
        render(gpu, &dev, &src, &set_params("sharpness-max"));
        let gpu_werte = dev
            .__read_detail_cache(gpu, [img.width, img.height])
            .expect("Detail-Cache zur Quellgroesse");
        let cpu = cpu_cache(&img);
        let breite = img.width + 2 * DETAIL_BORDER;
        assert_eq!(
            gpu_werte.len(),
            (breite * (img.height + 2 * DETAIL_BORDER)) as usize,
            "{}x{}: Cache um 2 Texel je Seite erweitert",
            img.width,
            img.height
        );
        let mut max = 0.0f64;
        for (i, (g, c)) in gpu_werte.iter().zip(&cpu).enumerate() {
            for k in 0..4 {
                let d = (f64::from(g[k]) - c[k]).abs();
                assert!(
                    d <= 1e-5,
                    "{}x{} Texel ({}, {}), Kanal {k}: GPU {} CPU {}",
                    img.width,
                    img.height,
                    i as u32 % breite,
                    i as u32 / breite,
                    g[k],
                    c[k]
                );
                max = max.max(d);
            }
        }
        eprintln!(
            "cache_wie_cpu {}x{}: max |d| {max:.3e}",
            img.width, img.height
        );
    }
}

/// Groesste Abweichung je Kanal in 1/255 und ihr Pixelindex.
fn max_abweichung(a: &[u8], b: &[u8]) -> (u8, usize) {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .enumerate()
        .map(|(i, (x, y))| (x.abs_diff(*y), i / 4))
        .max_by_key(|&(d, _)| d)
        .unwrap_or((0, 0))
}

/// 99. Perzentil der Abweichung je Kanal in 1/255.
fn p99(a: &[u8], b: &[u8]) -> u8 {
    let mut d: Vec<u8> = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).collect();
    d.sort_unstable();
    d.get(d.len() * 99 / 100).copied().unwrap_or(0)
}

/// Beide Lesewege, soweit das Geraet sie kann (Hardware braucht
/// `FLOAT32_FILTERABLE`; anv, radv, lavapipe und DX12 haben es).
fn lesewege(gpu: &Gpu) -> Vec<DetailFilter> {
    let mut wege = vec![DetailFilter::Load4];
    if gpu
        .device
        .features()
        .contains(wgpu::Features::FLOAT32_FILTERABLE)
    {
        wege.push(DetailFilter::Hardware);
    } else {
        eprintln!(
            "SKIP Hardware-Bilinear ({}: ohne FLOAT32_FILTERABLE)",
            gpu.adapter_info.name
        );
    }
    wege
}

/// Produktions-Developer (alle Varianten) mit erzwungenem Leseweg.
fn mit_weg(gpu: &Gpu, weg: DetailFilter) -> Developer {
    let dev = Developer::__with_detail_filter(gpu, weg);
    dev.wait_variants();
    dev
}

/// Referenz (nur Test): `detail_at` als direkter Filter wie GLSL
/// (`shaders.ts:394-418`), 25 Taps bei `uv + off * px`, jeder Tap bilinear
/// mit geklemmten Indizes aus 4 `textureLoad` der Quelle (exakt in f32).
const DIREKT_EIGEN: &str = r"
fn bilinear_quelle(x: vec2<f32>, hi: vec2<i32>) -> vec3<f32> {
  let x0 = floor(x);
  let f = x - x0;
  let i0 = clamp(vec2<i32>(x0), vec2<i32>(0), hi);
  let i1 = clamp(vec2<i32>(x0) + 1, vec2<i32>(0), hi);
  let a = textureLoad(src_tex, i0, 0).rgb;
  let b = textureLoad(src_tex, vec2<i32>(i1.x, i0.y), 0).rgb;
  let c = textureLoad(src_tex, vec2<i32>(i0.x, i1.y), 0).rgb;
  let d = textureLoad(src_tex, i1, 0).rgb;
  return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fn detail_at(uv: vec2<f32>) -> vec4<f32> {
  let hi = vec2<i32>(textureDimensions(src_tex)) - 1;
  let x = uv * vec2<f32>(hi + 1) - 0.5;
  var avg = vec3<f32>(0.0);
  var y_blur = 0.0;
  var wsum = 0.0;
  for (var oy = -2; oy <= 2; oy++) {
    for (var ox = -2; ox <= 2; ox++) {
      let sn = bilinear_quelle(x + vec2<f32>(f32(ox), f32(oy)), hi);
      let w = exp(-f32(ox * ox + oy * oy) / 4.5);
      y_blur += luminance(sn) * w;
      wsum += w;
      if (abs(ox) + abs(oy) == 1) {
        avg += sn;
      }
    }
  }
  return vec4<f32>(avg * 0.25, y_blur / max(wsum, 1e-4));
}
";

/// Wie `DIREKT_EIGEN`, aber jeder Tap per `textureSampleLevel` (Hardware-
/// Bilinear wie im GLSL); nur berichtet.
const DIREKT_HW: &str = r"
fn detail_at(uv: vec2<f32>) -> vec4<f32> {
  let px = 1.0 / vec2<f32>(textureDimensions(src_tex));
  var avg = vec3<f32>(0.0);
  var y_blur = 0.0;
  var wsum = 0.0;
  for (var oy = -2; oy <= 2; oy++) {
    for (var ox = -2; ox <= 2; ox++) {
      let off = vec2<f32>(f32(ox), f32(oy));
      let sn = textureSampleLevel(src_tex, src_sampler, uv + off * px, 0.0).rgb;
      let w = exp(-f32(ox * ox + oy * oy) / 4.5);
      y_blur += luminance(sn) * w;
      wsum += w;
      if (abs(ox) + abs(oy) == 1) {
        avg += sn;
      }
    }
  }
  return vec4<f32>(avg * 0.25, y_blur / max(wsum, 1e-4));
}
";

/// Develop mit einem Test-`detail_at` (Referenz), Uber ohne Varianten.
fn direkt(gpu: &Gpu, detail_at: &str) -> Developer {
    Developer::__from_wgsl(gpu, &__develop_wgsl_mit_detail_at(detail_at))
}

/// Referenz und Gegenstueck je Leseweg: der direkte Pfad mit derselben
/// Interpolation (`Load4` exakt, `Hardware` Hardware-Bilinear je Tap) und der
/// andere (nur berichtet).
fn referenzen<'a>(
    weg: DetailFilter,
    exakt: &'a Developer,
    glsl: &'a Developer,
) -> (&'a Developer, &'a Developer) {
    match weg {
        DetailFilter::Load4 => (exakt, glsl),
        DetailFilter::Hardware => (glsl, exakt),
    }
}

/// Name des DX12-Software-Adapters (Windows-VM).
const WARP: &str = "Microsoft Basic Render Driver";

/// Grenze `Hardware` gegen exakt (8 Bit Subtexel-Gewichte, Ruling Task 8b).
const HW_GEGEN_EXAKT: u8 = 3;

/// Auf WARP rundet der Hardware-Filter einen Cache-Abgriff anders als 25
/// Abgriffe der Quelle (Task 11: am Rand bis 3/255, innen ein Pixel 31/255
/// im direkten Hardware-Pfad, beide Cache-Wege dort bis 1/255 an exakt).
/// Dort gilt fuer `Hardware` die exakte Referenz mit `HW_GEGEN_EXAKT`, der
/// direkte Hardware-Pfad wird nur berichtet. `Load4` bleibt ueberall bei
/// 1/255 gegen exakt (Ruling 14).
fn hw_gegen_exakt(gpu: &Gpu, weg: DetailFilter) -> bool {
    weg == DetailFilter::Hardware && gpu.adapter_info.name.contains(WARP)
}

/// Prueft Cache `a` gegen die Referenz `r` (bis 1/255) bzw. auf WARP mit
/// `Hardware` gegen die exakte Referenz (`andere` = exakt, bis
/// `HW_GEGEN_EXAKT`). Liefert die gepruefte Abweichung und ihren Pixel.
fn pruefe_abweichung(
    gpu: &Gpu,
    weg: DetailFilter,
    a: &[u8],
    r: &[u8],
    andere: &[u8],
) -> (u8, usize, u8) {
    if hw_gegen_exakt(gpu, weg) {
        let (d, i) = max_abweichung(a, andere);
        (d, i, HW_GEGEN_EXAKT)
    } else {
        let (d, i) = max_abweichung(a, r);
        (d, i, 1)
    }
}

fn mit_geometrie(p: &DevelopParams, g: &Geometry) -> DevelopParams {
    p.clone().with_geometry(g.clone())
}

#[test]
fn cache_gleich_direkt_innen() {
    let gpu = gpu_fuer_test();
    let img = golden_bild();
    let src = hochladen(gpu, &img);
    let referenz = direkt(gpu, DIREKT_EIGEN);
    let glsl = direkt(gpu, DIREKT_HW);
    let geometrien = [
        ("ohne", Geometry::default()),
        ("crop-rotate", set_params("crop-rotate").geometry),
        (
            "lens-distortion-vignette",
            set_params("lens-distortion-vignette").geometry,
        ),
    ];
    for weg in lesewege(gpu) {
        let dev = mit_weg(gpu, weg);
        let (ref_dev, andere_dev) = referenzen(weg, &referenz, &glsl);
        for set in ["sharpness-max", "local-contrast-max"] {
            for (gname, g) in &geometrien {
                let p = mit_geometrie(&set_params(set), g);
                let a = dev.render_to_rgba8(gpu, &src, &p).expect("Cache");
                let r = ref_dev.render_to_rgba8(gpu, &src, &p).expect("Referenz");
                let h = andere_dev
                    .render_to_rgba8(gpu, &src, &p)
                    .expect("andere Interpolation");
                let (dr, ir) = max_abweichung(&a, &r);
                let (dh, _) = max_abweichung(&a, &h);
                eprintln!(
                    "innen {weg:?} {set} {gname}: gegen Referenz max {dr} (Pixel {ir}); \
                     gegen die andere Interpolation max {dh} p99 {}",
                    p99(&a, &h)
                );
                let (d, i, grenze) = pruefe_abweichung(gpu, weg, &a, &r, &h);
                assert!(
                    d <= grenze,
                    "{weg:?} {set} {gname}: Cache gegen Referenz {d}/255 an Pixel {i} \
                     (Grenze {grenze})"
                );
            }
        }
    }
}

/// Synthetische Quelle mit harten Kanten an allen vier Raendern und Ecken:
/// Schachbrett 4 px (dunkel/hell) innen, Rand 1 px oben rot, unten blau,
/// links gruen, rechts weiss, Ecken schwarz.
fn randbild(w: u32, h: u32) -> Rgb16Image {
    let v = |x: f64| (x * 65535.0).round() as u16;
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let links = x == 0;
            let rechts = x + 1 == w;
            let oben = y == 0;
            let unten = y + 1 == h;
            let rgb = match (links || rechts, oben || unten) {
                (true, true) => [0.0, 0.0, 0.0],
                _ if oben => [0.95, 0.05, 0.05],
                _ if unten => [0.05, 0.05, 0.95],
                _ if links => [0.05, 0.95, 0.05],
                _ if rechts => [1.0, 1.0, 1.0],
                _ if (x / 4 + y / 4) % 2 == 0 => [0.12, 0.1, 0.08],
                _ => [0.7, 0.75, 0.8],
            };
            data.extend(rgb.map(v));
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

/// Geometrien der Randfaelle: Subtexel-Crop, Rotation 45 Grad (UV ausserhalb
/// des Bildes), Verzeichnung, TCA.
fn rand_geometrien() -> [(&'static str, Geometry); 5] {
    let crop = Geometry {
        crop: CropRect {
            x0: 0.0037,
            y0: 0.0051,
            x1: 0.9931,
            y1: 0.9967,
        },
        ..Geometry::default()
    };
    let rotation = Geometry {
        straighten_angle: 45f64.to_radians(),
        ..Geometry::default()
    };
    let verzeichnung = Geometry {
        lens: LensCorrection {
            distortion: -0.7,
            ..LensCorrection::default()
        },
        ..Geometry::default()
    };
    let tca = Geometry {
        lens: LensCorrection {
            tca_r: 0.6,
            tca_b: -0.6,
            ..LensCorrection::default()
        },
        ..Geometry::default()
    };
    [
        ("ohne", Geometry::default()),
        ("crop-subtexel", crop),
        ("rotation-45", rotation),
        ("verzeichnung-0.7", verzeichnung),
        ("tca", tca),
    ]
}

#[test]
fn cache_gleich_direkt_rand() {
    let gpu = gpu_fuer_test();
    let referenz = direkt(gpu, DIREKT_EIGEN);
    let glsl = direkt(gpu, DIREKT_HW);
    let regler: [(f64, f64); 4] = [(1.0, 0.0), (0.0, 1.0), (0.0, -1.0), (1.0, 1.0)];
    let wege = lesewege(gpu);
    let mut faelle = 0;
    for &weg in &wege {
        let dev = mit_weg(gpu, weg);
        let (ref_dev, andere_dev) = referenzen(weg, &referenz, &glsl);
        let mut gesamt_max = 0u8;
        let mut glsl_max = 0u8;
        for (w, h) in [(64u32, 48u32), (1, 37), (37, 1)] {
            let img = randbild(w, h);
            let src = hochladen(gpu, &img);
            for (gname, g) in &rand_geometrien() {
                for (s, lc) in regler {
                    let mut a = lumen_core::adjustments::Adjustments::new_image();
                    a.sharpness = s;
                    a.local_contrast = lc;
                    let p = DevelopParams::from_adjustments(&a).with_geometry(g.clone());
                    let o = dev.render_to_rgba8(gpu, &src, &p).expect("Cache");
                    let r = ref_dev.render_to_rgba8(gpu, &src, &p).expect("Referenz");
                    let hw = andere_dev
                        .render_to_rgba8(gpu, &src, &p)
                        .expect("andere Interpolation");
                    let (d, i, grenze) = pruefe_abweichung(gpu, weg, &o, &r, &hw);
                    assert!(
                        d <= grenze,
                        "{weg:?} {w}x{h} {gname} s {s} lc {lc}: Cache gegen Referenz {d}/255 \
                         (Grenze {grenze}) an Pixel {i} (Cache {:?}, Referenz {:?}, \
                         andere Interpolation {:?})",
                        &o[i * 4..i * 4 + 4],
                        &r[i * 4..i * 4 + 4],
                        &hw[i * 4..i * 4 + 4]
                    );
                    gesamt_max = gesamt_max.max(max_abweichung(&o, &r).0);
                    glsl_max = glsl_max.max(max_abweichung(&o, &hw).0);
                    faelle += 1;
                }
            }
        }
        eprintln!(
            "cache_gleich_direkt_rand {weg:?}: gegen Referenz max {gesamt_max}, \
             gegen die andere Interpolation max {glsl_max}"
        );
    }
    assert_eq!(faelle, wege.len() * 3 * 5 * 4);
}

/// Sonde: Develop gibt `detail_at(win_uv(src_uv))` direkt aus (rgb = avg4, a =
/// gauss5x5(Y)); `if` mit Laufzeit-Bedingung, damit der Rest gueltig bleibt.
fn sonde(gpu: &Gpu, weg: DetailFilter) -> Developer {
    let alt = "let det = detail_at(win_uv(src_uv));";
    let src = develop_wgsl_for(weg);
    assert_eq!(src.matches(alt).count(), 1, "{alt} fehlt im Shader");
    let neu = format!("{alt}\n    if (u.sharpness > -1.0) {{ return det; }}");
    Developer::__from_wgsl_with_filter(gpu, &src.replacen(alt, &neu, 1), weg)
}

/// CPU-Referenz des direkten GLSL-Filters am Abfragepunkt `uv`: 25 Taps bei
/// `x + off` (`x = uv * dims - 0.5`), jeder bilinear mit geklemmten Indizes.
fn cpu_direkt(img: &Rgb16Image, uv: [f64; 2], wsum: f64) -> [f64; 4] {
    let bilinear = |x: f64, y: f64| -> [f64; 3] {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (i, k) = (x0 as i64, y0 as i64);
        let a = texel(img, i, k);
        let b = texel(img, i + 1, k);
        let c = texel(img, i, k + 1);
        let d = texel(img, i + 1, k + 1);
        std::array::from_fn(|n| {
            let oben = a[n] + (b[n] - a[n]) * fx;
            let unten = c[n] + (d[n] - c[n]) * fx;
            oben + (unten - oben) * fy
        })
    };
    let x = uv[0] * f64::from(img.width) - 0.5;
    let y = uv[1] * f64::from(img.height) - 0.5;
    let mut avg = [0.0; 3];
    let mut g = 0.0;
    for oy in -2i64..=2 {
        for ox in -2i64..=2 {
            let sn = bilinear(x + ox as f64, y + oy as f64);
            g += luminanz(sn) * (-((ox * ox + oy * oy) as f64) / 4.5).exp();
            if ox.abs() + oy.abs() == 1 {
                for c in 0..3 {
                    avg[c] += sn[c] * 0.25;
                }
            }
        }
    }
    [avg[0], avg[1], avg[2], g / wsum]
}

/// Quell-UV der Ausgabe-Pixelmitte `(px, py)` wie `vs_main` (UV-Matrix in
/// f32, ohne Linse).
fn quell_uv(p: &DevelopParams, img: &Rgb16Image, px: u32, py: u32, out: [u32; 2]) -> [f64; 2] {
    let g = &p.geometry;
    let m = uv_transform_matrix(
        &g.crop,
        g.straighten_angle,
        f64::from(img.width) / f64::from(img.height),
    )
    .map(f64::from);
    let u = (f64::from(px) + 0.5) / f64::from(out[0]);
    let v = (f64::from(py) + 0.5) / f64::from(out[1]);
    [m[0] * u + m[3] * v + m[6], m[1] * u + m[4] * v + m[7]]
}

#[test]
fn lesewege_wie_cpu() {
    let gpu = gpu_fuer_test();
    let wsum = gauss_wsum();
    let bilder = [
        ("golden", golden_bild()),
        ("64x48", randbild(64, 48)),
        ("1x37", randbild(1, 37)),
        ("37x1", randbild(37, 1)),
    ];
    let geometrien: Vec<(&str, Geometry)> = rand_geometrien()
        .into_iter()
        .filter(|(_, g)| g.lens == LensCorrection::default())
        .collect();
    assert_eq!(geometrien.len(), 3, "ohne, Subtexel-Crop, Rotation 45");
    let mut a = lumen_core::adjustments::Adjustments::new_image();
    a.sharpness = 0.5;
    for weg in lesewege(gpu) {
        let dev = sonde(gpu, weg);
        let mut gesamt = 0u8;
        let mut aussen = 0usize;
        for (bname, img) in &bilder {
            let src = hochladen(gpu, img);
            for (gname, g) in &geometrien {
                let p = DevelopParams::from_adjustments(&a).with_geometry(g.clone());
                let out = output_size(img.width, img.height, &p);
                let o = dev.render_to_rgba8(gpu, &src, &p).expect("Sonde");
                for py in 0..out[1] {
                    for px in 0..out[0] {
                        let uv = quell_uv(&p, img, px, py, out);
                        if uv.iter().any(|&t| !(0.0..=1.0).contains(&t)) {
                            aussen += 1;
                        }
                        let cpu = cpu_direkt(img, uv, wsum);
                        let i = ((py * out[0] + px) * 4) as usize;
                        for k in 0..4 {
                            let soll = (cpu[k].clamp(0.0, 1.0) * 255.0).round() as u8;
                            let d = o[i + k].abs_diff(soll);
                            assert!(
                                d <= 1,
                                "{weg:?} {bname} {gname} Pixel ({px}, {py}) uv {uv:?} Kanal {k}: \
                                 GPU {} CPU {soll} ({})",
                                o[i + k],
                                cpu[k]
                            );
                            gesamt = gesamt.max(d);
                        }
                    }
                }
            }
        }
        assert!(aussen > 0, "Rotation 45 fragt ausserhalb des Bildes ab");
        eprintln!("lesewege_wie_cpu {weg:?}: max {gesamt}/255, {aussen} Abfragen ausserhalb");
    }
}

#[test]
fn rueckfall_erzwungen() {
    assert_eq!(
        DetailFilter::for_features(wgpu::Features::empty()),
        DetailFilter::Load4,
        "ohne FLOAT32_FILTERABLE der Rueckfall"
    );
    assert_eq!(
        DetailFilter::for_features(wgpu::Features::FLOAT32_FILTERABLE),
        DetailFilter::Hardware
    );
    let gpu = gpu_fuer_test();
    let src = hochladen(gpu, &golden_bild());
    let standard = entwickler(gpu);
    assert_eq!(
        standard.__detail_filter(),
        DetailFilter::for_features(gpu.device.features()),
        "Developer::new waehlt nach den Geraete-Features"
    );
    let rueckfall = mit_weg(gpu, DetailFilter::Load4);
    assert_eq!(rueckfall.__detail_filter(), DetailFilter::Load4);
    assert!(
        !rueckfall.__detail_cache_filterable(),
        "Rueckfall: Bindung 9 nicht filterbar"
    );
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let p = set_params("sharpness-max");
    let r = rueckfall.render_to_rgba8(gpu, &src, &p).expect("Rueckfall");
    let s = standard.render_to_rgba8(gpu, &src, &p).expect("Standard");
    let fehler = pollster::block_on(scope.pop());
    assert!(fehler.is_none(), "wgpu-Validierungsfehler: {fehler:?}");
    let (d, i) = max_abweichung(&r, &s);
    eprintln!(
        "rueckfall_erzwungen: Standard {:?}, Rueckfall gegen Standard max {d} (Pixel {i})",
        standard.__detail_filter()
    );
    assert!(d <= 1, "Rueckfall gegen Standard {d}/255 an Pixel {i}");
    if standard.__detail_filter() == DetailFilter::Hardware {
        assert!(standard.__detail_cache_filterable());
    }
}

#[test]
fn geraet_fordert_float32_filterable() {
    let gpu = gpu_fuer_test();
    let f = wgpu::Features::FLOAT32_FILTERABLE;
    assert!(lumen_gpu::OPTIONAL_FEATURES.contains(f));
    assert!(lumen_gpu::OPTIONAL_FEATURES.contains(lumen_gpu::TIMER_FEATURES));
    assert_eq!(
        gpu.device.features().contains(f),
        gpu.adapter_features.contains(f),
        "angefordert, sobald der Adapter es hat"
    );
    eprintln!(
        "{} ({:?}): FLOAT32_FILTERABLE {}",
        gpu.adapter_info.name,
        gpu.adapter_info.backend,
        gpu.device.features().contains(f)
    );
}

#[test]
fn sampler_ohne_mip_und_aniso() {
    let gpu = gpu_fuer_test();
    let src = hochladen(gpu, &golden_bild());
    assert_eq!(src.texture.mip_level_count(), 1, "Quelle ohne Mipmaps");
    let dev = entwickler(gpu);
    let (aniso, mip) = dev.__sampler_desc();
    assert_eq!(aniso, 1, "Develop-Sampler ohne Anisotropie");
    assert_eq!(mip, wgpu::MipmapFilterMode::Nearest, "kein Mip-Filter");
}

#[test]
fn reglerzug_trifft_detail_cache() {
    let gpu = gpu_fuer_test();
    let src = hochladen(gpu, &golden_bild());
    let dev = entwickler(gpu);
    let basis = set_params("sharpness-max");
    for i in 0..10 {
        let mut p = basis.clone();
        p.adjustments.exposure = -0.5 + 0.1 * f64::from(i);
        render(gpu, &dev, &src, &p);
    }
    warte(gpu);
    assert_eq!(dev.__detail_passes(), 1, "Reglerzug baut den Cache neu");
    // Auch Schaerfe und lokaler Kontrast selbst loesen keinen Pass aus.
    let mut p = basis.clone();
    p.adjustments.sharpness = 0.2;
    p.adjustments.local_contrast = -0.6;
    render(gpu, &dev, &src, &p);
    assert_eq!(dev.__detail_passes(), 1);
}

#[test]
fn voll_und_drag_getrennt() {
    let gpu = gpu_fuer_test();
    let img = golden_bild();
    let voll = hochladen(gpu, &img);
    let drag = hochladen(gpu, &box_downscale(&img, img.width.max(img.height) / 2));
    assert_ne!(voll.id, drag.id, "Quell-IDs eindeutig");
    let dev = entwickler(gpu);
    let p = set_params("local-contrast-max");
    render(gpu, &dev, &voll, &p);
    render(gpu, &dev, &drag, &p);
    assert_eq!(dev.__detail_cache_entries(), 2);
    assert_eq!(dev.__detail_passes(), 2, "je Quelle ein Pass");
    render(gpu, &dev, &voll, &p);
    render(gpu, &dev, &drag, &p);
    warte(gpu);
    assert_eq!(dev.__detail_passes(), 2, "beide treffen");
    // Neue Quelle gleicher Groesse: eigener Eintrag (Quell-ID im Schluessel).
    let neu = hochladen(gpu, &img);
    render(gpu, &dev, &neu, &p);
    assert_eq!(dev.__detail_passes(), 3, "neue Quelle gleicher Groesse");
}

#[test]
fn bypass_ohne_detail_pass() {
    let gpu = gpu_fuer_test();
    let src = hochladen(gpu, &golden_bild());
    let dev = entwickler(gpu);
    let p = set_params("sharpness-max");
    render(gpu, &dev, &src, &p.clone().with_bypass(true));
    assert_eq!(
        dev.__detail_passes(),
        0,
        "Bypass rendert keinen Detail-Cache"
    );
    assert_eq!(dev.__detail_cache_entries(), 0);
    render(gpu, &dev, &src, &set_params("neutral-pv2"));
    assert_eq!(dev.__detail_passes(), 0, "ohne Schaerfe kein Pass");
    render(gpu, &dev, &src, &p);
    assert_eq!(dev.__detail_passes(), 1);
}

#[test]
fn bindung_9_im_layout() {
    let gpu = gpu_fuer_test();
    let src = hochladen(gpu, &golden_bild());
    let dev = entwickler(gpu);
    assert_eq!(
        dev.__layout_bindings(),
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        "Eintraege des Bind-Group-Layouts"
    );
    let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
    dev.render_to_rgba8(gpu, &src, &set_params("neutral-pv2"))
        .expect("ohne Detail");
    dev.render_to_rgba8(gpu, &src, &set_params("sharpness-max"))
        .expect("mit Detail");
    let fehler = pollster::block_on(scope.pop());
    assert!(fehler.is_none(), "wgpu-Validierungsfehler: {fehler:?}");
}

/// Review r1 GPU-4: Quelle am Texturlimit mit Schaerfen: der um 4 Texel
/// groessere Detail-Cache ergibt `TextureTooLarge` statt eines
/// unbehandelten Validierungsfehlers (Panik im Standard-Handler).
#[test]
fn detail_cache_am_texturlimit() {
    use lumen_core::adjustments::Adjustments;
    use lumen_gpu::GpuError;
    let gpu = gpu_fuer_test();
    let max = gpu.limits.max_texture_dimension_2d;
    let img = Rgb16Image {
        width: max - 1,
        height: 4,
        data: vec![0x6000; (max as usize - 1) * 4 * 3],
    };
    let src = hochladen(gpu, &img);
    let mut a = Adjustments::new_image();
    a.sharpness = 0.5;
    let p = DevelopParams::from_adjustments(&a);
    let dev = Developer::new_lazy(gpu, FORMAT);
    let size = output_size(img.width, img.height, &p);
    let r = dev.render(gpu, &src, &p, &ziel(gpu, size), size);
    assert!(
        matches!(r, Err(GpuError::TextureTooLarge { .. })),
        "gecacht: {r:?}"
    );
    let r = dev.render_uncached(gpu, &src, &p, size, &mut |cmd, _| {
        gpu.queue.submit([cmd]);
        None
    });
    assert!(
        matches!(r, Err(GpuError::TextureTooLarge { .. })),
        "frisch: {:?}",
        r.err()
    );
}

/// Review r1 GPU-1: scheitert die Anlage des Detail-Caches bzw. der
/// Masken-Wirkung, kommt `OutOfMemory`, die Caches sind leer und der
/// naechste Render gelingt.
#[test]
fn detail_oom_meldet_out_of_memory() {
    use lumen_core::adjustments::Adjustments;
    use lumen_core::mask::{
        LocalAdjustments, MaskId, MaskInstance, MaskShape, PointUv, RadialMask,
    };
    use lumen_gpu::GpuError;
    let gpu = gpu_fuer_test();
    let img = box_downscale(&golden_bild(), 256);
    let src = hochladen(gpu, &img);
    let mut a = Adjustments::new_image();
    a.sharpness = 0.5;
    let maske = MaskInstance {
        id: MaskId("m0".into()),
        shape: MaskShape::Radial(RadialMask {
            center: PointUv { u: 0.5, v: 0.5 },
            rx: 0.3,
            ry: 0.2,
            feather: 0.4,
        }),
        local_adj: LocalAdjustments {
            exposure: 0.5,
            ..LocalAdjustments::default()
        },
    };
    let p = DevelopParams::from_adjustments(&a).with_masks(vec![maske]);
    let size = output_size(img.width, img.height, &p);
    let t = ziel(gpu, size);
    let dev = entwickler(gpu);
    // Die erste Anlage (Masken-Wirkung, vor dem Detail-Cache) scheitert.
    dev.__fail_next_alloc(1);
    let r = dev.render(gpu, &src, &p, &t, size);
    assert!(matches!(r, Err(GpuError::OutOfMemory(_))), "{r:?}");
    assert_eq!(dev.__detail_cache_entries(), 0);
    assert_eq!(dev.__mask_effect_entries(), 0);
    // Ohne Haken: beide Caches gefuellt.
    let r = dev.render(gpu, &src, &p, &t, size);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(
        (dev.__detail_cache_entries(), dev.__mask_effect_entries()),
        (1, 1)
    );
    // Neue Quelle ohne Masken: die Anlage des Detail-Caches scheitert.
    let p2 = p.clone().with_masks(vec![]);
    let src2 = hochladen(gpu, &img);
    dev.__fail_next_alloc(1);
    let r = dev.render(gpu, &src2, &p2, &t, size);
    assert!(matches!(r, Err(GpuError::OutOfMemory(_))), "{r:?}");
    assert_eq!(dev.__detail_cache_entries(), 0, "geleert");
    // Danach wieder normal.
    dev.render(gpu, &src2, &p2, &t, size)
        .expect("Render nach OOM");
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

/// Review r2 GPU-3: das Texturlimit des Detail-Caches wird vor jeder
/// anderen Anlage geprueft; `TextureTooLarge` laesst gueltige Eintraege
/// anderer Groessen stehen und legt keine Masken-Wirkung an.
#[test]
fn texturlimit_vor_anlagen() {
    use lumen_core::adjustments::Adjustments;
    use lumen_core::mask::{
        LocalAdjustments, MaskId, MaskInstance, MaskShape, PointUv, RadialMask,
    };
    use lumen_gpu::GpuError;
    let gpu = gpu_fuer_test();
    let maske = MaskInstance {
        id: MaskId("m0".into()),
        shape: MaskShape::Radial(RadialMask {
            center: PointUv { u: 0.5, v: 0.5 },
            rx: 0.3,
            ry: 0.2,
            feather: 0.4,
        }),
        local_adj: LocalAdjustments {
            exposure: 0.5,
            ..LocalAdjustments::default()
        },
    };
    let dev = entwickler(gpu);
    // Kleine Quelle nur mit Maske: ein Eintrag der Masken-Wirkung.
    let klein = box_downscale(&golden_bild(), 256);
    let src_klein = hochladen(gpu, &klein);
    let p_klein =
        DevelopParams::from_adjustments(&Adjustments::new_image()).with_masks(vec![maske.clone()]);
    let size = output_size(klein.width, klein.height, &p_klein);
    dev.render(gpu, &src_klein, &p_klein, &ziel(gpu, size), size)
        .expect("kleiner Render");
    assert_eq!(dev.__mask_effect_entries(), 1);
    let passes = dev.__mask_passes();
    // Quelle am Texturlimit mit Maske und Schaerfen.
    let max = gpu.limits.max_texture_dimension_2d;
    let gross = Rgb16Image {
        width: max - 1,
        height: 4,
        data: vec![0x6000; (max as usize - 1) * 4 * 3],
    };
    let src_gross = hochladen(gpu, &gross);
    let mut a = Adjustments::new_image();
    a.sharpness = 0.5;
    let p = DevelopParams::from_adjustments(&a).with_masks(vec![maske]);
    let size = output_size(gross.width, gross.height, &p);
    let r = dev.render(gpu, &src_gross, &p, &ziel(gpu, size), size);
    assert!(matches!(r, Err(GpuError::TextureTooLarge { .. })), "{r:?}");
    assert_eq!(dev.__mask_effect_entries(), 1, "gueltiger Eintrag bleibt");
    assert_eq!(dev.__mask_passes(), passes, "keine neue Masken-Wirkung");
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
}

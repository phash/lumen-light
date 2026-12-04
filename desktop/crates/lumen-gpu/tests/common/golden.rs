//! Gemeinsame Golden-Helfer fuer `goldens.rs` und `proxy_parity.rs`:
//! Pfade, `sets.json`, PNG lesen, dE2000, Vergleich zweier RGBA8-Bilder und
//! die Gates (max. 2/255 pro Kanal, dE2000 je nach `LUMEN_DE_MODE`).

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use lumen_core::adjustments::Adjustments;
use lumen_core::edit_state::EditMask;
use lumen_core::lens::LensCorrection;
use lumen_core::mask::CountingIds;
use lumen_core::mask_serializer::wire_to_masks;
use lumen_core::transform::CropRect;
use lumen_gpu::{DevelopParams, Geometry, Gpu};
use lumen_raw::Rgb16Image;
use serde::Deserialize;
use serde_json::Value;

/// Toleranz laut Spike-Vorgabe: max. Kanalabweichung in 8-bit-Stufen.
pub const MAX_ABWEICHUNG: u8 = 2;

/// Default-Grenze fuer dE2000 (`LUMEN_DE_MAX` ueberschreibt).
pub const DE_GRENZE: f64 = 1.0;

/// Wie die dE2000-Grenze angewendet wird (`LUMEN_DE_MODE`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DeModus {
    /// Mittelwert pro Bild und Set muss unter der Grenze liegen (Default).
    Mittel,
    /// Jedes einzelne Pixel muss unter der Grenze liegen.
    Pixel,
    /// Nur messen und ausgeben, nicht pruefen.
    Aus,
}

pub fn de_modus_aus(wert: Option<&str>) -> DeModus {
    match wert.map(str::trim) {
        None | Some("") | Some("mean") | Some("mittel") => DeModus::Mittel,
        Some("pixel") => DeModus::Pixel,
        Some("off") | Some("aus") => DeModus::Aus,
        Some(other) => panic!("LUMEN_DE_MODE={other} unbekannt (mean|pixel|off)"),
    }
}

pub fn de_grenze_aus(wert: Option<&str>) -> f64 {
    match wert.map(str::trim) {
        None | Some("") => DE_GRENZE,
        Some(v) => v
            .parse()
            .unwrap_or_else(|_| panic!("LUMEN_DE_MAX={v} ist keine Zahl")),
    }
}

/// Modus und Grenze aus der Umgebung (`LUMEN_DE_MODE`, `LUMEN_DE_MAX`).
pub fn de_aus_env() -> (DeModus, f64) {
    let modus = de_modus_aus(std::env::var("LUMEN_DE_MODE").ok().as_deref());
    let grenze = de_grenze_aus(std::env::var("LUMEN_DE_MAX").ok().as_deref());
    eprintln!("dE2000-Pruefung: {modus:?}, Grenze {grenze}");
    (modus, grenze)
}

/// true = Set verletzt die dE-Grenze im gewaehlten Modus.
pub fn de_verletzt(modus: DeModus, grenze: f64, mean_de: f64, max_de: f64) -> bool {
    match modus {
        DeModus::Mittel => mean_de >= grenze,
        DeModus::Pixel => max_de >= grenze,
        DeModus::Aus => false,
    }
}

/// Repo-Wurzel; per `LUMEN_REPO_ROOT` ueberschreibbar (Testbinary auf einem anderen Rechner).
pub fn repo_root() -> PathBuf {
    match std::env::var_os("LUMEN_REPO_ROOT") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
    }
}

pub fn golden_root() -> PathBuf {
    repo_root().join("tests-fixtures/goldens")
}

/// GPU fuer einen Test; druckt den Adapter und prueft `LUMEN_EXPECT_ADAPTER`.
///
/// Ein Geraet je Testprozess (OnceLock): mehrere Testthreads, die
/// gleichzeitig `Gpu::headless()` aufrufen, liessen Mesa anv unter tb-ci
/// sporadisch mit SIGSEGV abstuerzen (histogram.rs, 2026-11-29).
pub fn gpu_fuer_test() -> &'static Gpu {
    static GPU: std::sync::OnceLock<Gpu> = std::sync::OnceLock::new();
    GPU.get_or_init(gpu_neu)
}

fn gpu_neu() -> Gpu {
    let gpu = Gpu::headless().expect("GPU fuer den Test noetig");
    eprintln!(
        "Adapter: {} ({:?}, {:?}, Treiber {} {})",
        gpu.adapter_info.name,
        gpu.adapter_info.device_type,
        gpu.adapter_info.backend,
        gpu.adapter_info.driver,
        gpu.adapter_info.driver_info
    );
    if let Ok(want) = std::env::var("LUMEN_EXPECT_ADAPTER") {
        assert!(
            gpu.adapter_info.name.contains(&want),
            "Adapter {:?} enthaelt nicht {want:?}",
            gpu.adapter_info.name
        );
    }
    gpu
}

/// Geometrie und Masken eines Sets (`sets.json`-Schluessel `edit`, N4),
/// Wire-Form wie `ImageEditState`; fehlende Felder = Identitaet.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GoldenEdit {
    pub crop: Option<CropRect>,
    /// Begradigung in Radiant.
    pub straighten_angle: Option<f64>,
    pub lens_correction: Option<LensCorrection>,
    pub masks: Option<Vec<EditMask>>,
}

impl GoldenEdit {
    /// Liest `edit` aus dem Set-JSON (serde, `deny_unknown_fields`).
    pub fn from_value(v: &Value) -> Result<GoldenEdit, serde_json::Error> {
        GoldenEdit::deserialize(v)
    }
}

/// Ein Eintrag aus `sets.json`.
pub struct GoldenSet {
    pub id: String,
    pub adjustments: Adjustments,
    /// N4: Zuschnitt, Winkel, Linse, Masken; `None` = wie bis N3.
    pub edit: Option<GoldenEdit>,
}

impl GoldenSet {
    /// Render-Parameter des Sets: Regler plus (falls vorhanden) Geometrie
    /// und Masken (Kennungen `m0`, `m1`, ... wie in den Vektoren).
    pub fn params(&self) -> DevelopParams {
        let p = DevelopParams::from_adjustments(&self.adjustments);
        let Some(edit) = &self.edit else {
            return p;
        };
        let geometry = Geometry {
            crop: edit.crop.unwrap_or_default(),
            straighten_angle: edit.straighten_angle.unwrap_or(0.0),
            lens: edit.lens_correction.unwrap_or_default(),
        };
        let masks = wire_to_masks(
            edit.masks.as_deref().unwrap_or(&[]),
            &mut CountingIds::default(),
        );
        p.with_geometry(geometry).with_masks(masks)
    }
}

/// `sets.json` -> typisierte Adjustments (serde, `deny_unknown_fields`).
pub fn load_sets(root: &Path) -> Vec<GoldenSet> {
    let sets: Value = serde_json::from_slice(&fs::read(root.join("sets.json")).unwrap()).unwrap();
    sets.as_array()
        .expect("sets.json ist kein Array")
        .iter()
        .map(|s| {
            let id = s["id"].as_str().expect("Set ohne id").to_owned();
            let adjustments = serde_json::from_value(s["adjustments"].clone())
                .unwrap_or_else(|e| panic!("{id}: Adjustments ungueltig: {e}"));
            let edit = s.get("edit").map(|e| {
                GoldenEdit::from_value(e)
                    .unwrap_or_else(|err| panic!("{id}: edit ungueltig: {err}"))
            });
            GoldenSet {
                id,
                adjustments,
                edit,
            }
        })
        .collect()
}

/// `(width, height)` aus `<fixture>/source.json`.
pub fn source_size(dir: &Path) -> (u32, u32) {
    let meta: Value = serde_json::from_slice(&fs::read(dir.join("source.json")).unwrap()).unwrap();
    (
        meta["width"].as_u64().unwrap() as u32,
        meta["height"].as_u64().unwrap() as u32,
    )
}

/// `<fixture>/source.rgb16` (u16 little endian, RGB) als `Rgb16Image`.
pub fn read_source(dir: &Path) -> Rgb16Image {
    let (width, height) = source_size(dir);
    let bytes = fs::read(dir.join("source.rgb16")).unwrap();
    assert_eq!(
        bytes.len(),
        width as usize * height as usize * 6,
        "source.rgb16 Groesse"
    );
    let data = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    Rgb16Image {
        width,
        height,
        data,
    }
}

/// PNG -> RGBA8 (Golden-PNGs sind RGBA8; RGB wird mit Alpha 255 ergaenzt).
pub fn read_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.bit_depth, png::BitDepth::Eight, "{}", path.display());
    let data = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => panic!("{}: Farbtyp {other:?} nicht erwartet", path.display()),
    };
    (info.width, info.height, rgba)
}

pub fn srgb8_to_lab(c: [u8; 3]) -> [f64; 3] {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(c[0]), lin(c[1]), lin(c[2]));
    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = (0.0193339 * r + 0.119192 * g + 0.9503041 * b) / 1.08883;
    let f = |t: f64| {
        if t > (6.0f64 / 29.0).powi(3) {
            t.cbrt()
        } else {
            t / (3.0 * (6.0f64 / 29.0).powi(2)) + 4.0 / 29.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIEDE2000 (Sharma, Wu, Dalal 2005), kL = kC = kH = 1.
pub fn delta_e2000(a: [f64; 3], b: [f64; 3]) -> f64 {
    use std::f64::consts::PI;
    let [l1, a1, b1] = a;
    let [l2, a2, b2] = b;
    let c1 = a1.hypot(b1);
    let c2 = a2.hypot(b2);
    let cm = (c1 + c2) / 2.0;
    let g = 0.5 * (1.0 - (cm.powi(7) / (cm.powi(7) + 25f64.powi(7))).sqrt());
    let a1p = (1.0 + g) * a1;
    let a2p = (1.0 + g) * a2;
    let c1p = a1p.hypot(b1);
    let c2p = a2p.hypot(b2);
    let hue = |bb: f64, ap: f64| {
        if bb == 0.0 && ap == 0.0 {
            0.0
        } else {
            let h = bb.atan2(ap).to_degrees();
            if h < 0.0 { h + 360.0 } else { h }
        }
    };
    let h1p = hue(b1, a1p);
    let h2p = hue(b2, a2p);
    let dlp = l2 - l1;
    let dcp = c2p - c1p;
    let dhp = if c1p * c2p == 0.0 {
        0.0
    } else if (h2p - h1p).abs() <= 180.0 {
        h2p - h1p
    } else if h2p - h1p > 180.0 {
        h2p - h1p - 360.0
    } else {
        h2p - h1p + 360.0
    };
    let dhp_big = 2.0 * (c1p * c2p).sqrt() * (dhp.to_radians() / 2.0).sin();
    let lpm = (l1 + l2) / 2.0;
    let cpm = (c1p + c2p) / 2.0;
    let hpm = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        (h1p + h2p) / 2.0
    } else if h1p + h2p < 360.0 {
        (h1p + h2p + 360.0) / 2.0
    } else {
        (h1p + h2p - 360.0) / 2.0
    };
    let t = 1.0 - 0.17 * (hpm - 30.0).to_radians().cos()
        + 0.24 * (2.0 * hpm).to_radians().cos()
        + 0.32 * (3.0 * hpm + 6.0).to_radians().cos()
        - 0.20 * (4.0 * hpm - 63.0).to_radians().cos();
    let dtheta = 30.0 * (-((hpm - 275.0) / 25.0).powi(2)).exp();
    let rc = 2.0 * (cpm.powi(7) / (cpm.powi(7) + 25f64.powi(7))).sqrt();
    let sl = 1.0 + 0.015 * (lpm - 50.0).powi(2) / (20.0 + (lpm - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * cpm;
    let sh = 1.0 + 0.015 * cpm * t;
    let rt = -(2.0 * dtheta * PI / 180.0).sin() * rc;
    ((dlp / sl).powi(2)
        + (dcp / sc).powi(2)
        + (dhp_big / sh).powi(2)
        + rt * (dcp / sc) * (dhp_big / sh))
        .sqrt()
}

/// Ergebnis eines Vergleichs zweier RGBA8-Bilder.
pub struct Ergebnis {
    pub fixture: String,
    pub set: String,
    pub max: u8,
    pub mean_de: f64,
    pub max_de: f64,
    pub over: usize,
}

/// Vergleicht ein Render mit einer Referenz (RGBA8, gleiche Groesse).
pub fn vergleiche(fixture: &str, set: &str, out: &[u8], referenz: &[u8]) -> Ergebnis {
    assert_eq!(out.len(), referenz.len(), "{fixture}/{set}: Laenge");
    let mut max = 0u8;
    let mut over = 0usize;
    let mut sum_de = 0.0;
    let mut max_de: f64 = 0.0;
    for (o, g) in out
        .as_chunks::<4>()
        .0
        .iter()
        .zip(referenz.as_chunks::<4>().0)
    {
        let d = (0..3).map(|c| o[c].abs_diff(g[c])).max().unwrap();
        max = max.max(d);
        if d > MAX_ABWEICHUNG {
            over += 1;
        }
        let de = delta_e2000(
            srgb8_to_lab([o[0], o[1], o[2]]),
            srgb8_to_lab([g[0], g[1], g[2]]),
        );
        sum_de += de;
        max_de = max_de.max(de);
    }
    Ergebnis {
        fixture: fixture.to_owned(),
        set: set.to_owned(),
        max,
        mean_de: sum_de / (out.len() / 4) as f64,
        max_de,
        over,
    }
}

/// true = Ergebnis verletzt eines der beiden Gates.
pub fn verletzt(r: &Ergebnis, modus: DeModus, grenze: f64) -> bool {
    r.max > MAX_ABWEICHUNG || de_verletzt(modus, grenze, r.mean_de, r.max_de)
}

/// Markdown-Tabelle aller Ergebnisse auf stderr.
pub fn drucke_tabelle(results: &[Ergebnis], modus: DeModus, grenze: f64) {
    eprintln!(
        "| Fixture | Set | max |d| | Pixel > {MAX_ABWEICHUNG} | mittl. dE2000 | max dE2000 |"
    );
    eprintln!("|---|---|---|---|---|---|");
    for r in results {
        eprintln!(
            "| {} | {} | {} | {} | {:.4} | {:.3} |{}",
            r.fixture,
            r.set,
            r.max,
            r.over,
            r.mean_de,
            r.max_de,
            if verletzt(r, modus, grenze) {
                " FAIL"
            } else {
                ""
            }
        );
    }
}

/// Groesster Einzelpixel-dE ueber alle Ergebnisse.
pub fn max_de_pixel(results: &[Ergebnis]) -> f64 {
    results.iter().map(|r| r.max_de).fold(0.0, f64::max)
}

/// Prueft beide Gates fuer alle Ergebnisse (panic mit Liste der Verletzer).
pub fn pruefe_gates(results: &[Ergebnis], modus: DeModus, grenze: f64) {
    let failed: Vec<String> = results
        .iter()
        .filter(|r| r.max > MAX_ABWEICHUNG)
        .map(|r| format!("{}/{} (max {})", r.fixture, r.set, r.max))
        .collect();
    assert!(
        failed.is_empty(),
        "{} von {} Sets ueber {MAX_ABWEICHUNG}/255: {}",
        failed.len(),
        results.len(),
        failed.join(", ")
    );
    let de_failed: Vec<String> = results
        .iter()
        .filter(|r| de_verletzt(modus, grenze, r.mean_de, r.max_de))
        .map(|r| {
            format!(
                "{}/{} (mittel {:.3}, max {:.3})",
                r.fixture, r.set, r.mean_de, r.max_de
            )
        })
        .collect();
    assert!(
        de_failed.is_empty(),
        "{} von {} Sets verletzen dE2000 < {grenze} ({modus:?}): {}",
        de_failed.len(),
        results.len(),
        de_failed.join(", ")
    );
}

//! `auto_straighten` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/straighten.ts` (Beilagen als PNG, Ruling 13b).
mod common;

use common::{Case, Fixture, assert_close, cases, num};
use lumen_core::auto_straighten::{
    ANALYSIS_SIZE, BIN_COUNT, BIN_DEG, MAX_TILT_DEG, MIN_APPLY_CONFIDENCE, StraightenResult,
    analyze_straighten_angle, next_straighten_angle, peak_bin,
};
use serde_json::Value;

/// `angleRad` ist ein Bin-Mittelpunkt mal `PI / 180` (nur `* /`).
const ANGLE_EPS: f64 = 1e-9;
/// Confidence aus f32-Bins in f64; bei gleichen Samples bitgleich.
const CONF_EPS: f64 = 1e-9;

fn fx() -> Fixture {
    fixture!("straighten")
}

/// PNG-Beilage -> RGBA8 (Exporter schreibt nur RGBA8).
fn read_png(name: &str) -> (u32, u32, Vec<u8>) {
    let path = common::fixture_path(name).display().to_string();
    let file = std::fs::File::open(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut buf = vec![0; reader.output_buffer_size().expect("Puffergroesse")];
    let info = reader.next_frame(&mut buf).expect("PNG-Frame");
    assert_eq!(info.bit_depth, png::BitDepth::Eight, "{path}");
    assert_eq!(info.color_type, png::ColorType::Rgba, "{path}");
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

/// Pixel eines Falls: Beilage (optional gekuerzt oder aufgefuellt) oder base64.
fn pixels(input: &Value) -> Vec<u8> {
    if let Some(name) = input["sidecar"].as_str() {
        let (w, h, mut data) = read_png(name);
        assert_eq!(u64::from(w), input["width"].as_u64().expect("width"));
        assert_eq!(u64::from(h), input["height"].as_u64().expect("height"));
        if let Some(t) = input["truncate"].as_u64() {
            data.truncate(data.len() - usize::try_from(t).expect("truncate"));
        }
        if let Some(p) = input["pad"].as_u64() {
            let byte = u8::try_from(input["padByte"].as_u64().expect("padByte")).expect("Byte");
            data.resize(data.len() + usize::try_from(p).expect("pad"), byte);
        }
        return data;
    }
    let s = input["data"].as_str().expect("data oder sidecar");
    assert!(s.is_empty(), "nur der leere Puffer steht inline");
    Vec::new()
}

/// Bin-Index aus dem Bin-Mittelpunkt (`angleRad` = -(bin + 0.5) * BIN_DEG + MAX).
fn bin_of(angle_rad: f64) -> i64 {
    let tilt_deg = -angle_rad * 180.0 / std::f64::consts::PI;
    #[allow(clippy::cast_possible_truncation)]
    let bin = ((tilt_deg + MAX_TILT_DEG) / BIN_DEG - 0.5).round() as i64;
    bin
}

fn assert_result(actual: Option<StraightenResult>, expected: &Value, ctx: &str) {
    if expected.is_null() {
        assert_eq!(actual, None, "{ctx}");
        return;
    }
    let a = actual.unwrap_or_else(|| panic!("{ctx}: erwartet Ergebnis, bekommen None"));
    let angle = num(&expected["angleRad"]);
    assert_eq!(bin_of(a.angle_rad), bin_of(angle), "{ctx}: Peak-Bin");
    assert_close(a.angle_rad, angle, ANGLE_EPS, &format!("{ctx}: angleRad"));
    assert_eq!(
        u64::from(a.edge_pixels),
        expected["edgePixels"].as_u64().expect("edgePixels"),
        "{ctx}: edgePixels"
    );
    assert_close(
        a.confidence,
        num(&expected["confidence"]),
        CONF_EPS,
        &format!("{ctx}: confidence"),
    );
}

#[test]
fn konstanten_wie_ts() {
    let f = fx();
    let c = cases(&f, "constants")[0];
    assert_eq!(
        ANALYSIS_SIZE as u64,
        c.output["ANALYSIS_SIZE"].as_u64().unwrap()
    );
    assert_eq!(
        MAX_TILT_DEG.to_bits(),
        num(&c.output["MAX_TILT_DEG"]).to_bits()
    );
    assert_eq!(BIN_DEG.to_bits(), num(&c.output["BIN_DEG"]).to_bits());
    assert_eq!(BIN_COUNT as u64, c.output["BIN_COUNT"].as_u64().unwrap());
    // Schwelle aus Editor.tsx onAutoStraighten (kein TS-Export).
    assert_eq!(MIN_APPLY_CONFIDENCE.to_bits(), 0.15f64.to_bits());
}

#[test]
fn winkel_wie_ts() {
    let f = fx();
    let all: Vec<&Case> = cases(&f, "analyzeStraightenAngle");
    let mut mit_ergebnis = 0;
    let mut unter_eins = 0;
    for c in &all {
        let data = pixels(&c.input);
        assert_result(analyze_straighten_angle(&data), &c.output, &c.name);
        if !c.output.is_null() {
            mit_ergebnis += 1;
            if num(&c.output["confidence"]) < 1.0 {
                unter_eins += 1;
            }
        }
    }
    // Kein hohler Test: Ergebnisse, None-Faelle und ungeklemmte Confidence.
    assert!(mit_ergebnis >= 10, "nur {mit_ergebnis} Faelle mit Ergebnis");
    assert!(all.len() - mit_ergebnis >= 4, "zu wenige None-Faelle");
    assert!(
        unter_eins >= 3,
        "nur {unter_eins} Faelle mit Confidence < 1"
    );
}

#[test]
fn gleichstand_niedrigster_bin() {
    // Wie die TS-Schleife: strikt `>` ab -1, der erste (niedrigste) Bin gewinnt.
    let mut bins = [0.0f32; BIN_COUNT];
    assert_eq!(peak_bin(&bins), 0, "alles 0: Bin 0");
    bins[10] = 2.0;
    bins[30] = 2.0;
    assert_eq!(peak_bin(&bins), 10);
    // Gleichstand nur ueber die Glaettung: 1 + 0.5 * 2 == 2.
    let mut bins = [0.0f32; BIN_COUNT];
    bins[5] = 1.0;
    bins[6] = 2.0;
    bins[7] = 1.0;
    bins[20] = 3.0;
    // v[6] = 2 + 0.5 + 0.5 = 3, v[20] = 3 -> 6 gewinnt.
    assert_eq!(peak_bin(&bins), 6);
    // Randbins: fehlende Nachbarn zaehlen 0.
    let mut bins = [0.0f32; BIN_COUNT];
    bins[0] = 1.0;
    bins[BIN_COUNT - 1] = 1.0;
    assert_eq!(peak_bin(&bins), 0);
    bins[0] = 0.5;
    assert_eq!(peak_bin(&bins), BIN_COUNT - 1);
}

#[test]
fn ohne_kanten_none() {
    let n = ANALYSIS_SIZE;
    // Gleichfarbig, leer, ein Byte zu kurz, weit zu kurz.
    let grau = vec![200u8; n * n * 4];
    assert_eq!(analyze_straighten_angle(&grau), None);
    assert_eq!(analyze_straighten_angle(&[]), None);
    assert_eq!(analyze_straighten_angle(&grau[..n * n * 4 - 1]), None);
    assert_eq!(analyze_straighten_angle(&[0, 0, 0]), None);
    // Fixture-Faelle ohne Ergebnis.
    let f = fx();
    let none: Vec<&Case> = cases(&f, "analyzeStraightenAngle")
        .into_iter()
        .filter(|c| c.output.is_null())
        .collect();
    for name in [
        "ohne_kanten",
        "steil_30",
        "block_26x27",
        "ein_byte_zu_kurz",
        "leer",
    ] {
        assert!(
            none.iter().any(|c| c.name == name),
            "{name} fehlt unter den None-Faellen"
        );
    }
}

#[test]
fn schwelle_genau_200_samples() {
    let f = fx();
    let c = cases(&f, "analyzeStraightenAngle")
        .into_iter()
        .find(|c| c.name == "block_27x27")
        .expect("block_27x27");
    assert_eq!(c.output["edgePixels"].as_u64(), Some(200));
    let r = analyze_straighten_angle(&pixels(&c.input)).expect("genau 200 reicht");
    assert_eq!(r.edge_pixels, 200);
}

#[test]
fn ergebnis_serde_wie_ts() {
    let r = StraightenResult {
        angle_rad: -0.5,
        confidence: 0.25,
        edge_pixels: 7,
    };
    let v = serde_json::to_value(r).unwrap();
    assert_eq!(
        v,
        serde_json::json!({ "angleRad": -0.5, "confidence": 0.25, "edgePixels": 7 })
    );
    let back: StraightenResult = serde_json::from_value(v).unwrap();
    assert_eq!(back, r);
}

// --- N4: Anwendungsregel (Editor.tsx onAutoStraighten) -------------------

fn ergebnis(angle_rad: f64, confidence: f64) -> StraightenResult {
    StraightenResult {
        angle_rad,
        confidence,
        edge_pixels: 500,
    }
}

#[test]
fn naechster_winkel_additiv() {
    let w = next_straighten_angle(0.02, Some(&ergebnis(0.03, 0.8))).expect("angewandt");
    assert_close(w, 0.05, 1e-15, "0.02 + 0.03");
    // Ungeklemmt: das Klemmen macht set_straighten_angle.
    let w = next_straighten_angle(0.17, Some(&ergebnis(0.1, 0.8))).expect("angewandt");
    assert_close(w, 0.27, 1e-15, "ohne Klemmen");
}

#[test]
fn naechster_winkel_schwelle() {
    assert_eq!(
        next_straighten_angle(0.0, Some(&ergebnis(0.03, 0.149))),
        None
    );
    assert_eq!(
        next_straighten_angle(0.0, Some(&ergebnis(0.03, MIN_APPLY_CONFIDENCE))),
        Some(0.03)
    );
}

#[test]
fn naechster_winkel_ohne_ergebnis() {
    assert_eq!(next_straighten_angle(0.1, None), None);
}

//! `histogram` und `auto_adjust` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/analysis.ts` (inkl. WB-Pipette aus Editor.tsx).
mod common;

use base64::Engine;
use common::{Case, Fixture, assert_close, cases, num};
use lumen_core::adjustments::{AdjustmentKey, Adjustments, ProcessVersion};
use lumen_core::auto_adjust::{
    ANALYSIS_SIZE, AutoTone, AutoWb, HistogramStats, analyze_pixels, compute_auto_tone,
    compute_auto_wb, wb_from_pixel,
};
use lumen_core::histogram::{
    HISTOGRAM_BIN_COUNT, HistogramBins, HistogramError, compute_histogram,
};
use serde_json::Value;

/// Auto-Ton geht durch `log2` (V8 gegen System-libm, bis 1 ulp).
const LOG_EPS: f64 = 1e-12;
/// Nur `+ - * /`.
const F64_EPS: f64 = 1e-12;

fn fx() -> Fixture {
    fixture!("analysis")
}

/// Kantenlaenge der Analyse-Beilagen. Bewusst 80 statt `ANALYSIS_SIZE` (200):
/// sechs 200x200-Beilagen haetten das Fixture-Budget gesprengt (Plan, Ruling 13a).
/// `analyze_pixels` haengt nicht von der Bildgroesse ab.
const BEILAGE_SEITE: u64 = 80;

fn sidecar(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("Beilage {path} nicht lesbar: {e}"))
}

/// Pixel eines Falls: base64 (`data`) oder Beilage (`sidecar`).
fn pixels(input: &Value) -> Vec<u8> {
    if let Some(s) = input["sidecar"].as_str() {
        return sidecar(s);
    }
    let s = input["data"].as_str().expect("data oder sidecar");
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .expect("base64")
}

fn u32s(v: &Value) -> Vec<u32> {
    v.as_array()
        .expect("Array")
        .iter()
        .map(|x| u32::try_from(x.as_u64().expect("ganze Zahl")).expect("u32"))
        .collect()
}

fn bins_of(v: &Value) -> HistogramBins {
    HistogramBins {
        r: u32s(&v["r"]),
        g: u32s(&v["g"]),
        b: u32s(&v["b"]),
        max: u32::try_from(v["max"].as_u64().expect("max")).expect("u32"),
    }
}

fn stats_of(v: &Value) -> HistogramStats {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("Statistik {v}: {e}"))
}

/// Startet bei `defaultAdjustments()` und setzt die Felder aus dem Fall.
fn current_of(v: &Value) -> Adjustments {
    let mut a = Adjustments::new_image();
    for (k, x) in v.as_object().expect("Objekt") {
        let key = AdjustmentKey::from_wire(k).unwrap_or_else(|| panic!("Schluessel {k}"));
        a.set(key, num(x));
    }
    a
}

fn opt_num(v: &Value) -> Option<f64> {
    if v.is_null() { None } else { Some(num(v)) }
}

fn assert_stats(actual: &HistogramStats, expected: &Value, ctx: &str) {
    let e = stats_of(expected);
    for (name, a, x) in [
        ("p005", actual.p005, e.p005),
        ("p500", actual.p500, e.p500),
        ("p995", actual.p995, e.p995),
        ("meanR", actual.mean_r, e.mean_r),
        ("meanG", actual.mean_g, e.mean_g),
        ("meanB", actual.mean_b, e.mean_b),
        ("trimmedMeanR", actual.trimmed_mean_r, e.trimmed_mean_r),
        ("trimmedMeanG", actual.trimmed_mean_g, e.trimmed_mean_g),
        ("trimmedMeanB", actual.trimmed_mean_b, e.trimmed_mean_b),
    ] {
        // Gleiche Rechenreihenfolge wie TS: bitgleich.
        assert_eq!(a.to_bits(), x.to_bits(), "{ctx}.{name}: {a:?} != {x:?}");
    }
}

/// Zeile `[exposure, whites, blacks, contrast|null]`.
fn assert_tone(actual: &AutoTone, expected: &Value, ctx: &str) {
    let row = expected.as_array().expect("Zeile");
    assert_eq!(row.len(), 4, "{ctx}");
    assert_close(
        actual.exposure,
        num(&row[0]),
        LOG_EPS,
        &format!("{ctx}.exposure"),
    );
    assert_close(
        actual.whites,
        num(&row[1]),
        F64_EPS,
        &format!("{ctx}.whites"),
    );
    assert_close(
        actual.blacks,
        num(&row[2]),
        F64_EPS,
        &format!("{ctx}.blacks"),
    );
    match (actual.contrast, opt_num(&row[3])) {
        (None, None) => {}
        (Some(a), Some(e)) => assert_close(a, e, F64_EPS, &format!("{ctx}.contrast")),
        (a, e) => panic!("{ctx}.contrast: erwartet {e:?}, bekommen {a:?}"),
    }
}

fn assert_wb(actual: &AutoWb, temperature: &Value, tint: &Value, ctx: &str) {
    assert_close(
        actual.temperature,
        num(temperature),
        F64_EPS,
        &format!("{ctx}.temperature"),
    );
    assert_close(actual.tint, num(tint), F64_EPS, &format!("{ctx}.tint"));
}

#[test]
fn konstanten_wie_ts() {
    let f = fx();
    let c = cases(&f, "constants");
    assert_eq!(
        c[0].output["HISTOGRAM_BIN_COUNT"].as_u64(),
        Some(HISTOGRAM_BIN_COUNT as u64)
    );
    // Privat in autoAdjust.ts (ANALYSIS_SIZE = 200), daher ohne Vektor.
    assert_eq!(ANALYSIS_SIZE, 200);
}

#[test]
fn histogramm_wie_ts() {
    let f = fx();
    let mut n = 0;
    for c in cases(&f, "computeHistogram") {
        let data = pixels(&c.input);
        if let Some(err) = c.output.get("error") {
            let bc = c.input["binCount"].as_u64().expect("binCount") as usize;
            let got = compute_histogram(&data, bc).expect_err(&c.name);
            match (err.as_str().expect("Fehlerart"), &got) {
                ("binCount", HistogramError::InvalidBinCount(x)) => assert_eq!(*x, bc),
                ("rgba", HistogramError::NotRgba { len }) => assert_eq!(*len, data.len()),
                _ => panic!("{}: erwartet {err}, bekommen {got:?}", c.name),
            }
            // Fehlertext byte-gleich zu TS.
            assert_eq!(
                got.to_string(),
                c.output["message"].as_str().unwrap(),
                "{}",
                c.name
            );
        } else if let Some(list) = c.input["binCounts"].as_array() {
            let outs = c.output.as_array().expect("Liste");
            assert_eq!(list.len(), outs.len(), "{}", c.name);
            for (bc, out) in list.iter().zip(outs) {
                let bc = bc.as_u64().unwrap() as usize;
                let got = compute_histogram(&data, bc).unwrap();
                assert_eq!(got, bins_of(out), "{} binCount {bc}", c.name);
                n += 1;
            }
        } else {
            let bc = c.input["binCount"].as_u64().expect("binCount") as usize;
            let got = compute_histogram(&data, bc).unwrap();
            assert_eq!(got, bins_of(&c.output), "{}", c.name);
        }
        n += 1;
    }
    assert!(n > 20, "zu wenige Histogramm-Faelle: {n}");
}

#[test]
fn statistik_wie_ts() {
    let f = fx();
    let all = cases(&f, "analyzePixels");
    for c in &all {
        let data = pixels(&c.input);
        let got = analyze_pixels(&data);
        if c.output.is_null() {
            assert_eq!(got, None, "{}", c.name);
        } else {
            let got = got.unwrap_or_else(|| panic!("{}: None statt Statistik", c.name));
            assert_stats(&got, &c.output, &c.name);
        }
    }
    // Jede Beilage kommt vor.
    let sidecars = all
        .iter()
        .filter(|c| c.input.get("sidecar").is_some())
        .count();
    assert_eq!(sidecars, 6);
}

fn tone_steps(c: &Case) -> usize {
    let outs = c.output.as_array().expect("Ausgabeliste");
    if let Some(q) = c.input["quantiles"].as_array() {
        let current = current_of(&c.input["current"]);
        let means = num(&c.input["means"]);
        assert_eq!(q.len(), outs.len(), "{}", c.name);
        for (i, (row, out)) in q.iter().zip(outs).enumerate() {
            let p = row.as_array().unwrap();
            let stats = HistogramStats {
                p005: num(&p[0]),
                p500: num(&p[1]),
                p995: num(&p[2]),
                mean_r: means,
                mean_g: means,
                mean_b: means,
                trimmed_mean_r: means,
                trimmed_mean_g: means,
                trimmed_mean_b: means,
            };
            assert_tone(
                &compute_auto_tone(&stats, &current),
                out,
                &format!("{}[{i}]", c.name),
            );
        }
        return q.len();
    }
    let steps = c.input["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), outs.len(), "{}", c.name);
    for (i, (s, out)) in steps.iter().zip(outs).enumerate() {
        let stats = stats_of(&s["stats"]);
        let current = current_of(&s["current"]);
        assert_tone(
            &compute_auto_tone(&stats, &current),
            out,
            &format!("{}[{i}]", c.name),
        );
    }
    steps.len()
}

#[test]
fn auto_ton_wie_ts() {
    let f = fx();
    let n: usize = cases(&f, "computeAutoTone")
        .iter()
        .map(|c| tone_steps(c))
        .sum();
    assert!(n > 175, "zu wenige Auto-Ton-Faelle: {n}");
}

/// Die 8 Abnahmefaelle aus tonemap.test.ts (je PV1 und PV2): mehrere Klicks
/// verketten sich, das Ergebnis eines Klicks ist der Stand des naechsten.
#[test]
fn auto_ton_abnahme_wie_ts() {
    let f = fx();
    let all: Vec<&Case> = cases(&f, "computeAutoTone")
        .into_iter()
        .filter(|c| c.name.starts_with("abnahme_"))
        .collect();
    assert_eq!(all.len(), 16);
    for c in all {
        let steps = c.input["steps"].as_array().unwrap();
        let mut adj = current_of(&steps[0]["current"]);
        for (i, s) in steps.iter().enumerate() {
            let tone = compute_auto_tone(&stats_of(&s["stats"]), &adj);
            assert_tone(&tone, &c.output[i], &format!("{}[{i}]", c.name));
            tone.apply_to(&mut adj);
            if let Some(next) = steps.get(i + 1) {
                for k in ["exposure", "contrast", "whites", "blacks"] {
                    let key = AdjustmentKey::from_wire(k).unwrap();
                    assert_close(adj.get(key), num(&next["current"][k]), LOG_EPS, &c.name);
                }
            }
        }
    }
}

#[test]
fn auto_wb_wie_ts() {
    let f = fx();
    let colours = &cases(&f, "computeAutoWbColours")[0].output;
    let colours = colours.as_array().unwrap();
    assert_eq!(colours.len(), 125);
    let mut n = 0;
    for c in cases(&f, "computeAutoWb") {
        let current = current_of(&c.input["current"]);
        if c.input.get("stats").is_some() {
            let got = compute_auto_wb(&stats_of(&c.input["stats"]), &current);
            assert_wb(&got, &c.output["temperature"], &c.output["tint"], &c.name);
            n += 1;
            continue;
        }
        let outs = c.output.as_array().unwrap();
        assert_eq!(outs.len(), colours.len(), "{}", c.name);
        for (i, (rgb, out)) in colours.iter().zip(outs).enumerate() {
            let rgb = rgb.as_array().unwrap();
            let stats = HistogramStats {
                p005: 0.0,
                p500: 0.5,
                p995: 1.0,
                mean_r: num(&rgb[0]),
                mean_g: num(&rgb[1]),
                mean_b: num(&rgb[2]),
                trimmed_mean_r: num(&rgb[0]),
                trimmed_mean_g: num(&rgb[1]),
                trimmed_mean_b: num(&rgb[2]),
            };
            let got = compute_auto_wb(&stats, &current);
            assert_wb(&got, &out[0], &out[1], &format!("{}[{i}]", c.name));
            n += 1;
        }
    }
    assert!(n > 375, "zu wenige Auto-WB-Faelle: {n}");
}

#[test]
fn pipette_wie_ts() {
    let f = fx();
    let all = cases(&f, "wbFromPixel");
    assert_eq!(all.len(), 32);
    for c in all {
        let rgb = u32s(&c.input["rgb"]);
        let rgb = [rgb[0] as u8, rgb[1] as u8, rgb[2] as u8];
        let current = current_of(&c.input["current"]);
        let got = wb_from_pixel(rgb, &current);
        assert_wb(&got, &c.output["temperature"], &c.output["tint"], &c.name);
    }
}

#[test]
fn ergebnisse_auf_regler_anwenden() {
    let mut adj = Adjustments::new_image();
    adj.saturation = 0.3;
    AutoTone {
        exposure: 1.0,
        whites: 0.2,
        blacks: -0.1,
        contrast: None,
    }
    .apply_to(&mut adj);
    assert_eq!(
        (adj.exposure, adj.whites, adj.blacks, adj.contrast),
        (1.0, 0.2, -0.1, 0.0)
    );
    AutoTone {
        exposure: 1.0,
        whites: 0.2,
        blacks: -0.1,
        contrast: Some(0.4),
    }
    .apply_to(&mut adj);
    assert_eq!(adj.contrast, 0.4);
    AutoWb {
        temperature: -0.5,
        tint: 0.25,
    }
    .apply_to(&mut adj);
    assert_eq!((adj.temperature, adj.tint), (-0.5, 0.25));
    // Andere Regler und die Prozessversion bleiben.
    assert_eq!(adj.saturation, 0.3);
    assert_eq!(adj.process_version, Some(ProcessVersion::V2));
}

/// Review Focus 3: schiefe Puffer geben None/Err, nie Panik oder Unsinn.
#[test]
fn leere_und_schiefe_puffer() {
    assert_eq!(analyze_pixels(&[]), None);
    assert_eq!(analyze_pixels(&[1, 2, 3]), None);
    // Laenge 5: TS liest undefined und rechnet NaN; Rust lehnt ab.
    assert_eq!(analyze_pixels(&[1, 2, 3, 4, 5]), None);
    assert_eq!(analyze_pixels(&[0; 4001]), None);
    // 1x1 liefert Statistik (Vergleich mit TS im Vektor "ein_pixel").
    let one = analyze_pixels(&[200, 100, 50, 0]).expect("1x1");
    assert!(one.p005 == one.p500 && one.p500 == one.p995);
    assert_eq!(one.mean_r, 200.0 / 1.0 / 255.0);

    assert_eq!(
        compute_histogram(&[1, 2, 3], 64),
        Err(HistogramError::NotRgba { len: 3 })
    );
    assert_eq!(
        compute_histogram(&[0; 8], 0),
        Err(HistogramError::InvalidBinCount(0))
    );
    assert_eq!(
        compute_histogram(&[0; 8], 257),
        Err(HistogramError::InvalidBinCount(257))
    );
    // binCount wird vor der Laenge geprueft (wie TS).
    assert_eq!(
        compute_histogram(&[0; 7], 0),
        Err(HistogramError::InvalidBinCount(0))
    );
    // Leer ist gueltig: alle Bins 0, max 1.
    let empty = compute_histogram(&[], HISTOGRAM_BIN_COUNT).unwrap();
    assert_eq!(empty.max, 1);
    assert!(
        empty
            .r
            .iter()
            .chain(&empty.g)
            .chain(&empty.b)
            .all(|&x| x == 0)
    );
    assert_eq!(empty.r.len(), HISTOGRAM_BIN_COUNT);
    // Grenzen 1 und 256 sind gueltig.
    assert_eq!(compute_histogram(&[255, 0, 128, 9], 1).unwrap().r, vec![1]);
    let full = compute_histogram(&[255, 0, 128, 9], 256).unwrap();
    assert_eq!((full.r[255], full.g[0], full.b[128]), (1, 1, 1));
}

/// Bin-Index als f64-Ausdruck wie TS fuer alle binCount x Werte: kein Index
/// ausserhalb, jeder Wert landet in genau einem Bin.
#[test]
fn histogramm_alle_bin_zahlen() {
    let data: Vec<u8> = (0..=255u8).flat_map(|v| [v, v, v, 255]).collect();
    for bc in 1..=256 {
        let h = compute_histogram(&data, bc).unwrap();
        assert_eq!(h.r.len(), bc);
        assert_eq!(h.r.iter().sum::<u32>(), 256, "binCount {bc}");
        assert_eq!(h.r, h.g);
        assert!(h.r[0] > 0 && h.r[bc - 1] > 0, "binCount {bc}");
    }
}

#[test]
fn statistik_serde_wie_ts() {
    let f = fx();
    let c = cases(&f, "analyzePixels")
        .into_iter()
        .find(|c| c.name == "bild_verlauf")
        .expect("bild_verlauf");
    let s = stats_of(&c.output);
    let back = serde_json::to_value(s).unwrap();
    assert!(common::json_eq(&back, &c.output), "{back} != {}", c.output);
    // AutoTone ohne Kontrast laesst den Schluessel weg (Partial in TS).
    let t = AutoTone {
        exposure: 0.5,
        whites: 0.0,
        blacks: 0.0,
        contrast: None,
    };
    let v = serde_json::to_value(t).unwrap();
    assert!(v.get("contrast").is_none(), "{v}");
}

#[test]
fn beilagen_groesse_wie_angegeben() {
    let f = fx();
    let mut n = 0;
    for c in f.cases.iter().filter(|c| c.input.get("sidecar").is_some()) {
        let w = c.input["width"]
            .as_u64()
            .unwrap_or_else(|| panic!("{}: width fehlt", c.name));
        let h = c.input["height"]
            .as_u64()
            .unwrap_or_else(|| panic!("{}: height fehlt", c.name));
        assert_eq!((w, h), (BEILAGE_SEITE, BEILAGE_SEITE), "{}", c.name);
        let data = pixels(&c.input);
        assert_eq!(data.len() as u64, w * h * 4, "{}: Beilagenlaenge", c.name);
        n += 1;
    }
    // 6 Bilder je computeHistogram und analyzePixels.
    assert_eq!(n, 12);
}

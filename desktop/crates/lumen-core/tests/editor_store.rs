//! `editor` (Zustand + Store-Aktionen) gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/editor_store.ts` (echter Zustand-Store unter
//! vi.useFakeTimers, Ausgabe in Wire-Form).
mod common;

use common::{Fixture, cases, num};
use lumen_core::adjustments::{AdjustmentKey, HslAxisKind, HslChannel, ProcessVersion};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::{AdjustmentsInput, EditorState, LensPartial, LensSource, LinearPoint};
use lumen_core::history::Millis;
use lumen_core::mask::{LocalAdjKey, MaskId, MaskKind, PointUv};
use lumen_core::transform::CropRect;
use serde_json::{Value, json};

/// Zielgroesse der Fixture (Spec "Vektoren gegen TS": <= 64 KiB).
const MAX_FIXTURE_BYTES: u64 = 65_536;

/// Befehle der Geometrie- und Masken-Aktionen (N4); jeder braucht Vektoren.
const N4_OPS: [&str; 16] = [
    "crop",
    "angle",
    "lens",
    "lensProfile",
    "resetGeometry",
    "addLinear",
    "addRadial",
    "removeMask",
    "selectMask",
    "linPoint",
    "radCenter",
    "radRadii",
    "feather",
    "local",
    "removeSelected",
    "clearMasks",
];

fn fx() -> Fixture {
    fixture!("editor_store")
}

fn achse(v: &Value) -> HslAxisKind {
    let s = v.as_str().expect("Achse");
    HslAxisKind::ALL
        .into_iter()
        .find(|k| k.wire_name() == s)
        .unwrap_or_else(|| panic!("unbekannte HSL-Achse {s}"))
}

fn kanal(v: &Value) -> HslChannel {
    let s = v.as_str().expect("Kanal");
    HslChannel::ALL
        .into_iter()
        .find(|c| c.wire_name() == s)
        .unwrap_or_else(|| panic!("unbekannter HSL-Kanal {s}"))
}

fn index(v: &Value) -> usize {
    usize::try_from(v.as_u64().expect("Index")).expect("Index passt in usize")
}

/// Masken-Adresse der Vektoren: Listenindex oder `"unbekannt"` (eine ID, die
/// es nicht gibt).
fn masken_id(st: &EditorState, v: &Value) -> MaskId {
    if v.as_str() == Some("unbekannt") {
        return MaskId("unbekannt".to_owned());
    }
    let i = index(v);
    st.masks
        .get(i)
        .unwrap_or_else(|| panic!("Maskenindex {i} fehlt"))
        .id
        .clone()
}

fn masken_index(st: &EditorState, id: Option<&MaskId>) -> Value {
    id.and_then(|id| st.masks.iter().position(|m| &m.id == id))
        .map_or(Value::Null, |i| json!(i))
}

fn punkt(v: &Value) -> PointUv {
    PointUv {
        u: num(&v["u"]),
        v: num(&v["v"]),
    }
}

fn rechteck(v: &Value) -> CropRect {
    CropRect {
        x0: num(&v["x0"]),
        y0: num(&v["y0"]),
        x1: num(&v["x1"]),
        y1: num(&v["y1"]),
    }
}

/// Teilobjekt von `setLensCorrection`: fehlender Schluessel = `None`.
fn linsen_teil(v: &Value) -> LensPartial {
    let feld = |k: &str| v.get(k).map(num);
    LensPartial {
        distortion: feld("distortion"),
        vignette: feld("vignette"),
        tca_r: feld("tcaR"),
        tca_b: feld("tcaB"),
    }
}

fn linsen_quelle(v: &Value) -> LensSource {
    match v.as_str().expect("Quelle") {
        "manual" => LensSource::Manual,
        "auto" => LensSource::Auto,
        other => panic!("unbekannte Quelle {other}"),
    }
}

fn verlaufspunkt(v: &Value) -> LinearPoint {
    match v.as_str().expect("which") {
        "p1" => LinearPoint::P1,
        "p2" => LinearPoint::P2,
        other => panic!("unbekannter Punkt {other}"),
    }
}

fn lokal(v: &Value) -> LocalAdjKey {
    let s = v.as_str().expect("lokaler Schluessel");
    LocalAdjKey::from_wire(s).unwrap_or_else(|| panic!("unbekannter lokaler Schluessel {s}"))
}

/// Grundstand aus der Fixture (`toEditState` eines frischen Stores).
fn grundstand(f: &Fixture) -> Value {
    let c = cases(f, "grundstand");
    assert_eq!(c.len(), 1, "genau ein Grundstand");
    c[0].output.clone()
}

/// Gleichheit wie `same` im Exporter: Zahlen bitgenau (-0 ist nicht 0),
/// Sonderwerte der Fixture als String (serde_json schreibt sie als `null`).
fn gleich(got: &Value, want: &Value) -> bool {
    match (got, want) {
        (Value::Null, Value::String(s)) => matches!(s.as_str(), "NaN" | "Infinity" | "-Infinity"),
        (Value::Number(g), Value::String(s)) if s == "-0" => g
            .as_f64()
            .is_some_and(|g| g.to_bits() == (-0.0_f64).to_bits()),
        (Value::Number(g), Value::Number(w)) => {
            g.as_f64().map(f64::to_bits) == w.as_f64().map(f64::to_bits)
        }
        (Value::Array(g), Value::Array(w)) => {
            g.len() == w.len() && g.iter().zip(w).all(|(a, b)| gleich(a, b))
        }
        (Value::Object(g), Value::Object(w)) => {
            g.len() == w.len()
                && g.iter()
                    .all(|(k, a)| w.get(k).is_some_and(|b| gleich(a, b)))
        }
        _ => got == want,
    }
}

/// Wie `diff` im Exporter: Objekte rekursiv nur mit abweichenden Schluesseln,
/// alles andere ganz.
fn differenz(v: &Value, base: &Value) -> Value {
    let (Value::Object(v), Value::Object(base)) = (v, base) else {
        panic!("differenz nur fuer Objekte");
    };
    let mut out = serde_json::Map::new();
    for (k, x) in v {
        match (x, base.get(k)) {
            (Value::Object(_), Some(b @ Value::Object(_))) => {
                let d = differenz(x, b);
                if d.as_object().is_some_and(|m| !m.is_empty()) {
                    out.insert(k.clone(), d);
                }
            }
            (_, Some(b)) if gleich(x, b) => {}
            _ => {
                out.insert(k.clone(), x.clone());
            }
        }
    }
    Value::Object(out)
}

/// Spielt ein Skript wie der TS-Exporter: vor jedem Schritt `tick(t)` (die Uhr
/// des Exporters laeuft auf t), dann der Befehl. Ausgabe wie TS (Stand als
/// Differenz zum Grundstand).
fn spiele(steps: &[Value], base: &Value) -> Vec<Value> {
    let mut st = EditorState::new();
    let mut out = Vec::new();
    for step in steps {
        let s = step.as_array().expect("Schritt");
        let op = s[0].as_str().expect("op");
        let t = Millis(s[1].as_u64().expect("t"));
        st.tick(t);
        let mut ret = Value::Null;
        match op {
            "set" => {
                let key = AdjustmentKey::from_wire(s[2].as_str().expect("Schluessel"))
                    .expect("bekannter Schluessel");
                st.set_adjustment(key, num(&s[3]), t);
            }
            "resetAll" => st.reset_all(t),
            "apply" => st.apply_adjustments(&AdjustmentsInput::from_json(&s[2]), t),
            "pv" => {
                let v = u8::try_from(s[2].as_u64().expect("PV")).expect("PV als u8");
                st.set_process_version(ProcessVersion::try_from(v).expect("PV 1|2"), t);
            }
            "hsl" => st.set_hsl_channel(achse(&s[2]), kanal(&s[3]), num(&s[4]), t),
            "resetHsl" => st.reset_hsl(t),
            "curveSet" => st.set_tone_curve_point(index(&s[2]), num(&s[3]), num(&s[4]), t),
            "curveAdd" => {
                ret = match st.add_tone_curve_point(num(&s[2]), num(&s[3]), t) {
                    Some(i) => json!(i),
                    None => Value::Null,
                };
            }
            "curveRemove" => st.remove_tone_curve_point(index(&s[2]), t),
            "resetCurve" => st.reset_tone_curve(t),
            "bypass" => st.set_bypass(s[2].as_bool().expect("bool")),
            "applyEdit" => {
                let wire: ImageEditState =
                    serde_json::from_value(s[2].clone()).expect("Wire-Stand");
                st.apply_edit_state(wire);
            }
            "newImage" => st.reset_for_new_image(),
            "undo" => {
                st.undo(t);
            }
            "redo" => {
                st.redo(t);
            }
            "tick" => {}
            "crop" => st.set_crop_rect(rechteck(&s[2]), t),
            "angle" => st.set_straighten_angle(num(&s[2]), t),
            "lens" => st.set_lens_correction(linsen_teil(&s[2]), linsen_quelle(&s[3]), t),
            "lensProfile" => st.set_lens_profile(s[2].as_str().map(str::to_owned), t),
            "resetGeometry" => st.reset_geometry(t),
            "addLinear" | "addRadial" => {
                let kind = if op == "addLinear" {
                    MaskKind::Linear
                } else {
                    MaskKind::Radial
                };
                let id = st.add_mask(kind, t);
                ret = masken_index(&st, id.as_ref());
            }
            "removeMask" => {
                let id = masken_id(&st, &s[2]);
                st.remove_mask(&id, t);
            }
            "selectMask" => {
                let id = (!s[2].is_null()).then(|| masken_id(&st, &s[2]));
                st.select_mask(id.as_ref());
            }
            "linPoint" => {
                let id = masken_id(&st, &s[2]);
                st.set_linear_mask_point(&id, verlaufspunkt(&s[3]), punkt(&s[4]), t);
            }
            "radCenter" => {
                let id = masken_id(&st, &s[2]);
                st.set_radial_mask_center(&id, punkt(&s[3]), t);
            }
            "radRadii" => {
                let id = masken_id(&st, &s[2]);
                st.set_radial_mask_radii(&id, num(&s[3]), num(&s[4]), t);
            }
            "feather" => {
                let id = masken_id(&st, &s[2]);
                st.set_mask_feather(&id, num(&s[3]), t);
            }
            "local" => {
                let id = masken_id(&st, &s[2]);
                st.set_mask_local_adjustment(&id, lokal(&s[3]), num(&s[4]), t);
            }
            "removeSelected" => st.remove_selected_mask(t),
            "clearMasks" => st.clear_masks(t),
            other => panic!("unbekannter Befehl {other}"),
        }
        let wire = serde_json::to_value(st.to_edit_state()).expect("Wire serialisierbar");
        let gewaehlt = st.selected_mask().map(|m| m.id.clone());
        out.push(json!([
            differenz(&wire, base),
            st.bypass,
            st.past_len(),
            st.future_len(),
            ret,
            masken_index(&st, gewaehlt.as_ref())
        ]));
    }
    out
}

/// Strenger Vergleich der Wire-Form: Zahlen bitgenau (TS-Ganzzahlen sind
/// dieselben f64), Objekte ohne Ruecksicht auf die Schluesselreihenfolge.
/// Sonderwerte stehen in der Fixture als String; serde_json schreibt nicht
/// endliche Zahlen als `null`, "-0" bleibt eine Zahl.
fn vergleiche(got: &Value, want: &Value, pfad: &str) {
    match (got, want) {
        (_, Value::String(s)) if matches!(s.as_str(), "NaN" | "Infinity" | "-Infinity") => {
            assert!(got.is_null(), "{pfad}: erwartet {s}, bekommen {got}");
        }
        (Value::Number(g), Value::String(s)) if s == "-0" => {
            let g = g.as_f64().expect("f64");
            assert_eq!(
                g.to_bits(),
                (-0.0_f64).to_bits(),
                "{pfad}: erwartet -0, bekommen {g:?}"
            );
        }
        (Value::Number(g), Value::Number(w)) => {
            let (g, w) = (g.as_f64().expect("f64"), w.as_f64().expect("f64"));
            assert_eq!(
                g.to_bits(),
                w.to_bits(),
                "{pfad}: erwartet {w:?}, bekommen {g:?}"
            );
        }
        (Value::Array(g), Value::Array(w)) => {
            assert_eq!(g.len(), w.len(), "{pfad}: Laenge");
            for (i, (a, b)) in g.iter().zip(w).enumerate() {
                vergleiche(a, b, &format!("{pfad}[{i}]"));
            }
        }
        (Value::Object(g), Value::Object(w)) => {
            let mut gk: Vec<&String> = g.keys().collect();
            let mut wk: Vec<&String> = w.keys().collect();
            gk.sort();
            wk.sort();
            assert_eq!(gk, wk, "{pfad}: Schluessel");
            for (k, b) in w {
                vergleiche(&g[k], b, &format!("{pfad}.{k}"));
            }
        }
        _ => assert_eq!(got, want, "{pfad}"),
    }
}

#[test]
fn grundstand_wie_ts() {
    let f = fx();
    let got = serde_json::to_value(EditorState::new().to_edit_state()).expect("Wire");
    vergleiche(&got, &grundstand(&f), "grundstand");
}

#[test]
fn aktionen_wie_ts() {
    let f = fx();
    let base = grundstand(&f);
    let mut geprueft = 0;
    let mut ops = std::collections::BTreeSet::new();
    for c in cases(&f, "editorScript") {
        let steps = c.input["steps"].as_array().expect("steps");
        ops.extend(steps.iter().filter_map(|s| s[0].as_str()));
        let want = c.output.as_array().expect("output");
        assert_eq!(steps.len(), want.len(), "{}", c.name);
        let got = spiele(steps, &base);
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            vergleiche(g, w, &format!("{} Schritt {i} {}", c.name, steps[i]));
            geprueft += 1;
        }
    }
    assert!(geprueft > 100, "nur {geprueft} Schritte geprueft");
    let fehlend: Vec<_> = N4_OPS.iter().filter(|o| !ops.contains(*o)).collect();
    assert!(fehlend.is_empty(), "N4-Befehle ohne Vektor: {fehlend:?}");
}

#[test]
fn desktop_felder_im_vektor() {
    // N5 (Ruling 6): applyAdjustments mit Desktop-Feldern ist ein Vektor-Fall.
    let f = fx();
    let c = cases(&f, "editorScript")
        .into_iter()
        .find(|c| c.name == "anwenden_desktop_felder")
        .expect("Skript anwenden_desktop_felder");
    let out = c.output.as_array().expect("output");
    let adj = |i: usize| &out[i][0]["adjustments"];
    assert_eq!(adj(0)["noiseReductionColor"], 0.4);
    assert_eq!(adj(0)["noiseReductionDetail"], 0.9);
    // Ohne Felder = Standard: keine Differenz zum Grundstand.
    assert!(adj(1).get("noiseReductionColor").is_none(), "{}", adj(1));
    assert!(adj(1).get("noiseReductionDetail").is_none(), "{}", adj(1));
    assert_eq!(adj(2)["noiseReductionColor"], 1);
    assert_eq!(adj(2)["noiseReductionDetail"], 1);
}

#[test]
fn fixture_klein() {
    let path = common::fixture_path("editor_store.json");
    let len = std::fs::metadata(&path)
        .unwrap_or_else(|e| panic!("{} fehlt: {e}", path.display()))
        .len();
    assert!(
        len <= MAX_FIXTURE_BYTES,
        "editor_store.json ist {len} Bytes, Ziel {MAX_FIXTURE_BYTES}"
    );
}

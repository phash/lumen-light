//! `profile_yaml` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/profile_yaml.ts` (yaml@2.9.1).
//!
//! Gegenprobe "TS liest Rust": `rust_ausgabe_aktuell` schreibt unter
//! `LUMEN_BLESS=1` `tests/fixtures/profile_yaml.rust-out.json`, das der
//! Exporter mit `parseProfileYaml` zurueckliest.
mod common;

use std::collections::HashMap;

use common::{Case, Fixture, cases};
use lumen_core::mask::MaskKind;
use lumen_core::profile_yaml::{
    PROFILE_VERSION, ProfileFile, ProfileYamlError, parse_profile_yaml, serialize_profile_yaml,
};
use lumen_core::validate::ValidationError;
use serde_json::{Value, json};

fn fx() -> Fixture {
    fixture!("profile_yaml")
}

// ----- Helfer -----

/// Fixture-Zahl "-0" wieder als Zahl -0.0 (nur ausserhalb von `name`).
/// "NaN"/"Infinity" kann serde_json nicht halten; diese Faelle stehen in
/// `STRENGER` und werden nie typisiert gelesen.
fn decode(v: &Value) -> Value {
    match v {
        Value::String(s) if s == "-0" => json!(-0.0),
        Value::Array(a) => Value::Array(a.iter().map(decode).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| {
                    let x = if k == "name" { x.clone() } else { decode(x) };
                    (k.clone(), x)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// TS-Profil (Fixture) als Rust-Typ; fehlende Felder bekommen die
/// Standardwerte wie beim Lesen.
fn profile(v: &Value) -> ProfileFile {
    serde_json::from_value(decode(v)).unwrap_or_else(|e| panic!("ProfileFile {v}: {e}"))
}

/// Gleichheit Bit fuer Bit (unterscheidet -0 und 0, 1 == 1.0).
fn bits_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            x.as_f64().map(f64::to_bits) == y.as_f64().map(f64::to_bits)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| bits_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| bits_eq(v, w)))
        }
        _ => a == b,
    }
}

fn assert_same(got: &ProfileFile, want: &ProfileFile, ctx: &str) {
    let g = serde_json::to_value(got).expect("serialisierbar");
    let w = serde_json::to_value(want).expect("serialisierbar");
    assert!(bits_eq(&g, &w), "{ctx}:\n  Rust {g}\n  TS   {w}");
}

fn text(c: &Case) -> &str {
    c.input["text"].as_str().expect("input.text")
}

/// TS laesst diese Dateien durch (das Backend hat geprueft), Rust lehnt sie
/// mit diesem Text ab (Builder-Ruling 9, Review Focus 1).
const STRENGER: &[(&str, &str)] = &[
    (
        "proto_schluessel",
        "Profil-Datei hat ungültige Anpassungen: __proto__: Feld ist unbekannt.",
    ),
    (
        "merge_schluessel",
        "Profil-Datei hat ungültige Anpassungen: <<: Feld ist unbekannt.",
    ),
    (
        "pv_float",
        "Profil-Datei hat ungültige Anpassungen: processVersion: Wert hat den falschen Typ (Kommazahl 1.0).",
    ),
    (
        "geometrie_zahl",
        "Profil-Datei hat eine ungültige Geometrie: geometry: Wert hat den falschen Typ (Zahl 5).",
    ),
    (
        "geometrie_yes",
        "Profil-Datei hat eine ungültige Geometrie: manualLensOverride: Wert hat den falschen Typ (Text „yes“).",
    ),
    (
        "wert_als_text",
        "Profil-Datei hat ungültige Anpassungen: exposure: Wert hat den falschen Typ (Text „0.5“).",
    ),
    (
        "fremder_schluessel",
        "Profil-Datei hat ungültige Anpassungen: foo: Feld ist unbekannt.",
    ),
    (
        "wert_nan",
        "Profil-Datei hat ungültige Anpassungen: exposure: Wert ist keine endliche Zahl.",
    ),
    (
        "wert_unendlich",
        "Profil-Datei hat ungültige Anpassungen: contrast: Wert ist keine endliche Zahl.",
    ),
    (
        "wert_bool",
        "Profil-Datei hat ungültige Anpassungen: exposure: Wert hat den falschen Typ (Wahrheitswert true).",
    ),
    (
        "ausser_bereich",
        "Profil-Datei hat ungültige Anpassungen: exposure: Wert 7 liegt außerhalb des Bereichs -5 bis 5.",
    ),
    (
        "maske_kaputt",
        "Profil-Datei hat ungültige Masken: masks[0].mask: Pflichtfeld fehlt.",
    ),
    (
        "maske_typ_unbekannt",
        "Profil-Datei hat ungültige Masken: masks[0].type: Wert „kreis“ ist nicht erlaubt (erlaubt: linear, radial).",
    ),
    (
        "maske_zahl",
        "Profil-Datei hat ungültige Masken: masks[0]: Wert hat den falschen Typ (Zahl 5).",
    ),
    (
        "maske_nan",
        "Profil-Datei hat ungültige Masken: masks[0].mask.center.u: Wert ist keine endliche Zahl.",
    ),
    (
        "fuenf_lineare_masken",
        "Profil-Datei hat ungültige Masken: Zu viele Masken (linear): 5, erlaubt sind höchstens 4.",
    ),
    (
        "geometrie_ausser_bereich",
        "Profil-Datei hat eine ungültige Geometrie: straightenAngle: Wert 0.5 liegt außerhalb des Bereichs -0.18 bis 0.18.",
    ),
    (
        "hsl_falsch",
        "Profil-Datei hat ungültige Anpassungen: hsl.hue.rot: Feld ist unbekannt.",
    ),
    (
        "kurve_ein_punkt",
        "Profil-Datei hat ungültige Anpassungen: Tonkurve braucht 2 bis 8 Punkte, hat 1.",
    ),
];

/// Profil mit 1e21 (ausserhalb jedes Reglers): Rust liest den Wert exakt und
/// lehnt ihn dann ab.
const RIESIG: &str = "zahl_riesig";

fn assert_riesig(r: Result<ProfileFile, ProfileYamlError>, ctx: &str) {
    match r {
        Err(ProfileYamlError::InvalidAdjustments(ValidationError::OutOfRange {
            field,
            value,
            ..
        })) => {
            assert_eq!(field, "temperature", "{ctx}");
            assert_eq!(value.to_bits(), 1e21f64.to_bits(), "{ctx}: 1e21 exakt");
        }
        other => panic!("{ctx}: erwartet OutOfRange temperature, bekommen {other:?}"),
    }
}

// ----- Tests -----

#[test]
fn ts_yaml_lesen() {
    let f = fx();
    let cs = cases(&f, "serializeProfileYaml");
    assert!(cs.len() >= 10, "mindestens 10 Profile");
    for c in cs {
        let yaml = c.output.as_str().expect("YAML-Text");
        let r = parse_profile_yaml(yaml);
        if c.name == RIESIG {
            assert_riesig(r, &c.name);
            continue;
        }
        let got = r.unwrap_or_else(|e| panic!("{}: {e}\n{yaml}", c.name));
        assert_same(&got, &profile(&c.input["profile"]), &c.name);
    }
}

#[test]
fn fehler_wie_ts() {
    let f = fx();
    let strenger: HashMap<&str, &str> = STRENGER.iter().copied().collect();
    let cs = cases(&f, "parseProfileYaml");
    let mut fehler = 0;
    let mut gesehen_strenger = 0;
    for c in &cs {
        let r = parse_profile_yaml(text(c));
        if let Some(msg) = c.output.get("error") {
            fehler += 1;
            let e = r.expect_err(&c.name);
            assert_eq!(e.to_string(), msg.as_str().expect("Text"), "{}", c.name);
        } else if let Some(want) = strenger.get(c.name.as_str()) {
            gesehen_strenger += 1;
            let e = r.expect_err(&c.name);
            assert_eq!(e.to_string(), *want, "{}", c.name);
        } else {
            let got = r.unwrap_or_else(|e| panic!("{}: {e}", c.name));
            assert_same(&got, &profile(&c.output["ok"]), &c.name);
        }
    }
    assert!(fehler >= 7, "alle 7 TS-Fehlertexte abgedeckt");
    assert_eq!(
        gesehen_strenger,
        STRENGER.len(),
        "jeder STRENGER-Fall im Fixture"
    );
}

#[test]
fn alle_ts_fehlertexte_abgedeckt() {
    let f = fx();
    let mut texte: Vec<String> = cases(&f, "parseProfileYaml")
        .iter()
        .filter_map(|c| c.output.get("error").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    texte.sort();
    texte.dedup();
    assert_eq!(texte.len(), 7, "{texte:?}");
}

#[test]
fn rundreise() {
    let f = fx();
    for c in cases(&f, "serializeProfileYaml") {
        let p = profile(&c.input["profile"]);
        let yaml = serialize_profile_yaml(&p);
        let r = parse_profile_yaml(&yaml);
        if c.name == RIESIG {
            assert_riesig(r, &c.name);
            continue;
        }
        let back = r.unwrap_or_else(|e| panic!("{}: {e}\n{yaml}", c.name));
        assert_same(&back, &p, &c.name);
    }
}

#[test]
fn schreibt_ts_reihenfolge_und_ganzzahlen() {
    let f = fx();
    for c in cases(&f, "serializeProfileYaml") {
        let yaml = serialize_profile_yaml(&profile(&c.input["profile"]));
        let top: Vec<&str> = yaml
            .lines()
            .filter(|l| !l.starts_with(' ') && !l.starts_with('-') && l.contains(':'))
            .map(|l| l.split(':').next().unwrap_or_default())
            .collect();
        assert_eq!(
            top,
            ["lumenProfile", "name", "adjustments", "masks", "geometry"],
            "{}:\n{yaml}",
            c.name
        );
        assert!(yaml.starts_with("lumenProfile: 1\n"), "{}:\n{yaml}", c.name);
        let pv = yaml
            .lines()
            .find(|l| l.trim_start().starts_with("processVersion:"))
            .expect("processVersion-Zeile");
        assert!(
            [
                "processVersion: 1",
                "processVersion: 2",
                "processVersion: null"
            ]
            .contains(&pv.trim()),
            "{}: {pv}",
            c.name
        );
        assert!(yaml.ends_with('\n'), "{}", c.name);
    }
}

#[test]
fn fremde_werte_geben_fehler_statt_panik() {
    let head = "lumenProfile: 1\nname: x\n";
    let mut faelle: Vec<String> = vec![
        format!("{head}adjustments: {{exposure: \"0.5\"}}\n"),
        format!("{head}adjustments: {{processVersion: 1.0}}\n"),
        format!("{head}adjustments: {{foo: 1}}\n"),
        format!("{head}adjustments: []\n"),
        format!("{head}adjustments: {{exposure: .nan}}\n"),
        format!("{head}adjustments: {{exposure: 1e400}}\n"),
        format!("{head}adjustments: {{processVersion: 99999999999999999999999}}\n"),
        format!("{head}adjustments: {{hsl: {{hue: {{red: [1]}}}}}}\n"),
        format!(
            "{head}adjustments: {{toneCurve: {{points: [{{x: .inf, y: 0}}, {{x: 1, y: 1}}]}}}}\n"
        ),
        format!("{head}adjustments: {{}}\nmasks: [{{type: [linear]}}]\n"),
        format!("{head}adjustments: {{}}\nmasks: [{{mask: {{}}}}]\n"),
        format!("{head}adjustments: {{}}\ngeometry: {{crop: {{x0: 0}}}}\n"),
        format!(
            "{head}adjustments: {{}}\ngeometry: {{lensProfileId: {}}}\n",
            "x".repeat(81)
        ),
        format!("{head}adjustments: {{}}\ngeometry: [1, 2]\n"),
        format!("{head}? [a, b]\n: 1\nadjustments: {{}}\n"),
        format!("{head}adjustments: {}\n", "[".repeat(100_000)),
        format!("{head}adjustments: {}\n", "{a: ".repeat(10_000)),
        "\u{0}\u{1}\u{2}".to_owned(),
        "lumenProfile: 1\nname: x\nadjustments: !!binary AAAA\n".to_owned(),
        "&a [*a]".to_owned(),
    ];
    // 10 MB Unsinn: Zufallsbytes als Text (Zeichen 0x20..0x7e plus Zeilen).
    let mut s = String::with_capacity(10 << 20);
    let mut x: u32 = 0x1234_5678;
    while s.len() < 10 << 20 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let c = (x % 96) as u8;
        s.push(if c == 95 { '\n' } else { char::from(0x20 + c) });
    }
    faelle.push(s);
    for (i, t) in faelle.iter().enumerate() {
        let r = parse_profile_yaml(t);
        let e = r.expect_err(&format!("Fall {i}"));
        assert!(!e.to_string().is_empty(), "Fall {i}");
    }
}

#[test]
fn rust_ausgabe_aktuell() {
    let f = fx();
    let profiles: Vec<Value> = cases(&f, "serializeProfileYaml")
        .iter()
        .map(|c| json!({ "name": c.name, "yaml": serialize_profile_yaml(&profile(&c.input["profile"])) }))
        .collect();
    let doc = json!({
        "generator": "desktop/crates/lumen-core/tests/profile_yaml.rs",
        "profiles": profiles,
    });
    let text = format!("{}\n", serde_json::to_string_pretty(&doc).expect("JSON"));
    let path = common::fixture_path("profile_yaml.rust-out.json")
        .display()
        .to_string();
    if std::env::var("LUMEN_BLESS").as_deref() == Ok("1") {
        std::fs::write(&path, &text).expect("schreiben");
        return;
    }
    let current = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path} fehlt ({e}): LUMEN_BLESS=1 cargo test"));
    assert_eq!(current, text, "{path} veraltet: LUMEN_BLESS=1 cargo test");
}

#[test]
fn konstanten_wie_ts() {
    assert_eq!(PROFILE_VERSION, 1);
}

#[test]
fn fehlertexte_deutsch() {
    let e = ValidationError::NotFinite {
        field: "exposure".to_owned(),
    };
    let fall = [
        (ProfileYamlError::InvalidYaml, "Ungültige YAML-Datei."),
        (
            ProfileYamlError::NotAnObject,
            "Profil-Datei ist leer oder kein Objekt.",
        ),
        (
            ProfileYamlError::UnsupportedVersion,
            "Nicht unterstützte Profil-Version (erwartet 1).",
        ),
        (
            ProfileYamlError::InvalidName,
            "Profil-Datei hat keinen gültigen Namen.",
        ),
        (
            ProfileYamlError::MissingAdjustments,
            "Profil-Datei hat keine Anpassungen.",
        ),
        (
            ProfileYamlError::InvalidProcessVersion,
            "Profil-Datei hat eine ungültige Prozessversion (1 oder 2 erwartet).",
        ),
        (
            ProfileYamlError::MasksNotAList,
            "Profil-Datei hat ungültige Masken (Liste erwartet).",
        ),
        (
            ProfileYamlError::InvalidAdjustments(e.clone()),
            "Profil-Datei hat ungültige Anpassungen: exposure: Wert ist keine endliche Zahl.",
        ),
        (
            ProfileYamlError::InvalidMasks(ValidationError::TooManyMasks {
                kind: Some(MaskKind::Radial),
                got: 5,
                max: 4,
            }),
            "Profil-Datei hat ungültige Masken: Zu viele Masken (radial): 5, erlaubt sind höchstens 4.",
        ),
        (
            ProfileYamlError::InvalidGeometry(ValidationError::Format {
                field: "crop.x1".to_owned(),
                message: "Pflichtfeld fehlt.".to_owned(),
            }),
            "Profil-Datei hat eine ungültige Geometrie: crop.x1: Pflichtfeld fehlt.",
        ),
    ];
    for (err, want) in fall {
        assert_eq!(err.to_string(), want);
    }
}

#[test]
fn name_wird_nicht_getrimmt_und_js_leerraum() {
    // JS trim(): U+FEFF ist Leerraum, U+0085 nicht (Rust trim() sieht es umgekehrt).
    let head = "lumenProfile: 1\nadjustments: {}\nname: ";
    assert_eq!(
        parse_profile_yaml(&format!("{head}\"\\ufeff\"\n")),
        Err(ProfileYamlError::InvalidName)
    );
    let p = parse_profile_yaml(&format!("{head}\"\\x85\"\n")).expect("NEL ist ein Name");
    assert_eq!(p.name, "\u{85}");
    let p = parse_profile_yaml(&format!("{head}\" a \"\n")).expect("Name");
    assert_eq!(p.name, " a ");
}

/// Review r1 CORE-3: Steuerzeichen und Riesen-Namen werden abgelehnt.
#[test]
fn name_mit_steuerzeichen_oder_zu_lang_wird_abgelehnt() {
    use lumen_core::profile_yaml::MAX_NAME_CHARS;
    let doc = |name: &str| format!("lumenProfile: 1\nname: {name}\nadjustments: {{}}\n");
    for bad in ["\"a\\u0007b\"", "\"a\\nb\"", "\"a\\tb\"", "\"a\\x7fb\""] {
        assert_eq!(
            parse_profile_yaml(&doc(bad)),
            Err(ProfileYamlError::InvalidName),
            "{bad}"
        );
    }
    let lang = "x".repeat(MAX_NAME_CHARS);
    assert!(parse_profile_yaml(&doc(&lang)).is_ok());
    let zu_lang = "ä".repeat(MAX_NAME_CHARS + 1);
    assert_eq!(
        parse_profile_yaml(&doc(&zu_lang)),
        Err(ProfileYamlError::InvalidName)
    );
}

/// Review r1 CORE-4: klassische Alias-Bombe (nicht rekursiv, exponentiell)
/// bricht schnell ab.
#[test]
fn alias_bombe_bricht_schnell_ab() {
    let mut t = String::from("lumenProfile: 1\nname: x\n");
    t.push_str("a0: &a0 [x,x,x,x,x,x,x,x,x,x]\n");
    for i in 1..9 {
        let refs = vec![format!("*a{}", i - 1); 10].join(",");
        t.push_str(&format!("a{i}: &a{i} [{refs}]\n"));
    }
    t.push_str("adjustments: {}\n");
    let start = std::time::Instant::now();
    assert_eq!(parse_profile_yaml(&t), Err(ProfileYamlError::InvalidYaml));
    assert!(
        start.elapsed() < std::time::Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
}

/// Review r1 CORE-4: Tiefe 16 erlaubt, 17 abgelehnt (`MAX_DEPTH`), unter
/// einem unbekannten Wurzelschluessel.
#[test]
fn tiefe_17_abgelehnt_16_erlaubt() {
    let doc = |tiefe: usize| {
        // Wurzel-Map = Ebene 1; `extra` oeffnet tiefe - 1 weitere Maps.
        let mut v = String::from("1");
        for _ in 1..tiefe {
            v = format!("{{a: {v}}}");
        }
        format!("lumenProfile: 1\nname: x\nadjustments: {{}}\nextra: {v}\n")
    };
    let tief = |n: usize| parse_profile_yaml(&doc(n));
    assert_ne!(tief(16), Err(ProfileYamlError::InvalidYaml), "16 Ebenen");
    assert_eq!(tief(17), Err(ProfileYamlError::InvalidYaml), "17 Ebenen");
}

/// Review r1 CORE-5 (Verdacht): `-0` ueber einen Alias bleibt -0 wie in yaml@2.
#[test]
fn minus_null_ueber_alias() {
    let t = "lumenProfile: 1\nname: x\nadjustments: {exposure: &z -0, contrast: *z}\n";
    let p = parse_profile_yaml(t).expect("gueltig");
    assert_eq!(p.adjustments.exposure.to_bits(), (-0.0_f64).to_bits());
    assert_eq!(p.adjustments.contrast.to_bits(), (-0.0_f64).to_bits());
}

/// Review r2 CORE-4: Bidi-Steuer-, Nullbreiten- und Private-Use-Zeichen im
/// Namen werden abgelehnt (Abweichung von TS); Emoji mit ZWJ und
/// Variantenwahl bleiben erlaubt.
#[test]
fn name_mit_unsichtbaren_zeichen_abgelehnt() {
    // YAML-Escapes statt roher Zeichen: geprueft wird der Name, nicht der
    // YAML-Leser.
    let doc = |name: &str| {
        let esc: String = name
            .chars()
            .map(|c| {
                if c.is_ascii() {
                    c.to_string()
                } else {
                    format!("\\U{:08X}", c as u32)
                }
            })
            .collect();
        format!("lumenProfile: 1\nname: \"{esc}\"\nadjustments: {{}}\n")
    };
    for bad in [
        "A\u{202E}b",
        "\u{200B}",
        "a\u{FEFF}",
        "x\u{2066}y\u{2069}",
        "\u{200F}abc",
        "a\u{E000}",
        "\u{200D}",
        "\u{200C}\u{FE0F}",
    ] {
        assert_eq!(
            parse_profile_yaml(&doc(bad)),
            Err(ProfileYamlError::InvalidName),
            "{:?}",
            bad.chars()
                .map(|c| format!("U+{:04X}", c as u32))
                .collect::<Vec<_>>()
        );
    }
    for gut in [
        "Familie \u{1F468}\u{200D}\u{1F469}",
        "Herz \u{2764}\u{FE0F}",
        "Sonne",
    ] {
        assert!(parse_profile_yaml(&doc(gut)).is_ok(), "{gut}");
    }
}

/// Review r2 CORE-5: die Namensgrenze zaehlt Zeichen, nicht Bytes.
#[test]
fn namensgrenze_zaehlt_zeichen() {
    use lumen_core::profile_yaml::MAX_NAME_CHARS;
    let doc = |name: &str| format!("lumenProfile: 1\nname: {name}\nadjustments: {{}}\n");
    // 1024 Umlaute = 2048 Bytes: erlaubt.
    assert!(parse_profile_yaml(&doc(&"ä".repeat(MAX_NAME_CHARS))).is_ok());
    // 1025 ASCII-Zeichen: abgelehnt.
    assert_eq!(
        parse_profile_yaml(&doc(&"x".repeat(MAX_NAME_CHARS + 1))),
        Err(ProfileYamlError::InvalidName)
    );
}

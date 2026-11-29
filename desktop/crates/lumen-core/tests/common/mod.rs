//! Gemeinsamer Test-Harness fuer die Referenzvektoren aus `frontend/scripts/vectors`.
//! Jede Integrationstest-Datei bindet ihn mit `mod common;` ein; nicht jede nutzt alles.
#![allow(dead_code)]

use std::path::PathBuf;

use serde::Deserialize;
use serde_json::Value;

/// Repo-Wurzel zur Laufzeit: `LUMEN_REPO_ROOT` gewinnt (Testbinary auf einem
/// anderen Rechner, z. B. Windows-VM), sonst der Compile-Zeit-Pfad. Gleiche
/// Regel wie `lumen_raw::testutil::repo_path` und die lumen-gpu-Goldens.
pub fn repo_root() -> PathBuf {
    match std::env::var_os("LUMEN_REPO_ROOT") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
    }
}

/// Datei unter `desktop/crates/lumen-core/tests/fixtures/` (Laufzeit-Pfad).
/// `include_str!`-Fixtures (Makro `fixture!`) sind ins Binary eingebettet und
/// brauchen das nicht.
pub fn fixture_path(name: &str) -> PathBuf {
    repo_root()
        .join("desktop/crates/lumen-core/tests/fixtures")
        .join(name)
}

#[derive(Debug, Deserialize)]
pub struct Fixture {
    pub generator: String,
    pub module: String,
    pub cases: Vec<Case>,
}

#[derive(Debug, Deserialize)]
pub struct Case {
    pub r#fn: String,
    pub name: String,
    pub input: Value,
    pub output: Value,
}

/// Laedt `tests/fixtures/<module>.json` zur Compile-Zeit (Cargo verfolgt die Datei).
#[macro_export]
macro_rules! fixture {
    ($module:literal) => {
        $crate::common::parse(
            $module,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/",
                $module,
                ".json"
            )),
        )
    };
}

/// Laedt `tests/fixtures/<module>.json` zur Laufzeit.
pub fn load(module: &str) -> Fixture {
    let path = fixture_path(&format!("{module}.json"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("Fixture {} nicht lesbar: {e}", path.display()));
    parse(module, &text)
}

pub fn parse(module: &str, json: &str) -> Fixture {
    let f: Fixture = serde_json::from_str(json)
        .unwrap_or_else(|e| panic!("Fixture {module} ist kein gueltiges JSON: {e}"));
    assert_eq!(f.generator, "frontend/scripts/vectors", "Fixture {module}");
    assert_eq!(f.module, module, "Fixture {module}: falsches Modul");
    f
}

/// Alle Faelle einer TS-Funktion; leer ist ein Fehler (kein hohler Test).
pub fn cases<'a>(f: &'a Fixture, fn_name: &str) -> Vec<&'a Case> {
    let found: Vec<&Case> = f.cases.iter().filter(|c| c.r#fn == fn_name).collect();
    assert!(
        !found.is_empty(),
        "Fixture {}: keine Faelle fuer {fn_name}",
        f.module
    );
    found
}

/// Zahl im Fixture-Format: JSON-Zahl oder "NaN"/"Infinity"/"-Infinity"/"-0".
pub fn num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n
            .as_f64()
            .unwrap_or_else(|| panic!("Zahl {n} nicht als f64 darstellbar")),
        Value::String(s) => match s.as_str() {
            "NaN" => f64::NAN,
            "Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            "-0" => -0.0,
            other => panic!("kein Zahlen-String: {other:?}"),
        },
        other => panic!("keine Zahl: {other}"),
    }
}

/// Vergleich mit Toleranz `eps * max(1, |expected|)` (absolut bei kleinen,
/// relativ bei grossen Werten). NaN == NaN, Unendlich nur gleich sich selbst.
/// Ist `expected` -0, muss auch `actual` -0 sein.
pub fn assert_close(actual: f64, expected: f64, eps: f64, ctx: &str) {
    if expected.is_nan() {
        assert!(actual.is_nan(), "{ctx}: erwartet NaN, bekommen {actual:?}");
        return;
    }
    if expected.is_infinite() {
        assert_eq!(actual, expected, "{ctx}");
        return;
    }
    if expected == 0.0 && expected.is_sign_negative() {
        assert!(
            actual == 0.0 && actual.is_sign_negative(),
            "{ctx}: erwartet -0, bekommen {actual:?}"
        );
        return;
    }
    let tol = eps * expected.abs().max(1.0);
    assert!(
        (actual - expected).abs() <= tol,
        "{ctx}: erwartet {expected:?}, bekommen {actual:?} (Toleranz {tol:e})"
    );
}

/// Semantischer JSON-Vergleich: Zahlen ueber f64 (TS schreibt 0, serde 0.0),
/// Objekte ohne Ruecksicht auf die Schluesselreihenfolge.
pub fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

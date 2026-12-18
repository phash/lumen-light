//! JS-Zahlensemantik gegen die Referenzvektoren aus `frontend/scripts/vectors/js.ts`.
mod common;

use common::{Fixture, assert_close, cases, num};
use lumen_core::js;

fn fx() -> Fixture {
    fixture!("js")
}

/// Exakter Vergleich inklusive Vorzeichen der Null.
fn assert_exact(actual: f64, expected: f64, ctx: &str) {
    assert_close(actual, expected, 0.0, ctx);
    if !expected.is_nan() {
        assert_eq!(
            actual.is_sign_negative(),
            expected.is_sign_negative(),
            "{ctx}: Vorzeichen, bekommen {actual:?}"
        );
    }
}

#[test]
fn max_min_wie_js() {
    let f = fx();
    for (name, op) in [
        ("Math.max", js::max as fn(f64, f64) -> f64),
        ("Math.min", js::min),
    ] {
        for c in cases(&f, name) {
            let (a, b) = (num(&c.input["a"]), num(&c.input["b"]));
            assert_exact(op(a, b), num(&c.output), &c.name);
        }
    }
}

#[test]
fn round_wie_js() {
    let f = fx();
    for c in cases(&f, "Math.round") {
        assert_exact(js::round(num(&c.input["x"])), num(&c.output), &c.name);
    }
}

#[test]
fn to_fixed_wie_js() {
    let f = fx();
    for c in cases(&f, "toFixed") {
        let x = num(&c.input["x"]);
        let digits = c.input["digits"].as_u64().expect("digits") as u32;
        assert_eq!(
            js::to_fixed(x, digits),
            c.output.as_str().unwrap(),
            "{}",
            c.name
        );
    }
}

#[test]
fn zahl_als_text_wie_js() {
    let f = fx();
    for c in cases(&f, "String") {
        let x = num(&c.input["x"]);
        assert_eq!(js::fmt_number(x), c.output.as_str().unwrap(), "{}", c.name);
    }
}

#[test]
fn trim_wie_js() {
    // `String.prototype.trim`: U+FEFF ist Leerraum, U+0085 nicht.
    assert_eq!(js::trim("\u{feff} a \u{3000}\u{2028}"), "a");
    assert_eq!(js::trim("\u{85}a"), "\u{85}a");
    assert_eq!(js::trim("\u{feff}"), "");
    assert!(js::is_space('\u{feff}') && !js::is_space('\u{85}'));
    for c in [
        '\t', '\n', '\u{b}', '\u{c}', '\r', ' ', '\u{a0}', '\u{1680}', '\u{200a}',
    ] {
        assert!(js::is_space(c), "{c:?}");
    }
    assert!(!js::is_space('\u{200b}') && !js::is_space('\u{180e}'));
}

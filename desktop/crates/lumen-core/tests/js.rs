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

//! Konstantenabgleich lumen-core <-> `lumen-gpu/src/shaders/develop.wgsl`.
//!
//! Jede Shader-Konstante aus lumen-core muss im WGSL als Literal mit genau
//! demselben Wert stehen. Was der Shader erst mit N2 bekommt, steht in der
//! Tabelle als `Pending`: der Test prueft dann, dass der Name im WGSL-Code
//! wirklich fehlt. Bringt N2 die Konstante, schlaegt der Test fehl und die
//! Tabelle muss auf `Const` umgestellt werden.

use lumen_core::adjustments::{
    HSL_HUE_GAIN, HSL_LUM_GAIN, HSL_SIGMA, HslChannel, LOCAL_CONTRAST_GAIN,
};
use lumen_core::mask::{MAX_LINEAR_MASKS, MAX_RADIAL_MASKS};
use lumen_core::tonemap::{TEMP_GAIN, TINT_GAIN, TONEMAP_SHADER_CONSTANTS};

const WGSL: &str = include_str!("../../lumen-gpu/src/shaders/develop.wgsl");

/// Wo der Wert im WGSL steht.
enum Wgsl {
    /// `const NAME: <typ> = <literal>;`
    Const(&'static str),
    /// Ausdruck `<praefix><literal>;` (der Shader nutzt dort ein nacktes Literal).
    Expr(&'static str),
    /// Noch nicht im WGSL (N2); der Name darf im Code nicht vorkommen.
    Pending(&'static str),
}

/// WGSL ohne `//`-Kommentare.
fn code() -> String {
    WGSL.lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_literal(lit: &str, ctx: &str) -> f64 {
    let t = lit.trim().trim_end_matches(['u', 'i', 'f']);
    t.parse::<f64>()
        .unwrap_or_else(|e| panic!("{ctx}: Literal {lit:?} nicht lesbar: {e}"))
}

/// Wert der Konstante `name` (genau eine Deklaration).
fn wgsl_const(code: &str, name: &str) -> Option<f64> {
    let prefix = format!("const {name}:");
    let hits: Vec<&str> = code
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(&prefix))
        .collect();
    assert!(hits.len() <= 1, "{name} mehrfach deklariert");
    let line = hits.first()?;
    let rhs = line
        .split_once('=')
        .unwrap_or_else(|| panic!("{name}: kein '=' in {line:?}"))
        .1;
    let lit = rhs
        .strip_suffix(';')
        .unwrap_or_else(|| panic!("{name}: kein ';' am Ende von {line:?}"));
    Some(parse_literal(lit, name))
}

fn wgsl_expr(code: &str, prefix: &str) -> Option<f64> {
    let mut it = code.match_indices(prefix);
    let (pos, _) = it.next()?;
    assert!(it.next().is_none(), "{prefix:?} mehrfach im WGSL");
    let rest = &code[pos + prefix.len()..];
    let lit = rest
        .split_once(';')
        .unwrap_or_else(|| panic!("{prefix:?}: kein ';'"))
        .0;
    Some(parse_literal(lit, prefix))
}

/// Ganzes Wort `name` im Code (nicht als Teil eines laengeren Bezeichners).
fn contains_word(code: &str, name: &str) -> bool {
    code.match_indices(name).any(|(i, _)| {
        let before = code[..i].chars().next_back();
        let after = code[i + name.len()..].chars().next();
        let ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        !ident(before) && !ident(after)
    })
}

fn table() -> Vec<(&'static str, f64, Wgsl)> {
    let mut t: Vec<(&'static str, f64, Wgsl)> = TONEMAP_SHADER_CONSTANTS
        .iter()
        .map(|&(name, v)| (name, v, Wgsl::Const(name)))
        .collect();
    t.extend([
        (
            "TEMP_GAIN",
            TEMP_GAIN,
            Wgsl::Expr("let temp_k = eff_temperature * "),
        ),
        ("TINT_GAIN", TINT_GAIN, Wgsl::Expr("let tint_k = u.tint * ")),
        (
            "HSL_CHANNELS",
            HslChannel::ALL.len() as f64,
            Wgsl::Pending("HSL_CHANNELS"),
        ),
        ("HSL_SIGMA", HSL_SIGMA, Wgsl::Pending("HSL_SIGMA")),
        ("HSL_HUE_GAIN", HSL_HUE_GAIN, Wgsl::Pending("HSL_HUE_GAIN")),
        ("HSL_LUM_GAIN", HSL_LUM_GAIN, Wgsl::Pending("HSL_LUM_GAIN")),
        (
            "LOCAL_CONTRAST_GAIN",
            LOCAL_CONTRAST_GAIN,
            Wgsl::Pending("LOCAL_CONTRAST_GAIN"),
        ),
        (
            "MAX_LINEAR_MASKS",
            MAX_LINEAR_MASKS as f64,
            Wgsl::Pending("MAX_LINEAR_MASKS"),
        ),
        (
            "MAX_RADIAL_MASKS",
            MAX_RADIAL_MASKS as f64,
            Wgsl::Pending("MAX_RADIAL_MASKS"),
        ),
    ]);
    t
}

#[test]
fn konstanten_wie_wgsl() {
    let code = code();
    let mut checked = 0;
    for (core, value, place) in table() {
        match place {
            Wgsl::Const(name) => {
                let w = wgsl_const(&code, name)
                    .unwrap_or_else(|| panic!("{core}: const {name} fehlt im WGSL"));
                assert_eq!(
                    w.to_bits(),
                    value.to_bits(),
                    "{core}: WGSL {w} != core {value}"
                );
                checked += 1;
            }
            Wgsl::Expr(prefix) => {
                let w = wgsl_expr(&code, prefix)
                    .unwrap_or_else(|| panic!("{core}: Ausdruck {prefix:?} fehlt im WGSL"));
                assert_eq!(
                    w.to_bits(),
                    value.to_bits(),
                    "{core}: WGSL {w} != core {value}"
                );
                checked += 1;
            }
            Wgsl::Pending(name) => assert!(
                !contains_word(&code, name),
                "{core}: {name} steht jetzt im WGSL — Tabelle in tests/wgsl_sync.rs auf \
                 Wgsl::Const umstellen"
            ),
        }
    }
    assert_eq!(checked, TONEMAP_SHADER_CONSTANTS.len() + 2);
}

#[test]
fn keine_fremden_tm_konstanten_im_wgsl() {
    // Jede TM_-Konstante im WGSL muss in TONEMAP_SHADER_CONSTANTS stehen.
    let code = code();
    let wgsl: Vec<&str> = code
        .lines()
        .map(str::trim)
        .filter_map(|l| l.strip_prefix("const TM_"))
        .map(|rest| rest.split(':').next().unwrap_or(""))
        .collect();
    assert_eq!(wgsl.len(), 17, "Anzahl TM_-Konstanten im WGSL");
    for suffix in wgsl {
        let name = format!("TM_{suffix}");
        assert!(
            TONEMAP_SHADER_CONSTANTS.iter().any(|(n, _)| *n == name),
            "{name} steht im WGSL, aber nicht in lumen-core"
        );
    }
}

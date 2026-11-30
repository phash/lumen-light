//! Test-IDs (Spec „Barrierefreiheit“): Web-`data-testid`-Namen, eindeutig,
//! als AccessKit `author_id` im kittest-Baum auffindbar.

mod common;

use std::collections::HashSet;

use egui_kittest::kittest::NodeT;
use lumen::ui::{a11y, ids};
use lumen_core::adjustments::{AdjustmentKey, HslAxisKind, HslChannel};

/// Alle IDs: statische plus die erzeugten fuer Regler, HSL und Kurvenpunkte.
fn alle_ids() -> Vec<String> {
    let mut v: Vec<String> = ids::all_static().iter().map(|s| s.to_string()).collect();
    for k in AdjustmentKey::ALL {
        v.push(ids::slider(k));
        v.push(ids::slider_value(k));
        v.push(ids::slider_thumb(k));
    }
    for a in HslAxisKind::ALL {
        v.push(ids::hsl_axis(a));
        for c in HslChannel::ALL {
            v.push(ids::hsl_row(a, c));
            v.push(ids::hsl_slider(a, c));
        }
    }
    for i in 0..16 {
        v.push(ids::tone_curve_point(i));
    }
    v
}

#[test]
fn ids_eindeutig() {
    let v = alle_ids();
    let mut gesehen = HashSet::new();
    let doppelt: Vec<&String> = v.iter().filter(|s| !gesehen.insert(s.as_str())).collect();
    assert!(doppelt.is_empty(), "doppelte IDs: {doppelt:?}");
    for s in &v {
        assert!(
            !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
            "ID nicht im Web-Stil: {s:?}"
        );
    }
}

#[test]
fn ids_wie_im_web() {
    assert_eq!(ids::slider(AdjustmentKey::Exposure), "slider-exposure");
    assert_eq!(
        ids::slider_value(AdjustmentKey::NoiseReduction),
        "slider-noiseReduction-value"
    );
    assert_eq!(ids::slider_thumb(AdjustmentKey::Tint), "slider-tint-thumb");
    assert_eq!(ids::hsl_axis(HslAxisKind::Luminance), "hsl-axis-luminance");
    assert_eq!(
        ids::hsl_row(HslAxisKind::Hue, HslChannel::Aqua),
        "hsl-row-hue-aqua"
    );
    assert_eq!(
        ids::hsl_slider(HslAxisKind::Saturation, HslChannel::Red),
        "hsl-slider-saturation-red"
    );
    assert_eq!(ids::tone_curve_point(3), "tone-curve-point-3");
    assert_eq!(ids::SECTION_LIGHT_TOGGLE, "editor-section-licht-toggle");
    assert_eq!(
        ids::SECTION_CURVE_TOGGLE,
        "editor-section-tone-curve-toggle"
    );
    assert_eq!(ids::EDITOR_CANVAS, "editor-canvas");
    assert_eq!(ids::COMPARE_BAR, "compare-bar");
    assert_eq!(ids::AUTOSAVE_STATUS, "autosave-status");
    assert_eq!(ids::MENU_HELP, "editor-menu-hilfe");
}

#[test]
fn test_id_im_baum() {
    let mut harness = common::harness_ui(|ui| {
        let r = ui.button("Knopf");
        a11y::set_test_id(ui.ctx(), r.id, ids::EDITOR_HELP);
    });
    harness.run();
    let knoten = common::by_test_id(&harness, ids::EDITOR_HELP);
    assert_eq!(knoten.accesskit_node().label().as_deref(), Some("Knopf"));
    assert!(common::query_by_test_id(&harness, ids::EDITOR_UNDO).is_none());
}

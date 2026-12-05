//! Test-IDs (Spec „Barrierefreiheit“): Web-`data-testid`-Namen, eindeutig,
//! als AccessKit `author_id` im kittest-Baum auffindbar.

mod common;

use std::collections::HashSet;

use egui_kittest::kittest::NodeT;
use lumen::ui::{a11y, ids};
use lumen_core::adjustments::{AdjustmentKey, HslAxisKind, HslChannel};
use lumen_core::mask::{LocalAdjKey, MaskKind};
use lumen_core::transform::CropHandle;

/// Alle IDs: statische plus die erzeugten fuer Regler, HSL und Kurvenpunkte.
fn alle_ids() -> Vec<String> {
    let mut v: Vec<String> = ids::all_static().iter().map(|s| s.to_string()).collect();
    for k in AdjustmentKey::EVERY {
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
    v.extend(ids::pending_ui().iter().map(|s| s.to_string()));
    for h in CropHandle::ALL {
        v.push(ids::crop_handle(h));
    }
    for i in 0..8 {
        v.push(ids::mask_list_item(i));
        v.push(ids::mask_list_delete(i));
    }
    for kind in MaskKind::ALL {
        for k in LocalAdjKey::ALL {
            v.push(ids::local_slider(kind, Some(k)));
        }
        v.push(ids::local_slider(kind, None));
    }
    v
}

/// Spec „Barrierefreiheit und Test-IDs“: alle N4-Namen exakt wie im Web.
#[test]
fn n4_ids_wie_in_der_spec() {
    let statisch = [
        (ids::EDITOR_CROP_TOGGLE, "editor-crop-toggle"),
        (ids::EDITOR_LINEAR_MASK_TOGGLE, "editor-linear-mask-toggle"),
        (ids::EDITOR_RADIAL_MASK_TOGGLE, "editor-radial-mask-toggle"),
        (ids::CROP_OVERLAY, "crop-overlay"),
        (ids::CROP_MOVE, "crop-move"),
        (ids::GEOMETRY_SECTION, "geometry-section"),
        (ids::GEOMETRY_SECTION_TOGGLE, "geometry-section-toggle"),
        (ids::ASPECT_SELECT, "aspect-select"),
        (ids::STRAIGHTEN_SLIDER, "straighten-slider"),
        (ids::AUTO_STRAIGHTEN, "auto-straighten"),
        (ids::EDITOR_RESET_GEOMETRY, "editor-reset-geometry"),
        (ids::LENS_SECTION, "lens-section"),
        (ids::LENS_SECTION_TOGGLE, "lens-section-toggle"),
        (ids::LENS_PROFILE_STATUS, "lens-profile-status"),
        (ids::LENS_DISTORTION_SLIDER, "lens-distortion-slider"),
        (ids::LENS_VIGNETTE_SLIDER, "lens-vignette-slider"),
        (ids::LENS_TCA_R_SLIDER, "lens-tca-r-slider"),
        (ids::LENS_TCA_B_SLIDER, "lens-tca-b-slider"),
        (ids::MASK_LIST, "mask-list"),
        (ids::LOCAL_MASK_SECTION, "local-mask-section"),
        (ids::RADIAL_MASK_SECTION, "radial-mask-section"),
        (ids::EDITOR_RESET_MASK, "editor-reset-mask"),
        (ids::EDITOR_RESET_RADIAL, "editor-reset-radial"),
        (ids::LINEAR_MASK_OVERLAY, "linear-mask-overlay"),
        (ids::LINEAR_MASK_HANDLE_P1, "linear-mask-handle-p1"),
        (ids::LINEAR_MASK_HANDLE_P2, "linear-mask-handle-p2"),
        (ids::RADIAL_MASK_OVERLAY, "radial-mask-overlay"),
        (ids::RADIAL_MASK_HANDLE_CENTER, "radial-mask-handle-center"),
        (ids::RADIAL_MASK_HANDLE_RX, "radial-mask-handle-rx"),
        (ids::RADIAL_MASK_HANDLE_RY, "radial-mask-handle-ry"),
        (ids::EDITOR_ANNOUNCE, "editor-announce"),
    ];
    for (id, web) in statisch {
        assert_eq!(id, web);
    }
    let griffe: Vec<String> = CropHandle::ALL.into_iter().map(ids::crop_handle).collect();
    assert_eq!(
        griffe,
        [
            "crop-handle-nw",
            "crop-handle-n",
            "crop-handle-ne",
            "crop-handle-e",
            "crop-handle-se",
            "crop-handle-s",
            "crop-handle-sw",
            "crop-handle-w"
        ]
    );
    assert_eq!(ids::mask_list_item(0), "mask-list-item-0");
    assert_eq!(ids::mask_list_delete(3), "mask-list-delete-3");
    assert_eq!(
        ids::local_slider(MaskKind::Linear, Some(LocalAdjKey::Exposure)),
        "local-exposure-slider"
    );
    assert_eq!(
        ids::local_slider(MaskKind::Linear, None),
        "local-feather-slider"
    );
    assert_eq!(
        ids::local_slider(MaskKind::Radial, Some(LocalAdjKey::Temperature)),
        "radial-temperature-slider"
    );
    assert_eq!(
        ids::local_slider(MaskKind::Radial, None),
        "radial-feather-slider"
    );
    // Sektionskoepfe im Web-Stil `{testId}-toggle` (eigener Zweig).
    use lumen::builtin_panels::panel_id;
    assert_eq!(
        ids::section_toggle(panel_id::GEOMETRY),
        Some("geometry-section-toggle")
    );
    assert_eq!(
        ids::section_toggle(panel_id::LENS),
        Some("lens-section-toggle")
    );
    use lumen_core::editor::keys::cmd;
    assert_eq!(
        ids::command_test_id(cmd::GEOMETRY_RESET),
        Some("editor-reset-geometry")
    );
    assert_eq!(
        ids::command_test_id(cmd::GEOMETRY_AUTO_STRAIGHTEN),
        Some("auto-straighten")
    );
    // Jede statische N4-ID ist entweder schon gezeichnet (`all_static`)
    // oder wartet auf ihre UI (`pending_ui`), nie beides.
    for (id, _) in statisch {
        let s = ids::all_static().contains(&id);
        let p = ids::pending_ui().contains(&id);
        assert!(s != p, "{id}: statisch {s}, wartend {p}");
    }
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
    assert_eq!(ids::SECTION_DETAIL_TOGGLE, "editor-section-detail-toggle");
    assert_eq!(
        ids::slider(AdjustmentKey::NoiseReductionDetail),
        "slider-noiseReductionDetail"
    );
    assert_eq!(
        ids::slider_value(AdjustmentKey::NoiseReductionColor),
        "slider-noiseReductionColor-value"
    );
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

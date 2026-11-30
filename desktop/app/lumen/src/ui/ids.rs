//! Stabile Test-IDs (Spec „Barrierefreiheit“, Manuel R6): exakt die Namen der
//! Web-`data-testid`, gesetzt als AccessKit `author_id` (`a11y::set_test_id`).
//! IDs ohne Web-Gegenstueck haben neue Namen im selben Stil.

use lumen_core::adjustments::{AdjustmentKey, HslAxisKind, HslChannel};

/// Legt die statischen IDs an und sammelt sie in `all_static()`.
macro_rules! test_ids {
    ($($(#[$m:meta])* $name:ident = $value:literal;)*) => {
        $($(#[$m])* pub const $name: &str = $value;)*

        /// Alle statischen IDs (ohne die erzeugten je Regler/Kanal/Punkt).
        pub fn all_static() -> &'static [&'static str] {
            &[$($name),*]
        }
    };
}

test_ids! {
    /// Viewport (`Canvas.tsx:444`).
    EDITOR_CANVAS = "editor-canvas";

    // Werkzeugleiste (`EditorToolbar.tsx:98-238`).
    EDITOR_BYPASS = "editor-bypass";
    EDITOR_AUTO_TONE = "editor-auto-tone";
    EDITOR_AUTO_WB = "editor-auto-wb";
    EDITOR_COMPARE_TOGGLE = "editor-compare-toggle";
    EDITOR_WB_PICKER = "editor-wb-picker";
    EDITOR_RESET_VIEW = "editor-reset-view";
    EDITOR_UNDO = "editor-undo";
    EDITOR_REDO = "editor-redo";
    EDITOR_HELP = "editor-help";

    // Sektionskoepfe (`EditorSidebar.tsx:227`, `:323`, `:336`).
    SECTION_LIGHT_TOGGLE = "editor-section-licht-toggle";
    SECTION_COLOR_TOGGLE = "editor-section-farbe-toggle";
    SECTION_HSL_TOGGLE = "editor-section-hsl-toggle";
    SECTION_CURVE_TOGGLE = "editor-section-tone-curve-toggle";

    // HSL (`HslPanel.tsx`).
    HSL_PANEL = "hsl-panel";
    HSL_RESET = "hsl-reset";

    // Tonkurve (`ToneCurvePanel.tsx`).
    TONE_CURVE_PANEL = "tone-curve-panel";
    /// Kurvenflaeche.
    TONE_CURVE_SVG = "tone-curve-svg";
    TONE_CURVE_ADD_POINT = "tone-curve-add-point";
    TONE_CURVE_RESET = "tone-curve-reset";

    // Seitenleiste.
    EDITOR_RESET_ALL = "editor-reset-all";
    PROCESS_VERSION_NOTICE = "process-version-notice";
    PROCESS_VERSION_UPGRADE = "process-version-upgrade";
    HISTOGRAM = "histogram";

    // Vergleich (`CompareSplitOverlay.tsx`).
    COMPARE_OVERLAY = "compare-overlay";
    COMPARE_BAR = "compare-bar";

    // Banner (`EditorBanners.tsx`) und Speicherstatus (`Editor.tsx:438`).
    EDITOR_ERROR = "editor-error";
    EDITOR_ERROR_DISMISS = "editor-error-dismiss";
    EDITOR_DECODING = "editor-decoding";
    EDITOR_CAMERA_INFO = "editor-camera-info";
    AUTOSAVE_STATUS = "autosave-status";

    // Ohne Web-Gegenstueck (Entscheidung des Builders).
    EDITOR_HE_NOTICE = "editor-he-notice";
    EDITOR_PENDING_STAGES = "editor-pending-stages";
    EDITOR_SIDECAR_NOTICE = "editor-sidecar-notice";
    /// Knopf „Trotzdem anwenden“ im Begleitdatei-Banner.
    SIDECAR_APPLY_ANYWAY = "editor-sidecar-apply-anyway";
    /// Knopf „Trotzdem behalten“.
    SIDECAR_KEEP_ANYWAY = "editor-sidecar-keep-anyway";
    /// Knopf „Verwerfen“.
    SIDECAR_DISCARD = "editor-sidecar-discard";
    /// Knopf „Fremde Version übernehmen“.
    SIDECAR_TAKE_FOREIGN = "editor-sidecar-take-foreign";
    EDITOR_RESTART_NOTICE = "editor-restart-notice";
    EDITOR_SOFTWARE_NOTICE = "editor-software-notice";
    /// Knopf „Datei öffnen …“ im Leerzustand.
    EDITOR_OPEN_FILE = "editor-open-file";
    EDITOR_FOLDER_POSITION = "editor-folder-position";
    /// Hervorhebung des Viewports beim Ziehen von Dateien (Spec „Öffnen“).
    EDITOR_DROP_ZONE = "editor-drop-zone";
    MENU_FILE = "editor-menu-datei";
    MENU_EDIT = "editor-menu-bearbeiten";
    MENU_VIEW = "editor-menu-ansicht";
    MENU_PLUGINS = "editor-menu-plugins";
    MENU_HELP = "editor-menu-hilfe";

    // Dialoge (`ShortcutCheatsheet.tsx:100`, `:109`; Schalter und „Über
    // Lumen“ ohne Web-Gegenstueck).
    /// Hilfe-Dialog „Tastenkürzel“.
    HELP_DIALOG = "shortcut-cheatsheet";
    /// Knopf „Schließen“ im Hilfe-Dialog.
    HELP_CLOSE = "shortcut-close";
    /// Schalter „Einzeltasten-Kürzel aktiv“.
    HELP_SINGLE_KEYS = "shortcut-single-keys";
    ABOUT_DIALOG = "about-dialog";
    /// Knopf „Schließen“ im Dialog „Über Lumen“.
    ABOUT_CLOSE = "about-close";
    /// Dialog „Bearbeitung von … konnte nicht gespeichert werden.“ beim Beenden.
    QUIT_DIALOG = "quit-dialog";
    /// Knopf „Trotzdem beenden“.
    QUIT_ANYWAY = "quit-anyway";
    /// Knopf „Abbrechen“.
    QUIT_CANCEL = "quit-cancel";
}

/// Regler (`Slider.tsx:125`): `slider-<key>` mit dem Wire-Namen.
pub fn slider(key: AdjustmentKey) -> String {
    format!("slider-{}", key.wire_name())
}

/// Wertanzeige des Reglers (`Slider.tsx:134`).
pub fn slider_value(key: AdjustmentKey) -> String {
    format!("slider-{}-value", key.wire_name())
}

/// Griff des Reglers (`Slider.tsx:169`).
pub fn slider_thumb(key: AdjustmentKey) -> String {
    format!("slider-{}-thumb", key.wire_name())
}

/// Achs-Umschalter (`HslPanel.tsx:78`).
pub fn hsl_axis(axis: HslAxisKind) -> String {
    format!("hsl-axis-{}", axis.wire_name())
}

/// Zeile eines Kanals (`HslPanel.tsx:103`).
pub fn hsl_row(axis: HslAxisKind, channel: HslChannel) -> String {
    format!("hsl-row-{}-{}", axis.wire_name(), channel.wire_name())
}

/// Regler eines Kanals (`HslPanel.tsx:119`).
pub fn hsl_slider(axis: HslAxisKind, channel: HslChannel) -> String {
    format!("hsl-slider-{}-{}", axis.wire_name(), channel.wire_name())
}

/// Kurvenpunkt mit Index (`ToneCurvePanel.tsx:291`).
pub fn tone_curve_point(index: usize) -> String {
    format!("tone-curve-point-{index}")
}

/// Test-IDs eines Reglers aus seiner Param-ID: Regler (`slider-<key>` bzw.
/// `hsl-slider-<achse>-<kanal>`), Wertanzeige, Griff, HSL-Zeile. Plugin-
/// Params haben keine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParamIds {
    pub slider: Option<String>,
    pub value: Option<String>,
    pub thumb: Option<String>,
    pub row: Option<String>,
}

pub fn param_ids(param: &str) -> ParamIds {
    if let Some(k) = AdjustmentKey::from_wire(param) {
        return ParamIds {
            slider: Some(slider(k)),
            value: Some(slider_value(k)),
            thumb: Some(slider_thumb(k)),
            row: None,
        };
    }
    if let Some((a, c)) = crate::builtin_panels::parse_hsl_param(param) {
        return ParamIds {
            slider: Some(hsl_slider(a, c)),
            row: Some(hsl_row(a, c)),
            ..Default::default()
        };
    }
    ParamIds::default()
}

/// Knopf eines eingebauten Befehls in der Seitenleiste.
pub fn command_test_id(command: &str) -> Option<&'static str> {
    use crate::builtin_panels::panel_cmd;
    use lumen_core::editor::keys::cmd;
    match command {
        cmd::EDIT_UPGRADE_PROCESS_VERSION => Some(PROCESS_VERSION_UPGRADE),
        cmd::EDIT_RESET_ALL => Some(EDITOR_RESET_ALL),
        panel_cmd::RESET_HSL => Some(HSL_RESET),
        _ => None,
    }
}

/// Hinweistext eines eingebauten Panels (Licht: PV1-Hinweis).
pub fn label_test_id(panel_id: &str) -> Option<&'static str> {
    (panel_id == crate::builtin_panels::panel_id::LIGHT).then_some(PROCESS_VERSION_NOTICE)
}

/// Kopfzeile einer eingebauten Sektion (`EditorSidebar.tsx:227`, `:323`, `:336`).
pub fn section_toggle(panel_id: &str) -> Option<&'static str> {
    use crate::builtin_panels::panel_id as p;
    match panel_id {
        p::LIGHT => Some(SECTION_LIGHT_TOGGLE),
        p::COLOR => Some(SECTION_COLOR_TOGGLE),
        p::HSL => Some(SECTION_HSL_TOGGLE),
        p::CURVE => Some(SECTION_CURVE_TOGGLE),
        _ => None,
    }
}

/// Inhalt einer eingebauten Sektion (`hsl-panel`, `tone-curve-panel`).
pub fn panel_container(panel_id: &str) -> Option<&'static str> {
    use crate::builtin_panels::panel_id as p;
    match panel_id {
        p::HSL => Some(HSL_PANEL),
        p::CURVE => Some(TONE_CURVE_PANEL),
        _ => None,
    }
}

//! Tastatur-Nudging fuer Overlay-Griffe (Zuschnitt, Masken, Vergleichs-Teiler);
//! Port von `nudgeDelta` aus `frontend/src/editor/overlayKeys.ts`. Die
//! CSS-Klassen-Konstanten dort gehoeren zur Web-Oberflaeche und fehlen hier.

/// Normaler Schritt: 1 % der Bildkante.
pub const NUDGE_STEP: f64 = 0.01;
/// Grosser Schritt (Shift): 5 % der Bildkante.
pub const NUDGE_STEP_LARGE: f64 = 0.05;

/// Tastendruck wie `KeyboardEvent.key` + `shiftKey`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NudgeKey {
    pub key: String,
    pub shift: bool,
}

/// `nudgeDelta`: `(dx, dy)` fuer Pfeiltasten, sonst `None`. `dy` waechst nach
/// unten (Bildschirmkoordinaten). Der Tastenname ist case-sensitiv wie in TS.
pub fn nudge_delta(e: &NudgeKey) -> Option<(f64, f64)> {
    let step = if e.shift {
        NUDGE_STEP_LARGE
    } else {
        NUDGE_STEP
    };
    match e.key.as_str() {
        "ArrowLeft" => Some((-step, 0.0)),
        "ArrowRight" => Some((step, 0.0)),
        "ArrowUp" => Some((0.0, -step)),
        "ArrowDown" => Some((0.0, step)),
        _ => None,
    }
}

//! Vorab laden und vorab entwickeln (Spec „Lupe“ → „Vorab laden und vorab
//! entwickeln“, „GPU und Hintergrundarbeit“): Fenster {aktuell, Nachbar in
//! Blaetterrichtung, anderer Nachbar}, Plaetze der Nachbarn und die Regeln,
//! wann ein Nachbar entwickelt werden darf. Die Verdrahtung in `LumenApp`
//! liegt in `loupe/app.rs`; hier steht nur reine Logik.

use lumen_core::library::loupe::NavDir;
use lumen_gpu::{DevelopParams, denoise_active};

use crate::clock::Millis;
use crate::render::RenderSlot;

/// Ruhe ohne Eingabe, bevor ein schwerer Vorab-Render startet (gleiche
/// Ruhe-Regel wie der `GpuScheduler`).
pub const PREFETCH_IDLE_MS: u64 = 250;

/// Ab dieser vorhergesagten GPU-Zeit (ms) gilt ein Vorab-Render als schwer.
pub const HEAVY_RENDER_MS: f64 = 8.0;

/// Plaetze der beiden Nachbarn (der aktuelle liegt in `CURRENT_SLOT`).
pub const NEIGHBOR_SLOTS: [RenderSlot; 2] = [RenderSlot::Loupe(1), RenderSlot::Loupe(2)];

/// Fenster als IDs: `[aktuell, Nachbar in dir, anderer Nachbar]`; am
/// Listenrand fehlt der Nachbar (kein Umlauf).
pub fn window_ids(ids: &[i64], index: usize, dir: NavDir) -> [Option<i64>; 3] {
    let cur = ids.get(index).copied();
    if cur.is_none() {
        return [None, None, None];
    }
    let next = index.checked_add(1).and_then(|i| ids.get(i)).copied();
    let prev = index.checked_sub(1).and_then(|i| ids.get(i)).copied();
    match dir {
        NavDir::Forward => [cur, next, prev],
        NavDir::Backward => [cur, prev, next],
    }
}

/// Vorhersage nach der Regel der Spec („praktisch: mit Entrauschen oder
/// mit Masken-Wirkungs-Pass bei Cache-Fehlschlag“): Entrauschen mit Modell
/// bzw. mindestens eine Maske (der Platz eines Nachbarn trifft den
/// Masken-Wirkungs-Cache praktisch nie) = schwer (`f64::INFINITY`), sonst 0.
/// Bypass rendert keine Vorpaesse.
pub fn rule_predict_ms(p: &DevelopParams) -> f64 {
    let schwer =
        !p.bypass && ((p.noise.is_some() && denoise_active(&p.adjustments)) || !p.masks.is_empty());
    if schwer { f64::INFINITY } else { 0.0 }
}

/// Darf ein Vorab-Render mit vorhergesagten `predicted_ms` jetzt starten?
/// `Err(frist)` = erst ab `frist` (250 ms nach der letzten Eingabe).
pub fn may_start(
    predicted_ms: f64,
    now: Millis,
    last_interaction: Option<Millis>,
) -> Result<(), Millis> {
    if predicted_ms <= HEAVY_RENDER_MS {
        return Ok(());
    }
    match last_interaction {
        Some(t) if now < t.saturating_add(PREFETCH_IDLE_MS) => {
            Err(t.saturating_add(PREFETCH_IDLE_MS))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::adjustments::Adjustments;
    use lumen_gpu::NoiseModel;

    #[test]
    fn fenster_reihenfolge_und_rand() {
        let ids = [10, 11, 12];
        assert_eq!(
            window_ids(&ids, 1, NavDir::Forward),
            [Some(11), Some(12), Some(10)]
        );
        assert_eq!(
            window_ids(&ids, 1, NavDir::Backward),
            [Some(11), Some(10), Some(12)]
        );
        assert_eq!(
            window_ids(&ids, 0, NavDir::Forward),
            [Some(10), Some(11), None]
        );
        assert_eq!(
            window_ids(&ids, 2, NavDir::Forward),
            [Some(12), None, Some(11)]
        );
        assert_eq!(window_ids(&ids, 3, NavDir::Forward), [None, None, None]);
    }

    #[test]
    fn schwer_nur_mit_entrauschen_oder_maske() {
        let mut a = Adjustments::new_image();
        let p = DevelopParams::from_adjustments(&a);
        assert_eq!(rule_predict_ms(&p), 0.0);
        a.noise_reduction = 0.4;
        let ohne_modell = DevelopParams::from_adjustments(&a);
        assert_eq!(rule_predict_ms(&ohne_modell), 0.0, "ohne Modell kein Pass");
        let mit = ohne_modell.clone().with_noise(Some(NoiseModel {
            sigma: [[0.01; 8]; 3],
            ref_long_edge: 1000,
        }));
        assert!(rule_predict_ms(&mit) > HEAVY_RENDER_MS);
        let mut bypass = mit;
        bypass.bypass = true;
        assert_eq!(rule_predict_ms(&bypass), 0.0);
    }

    #[test]
    fn ruhe_regel() {
        assert_eq!(may_start(3.0, 100, Some(99)), Ok(()));
        assert_eq!(may_start(9.0, 100, Some(99)), Err(349));
        assert_eq!(may_start(9.0, 349, Some(99)), Ok(()));
        assert_eq!(may_start(9.0, 0, None), Ok(()));
    }
}

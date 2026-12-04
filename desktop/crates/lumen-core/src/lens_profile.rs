//! Port von `frontend/src/editor/lensProfile.ts`: vereinfachte
//! Lensfun-Auto-Erkennung ueber Kamera-Make/Model und Brennweite. Die Daten
//! liegen in `infra/lensfun/profiles.json` (Builder-Ruling 1: bleibt dort bis N9).

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::js;
use crate::lens::{DISTORTION_GAIN, LensCorrection};

const PROFILES_JSON: &str = include_str!("../../../../infra/lensfun/profiles.json");

/// Ein Profil: Make exakt (ohne Gross/Klein), Model als Teilstring,
/// Brennweitenbereich optional und an beiden Enden inklusive.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LensProfile {
    pub id: String,
    pub make: String,
    pub model_match: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focal_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focal_max: Option<f64>,
    /// Brown-Conrady-k1 (Shader-Wert); Slider = k1 / DISTORTION_GAIN.
    pub k1: f64,
    /// Vignette-Slider-Wert (positiv = Ecken aufhellen).
    pub vignette: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// Datei-Huelle; `$comment` wird ignoriert (darum kein deny_unknown_fields).
#[derive(Clone, Debug, Deserialize)]
pub struct LensProfileBundle {
    pub version: u32,
    pub profiles: Vec<LensProfile>,
}

static PROFILES: LazyLock<Vec<LensProfile>> = LazyLock::new(|| {
    let bundle: LensProfileBundle = serde_json::from_str(PROFILES_JSON)
        .expect("infra/lensfun/profiles.json ist kein gueltiges Profil-Bundle");
    bundle.profiles
});

/// Alle Profile in Dateireihenfolge (die Reihenfolge ist Semantik:
/// bei ueberlappenden Grenzen gewinnt der erste Treffer).
pub fn profiles() -> &'static [LensProfile] {
    &PROFILES
}

/// Wire: `matched`, `no-make`, `no-model`, `no-match`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LookupReason {
    Matched,
    NoMake,
    NoModel,
    NoMatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LookupResult<'a> {
    pub profile: Option<&'a LensProfile>,
    pub reason: LookupReason,
}

/// Erstes passendes Profil in Listenreihenfolge. Leere Strings gelten wie in
/// JS (`!""`) als fehlend. Bekannte Eigenheit (Builder-Ruling 10): `EOS R`
/// passt als Teilstring auch auf `EOS RP` und `EOS Rebel`. NaN als Brennweite
/// ueberspringt kein Profil (IEEE-Vergleiche sind falsch), wie in TS.
pub fn find_lens_profile<'a>(
    make: Option<&str>,
    model: Option<&str>,
    focal_len: Option<f64>,
    profiles: &'a [LensProfile],
) -> LookupResult<'a> {
    let Some(make) = make.filter(|s| !s.is_empty()) else {
        return LookupResult {
            profile: None,
            reason: LookupReason::NoMake,
        };
    };
    let Some(model) = model.filter(|s| !s.is_empty()) else {
        return LookupResult {
            profile: None,
            reason: LookupReason::NoModel,
        };
    };
    let m = make.to_lowercase();
    let model = model.to_lowercase();
    for p in profiles {
        if p.make.to_lowercase() != m {
            continue;
        }
        if !model.contains(&p.model_match.to_lowercase()) {
            continue;
        }
        if let (Some(min), Some(f)) = (p.focal_min, focal_len)
            && f < min
        {
            continue;
        }
        if let (Some(max), Some(f)) = (p.focal_max, focal_len)
            && f > max
        {
            continue;
        }
        return LookupResult {
            profile: Some(p),
            reason: LookupReason::Matched,
        };
    }
    LookupResult {
        profile: None,
        reason: LookupReason::NoMatch,
    }
}

/// Profil -> Slider-Werte: distortion = k1 / DISTORTION_GAIN und vignette,
/// beide auf -1..1 geklemmt (ohne NaN-Schutz, wie TS); TCA immer 0.
pub fn profile_to_correction(profile: &LensProfile) -> LensCorrection {
    LensCorrection {
        distortion: js::max(-1.0, js::min(1.0, profile.k1 / DISTORTION_GAIN)),
        vignette: js::max(-1.0, js::min(1.0, profile.vignette)),
        tca_r: 0.0,
        tca_b: 0.0,
    }
}

/// Profil-Automatik beim Oeffnen einer RAW-Datei (`Editor.tsx:806-816`):
/// erstes passendes Profil aus `profiles()` als Slider-Werte plus Profil-ID.
/// Leere Strings gelten wie fehlende (`find_lens_profile`).
pub fn auto_lens(
    make: Option<&str>,
    model: Option<&str>,
    focal_len: Option<f64>,
) -> Option<(LensCorrection, &'static str)> {
    let p = find_lens_profile(make, model, focal_len, profiles()).profile?;
    Some((profile_to_correction(p), p.id.as_str()))
}

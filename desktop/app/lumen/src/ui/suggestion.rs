//! Smart-Suggestion (Spec „Smart-Suggestion im Editor“, Web
//! `Editor.tsx:595-617, 930-948`, `EditorBanners.tsx:51-75`): Statistik der
//! entwickelten Ausgabe -> Genre, Banner `preset-suggestion`, Suche des
//! Presets per `builtin_key`, sonst per Name.

use lumen_catalog::{PresetBodyState, PresetRow};
use lumen_core::auto_adjust::{ANALYSIS_SIZE, analyze_pixels, area_average_rgba};
use lumen_core::presets::suggestion_key;
use lumen_core::suggest_preset::{Genre, SuggestionInput, suggest_genre};

use super::ids;
use crate::session::{Banner, BannerAction, BannerKind, banner_cmd};
use crate::strings;
use lumen_gpu::ReadbackData;

/// Name des Genres (= Name des Default-Presets, Web `genreLabel`).
pub fn genre_name(g: Genre) -> &'static str {
    match g {
        Genre::Portrait => strings::GENRE_PORTRAIT,
        Genre::Landschaft => strings::GENRE_LANDSCAPE,
        Genre::Stadt => strings::GENRE_CITY,
        Genre::Natur => strings::GENRE_NATURE,
        Genre::Tiere => strings::GENRE_ANIMALS,
        Genre::Sport => strings::GENRE_SPORT,
    }
}

/// Genre aus der zurueckgelesenen Ausgabe (verkleinert wie Auto-Ton,
/// `faceCount = 0`). Laeuft ausserhalb des UI-Threads.
pub fn genre_from_output(d: &ReadbackData, focal_len: Option<f64>) -> Option<Genre> {
    let klein = area_average_rgba(&d.rgba, d.width, d.height, ANALYSIS_SIZE, ANALYSIS_SIZE);
    let stats = analyze_pixels(&klein)?;
    suggest_genre(&SuggestionInput::from_stats(focal_len, &stats))
}

/// Banner „Sieht aus wie <Genre> — Preset anwenden?“ mit „Anwenden“ und
/// „Vorschlag ausblenden“.
pub fn banner(g: Genre) -> Banner {
    let mut b = Banner::new(
        BannerKind::Suggestion,
        format!(
            "{}{}{}",
            strings::SUGGESTION_PREFIX,
            genre_name(g),
            strings::SUGGESTION_SUFFIX
        ),
        true,
    );
    b.actions.push(BannerAction {
        label: strings::SUGGESTION_APPLY,
        test_id: ids::PRESET_SUGGESTION_APPLY,
        command: banner_cmd::SUGGESTION_APPLY,
    });
    b
}

/// Preset des Genres: per `builtin_key`, sonst per Name; nur lesbare.
pub fn find_preset(rows: &[PresetRow], g: Genre) -> Option<&PresetRow> {
    let ok = |p: &&PresetRow| matches!(p.body, PresetBodyState::Ok(_));
    rows.iter()
        .filter(ok)
        .find(|p| p.builtin_key.as_deref() == Some(suggestion_key(g)))
        .or_else(|| rows.iter().filter(ok).find(|p| p.name == genre_name(g)))
}

/// Fehlertext, wenn das Preset fehlt (Web-Text).
pub fn missing_text(g: Genre) -> String {
    format!(
        "{}{}{}",
        strings::SUGGESTION_MISSING_PREFIX,
        genre_name(g),
        strings::SUGGESTION_MISSING_SUFFIX
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genre_namen_wie_default_presets() {
        use lumen_core::presets::default_presets;
        for g in [
            Genre::Portrait,
            Genre::Landschaft,
            Genre::Stadt,
            Genre::Natur,
            Genre::Tiere,
            Genre::Sport,
        ] {
            let d = default_presets()
                .presets
                .iter()
                .find(|p| p.key == suggestion_key(g))
                .expect("Default-Preset je Genre");
            assert_eq!(d.name, genre_name(g), "{g:?}");
        }
    }
}

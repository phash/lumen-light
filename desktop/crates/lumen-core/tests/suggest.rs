//! `suggest_preset` und `genre_label` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/suggest.ts`.
mod common;

use common::{Fixture, cases, num};
use lumen_core::auto_adjust::HistogramStats;
use lumen_core::genre_label::{PresetGenre, genre_label};
use lumen_core::suggest_preset::{Genre, SuggestionInput, suggest_genre};
use serde_json::{Value, json};

fn fx() -> Fixture {
    fixture!("suggest")
}

fn focal(v: &Value) -> Option<f64> {
    if v.is_null() { None } else { Some(num(v)) }
}

#[test]
fn vorschlag_wie_ts() {
    let f = fx();
    let mut checked = 0;
    for c in cases(&f, "suggestGenre") {
        let i = &c.input;
        let focals = i["focalLens"].as_array().expect("focalLens");
        let want = c.output.as_array().expect("output");
        assert_eq!(focals.len(), want.len(), "{}", c.name);
        for (fl, w) in focals.iter().zip(want) {
            let input = SuggestionInput {
                focal_len: focal(fl),
                mean_r: num(&i["meanR"]),
                mean_g: num(&i["meanG"]),
                mean_b: num(&i["meanB"]),
                p500: num(&i["p500"]),
            };
            let got = serde_json::to_value(suggest_genre(&input)).expect("serde");
            assert_eq!(&got, w, "{} focal {fl}", c.name);
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn genre_text_wie_ts() {
    let f = fx();
    let mut checked = 0;
    for c in cases(&f, "genreLabel") {
        // Fehlender Schluessel = TS undefined, wie null.
        let value = c.input.get("value").and_then(Value::as_str);
        let want = c.output.as_str().expect("output");
        assert_eq!(genre_label(value), want, "{}", c.name);
        checked += 1;
    }
    assert!(checked > 0);
}

#[test]
fn genre_tabelle_wie_ts() {
    let f = fx();
    let table = cases(&f, "genreTable");
    assert_eq!(table.len(), 1);
    let got: Vec<Value> = PresetGenre::ALL
        .iter()
        .map(|g| json!([g.slug(), g.label()]))
        .collect();
    assert_eq!(Value::Array(got), table[0].output);
    for g in PresetGenre::ALL {
        assert_eq!(serde_json::to_value(g).expect("serde"), json!(g.slug()));
        assert_eq!(PresetGenre::from_slug(g.slug()), Some(g));
        let back: PresetGenre = serde_json::from_value(json!(g.slug())).expect("serde");
        assert_eq!(back, g);
    }
    assert_eq!(PresetGenre::from_slug("Portrait"), None);
    assert!(serde_json::from_value::<PresetGenre>(json!("Portrait")).is_err());
}

#[test]
fn genre_serde_deutsche_namen() {
    for (g, name) in [
        (Genre::Portrait, "Portrait"),
        (Genre::Landschaft, "Landschaft"),
        (Genre::Stadt, "Stadt"),
        (Genre::Natur, "Natur"),
        (Genre::Tiere, "Tiere"),
        (Genre::Sport, "Sport"),
    ] {
        assert_eq!(serde_json::to_value(g).expect("serde"), json!(name));
        let back: Genre = serde_json::from_value(json!(name)).expect("serde");
        assert_eq!(back, g);
    }
    // Ruling 11: kein PresetGenre-Slug.
    assert!(serde_json::from_value::<Genre>(json!("portrait")).is_err());
}

#[test]
fn eingabe_aus_ungetrimmten_mitteln() {
    let s = HistogramStats {
        p005: 0.01,
        p500: 0.55,
        p995: 0.99,
        mean_r: 0.6,
        mean_g: 0.55,
        mean_b: 0.5,
        trimmed_mean_r: 0.1,
        trimmed_mean_g: 0.9,
        trimmed_mean_b: 0.1,
    };
    let i = SuggestionInput::from_stats(Some(85.0), &s);
    assert_eq!(
        i,
        SuggestionInput {
            focal_len: Some(85.0),
            mean_r: 0.6,
            mean_g: 0.55,
            mean_b: 0.5,
            p500: 0.55,
        }
    );
    assert_eq!(suggest_genre(&i), Some(Genre::Portrait));
}

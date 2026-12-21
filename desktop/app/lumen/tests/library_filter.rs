//! Filterleiste und Zaehler der Bibliothek (Plan N6 Task 15, Spec
//! „Filterleiste“, Web `FilterBar.tsx`).

mod common;

use common::TempDir;
use common::library::{Aufbau, bibliothek, bibliothek_mit};
use egui_kittest::kittest::NodeT;
use lumen::settings::Settings;
use lumen::ui::ids;
use lumen_catalog::CatalogEvent;
use lumen_catalog::ImageId;
use lumen_catalog::query::QueryResult;
use lumen_core::library::filter::{ColorLabelFilter, FlagFilter, ImageSort, LibraryFilter};
use lumen_core::library::meta::ColorLabel;
use lumen_core::library::sharpness::SharpnessFilter;
use lumen_core::library::view_prefs::LibraryView;

#[test]
fn jede_option_neue_abfrage() {
    let mut l = bibliothek(6);
    let start = l.zahl_queries();
    let gen0 = l.letzte_generation();
    l.waehle(ids::FILTER_MIN_RATING, "ab 3 Sternen");
    assert_eq!(l.letzte_query().filter.min_rating, 3);
    assert_eq!(l.feld_text(ids::FILTER_MIN_RATING), "ab 3 Sternen");
    l.klick_id(&ids::filter_label(ColorLabel::Blue));
    assert_eq!(
        l.letzte_query().filter.color_labels,
        vec![ColorLabelFilter::Blue]
    );
    l.waehle(ids::FILTER_FLAG, "Abgelehnt");
    assert_eq!(l.letzte_query().filter.flag, FlagFilter::Reject);
    l.waehle(ids::FILTER_SORT, "Dateiname A–Z");
    assert_eq!(l.letzte_query().filter.sort, ImageSort::NameAsc);
    assert_eq!(l.zahl_queries(), start + 4);
    assert!(l.letzte_generation() > gen0);
    // Jede Aenderung leert Sticky.
    assert!(l.letzte_query().sticky.is_empty());
    assert_eq!(
        l.a().settings.library.filter,
        LibraryFilter {
            min_rating: 3,
            color_labels: vec![ColorLabelFilter::Blue],
            flag: FlagFilter::Reject,
            sort: ImageSort::NameAsc,
            sharpness: SharpnessFilter::All,
        }
    );
}

#[test]
fn reset_behaelt_sortierung() {
    let mut l = bibliothek(4);
    assert!(!l.gibt(ids::FILTER_RESET), "Reset nur bei aktivem Filter");
    l.waehle(ids::FILTER_SORT, "Beste Bewertung");
    assert!(
        !l.gibt(ids::FILTER_RESET),
        "Sortierung zaehlt nicht als Filter"
    );
    l.waehle(ids::FILTER_FLAG, "Ausgewählt");
    assert!(l.gibt(ids::FILTER_RESET));
    l.klick_id(ids::FILTER_RESET);
    let f = l.letzte_query().filter;
    assert_eq!(f.flag, FlagFilter::All);
    assert_eq!(f.sort, ImageSort::RatingDesc);
    assert!(!l.gibt(ids::FILTER_RESET));
}

#[test]
fn sichtbarkeit_filterleiste() {
    // Leer ohne Filter: keine Leiste.
    let l = bibliothek(0);
    assert!(!l.gibt(ids::LIBRARY_FILTER_BAR));
    // Bilder da: Leiste.
    let l = bibliothek(2);
    assert!(l.gibt(ids::LIBRARY_FILTER_BAR));
    assert!(l.gibt(ids::LIBRARY_TILE_SIZE), "Groesse nur im Raster");
    // Filter aktiv, 0 Treffer: Leiste bleibt.
    let mut l = bibliothek_mit(
        0,
        Aufbau {
            einstellungen: Box::new(|s: &mut Settings| s.library.filter.min_rating = 5),
            ..Aufbau::default()
        },
    );
    l.laufen(2);
    assert!(l.gibt(ids::LIBRARY_FILTER_BAR));
    // Liste: kein Groessenregler.
    l.klick_id(ids::LIBRARY_VIEW_LIST);
    assert_eq!(l.a().settings.library.view, LibraryView::List);
    assert!(l.gedrueckt(ids::LIBRARY_VIEW_LIST));
    assert!(!l.gibt(ids::LIBRARY_TILE_SIZE));
}

#[test]
fn ohne_label_normalisiert() {
    let mut l = bibliothek(3);
    l.klick_id(ids::FILTER_LABEL_NONE);
    l.klick_id(&ids::filter_label(ColorLabel::Purple));
    l.klick_id(&ids::filter_label(ColorLabel::Red));
    assert_eq!(
        l.letzte_query().filter.color_labels,
        vec![
            ColorLabelFilter::Red,
            ColorLabelFilter::Purple,
            ColorLabelFilter::None
        ]
    );
    assert!(l.gedrueckt(ids::FILTER_LABEL_NONE));
    assert!(!l.gedrueckt(&ids::filter_label(ColorLabel::Green)));
    l.klick_id(&ids::filter_label(ColorLabel::Purple));
    assert_eq!(
        l.letzte_query().filter.color_labels,
        vec![ColorLabelFilter::Red, ColorLabelFilter::None]
    );
}

#[test]
fn einstellungen_entprellt_geschrieben() {
    let dir = TempDir::new("lib-filter-settings");
    let pfad = dir.join("settings.toml");
    let mut l = bibliothek(3);
    let s = l.a().settings.clone();
    l.app().set_settings(s, Some(pfad.clone()));
    // Langsames Schreiben (fsync auf voller Platte) nachstellen: der Test
    // darf die Datei erst nach dem Schreiber lesen.
    l.app().settings_writer.__set_write_delay(200);
    l.waehle(ids::FILTER_FLAG, "Ohne Markierung");
    assert!(!pfad.exists(), "entprellt, nicht sofort");
    l.spaeter(1_100);
    l.laufen(2);
    // `tick` hat den Stand an `lumen-settings` abgegeben; geschrieben wird
    // dort asynchron (APPEDITOR-12) -> auf den Schreiber warten.
    let w = &l.a().settings_writer;
    assert!(
        w.wait_idle(std::time::Duration::from_secs(10)),
        "settings.toml nicht geschrieben"
    );
    assert!(!w.pending(), "Stand nicht abgegeben");
    let text = std::fs::read_to_string(&pfad).expect("settings.toml");
    assert!(text.contains("none"), "{text}");
}

#[test]
fn zaehler_text() {
    let mut l = bibliothek(3);
    // Ohne Filter: „10 412 Bilder“.
    let generation = l.letzte_generation();
    l.fake.push(CatalogEvent::QueryDone(QueryResult {
        generation,
        ids: (1..=3).map(ImageId).collect(),
        filtered_total: 10_412,
        source_total: 10_412,
        hidden_last_import: 0,
    }));
    l.laufen(1);
    assert!(l.hat_text("10 412 Bilder"));
    // Gefiltert: „37 von 10 412“.
    l.waehle(ids::FILTER_MIN_RATING, "ab 1 Stern");
    let generation = l.letzte_generation();
    l.fake.push(CatalogEvent::QueryDone(QueryResult {
        generation,
        ids: (1..=3).map(ImageId).collect(),
        filtered_total: 37,
        source_total: 10_412,
        hidden_last_import: 0,
    }));
    l.laufen(1);
    assert!(l.hat_text("37 von 10 412"));
    assert_eq!(lumen::library::states::count_text(1, 1, false), "1 Bild");
    assert_eq!(
        lumen::library::states::format_count_de(1_000_000),
        "1 000 000"
    );
}

#[test]
fn filter_schaerfe() {
    let mut l = bibliothek(6);
    assert_eq!(
        lumen::library::filter_bar::sharpness_text(SharpnessFilter::All),
        "alle"
    );
    assert_eq!(
        lumen::library::filter_bar::sharpness_text(SharpnessFilter::Sharp),
        "scharf"
    );
    assert_eq!(
        lumen::library::filter_bar::sharpness_text(SharpnessFilter::Unsharp),
        "unscharf"
    );
    assert_eq!(
        lumen::library::filter_bar::sharpness_text(SharpnessFilter::Unchecked),
        "ungeprüft"
    );
    assert_eq!(l.feld_text(ids::FILTER_SHARPNESS), "alle");
    assert_eq!(
        common::by_test_id(&l.h, ids::FILTER_SHARPNESS)
            .accesskit_node()
            .label()
            .as_deref(),
        Some("Schärfe")
    );
    let start = l.zahl_queries();
    l.waehle(ids::FILTER_SHARPNESS, "unscharf");
    assert_eq!(l.zahl_queries(), start + 1);
    assert_eq!(l.letzte_query().filter.sharpness, SharpnessFilter::Unsharp);
    assert_eq!(l.feld_text(ids::FILTER_SHARPNESS), "unscharf");
    assert_eq!(
        l.a().settings.library.filter.sharpness,
        SharpnessFilter::Unsharp
    );
    // Schaerfe zaehlt als Filter: Reset sichtbar und setzt „alle“.
    assert!(l.gibt(ids::FILTER_RESET));
    l.klick_id(ids::FILTER_RESET);
    assert_eq!(l.letzte_query().filter.sharpness, SharpnessFilter::All);
    assert!(!l.gibt(ids::FILTER_RESET));
}

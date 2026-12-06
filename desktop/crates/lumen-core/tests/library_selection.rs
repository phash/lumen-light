//! `library::selection` (O3 = b, Spec „Auswahl und Stapelleiste“) und
//! `library::view_prefs` (Kachelgroesse, Spalten; Spec „Raster“).

use lumen_core::library::selection::{Selection, selection_announce};
use lumen_core::library::view_prefs::{
    LibraryView, TILE_DEFAULT, TILE_MAX, TILE_MIN, TILE_STEP, clamp_tile, grid_columns,
};

const ORDER: [i64; 5] = [5, 3, 9, 1, 7];

#[test]
fn umschalten() {
    let mut s = Selection::default();
    assert_eq!(s.len(), 0);
    s.toggle(3);
    assert!(s.contains(3));
    assert_eq!(s.len(), 1);
    s.toggle(9);
    assert_eq!(s.ids(), vec![3, 9]);
    s.toggle(3);
    assert!(!s.contains(3));
    assert_eq!(s.ids(), vec![9]);
}

#[test]
fn bereich_vom_anker_vorwaerts_rueckwaerts() {
    let mut s = Selection::default();
    s.set_anchor(3);
    s.toggle(7);
    // Vorwaerts: Anker 3 bis 1 in Abfrage-Reihenfolge, ersetzt die Auswahl.
    s.range(&ORDER, 1);
    assert_eq!(s.ids(), vec![1, 3, 9]);
    // Rueckwaerts: der Anker bleibt, der Bereich ersetzt erneut.
    s.range(&ORDER, 5);
    assert_eq!(s.ids(), vec![3, 5]);
    assert_eq!(s.anchor(), Some(3));
    // Ziel = Anker: nur der Anker.
    s.range(&ORDER, 3);
    assert_eq!(s.ids(), vec![3]);
}

#[test]
fn bereich_ohne_anker_nur_ziel() {
    let mut s = Selection::default();
    s.toggle(5);
    s.range(&ORDER, 9);
    assert_eq!(s.ids(), vec![9]);
    // Anker ausserhalb der Liste zaehlt wie kein Anker.
    let mut s = Selection::default();
    s.set_anchor(42);
    s.range(&ORDER, 1);
    assert_eq!(s.ids(), vec![1]);
}

#[test]
fn alles() {
    let mut s = Selection::default();
    s.toggle(100);
    s.select_all(&ORDER);
    assert_eq!(s.ids(), vec![1, 3, 5, 7, 9]);
    assert_eq!(s.len(), 5);
    s.select_all(&[]);
    assert_eq!(s.len(), 0);
}

#[test]
fn aufheben() {
    let mut s = Selection::default();
    s.set_anchor(9);
    s.select_all(&ORDER);
    s.clear();
    assert_eq!(s.len(), 0);
    assert!(s.ids().is_empty());
    // Der Anker ist die aktive Kachel, nicht Teil der Auswahl.
    assert_eq!(s.anchor(), Some(9));
}

#[test]
fn beschneiden_auf_sichtbare() {
    let mut s = Selection::default();
    s.select_all(&ORDER);
    s.set_anchor(9);
    s.prune(&[3, 9, 11]);
    assert_eq!(s.ids(), vec![3, 9]);
    assert_eq!(s.anchor(), Some(9));
    s.prune(&[3]);
    assert_eq!(s.ids(), vec![3]);
    assert_eq!(s.anchor(), None, "Anker weg, wenn nicht sichtbar");
}

#[test]
fn ansage_einzahl_mehrzahl() {
    assert_eq!(selection_announce(1), "1 Bild ausgewählt");
    assert_eq!(selection_announce(2), "2 Bilder ausgewählt");
    assert_eq!(selection_announce(0), "0 Bilder ausgewählt");
    assert_eq!(selection_announce(10412), "10412 Bilder ausgewählt");
}

#[test]
fn kachel_klemmen() {
    assert_eq!(clamp_tile(100), 140);
    assert_eq!(clamp_tile(333), 320);
    assert_eq!(clamp_tile(205), 200);
    assert_eq!(clamp_tile(210), 220);
    assert_eq!(clamp_tile(0), TILE_MIN);
    assert_eq!(clamp_tile(u32::MAX), TILE_MAX);
    assert_eq!(clamp_tile(TILE_DEFAULT), 200);
    assert_eq!(
        (TILE_MIN, TILE_MAX, TILE_STEP, TILE_DEFAULT),
        (140, 320, 20, 200)
    );
    for v in 0..400 {
        let k = clamp_tile(v);
        assert!((TILE_MIN..=TILE_MAX).contains(&k), "{v} -> {k}");
        assert_eq!((k - TILE_MIN) % TILE_STEP, 0, "{v} -> {k}");
    }
}

#[test]
fn spalten() {
    for w in [0.0, -5.0, f32::NAN, 139.0, f32::NEG_INFINITY] {
        assert_eq!(grid_columns(w, 200.0, 12.0), 1, "Breite {w}");
    }
    assert_eq!(grid_columns(1600.0, 200.0, 12.0), 7);
    // Genau passend: 3 Kacheln + 2 Luecken.
    assert_eq!(grid_columns(624.0, 200.0, 12.0), 3);
    assert_eq!(grid_columns(623.0, 200.0, 12.0), 2);
    // Unsinnige Kachel: nie Teilen durch 0, mindestens 1 Spalte.
    assert_eq!(grid_columns(1600.0, 0.0, 0.0), 1);
    assert_eq!(grid_columns(1600.0, f32::NAN, 12.0), 1);
    assert_eq!(grid_columns(f32::INFINITY, 200.0, 12.0), 1);
}

#[test]
fn ansicht_wire_name() {
    assert_eq!(LibraryView::Grid.wire_name(), "grid");
    assert_eq!(LibraryView::List.wire_name(), "list");
    assert_eq!(LibraryView::from_wire("list"), Some(LibraryView::List));
    assert_eq!(LibraryView::from_wire("grid"), Some(LibraryView::Grid));
    assert_eq!(LibraryView::from_wire("x"), None);
    assert_eq!(LibraryView::default(), LibraryView::Grid);
}

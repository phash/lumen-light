//! N7 `library::loupe`: Port der Zustandsfaelle aus `frontend/tests/h2c-loupe-compare.test.tsx`
//! und `h2d-loupe-zoom.test.tsx` (Blaettern, Rand, Auto-Weiter, verlorenes Bild, Zoom).

use lumen_core::library::loupe::{ListChange, LoupeState, NavDir, text};
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::library::zoom::{CENTER_ANCHOR, ZoomAnchor};

const IDS: [i64; 3] = [10, 20, 30];

fn name(id: i64) -> String {
    match id {
        10 => "DSC_0001.NEF",
        20 => "DSC_0002.NEF",
        30 => "DSC_0003.NEF",
        40 => "DSC_0004.NEF",
        _ => "?",
    }
    .to_owned()
}

#[test]
fn oeffnen_findet_start_und_fremde_id_none() {
    let s = LoupeState::open(&IDS, 20, true).expect("Start in Liste");
    assert_eq!(s.current, 20);
    assert_eq!(s.index, 1);
    assert!(s.opened_from_key);
    assert_eq!(s.zoom, None);
    assert_eq!(s.position_text(IDS.len()), "2 / 3");
    assert!(LoupeState::open(&IDS, 99, false).is_none());
    assert!(LoupeState::open(&[], 10, false).is_none());
}

#[test]
fn kein_umlauf_am_rand() {
    let mut s = LoupeState::open(&IDS, 10, false).unwrap();
    // Vor dem ersten Bild: nichts passiert, keine Ansage.
    assert_eq!(s.go_to(&IDS, usize::MAX, None, &name), None);
    assert_eq!(s.index, 0);
    let mut s = LoupeState::open(&IDS, 30, false).unwrap();
    assert_eq!(s.go_to(&IDS, 3, None, &name), None);
    assert_eq!(s.index, 2);
    assert_eq!(s.current, 30);
}

#[test]
fn gleicher_index_keine_ansage() {
    let mut s = LoupeState::open(&IDS, 20, false).unwrap();
    assert_eq!(s.go_to(&IDS, 1, None, &name), None);
    assert_eq!(s.current, 20);
}

#[test]
fn ansage_byte_genau() {
    let mut s = LoupeState::open(&IDS, 10, false).unwrap();
    let a = s.go_to(&IDS, 1, None, &name).expect("Ansage");
    assert_eq!(a, "DSC_0002.NEF, Bild 2 von 3");
    assert_eq!(s.current, 20);
    assert_eq!(s.index, 1);
    assert_eq!(s.position_text(IDS.len()), "2 / 3");
}

#[test]
fn auto_weiter_mit_praefix() {
    let mut s = LoupeState::open(&IDS, 20, false).unwrap();
    let patch = ImageMetaPatch {
        rating: Some(1),
        ..ImageMetaPatch::default()
    };
    let a = s.after_meta(&IDS, &patch, true, &name).expect("Ansage");
    assert_eq!(a, "1 Stern – weiter: DSC_0003.NEF, Bild 3 von 3");
    assert_eq!(
        a,
        format!("1 Stern{}DSC_0003.NEF, Bild 3 von 3", text::NEXT_INFIX)
    );
    assert_eq!(s.current, 30);
    // Ohne Auto-Weiter bleibt das Bild, die Ansage macht der Aufrufer.
    let mut s = LoupeState::open(&IDS, 10, false).unwrap();
    assert_eq!(s.after_meta(&IDS, &patch, false, &name), None);
    assert_eq!(s.current, 10);
}

#[test]
fn auto_weiter_nicht_am_letzten() {
    let mut s = LoupeState::open(&IDS, 30, false).unwrap();
    let patch = ImageMetaPatch {
        rating: Some(4),
        ..ImageMetaPatch::default()
    };
    assert_eq!(s.after_meta(&IDS, &patch, true, &name), None);
    assert_eq!(s.current, 30);
    assert_eq!(s.index, 2);
}

#[test]
fn verlorenes_bild_klemmt() {
    let mut s = LoupeState::open(&IDS, 30, false).unwrap();
    s.set_zoom(Some(CENTER_ANCHOR));
    let neu = [10, 20];
    match s.on_list_changed(&neu, &name) {
        ListChange::Moved { announce } => {
            assert_eq!(
                announce,
                "Bild nicht mehr in der Liste – jetzt: DSC_0002.NEF, Bild 2 von 2"
            );
            assert!(announce.starts_with(text::LOST_PREFIX));
        }
        other => panic!("erwartet Moved, war {other:?}"),
    }
    assert_eq!(s.index, 1);
    assert_eq!(s.current, 20);
    assert_eq!(s.zoom, None);
    // Web-Fall: [a,b,c,d] auf c, c faellt weg -> d an derselben Stelle.
    let vier = [10, 20, 30, 40];
    let mut s = LoupeState::open(&vier, 30, false).unwrap();
    match s.on_list_changed(&[10, 20, 40], &name) {
        ListChange::Moved { announce } => assert_eq!(
            announce,
            "Bild nicht mehr in der Liste – jetzt: DSC_0004.NEF, Bild 3 von 3"
        ),
        other => panic!("erwartet Moved, war {other:?}"),
    }
    assert_eq!(s.current, 40);
    assert_eq!(s.position_text(3), "3 / 3");
}

#[test]
fn verschobenes_bild_bleibt_ohne_ansage() {
    let mut s = LoupeState::open(&IDS, 20, false).unwrap();
    s.set_zoom(Some(CENTER_ANCHOR));
    let neu = [5, 10, 20, 30];
    assert_eq!(s.on_list_changed(&neu, &name), ListChange::Kept);
    assert_eq!(s.current, 20);
    assert_eq!(s.index, 2);
    assert_eq!(s.zoom, Some(CENTER_ANCHOR));
    // Spaeterer Verlust klemmt an der neuen Stelle.
    match s.on_list_changed(&[5, 10], &name) {
        ListChange::Moved { .. } => {}
        other => panic!("erwartet Moved, war {other:?}"),
    }
    assert_eq!(s.current, 10);
    assert_eq!(s.index, 1);
}

#[test]
fn leere_liste_empty() {
    let mut s = LoupeState::open(&IDS, 20, false).unwrap();
    assert_eq!(s.on_list_changed(&[], &name), ListChange::Empty);
}

#[test]
fn blaettern_setzt_zoom_zurueck() {
    let mut s = LoupeState::open(&IDS, 10, false).unwrap();
    assert_eq!(
        s.set_zoom(Some(ZoomAnchor { x: 0.2, y: 0.7 })),
        Some(text::ZOOM_ON)
    );
    assert!(s.go_to(&IDS, 1, None, &name).is_some());
    assert_eq!(s.zoom, None);
    // Am Rand (kein Blaettern) bleibt der Zoom.
    let mut s = LoupeState::open(&IDS, 30, false).unwrap();
    s.set_zoom(Some(CENTER_ANCHOR));
    assert_eq!(s.go_to(&IDS, 3, None, &name), None);
    assert_eq!(s.zoom, Some(CENTER_ANCHOR));
}

#[test]
fn zoom_ansage_nur_bei_wechsel() {
    let mut s = LoupeState::open(&IDS, 10, false).unwrap();
    assert_eq!(text::ZOOM_ON, "Zoom 1:1");
    assert_eq!(text::ZOOM_OFF, "Eingepasst");
    assert_eq!(s.set_zoom(None), None);
    assert_eq!(s.set_zoom(Some(CENTER_ANCHOR)), Some("Zoom 1:1"));
    // Schon gezoomt: kein Wechsel, keine Ansage, Anker bleibt (Web `setZoomed`).
    assert_eq!(s.set_zoom(Some(ZoomAnchor { x: 0.1, y: 0.1 })), None);
    assert_eq!(s.zoom, Some(CENTER_ANCHOR));
    assert_eq!(s.set_zoom(None), Some("Eingepasst"));
    assert_eq!(s.zoom, None);
}

#[test]
fn richtung_gemerkt() {
    let mut s = LoupeState::open(&IDS, 20, false).unwrap();
    assert_eq!(s.direction, NavDir::Forward);
    s.go_to(&IDS, 0, None, &name).unwrap();
    assert_eq!(s.direction, NavDir::Backward);
    // Rand aendert die Richtung nicht.
    assert_eq!(s.go_to(&IDS, usize::MAX, None, &name), None);
    assert_eq!(s.direction, NavDir::Backward);
    s.go_to(&IDS, 2, None, &name).unwrap();
    assert_eq!(s.direction, NavDir::Forward);
}

#[test]
fn texte_konstant() {
    assert_eq!(text::LOST_PREFIX, "Bild nicht mehr in der Liste – jetzt: ");
    assert_eq!(text::NEXT_INFIX, " – weiter: ");
}

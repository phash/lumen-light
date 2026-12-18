//! Bibliotheks-Tasten (Plan N6 Task 14, Spec „Tastenbelegung“, „Meta ändern
//! (optimistisch)“): Taste `3` setzt wie im Web, 6–9, P/X/U, E, Enter
//! (N7 Task 8: Lupe statt Editor, auch ohne Einzeltasten),
//! Sperren, Meta-Tasten auf das fokussierte Bild, optimistisch mit
//! Feld-Rollback, Sticky nach einer Bewertung.

mod common;

use std::collections::HashMap;

use common::by_test_id;
use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek, bibliothek_mit, zeile};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::NodeT;
use lumen::input;
use lumen::ui::ids;
use lumen_catalog::{CatalogEvent, ImageId};
use lumen_core::editor::keys::{EdKey, KeyContext, KeyEvent, Mods, Scope, cmd, key_action};
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMetaPatch};

fn fokus(l: &mut L, id: i64) {
    l.klick_kachel(id, Modifiers::NONE);
    assert_eq!(
        l.fokus_id(),
        Some(ids::image_tile(ImageId(id))),
        "Kachel {id} fokussiert"
    );
}

/// Alle `SetMeta`-Aufrufe (IDs, Patch).
fn meta_aufrufe(l: &L) -> Vec<(Vec<ImageId>, ImageMetaPatch)> {
    l.fake
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::SetMeta(ids, p, _) => Some((ids, p)),
            _ => None,
        })
        .collect()
}

fn bewertung(r: u8) -> ImageMetaPatch {
    ImageMetaPatch {
        rating: Some(r),
        ..ImageMetaPatch::default()
    }
}

#[test]
fn taste_3_setzt_nicht_toggelt() {
    let mut l = bibliothek(10);
    fokus(&mut l, 2);
    l.taste(Key::Num3, Modifiers::NONE);
    l.taste(Key::Num3, Modifiers::NONE);
    assert_eq!(
        meta_aufrufe(&l),
        vec![
            (vec![ImageId(2)], bewertung(3)),
            (vec![ImageId(2)], bewertung(3))
        ]
    );
    assert_eq!(
        l.a().library().rows.peek(ImageId(2)).unwrap().meta.rating,
        3
    );
    // 0 = Bewertung 0 (nicht „alles zuruecksetzen“ wie im Editor).
    l.taste(Key::Num0, Modifiers::NONE);
    assert_eq!(
        l.a().library().rows.peek(ImageId(2)).unwrap().meta.rating,
        0
    );
    assert!(l.a().dispatch_log().contains(&cmd::LIBRARY_RATE_3));
    assert!(!l.a().dispatch_log().contains(&cmd::EDIT_RESET_ALL));
}

#[test]
fn tasten_6_bis_9() {
    let mut l = bibliothek(10);
    fokus(&mut l, 1);
    for (k, farbe) in [
        (Key::Num6, ColorLabel::Red),
        (Key::Num7, ColorLabel::Yellow),
        (Key::Num8, ColorLabel::Green),
        (Key::Num9, ColorLabel::Blue),
    ] {
        l.taste(k, Modifiers::NONE);
        assert_eq!(
            meta_aufrufe(&l).last().unwrap().1,
            ImageMetaPatch {
                color_label: Some(Some(farbe)),
                ..ImageMetaPatch::default()
            }
        );
        assert_eq!(
            l.a()
                .library()
                .rows
                .peek(ImageId(1))
                .unwrap()
                .meta
                .color_label,
            Some(farbe)
        );
        assert_eq!(
            l.a().library().announcement(),
            format!("Label {}", farbe.name())
        );
    }
}

#[test]
fn p_x_u() {
    let mut l = bibliothek(10);
    fokus(&mut l, 1);
    for (k, f, ansage) in [
        (Key::P, ImageFlag::Pick, "Als ausgewählt markiert"),
        (Key::X, ImageFlag::Reject, "Als abgelehnt markiert"),
        (Key::U, ImageFlag::None, "Markierung entfernt"),
    ] {
        l.taste(k, Modifiers::NONE);
        assert_eq!(l.a().library().rows.peek(ImageId(1)).unwrap().meta.flag, f);
        assert_eq!(l.a().library().announcement(), ansage);
    }
    // P zweimal bleibt „Ausgewählt“ (setzt, schaltet nicht um).
    l.taste(Key::P, Modifiers::NONE);
    l.taste(Key::P, Modifiers::NONE);
    assert_eq!(
        l.a().library().rows.peek(ImageId(1)).unwrap().meta.flag,
        ImageFlag::Pick
    );
}

/// N6 „E und Enter oeffnen den Editor“ -> N7 Task 8: E oeffnet den
/// Editor, Enter die Lupe (Spec „Tastenbelegung (neu in N7)“).
#[test]
fn e_editor_enter_lupe() {
    let mut l = bibliothek(10);
    let offen = |l: &L| l.a().session().and_then(|s| s.image_id);
    fokus(&mut l, 4);
    l.taste(Key::E, Modifiers::NONE);
    // Seit Task 16 oeffnet `logic()` den Wunsch sofort im Editor.
    assert_eq!(offen(&l), Some(ImageId(4)));
    l.app().dispatch(cmd::VIEW_LIBRARY);
    l.laufen(2);
    fokus(&mut l, 5);
    l.taste(Key::Enter, Modifiers::NONE);
    assert!(l.a().loupe_is_open(), "Enter oeffnet die Lupe");
    assert_eq!(l.a().loupe().map(|v| v.state.current), Some(5));
    assert_eq!(offen(&l), Some(ImageId(4)), "Editor unveraendert");
    let log = l.a().dispatch_log();
    assert_eq!(
        log.iter()
            .filter(|c| **c == cmd::LIBRARY_OPEN_EDITOR)
            .count(),
        1
    );
    assert!(log.contains(&cmd::LIBRARY_LOUPE_OPEN));
}

#[test]
fn sperre_bei_texteingabe_popup_dialog_und_einstellung_aus() {
    // Einstellung aus (WCAG 2.1.4): keine Einzeltaste, Leertaste schon.
    let mut l = bibliothek_mit(
        10,
        Aufbau {
            einstellungen: Box::new(|s| s.single_key_shortcuts = false),
            ..Aufbau::default()
        },
    );
    fokus(&mut l, 2);
    l.taste(Key::Num3, Modifiers::NONE);
    l.taste(Key::P, Modifiers::NONE);
    l.taste(Key::E, Modifiers::NONE);
    l.taste(Key::C, Modifiers::NONE);
    assert!(meta_aufrufe(&l).is_empty());
    assert_eq!(l.a().library().open_request(), None);
    assert!(l.a().library_compare().is_none());
    l.taste(Key::Space, Modifiers::NONE);
    assert!(l.a().library().selection().contains(2), "Leertaste gilt");
    // N7 (Builder-Ruling 1): Enter oeffnet die Lupe auch ohne Einzeltasten.
    l.taste(Key::Enter, Modifiers::NONE);
    assert!(l.a().loupe_is_open(), "Enter gilt");

    // Offenes Farblabel-Menue sperrt.
    let mut l = bibliothek(10);
    fokus(&mut l, 2);
    l.klick_id(&ids::meta_label("tile-2"));
    assert!(l.gibt(&ids::meta_label_menu("tile-2")));
    l.taste(Key::Num3, Modifiers::NONE);
    assert!(meta_aufrufe(&l).is_empty(), "Menue offen");

    // Dialog (Tastenhilfe) sperrt.
    let mut l = bibliothek(10);
    fokus(&mut l, 2);
    l.app().dispatch(cmd::HELP_SHORTCUTS).unwrap();
    l.laufen(1);
    l.taste(Key::Num3, Modifiers::NONE);
    assert!(meta_aufrufe(&l).is_empty(), "Dialog offen");

    // Texteingabe: dieselbe Sperre im Tasten-Kontext.
    let kc = KeyContext {
        text_input: true,
        single_keys_enabled: true,
        tile_focused: true,
        view: Scope::Library,
        ..KeyContext::default()
    };
    let drei = KeyEvent {
        key: EdKey::Num3,
        pressed: true,
        repeat: false,
        mods: Mods::default(),
    };
    assert_eq!(key_action(&drei, &kc), None);
}

#[test]
fn fokus_auf_steuerelement_kein_befehl() {
    let mut l = bibliothek(10);
    fokus(&mut l, 2);
    // Fokus auf die Checkbox der aktiven Kachel (Tab).
    l.taste(Key::Tab, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(ids::image_select(ImageId(2))));
    let vorher = l.a().dispatch_log().len();
    l.taste(Key::Num3, Modifiers::NONE);
    l.taste(Key::Enter, Modifiers::NONE);
    let neu: Vec<&str> = l.a().dispatch_log()[vorher..].to_vec();
    for c in [
        cmd::LIBRARY_RATE_3,
        cmd::LIBRARY_OPEN_EDITOR,
        cmd::LIBRARY_LOUPE_OPEN,
        cmd::LIBRARY_TOGGLE_SELECT,
    ] {
        assert!(!neu.contains(&c), "{c} bei Fokus auf der Checkbox");
    }
    assert!(meta_aufrufe(&l).is_empty());
    // Knopf „Bearbeiten“ fokussiert: Leertaste ist kein Auswahlbefehl.
    for _ in 0..12 {
        if l.fokus_id() == Some(ids::image_edit(ImageId(2))) {
            break;
        }
        l.taste(Key::Tab, Modifiers::NONE);
    }
    assert_eq!(l.fokus_id(), Some(ids::image_edit(ImageId(2))));
    let vorher = l.a().dispatch_log().len();
    l.taste(Key::Space, Modifiers::NONE);
    assert!(!l.a().dispatch_log()[vorher..].contains(&cmd::LIBRARY_TOGGLE_SELECT));
    // Der Tasten-Kontext kennt den Kachel-Fokus nur fuer die Kachel selbst.
    let flags = l.a().app_flags(&l.h.ctx);
    let kc = input::context_from(&l.h.ctx, &flags);
    assert!(!kc.tile_focused);
}

#[test]
fn meta_tasten_wirken_auf_fokus_nicht_auswahl() {
    let mut l = bibliothek(10);
    l.klick_kachel(5, Modifiers::COMMAND);
    l.klick_kachel(6, Modifiers::COMMAND);
    fokus(&mut l, 2);
    assert_eq!(l.a().library().selection().ids(), vec![5, 6]);
    l.taste(Key::Num4, Modifiers::NONE);
    assert_eq!(meta_aufrufe(&l), vec![(vec![ImageId(2)], bewertung(4))]);
    assert_eq!(
        l.a().library().rows.peek(ImageId(5)).unwrap().meta.rating,
        0
    );
}

#[test]
fn optimistisch_und_fehler_rollback() {
    let mut l = bibliothek(10);
    fokus(&mut l, 2);
    l.taste(Key::Num3, Modifiers::NONE);
    assert_eq!(
        l.a().library().rows.peek(ImageId(2)).unwrap().meta.rating,
        3
    );
    let req = l
        .fake
        .calls()
        .into_iter()
        .find_map(|c| match c {
            Call::SetMeta(_, _, r) => Some(r),
            _ => None,
        })
        .unwrap();
    l.fake.push(CatalogEvent::MetaDone {
        req,
        result: Err("Kein Platz auf dem Datenträger.".into()),
    });
    l.laufen(2);
    assert_eq!(
        l.a().library().rows.peek(ImageId(2)).unwrap().meta.rating,
        0
    );
    let text = "Änderung nicht gespeichert: Kein Platz auf dem Datenträger.";
    assert_eq!(l.text(ids::LIBRARY_ERROR), text);
    assert_eq!(
        by_test_id(&l.h, ids::LIBRARY_ERROR).accesskit_node().role(),
        Role::Alert
    );
    assert_eq!(l.a().library().announcement(), text);
}

#[test]
fn sticky_bleibt_nach_bewertung() {
    let mut z = HashMap::new();
    for id in 1..=5 {
        let mut r = zeile(id);
        r.meta.rating = 3;
        z.insert(id, r);
    }
    let mut l = bibliothek_mit(
        5,
        Aufbau {
            einstellungen: Box::new(|s| s.library.filter.min_rating = 3),
            zeilen: z,
            ..Aufbau::default()
        },
    );
    fokus(&mut l, 2);
    l.taste(Key::Num1, Modifiers::NONE);
    l.laufen(2);
    assert!(l.gibt(&ids::image_tile(ImageId(2))), "bleibt sichtbar");
    assert_eq!(
        l.a().library().rows.peek(ImageId(2)).unwrap().meta.rating,
        1
    );
    // Die naechste Neuabfrage (Import) traegt das Bild als Sticky.
    l.fake.push(CatalogEvent::ImagesAdded);
    l.spaeter(600);
    let q = l
        .fake
        .calls()
        .into_iter()
        .rev()
        .find_map(|c| match c {
            Call::Query(q, _) => Some(q),
            _ => None,
        })
        .unwrap();
    assert_eq!(q.filter.min_rating, 3);
    assert_eq!(q.sticky, vec![ImageId(2)]);
}

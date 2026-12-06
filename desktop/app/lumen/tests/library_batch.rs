//! Stapelleiste der Bibliothek (Plan N6 Task 15, Web `Library.tsx`
//! `batch-meta`).

mod common;

use std::collections::HashMap;

use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek, bibliothek_mit, zeile};
use egui::{Key, Modifiers};
use lumen::events::AppEvent;
use lumen::ui::ids;
use lumen_catalog::ImageId;
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMetaPatch};

/// Bilder 1..=n per Strg+Klick auswaehlen.
fn waehle(l: &mut L, ids_: &[i64]) {
    for id in ids_ {
        l.klick_kachel(*id, Modifiers::CTRL);
    }
}

fn letzte_meta(l: &L) -> (Vec<ImageId>, ImageMetaPatch) {
    l.fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::SetMeta(i, p, _) => Some((i.clone(), *p)),
            _ => None,
        })
        .expect("kein SetMeta")
}

#[test]
fn stapel_sterne_label_flag() {
    let mut l = bibliothek(14);
    assert!(!l.gibt(ids::BATCH_META), "ohne Auswahl keine Leiste");
    waehle(&mut l, &(1..=12).collect::<Vec<_>>());
    assert!(l.gibt(ids::BATCH_META));
    assert_eq!(l.text(ids::BATCH_META), "Auswahl (12) bewerten");
    l.klick_id(&ids::meta_star(ids::BATCH_PREFIX, 4));
    let (i, p) = letzte_meta(&l);
    assert_eq!(i.len(), 12);
    assert_eq!(p.rating, Some(4));
    assert!(l.ansage().starts_with("12 Bilder: "), "{}", l.ansage());
    l.klick_id(&ids::meta_pick(ids::BATCH_PREFIX));
    assert_eq!(letzte_meta(&l).1.flag, Some(ImageFlag::Pick));
    l.klick_id(&ids::meta_label(ids::BATCH_PREFIX));
    assert_eq!(
        l.text(&ids::meta_label(ids::BATCH_PREFIX)),
        "Farblabel für Auswahl"
    );
    l.klick_id(&ids::meta_label_option(
        ids::BATCH_PREFIX,
        Some(ColorLabel::Green),
    ));
    assert_eq!(letzte_meta(&l).1.color_label, Some(Some(ColorLabel::Green)));
    l.klick_id(&ids::meta_star(ids::BATCH_PREFIX, 0));
    assert_eq!(letzte_meta(&l).1.rating, Some(0));
    l.klick_id(&ids::meta_unflag(ids::BATCH_PREFIX));
    assert_eq!(letzte_meta(&l).1.flag, Some(ImageFlag::None));
}

#[test]
fn gemischt_nichts_gedrueckt() {
    let mut zeilen = HashMap::new();
    let mut a = zeile(1);
    a.meta.rating = 3;
    a.meta.flag = ImageFlag::Pick;
    let mut b = zeile(2);
    b.meta.rating = 5;
    b.meta.flag = ImageFlag::Pick;
    zeilen.insert(1, a);
    zeilen.insert(2, b);
    let mut l = bibliothek_mit(
        3,
        Aufbau {
            zeilen,
            ..Aufbau::default()
        },
    );
    waehle(&mut l, &[1, 2]);
    for n in 1..=5 {
        assert!(
            !l.gedrueckt(&ids::meta_star(ids::BATCH_PREFIX, n)),
            "Stern {n} gemischt"
        );
    }
    // Gleiche Markierung: gedrueckt.
    assert!(l.gedrueckt(&ids::meta_pick(ids::BATCH_PREFIX)));
    assert!(!l.gedrueckt(&ids::meta_reject(ids::BATCH_PREFIX)));
}

#[test]
fn auswahl_aufheben() {
    let mut l = bibliothek(4);
    waehle(&mut l, &[1, 3]);
    l.klick_id(ids::BATCH_CLEAR_SELECTION);
    assert!(l.a().library().selection().is_empty());
    assert!(!l.gibt(ids::BATCH_META));
    assert_eq!(l.ansage(), "Auswahl aufgehoben");
}

#[test]
fn selection_changed_entprellt_100ms() {
    let mut l = bibliothek(4);
    l.app().events();
    waehle(&mut l, &[1, 2, 3]);
    l.spaeter(50);
    let frueh: Vec<AppEvent> = l.app().events();
    assert!(
        !frueh
            .iter()
            .any(|e| matches!(e, AppEvent::SelectionChanged { .. })),
        "vor 100 ms nichts"
    );
    l.spaeter(120);
    let spaet: Vec<AppEvent> = l.app().events();
    let n: Vec<usize> = spaet
        .iter()
        .filter_map(|e| match e {
            AppEvent::SelectionChanged { count, .. } => Some(*count),
            _ => None,
        })
        .collect();
    assert_eq!(n, vec![3], "ein Ereignis mit dem Endstand");
}

#[test]
fn esc_aus_stapelleiste_hebt_auswahl_auf() {
    let mut l = bibliothek(4);
    waehle(&mut l, &[2, 4]);
    // Fokus in der Stapelleiste.
    l.klick_id(&ids::meta_star(ids::BATCH_PREFIX, 2));
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(l.a().library().selection().is_empty());
    assert!(!l.gibt(ids::BATCH_META));
}

#[test]
fn stapel_entfernen_bestaetigung() {
    let mut l = bibliothek(5);
    waehle(&mut l, &[1, 2, 5]);
    l.app().dispatch("builtin.library.remove_selected");
    l.laufen(1);
    assert!(l.gibt(ids::REMOVE_SELECTED_DIALOG));
    assert!(l.hat_text("3 Bilder aus dem Katalog entfernen?"));
    // Abbrechen laesst alles stehen.
    l.klick_id(ids::REMOVE_SELECTED_CANCEL);
    assert!(!l.gibt(ids::REMOVE_SELECTED_DIALOG));
    assert_eq!(l.fake.count(|c| matches!(c, Call::RemoveImages(..))), 0);
    l.app().dispatch("builtin.library.remove_selected");
    l.laufen(1);
    l.klick_id(ids::REMOVE_SELECTED_CONFIRM);
    let entfernt = l
        .fake
        .calls()
        .iter()
        .find_map(|c| match c {
            Call::RemoveImages(i, _) => Some(i.clone()),
            _ => None,
        })
        .expect("RemoveImages");
    let mut e: Vec<i64> = entfernt.iter().map(|i| i.0).collect();
    e.sort();
    assert_eq!(e, vec![1, 2, 5]);
    assert!(l.a().library().selection().is_empty());
}

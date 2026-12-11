//! Listenansicht der Bibliothek (Plan N6 Task 14, Spec „Liste“, Web
//! `LibraryList.tsx`): Zeileninhalt, `format_size`, Tasten nur vertikal,
//! Steuerelemente immer in der Tab-Reihenfolge, Abzeichen unter der Zeile.

mod common;

use std::collections::{BTreeSet, HashMap};

use common::TempDir;
use common::by_test_id;
use common::library::{Aufbau, L, bibliothek_mit, thumb_cache, zeile};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::NodeT;
use lumen::library::list::{format_date, format_size};
use lumen::ui::ids;
use lumen_catalog::{ImageId, ThumbKind};
use lumen_core::library::view_prefs::LibraryView;

fn liste(n: i64, zeilen: HashMap<i64, lumen_catalog::schema::ImageRow>) -> L {
    bibliothek_mit(
        n,
        Aufbau {
            einstellungen: Box::new(|s| s.library.view = LibraryView::List),
            zeilen,
            ..Aufbau::default()
        },
    )
}

fn zeile_id(id: i64) -> String {
    ids::image_row(ImageId(id))
}

fn fokus(l: &mut L, id: i64) {
    let r = by_test_id(&l.h, &zeile_id(id)).rect();
    // Links in der Zeile, auf dem Dateinamen (kein Steuerelement).
    let p = egui::pos2(r.min.x + 120.0, r.center().y);
    l.klick_mit(p, Modifiers::NONE, false);
    assert_eq!(l.fokus_id(), Some(zeile_id(id)), "Zeile {id} fokussiert");
}

#[test]
fn zeile_inhalt_und_format_size() {
    assert_eq!(format_size(None), "—");
    assert_eq!(format_size(Some(0)), "0.0 B");
    assert_eq!(format_size(Some(1_023)), "1023 B");
    assert_eq!(format_size(Some(1_536)), "1.5 KB");
    assert_eq!(format_size(Some(10_240)), "10 KB");
    assert_eq!(format_size(Some(5 * 1024 * 1024 * 1024)), "5.0 GB");
    assert_eq!(format_size(Some(2_048 * 1024 * 1024 * 1024)), "2048 GB");
    // 04.12.2026 14:31 (naive Sekunden seit 1970 wie `captured_at`).
    assert_eq!(format_date(Some(1_796_394_660)), "04.12.2026 14:31");
    assert_eq!(format_date(None), "—");

    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.file_name = "DSC_0001.NEF".into();
    r.format = Some("raw:nef".into());
    r.size = 25 * 1024 * 1024;
    r.captured_at = Some(1_796_394_660);
    r.make = Some("NIKON CORPORATION".into());
    r.model = Some("NIKON Z 6_3".into());
    r.lens = Some("NIKKOR Z 24-70mm f/4 S".into());
    r.iso = Some(800);
    r.f_number = Some(5.6);
    r.exposure_time = Some("1/250".into());
    r.compression = Some("lossless".into());
    z.insert(1, r);
    let l = liste(3, z);
    assert!(l.gibt(ids::IMAGE_LIST));
    assert!(!l.gibt(ids::IMAGE_GRID));
    let row_id = zeile_id(1);
    let row = by_test_id(&l.h, &row_id);
    assert_eq!(row.accesskit_node().role(), Role::Group);
    assert_eq!(
        row.accesskit_node().label().as_deref(),
        Some("DSC_0001.NEF, Keine Sterne")
    );
    let texte = l.texte_in(&zeile_id(1));
    for t in [
        "DSC_0001.NEF",
        "25 MB · RAW",
        "04.12.2026 14:31",
        "NIKON Z 6_3",
        "NIKKOR Z 24-70mm f/4 S",
        "ISO 800 · f/5.6 · 1/250 s",
        "Verlustfrei komprimiert",
        "Im Editor öffnen",
    ] {
        assert!(texte.iter().any(|x| x == t), "{t:?} fehlt in {texte:?}");
    }
    assert!(l.gibt(&ids::image_select(ImageId(1))));
    assert!(l.gibt(&ids::meta_star("row-1", 1)));
    assert!(l.gibt(&ids::meta_pick("row-1")));
    assert!(l.gibt(&ids::meta_label("row-1")));
    assert!(l.gibt(&ids::image_delete(ImageId(1))));
}

#[test]
fn listen_tasten_nur_vertikal() {
    let mut l = liste(10, HashMap::new());
    fokus(&mut l, 3);
    l.taste(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(zeile_id(3)), "Rechts bewegt nicht");
    l.taste(Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(zeile_id(3)), "Links bewegt nicht");
    l.taste(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(zeile_id(4)));
    l.taste(Key::ArrowUp, Modifiers::NONE);
    l.taste(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(zeile_id(2)));
    l.taste(Key::End, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(zeile_id(10)));
    // Liste: Hoch/Runter ohne Positionsansage, Pos1/Ende mit.
    assert_eq!(l.a().library().announcement(), "Bild 10 von 10");
    l.taste(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(l.a().library().announcement(), "Bild 10 von 10");
    l.taste(Key::Home, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(zeile_id(1)));
    // Leertaste schaltet die Auswahl der Zeile um.
    l.taste(Key::Space, Modifiers::NONE);
    assert!(l.a().library().selection().contains(1));
}

#[test]
fn steuerelemente_immer_tabbar() {
    let mut l = liste(5, HashMap::new());
    fokus(&mut l, 1);
    let mut gesehen = Vec::new();
    for _ in 0..60 {
        l.taste(Key::Tab, Modifiers::NONE);
        if let Some(f) = l.fokus_id() {
            gesehen.push(f);
        }
    }
    // Steuerelemente nicht aktiver Zeilen sind erreichbar, die Zeilen selbst
    // nur die aktive (Roving Fokus).
    for id in [2, 4] {
        assert!(
            gesehen.contains(&ids::image_select(ImageId(id))),
            "Checkbox {id}: {gesehen:?}"
        );
        assert!(gesehen.contains(&ids::meta_star(&format!("row-{id}"), 3)));
        assert!(gesehen.contains(&ids::image_edit(ImageId(id))));
    }
    let zeilen: BTreeSet<&String> = gesehen
        .iter()
        .filter(|f| f.starts_with("image-row-"))
        .collect();
    assert!(zeilen.len() <= 1, "nur eine Zeile als Tab-Halt: {zeilen:?}");
}

#[test]
fn stale_unter_zeile() {
    let d = TempDir::new("t14-liste-stale");
    let db = thumb_cache(&d, &[(2, ThumbKind::Developed, Some([9; 32]))]);
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.edit_hash = Some([7; 32]);
    z.insert(2, r);
    let mut l = bibliothek_mit(
        3,
        Aufbau {
            einstellungen: Box::new(|s| s.library.view = LibraryView::List),
            zeilen: z,
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    l.warte("Vorschau 2", |l| {
        l.a().library().textures.get(ImageId(2)).is_some()
    });
    let stale = by_test_id(&l.h, &ids::image_stale(ImageId(2))).rect();
    let name = l.text_rect(&zeile_id(2), "b2.jpg");
    assert_eq!(l.text(&ids::image_stale(ImageId(2))), "Vorschau veraltet");
    assert!(stale.min.y >= name.max.y - 0.5, "unter dem Namen");
    assert!(!l.gibt(&ids::image_stale(ImageId(1))));
}

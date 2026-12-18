//! Raster der Bibliothek (Plan N6 Task 14, Spec „Raster“, „Auswahl und
//! Stapelleiste“, „Barrierefreiheit und Test-IDs“): Virtualisierung, Roving
//! Fokus, Pfeiltasten wie `next_grid_index`, erweiterte Auswahl (O3 = b),
//! Abzeichen, Scroll-Anker (A60) und Neuabfrage-Takt, gegen `FakeCatalog`
//! mit bis zu 10 000 synthetischen Zeilen.

mod common;

use std::collections::{BTreeSet, HashMap};

use common::TempDir;
use common::by_test_id;
use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek, bibliothek_mit, thumb_cache, zeile};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, vec2};
use egui_kittest::kittest::NodeT;
use lumen::library::anchor::anchor_offset;
use lumen::library::navigation::position_text;
use lumen::library::tile::{BadgeKind, badge_colors, contrast_ratio};
use lumen::strings;
use lumen::ui::ids;
use lumen_catalog::schema::{MetaState, SidecarState};
use lumen_catalog::{CatalogEvent, ImageId, ThumbKind};
use lumen_core::editor::keys::cmd;
use lumen_core::library::meta::{ImageFlag, ImageMeta};

fn kachel(id: i64) -> String {
    ids::image_tile(ImageId(id))
}

fn spalten(l: &L) -> usize {
    l.a().library().layout().expect("Raster gezeichnet").cols
}

/// Kachel `id` fokussieren (Klick auf die Bildflaeche).
fn fokus(l: &mut L, id: i64) {
    l.klick_kachel(id, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(id)), "Kachel {id} fokussiert");
}

/// Knoten mit Fokus-Aktion (Tab-Halt).
fn fokussierbar(n: &egui_kittest::Node<'_>) -> bool {
    n.accesskit_node()
        .data()
        .supports_action(egui::accesskit::Action::Focus)
}

fn ids_von(l: &L) -> Vec<i64> {
    l.a().library().ids().iter().map(|i| i.0).collect()
}

#[test]
fn nur_sichtbare_im_baum() {
    let l = bibliothek(10_000);
    let n = l.zaehle("image-tile-");
    assert!(n > 0, "keine Kachel");
    assert!(n < 100, "{n} Kacheln im Baum, erwartet nur die sichtbaren");
    assert!(l.gibt(ids::IMAGE_GRID));
    let g = by_test_id(&l.h, ids::IMAGE_GRID);
    assert_eq!(g.accesskit_node().role(), Role::List);
    assert_eq!(
        g.accesskit_node().label().as_deref(),
        Some(strings::LIBRARY_GRID_LABEL)
    );
    assert_eq!(strings::LIBRARY_GRID_LABEL, "Bilder");
    // Seitenabrufe zu hoechstens 256 IDs, nur aus `logic()`.
    for c in l.fake.calls() {
        if let Call::FetchRows(ids, _) = c {
            assert!(ids.len() <= 256, "Seite mit {} IDs", ids.len());
        }
    }
    assert!(l.fake.count(|c| matches!(c, Call::Prioritize(_))) >= 1);
}

/// Manuel 2026-12-09 (1A): Phase 2 bekommt die sichtbaren Kacheln zuerst,
/// danach den Vorlauf (ein Bildschirm darunter, dann darueber), damit die
/// naechsten Kacheln vor dem Scrollen fertig werden.
#[test]
fn vorrang_sichtbare_dann_vorlauf() {
    let l = bibliothek(10_000);
    let sicht: Vec<ImageId> = l.a().library().visible().to_vec();
    assert!(!sicht.is_empty());
    let letzte = l
        .fake
        .calls()
        .into_iter()
        .rev()
        .find_map(|c| match c {
            Call::Prioritize(v) => Some(v),
            _ => None,
        })
        .expect("prioritize");
    assert_eq!(letzte[..sicht.len()], sicht[..]);
    let alle = l.a().library().ids();
    let i = alle
        .iter()
        .position(|x| Some(x) == sicht.last())
        .expect("sichtbar in der Liste");
    assert_eq!(letzte.get(sicht.len()), alle.get(i + 1), "Vorlauf danach");
    assert!(letzte.len() >= 2 * sicht.len(), "{} IDs", letzte.len());
}

#[test]
fn roving_tab_nur_aktive_kachel() {
    let mut l = bibliothek(40);
    fokus(&mut l, 3);
    let mut gesehen = Vec::new();
    for _ in 0..40 {
        l.taste(Key::Tab, Modifiers::NONE);
        if let Some(f) = l.fokus_id() {
            gesehen.push(f);
        }
    }
    let kachel_ids: BTreeSet<&String> = gesehen
        .iter()
        .filter(|f| f.starts_with("image-tile-"))
        .collect();
    assert_eq!(
        kachel_ids.into_iter().collect::<Vec<_>>(),
        vec![&kachel(3)],
        "Tab erreicht genau eine Kachel: {gesehen:?}"
    );
    for f in &gesehen {
        for praefix in ["tile-", "image-select-", "image-edit-", "image-delete-"] {
            if let Some(rest) = f.strip_prefix(praefix) {
                assert!(
                    rest.starts_with("3-") || rest == "3",
                    "{f} gehoert nicht zur aktiven"
                );
            }
        }
    }
    assert!(gesehen.contains(&ids::image_select(ImageId(3))));
    assert!(gesehen.contains(&ids::meta_star("tile-3", 1)));
    assert!(gesehen.contains(&ids::image_edit(ImageId(3))));
}

#[test]
fn pfeiltasten_alle_faelle() {
    let mut l = bibliothek(20);
    let cols = spalten(&l);
    assert!(cols >= 3, "Testfenster braucht mehrere Spalten, war {cols}");
    let n = 20usize;
    let id_bei = |i: usize| (i + 1) as i64;
    // Rechts ueber die Zeilengrenze.
    fokus(&mut l, id_bei(cols - 1));
    l.taste(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(id_bei(cols))));
    // Links zurueck ueber die Zeilengrenze.
    l.taste(Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(id_bei(cols - 1))));
    // Links bei 0 bleibt (geklemmt).
    fokus(&mut l, 1);
    l.taste(Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(1)));
    // Hoch in Zeile 0 bleibt.
    l.taste(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(1)));
    // Runter um eine Zeile.
    l.taste(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(id_bei(cols))));
    // Ende → letzte, Rechts bei der letzten bleibt.
    l.taste(Key::End, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(id_bei(n - 1))));
    l.taste(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(id_bei(n - 1))));
    // Runter ohne Ziel bleibt.
    l.taste(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(id_bei(n - 1))));
    // Pos1 → 0.
    l.taste(Key::Home, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(1)));
    // Strg/Alt + Pfeil: keine Raster-Navigation.
    l.taste(Key::ArrowRight, Modifiers::ALT);
    assert_eq!(l.a().library().active(), Some(ImageId(1)));
}

#[test]
fn ziel_ausserhalb_scrollt_dann_fokus() {
    let mut l = bibliothek(10_000);
    fokus(&mut l, 1);
    assert!(!l.gibt(&kachel(10_000)), "letzte Kachel nicht gezeichnet");
    l.taste(Key::End, Modifiers::NONE);
    l.laufen(3);
    assert!(l.gibt(&kachel(10_000)), "nach dem Scrollen gezeichnet");
    assert_eq!(l.fokus_id(), Some(kachel(10_000)));
    assert!(l.a().library().scroll_offset() > 1000.0);
}

#[test]
fn egui_pfeilnavigation_gesperrt() {
    let mut l = bibliothek(20);
    fokus(&mut l, 2);
    // Ohne `raw_input_hook`: egui sieht die Pfeile direkt, der Fokus darf
    // nicht auf einen Knopf springen (Fokus-Sperre der Kachel).
    for key in [
        Key::ArrowDown,
        Key::ArrowRight,
        Key::ArrowUp,
        Key::ArrowLeft,
    ] {
        l.h.input_mut().events.push(Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        l.step();
        l.step();
        assert_eq!(l.fokus_id(), Some(kachel(2)), "nach {key:?}");
    }
    // Mit Hook: die Navigation macht allein `next_grid_index`.
    l.taste(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(l.fokus_id(), Some(kachel(3)));
}

#[test]
fn aktive_verschwindet_index_0() {
    let mut l = bibliothek(10);
    fokus(&mut l, 5);
    assert_eq!(l.a().library().active(), Some(ImageId(5)));
    // Neuabfrage ohne Bild 5 (z. B. weggefiltert).
    l.app().library_requery();
    l.antworte_query(vec![ImageId(2), ImageId(3), ImageId(4), ImageId(6)]);
    l.laufen(2);
    assert_eq!(l.a().library().active(), Some(ImageId(2)), "Index 0 aktiv");
    let n_id = kachel(2);
    let n = by_test_id(&l.h, &n_id);
    assert!(fokussierbar(&n), "Tab-Halt auf Index 0");
    assert!(!fokussierbar(&by_test_id(&l.h, &kachel(3))));
}

#[test]
fn klick_strg_umschalt() {
    let mut l = bibliothek(20);
    // Klick: aktiv + Fokus, Auswahl unveraendert.
    l.klick_kachel(2, Modifiers::NONE);
    assert_eq!(l.a().library().active(), Some(ImageId(2)));
    assert!(l.a().library().selection().is_empty());
    // Strg+Klick schaltet um und macht aktiv.
    l.klick_kachel(4, Modifiers::COMMAND);
    assert_eq!(l.a().library().selection().ids(), vec![4]);
    assert_eq!(l.a().library().active(), Some(ImageId(4)));
    l.klick_kachel(4, Modifiers::COMMAND);
    assert!(l.a().library().selection().is_empty());
    // Umschalt+Klick: Bereich vom Anker (4) bis 7, ersetzt die Auswahl.
    l.klick_kachel(9, Modifiers::COMMAND);
    l.klick_kachel(4, Modifiers::NONE);
    l.klick_kachel(7, Modifiers::SHIFT);
    assert_eq!(l.a().library().selection().ids(), vec![4, 5, 6, 7]);
    assert_eq!(l.a().library().active(), Some(ImageId(7)));
    // Spec „Auswahl und Stapelleiste“: Ansage nach Bereichsauswahl.
    assert_eq!(l.a().library().announcement(), "4 Bilder ausgewählt");
    assert_eq!(l.text(ids::LIBRARY_ANNOUNCE), "4 Bilder ausgewählt");
    // Rueckwaerts vom selben Anker.
    l.klick_kachel(2, Modifiers::SHIFT);
    assert_eq!(l.a().library().selection().ids(), vec![2, 3, 4]);
    assert_eq!(l.a().library().announcement(), "3 Bilder ausgewählt");
    // Checkbox schaltet um.
    l.klick_id(&ids::image_select(ImageId(10)));
    assert!(l.a().library().selection().contains(10));
    let cb_id = ids::image_select(ImageId(10));
    let cb = by_test_id(&l.h, &cb_id);
    assert_eq!(cb.accesskit_node().role(), Role::CheckBox);
    assert_eq!(
        cb.accesskit_node().label().as_deref(),
        Some("„b10.jpg“ auswählen")
    );
    assert_eq!(
        by_test_id(&l.h, &kachel(10)).accesskit_node().is_selected(),
        Some(true)
    );
}

#[test]
fn umschalt_pfeil_bereich() {
    let mut l = bibliothek(20);
    let cols = spalten(&l);
    fokus(&mut l, 3);
    l.taste(Key::ArrowRight, Modifiers::SHIFT);
    l.taste(Key::ArrowRight, Modifiers::SHIFT);
    assert_eq!(l.a().library().selection().ids(), vec![3, 4, 5]);
    assert_eq!(l.fokus_id(), Some(kachel(5)));
    // Links/Rechts: keine Positionsansage, nur die Auswahl (Ruling Task 14).
    assert_eq!(l.a().library().announcement(), "3 Bilder ausgewählt");
    l.taste(Key::ArrowDown, Modifiers::SHIFT);
    let bis = 5 + cols as i64;
    assert_eq!(
        l.a().library().selection().ids(),
        (3..=bis).collect::<Vec<_>>()
    );
    // Grosser Sprung: Position zuerst, dann die Auswahl.
    let i = ids_von(&l).iter().position(|x| *x == bis).expect("Ziel");
    assert_eq!(
        l.a().library().announcement(),
        format!("{}, {} Bilder ausgewählt", position_text(i, 20), bis - 2)
    );
    l.taste(Key::Home, Modifiers::SHIFT);
    assert_eq!(l.a().library().selection().ids(), vec![1, 2, 3]);
    assert_eq!(
        l.a().library().announcement(),
        "Bild 1 von 20, 3 Bilder ausgewählt"
    );
    assert_eq!(
        l.text(ids::LIBRARY_ANNOUNCE),
        "Bild 1 von 20, 3 Bilder ausgewählt"
    );
}

#[test]
fn strg_a_alle_sichtbaren_mit_ansage() {
    let mut l = bibliothek(10_000);
    l.taste(Key::A, Modifiers::COMMAND);
    assert_eq!(l.a().library().selection().len(), 10_000);
    assert_eq!(l.a().library().announcement(), "10000 Bilder ausgewählt");
    assert_eq!(l.text(ids::LIBRARY_ANNOUNCE), "10000 Bilder ausgewählt");
    assert_eq!(
        by_test_id(&l.h, ids::LIBRARY_ANNOUNCE)
            .accesskit_node()
            .live(),
        egui::accesskit::Live::Polite
    );
    assert!(l.a().dispatch_log().contains(&cmd::LIBRARY_SELECT_ALL));
}

#[test]
fn esc_menue_dann_auswahl() {
    let mut l = bibliothek(20);
    l.klick_kachel(4, Modifiers::COMMAND);
    l.klick_kachel(5, Modifiers::COMMAND);
    assert_eq!(l.a().library().selection().len(), 2);
    // Farblabel-Menue der aktiven Kachel oeffnen.
    l.klick_id(&ids::meta_label("tile-5"));
    assert!(l.gibt(&ids::meta_label_menu("tile-5")));
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.gibt(&ids::meta_label_menu("tile-5")), "Menue zu");
    assert_eq!(l.a().library().selection().len(), 2, "Auswahl bleibt");
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(l.a().library().selection().is_empty(), "Auswahl aufgehoben");
}

#[test]
fn doppelklick_oeffnet_editor_befehl() {
    let mut l = bibliothek(20);
    // Seit N7 Task 4 oeffnet der Doppelklick die Lupe (Spec „Lupe“), der
    // Editor kommt ueber den Knopf „Bearbeiten“.
    l.klick_id(&ids::image_edit(ImageId(6)));
    assert!(l.a().dispatch_log().contains(&cmd::LIBRARY_OPEN_EDITOR));
    // Seit Task 16 oeffnet `logic()` den Wunsch sofort im Editor.
    assert_eq!(l.a().library().open_request(), None);
    assert_eq!(l.a().session().and_then(|s| s.image_id), Some(ImageId(6)));
    assert_eq!(l.a().view(), lumen::view::View::Editor);
    l.app().dispatch(cmd::VIEW_LIBRARY);
    l.laufen(2);
    // Knopf „Bearbeiten“ ebenso (Name nennt die Datei).
    assert_eq!(
        l.text(&ids::image_edit(ImageId(8))),
        "„b8.jpg“ im Editor öffnen"
    );
    l.klick_id(&ids::image_edit(ImageId(8)));
    assert_eq!(l.a().session().and_then(|s| s.image_id), Some(ImageId(8)));
}

fn zustaende() -> HashMap<i64, lumen_catalog::schema::ImageRow> {
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.missing = true;
    z.insert(1, r);
    let mut r = zeile(2);
    r.offline = true;
    z.insert(2, r);
    let mut r = zeile(3);
    r.edit_hash = Some([8; 32]);
    z.insert(3, r);
    let mut r = zeile(4);
    r.sidecar_state = SidecarState::Newer;
    z.insert(4, r);
    let mut r = zeile(5);
    r.sidecar_state = SidecarState::Unreadable;
    z.insert(5, r);
    let mut r = zeile(6);
    r.format = Some("unknown".into());
    z.insert(6, r);
    let mut r = zeile(7);
    r.meta_state = MetaState::Failed;
    z.insert(7, r);
    let mut r = zeile(8);
    r.meta_state = MetaState::Pending;
    z.insert(8, r);
    z
}

#[test]
fn abzeichen_je_zustand() {
    let d = TempDir::new("t14-abzeichen");
    let db = thumb_cache(&d, &[(3, ThumbKind::Developed, Some([9; 32]))]);
    let mut l = bibliothek_mit(
        12,
        Aufbau {
            zeilen: zustaende(),
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    l.warte("Vorschau 3", |l| {
        l.a().library().textures.get(ImageId(3)).is_some()
    });
    let erwartet = [
        (ids::image_missing(ImageId(1)), "Fehlt"),
        (ids::image_offline(ImageId(2)), "Offline"),
        (ids::image_stale(ImageId(3)), "Vorschau veraltet"),
        (
            ids::image_sidecar(ImageId(4)),
            "Bearbeitung aus neuerer Version",
        ),
        (ids::image_sidecar(ImageId(5)), "Bearbeitung nicht lesbar"),
        (ids::image_error(ImageId(6)), "Format nicht erkannt"),
        (ids::image_error(ImageId(7)), "Datei nicht lesbar"),
        (ids::image_meta_pending(ImageId(8)), "Metadaten folgen"),
    ];
    for (id, text) in &erwartet {
        assert_eq!(l.text(id), *text, "{id}");
    }
    // Ohne Zustand keine Abzeichen; Platzhalter mit Formatkuerzel.
    for praefix in [
        "image-missing-9",
        "image-offline-9",
        "image-stale-9",
        "image-sidecar-9",
        "image-error-9",
        "image-meta-pending-9",
    ] {
        assert!(!l.gibt(praefix), "{praefix}");
    }
    assert_eq!(l.text(&ids::image_thumb_placeholder(ImageId(9))), "JPG");
    assert!(l.gibt(&ids::image_thumb(ImageId(3))));
    assert!(!l.gibt(&ids::image_thumb_placeholder(ImageId(3))));
}

#[test]
fn abgelehnt_graustufen_textur() {
    let d = TempDir::new("t14-grau");
    let db = thumb_cache(
        &d,
        &[
            (1, ThumbKind::Embedded, None),
            (2, ThumbKind::Embedded, None),
        ],
    );
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.meta.flag = ImageFlag::Reject;
    z.insert(1, r);
    let mut l = bibliothek_mit(
        2,
        Aufbau {
            zeilen: z,
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    l.warte("Vorschaubilder", |l| {
        let t = &l.a().library().textures;
        t.get(ImageId(1)).is_some() && t.get(ImageId(2)).is_some()
    });
    assert!(l.a().library().textures.get(ImageId(1)).unwrap().grey);
    assert!(!l.a().library().textures.get(ImageId(2)).unwrap().grey);
}

/// Manuel 2026-12-11 (G3b = A3): nach einem Sprung sind alle sichtbaren
/// Kacheln schon im ersten Frame, der sie zeigt, angefordert (nicht erst im
/// Frame danach).
#[test]
fn sprung_im_selben_frame_angefordert() {
    // Echte, leere Cache-Datei: jede Anforderung endet entweder noch
    // unterwegs (`loading`) oder mit „fehlt“ (`no_thumb`). Ohne Datei
    // (Fake-Pfad `…-fehlt`) antworten die Lese-Threads „nicht lesbar“
    // (`on_thumb_retry`: weder `loading` noch `no_thumb`), und ob das noch im
    // selben `logic()` abgeholt wird, entschied das Rennen mit
    // `lumen-thumb-io`.
    let d = TempDir::new("t14-sprung");
    let mut l = bibliothek_mit(
        10_000,
        Aufbau {
            thumbs: Some(thumb_cache(&d, &[])),
            ..Aufbau::default()
        },
    );
    let vorher = l.a().library().first_visible();
    l.app().library_scroll_to(50_000.0);
    l.h.step();
    let lib = l.a().library();
    assert_ne!(lib.first_visible(), vorher, "Sprung gezeichnet");
    let unterwegs: BTreeSet<ImageId> = lib.loading_ids().collect();
    let ohne: Vec<ImageId> = lib
        .visible()
        .iter()
        .copied()
        // Leerer Cache: die Lese-Threads antworten „fehlt“ (`no_thumb`),
        // auch das ist eine Anforderung in diesem Frame.
        .filter(|id| {
            lib.textures.get(*id).is_none() && !unterwegs.contains(id) && !lib.no_thumb(*id)
        })
        .collect();
    assert!(ohne.is_empty(), "nicht angefordert: {ohne:?}");
}

#[test]
fn scroll_anker_bei_neuabfrage() {
    let mut l = bibliothek(2_000);
    l.app().library_scroll_to(3_000.0);
    l.laufen(3);
    let vorher_ids = ids_von(&l);
    // Erste sichtbare Kachel als Anker.
    let anker = l.a().library().first_visible().expect("sichtbar");
    let y0 = by_test_id(&l.h, &kachel(anker.0)).rect().min.y;
    // Import fuegt 50 Bilder vorne ein.
    let mut neu: Vec<ImageId> = (5_001..=5_050).map(ImageId).collect();
    neu.extend(vorher_ids.iter().map(|i| ImageId(*i)));
    l.app().library_requery();
    l.antworte_query(neu);
    l.laufen(3);
    let y1 = by_test_id(&l.h, &kachel(anker.0)).rect().min.y;
    assert!((y1 - y0).abs() <= 1.0, "Anker verschoben: {y0} -> {y1}");
}

#[test]
fn anker_rein() {
    let alt: Vec<ImageId> = (1..=100).map(ImageId).collect();
    // Anker 41 (Zeile 10 bei 4 Spalten), Zeile 100 px, Scroll 950.
    let mut neu: Vec<ImageId> = (200..208).map(ImageId).collect();
    neu.extend(alt.iter().copied());
    let s = anchor_offset(&alt, &neu, ImageId(41), 4, 100.0, 950.0);
    assert!((s - 1150.0).abs() < 1e-3, "{s}");
    // Anker faellt heraus: naechste noch vorhandene der alten Liste (42).
    let ohne: Vec<ImageId> = alt.iter().copied().filter(|i| i.0 != 41).collect();
    let s = anchor_offset(&alt, &ohne, ImageId(41), 4, 100.0, 950.0);
    assert!((s - 950.0).abs() < 1e-3, "{s}");
    // Nie negativ.
    let s = anchor_offset(&alt, &alt[40..], ImageId(41), 4, 100.0, 50.0);
    assert!(s >= 0.0);
}

#[test]
fn neuabfrage_wartet_beim_scrollen() {
    let mut l = bibliothek(2_000);
    let vorher = l.fake.count(|c| matches!(c, Call::Query(..)));
    let mitte = by_test_id(&l.h, ids::IMAGE_GRID).rect().center();
    l.schritt(|i| i.events.push(Event::PointerMoved(mitte)));
    // Scrollen alle 100 ms; dazwischen kommt ein Import-Buendel.
    for k in 0..30 {
        l.schritt(|i| {
            i.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -40.0),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            })
        });
        if k == 2 {
            l.fake.push(CatalogEvent::ImagesAdded);
        }
        l.spaeter(100);
        let n = l.fake.count(|c| matches!(c, Call::Query(..))) - vorher;
        // Waehrend gescrollt wird, hoechstens 2 s zurueckgehalten.
        if k < 20 {
            assert_eq!(n, 0, "Neuabfrage beim Scrollen nach {} ms", (k + 1) * 100);
        }
    }
    assert_eq!(
        l.fake.count(|c| matches!(c, Call::Query(..))) - vorher,
        1,
        "nach hoechstens 2 s genau eine Neuabfrage"
    );
}

#[test]
fn neuabfrage_hoechstens_500ms() {
    let mut l = bibliothek(100);
    let vorher = l.fake.count(|c| matches!(c, Call::Query(..)));
    for _ in 0..40 {
        l.fake.push(CatalogEvent::ImagesAdded);
        l.spaeter(50);
    }
    let zeit_letztes = l.uhr_ms();
    for _ in 0..20 {
        l.spaeter(50);
    }
    let anfragen: Vec<u64> = l.query_zeiten().into_iter().skip(vorher).collect();
    assert!(
        anfragen.len() <= 5 && !anfragen.is_empty(),
        "{} Neuabfragen: {anfragen:?}",
        anfragen.len()
    );
    assert!(
        *anfragen.last().unwrap() >= zeit_letztes - 50,
        "letzte Neuabfrage vor dem letzten Ereignis: {anfragen:?}"
    );
}

#[test]
fn raster_schmales_fenster() {
    let tile = lumen_core::library::view_prefs::TILE_MAX;
    let mut l = bibliothek_mit(
        500,
        Aufbau {
            groesse: vec2(50.0, 0.0),
            ppp: 3.0,
            einstellungen: Box::new(move |s| s.library.tile_size = tile),
            ..Aufbau::default()
        },
    );
    l.laufen(3);
    // Hoehe 0 zeichnet trotzdem: genau 1 Spalte, kein Teilen durch 0.
    let lay = l
        .a()
        .library()
        .layout()
        .expect("Raster auch bei Hoehe 0 gezeichnet");
    assert_eq!(lay.cols, 1);
    assert!(lay.row_h.is_finite() && lay.row_h > 0.0, "{lay:?}");
    // Budget = 3 x sichtbare Bytes (Kachel x dpr 3), geklemmt auf das
    // Grund-Budget; nie die Obergrenze durch Ueberlauf.
    let lib = l.a().library();
    let px = u64::from(lumen::catalog_bridge::thumb_io::device_px(tile as f32, 3.0));
    assert_eq!(px, 960);
    let sichtbar = lib.visible().len() as u64;
    assert!(sichtbar <= 2, "{sichtbar} Kacheln sichtbar bei Hoehe 0");
    let erwartet = lumen::catalog_bridge::textures::budget_for(px * px * 4 * sichtbar);
    assert_eq!(lib.textures.budget(), erwartet);
    assert_eq!(
        lib.textures.budget(),
        lumen::catalog_bridge::textures::TEX_BUDGET
    );
    assert!(lib.textures.bytes() <= lib.textures.budget());
    // Wieder gross: Spalten, Scroll-Position und aktive Kachel gueltig.
    l.h.set_size(vec2(1420.0, 760.0));
    l.laufen(3);
    assert!(spalten(&l) > 1);
    let offset = l.a().library().scroll_offset();
    assert!(offset.is_finite() && offset >= 0.0, "Scroll {offset}");
    let aktiv = l.a().library().active().expect("aktive Kachel");
    assert!(
        l.a().library().visible().contains(&aktiv),
        "aktive Kachel {aktiv:?} nicht sichtbar"
    );
    // Ende fokussiert die letzte Kachel.
    fokus(&mut l, aktiv.0);
    l.taste(Key::End, Modifiers::NONE);
    l.laufen(2);
    let letzte = *ids_von(&l).last().expect("Bilder");
    assert_eq!(l.fokus_id(), Some(kachel(letzte)));
    assert_eq!(l.a().library().active(), Some(ImageId(letzte)));
}

/// Spec „Raster“: Kachelhoehe = 4:3-Bildflaeche + 64 px Steuerzeilen, alle
/// Steuerelemente liegen innerhalb der Kachel.
#[test]
fn kachel_hoehe_64_steuerzeilen() {
    let l = bibliothek(20);
    let aktiv = l.a().library().active().expect("aktiv").0;
    let t = by_test_id(&l.h, &kachel(aktiv)).rect();
    let steuer = t.height() - t.width() * 0.75;
    assert!((steuer - 64.0).abs() < 0.5, "Steuerzeilen {steuer} px");
    assert_eq!(lumen::library::grid::CONTROLS_H, 64.0);
    let lay = l.a().library().layout().expect("Raster");
    assert!((lay.row_h - (t.height() + lumen::library::grid::GAP)).abs() < 0.5);
    for id in [
        ids::image_edit(ImageId(aktiv)),
        ids::image_delete(ImageId(aktiv)),
    ] {
        let r = by_test_id(&l.h, &id).rect();
        assert!(r.max.y <= t.max.y + 0.5, "{id} ragt heraus: {r:?} / {t:?}");
    }
}

#[test]
fn positionsansage_nur_grosse_spruenge() {
    assert_eq!(position_text(311, 10_412), "Bild 312 von 10 412");
    assert_eq!(position_text(0, 5), "Bild 1 von 5");
    let mut l = bibliothek(30);
    fokus(&mut l, 2);
    let vorher = l.a().library().announcement().to_owned();
    l.taste(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(l.a().library().announcement(), vorher, "Rechts ohne Ansage");
    l.taste(Key::ArrowDown, Modifiers::NONE);
    let cols = spalten(&l);
    assert_eq!(
        l.a().library().announcement(),
        position_text(2 + cols, 30),
        "Runter springt ueber die Zeile"
    );
    l.taste(Key::End, Modifiers::NONE);
    assert_eq!(l.a().library().announcement(), "Bild 30 von 30");
    l.taste(Key::Home, Modifiers::NONE);
    assert_eq!(l.a().library().announcement(), "Bild 1 von 30");
}

#[test]
fn grid_row_column_count() {
    let l = bibliothek(1_001);
    let cols = spalten(&l);
    let g = by_test_id(&l.h, ids::IMAGE_GRID);
    assert_eq!(
        g.accesskit_node().data().row_count(),
        Some(1_001usize.div_ceil(cols))
    );
    assert_eq!(g.accesskit_node().data().column_count(), Some(cols));
    for i in [0usize, 1, cols] {
        let k_id = kachel(i as i64 + 1);
        let k = by_test_id(&l.h, &k_id);
        assert_eq!(k.accesskit_node().size_of_set(), Some(1_001));
        assert_eq!(k.accesskit_node().position_in_set(), Some(i + 1));
        assert_eq!(k.accesskit_node().role(), Role::Group);
        assert_eq!(
            k.accesskit_node().label().as_deref(),
            Some(format!("b{}.jpg, Keine Sterne", i + 1).as_str())
        );
    }
}

#[test]
fn he_nef_abzeichen() {
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.format = Some("raw:nef".into());
    r.compression = Some("high-efficiency".into());
    z.insert(1, r);
    let mut r = zeile(2);
    r.format = Some("raw:nef".into());
    r.compression = Some("lossless".into());
    z.insert(2, r);
    let mut geprueft = 0;
    for name in ["Nikon_Z6III_HE.NEF", "Nikon_Z6III_HEstar.NEF"] {
        let Some(p) = lumen_raw::testutil::fixture(name) else {
            continue;
        };
        let bytes = std::fs::read(&p).unwrap();
        let c = lumen_raw::nikon_compression(&bytes).expect("Kompression");
        assert!(c.is_high_efficiency(), "{name}: {c:?}");
        let id = 3 + geprueft as i64;
        let mut r = zeile(id);
        r.format = Some("raw:nef".into());
        r.compression = Some(c.wire_name().to_owned());
        z.insert(id, r);
        geprueft += 1;
    }
    let l = bibliothek_mit(
        4,
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    // Rolle Label: egui legt den Namen in `value` (`text` liest beides).
    assert_eq!(
        l.text(&ids::image_compression(ImageId(1))),
        strings::HE_NOTICE,
        "Name = Langtext"
    );
    assert!(!l.gibt(&ids::image_compression(ImageId(2))));
    assert_eq!(l.text(&ids::image_thumb_placeholder(ImageId(1))), "RAW");
    for k in 0..geprueft {
        assert!(l.gibt(&ids::image_compression(ImageId(3 + k as i64))));
    }
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(geprueft, 2, "LUMEN_REQUIRE_FIXTURES: HE-NEF geprueft");
    } else if geprueft < 2 {
        eprintln!("SKIP he_nef_abzeichen Korpus ({geprueft} von 2)");
    }
}

#[test]
fn kachel_hidpi_fordert_1600() {
    let d = TempDir::new("t14-hidpi");
    let db = thumb_cache(&d, &[(1, ThumbKind::Embedded, None)]);
    let mut l = bibliothek_mit(
        3,
        Aufbau {
            ppp: 1.5,
            groesse: vec2(1420.0, 760.0),
            einstellungen: Box::new(|s| s.library.tile_size = 320),
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    l.warte("Vorschau 1", |l| {
        l.a().library().textures.get(ImageId(1)).is_some()
    });
    l.laufen(3);
    assert_eq!(
        l.fake.count(|c| *c == Call::Want1600(ImageId(1))),
        1,
        "genau ein 1600er-Auftrag"
    );
    let t = l.a().library().textures.get(ImageId(1)).unwrap();
    assert!(!t.is_1600, "bis dahin die 400er");
    assert!(l.gibt(&ids::image_thumb(ImageId(1))));
}

#[test]
fn abzeichen_kontrast() {
    for k in BadgeKind::ALL {
        let (fg, bg) = badge_colors(k);
        let c = contrast_ratio(fg, bg);
        assert!(c >= 4.5, "{k:?}: {c:.2}");
    }
    // Probe der Formel: Schwarz auf Weiss = 21.
    assert!((contrast_ratio(egui::Color32::BLACK, egui::Color32::WHITE) - 21.0).abs() < 0.01);
}

#[test]
fn kachel_meta_klick_optimistisch() {
    let mut l = bibliothek(10);
    l.klick_id(&ids::meta_star("tile-4", 3));
    let r = l.a().library().rows.peek(ImageId(4)).unwrap().meta;
    assert_eq!(
        r,
        ImageMeta {
            rating: 3,
            ..ImageMeta::default()
        }
    );
    assert!(
        l.fake
            .count(|c| matches!(c, Call::SetMeta(ids, p, _) if ids == &vec![ImageId(4)] && p.rating == Some(3)))
            == 1
    );
    assert_eq!(l.a().library().announcement(), "3 Sterne");
}

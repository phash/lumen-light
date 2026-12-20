//! Vergleich zweier ausgewaehlter Bilder (Plan N7 Task 7, Spec „Vergleich“,
//! Web `CompareView.tsx`): Knopf `compare-open`, Anzeige-Reihenfolge, IDs je
//! Bild, eigene Bewertung je Bild, keine Einzeltasten, Live-Bild in zwei
//! Lupen-Plaetzen, nie eine Begleitdatei, Esc und Fokus, Umbruch unter 640
//! Punkten, „Bearbeiten“, Ansage-Region im Dialog, Slot „Weitere Aktionen“.
//! Auswahl {7, 3} bei der Ergebnisliste [3, 5, 7].

mod common;

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek_ids, thumb_cache, zeile};
use common::{TempDir, by_test_id};
use egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::loupe::{FakeLoupeOpen, LoupeOpenEvent};
use lumen::render::{RenderError, RenderSlot};
use lumen::ui::ids;
use lumen::ui::library_compare::{COMPARE_STACK_BELOW_PT, stacked};
use lumen::view::View as MainView;
use lumen_catalog::schema::ImageRow;
use lumen_catalog::{CatalogEvent, EditRow, ImageId, ThumbKind};
use lumen_core::editor::EditorState;
use lumen_core::editor::keys::cmd;
use lumen_core::library::meta::{ImageMetaPatch, announce_patch};
use lumen_raw::{RawMeta, Rgb16Image};

// ----- Helfer -----

struct T {
    l: L,
    open: FakeLoupeOpen,
}

fn vergleich() -> T {
    vergleich_mit(Aufbau::default())
}

fn vergleich_mit(mut a: Aufbau) -> T {
    let open = FakeLoupeOpen::default();
    let o2 = open.clone();
    let alt = a.deps;
    a.deps = Box::new(move |d| {
        alt(d);
        d.loupe_open = Some(Box::new(o2));
    });
    T {
        l: bibliothek_ids(vec![ImageId(3), ImageId(5), ImageId(7)], a),
        open,
    }
}

impl T {
    /// Auswahl {7, 3} per Strg-Klick (Klick-Reihenfolge 7, dann 3).
    fn waehle_paar(&mut self) {
        self.l.klick_kachel(7, Modifiers::COMMAND);
        self.l.klick_kachel(3, Modifiers::COMMAND);
        self.l.laufen(1);
    }

    fn offen(&self) -> bool {
        self.l.a().library_compare().is_some()
    }

    /// Paar offen ueber den Knopf der Auswahlleiste.
    fn oeffne_per_knopf(&mut self) {
        self.waehle_paar();
        self.l.klick_id(ids::COMPARE_OPEN);
        self.l.laufen(2);
        assert!(self.offen(), "Vergleich offen");
    }

    /// Test-IDs aller Knoten.
    fn alle_ids(&self) -> BTreeSet<String> {
        self.l
            .h
            .query_all(by().predicate(|n| n.author_id().is_some()))
            .filter_map(|n| n.accesskit_node().author_id().map(str::to_owned))
            .collect()
    }

    /// Test-IDs des Bildes `id` (`compare-<id>` und `compare-<id>-…`).
    fn ids_von(&self, id: i64) -> BTreeSet<String> {
        let p = ids::compare_pane(ImageId(id));
        let mit = format!("{p}-");
        self.alle_ids()
            .into_iter()
            .filter(|s| *s == p || s.starts_with(&mit))
            .collect()
    }

    /// Antwortet auf das letzte `read_edit` des Bildes.
    fn antworte_edit(&mut self, id: i64, row: Option<EditRow>) {
        let req = self
            .l
            .fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::ReadEdit(i, r) if i.0 == id => Some(*r),
                _ => None,
            })
            .expect("read_edit gestellt");
        self.l.fake.push(CatalogEvent::EditRead {
            req,
            id: ImageId(id),
            row: row.map(Box::new),
        });
        self.l.laufen(1);
    }

    /// Decode liefert den Proxy des Bildes.
    fn proxy(&mut self, id: i64) {
        let generation = self
            .open
            .generation_in_window(id)
            .expect("Decode beauftragt");
        self.open.push(LoupeOpenEvent::Editable {
            id,
            generation,
            proxy: Arc::new(Rgb16Image {
                width: 300,
                height: 200,
                data: vec![30_000; 300 * 200 * 3],
            }),
            meta: RawMeta::default(),
        });
        self.l.laufen(1);
    }

    /// Wartet, bis das Bild an Position `k` live entwickelt ist.
    fn warte_bild(&mut self, k: usize) {
        self.l.warte("Bild live", |l| {
            l.a().library_compare().is_some_and(|c| c.images[k].live)
        });
    }

    /// Wartet, bis beide Bilder live entwickelt sind.
    fn warte_live(&mut self) {
        self.l.warte("beide Bilder live", |l| {
            l.a()
                .library_compare()
                .is_some_and(|c| c.images.iter().all(|i| i.live))
        });
        self.l.laufen(1);
    }

    fn fokus_in_vergleich(&self) -> bool {
        by_test_id(&self.l.h, ids::COMPARE)
            .query(by().predicate(|n| n.is_focused()))
            .is_some()
    }

    fn rect(&self, id: &str) -> egui::Rect {
        by_test_id(&self.l.h, id).rect()
    }
}

fn edit_row(hash: u8) -> EditRow {
    let mut state = EditorState::new().to_edit_state();
    state.adjustments.exposure = 0.5;
    EditRow {
        state,
        revision: 1,
        edit_hash: [hash; 32],
        provisional: false,
    }
}

fn mit_zeilen(z: HashMap<i64, ImageRow>) -> Aufbau {
    Aufbau {
        zeilen: z,
        ..Aufbau::default()
    }
}

fn erwartete_ids(id: i64, bild: &str) -> BTreeSet<String> {
    let p = ids::compare_pane(ImageId(id));
    let mut v = vec![
        p.clone(),
        format!("{p}-{bild}"),
        format!("{p}-edit"),
        format!("{p}-pick"),
        format!("{p}-reject"),
        format!("{p}-label"),
    ];
    for n in 1..=5 {
        v.push(format!("{p}-star-{n}"));
    }
    v.into_iter().collect()
}

// ----- Oeffnen -----

#[test]
fn knopf_aus_ohne_paar() {
    let mut t = vergleich();
    // Ein Bild ausgewaehlt: Leiste da, Knopf aus.
    t.l.klick_kachel(3, Modifiers::COMMAND);
    t.l.laufen(1);
    assert!(t.l.gibt(ids::COMPARE_OPEN));
    assert!(t.l.aus(ids::COMPARE_OPEN));
    assert_eq!(t.l.text(ids::COMPARE_OPEN), "Vergleichen");
    let titel = |t: &T| {
        by_test_id(&t.l.h, ids::COMPARE_OPEN)
            .accesskit_node()
            .description()
            .unwrap_or_default()
    };
    assert_eq!(titel(&t), "Genau zwei Bilder auswählen");
    t.l.klick_id(ids::COMPARE_OPEN);
    t.l.laufen(1);
    assert!(!t.offen(), "aus: kein Vergleich");
    assert!(!t.l.a().command_env().pair);
    // Zwei: an.
    t.l.klick_kachel(7, Modifiers::COMMAND);
    t.l.laufen(1);
    assert!(!t.l.aus(ids::COMPARE_OPEN));
    assert_eq!(titel(&t), "Die zwei ausgewählten Bilder vergleichen (C)");
    assert!(t.l.a().command_env().pair);
    // Drei: wieder aus.
    t.l.klick_kachel(5, Modifiers::COMMAND);
    t.l.laufen(1);
    assert!(t.l.aus(ids::COMPARE_OPEN));
    // Befehl ohne Paar (Taste C ab Task 8): nur die Ansage.
    assert!(t.l.app().dispatch(cmd::LIBRARY_COMPARE_OPEN).is_some());
    t.l.laufen(2);
    assert!(!t.offen());
    assert_eq!(t.l.ansage(), "Zum Vergleichen genau zwei Bilder auswählen");
}

#[test]
fn reihenfolge_wie_anzeige() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    let c = t.l.a().library_compare().expect("offen");
    assert_eq!(c.ids(), [3, 7], "Anzeige-, nicht Klick-Reihenfolge");
    assert_eq!(c.images[0].slot, RenderSlot::Loupe(0));
    assert_eq!(c.images[1].slot, RenderSlot::Loupe(1));
    let links = t.rect(&ids::compare_pane(ImageId(3)));
    let rechts = t.rect(&ids::compare_pane(ImageId(7)));
    assert!(links.max.x <= rechts.min.x, "{links:?} {rechts:?}");
    assert_eq!(t.l.text(ids::COMPARE_TITLE), "Vergleich");
    assert_eq!(t.l.text(&ids::compare_pane(ImageId(3))), "b3.jpg");
    assert_eq!(
        t.l.a().surface(),
        lumen_core::editor::keys::Overlay::Compare
    );
}

#[test]
fn ids_je_bild() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    for id in [3, 7] {
        assert_eq!(t.ids_von(id), erwartete_ids(id, "placeholder"), "{id}");
    }
    for id in [3, 7] {
        let p = ids::compare_pane(ImageId(id));
        t.l.klick_id(&ids::meta_label(&p));
        t.l.laufen(1);
        let mut soll = erwartete_ids(id, "placeholder");
        soll.insert(ids::meta_label_menu(&p));
        for l in lumen_core::library::meta::ColorLabel::ALL {
            soll.insert(ids::meta_label_option(&p, Some(l)));
        }
        soll.insert(ids::meta_label_option(&p, None));
        assert_eq!(t.ids_von(id), soll, "{id} mit Menue");
        // Esc schliesst nur das Menue.
        t.l.taste(Key::Escape, Modifiers::NONE);
        assert!(t.offen(), "Esc schliesst zuerst das Menue");
        assert_eq!(t.ids_von(id), erwartete_ids(id, "placeholder"));
    }
    for id in [
        ids::COMPARE,
        ids::COMPARE_DIALOG,
        ids::COMPARE_TITLE,
        ids::COMPARE_CLOSE,
    ] {
        assert!(t.l.gibt(id), "{id}");
    }
    assert_eq!(t.l.text(ids::COMPARE_CLOSE), "Vergleich schließen");
    assert_eq!(
        t.l.text(&ids::compare_edit(ImageId(3))),
        "„b3.jpg“ im Editor öffnen"
    );
}

#[test]
fn eigene_bewertung_je_bild() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    t.l.fake.clear_calls();
    t.l.klick_id(&ids::meta_star(&ids::compare_pane(ImageId(3)), 4));
    t.l.klick_id(&ids::meta_reject(&ids::compare_pane(ImageId(7))));
    let calls = t.l.fake.calls();
    let metas: Vec<(Vec<ImageId>, ImageMetaPatch)> = calls
        .iter()
        .filter_map(|c| match c {
            Call::SetMeta(ids, p, _) => Some((ids.clone(), *p)),
            _ => None,
        })
        .collect();
    assert_eq!(
        metas,
        vec![
            (
                vec![ImageId(3)],
                ImageMetaPatch {
                    rating: Some(4),
                    ..Default::default()
                }
            ),
            (
                vec![ImageId(7)],
                ImageMetaPatch {
                    flag: Some(lumen_core::library::meta::ImageFlag::Reject),
                    ..Default::default()
                }
            ),
        ]
    );
    assert!(t.offen());
}

#[test]
fn keine_einzeltasten() {
    let mut t = vergleich();
    t.waehle_paar();
    // Gegenprobe ohne Vergleich: Taste 3 auf der fokussierten Kachel.
    t.l.fake.clear_calls();
    t.l.taste(Key::Num3, Modifiers::NONE);
    assert!(
        t.l.fake
            .calls()
            .iter()
            .any(|c| matches!(c, Call::SetMeta(..))),
        "Gegenprobe: Einzeltaste wirkt in der Bibliothek"
    );
    t.l.klick_id(ids::COMPARE_OPEN);
    t.l.laufen(2);
    assert!(t.offen());
    t.l.fake.clear_calls();
    for k in [Key::Num3, Key::P, Key::X, Key::Num6] {
        t.l.taste(k, Modifiers::NONE);
    }
    let calls = t.l.fake.calls();
    assert!(
        !calls.iter().any(|c| matches!(c, Call::SetMeta(..))),
        "{calls:?}"
    );
    assert!(t.offen());
}

// ----- Bild -----

#[test]
fn live_render_und_stale() {
    let dir = TempDir::new("vergleich-stale");
    let db = thumb_cache(
        &dir,
        &[
            (3, ThumbKind::Developed, Some([8; 32])),
            (7, ThumbKind::Developed, Some([7; 32])),
        ],
    );
    let mut z = HashMap::new();
    for id in [3, 7] {
        let mut r = zeile(id);
        r.edit_hash = Some([7; 32]);
        z.insert(id, r);
    }
    let mut t = vergleich_mit(Aufbau {
        zeilen: z,
        thumbs: Some(db),
        ..Aufbau::default()
    });
    t.oeffne_per_knopf();
    t.l.warte("Sofortbilder", |l| {
        l.a()
            .library_compare()
            .is_some_and(|c| c.images.iter().all(|i| i.instant.is_some()))
    });
    t.l.laufen(1);
    let s3 = ids::compare_stale(ImageId(3));
    let s7 = ids::compare_stale(ImageId(7));
    assert!(t.l.gibt(&s3), "anderer Edit-Hash");
    assert!(!t.l.gibt(&s7), "gleicher Edit-Hash");
    assert!(t.l.gibt(&ids::compare_image(ImageId(3))));
    // Beide Decodes beauftragt, kein dritter Platz.
    let fenster = t.open.requests().last().cloned().expect("Auftrag");
    let ids_im_auftrag: Vec<i64> = fenster.0.iter().flatten().map(|e| e.0).collect();
    assert_eq!(ids_im_auftrag, vec![3, 7]);
    t.antworte_edit(3, Some(edit_row(7)));
    t.antworte_edit(7, Some(edit_row(7)));
    t.proxy(3);
    t.proxy(7);
    t.warte_live();
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(0)), 1);
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(1)), 1);
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(2)), 0);
    assert!(!t.l.gibt(&s3), "Live-Bild: kein Abzeichen mehr");
    // Kein weiterer Render ohne Aenderung.
    t.l.laufen(5);
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(0)), 1);
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(1)), 1);
    // Hoechstens eine Quelle auf der GPU: nach dem Render frei.
    let c = t.l.a().library_compare().unwrap();
    assert!(c.images.iter().all(|i| !i.installed));
}

#[test]
fn schreibt_nie_begleitdatei() {
    let mut z = HashMap::new();
    for id in [3, 5, 7] {
        let mut r = zeile(id);
        r.format = Some("raw:nef".into());
        r.make = Some("Nikon".into());
        r.model = Some("NIKON D7100".into());
        r.focal_len = Some(18.0);
        z.insert(id, r);
    }
    let mut t = vergleich_mit(mit_zeilen(z));
    t.oeffne_per_knopf();
    t.antworte_edit(3, None);
    t.antworte_edit(7, None);
    t.proxy(3);
    t.proxy(7);
    t.warte_live();
    let (_, p) = t.l.render.slot_calls().last().cloned().unwrap();
    let (profil, _) =
        lumen_core::lens_profile::auto_lens(Some("Nikon"), Some("NIKON D7100"), Some(18.0))
            .expect("Profiltreffer");
    assert_eq!(p.geometry.lens, profil, "Standard-Stand mit Profil");
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.offen());
    t.l.spaeter(5_000);
    t.l.laufen(2);
    let calls = t.l.fake.calls();
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, Call::UpsertEdit(..) | Call::LoadEdit(..))),
        "{calls:?}"
    );
}

// ----- Schliessen, Fokus, Layout -----

/// Esc-Stapel im Vergleich (Task 8): Esc schliesst den Vergleich, das
/// naechste Esc hebt die Auswahl auf; andere Tasten als S und Esc tun im
/// Vergleich nichts.
#[test]
fn esc_schliesst() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    t.l.laufen(2);
    let vorher = t.l.a().dispatch_log().len();
    // Ohne Enter: das loest wie im Web den fokussierten Knopf aus.
    for (k, m) in [
        (Key::C, Modifiers::NONE),
        (Key::E, Modifiers::NONE),
        (Key::Z, Modifiers::NONE),
        (Key::ArrowRight, Modifiers::NONE),
        (Key::Questionmark, Modifiers::SHIFT),
        (Key::A, Modifiers::COMMAND),
    ] {
        t.l.taste(k, m);
    }
    let neu: Vec<&str> = t.l.a().dispatch_log()[vorher..].to_vec();
    assert!(neu.is_empty(), "{neu:?}");
    assert!(t.offen());
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.offen(), "Esc schliesst den Vergleich");
    assert_eq!(t.l.a().library().selection().len(), 2, "Auswahl bleibt");
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(t.l.a().library().selection().is_empty(), "dann die Auswahl");
    assert_eq!(t.l.ansage(), "Auswahl aufgehoben");
}

#[test]
fn esc_schliesst_fokus_zurueck() {
    // Per Knopf: Fokus zurueck auf `compare-open`.
    let mut t = vergleich();
    t.oeffne_per_knopf();
    t.l.laufen(2);
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.offen());
    t.l.laufen(3);
    assert_eq!(t.l.fokus_id().as_deref(), Some(ids::COMPARE_OPEN));
    // Per Befehl von Kachel 5 (fokussiert, nicht ausgewaehlt).
    let mut t = vergleich();
    t.waehle_paar();
    t.l.klick_kachel(5, Modifiers::NONE);
    assert_eq!(
        t.l.fokus_id().as_deref(),
        Some(ids::image_tile(ImageId(5)).as_str())
    );
    t.l.app().dispatch(cmd::LIBRARY_COMPARE_OPEN).unwrap();
    t.l.laufen(3);
    assert!(t.offen());
    assert_eq!(t.l.a().library_compare().unwrap().ids(), [3, 7]);
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.offen());
    t.l.laufen(3);
    assert_eq!(
        t.l.fokus_id().as_deref(),
        Some(ids::image_tile(ImageId(5)).as_str())
    );
    // Schliessen-Knopf wie Esc; Auswahl bleibt.
    t.l.app().dispatch(cmd::LIBRARY_COMPARE_OPEN).unwrap();
    t.l.laufen(3);
    t.l.klick_id(ids::COMPARE_CLOSE);
    t.l.laufen(2);
    assert!(!t.offen());
    assert_eq!(t.l.a().library().selection().len(), 2);
    assert!(t.l.render.slot_drops().contains(&RenderSlot::Loupe(1)));
}

#[test]
fn fokus_start_und_tab_reihenfolge() {
    // N11 Task 6: Vergleich als Bereich unter Menueleiste und Reitern.
    let mut t = vergleich();
    t.oeffne_per_knopf();
    t.l.laufen(2);
    assert_eq!(t.l.fokus_id().as_deref(), Some(ids::COMPARE_CLOSE));
    let mut folge = Vec::new();
    for i in 0..40 {
        t.l.taste(Key::Tab, Modifiers::NONE);
        let id = t.l.fokus_id();
        let k = if t.fokus_in_vergleich() {
            'L'
        } else {
            match id.as_deref() {
                Some(x) if x.starts_with("editor-menu-") => 'M',
                Some(x) if x == ids::VIEW_LIBRARY || x == ids::VIEW_EDITOR => 'V',
                _ => panic!("Tab {i}: Fokus ausserhalb {id:?}"),
            }
        };
        folge.push((k, id));
    }
    let pos = |id: &str| folge.iter().position(|(_, f)| f.as_deref() == Some(id));
    let datei = pos(ids::MENU_FILE).expect("Menue Datei im Tab-Umlauf");
    let reiter = pos(ids::VIEW_LIBRARY).expect("Reiter Bibliothek im Tab-Umlauf");
    assert!(datei < reiter, "Menueleiste vor den Reitern: {folge:?}");
    let mut nach_reiter = false;
    for w in folge.windows(2) {
        if w[0].0 == 'V' && w[1].0 != 'V' {
            assert_eq!(
                w[1].0, 'L',
                "nach den Reitern folgt der Vergleich: {folge:?}"
            );
            nach_reiter = true;
        }
        if w[0].0 == 'L' && w[1].0 != 'L' {
            assert_eq!(w[1].0, 'M', "nach dem Vergleich die Menueleiste: {folge:?}");
        }
    }
    assert!(
        nach_reiter,
        "Uebergang Reiter -> Vergleich gesehen: {folge:?}"
    );
}

/// N11 Task 7: im Vergleich ist der Reiter Editor aus, der Reiter
/// Bibliothek schliesst den Vergleich, die Auswahl bleibt.
#[test]
fn reiter_im_vergleich() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    assert!(t.l.aus(ids::VIEW_EDITOR), "Reiter Editor aus");
    assert_eq!(t.l.app().dispatch(cmd::VIEW_EDITOR), None);
    t.l.laufen(1);
    assert!(t.offen(), "Vergleich weiter offen");
    t.l.klick_id(ids::VIEW_LIBRARY);
    t.l.laufen(3);
    assert!(!t.offen(), "Vergleich zu");
    assert_eq!(t.l.a().view(), MainView::Library);
    assert_eq!(t.l.a().library().selection().len(), 2, "Auswahl bleibt");
}

#[test]
fn vergleich_kein_modal_menue_sichtbar() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    t.l.laufen(2);
    assert!(t.offen());
    let n = by_test_id(&t.l.h, ids::COMPARE);
    assert!(!n.accesskit_node().is_modal(), "kein Modal");
    assert_eq!(n.accesskit_node().role(), egui::accesskit::Role::Region);
    assert!(t.l.gibt(ids::MENU_FILE), "Menueleiste sichtbar");
    assert!(t.l.gibt(ids::VIEW_LIBRARY), "Reiter sichtbar");
}

#[test]
fn umbruch_unter_640_punkten() {
    assert_eq!(COMPARE_STACK_BELOW_PT, 640.0);
    assert!(stacked(639.0));
    assert!(!stacked(640.0));
    for (breite, zeilen) in [(639.0, true), (640.0, false)] {
        // Hoch genug, dass bei schmalem Fenster alle drei Kacheln sichtbar
        // sind (eine Spalte).
        let mut t = vergleich_mit(Aufbau {
            groesse: vec2(breite, 1400.0),
            ..Aufbau::default()
        });
        t.waehle_paar();
        assert_eq!(t.l.a().library().selection().len(), 2, "{breite}: Paar");
        t.l.app().dispatch(cmd::LIBRARY_COMPARE_OPEN).unwrap();
        t.l.laufen(3);
        assert!(t.offen(), "{breite}");
        let a = t.rect(&ids::compare_pane(ImageId(3)));
        let b = t.rect(&ids::compare_pane(ImageId(7)));
        if zeilen {
            assert!(a.max.y <= b.min.y, "{breite}: untereinander {a:?} {b:?}");
            assert!((a.min.x - b.min.x).abs() < 1.0, "{breite}: gleiche Spalte");
        } else {
            assert!(a.max.x <= b.min.x, "{breite}: nebeneinander {a:?} {b:?}");
            assert!((a.min.y - b.min.y).abs() < 1.0, "{breite}: gleiche Zeile");
        }
    }
}

#[test]
fn bearbeiten_schliesst_und_oeffnet_editor() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    t.l.klick_id(&ids::compare_edit(ImageId(7)));
    t.l.laufen(2);
    assert!(!t.offen());
    assert_eq!(t.l.a().view(), MainView::Editor);
    assert_eq!(t.l.a().session().and_then(|s| s.image_id), Some(ImageId(7)));
    for s in [RenderSlot::Loupe(0), RenderSlot::Loupe(1)] {
        assert!(t.l.render.slot_drops().contains(&s), "{s:?} frei");
    }
}

#[test]
fn announce_im_dialog() {
    let mut t = vergleich();
    assert_eq!(t.l.zaehle(ids::LIBRARY_ANNOUNCE), 1);
    t.oeffne_per_knopf();
    assert_eq!(t.l.zaehle(ids::LIBRARY_ANNOUNCE), 1);
    let im_dialog = by_test_id(&t.l.h, ids::COMPARE)
        .query(by().predicate(|n| n.author_id() == Some(ids::LIBRARY_ANNOUNCE)))
        .is_some();
    assert!(im_dialog, "Region im Dialog");
    t.l.klick_id(&ids::meta_star(&ids::compare_pane(ImageId(3)), 4));
    let soll = announce_patch(
        &ImageMetaPatch {
            rating: Some(4),
            ..Default::default()
        },
        1,
    );
    assert_eq!(t.l.ansage().trim_end_matches('\u{a0}'), soll);
    let region = by_test_id(&t.l.h, ids::COMPARE)
        .query(by().predicate(|n| n.author_id() == Some(ids::LIBRARY_ANNOUNCE)))
        .expect("Region im Dialog");
    // egui legt den Text einer `Label`-Rolle als Wert ab (wie `text()`).
    let a = region.accesskit_node();
    assert_eq!(
        a.label()
            .or_else(|| a.value())
            .unwrap_or_default()
            .trim_end_matches('\u{a0}'),
        soll
    );
    // Nach dem Schliessen wieder auf der Bibliotheksflaeche.
    t.l.taste(Key::Escape, Modifiers::NONE);
    t.l.laufen(1);
    assert_eq!(t.l.zaehle(ids::LIBRARY_ANNOUNCE), 1);
}

#[test]
fn weitere_aktionen_slot_leer() {
    use lumen::library::more_actions::{Place, entries};
    assert!(entries(Place::SelectionBar).is_empty());
    assert!(entries(Place::TileMenu).is_empty());
    let mut t = vergleich();
    t.waehle_paar();
    // Auswahlleiste: kein Knoten „Weitere Aktionen“.
    let texte = t.l.texte_in(ids::BATCH_META);
    assert!(
        !texte.iter().any(|s| s == lumen::strings::MORE_ACTIONS),
        "{texte:?}"
    );
    // Kachel-Kontextmenue: Rechtsklick oeffnet nichts.
    let menues = |t: &T| {
        t.l.h
            .query_all(by().predicate(|n| n.role() == egui::accesskit::Role::Menu))
            .count()
    };
    let vor = menues(&t);
    let p = t.l.bildpunkt(5);
    t.l.schritt(|i| i.events.push(egui::Event::PointerMoved(p)));
    for gedrueckt in [true, false] {
        t.l.schritt(|i| {
            i.events.push(egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Secondary,
                pressed: gedrueckt,
                modifiers: Modifiers::NONE,
            })
        });
    }
    t.l.laufen(1);
    assert!(!egui::Popup::is_any_open(&t.l.h.ctx), "kein Kontextmenue");
    // Die Menueleiste ist selbst ein `Menu`-Knoten: kein weiterer dazu.
    assert_eq!(menues(&t), vor, "kein Kontextmenue-Knoten");
}

#[test]
fn testids_vollstaendig() {
    // Szenario fuer `tests/ui_ids.rs` (statische Vergleichs-IDs).
    let mut t = vergleich();
    t.oeffne_per_knopf();
    for id in [
        ids::COMPARE,
        ids::COMPARE_DIALOG,
        ids::COMPARE_TITLE,
        ids::COMPARE_CLOSE,
    ] {
        assert!(t.l.gibt(id), "{id}");
    }
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(t.l.gibt(ids::COMPARE_OPEN));
}

// ----- Fix-Runde 1: GPU-Fehler, Paarwechsel, spaete Ergebnisse -----

/// Von `logic()` bestellte Wartezeit bis zum naechsten Frame.
fn repaint_delay(l: &L) -> std::time::Duration {
    l.h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map_or(std::time::Duration::MAX, |v| v.repaint_delay)
}

fn proxy_ereignis(id: i64, generation: u64) -> LoupeOpenEvent {
    LoupeOpenEvent::Editable {
        id,
        generation,
        proxy: Arc::new(Rgb16Image {
            width: 300,
            height: 200,
            data: vec![30_000; 300 * 200 * 3],
        }),
        meta: RawMeta::default(),
    }
}

#[test]
fn gpu_fehler_ein_versuch_kein_dauerwecken() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    t.antworte_edit(3, None);
    t.antworte_edit(7, None);
    // Upload von Bild 3 scheitert am Grafikspeicher.
    t.l.render.script_prepare_error(RenderError::oom("voll"));
    t.proxy(3);
    t.l.warte("Upload 3 gescheitert", |l| {
        l.a()
            .library_compare()
            .is_some_and(|c| c.images[0].gpu_failed)
    });
    t.proxy(7);
    t.warte_bild(1);
    t.l.laufen(8);
    let gen3 = t.l.a().library_compare().unwrap().images[0].generation;
    let versuche =
        t.l.render
            .proxy_jobs()
            .iter()
            .filter(|g| **g == gen3)
            .count();
    assert_eq!(versuche, 1, "genau ein Upload-Versuch");
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(0)), 0);
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(1)), 1);
    assert!(t.l.gibt(&ids::compare_placeholder(ImageId(3))), "Rueckfall");
    assert_eq!(t.l.a().loupe_counters().shown_oom, 1);
    let rest = repaint_delay(&t.l);
    assert!(
        rest > std::time::Duration::from_millis(50),
        "kein Dauerwecken nach Upload-Fehler: {rest:?} {:?}",
        t.l.h.ctx.repaint_causes()
    );
    // Neuer Proxy: neuer Versuch; diesmal scheitert der Render.
    t.l.render.script_target_oom();
    let generation = t.open.generation_in_window(3).unwrap();
    t.open.push(proxy_ereignis(3, generation));
    t.l.warte("Render 3 gescheitert", |l| {
        l.a()
            .library_compare()
            .is_some_and(|c| c.images[0].gpu_failed && c.images[0].rendered.is_some())
    });
    t.l.laufen(8);
    assert_eq!(
        t.l.render.develop_calls(RenderSlot::Loupe(0)),
        0,
        "kein zweiter Versuch"
    );
    assert_eq!(t.l.a().loupe_counters().shown_oom, 2);
    let c = t.l.a().library_compare().unwrap();
    assert!(c.images.iter().all(|i| !i.installed), "Quelle frei");
    let rest = repaint_delay(&t.l);
    assert!(
        rest > std::time::Duration::from_millis(50),
        "kein Dauerwecken nach Render-Fehler: {rest:?} {:?}",
        t.l.h.ctx.repaint_causes()
    );
}

#[test]
fn paarwechsel_schliesst_ohne_panik() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    t.antworte_edit(3, None);
    t.antworte_edit(7, None);
    t.proxy(3);
    // Neues Ergebnis ohne Bild 7 (Abgleich, Entfernen anderswo).
    t.l.app().dispatch(cmd::LIBRARY_RESCAN);
    t.l.laufen(1);
    t.l.antworte_query(vec![ImageId(3), ImageId(5)]);
    t.l.laufen(3);
    assert!(!t.offen(), "Bild weg: Vergleich zu");
    assert_eq!(t.l.fokus_id().as_deref(), Some(ids::LIBRARY_HEADING));
    for s in [RenderSlot::Loupe(0), RenderSlot::Loupe(1)] {
        assert!(t.l.render.slot_drops().contains(&s), "{s:?} frei");
    }
    // Spaete Ergebnisse des geschlossenen Vergleichs stoeren nicht.
    t.open.push(proxy_ereignis(7, u64::MAX));
    t.l.laufen(3);
    assert!(!t.offen());
}

#[test]
fn spaete_ergebnisse_nach_neuoeffnen_verworfen() {
    let mut t = vergleich();
    t.oeffne_per_knopf();
    let alt = t.open.generation_in_window(3).unwrap();
    let alt_bild = t.l.a().library_compare().unwrap().images[0].generation;
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.offen());
    // Gleiches Paar wieder offen: neue Generationen.
    t.l.app().dispatch(cmd::LIBRARY_COMPARE_OPEN).unwrap();
    t.l.laufen(3);
    assert!(t.offen());
    let neu_bild = t.l.a().library_compare().unwrap().images[0].generation;
    assert!(neu_bild > alt_bild);
    // Proxy des alten Auftrags kommt spaet an: nicht uebernommen.
    t.open.push(proxy_ereignis(3, alt));
    t.l.laufen(3);
    let c = t.l.a().library_compare().unwrap();
    assert!(c.images[0].proxy.is_none(), "alter Proxy verworfen");
    assert!(!c.images[0].installed && !c.images[0].uploading);
}

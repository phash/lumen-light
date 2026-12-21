//! „Bibliothek → Schärfe prüfen“ (N11 Task 10, Spec „Schärfe prüfen“) in
//! kittest: `FakeCatalog` liefert die Kandidaten, `FakeSharp` zeichnet
//! Auftraege, Pause und Thread-Deckel auf. Rueckfrage mit Anzahl und Dauer,
//! Speichern je Ergebnis, offline = Fehler, Pause unter Lupe/Export,
//! Interaktion = 1 Thread, Jobleiste mit Abbrechen, Abschluss-Hinweis,
//! Beenden-Rueckfrage.

mod common;

use std::collections::HashMap;
use std::path::PathBuf;

use common::fake_catalog::{Call, FakeCatalog};
use common::fake_export::FakeExport;
use common::fake_sharp::FakeSharp;
use common::library::{Aufbau, L, bibliothek_mit, zeile};
use egui::{Key, Modifiers, Rect, pos2, vec2};
use egui_kittest::kittest::NodeT;
use lumen::library::job_bar;
use lumen::library::sharpness_mark;
use lumen::loupe::OpenedFrom;
use lumen::sharp_batch::SharpEvent;
use lumen::strings;
use lumen::ui::ids;
use lumen::ui::sharp_dialog::{SHARP_EST_MS_PER_IMAGE, confirm_text, duration_text};
use lumen_catalog::{CatalogEvent, ImageId, SharpCandidate};
use lumen_core::editor::keys::cmd;
use lumen_core::library::meta::{ColorLabel, ImageFlag};
use lumen_core::library::sharpness::{
    SHARPNESS_VERDICT_VERSION, SharpnessRecord, SharpnessState, SharpnessVerdict,
};
use lumen_core::library::view_prefs::LibraryView;

struct S {
    l: L,
    sharp: FakeSharp,
    export: FakeExport,
}

fn kandidat(id: ImageId) -> SharpCandidate {
    SharpCandidate {
        id,
        path: PathBuf::from(format!("/fotos/b{}.jpg", id.0)),
        size: 1000,
        mtime_ns: 5,
        content_sha256: None,
        offline: false,
        missing: false,
    }
}

/// Bibliothek mit `n` Bildern, Schaerfe-Thread und Export als Attrappe.
/// Ohne `antwort` beantwortet der Katalog `sharpness_candidates` nicht.
/// Antwort des Katalogs auf `sharpness_candidates`.
type Antwort = fn(&[ImageId]) -> Vec<SharpCandidate>;

fn app(n: i64, antwort: Option<Antwort>) -> S {
    let sharp = FakeSharp::default();
    let export = FakeExport::default();
    let (sh, ex) = (sharp.clone(), export.clone());
    let l = bibliothek_mit(
        n,
        Aufbau {
            deps: Box::new(move |d| {
                d.sharp = Some(Box::new(sh));
                d.export = Some(Box::new(ex));
            }),
            ..Aufbau::default()
        },
    );
    if let Some(f) = antwort {
        l.fake.set_sharpness_candidates(f);
    }
    S { l, sharp, export }
}

fn alle_kandidaten(ids: &[ImageId]) -> Vec<SharpCandidate> {
    ids.iter().copied().map(kandidat).collect()
}

fn anfragen(f: &FakeCatalog) -> usize {
    f.count(|c| matches!(c, Call::SharpnessCandidates { .. }))
}

impl S {
    fn befehl(&mut self) {
        self.l.app().dispatch(cmd::LIBRARY_SHARPNESS_CHECK);
        self.l.laufen(2);
    }

    /// Befehl, Rueckfrage, „Starten“.
    fn starten(&mut self) {
        self.befehl();
        assert!(self.l.gibt(ids::SHARP_CONFIRM));
        self.l.klick_id(ids::SHARP_CONFIRM_START);
        self.l.laufen(1);
        assert_eq!(self.sharp.started().len(), 1);
    }
}

#[test]
fn befehl_fragt_mit_anzahl() {
    let mut s = app(480, Some(alle_kandidaten));
    s.befehl();
    let ids_liste = s.l.a().library().ids().to_vec();
    assert_eq!(ids_liste.len(), 480);
    let gefragt: Vec<Vec<ImageId>> =
        s.l.fake
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::SharpnessCandidates { ids, .. } => Some(ids),
                _ => None,
            })
            .collect();
    assert_eq!(gefragt, vec![ids_liste]);
    assert!(s.l.gibt(ids::SHARP_CONFIRM));
    assert_eq!(s.l.text(ids::SHARP_CONFIRM), confirm_text(480));
    assert!(s.l.hat_text(&confirm_text(480)));
    // Fokus auf „Starten“.
    s.l.laufen(2);
    assert_eq!(s.l.fokus_id().as_deref(), Some(ids::SHARP_CONFIRM_START));
    assert!(s.sharp.started().is_empty(), "erst nach Starten");

    // Dauer aus der Konstante (Pre-Flight F10: 1 500 ms je Bild).
    assert_eq!(SHARP_EST_MS_PER_IMAGE, 1_500);
    assert_eq!(
        confirm_text(480),
        format!(
            "480 Bilder, {}",
            duration_text(480 * SHARP_EST_MS_PER_IMAGE)
        )
    );
    assert_eq!(confirm_text(480), "480 Bilder, etwa 12 Minuten");
    // Spec-Beispiel bei 2 000 ms je Bild.
    assert_eq!(duration_text(480 * 2_000), "etwa 16 Minuten");
    assert_eq!(confirm_text(20), "20 Bilder, etwa eine Minute");
    assert_eq!(confirm_text(1), "1 Bild, unter einer Minute");
    // 14 Bilder = 21 s.
    assert_eq!(14 * SHARP_EST_MS_PER_IMAGE, 21_000);
    assert_eq!(confirm_text(14), "14 Bilder, unter einer Minute");
    assert_eq!(duration_text(29_999), "unter einer Minute");
    assert_eq!(duration_text(30_000), "etwa eine Minute");
    assert_eq!(duration_text(90_000), "etwa 2 Minuten");
    // Ab 120 Minuten in Stunden (gerundet), Zahlen mit Tausendertrenner wie
    // die Jobleiste (Review Task 10).
    assert_eq!(duration_text(119 * 60_000), "etwa 119 Minuten");
    assert_eq!(duration_text(119 * 60_000 + 30_000), "etwa 2 Stunden");
    assert_eq!(duration_text(120 * 60_000), "etwa 2 Stunden");
    assert_eq!(duration_text(149 * 60_000), "etwa 2 Stunden");
    assert_eq!(duration_text(150 * 60_000), "etwa 3 Stunden");
    assert_eq!(confirm_text(10_000), "10 000 Bilder, etwa 4 Stunden");
    assert_eq!(job_bar::sharp_text(0, 10_000, false), "Schärfe 0/10 000");
}

#[test]
fn alle_gueltig_kein_lauf() {
    let mut s = app(5, Some(|_| Vec::new()));
    s.befehl();
    assert!(!s.l.gibt(ids::SHARP_CONFIRM));
    assert_eq!(s.l.ansage(), strings::SHARP_ALL_VALID);
    assert_eq!(strings::SHARP_ALL_VALID, "Alle Bilder sind schon geprüft.");
    assert!(s.sharp.started().is_empty());
}

/// Lesefehler: `Error` plus leere Antwort ist ein Fehlschlag, nicht „alle
/// geprueft“ (Review Task 9).
#[test]
fn kandidaten_fehler_kein_lauf() {
    let mut s = app(5, None);
    s.befehl();
    let req =
        s.l.fake
            .calls()
            .into_iter()
            .find_map(|c| match c {
                Call::SharpnessCandidates { req, .. } => Some(req),
                _ => None,
            })
            .expect("Anfrage");
    s.l.fake.push(CatalogEvent::Error("Lesefehler".into()));
    s.l.fake.push(CatalogEvent::SharpnessCandidates {
        req,
        items: Vec::new(),
        valid: 0,
    });
    s.l.laufen(2);
    assert!(!s.l.gibt(ids::SHARP_CONFIRM));
    assert_eq!(s.l.ansage(), strings::SHARP_FAILED);
    assert!(s.sharp.started().is_empty());
    // Danach wieder moeglich.
    assert!(s.l.a().command_env().sharpness_check);
}

#[test]
fn abbrechen_startet_nichts() {
    let mut s = app(3, Some(alle_kandidaten));
    s.befehl();
    s.l.klick_id(ids::SHARP_CONFIRM_CANCEL);
    s.l.laufen(1);
    assert!(!s.l.gibt(ids::SHARP_CONFIRM));
    // Esc ebenso.
    s.befehl();
    assert!(s.l.gibt(ids::SHARP_CONFIRM));
    s.l.taste(Key::Escape, Modifiers::NONE);
    s.l.laufen(1);
    assert!(!s.l.gibt(ids::SHARP_CONFIRM));
    assert!(s.sharp.started().is_empty());
    assert!(!s.l.gibt(ids::SHARP_JOB));
}

#[test]
fn ergebnis_wird_gespeichert() {
    let mut s = app(3, Some(alle_kandidaten));
    s.starten();
    let auftrag = s.sharp.started().remove(0);
    assert_eq!(
        auftrag.iter().map(|k| k.id).collect::<Vec<_>>(),
        s.l.a().library().ids().to_vec()
    );
    let rec = SharpnessRecord {
        verdict: SharpnessVerdict::Unsharp,
        version: SHARPNESS_VERDICT_VERSION,
        size: 1000,
        mtime_ns: 5,
        sha256: None,
    };
    s.sharp.push(SharpEvent::Measured {
        id: ImageId(2),
        rec,
    });
    s.sharp.push(SharpEvent::Failed { id: ImageId(3) });
    s.l.laufen(1);
    let gespeichert: Vec<Call> =
        s.l.fake
            .calls()
            .into_iter()
            .filter(|c| matches!(c, Call::SetSharpness { .. }))
            .collect();
    assert_eq!(
        gespeichert,
        vec![Call::SetSharpness {
            id: ImageId(2),
            rec
        }]
    );
}

#[test]
fn offline_zaehlt_als_fehler() {
    let mut s = app(3, None);
    s.l.fake.set_sharpness_candidates(|ids| {
        ids.iter()
            .map(|&id| SharpCandidate {
                offline: id == ImageId(2),
                ..kandidat(id)
            })
            .collect()
    });
    s.befehl();
    assert_eq!(s.l.text(ids::SHARP_CONFIRM), confirm_text(2));
    s.l.klick_id(ids::SHARP_CONFIRM_START);
    s.l.laufen(1);
    let auftrag = s.sharp.started().remove(0);
    assert_eq!(
        auftrag.iter().map(|k| k.id).collect::<Vec<_>>(),
        vec![ImageId(1), ImageId(3)]
    );
    s.sharp.push(SharpEvent::Finished {
        done: 2,
        failed: 0,
        total: 2,
        cancelled: false,
    });
    s.l.laufen(1);
    let t = s.l.text(ids::SHARP_DONE);
    assert!(t.contains("1 Bild ließ sich nicht prüfen."), "{t}");
}

#[test]
fn pausiert_bei_lupe_und_export() {
    let mut s = app(3, Some(alle_kandidaten));
    s.starten();
    assert_eq!(s.sharp.paused(), Some(false));
    s.l.app().open_loupe(ImageId(1), OpenedFrom::Key);
    s.l.laufen(2);
    assert!(s.l.a().loupe_is_open());
    assert_eq!(s.sharp.paused(), Some(true), "Lupe");
    s.l.app().close_loupe(false);
    s.l.laufen(2);
    assert_eq!(s.sharp.paused(), Some(false));
    s.export.set_running(true);
    s.l.laufen(1);
    assert_eq!(s.sharp.paused(), Some(true), "Export");
    s.export.set_running(false);
    s.l.laufen(1);
    assert_eq!(s.sharp.paused(), Some(false));
    // Nur bei Aenderung gesendet.
    let p = s.sharp.paused_calls();
    assert!(p.windows(2).all(|w| w[0] != w[1]), "{p:?}");
}

#[test]
fn interaktion_ein_thread() {
    let mut s = app(3, Some(alle_kandidaten));
    s.starten();
    s.l.spaeter(1_000);
    let ruhig = s.l.a().cpu_budget().background_workers();
    assert!(!s.l.a().cpu_budget().interacting());
    assert_eq!(s.sharp.max_threads(), Some(ruhig));
    s.l.app().__interaction();
    s.l.laufen(1);
    assert!(s.l.a().cpu_budget().interacting());
    assert_eq!(s.sharp.max_threads(), Some(1));
    s.l.spaeter(1_000);
    assert_eq!(s.sharp.max_threads(), Some(ruhig));
    let m = s.sharp.max_threads_calls();
    assert!(m.windows(2).all(|w| w[0] != w[1]), "{m:?}");
}

#[test]
fn jobleiste_und_abbruch() {
    let mut s = app(3, Some(alle_kandidaten));
    s.starten();
    assert!(s.l.gibt(ids::JOB_BAR));
    s.sharp.push(SharpEvent::Progress {
        done: 12,
        total: 480,
    });
    s.l.laufen(1);
    assert_eq!(s.l.text(ids::SHARP_JOB), "Schärfe 12/480");
    s.export.set_running(true);
    s.l.laufen(2);
    assert_eq!(s.l.text(ids::SHARP_JOB), "Schärfe 12/480 · pausiert");
    s.export.set_running(false);
    s.l.laufen(1);
    // Waehrend eines Laufs ist der Befehl aus.
    assert!(!s.l.a().command_env().sharpness_check);
    let vorher = anfragen(&s.l.fake);
    assert_eq!(s.l.app().dispatch(cmd::LIBRARY_SHARPNESS_CHECK), None);
    s.l.laufen(1);
    assert_eq!(anfragen(&s.l.fake), vorher);
    s.l.klick_id(ids::SHARP_JOB_CANCEL);
    s.l.laufen(1);
    assert_eq!(s.sharp.cancels(), 1);
}

#[test]
fn abschluss_hinweis() {
    let mut s = app(3, Some(alle_kandidaten));
    s.starten();
    s.sharp.push(SharpEvent::Finished {
        done: 477,
        failed: 3,
        total: 480,
        cancelled: false,
    });
    s.l.laufen(1);
    assert!(!s.l.gibt(ids::SHARP_JOB));
    let t = s.l.text(ids::SHARP_DONE);
    assert!(t.contains("3 Bilder ließen sich nicht prüfen."), "{t}");
    assert!(s.l.a().command_env().sharpness_check, "wieder moeglich");
    s.l.klick_id(ids::SHARP_DONE_CLOSE);
    s.l.laufen(1);
    assert!(!s.l.gibt(ids::SHARP_DONE));
}

#[test]
fn beenden_fragt() {
    use egui::{ViewportEvent, ViewportId};
    let mut s = app(3, Some(alle_kandidaten));
    s.starten();
    s.sharp.push(SharpEvent::Progress {
        done: 12,
        total: 480,
    });
    s.l.laufen(1);
    s.l.h
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    s.l.laufen(1);
    assert!(s.l.gibt(ids::EXPORT_QUIT_DIALOG));
    assert!(
        s.l.hat_text("Schärfe-Prüfung läuft (12 / 480). Beenden bricht sie ab."),
        "Text fehlt"
    );
    // „Abbrechen“: weiter pruefen.
    s.l.klick_id(ids::EXPORT_QUIT_CANCEL);
    s.l.laufen(1);
    assert!(!s.l.gibt(ids::EXPORT_QUIT_DIALOG));
    assert_eq!(s.sharp.cancels(), 0);
    s.l.app().dispatch(cmd::FILE_QUIT);
    s.l.laufen(1);
    s.l.klick_id(ids::EXPORT_QUIT_ANYWAY);
    s.l.laufen(1);
    assert_eq!(s.sharp.cancels(), 1);
}

#[test]
fn befehl_unter_lupe_aus() {
    let mut s = app(3, Some(alle_kandidaten));
    assert!(s.l.a().command_env().sharpness_check);
    s.l.app().open_loupe(ImageId(1), OpenedFrom::Key);
    s.l.laufen(2);
    assert!(s.l.a().loupe_is_open());
    assert_eq!(s.l.app().dispatch(cmd::LIBRARY_SHARPNESS_CHECK), None);
    s.l.laufen(1);
    assert_eq!(anfragen(&s.l.fake), 0);
}

/// Alle Test-IDs der Schaerfe-Pruefung tragen einen AccessKit-Namen
/// (Szenario fuer `tests/ui_ids.rs`).
#[test]
fn testids_vollstaendig() {
    let mut s = app(3, Some(alle_kandidaten));
    s.befehl();
    for id in [
        ids::SHARP_CONFIRM,
        ids::SHARP_CONFIRM_START,
        ids::SHARP_CONFIRM_CANCEL,
    ] {
        assert!(!s.l.text(id).is_empty(), "{id}");
    }
    s.l.klick_id(ids::SHARP_CONFIRM_START);
    s.l.laufen(1);
    for id in [ids::SHARP_JOB, ids::SHARP_JOB_CANCEL] {
        assert!(!s.l.text(id).is_empty(), "{id}");
    }
    s.sharp.push(SharpEvent::Finished {
        done: 3,
        failed: 0,
        total: 3,
        cancelled: false,
    });
    s.l.laufen(1);
    for id in [ids::SHARP_DONE, ids::SHARP_DONE_CLOSE] {
        assert!(!s.l.text(id).is_empty(), "{id}");
    }
}

/// Texte der Jobleiste und des Abschlusses.
#[test]
fn jobleiste_texte() {
    assert_eq!(job_bar::sharp_text(12, 480, false), "Schärfe 12/480");
    assert_eq!(
        job_bar::sharp_text(12, 480, true),
        "Schärfe 12/480 · pausiert"
    );
    assert_eq!(
        job_bar::sharp_done_text(480, 0, 480, false),
        "Schärfe geprüft: 480 Bilder."
    );
    assert_eq!(
        job_bar::sharp_done_text(1, 0, 1, false),
        "Schärfe geprüft: 1 Bild."
    );
    assert_eq!(
        job_bar::sharp_done_text(477, 3, 480, false),
        "Schärfe geprüft: 477 Bilder. 3 Bilder ließen sich nicht prüfen."
    );
    assert_eq!(
        job_bar::sharp_done_text(2, 1, 3, false),
        "Schärfe geprüft: 2 Bilder. 1 Bild ließ sich nicht prüfen."
    );
    assert_eq!(
        job_bar::sharp_done_text(12, 0, 480, true),
        "Schärfe-Prüfung abgebrochen: 12 von 480 geprüft."
    );
    // Abbruch nach dem letzten Bild zaehlt nicht.
    assert_eq!(
        job_bar::sharp_done_text(3, 0, 3, true),
        "Schärfe geprüft: 3 Bilder."
    );
}

// ----- Task 11: Rahmen, Symbol, Liste -----

/// Bibliothek mit Zeilen, deren Urteil (und Markierung/Label) gesetzt ist.
fn mit_urteilen(
    zeilen: &[(i64, SharpnessState)],
    f: impl Fn(&mut lumen_catalog::schema::ImageRow),
    liste: bool,
) -> L {
    let mut m = HashMap::new();
    for (id, s) in zeilen {
        let mut r = zeile(*id);
        r.sharpness = *s;
        f(&mut r);
        m.insert(*id, r);
    }
    let n = zeilen.iter().map(|(i, _)| *i).max().unwrap_or(1);
    bibliothek_mit(
        n,
        Aufbau {
            zeilen: m,
            einstellungen: Box::new(move |s| {
                if liste {
                    s.library.view = LibraryView::List;
                }
            }),
            ..Aufbau::default()
        },
    )
}

fn beschreibung(l: &L, id: &str) -> Option<String> {
    common::by_test_id(&l.h, id).accesskit_node().description()
}

fn rolle(l: &L, id: &str) -> egui::accesskit::Role {
    common::by_test_id(&l.h, id).accesskit_node().role()
}

#[test]
fn kachel_scharf_symbol_und_beschreibung() {
    let l = mit_urteilen(&[(1, SharpnessState::Sharp)], |_| {}, false);
    let tid = ids::tile_sharpness(ImageId(1));
    assert_eq!(tid, "tile-1-sharpness");
    assert_eq!(l.text(&tid), "scharf");
    assert_eq!(rolle(&l, &tid), egui::accesskit::Role::Image);
    let b = beschreibung(&l, &ids::image_tile(ImageId(1))).unwrap_or_default();
    assert!(b.contains("scharf"), "{b:?}");
    // Symbol oben rechts im Bild.
    let kachel = common::by_test_id(&l.h, &ids::image_tile(ImageId(1))).rect();
    let sym = common::by_test_id(&l.h, &tid).rect();
    assert!(
        (sym.width() - 14.0).abs() < 0.5 && (sym.height() - 14.0).abs() < 0.5,
        "{sym:?}"
    );
    assert!(
        (kachel.max.x - 6.0 - sym.max.x).abs() < 0.5,
        "{kachel:?} {sym:?}"
    );
    assert!(
        (sym.min.y - kachel.min.y - 6.0).abs() < 0.5,
        "{kachel:?} {sym:?}"
    );
}

#[test]
fn kachel_unscharf() {
    let l = mit_urteilen(&[(1, SharpnessState::Unsharp)], |_| {}, false);
    assert_eq!(l.text(&ids::tile_sharpness(ImageId(1))), "unscharf");
    let b = beschreibung(&l, &ids::image_tile(ImageId(1))).unwrap_or_default();
    assert!(b.contains("unscharf"), "{b:?}");
}

#[test]
fn ungeprueft_und_unbekannt_ohne_rahmen() {
    let l = mit_urteilen(
        &[(1, SharpnessState::Unchecked), (2, SharpnessState::Unknown)],
        |_| {},
        false,
    );
    for id in [1, 2] {
        assert!(!l.gibt(&ids::tile_sharpness(ImageId(id))), "{id}");
        assert_eq!(
            beschreibung(&l, &ids::image_tile(ImageId(id))),
            None,
            "{id}"
        );
    }
    assert_eq!(
        l.zaehle("tile-1-sharpness") + l.zaehle("tile-2-sharpness"),
        0
    );
    // „Nicht beurteilbar“ ist kein „unscharf“.
    assert_eq!(sharpness_mark::description(SharpnessState::Unknown), None);
    assert_eq!(sharpness_mark::description(SharpnessState::Unchecked), None);
    assert_eq!(
        sharpness_mark::description(SharpnessState::Sharp),
        Some("scharf")
    );
    assert_eq!(
        sharpness_mark::description(SharpnessState::Unsharp),
        Some("unscharf")
    );
}

#[test]
fn liste_zeigt_symbol() {
    let l = mit_urteilen(
        &[(1, SharpnessState::Unsharp), (2, SharpnessState::Unknown)],
        |_| {},
        true,
    );
    assert!(l.gibt(ids::IMAGE_LIST));
    let tid = ids::row_sharpness(ImageId(1));
    assert_eq!(tid, "row-1-sharpness");
    assert_eq!(l.text(&tid), "unscharf");
    assert_eq!(rolle(&l, &tid), egui::accesskit::Role::Image);
    let b = beschreibung(&l, &ids::image_row(ImageId(1))).unwrap_or_default();
    assert!(b.contains("unscharf"), "{b:?}");
    assert!(!l.gibt(&ids::row_sharpness(ImageId(2))));
    assert!(!l.gibt(&ids::tile_sharpness(ImageId(1))));
}

#[test]
fn markierung_rueckt_nach_links() {
    let l = mit_urteilen(
        &[(1, SharpnessState::Sharp), (2, SharpnessState::Unchecked)],
        |r| r.meta.flag = ImageFlag::Pick,
        false,
    );
    assert!(l.gibt(&ids::tile_sharpness(ImageId(1))));
    let bild = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 150.0));
    let sym = sharpness_mark::icon_rect(bild);
    // Mit Symbol steht die Fahne (rechtsbuendig) links davon, ohne an der
    // alten Stelle.
    let mit = sharpness_mark::flag_anchor(bild, true);
    let ohne = sharpness_mark::flag_anchor(bild, false);
    assert_eq!(mit, bild.right_top() + vec2(-26.0, 6.0));
    assert_eq!(ohne, bild.right_top() + vec2(-8.0, 6.0));
    assert!(mit.x < sym.min.x, "{mit:?} {sym:?}");
    // Abzeichen enden vor dem Symbol.
    assert_eq!(sharpness_mark::badge_max_x(bild), bild.max.x - 24.0);
    assert!(sharpness_mark::badge_max_x(bild) < sym.min.x);
}

#[test]
fn rahmen_und_balken_ueberlappen_nicht() {
    let bild = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 150.0));
    let balken = sharpness_mark::label_bar_rect(bild);
    assert_eq!(
        balken,
        Rect::from_min_max(pos2(10.0, 166.0), pos2(210.0, 170.0))
    );
    // Ohne Label: Rahmen ist das Bild; zwei Striche mit 2 px Abstand.
    assert_eq!(sharpness_mark::frame_rect(bild, false), bild);
    let [aussen, innen] = sharpness_mark::frame_strokes(sharpness_mark::frame_rect(bild, false));
    assert_eq!(aussen, bild);
    assert_eq!(innen, bild.shrink(4.0));
    // Mit Label: beide Striche enden mit Abstand ueber dem Balken.
    let r = sharpness_mark::frame_rect(bild, true);
    let [aussen, innen] = sharpness_mark::frame_strokes(r);
    assert!(aussen.max.y < balken.min.y, "{aussen:?} {balken:?}");
    assert!(innen.max.y < balken.min.y);
    assert!(!aussen.intersects(balken));
    assert_eq!(aussen.min, bild.min);
    assert_eq!(aussen.max.x, bild.max.x);
    // Kittest: Kachel mit rotem Label und Urteil hat Balken und Symbol, der
    // Balken liegt unter dem Rahmen.
    let l = mit_urteilen(
        &[(1, SharpnessState::Unsharp)],
        |r| r.meta.color_label = Some(ColorLabel::Red),
        false,
    );
    let b = common::by_test_id(&l.h, &ids::tile_label_bar(ImageId(1))).rect();
    let sym = common::by_test_id(&l.h, &ids::tile_sharpness(ImageId(1))).rect();
    assert!(sym.max.y < b.min.y);
    let kachel = common::by_test_id(&l.h, &ids::image_tile(ImageId(1))).rect();
    let bild = Rect::from_min_size(kachel.min, vec2(kachel.width(), kachel.width() * 0.75));
    assert_eq!(b, sharpness_mark::label_bar_rect(bild));
    assert!(!sharpness_mark::frame_rect(bild, true).intersects(b));
}

#[test]
fn farben_unterscheidbar() {
    use lumen::theme;
    assert_eq!(theme::SHARP_OK, egui::Color32::from_rgb(0x4a, 0xde, 0x80));
    assert_eq!(theme::SHARP_BAD, egui::Color32::from_rgb(0xf4, 0x3f, 0x5e));
    assert_ne!(theme::SHARP_OK, theme::AMBER);
    assert_ne!(theme::SHARP_BAD, theme::AMBER);
    assert_eq!(
        sharpness_mark::color(SharpnessState::Sharp),
        Some(theme::SHARP_OK)
    );
    assert_eq!(
        sharpness_mark::color(SharpnessState::Unsharp),
        Some(theme::SHARP_BAD)
    );
    assert_eq!(sharpness_mark::color(SharpnessState::Unknown), None);
}

#[test]
fn lupe_ohne_rahmen() {
    let mut l = mit_urteilen(
        &[(1, SharpnessState::Sharp), (2, SharpnessState::Unsharp)],
        |_| {},
        false,
    );
    assert!(l.gibt(&ids::tile_sharpness(ImageId(1))));
    l.app().open_loupe(ImageId(1), OpenedFrom::Key);
    l.laufen(2);
    assert!(l.a().loupe_is_open());
    assert_eq!(
        l.zaehle("tile-1-sharpness") + l.zaehle("tile-2-sharpness"),
        0
    );
}

/// Final-Review cross-1: eine gestellte, noch unbeantwortete
/// Schaerfe-Anfrage blockiert das Verschieben wie ein laufender Lauf (sonst
/// kaeme die Rueckfrage spaeter ueber den Verschieben-Dialog bzw. mitten ins
/// Kopieren).
#[test]
fn offene_schaerfe_anfrage_blockiert_verschieben() {
    use common::fake_catalog::FakeCatalogOpener;
    use lumen::storage::MoveView;
    use lumen_sidecar::app_dirs::{RootSource, StorageRoots};
    let tmp = common::TempDir::new("sharp-move-busy");
    let basis = std::fs::canonicalize(tmp.path()).unwrap();
    let datei = basis.join("settings.toml");
    std::fs::write(&datei, "[onboarding]\ndone = true\n").unwrap();
    let ordner = basis.join("Lumen");
    let sharp = FakeSharp::default();
    let sh = sharp.clone();
    let mut l = bibliothek_mit(
        3,
        Aufbau {
            deps: Box::new(move |d| {
                d.sharp = Some(Box::new(sh));
                d.settings_path = Some(datei);
                d.catalog_opener = Some(FakeCatalogOpener::new(FakeCatalog::new()).boxed());
                d.roots = Some(StorageRoots {
                    data_dir: ordner.clone(),
                    cache_dir: ordner.join("cache"),
                    data_source: RootSource::Setting,
                    cache_source: RootSource::Setting,
                });
            }),
            ..Aufbau::default()
        },
    );
    // Anfrage gestellt, Katalog antwortet (noch) nicht.
    l.app().dispatch(cmd::LIBRARY_SHARPNESS_CHECK);
    l.laufen(2);
    assert_eq!(anfragen(&l.fake), 1);
    assert!(!l.gibt(ids::SHARP_CONFIRM));
    assert!(l.app().dispatch(cmd::FILE_MOVE_LUMEN_FOLDER).is_some());
    l.laufen(1);
    assert_eq!(l.a().__move_view(), Some(&MoveView::Busy));
    assert!(l.gibt(ids::MOVE_BUSY));
    drop(sharp);
}

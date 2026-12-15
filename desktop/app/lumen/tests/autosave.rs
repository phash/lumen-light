//! Autosave-Zustandsmaschine (Plan Task 15, Spec „Wann geschrieben wird“,
//! „Fingerabdruck später prüfen“, „Lesen, Prüfen, Ausnahmen“): rein, mit
//! Zeitstempeln statt Uhr, ohne Dateien. Ausnahme (N7 Task 11): das
//! Loeschen veralteter Begleitdateien ueber `lumen-io` mit `FakeCatalog`.

mod common;

use std::io;
use std::path::{Path, PathBuf};

use lumen::autosave::{
    AUTOSAVE_DEBOUNCE_MS, Autosave, AutosaveQueue, Block, FingerprintOutcome, LoadInfo, LoadKind,
    RETRY_MS, SaveStatus, Tickets, WriteOrder, WriteOutcome,
};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::EditorState;
use lumen_sidecar::{DiskState, Fingerprint, Location, WriteError, Written};

const FP: Fingerprint = Fingerprint([1; 32]);
const FP_FREMD: Fingerprint = Fingerprint([2; 32]);

fn stand(exposure: f64) -> ImageEditState {
    let mut s = EditorState::new();
    s.adjustments.exposure = exposure;
    s.to_edit_state()
}

fn grund() -> ImageEditState {
    EditorState::new().to_edit_state()
}

fn platte(n: u8) -> DiskState {
    DiskState {
        len: u64::from(n),
        mtime: None,
        sha256: [n; 32],
    }
}

fn info(kind: LoadKind) -> LoadInfo {
    LoadInfo {
        kind,
        disk: None,
        size: Some(1_000),
    }
}

fn neu(kind: LoadKind) -> Autosave {
    Autosave::new(
        PathBuf::from("/fotos/A.jpg"),
        info(kind),
        &grund(),
        Tickets::default(),
    )
}

/// Ohne Begleitdatei, Fingerabdruck schon da.
fn bereit() -> Autosave {
    let mut a = neu(LoadKind::Missing);
    assert_eq!(a.on_fingerprint(FP, false), FingerprintOutcome::Match);
    a
}

fn ok(a: &mut Autosave, o: &WriteOrder, now: u64) -> Option<WriteOutcome> {
    a.on_write_result(
        o.ticket,
        Ok(Written {
            at: Location::Beside,
            disk: platte(9),
        }),
        now,
    )
}

#[allow(clippy::result_large_err)]
fn io_fehler() -> Result<Written, WriteError> {
    Err(WriteError::Io(io::Error::other("Platte voll")))
}

/// Erster Zeitpunkt in `von..=bis` (Schritt 100 ms), zu dem `due` liefert.
fn erster_auftrag(a: &mut Autosave, von: u64, bis: u64) -> Option<(u64, WriteOrder)> {
    let mut t = von;
    while t <= bis {
        if let Some(o) = a.due(t) {
            return Some((t, o));
        }
        t += 100;
    }
    None
}

#[test]
fn kein_schreiben_beim_oeffnen() {
    // Geladener Stand ohne PV: normalisiert weicht er von der Datei ab.
    let mut ohne_pv = stand(0.3);
    ohne_pv.adjustments.process_version = None;
    let geladen = ohne_pv.clone().normalized();
    assert_ne!(
        serde_json::to_vec(&ohne_pv).unwrap(),
        serde_json::to_vec(&geladen).unwrap()
    );
    let mut a = Autosave::new(
        PathBuf::from("/fotos/A.jpg"),
        LoadInfo {
            kind: LoadKind::Matching(FP),
            disk: Some(platte(1)),
            size: Some(1_000),
        },
        &geladen,
        Tickets::default(),
    );
    assert_eq!(a.on_fingerprint(FP, false), FingerprintOutcome::Match);
    assert!(erster_auftrag(&mut a, 0, 60_000).is_none());
    a.on_focus_lost(100);
    assert!(a.on_switch_away(200).is_none());
    assert!(a.on_quit(300).is_empty());
}

#[test]
fn entprellt_1200ms_gleitend() {
    let mut a = bereit();
    for (t, e) in [(0, 0.1), (1_000, 0.2), (2_000, 0.3)] {
        a.on_change(&stand(e), t);
        assert!(a.due(t).is_none());
    }
    let (t, o) = erster_auftrag(&mut a, 2_000, 10_000).unwrap();
    assert_eq!(t, 2_000 + AUTOSAVE_DEBOUNCE_MS);
    assert_eq!(t, 3_200);
    assert_eq!(o.edit_state, stand(0.3));
    assert_eq!(o.photo, Path::new("/fotos/A.jpg"));
    assert_eq!(o.image.file_name, "A.jpg");
    assert_eq!(o.image.size, 1_000);
    assert_eq!(o.image.fingerprint, FP);
    assert_eq!(o.image.path, None);
    assert!(!o.backup_first);
    assert!(a.due(3_200).is_none(), "ein Auftrag zur Zeit");
}

#[test]
fn baseline_gleich_kein_schreiben() {
    let mut a = bereit();
    a.on_change(&stand(0.5), 0);
    a.on_change(&grund(), 500);
    assert!(erster_auftrag(&mut a, 0, 60_000).is_none());
    assert!(a.on_switch_away(60_000).is_none());
}

#[test]
fn sofort_bei_bildwechsel_fokus_beenden() {
    let mut a = bereit();
    a.on_change(&stand(0.5), 0);
    let o = a.on_switch_away(100).expect("Bildwechsel schreibt sofort");
    assert_eq!(o.edit_state, stand(0.5));

    let mut a = bereit();
    a.on_change(&stand(0.5), 0);
    a.on_focus_lost(100);
    assert!(a.due(100).is_some(), "Fokusverlust schreibt sofort");

    let mut a = bereit();
    a.on_change(&stand(0.5), 0);
    assert_eq!(a.on_quit(100).len(), 1);
}

#[test]
fn ein_auftrag_zur_zeit_neuester_stand() {
    let mut a = bereit();
    a.on_change(&stand(0.1), 0);
    let o1 = a.due(1_200).unwrap();
    a.on_change(&stand(0.2), 1_300);
    a.on_change(&stand(0.3), 1_400);
    assert!(
        erster_auftrag(&mut a, 1_400, 5_000).is_none(),
        "waehrend des Schreibens"
    );
    assert_eq!(ok(&mut a, &o1, 5_000), Some(WriteOutcome::Saved));
    let o2 = a.due(5_000).expect("danach der neueste Stand");
    assert_eq!(o2.edit_state, stand(0.3));
    assert_eq!(
        o2.expected,
        Some(platte(9)),
        "erwartet = zuletzt geschrieben"
    );
    assert_ne!(o2.ticket, o1.ticket);
    assert_eq!(ok(&mut a, &o2, 5_100), Some(WriteOutcome::Saved));
    assert!(erster_auftrag(&mut a, 5_100, 60_000).is_none());
}

#[test]
fn wiederholung_2_5_10_30() {
    let mut a = bereit();
    a.on_change(&stand(0.5), 0);
    let mut o = a.due(1_200).unwrap();
    let mut t = 1_200;
    for warte in [2_000, 5_000, 10_000, 30_000, 30_000] {
        assert_eq!(
            a.on_write_result(o.ticket, io_fehler(), t),
            Some(WriteOutcome::Failed)
        );
        assert_eq!(
            a.status(),
            SaveStatus::Failed {
                file_name: "A.jpg".into()
            }
        );
        assert!(a.due(t + warte - 1).is_none(), "zu frueh nach {warte}");
        o = a.due(t + warte).expect("Wiederholung");
        assert_eq!(o.edit_state, stand(0.5));
        t += warte;
    }
    assert_eq!(RETRY_MS, [2_000, 5_000, 10_000, 30_000]);
    assert_eq!(ok(&mut a, &o, t), Some(WriteOutcome::Saved));
    assert_eq!(a.status(), SaveStatus::Idle);
}

#[test]
fn standardwerte_werden_geschrieben() {
    let mut a = Autosave::new(
        PathBuf::from("/fotos/A.jpg"),
        LoadInfo {
            kind: LoadKind::Matching(FP),
            disk: Some(platte(1)),
            size: Some(1_000),
        },
        &stand(0.7),
        Tickets::default(),
    );
    a.on_fingerprint(FP, false);
    a.on_change(&grund(), 0);
    let o = a
        .due(1_200)
        .expect("Standard wird geschrieben, nicht geloescht");
    assert_eq!(o.edit_state, grund());
    assert_eq!(o.expected, Some(platte(1)));
}

#[test]
fn erster_autosave_wartet_auf_fingerabdruck() {
    let mut a = neu(LoadKind::Missing);
    assert_eq!(a.blocked(), Some(Block::AwaitingFingerprint));
    a.on_change(&stand(0.5), 0);
    assert!(erster_auftrag(&mut a, 0, 10_000).is_none());
    assert_eq!(a.on_fingerprint(FP, true), FingerprintOutcome::Match);
    let o = a.due(10_000).expect("sofort nach dem Fingerabdruck");
    assert_eq!(o.image.fingerprint, FP);
}

#[test]
fn fingerabdruck_gleich() {
    let mut a = neu(LoadKind::Matching(FP));
    a.on_change(&stand(0.5), 0);
    assert_eq!(a.on_fingerprint(FP, true), FingerprintOutcome::Match);
    let (t, o) = erster_auftrag(&mut a, 500, 5_000).unwrap();
    assert_eq!(t, 1_200);
    assert!(!o.backup_first);
}

#[test]
fn fingerabdruck_fremd_ohne_aenderung() {
    let mut a = neu(LoadKind::Matching(FP_FREMD));
    assert_eq!(
        a.on_fingerprint(FP, false),
        FingerprintOutcome::ForeignUnchanged
    );
    assert_eq!(a.blocked(), None);
    // Die App setzt den Stand auf Standard und die Baseline neu.
    a.set_baseline(&grund());
    assert!(erster_auftrag(&mut a, 0, 60_000).is_none());
    a.on_change(&stand(0.4), 100);
    let o = a.due(1_300).unwrap();
    assert!(o.backup_first, "anderes Bild: vorher sichern");
}

#[test]
fn fingerabdruck_fremd_mit_aenderung() {
    let mut a = neu(LoadKind::Matching(FP_FREMD));
    a.on_change(&stand(0.4), 0);
    assert_eq!(
        a.on_fingerprint(FP, true),
        FingerprintOutcome::ForeignChanged
    );
    assert_eq!(a.blocked(), Some(Block::AwaitingAnswer));
    assert!(erster_auftrag(&mut a, 0, 60_000).is_none());
    a.answer_keep(60_000);
    let o = a.due(60_000).expect("Trotzdem behalten schreibt sofort");
    assert!(o.backup_first);
    assert_eq!(o.image.fingerprint, FP, "neuer Fingerabdruck");
}

#[test]
fn bildwechsel_ohne_antwort_behaelt() {
    let mut a = neu(LoadKind::Matching(FP_FREMD));
    a.on_change(&stand(0.4), 0);
    a.on_fingerprint(FP, true);
    let o = a.on_switch_away(100).expect("gilt als Trotzdem behalten");
    assert!(o.backup_first);
    assert_eq!(o.edit_state, stand(0.4));
}

#[test]
fn beenden_mit_offener_frage_behaelt() {
    let mut a = neu(LoadKind::Matching(FP_FREMD));
    a.on_change(&stand(0.4), 0);
    a.on_fingerprint(FP, true);
    let v = a.on_quit(100);
    assert_eq!(v.len(), 1);
    assert!(v[0].backup_first);
}

#[test]
fn groesse_verschieden_sofort() {
    let file = lumen_sidecar::SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-11-30T10:00:00.000Z".into(),
        image: lumen_sidecar::ImageRef::for_photo(Path::new("A.jpg"), 999, FP, None),
        edit_state: stand(0.2),
    };
    let geladen = lumen_sidecar::Loaded::Ok {
        file,
        at: Location::Beside,
        disk: platte(1),
    };
    assert_eq!(LoadKind::of(&geladen, Some(1_000)), LoadKind::OtherImage);
    assert_eq!(LoadKind::of(&geladen, Some(999)), LoadKind::Matching(FP));
    assert_eq!(
        LoadKind::of(&lumen_sidecar::Loaded::Missing, Some(1)),
        LoadKind::Missing
    );
    // Vor jedem Fingerabdruck: schon „anderes Bild“.
    let a = neu(LoadKind::OtherImage);
    assert!(a.backup_before_first_write());
}

#[test]
fn anderes_bild_sichert_vor_erstem_schreiben() {
    let mut a = neu(LoadKind::OtherImage);
    a.on_fingerprint(FP, false);
    assert!(
        erster_auftrag(&mut a, 0, 60_000).is_none(),
        "ohne Aenderung nichts"
    );
    a.on_change(&stand(0.1), 60_000);
    let o1 = a.due(61_200).unwrap();
    assert!(o1.backup_first);
    ok(&mut a, &o1, 61_300);
    a.on_change(&stand(0.2), 61_400);
    let o2 = a.due(62_600).unwrap();
    assert!(!o2.backup_first);
}

#[test]
fn neuere_version_nie_schreiben() {
    let mut a = neu(LoadKind::Newer);
    assert_eq!(a.blocked(), Some(Block::Newer));
    a.on_fingerprint(FP, false);
    assert_eq!(a.blocked(), Some(Block::Newer));
    a.on_change(&stand(0.5), 0);
    assert!(erster_auftrag(&mut a, 0, 60_000).is_none());
    a.on_focus_lost(60_000);
    assert!(a.due(60_000).is_none());
    assert!(a.on_switch_away(60_000).is_none());
    assert!(a.on_quit(60_000).is_empty());
}

#[test]
fn nicht_lesbar_nie_schreiben() {
    let mut a = neu(LoadKind::Unreadable);
    assert_eq!(a.blocked(), Some(Block::Unreadable));
    a.on_fingerprint(FP, false);
    a.on_change(&stand(0.5), 0);
    assert!(erster_auftrag(&mut a, 0, 60_000).is_none());
    assert!(a.on_switch_away(60_000).is_none());
    assert!(a.on_quit(60_000).is_empty());
}

#[test]
fn defekt_erst_sichern_dann_schreiben() {
    let mut a = neu(LoadKind::Corrupt);
    a.on_fingerprint(FP, false);
    a.on_change(&stand(0.1), 0);
    let o1 = a.due(1_200).unwrap();
    assert!(o1.backup_first);
    ok(&mut a, &o1, 1_300);
    a.on_change(&stand(0.2), 1_400);
    let o2 = a.due(2_600).unwrap();
    assert!(!o2.backup_first);
}

#[test]
fn hash_fehlt_kein_schreiben() {
    let mut a = neu(LoadKind::Missing);
    a.on_change(&stand(0.5), 0);
    assert!(a.on_switch_away(100).is_none(), "wartet auf den Hash");
    assert!(a.has_pending_work());
    a.on_hash_missing();
    assert!(erster_auftrag(&mut a, 100, 120_000).is_none());
    assert_eq!(
        a.status(),
        SaveStatus::Failed {
            file_name: "A.jpg".into()
        }
    );
}

/// Konflikt mit eigener Aenderung: eigener Stand gewinnt, erwartet wird der
/// fremde Plattenstand.
#[test]
fn konflikt_schreibt_eigenen_stand_neu() {
    let mut a = bereit();
    a.on_change(&stand(0.5), 0);
    let o = a.due(1_200).unwrap();
    let fremd = lumen_sidecar::SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-11-30T10:00:00.000Z".into(),
        image: lumen_sidecar::ImageRef::for_photo(Path::new("A.jpg"), 1_000, FP, None),
        edit_state: stand(-1.0),
    };
    let r = a.on_write_result(
        o.ticket,
        Err(WriteError::Conflict {
            current: lumen_sidecar::Loaded::Ok {
                file: fremd,
                at: Location::Beside,
                disk: platte(5),
            },
        }),
        1_300,
    );
    assert_eq!(
        r,
        Some(WriteOutcome::Conflict {
            foreign: Some(stand(-1.0))
        })
    );
    let o2 = a.due(1_300).expect("sofort neu");
    assert_eq!(o2.edit_state, stand(0.5));
    assert_eq!(o2.expected, Some(platte(5)));
    // Neuere Version auf der Platte: nie mehr schreiben.
    let r = a.on_write_result(
        o2.ticket,
        Err(WriteError::Conflict {
            current: lumen_sidecar::Loaded::Newer {
                at: Location::Beside,
                disk: platte(6),
            },
        }),
        1_400,
    );
    assert_eq!(r, Some(WriteOutcome::Blocked(Block::Newer)));
    assert!(erster_auftrag(&mut a, 1_400, 60_000).is_none());
}

// ----- Warteschlange ueber Bildwechsel (Ruling 20) -----

fn queue_mit_a(q: &mut AutosaveQueue) {
    let a = PathBuf::from("/fotos/A.jpg");
    assert!(q.switch_to(a.clone(), 0).is_none());
    assert!(q.loaded(&a, info(LoadKind::Missing), &grund()).is_none());
    q.entry(&a).unwrap().on_fingerprint(FP, false);
}

#[test]
fn fehler_nach_bildwechsel_altes_bild_gemeldet() {
    let mut q = AutosaveQueue::new();
    let (a, b) = (PathBuf::from("/fotos/A.jpg"), PathBuf::from("/fotos/B.jpg"));
    queue_mit_a(&mut q);
    q.entry(&a).unwrap().on_change(&stand(0.5), 100);
    let o = q.switch_to(b.clone(), 200).expect("Auftrag fuer A");
    assert_eq!(o.photo, a);
    q.loaded(&b, info(LoadKind::Missing), &grund());
    let r = q.on_write_result(o.ticket, io_fehler(), 300);
    assert_eq!(r, Some((a.clone(), WriteOutcome::Failed)));
    assert_eq!(
        q.status(),
        SaveStatus::Failed {
            file_name: "A.jpg".into()
        }
    );
    let eb = q.entry(&b).unwrap();
    assert!(!eb.has_pending_work(), "B unberuehrt");
    assert_eq!(eb.status(), SaveStatus::Idle);
}

#[test]
fn wiederholung_nach_bildwechsel() {
    let mut q = AutosaveQueue::new();
    let (a, b) = (PathBuf::from("/fotos/A.jpg"), PathBuf::from("/fotos/B.jpg"));
    queue_mit_a(&mut q);
    q.entry(&a).unwrap().on_change(&stand(0.5), 100);
    let mut o = q.switch_to(b.clone(), 200).unwrap();
    q.loaded(&b, info(LoadKind::Missing), &grund());
    let mut t = 300;
    for warte in [2_000, 5_000, 10_000, 30_000] {
        q.on_write_result(o.ticket, io_fehler(), t);
        assert!(q.due(t + warte - 1).is_empty());
        let v = q.due(t + warte);
        assert_eq!(v.len(), 1, "Wiederholung fuer A nach {warte}");
        o = v.into_iter().next().unwrap();
        assert_eq!(o.photo, a);
        assert_eq!(o.edit_state, stand(0.5));
        t += warte;
    }
    let r = q.on_write_result(
        o.ticket,
        Ok(Written {
            at: Location::Beside,
            disk: platte(3),
        }),
        t,
    );
    assert_eq!(r, Some((a.clone(), WriteOutcome::Saved)));
    assert_eq!(q.status(), SaveStatus::Idle);
    assert!(q.entry(&a).is_none(), "A ohne offene Arbeit faellt weg");
    assert!(q.entry(&b).is_some());
}

#[test]
fn wechsel_ohne_arbeit_faellt_weg() {
    let mut q = AutosaveQueue::new();
    let (a, b) = (PathBuf::from("/fotos/A.jpg"), PathBuf::from("/fotos/B.jpg"));
    queue_mit_a(&mut q);
    assert!(q.switch_to(b, 100).is_none());
    assert!(q.entry(&a).is_none());
}

/// Review Focus 3: dasselbe Bild erneut geoeffnet, waehrend sein Auftrag
/// noch auf den Fingerabdruck wartet: der neue Lesestand gilt nicht, der
/// eigene Stand bleibt.
#[test]
fn wiederoeffnen_behaelt_ungespeicherten_stand() {
    let mut q = AutosaveQueue::new();
    let a = PathBuf::from("/fotos/A.jpg");
    q.switch_to(a.clone(), 0);
    q.loaded(&a, info(LoadKind::Missing), &grund());
    q.entry(&a).unwrap().on_change(&stand(0.5), 100);
    assert!(q.switch_to(a.clone(), 200).is_none(), "wartet auf den Hash");
    let behalten = q.loaded(&a, info(LoadKind::Missing), &grund());
    assert_eq!(behalten, Some(stand(0.5)));
    q.entry(&a).unwrap().on_fingerprint(FP, true);
    let v = q.due(200);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].edit_state, stand(0.5));
}

// ----- Review r1 (APPEDITOR-1, -2, -7) -----

/// APPEDITOR-1: Beenden vor dem Fingerabdruck wartet (der Hash kann noch
/// kommen), statt den ungespeicherten Stand zu verwerfen.
#[test]
fn beenden_ohne_fingerabdruck_wartet() {
    use lumen::autosave::QuitProgress;
    let mut a = neu(LoadKind::Missing);
    a.on_change(&stand(0.5), 100);
    assert!(a.on_quit(200).is_empty(), "ohne Fingerabdruck kein Auftrag");
    assert!(
        matches!(a.quit_progress(), QuitProgress::Waiting { .. }),
        "{:?}",
        a.quit_progress()
    );
    // Fingerabdruck kommt: der Auftrag geht raus.
    a.on_fingerprint(FP, true);
    assert!(a.due(300).is_some());
    // Kommt er nie (Hash gescheitert): Fehler statt still fertig.
    let mut b = neu(LoadKind::Missing);
    b.on_change(&stand(0.5), 100);
    b.on_hash_missing();
    assert!(matches!(b.quit_progress(), QuitProgress::Failed { .. }));
    // Ohne Aenderung: fertig.
    let c = neu(LoadKind::Missing);
    assert_eq!(c.quit_progress(), QuitProgress::Done);
}

/// APPEDITOR-2: Wiederoeffnen eines Bildes mit offener Arbeit setzt die
/// `.bak`-Pflicht nicht zurueck; die Wiederholung sichert weiter.
#[test]
fn wiederoeffnen_nach_fehler_sichert_weiter() {
    let mut q = AutosaveQueue::new();
    let (a, b) = (PathBuf::from("/fotos/A.jpg"), PathBuf::from("/fotos/B.jpg"));
    q.switch_to(a.clone(), 0);
    let s = LoadInfo {
        kind: LoadKind::Matching(FP_FREMD),
        disk: Some(platte(4)),
        size: Some(1_000),
    };
    q.loaded(&a, s, &grund());
    q.entry(&a).unwrap().on_change(&stand(0.5), 100);
    assert_eq!(
        q.entry(&a).unwrap().on_fingerprint(FP, true),
        FingerprintOutcome::ForeignChanged
    );
    let o = q.switch_to(b.clone(), 200).expect("Auftrag fuer A");
    assert!(o.backup_first);
    q.loaded(&b, info(LoadKind::Missing), &grund());
    q.on_write_result(o.ticket, io_fehler(), 300);
    q.switch_to(a.clone(), 400);
    q.loaded(&a, s, &grund());
    let v = q.due(300 + RETRY_MS[0]);
    assert_eq!(v.len(), 1, "Wiederholung");
    assert!(
        v[0].backup_first,
        "Sicherung vor dem ersten Schreiben bleibt"
    );
}

/// APPEDITOR-2: wieder gelesene fremde Begleitdatei mit bekanntem, anderem
/// Fingerabdruck: sofort `.bak`-Pflicht.
#[test]
fn wiederoeffnen_fremder_abdruck_sofort_erkannt() {
    let mut q = AutosaveQueue::new();
    let a = PathBuf::from("/fotos/A.jpg");
    q.switch_to(a.clone(), 0);
    q.loaded(&a, info(LoadKind::Missing), &grund());
    q.entry(&a).unwrap().on_fingerprint(FP, false);
    q.entry(&a).unwrap().on_change(&stand(0.5), 100);
    // Auftrag scheitert, Wiederholung geplant.
    let o = q.due(100 + AUTOSAVE_DEBOUNCE_MS).pop().unwrap();
    q.on_write_result(o.ticket, io_fehler(), 1_400);
    q.switch_to(a.clone(), 1_500);
    q.loaded(
        &a,
        LoadInfo {
            kind: LoadKind::Matching(FP_FREMD),
            disk: Some(platte(5)),
            size: Some(1_000),
        },
        &grund(),
    );
    assert!(q.entry(&a).unwrap().backup_before_first_write());
}

/// APPEDITOR-7: `on_hash_missing` hebt „nie schreiben“ nicht auf.
#[test]
fn hash_fehlt_behaelt_neuere_version() {
    let mut a = neu(LoadKind::Newer);
    a.on_change(&stand(0.5), 100);
    a.on_hash_missing();
    assert_eq!(a.blocked(), Some(Block::Newer));
    assert!(!a.has_pending_work());
    let mut b = neu(LoadKind::Unreadable);
    b.on_hash_missing();
    assert_eq!(b.blocked(), Some(Block::Unreadable));
}

/// Review r2 CORE-2 (g2-Variante `WriteError::Invalid`): ungueltiger Stand
/// wird nicht mit Rueckzug wiederholt, nur gemeldet; erst eine neue
/// Aenderung schreibt wieder.
#[test]
fn ungueltig_wird_nicht_wiederholt() {
    let mut a = bereit();
    a.on_change(&stand(0.5), 0);
    let (_, o) = erster_auftrag(&mut a, 0, 5_000).expect("Auftrag");
    let r = a.on_write_result(
        o.ticket,
        Err(WriteError::Invalid(
            lumen_core::validate::ValidationError::NotFinite {
                field: "exposure".into(),
            },
        )),
        2_000,
    );
    assert_eq!(r, Some(WriteOutcome::Invalid));
    assert_eq!(a.next_deadline(), None);
    assert!(
        erster_auftrag(&mut a, 2_000, 120_000).is_none(),
        "keine Wiederholung"
    );
    a.on_focus_lost(130_000);
    assert!(a.on_quit(130_100).is_empty(), "auch nicht beim Beenden");
    assert!(matches!(a.status(), SaveStatus::Failed { .. }));
    assert!(matches!(
        a.quit_progress(),
        lumen::autosave::QuitProgress::Failed { .. }
    ));
    // Neue Aenderung: wieder geschrieben.
    a.on_change(&stand(0.6), 140_000);
    let (_, o2) = erster_auftrag(&mut a, 140_000, 150_000).expect("neuer Auftrag");
    assert_eq!(ok(&mut a, &o2, 142_000), Some(WriteOutcome::Saved));
    assert_eq!(a.status(), SaveStatus::Idle);
}

// ----- N7 Task 11: veraltete Begleitdatei (Ruling 10) -----

/// `CatalogEvent::SidecarObsolete`: `lumen-io` loescht die Begleitdatei
/// neben dem Foto nur, wenn ihre SHA-256 der gemeldeten gleicht; eine
/// inzwischen geaenderte Datei bleibt unberuehrt.
#[test]
fn veraltete_begleitdatei_geloescht_nur_bei_gleicher_sha() {
    use lumen_catalog::{CatalogEvent, ImageId};
    use sha2::{Digest, Sha256};

    let d = common::TempDir::new("t11-obsolet");
    let (a, b) = (d.join("a.jpg"), d.join("b.jpg"));
    for f in [&a, &b] {
        std::fs::write(f, b"foto").unwrap();
    }
    let (na, nb) = (
        lumen_sidecar::beside_path(&a),
        lumen_sidecar::beside_path(&b),
    );
    std::fs::write(&na, b"{\"lumenSidecar\": 1, \"a\": 1}").unwrap();
    std::fs::write(&nb, b"{\"lumenSidecar\": 1, \"b\": 1}").unwrap();
    let sha_a: [u8; 32] = Sha256::digest(std::fs::read(&na).unwrap()).into();
    let mut l = common::library::bibliothek(2);
    // Andere SHA-256 (Datei inzwischen neu geschrieben): bleibt.
    l.fake.push(CatalogEvent::SidecarObsolete {
        id: ImageId(2),
        photo: b.clone(),
        sha256: [9; 32],
        on_card: false,
    });
    l.fake.push(CatalogEvent::SidecarObsolete {
        id: ImageId(1),
        photo: a.clone(),
        sha256: sha_a,
        on_card: false,
    });
    l.laufen(1);
    // `lumen-io` arbeitet der Reihe nach: ist a geloescht, ist b geprueft.
    let pa = na.clone();
    l.warte("Begleitdatei a geloescht", move |_| !pa.exists());
    assert!(nb.exists(), "fremder Stand bleibt");
    assert!(a.exists() && b.exists(), "Fotos bleiben");
    // Beide erledigt an den Katalog (auch die nicht passende: die Datei ist
    // nicht mehr die vorgemerkte).
    l.warte("erledigt gemeldet", |l| {
        l.fake
            .count(|c| matches!(c, common::fake_catalog::Call::SidecarDeleteDone(..)))
            == 2
    });
}

/// Review Minor (A47): auf einer Karte loescht `lumen-io` nie neben dem
/// Foto, auch bei gleicher SHA-256.
#[test]
fn veraltete_begleitdatei_auf_karte_bleibt() {
    use lumen_catalog::{CatalogEvent, ImageId};
    use sha2::{Digest, Sha256};

    let d = common::TempDir::new("t11-obsolet-karte");
    let (k, a) = (d.join("k.jpg"), d.join("a.jpg"));
    for f in [&k, &a] {
        std::fs::write(f, b"foto").unwrap();
    }
    let (nk, na) = (
        lumen_sidecar::beside_path(&k),
        lumen_sidecar::beside_path(&a),
    );
    std::fs::write(&nk, b"{\"k\": 1}").unwrap();
    std::fs::write(&na, b"{\"a\": 1}").unwrap();
    let sha =
        |p: &std::path::Path| -> [u8; 32] { Sha256::digest(std::fs::read(p).unwrap()).into() };
    let mut l = common::library::bibliothek(2);
    l.fake.push(CatalogEvent::SidecarObsolete {
        id: ImageId(1),
        photo: k.clone(),
        sha256: sha(&nk),
        on_card: true,
    });
    l.fake.push(CatalogEvent::SidecarObsolete {
        id: ImageId(2),
        photo: a.clone(),
        sha256: sha(&na),
        on_card: false,
    });
    l.laufen(1);
    let pa = na.clone();
    l.warte("Marker geloescht", move |_| !pa.exists());
    assert!(nk.exists(), "nie neben einem Kartenfoto loeschen");
}

/// Review Minor (Fix-Runde 2): liegt unter dem `.lumen`-Namen keine
/// regulaere Datei (Ordner), ist dort nichts Eigenes zu loeschen: erledigt
/// melden statt endlos wiederholen.
#[test]
fn veraltete_begleitdatei_kein_regulaere_datei_ist_erledigt() {
    use lumen_catalog::{CatalogEvent, ImageId};

    let d = common::TempDir::new("t11-obsolet-ordner");
    let a = d.join("a.jpg");
    std::fs::write(&a, b"foto").unwrap();
    std::fs::create_dir(lumen_sidecar::beside_path(&a)).unwrap();
    let mut l = common::library::bibliothek(1);
    l.fake.push(CatalogEvent::SidecarObsolete {
        id: ImageId(1),
        photo: a.clone(),
        sha256: [3; 32],
        on_card: false,
    });
    l.laufen(1);
    l.warte("erledigt gemeldet", |l| {
        l.fake
            .count(|c| matches!(c, common::fake_catalog::Call::SidecarDeleteDone(..)))
            == 1
    });
    assert!(lumen_sidecar::beside_path(&a).is_dir());
}

/// N7 Task 14: wird die Baseline waehrend eines laufenden Auftrags neu
/// gesetzt (Katalogstand neu geladen), wird dessen Ergebnis nicht zur
/// Baseline. Strg+Z zurueck auf den geschriebenen eigenen Stand muss wieder
/// gespeichert werden (sonst bliebe der Katalog auf dem neu geladenen Stand).
#[test]
fn neue_baseline_waehrend_auftrag_bleibt() {
    let mut a = bereit();
    a.on_change(&stand(0.5), 0);
    let o = a.due(AUTOSAVE_DEBOUNCE_MS).unwrap();
    a.set_baseline(&stand(-1.0));
    assert_eq!(ok(&mut a, &o, 1_300), Some(WriteOutcome::Saved));
    assert!(!a.unsaved(), "neu geladener Stand gilt");
    a.on_change(&stand(0.5), 2_000);
    assert!(a.unsaved(), "eigener Stand wieder ungespeichert");
    let o2 = a
        .due(2_000 + AUTOSAVE_DEBOUNCE_MS)
        .expect("wird geschrieben");
    assert_eq!(o2.edit_state, stand(0.5));
    // Ohne neue Baseline wird das Ergebnis wie bisher zur Baseline.
    assert_eq!(ok(&mut a, &o2, 3_300), Some(WriteOutcome::Saved));
    assert!(!a.unsaved());
}

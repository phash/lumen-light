//! Kamera-Import in der App (Plan N6 Task 17, Spec „Kamera-Import“):
//! Banner, Quellenzeilen, Menue, Dialog `card-import-dialog` mit Gruppen,
//! Auswahl, Platzpruefung, Zielwahl und Ende-Texten.

mod common;

use std::path::PathBuf;
use std::sync::Mutex;

use common::fake_catalog::Call;
use common::library::*;
use lumen::app::{DialogMissing, FileDialogPort};
use lumen::settings::LibrarySource;
use lumen::ui::{Menu, ids};
use lumen_catalog::{
    CardFile, CardGroup, CardId, CardImportPlan, CardInfo, CardScanResult, CatalogEvent, ImportId,
    JobId, JobKind, JobProgress, JobSummary,
};
use lumen_core::editor::keys::cmd;

const GB: u64 = 1_000_000_000;

/// Ordnerdialog mit fester Antwort (Zielwahl „Ändern …“).
struct OrdnerDialog(Mutex<Option<PathBuf>>);

impl FileDialogPort for OrdnerDialog {
    fn pick(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(None)
    }
    fn pick_folder(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(self.0.lock().unwrap().clone())
    }
}

fn info(id: &str, label: &str, root: &str) -> CardInfo {
    CardInfo {
        id: CardId(id.into()),
        label: label.into(),
        root: PathBuf::from(root),
    }
}

fn karte(l: &mut L, c: CardInfo) {
    l.fake.push(CatalogEvent::CardDetected(c));
    l.laufen(2);
}

fn mit(einstellungen: impl FnOnce(&mut lumen::settings::Settings) + 'static) -> L {
    bibliothek_mit(
        2,
        Aufbau {
            einstellungen: Box::new(|s| {
                s.import.photo_root = Some(PathBuf::from("/fotos"));
                einstellungen(s);
            }),
            deps: Box::new(|d| {
                d.file_dialog = Some(Box::new(OrdnerDialog(Mutex::new(Some(PathBuf::from(
                    "/neu/ziel",
                ))))))
            }),
            ..Aufbau::default()
        },
    )
}

fn gruppe(date: (i32, u8, u8), n: usize, bytes: u64, da: bool, mtime: u64) -> CardGroup {
    let files = (0..n)
        .map(|i| CardFile {
            rel: format!("DCIM/100NIKON/DSC_{i:04}.NEF"),
            name: format!("DSC_{i:04}.NEF"),
            size: bytes / n as u64,
            mtime_ns: 0,
            captured_at: None,
        })
        .collect();
    CardGroup {
        date,
        files,
        bytes,
        likely_present: da,
        from_mtime: mtime,
    }
}

fn ergebnis(c: CardInfo, groups: Vec<CardGroup>, frei: Option<u64>) -> CardScanResult {
    CardScanResult {
        card: c,
        total_bytes: groups.iter().map(|g| g.bytes).sum(),
        groups,
        other_files: 27,
        free_at_target: frei,
    }
}

/// Dialog ueber das Banner oeffnen, letzter `CardScan`-Aufruf.
fn oeffne(l: &mut L) -> JobId {
    l.klick_id(ids::CARD_DETECTED_IMPORT);
    l.warte("Dialog", |l| l.gibt(ids::CARD_IMPORT_DIALOG));
    assert!(
        l.fake
            .calls()
            .iter()
            .any(|c| matches!(c, Call::CardScan(..))),
        "{:?}",
        l.fake.calls()
    );
    l.fake.last_job()
}

fn scan_fertig(l: &mut L, job: JobId, r: CardScanResult) {
    l.fake.push(CatalogEvent::CardScan {
        job,
        result: Box::new(r),
    });
    l.fake.push(CatalogEvent::JobDone {
        job,
        kind: JobKind::CardScan,
        summary: JobSummary::default(),
    });
    l.laufen(2);
}

fn standard(l: &mut L) -> JobId {
    let k = info("k1", "NIKON Z6_3", "/media/NIKON Z6_3");
    karte(l, k.clone());
    let job = oeffne(l);
    scan_fertig(
        l,
        job,
        ergebnis(
            k,
            vec![
                gruppe((2026, 12, 4), 1_200, 39 * GB, false, 0),
                gruppe((2026, 12, 3), 10, 900_000_000, false, 0),
                gruppe((2026, 11, 30), 24, GB, true, 0),
            ],
            Some(412 * GB),
        ),
    );
    job
}

/// Oberkante der Gruppenzeile.
fn oben(l: &L, day: &str) -> f32 {
    let id = ids::card_group(day);
    common::by_test_id(&l.h, &id).rect().min.y
}

fn importe(l: &L) -> Vec<CardImportPlan> {
    l.fake
        .calls()
        .iter()
        .filter_map(|c| match c {
            Call::CardImport(p) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn banner_und_ignorieren() {
    let mut l = mit(|_| {});
    assert!(!l.gibt(ids::CARD_DETECTED));
    karte(&mut l, info("k1", "NIKON Z6_3", "/media/NIKON Z6_3"));
    assert!(l.gibt(ids::CARD_DETECTED));
    assert!(l.hat_text("Speicherkarte „NIKON Z6_3“ erkannt."));
    assert_eq!(l.text(ids::CARD_DETECTED_IMPORT), "Importieren …");
    assert_eq!(l.text(ids::CARD_DISMISS), "Ignorieren");
    l.klick_id(ids::CARD_DISMISS);
    assert!(!l.gibt(ids::CARD_DETECTED));
    assert_eq!(
        l.fake
            .count(|c| *c == Call::DismissCard(CardId("k1".into()))),
        1
    );
    // Quellenzeile bleibt.
    assert!(l.gibt(&ids::source_card(0)));
}

#[test]
fn dialog_gruppen_und_auswahl() {
    let mut l = mit(|_| {});
    standard(&mut l);
    assert_eq!(
        l.text(ids::CARD_HEADER),
        "Karte: NIKON Z6_3 · 1 234 Fotos · 40,9 GB"
    );
    assert!(l.hat_text("Ordner: JJJJ/JJJJ-MM-TT (nach Aufnahmedatum)"));
    assert_eq!(l.text(ids::CARD_TARGET), "/fotos");
    // Absteigend.
    let a = oben(&l, "2026-12-04");
    let b = oben(&l, "2026-12-03");
    let c = oben(&l, "2026-11-30");
    assert!(a < b && b < c, "{a} {b} {c}");
    assert_eq!(
        l.text(&ids::card_group("2026-12-04")),
        "04.12.2026 · 1 200 Fotos · 39,0 GB"
    );
    assert!(l.hat_text("27 andere Dateien werden nicht importiert."));
    assert_eq!(
        l.text(ids::CARD_SELECTION),
        "Ausgewählt: 1 210 Fotos · 39,9 GB · frei am Ziel: 412,0 GB"
    );
    // Eine Gruppe abwaehlen, dann „Alle“.
    l.klick_id(&ids::card_group("2026-12-03"));
    assert_eq!(
        l.text(ids::CARD_SELECTION),
        "Ausgewählt: 1 200 Fotos · 39,0 GB · frei am Ziel: 412,0 GB"
    );
    l.klick_id(ids::CARD_GROUP_ALL);
    assert_eq!(
        l.text(ids::CARD_SELECTION),
        "Ausgewählt: 1 234 Fotos · 40,9 GB · frei am Ziel: 412,0 GB"
    );
    l.klick_id(ids::CARD_GROUP_ALL);
    assert!(l.aus(ids::CARD_IMPORT_START), "nichts gewaehlt");
}

#[test]
fn vermutlich_schon_da_abgewaehlt() {
    let mut l = mit(|_| {});
    standard(&mut l);
    let g = ids::card_group("2026-11-30");
    assert!(
        l.text(&g).ends_with(" · vermutlich schon da"),
        "{}",
        l.text(&g)
    );
    assert!(!l.gedrueckt(&g));
    assert!(l.gedrueckt(&ids::card_group("2026-12-04")));
    l.klick_id(ids::CARD_IMPORT_START);
    let p = importe(&l);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].dates, vec![(2026, 12, 4), (2026, 12, 3)]);
    assert_eq!(p[0].target_root, PathBuf::from("/fotos"));
    assert_eq!(p[0].card, CardId("k1".into()));
    assert!(!l.gibt(ids::CARD_IMPORT_DIALOG));
}

#[test]
fn datum_aus_dateizeit_hinweis() {
    let mut l = mit(|_| {});
    let k = info("k1", "NIKON", "/media/NIKON");
    karte(&mut l, k.clone());
    let job = oeffne(&mut l);
    scan_fertig(
        &mut l,
        job,
        ergebnis(
            k,
            vec![
                gruppe((2026, 12, 4), 2, GB, false, 0),
                gruppe((2025, 6, 7), 1, GB, false, 1),
            ],
            Some(412 * GB),
        ),
    );
    assert!(
        l.text(&ids::card_group("2025-06-07"))
            .ends_with(" · Datum aus Dateizeit")
    );
    assert!(
        !l.text(&ids::card_group("2026-12-04"))
            .contains("Datum aus Dateizeit")
    );
}

#[test]
fn platzpruefung_rot_und_aus() {
    let mut l = mit(|_| {});
    let k = info("k1", "NIKON", "/media/NIKON");
    karte(&mut l, k.clone());
    let job = oeffne(&mut l);
    // 10 GB gewaehlt, 10,5 GB frei: weniger als Auswahl + 1 GB.
    scan_fertig(
        &mut l,
        job,
        ergebnis(
            k,
            vec![gruppe((2026, 12, 4), 5, 10 * GB, false, 0)],
            Some(10 * GB + GB / 2),
        ),
    );
    assert!(l.aus(ids::CARD_IMPORT_START));
    assert!(l.gibt(ids::CARD_SPACE_WARNING));
    assert!(l.hat_text("Am Ziel ist nicht genug Platz frei."));
    l.klick_id(ids::CARD_IMPORT_START);
    assert!(importe(&l).is_empty());
}

#[test]
fn ziel_aendern_speichert() {
    let mut l = mit(|_| {});
    standard(&mut l);
    l.klick_id(ids::CARD_TARGET_CHANGE);
    l.warte("Ziel", |l| l.text(ids::CARD_TARGET) == "/neu/ziel");
    assert_eq!(
        l.a().settings.import.photo_root,
        Some(PathBuf::from("/neu/ziel"))
    );
    assert!(
        l.fake
            .calls()
            .iter()
            .any(|c| matches!(c, Call::SetPhotoRoot(p, _) if p == &PathBuf::from("/neu/ziel")))
    );
}

#[test]
fn ziel_aendern_platz_neu() {
    let mut l = mit(|_| {});
    standard(&mut l);
    l.klick_id(ids::CARD_TARGET_CHANGE);
    l.warte("Ziel", |l| l.text(ids::CARD_TARGET) == "/neu/ziel");
    let req = l
        .fake
        .calls()
        .iter()
        .find_map(|c| match c {
            Call::FreeSpace(p, r) if p == &PathBuf::from("/neu/ziel") => Some(*r),
            _ => None,
        })
        .expect("free_space");
    // Bis zur Antwort: Platz unbekannt, Importieren aus.
    assert!(l.aus(ids::CARD_IMPORT_START));
    assert!(l.text(ids::CARD_SELECTION).ends_with("frei am Ziel: …"));
    // Antwort auf eine alte Anfrage zaehlt nicht.
    l.fake.push(CatalogEvent::FreeSpace {
        req: req + 100,
        path: PathBuf::from("/fotos"),
        bytes: Some(GB),
    });
    l.laufen(2);
    assert!(l.aus(ids::CARD_IMPORT_START));
    l.fake.push(CatalogEvent::FreeSpace {
        req,
        path: PathBuf::from("/neu/ziel"),
        bytes: Some(2_000 * GB),
    });
    l.laufen(2);
    assert!(!l.aus(ids::CARD_IMPORT_START));
    assert!(
        l.text(ids::CARD_SELECTION)
            .ends_with("frei am Ziel: 2 000,0 GB")
    );
    l.klick_id(ids::CARD_IMPORT_START);
    assert_eq!(importe(&l)[0].target_root, PathBuf::from("/neu/ziel"));
}

#[test]
fn start_und_abbrechen() {
    let mut l = mit(|_| {});
    let k = info("k1", "NIKON", "/media/NIKON");
    karte(&mut l, k);
    let job = oeffne(&mut l);
    // Fortschritt des Scans.
    l.fake.push(CatalogEvent::Job(JobProgress {
        job,
        kind: JobKind::CardScan,
        label: "Aufnahmedaten werden gelesen".into(),
        phase: 1,
        done: 312,
        total: 1_234,
        failed: 0,
        cancellable: true,
    }));
    l.laufen(2);
    assert_eq!(
        l.text(ids::CARD_SCAN_PROGRESS),
        "Aufnahmedaten werden gelesen … 312 von 1 234"
    );
    assert!(l.aus(ids::CARD_IMPORT_START));
    l.klick_id(ids::CARD_IMPORT_CANCEL);
    assert!(!l.gibt(ids::CARD_IMPORT_DIALOG));
    assert_eq!(l.fake.count(|c| *c == Call::Cancel(job)), 1);
    assert!(importe(&l).is_empty());
}

#[test]
fn nach_import_letzter_import() {
    let mut l = mit(|_| {});
    let job = standard(&mut l);
    let _ = job;
    l.klick_id(ids::CARD_IMPORT_START);
    let import_job = l.fake.last_job();
    assert_eq!(l.a().settings.library.source, LibrarySource::All);
    l.fake.push(CatalogEvent::JobDone {
        job: import_job,
        kind: JobKind::CardImport,
        summary: JobSummary {
            import_id: Some(ImportId(7)),
            added: 1_210,
            ..JobSummary::default()
        },
    });
    l.laufen(3);
    assert_eq!(l.a().settings.library.source, LibrarySource::LastImport);
    assert_eq!(l.ansage(), "Import fertig: 1 210 Bilder.");
    // Karte gezogen, Duplikatpruefung nicht moeglich.
    l.fake.push(CatalogEvent::JobDone {
        job: JobId(99),
        kind: JobKind::CardImport,
        summary: JobSummary {
            import_id: Some(ImportId(8)),
            added: 312,
            card_removed: true,
            ..JobSummary::default()
        },
    });
    l.laufen(3);
    assert_eq!(
        l.ansage(),
        "Die Karte wurde entfernt. 312 Fotos sind importiert."
    );
    l.fake.push(CatalogEvent::JobDone {
        job: JobId(100),
        kind: JobKind::CardImport,
        summary: JobSummary {
            import_id: Some(ImportId(9)),
            added: 5,
            dup_unchecked: 2,
            ..JobSummary::default()
        },
    });
    l.laufen(3);
    assert_eq!(
        l.ansage(),
        "Import fertig: 5 Bilder. 2 Fotos kopiert, Duplikatprüfung nicht möglich (Laufwerk nicht verbunden)."
    );
}

#[test]
fn menue_nur_mit_karte() {
    let mut l = mit(|_| {});
    let eintrag = |l: &L| {
        l.a()
            .menu_model()
            .entries(Menu::File)
            .iter()
            .find(|e| e.id == cmd::IMPORT_CARD)
            .map(|e| (e.title, e.enabled))
    };
    assert_eq!(eintrag(&l), Some(("Von Karte importieren …", false)));
    assert!(l.app().dispatch(cmd::IMPORT_CARD).is_none());
    karte(&mut l, info("k1", "NIKON", "/media/NIKON"));
    assert_eq!(eintrag(&l), Some(("Von Karte importieren …", true)));
    assert!(l.app().dispatch(cmd::IMPORT_CARD).is_some());
    l.laufen(2);
    assert!(l.gibt(ids::CARD_IMPORT_DIALOG));
    l.fake.push(CatalogEvent::CardGone(CardId("k1".into())));
    l.laufen(2);
    assert!(!l.gibt(ids::CARD_IMPORT_DIALOG), "Karte weg: Dialog zu");
    assert_eq!(eintrag(&l), Some(("Von Karte importieren …", false)));
}

#[test]
fn card_prompt_aus_kein_banner() {
    let mut l = mit(|s| s.import.card_prompt = false);
    karte(&mut l, info("k1", "NIKON", "/media/NIKON"));
    assert!(!l.gibt(ids::CARD_DETECTED));
    // Quellenzeile und Menue gehen trotzdem.
    assert!(l.gibt(&ids::source_card(0)));
    l.klick_id(&ids::source_card(0));
    l.warte("Dialog", |l| l.gibt(ids::CARD_IMPORT_DIALOG));
}

#[test]
fn zwei_karten_eindeutige_ids() {
    let mut l = mit(|_| {});
    karte(&mut l, info("k1", "NIKON Z6_3", "/media/NIKON Z6_3"));
    karte(&mut l, info("k2", "EOS_DIGITAL", "/media/EOS_DIGITAL"));
    assert_eq!(l.text(&ids::source_card(0)), "Karte (NIKON Z6_3)");
    assert_eq!(l.text(&ids::source_card(1)), "Karte (EOS_DIGITAL)");
    l.klick_id(&ids::source_card(1));
    l.warte("Dialog", |l| l.gibt(ids::CARD_IMPORT_DIALOG));
    assert!(
        l.fake
            .calls()
            .iter()
            .any(|c| matches!(c, Call::CardScan(k, _) if k == &CardId("k2".into())))
    );
}

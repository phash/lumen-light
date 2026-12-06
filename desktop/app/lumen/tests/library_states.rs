//! Leer-, Lade- und Fehlerzustaende, Entfernen, Ordner-Import und
//! Jobleiste der Bibliothek (Plan N6 Task 15).

mod common;

use std::path::PathBuf;
use std::sync::Mutex;

use common::TempDir;
use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek, bibliothek_mit};
use egui_kittest::kittest::NodeT;
use lumen::app::{DialogMissing, FileDialogPort};
use lumen::settings::Settings;
use lumen::ui::ids;
use lumen_catalog::query::QueryResult;
use lumen_catalog::{
    CardId, CardInfo, CatalogEvent, ImageId, ImportId, JobId, JobKind, JobProgress, JobSummary,
    ReconcileReason,
};

/// Ordnerdialog mit fester Antwort.
struct OrdnerDialog(Mutex<Option<PathBuf>>);

impl FileDialogPort for OrdnerDialog {
    fn pick(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(None)
    }
    fn pick_folder(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(self.0.lock().unwrap().clone())
    }
}

fn mit_dialog(n: i64, ordner: &str) -> L {
    let p = PathBuf::from(ordner);
    bibliothek_mit(
        n,
        Aufbau {
            deps: Box::new(move |d| {
                d.file_dialog = Some(Box::new(OrdnerDialog(Mutex::new(Some(p)))))
            }),
            ..Aufbau::default()
        },
    )
}

fn karte(l: &mut L, root: &str) {
    l.fake.push(CatalogEvent::CardDetected(CardInfo {
        id: CardId("k1".into()),
        label: "NIKON".into(),
        root: PathBuf::from(root),
    }));
    l.laufen(1);
}

fn importe(l: &L) -> Vec<PathBuf> {
    l.fake
        .calls()
        .iter()
        .filter_map(|c| match c {
            Call::ImportFolder(p) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

/// Abgelegte Datei (egui 0.37: `DroppedFile` ist ein Trait).
#[derive(Debug)]
struct Abgelegt(PathBuf);

impl egui::DroppedFile for Abgelegt {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn ablegen(l: &mut L, pfade: &[PathBuf]) {
    let pfade = pfade.to_vec();
    l.schritt(move |i| {
        for p in &pfade {
            i.dropped_files
                .push(std::sync::Arc::new(Abgelegt(p.clone())));
        }
    });
}

fn job(
    id: u64,
    kind: JobKind,
    label: &str,
    done: u64,
    total: u64,
    cancellable: bool,
) -> CatalogEvent {
    CatalogEvent::Job(JobProgress {
        job: JobId(id),
        kind,
        label: label.into(),
        phase: 1,
        done,
        total,
        failed: 0,
        cancellable,
    })
}

#[test]
fn leer_mit_und_ohne_karte() {
    let mut l = bibliothek(0);
    assert!(l.gibt(ids::LIBRARY_EMPTY));
    assert_eq!(l.text(ids::LIBRARY_EMPTY), "Noch keine Bilder im Katalog.");
    assert!(l.gibt(ids::LIBRARY_EMPTY_ADD_FOLDER));
    assert!(!l.gibt(ids::LIBRARY_EMPTY_CARD));
    karte(&mut l, "/media/karte");
    assert!(l.gibt(ids::LIBRARY_EMPTY_CARD));
    assert_eq!(l.text(ids::LIBRARY_EMPTY_CARD), "Von Karte importieren …");
}

#[test]
fn filter_leer_reset() {
    let mut l = bibliothek_mit(
        0,
        Aufbau {
            einstellungen: Box::new(|s: &mut Settings| s.library.filter.min_rating = 4),
            ..Aufbau::default()
        },
    );
    l.laufen(1);
    assert!(l.gibt(ids::LIBRARY_FILTER_EMPTY));
    assert!(!l.gibt(ids::LIBRARY_EMPTY));
    l.klick_id(ids::LIBRARY_FILTER_EMPTY_RESET);
    assert_eq!(l.letzte_query().filter.min_rating, 0);
}

#[test]
fn quelle_leer() {
    let mut l = bibliothek(0);
    // Katalog hat Bilder, die Quelle nicht.
    l.fake.push(CatalogEvent::SourceCounts {
        all: 5,
        last_import: None,
        missing: 0,
    });
    l.laufen(1);
    assert!(l.gibt(ids::LIBRARY_SOURCE_EMPTY));
    assert_eq!(
        l.text(ids::LIBRARY_SOURCE_EMPTY),
        "In diesem Ordner sind keine Bilder."
    );
    assert!(!l.gibt(ids::LIBRARY_EMPTY));
}

#[test]
fn ladefehler_retry() {
    let mut l = bibliothek(2);
    let g = l.letzte_generation();
    l.app().library_requery();
    let g2 = l.letzte_generation();
    assert!(g2 > g);
    l.fake.push(CatalogEvent::QueryFailed {
        generation: g2,
        msg: "Platte weg".into(),
    });
    l.laufen(1);
    assert!(l.gibt(ids::LIBRARY_ERROR));
    assert!(l.gibt(ids::LIBRARY_RETRY));
    let n = l.zahl_queries();
    l.klick_id(ids::LIBRARY_RETRY);
    assert_eq!(l.zahl_queries(), n + 1);
    l.antworte_query(vec![ImageId(1), ImageId(2)]);
    l.laufen(1);
    assert!(!l.gibt(ids::LIBRARY_ERROR));
    assert!(!l.gibt(ids::LIBRARY_RETRY));
}

fn import_fertig(l: &mut L, added: u64) {
    l.fake.push(CatalogEvent::JobDone {
        job: JobId(9),
        kind: JobKind::Import,
        summary: JobSummary {
            import_id: Some(ImportId(1)),
            added,
            ..JobSummary::default()
        },
    });
    l.laufen(1);
}

fn antwort_versteckt(l: &mut L, versteckt: usize) {
    let generation = l.letzte_generation();
    l.fake.push(CatalogEvent::QueryDone(QueryResult {
        generation,
        ids: vec![ImageId(1)],
        filtered_total: 1,
        source_total: 5,
        hidden_last_import: versteckt,
    }));
    l.laufen(1);
}

#[test]
fn import_hidden_notice_einzahl_mehrzahl() {
    let mut l = bibliothek(1);
    // Ohne Import dieser Sitzung kein Hinweis.
    antwort_versteckt(&mut l, 3);
    assert!(!l.gibt(ids::IMPORT_HIDDEN_NOTICE));
    import_fertig(&mut l, 4);
    antwort_versteckt(&mut l, 3);
    assert_eq!(
        l.text(ids::IMPORT_HIDDEN_NOTICE),
        "3 importierte Bilder sind durch den Filter ausgeblendet."
    );
    antwort_versteckt(&mut l, 1);
    assert_eq!(
        l.text(ids::IMPORT_HIDDEN_NOTICE),
        "1 importiertes Bild ist durch den Filter ausgeblendet."
    );
    antwort_versteckt(&mut l, 0);
    assert!(!l.gibt(ids::IMPORT_HIDDEN_NOTICE));
}

fn entferne(l: &mut L, id: i64) {
    l.klick_id(&ids::image_delete(ImageId(id)));
    l.laufen(2);
    assert_eq!(
        l.fokus_id().as_deref(),
        Some(ids::image_delete_confirm(ImageId(id)).as_str())
    );
    assert_eq!(
        l.text(&ids::image_delete_confirm(ImageId(id))),
        "Aus Katalog entfernen?"
    );
    l.klick_id(&ids::image_delete_confirm(ImageId(id)));
    l.fake.push(CatalogEvent::ImagesRemoved(vec![ImageId(id)]));
    l.laufen(3);
}

#[test]
fn entfernen_fokus_naechster_voriger_heading() {
    let mut l = bibliothek(3);
    entferne(&mut l, 2);
    assert!(
        l.fake
            .calls()
            .iter()
            .any(|c| matches!(c, Call::RemoveImages(i, _) if *i == vec![ImageId(2)]))
    );
    assert_eq!(
        l.fokus_id().as_deref(),
        Some(ids::image_delete(ImageId(3)).as_str())
    );
    // Letztes Bild: voriges.
    entferne(&mut l, 3);
    assert_eq!(
        l.fokus_id().as_deref(),
        Some(ids::image_delete(ImageId(1)).as_str())
    );
    // Einziges Bild: Ueberschrift.
    entferne(&mut l, 1);
    assert_eq!(l.fokus_id().as_deref(), Some(ids::LIBRARY_HEADING));
    assert_eq!(l.ansage(), "1 Bild aus dem Katalog entfernt.");
}

#[test]
fn entfernen_abbrechen_fokus() {
    let mut l = bibliothek(3);
    l.klick_id(&ids::image_delete(ImageId(2)));
    l.laufen(2);
    assert!(l.gibt(&ids::image_delete_cancel(ImageId(2))));
    l.klick_id(&ids::image_delete_cancel(ImageId(2)));
    l.laufen(2);
    assert!(!l.gibt(&ids::image_delete_confirm(ImageId(2))));
    assert_eq!(
        l.fokus_id().as_deref(),
        Some(ids::image_delete(ImageId(2)).as_str())
    );
    assert_eq!(l.fake.count(|c| matches!(c, Call::RemoveImages(..))), 0);
    // Esc bricht ebenfalls ab.
    l.klick_id(&ids::image_delete(ImageId(2)));
    l.laufen(2);
    l.taste(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(!l.gibt(&ids::image_delete_confirm(ImageId(2))));
}

#[test]
fn bilddateien_ablegen_nimmt_elternordner() {
    let dir = TempDir::new("lib-drop-files");
    let a = dir.join("a");
    let b = dir.join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    for p in [
        a.join("1.jpg"),
        a.join("2.NEF"),
        b.join("3.png"),
        b.join("liesmich.txt"),
    ] {
        std::fs::write(&p, b"x").unwrap();
    }
    let mut l = bibliothek(1);
    ablegen(
        &mut l,
        &[
            a.join("1.jpg"),
            a.join("2.NEF"),
            b.join("3.png"),
            b.join("liesmich.txt"),
        ],
    );
    l.warte("Import", |l| importe(l).len() == 2);
    assert_eq!(importe(&l), vec![a.clone(), b.clone()]);
    assert_eq!(l.ansage(), "2 Ordner werden in den Katalog aufgenommen.");
}

#[test]
fn ordner_ablegen_importiert() {
    let dir = TempDir::new("lib-drop-dir");
    let a = dir.join("fotos");
    std::fs::create_dir_all(&a).unwrap();
    let mut l = bibliothek(1);
    ablegen(&mut l, std::slice::from_ref(&a));
    l.warte("Import", |l| importe(l).len() == 1);
    assert_eq!(importe(&l), vec![a]);
}

#[test]
fn ordner_schon_im_katalog_meldung() {
    let mut l = mit_dialog(2, "/fotos/alt");
    l.klick_id(ids::IMPORT_FOLDER_OPEN);
    l.warte("Import", |l| importe(l).len() == 1);
    assert_eq!(importe(&l), vec![PathBuf::from("/fotos/alt")]);
    // Der Katalog meldet den Job als Rescan: Ordner war schon da.
    l.fake
        .push(job(1, JobKind::Rescan, "Neu einlesen „alt“", 0, 10, true));
    l.laufen(1);
    assert_eq!(
        l.ansage(),
        "Dieser Ordner ist schon im Katalog. Er wird neu eingelesen."
    );
    // Menue „Datei → Ordner hinzufügen …“ geht ueber denselben Befehl.
    assert!(l.a().dispatch_log().contains(&"builtin.import.add_folder"));
}

#[test]
fn karten_ordner_hinweis() {
    let mut l = mit_dialog(2, "/media/karte/DCIM");
    karte(&mut l, "/media/karte");
    l.klick_id(ids::IMPORT_FOLDER_OPEN);
    l.warte("Hinweis", |l| l.gibt(ids::IMPORT_CARD_HINT));
    assert!(importe(&l).is_empty(), "erst nach Wahl");
    assert!(l.hat_text(
        "Dateien auf der Karte werden nur verknüpft, nicht kopiert. Zum Kopieren „Von Karte importieren“ verwenden."
    ));
    assert_eq!(l.text(ids::IMPORT_CARD_HINT_COPY), "Von Karte importieren");
    l.klick_id(ids::IMPORT_CARD_HINT_LINK);
    assert!(!l.gibt(ids::IMPORT_CARD_HINT));
    assert_eq!(importe(&l), vec![PathBuf::from("/media/karte/DCIM")]);
}

#[test]
fn import_ende_ansage_und_dialog() {
    let mut l = bibliothek(1);
    let mut s = JobSummary {
        import_id: Some(ImportId(2)),
        added: 1000,
        skipped: 3,
        failed: 1,
        ..JobSummary::default()
    };
    s.errors
        .push((PathBuf::from("/fotos/x.NEF"), "nicht lesbar".into()));
    l.fake.push(CatalogEvent::JobDone {
        job: JobId(3),
        kind: JobKind::Import,
        summary: s,
    });
    l.laufen(2);
    assert_eq!(
        l.ansage(),
        "Import fertig: 1 000 Bilder, 3 übersprungen, 1 Fehler."
    );
    assert!(l.gibt(ids::IMPORT_RESULT));
    assert!(l.hat_text("/fotos/x.NEF – nicht lesbar"));
    l.klick_id(ids::IMPORT_RESULT_CLOSE);
    assert!(!l.gibt(ids::IMPORT_RESULT));
    // Nicht unterstuetzte Namen werden mitgezaehlt.
    l.fake.push(CatalogEvent::JobDone {
        job: JobId(4),
        kind: JobKind::Import,
        summary: JobSummary {
            import_id: Some(ImportId(3)),
            added: 1,
            unsupported_names: 2,
            ..JobSummary::default()
        },
    });
    l.laufen(2);
    assert_eq!(
        l.ansage(),
        "Import fertig: 1 Bild, 2 Dateien mit nicht unterstütztem Namen übersprungen."
    );
    assert!(!l.gibt(ids::IMPORT_RESULT), "ohne Fehler kein Dialog");
}

#[test]
fn jobleiste_fortschritt_und_abbrechen() {
    let mut l = bibliothek(2);
    assert!(!l.gibt(ids::JOB_BAR));
    l.fake
        .push(job(5, JobKind::Import, "Import „Fotos“", 312, 1000, true));
    l.fake.push(job(
        6,
        JobKind::Thumbs,
        "Vorschaubilder neu erzeugen",
        40,
        100,
        true,
    ));
    l.laufen(1);
    assert!(l.gibt(ids::JOB_BAR));
    let n = by(&l, &ids::job(JobId(5)));
    assert_eq!(n.0.as_deref(), Some("Import „Fotos“ 312/1 000"));
    assert_eq!(n.1, Some(312.0));
    assert_eq!(n.2, Some(1000.0));
    assert_eq!(
        by(&l, &ids::job(JobId(6))).0.as_deref(),
        Some("Vorschaubilder neu erzeugen 40 %")
    );
    assert!(
        !l.gibt(&ids::job_cancel(JobId(6))),
        "Dauerjob ohne Abbrechen"
    );
    l.klick_id(&ids::job_cancel(JobId(5)));
    assert_eq!(l.fake.count(|c| *c == Call::Cancel(JobId(5))), 1);
    for j in [5, 6] {
        l.fake.push(CatalogEvent::JobDone {
            job: JobId(j),
            kind: if j == 5 {
                JobKind::Import
            } else {
                JobKind::Thumbs
            },
            summary: JobSummary {
                cancelled: j == 5,
                ..JobSummary::default()
            },
        });
    }
    l.laufen(1);
    assert!(!l.gibt(ids::JOB_BAR));
}

/// Name, Wert und Maximum eines Knotens.
fn by(l: &L, id: &str) -> (Option<String>, Option<f64>, Option<f64>) {
    let n = common::by_test_id(&l.h, id);
    let a = n.accesskit_node();
    (a.label(), a.numeric_value(), a.max_numeric_value())
}

#[test]
fn watch_limit_banner_bleibt_fuer_die_sitzung() {
    let mut l = bibliothek(2);
    assert!(!l.gibt(ids::WATCH_LIMIT));
    l.fake.push(CatalogEvent::WatchLimit);
    l.laufen(1);
    assert_eq!(
        l.text(ids::WATCH_LIMIT),
        "Lumen kann nicht alle Ordner überwachen (Systemgrenze erreicht). \
         Änderungen werden beim Zurückkehren ins Fenster abgeglichen."
    );
    // Weitere Ereignisse blenden es nicht aus.
    l.fake.push(CatalogEvent::ImagesAdded);
    l.laufen(2);
    assert!(l.gibt(ids::WATCH_LIMIT));
}

#[test]
fn verschoben_ansage_einzahl_mehrzahl() {
    let mut l = bibliothek(2);
    l.fake.push(CatalogEvent::Moved { count: 1 });
    l.laufen(1);
    assert_eq!(
        l.a().library().announcement(),
        "1 verschobenes Bild wiedergefunden."
    );
    l.fake.push(CatalogEvent::Moved { count: 1234 });
    l.laufen(1);
    assert_eq!(
        l.a().library().announcement(),
        "1 234 verschobene Bilder wiedergefunden."
    );
}

#[test]
fn fokus_loest_abgleich_aus() {
    let mut l = bibliothek(1);
    let zahl = |l: &L| {
        l.fake
            .calls()
            .iter()
            .filter(|c| matches!(c, Call::Reconcile(ReconcileReason::Focus)))
            .count()
    };
    assert_eq!(zahl(&l), 0);
    l.schritt(|i| i.events.push(egui::Event::WindowFocused(false)));
    l.laufen(1);
    assert_eq!(zahl(&l), 0);
    l.schritt(|i| i.events.push(egui::Event::WindowFocused(true)));
    l.laufen(1);
    // Die 60-s-Drossel liegt im Katalog; die App meldet jeden Fokus.
    assert_eq!(zahl(&l), 1);
}

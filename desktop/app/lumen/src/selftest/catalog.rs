//! `lumen --selftest-catalog ORDNER` (N6 Task 22, Spec „Windows“ →
//! „tb-win-Test“): Katalog-Selbsttest ohne Fenster und ohne GPU.
//!
//! Ablauf auf einem frischen Katalog in einem eigenen Temp-Ordner (nie der
//! Katalog des Nutzers):
//! 1. `katalog_anlegen`: `Catalog::open`, wartet auf `Opened`.
//! 2. `referenz_import`: Referenz-Import von `ORDNER` (Anzahl = unterstuetzte
//!    Dateien direkt in `ORDNER`).
//! 3. `karte_erkannt`: erste erkannte Karte (Windows: Laufwerksabfrage, in
//!    der VM `subst K:` → Identitaet `path:K:\`; Linux: `LUMEN_CARD_ROOTS`).
//! 4. `kamera_import`: Scan + Import aller Aufnahmetage in `<temp>/kamera`.
//! 5. `duplikat_zweiter_lauf`: derselbe Import noch einmal, alles
//!    uebersprungen.
//! 6. `bewertung`: 3 Sterne auf das erste RAW (nach Namen) aus `ORDNER`.
//! 7. `xmp_geschrieben`: `<base>.xmp` daneben (Einstellung Standard an,
//!    O1 = b), keine `.xmp`/`.lumen` auf der Karte (A47).
//! 8. `watcher_start_ms`: Referenz-Import von `LUMEN_SELFTEST_WATCH`
//!    (10 000 Dateien, `selftest.ps1`), Dauer bis die Ueberwachung steht
//!    (unter Windows inklusive Datei-ID-Cache, A72); Grenze 5 000 ms.
//!
//! Ergebnis `catalog-selftest.json` im aktuellen Ordner (`{ ok, steps }`,
//! je Schritt `name`, `ok`, `detail`, `value`). Ein Waechter-Thread schreibt
//! nach `GESAMT_S` den Stand und beendet den Prozess.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use lumen_catalog::query::{LibraryQuery, Source};
use lumen_catalog::{
    CardImportPlan, CardInfo, Catalog, CatalogEvent, CatalogPaths, JobId, JobKind,
};
use lumen_catalog::{JobSummary, Notify};
use lumen_core::formats::{RAW_EXT_COUNT, SUPPORTED_EXT};
use lumen_core::library::filter::LibraryFilter;
use lumen_core::library::meta::ImageMetaPatch;
use serde::Serialize;

/// Ergebnisdatei im aktuellen Ordner.
pub const FILE_NAME: &str = "catalog-selftest.json";
/// Wurzel fuer die Watcher-Messung (10 000 Dateien).
pub const ENV_WATCH: &str = "LUMEN_SELFTEST_WATCH";
/// Schritte in dieser Reihenfolge.
pub const STEPS: [&str; 8] = [
    "katalog_anlegen",
    "referenz_import",
    "karte_erkannt",
    "kamera_import",
    "duplikat_zweiter_lauf",
    "bewertung",
    "xmp_geschrieben",
    "watcher_start_ms",
];
/// Gesetzte Bewertung (Sterne).
pub const RATING: u8 = 3;
/// A72: dauert das Anlegen der Ueberwachung laenger, nimmt der Watcher
/// `NoCache` (Ledger).
pub const WATCH_MAX_MS: i64 = 5_000;
/// Waechter: danach Bericht schreiben und den Prozess beenden.
pub const GESAMT_S: u64 = 900;
/// Detail eines Schritts, der nicht lief.
const NICHT_AUSGEFUEHRT: &str = "nicht ausgefuehrt";

const OEFFNEN: Duration = Duration::from_secs(60);
const JOB: Duration = Duration::from_secs(300);
const KARTE: Duration = Duration::from_secs(30);
const ANTWORT: Duration = Duration::from_secs(30);
/// XMP wird 2 s nach der letzten Aenderung geschrieben.
const XMP: Duration = Duration::from_secs(30);
const WATCH: Duration = Duration::from_secs(300);

/// Ein Schritt im Bericht.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CatalogStep {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    /// Gepruefte Zahl (Anzahl, Sterne, ms), sonst `null`.
    pub value: Option<i64>,
}

/// Inhalt von `catalog-selftest.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CatalogSelftestReport {
    pub ok: bool,
    pub steps: Vec<CatalogStep>,
}

impl Default for CatalogSelftestReport {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogSelftestReport {
    /// Alle Schritte aus `STEPS`, keiner gelaufen.
    pub fn new() -> Self {
        Self {
            ok: false,
            steps: STEPS
                .iter()
                .map(|n| CatalogStep {
                    name: (*n).to_owned(),
                    ok: false,
                    detail: NICHT_AUSGEFUEHRT.to_owned(),
                    value: None,
                })
                .collect(),
        }
    }

    pub fn set(&mut self, name: &str, ok: bool, detail: impl Into<String>, value: Option<i64>) {
        if let Some(s) = self.steps.iter_mut().find(|s| s.name == name) {
            s.ok = ok;
            s.detail = detail.into();
            s.value = value;
        }
    }

    /// `ok` = alle Schritte ok.
    pub fn finish(&mut self) {
        self.ok = self.steps.iter().all(|s| s.ok);
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

type Shared = Arc<Mutex<CatalogSelftestReport>>;

fn lock(r: &Shared) -> std::sync::MutexGuard<'_, CatalogSelftestReport> {
    r.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Fuehrt den Katalog-Selbsttest aus, schreibt `catalog-selftest.json` in
/// den aktuellen Ordner und liefert den Bericht (Exit-Code: `ok`).
pub fn run(ordner: PathBuf) -> CatalogSelftestReport {
    let report: Shared = Arc::new(Mutex::new(CatalogSelftestReport::new()));
    let fertig = Arc::new(AtomicBool::new(false));
    waechter(Arc::clone(&report), Arc::clone(&fertig));
    match super::eigener_temp_ordner(&std::env::temp_dir(), super::zufallsnamen()) {
        Ok(tmp) => {
            ablauf(&ordner, &tmp, &report);
            let _ = std::fs::remove_dir_all(&tmp);
        }
        Err(e) => lock(&report).set(STEPS[0], false, format!("Temp-Ordner: {e}"), None),
    }
    fertig.store(true, Ordering::SeqCst);
    let mut r = lock(&report).clone();
    r.finish();
    ausgeben(&r);
    r
}

fn ausgeben(r: &CatalogSelftestReport) {
    if let Err(e) = std::fs::write(FILE_NAME, r.to_json() + "\n") {
        eprintln!("selftest-catalog: {FILE_NAME}: {e}");
    }
    for s in &r.steps {
        eprintln!(
            "selftest-catalog: {} {} {}",
            s.name,
            if s.ok { "ok" } else { "FEHLER" },
            s.detail
        );
    }
    eprintln!("selftest-catalog: ok={}", r.ok);
}

/// Nach `GESAMT_S` ohne Ende: Stand schreiben und mit 1 beenden.
fn waechter(report: Shared, fertig: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new()
        .name("lumen-selftest-watchdog".into())
        .spawn(move || {
            let bis = Instant::now() + Duration::from_secs(GESAMT_S);
            while Instant::now() < bis {
                if fertig.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            if fertig.load(Ordering::SeqCst) {
                return;
            }
            let mut r = lock(&report).clone();
            for s in &mut r.steps {
                if !s.ok && s.detail == NICHT_AUSGEFUEHRT {
                    s.detail = format!("Zeitueberschreitung nach {GESAMT_S} s");
                }
            }
            r.finish();
            r.ok = false;
            ausgeben(&r);
            std::process::exit(1);
        });
}

/// Katalog plus liegengebliebene Ereignisse.
struct Lauf {
    cat: Catalog,
    rest: Vec<CatalogEvent>,
}

impl Lauf {
    /// Erstes Ereignis, das `pick` annimmt (zuerst aus `rest`); die anderen
    /// bleiben in `rest`. `None` nach `max`.
    fn warte<T>(
        &mut self,
        max: Duration,
        mut pick: impl FnMut(&CatalogEvent) -> Option<T>,
    ) -> Option<T> {
        if let Some((i, t)) = self
            .rest
            .iter()
            .enumerate()
            .find_map(|(i, e)| pick(e).map(|t| (i, t)))
        {
            self.rest.remove(i);
            return Some(t);
        }
        let bis = Instant::now() + max;
        loop {
            let mut found = None;
            for e in self.cat.poll() {
                if found.is_none()
                    && let Some(t) = pick(&e)
                {
                    found = Some(t);
                    continue;
                }
                self.rest.push(e);
            }
            if found.is_some() {
                return found;
            }
            if Instant::now() >= bis {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Pollt (Ereignisse nach `rest`), bis `ok` gilt; `false` nach `max`.
    fn bis(&mut self, max: Duration, mut ok: impl FnMut(&Catalog) -> bool) -> bool {
        let bis = Instant::now() + max;
        loop {
            self.rest.extend(self.cat.poll());
            if ok(&self.cat) {
                return true;
            }
            if Instant::now() >= bis {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn job_ende(&mut self, job: JobId, max: Duration) -> Option<(JobKind, JobSummary)> {
        self.warte(max, |e| match e {
            CatalogEvent::JobDone {
                job: j,
                kind,
                summary,
            } if *j == job => Some((*kind, summary.clone())),
            _ => None,
        })
    }

    /// Karten-Scan in `ziel` und Import aller Aufnahmetage; `(Dateien laut
    /// Scan, alle Tage „wahrscheinlich vorhanden“, Ergebnis)`.
    fn kamera(&mut self, card: &CardInfo, ziel: &Path) -> Result<(u64, bool, JobSummary), String> {
        let job = self.cat.card_scan(card.id.clone(), ziel.to_path_buf());
        let scan = self
            .warte(ANTWORT, |e| match e {
                CatalogEvent::CardScan { job: j, result } if *j == job => Some((**result).clone()),
                _ => None,
            })
            .ok_or("kein Scan-Ergebnis")?;
        let _ = self.job_ende(job, ANTWORT);
        let dateien: u64 = scan.groups.iter().map(|g| g.files.len() as u64).sum();
        let vorhanden = scan.groups.iter().all(|g| g.likely_present);
        let job = self.cat.card_import(CardImportPlan {
            card: card.id.clone(),
            target_root: ziel.to_path_buf(),
            dates: scan.groups.iter().map(|g| g.date).collect(),
        });
        match self.job_ende(job, JOB) {
            Some((JobKind::CardImport, s)) => Ok((dateien, vorhanden, s)),
            Some((k, _)) => Err(format!("falscher Job {k:?}")),
            None => Err("kein Ende des Kamera-Imports".to_owned()),
        }
    }

    fn fehler(&self) -> Vec<String> {
        self.rest
            .iter()
            .filter_map(|e| match e {
                CatalogEvent::Error(m) => Some(m.clone()),
                CatalogEvent::Corrupt => Some("Katalog beschaedigt".to_owned()),
                _ => None,
            })
            .collect()
    }
}

/// Unterstuetzte Dateien direkt in `dir`, nach Namen sortiert, mit
/// RAW-Kennzeichen.
fn bilder(dir: &Path) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let ext = Path::new(&name)
                .extension()?
                .to_string_lossy()
                .to_ascii_lowercase();
            let i = SUPPORTED_EXT.iter().position(|s| *s == ext)?;
            Some((name, i < RAW_EXT_COUNT))
        })
        .collect();
    out.sort();
    out
}

/// Alle Dateien unter `dir` (rekursiv).
fn dateien(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut offen = vec![dir.to_path_buf()];
    while let Some(d) = offen.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                offen.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}

fn ablauf(ordner: &Path, tmp: &Path, report: &Shared) {
    let set = |name: &str, ok: bool, detail: String, value: Option<i64>| {
        eprintln!("selftest-catalog: {name} ok={ok} {detail}");
        lock(report).set(name, ok, detail, value);
    };

    // 1. Katalog anlegen.
    let paths = CatalogPaths {
        data_dir: tmp.join("data"),
        cache_dir: tmp.join("cache"),
    };
    let notify: Notify = Arc::new(|| {});
    let mut l = Lauf {
        cat: Catalog::open(paths.clone(), notify),
        rest: Vec::new(),
    };
    let offen = l.warte(OEFFNEN, |e| match e {
        CatalogEvent::Opened(_) => Some(Ok(())),
        CatalogEvent::OpenFailed(err) => Some(Err(err.to_string())),
        _ => None,
    });
    match offen {
        Some(Ok(())) => {
            let datei = paths.data_dir.join("catalog.sqlite");
            set(STEPS[0], datei.is_file(), datei.display().to_string(), None);
        }
        Some(Err(e)) => {
            set(STEPS[0], false, e, None);
            return;
        }
        None => {
            set(STEPS[0], false, "kein Opened".to_owned(), None);
            return;
        }
    }

    // 2. Referenz-Import.
    let erwartet = bilder(ordner);
    let job = l.cat.import_folder(ordner.to_path_buf());
    match l.job_ende(job, JOB) {
        Some((JobKind::Import, s)) => {
            let ok =
                !s.cancelled && s.failed == 0 && s.added > 0 && s.added == erwartet.len() as u64;
            set(
                STEPS[1],
                ok,
                format!(
                    "{} von {} Dateien aus {}, Fehler {:?}",
                    s.added,
                    erwartet.len(),
                    ordner.display(),
                    s.errors
                ),
                Some(s.added as i64),
            );
        }
        other => {
            set(
                STEPS[1],
                false,
                format!("kein Import-Ende: {other:?}"),
                None,
            );
            return;
        }
    }

    // 3. Karte erkannt.
    let Some(card) = l.warte(KARTE, |e| match e {
        CatalogEvent::CardDetected(c) => Some(c.clone()),
        _ => None,
    }) else {
        set(STEPS[2], false, "keine Karte erkannt".to_owned(), None);
        return;
    };
    set(STEPS[2], true, card.id.0.clone(), None);

    // 4. Kamera-Import, 5. zweiter Lauf.
    let ziel = tmp.join("kamera");
    let dateien_karte = match l.kamera(&card, &ziel) {
        Ok((n, _, s)) => {
            let ok = n > 0 && s.added == n && s.failed == 0 && !s.cancelled;
            set(
                STEPS[3],
                ok,
                format!(
                    "{} von {n} kopiert nach {}, Fehler {:?}",
                    s.added,
                    ziel.display(),
                    s.errors
                ),
                Some(s.added as i64),
            );
            n
        }
        Err(e) => {
            set(STEPS[3], false, e, None);
            return;
        }
    };
    match l.kamera(&card, &ziel) {
        Ok((n, vorhanden, s)) => {
            let ok =
                vorhanden && n == dateien_karte && s.added == 0 && s.skipped == n && s.failed == 0;
            set(
                STEPS[4],
                ok,
                format!(
                    "{} von {n} uebersprungen, {} kopiert, alle Tage vorhanden: {vorhanden}",
                    s.skipped, s.added
                ),
                Some(s.skipped as i64),
            );
        }
        Err(e) => set(STEPS[4], false, e, None),
    }

    // 6. Bewertung auf das erste RAW aus `ordner`.
    let Some((raw, _)) = erwartet.iter().find(|(_, raw)| *raw).cloned() else {
        set(
            STEPS[5],
            false,
            "kein RAW im Referenz-Ordner".to_owned(),
            None,
        );
        return;
    };
    l.cat.query(
        LibraryQuery {
            source: Source::All,
            filter: LibraryFilter::default(),
            sticky: Vec::new(),
        },
        1,
    );
    let ids = l.warte(ANTWORT, |e| match e {
        CatalogEvent::QueryDone(q) if q.generation == 1 => Some(q.ids.clone()),
        _ => None,
    });
    let Some(ids) = ids else {
        set(STEPS[5], false, "keine Abfrage-Antwort".to_owned(), None);
        return;
    };
    l.cat.fetch_rows(ids, 2);
    let zeile = l
        .warte(ANTWORT, |e| match e {
            CatalogEvent::Rows {
                generation: 2,
                rows,
            } => Some(rows.clone()),
            _ => None,
        })
        .unwrap_or_default()
        .into_iter()
        .find(|r| r.file_name == raw);
    let Some(zeile) = zeile else {
        set(STEPS[5], false, format!("{raw} nicht im Katalog"), None);
        return;
    };
    l.cat.set_meta(
        vec![zeile.id],
        ImageMetaPatch {
            rating: Some(RATING),
            ..ImageMetaPatch::default()
        },
        3,
    );
    let r = l.warte(ANTWORT, |e| match e {
        CatalogEvent::MetaDone { req: 3, result } => Some(result.clone()),
        _ => None,
    });
    match r {
        Some(Ok(())) => set(
            STEPS[5],
            true,
            format!("{RATING} Sterne: {}", zeile.path.display()),
            Some(i64::from(RATING)),
        ),
        other => {
            set(STEPS[5], false, format!("{other:?}"), None);
            return;
        }
    }

    // 7. XMP neben dem RAW, nichts auf der Karte.
    let stem = Path::new(&raw)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let xmp = ordner.join(format!("{stem}.xmp"));
    let da = l.bis(XMP, |_| xmp.is_file());
    let inhalt = std::fs::read_to_string(&xmp).unwrap_or_default();
    let auf_karte: Vec<PathBuf> = dateien(&card.root)
        .into_iter()
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xmp") || e.eq_ignore_ascii_case("lumen"))
        })
        .collect();
    let bewertung = format!("xmp:Rating=\"{RATING}\"");
    set(
        STEPS[6],
        da && inhalt.contains(&bewertung) && auf_karte.is_empty(),
        format!(
            "{} (vorhanden {da}, Bewertung {}), auf der Karte: {auf_karte:?}",
            xmp.display(),
            inhalt.contains(&bewertung)
        ),
        None,
    );

    // 8. Watcher-Start ueber 10 000 Dateien.
    let Some(watch) = std::env::var_os(ENV_WATCH)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    else {
        set(STEPS[7], false, format!("{ENV_WATCH} fehlt"), None);
        l.cat.shutdown();
        return;
    };
    let n = dateien(&watch).len();
    let name = watch.file_name().map(std::ffi::OsStr::to_os_string);
    let job = l.cat.import_folder(watch.clone());
    let steht = l.bis(WATCH, |c| {
        c.__watched_roots()
            .iter()
            .any(|r| r.file_name().map(std::ffi::OsStr::to_os_string) == name)
    });
    let ms = l.cat.__watch_start_ms();
    let import = match l.job_ende(job, JOB) {
        Some((_, s)) => format!("{} neu, {} fehlgeschlagen", s.added, s.failed),
        None => {
            l.cat.cancel(job);
            "Import nach 300 s abgebrochen".to_owned()
        }
    };
    match (steht, ms) {
        (true, Some(ms)) => set(
            STEPS[7],
            n > 0 && ms <= WATCH_MAX_MS,
            format!(
                "{ms} ms fuer {n} Dateien in {} (Grenze {WATCH_MAX_MS} ms), Import: {import}",
                watch.display()
            ),
            Some(ms),
        ),
        _ => set(
            STEPS[7],
            false,
            format!(
                "Ueberwachung von {} nicht angelegt ({import})",
                watch.display()
            ),
            None,
        ),
    }
    let fehler = l.fehler();
    if !fehler.is_empty() {
        eprintln!("selftest-catalog: Katalog-Fehler: {fehler:?}");
    }
    l.cat.shutdown();
}

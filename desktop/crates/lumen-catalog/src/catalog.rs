//! `Catalog`: Handle der App auf Schreib- und Lese-Thread. Alle Methoden
//! kehren sofort zurueck; Ergebnisse kommen als `CatalogEvent` ueber `poll()`
//! (nur aus `logic()`), jedes Ereignis weckt die App ueber `Notify`.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lumen_core::edit_state::ImageEditState;
use lumen_core::library::meta::ImageMetaPatch;
use lumen_core::library::sharpness::SharpnessRecord;
use lumen_core::presets::PresetBody;
use lumen_core::profile_groups::GroupSet;
use lumen_core::sched::CpuBudget;
use lumen_sidecar::DiskState;
use rusqlite::ErrorCode;

use crate::Notify;
use crate::card::{CARD_ROOTS_ENV, CardId, card_roots_override};
use crate::card_import::{CardImportPlan, CardReadStats, free_bytes};
use crate::db::{CatalogPaths, OpenMode};
use crate::edits::EditVersion;
use crate::events::{CatalogEvent, Sink};
use crate::hooks::HookRegistry;
use crate::ids::{FolderId, ImageId, JobId};
use crate::import::Target;
use crate::jobs::{JobKind, Jobs};
use crate::own_writes::OwnWrites;
use crate::pending::ReconcileReason;
use crate::presets::{MarketplacePreset, OwnRemote, PresetId, PresetOrigin};
use crate::query::LibraryQuery;
use crate::reader::{Reader, ReaderCmd};
use crate::sidecar_sync::SidecarTask;
use crate::thumbs::{RenderedThumb, ThumbScope};
use crate::volumes::{SystemVolumes, VolCmd, VolumeSource, VolumeWatch};
use crate::writer::{CatalogCmd, Writer};
use crate::xmp::{LabelLang, XmpStats};

pub struct Catalog {
    cmd: Sender<CatalogCmd>,
    read: Sender<ReaderCmd>,
    vol: Sender<VolCmd>,
    events: Mutex<Receiver<CatalogEvent>>,
    threads: Vec<JoinHandle<()>>,
    /// `lumen-volumes` getrennt: beim Beenden nur begrenzt warten.
    volumes: Option<JoinHandle<()>>,
    /// Job-System (Pool, Import-Steuer-Threads, Hash-Job, `lumen-sidecar`).
    jobs: Arc<Jobs>,
    /// Angemeldete eigene Schreibvorgaenge (A61), geteilt mit der App.
    own: Arc<OwnWrites>,
    /// `cache_dir/thumbs.sqlite`.
    thumbs_db: PathBuf,
}

/// So lange wartet das Beenden hoechstens auf `lumen-volumes`. Eine
/// Abfrage kann auf einem haengenden Laufwerk (Netz, defekte Karte) im
/// Systemaufruf stehen; danach laeuft der Thread losgeloest weiter (haelt
/// weder Datenbank noch Sperre) und endet mit dem Prozess.
const VOLUMES_JOIN: Duration = Duration::from_secs(1);

/// Testhaken `__hold_write`: solange der Wert lebt, haelt der Writer seine
/// Transaktion offen.
#[doc(hidden)]
pub struct WriteHold {
    _release: Sender<()>,
}

/// So lange warten Ziel-Pruefungen hoechstens auf die erste Volume-Liste.
const TARGET_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

impl Catalog {
    /// Oeffnet asynchron auf `lumen-catalog-w` (Builder-Ruling 10): Ergebnis
    /// `CatalogEvent::Opened` bzw. `OpenFailed`. Auftraege davor werden
    /// danach abgearbeitet.
    /// Volumes kommen vom System (`SystemVolumes`), Karten bei gesetztem
    /// `LUMEN_CARD_ROOTS` aus dieser Liste.
    pub fn open(paths: CatalogPaths, notify: Notify) -> Catalog {
        Self::open_with_mode(paths, OpenMode::CreateIfMissing, notify)
    }

    /// Wie `open`, mit `OpenMode`: `MustExist` legt bei fehlendem
    /// `catalog.sqlite` nichts an und meldet `OpenFailed(Missing)` (N11).
    pub fn open_with_mode(paths: CatalogPaths, mode: OpenMode, notify: Notify) -> Catalog {
        let roots = card_roots_override(std::env::var_os(CARD_ROOTS_ENV));
        Self::build(paths, mode, notify, Box::new(SystemVolumes::new()), roots)
    }

    /// Wie `open`, aber mit eigener Volume-Quelle (Tests: `FakeVolumes`).
    #[doc(hidden)]
    pub fn new_with_volumes(
        paths: CatalogPaths,
        notify: Notify,
        volumes: Box<dyn VolumeSource>,
    ) -> Catalog {
        let roots = card_roots_override(std::env::var_os(CARD_ROOTS_ENV));
        Self::build(paths, OpenMode::CreateIfMissing, notify, volumes, roots)
    }

    /// Wie `new_with_volumes`, Karten aus dieser Liste (gleicher Pfad wie
    /// `LUMEN_CARD_ROOTS`, ohne prozessweite Variable in parallelen Tests).
    #[doc(hidden)]
    pub fn __with_card_roots(
        paths: CatalogPaths,
        notify: Notify,
        volumes: Box<dyn VolumeSource>,
        card_roots: Vec<PathBuf>,
    ) -> Catalog {
        Self::build(
            paths,
            OpenMode::CreateIfMissing,
            notify,
            volumes,
            Some(card_roots),
        )
    }

    fn build(
        paths: CatalogPaths,
        mode: OpenMode,
        notify: Notify,
        volumes: Box<dyn VolumeSource>,
        card_roots: Option<Vec<PathBuf>>,
    ) -> Catalog {
        let (ev_tx, ev_rx) = channel();
        let sink = Sink::new(ev_tx, notify);
        let (cmd, cmd_rx) = channel();
        let (read, read_rx) = channel();
        let corrupt = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::with_capacity(2);

        let hooks = Arc::new(HookRegistry::default());
        let own = Arc::new(OwnWrites::new());
        let jobs = Arc::new(Jobs::new(
            cmd.clone(),
            sink.clone(),
            hooks,
            paths.data_dir.clone(),
            &paths.cache_dir,
            Arc::clone(&own),
        ));

        *jobs
            .card_override
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = card_roots.clone();
        let thumbs_db = paths.thumbs_db();
        let reader = Reader::new(sink.clone(), Arc::clone(&corrupt));
        match std::thread::Builder::new()
            .name("lumen-catalog-read".to_owned())
            .spawn(move || reader.run(read_rx))
        {
            Ok(h) => threads.push(h),
            Err(e) => sink.send(CatalogEvent::Error(format!("Lese-Thread: {e}"))),
        }
        let writer = Writer::new(
            paths,
            mode,
            sink.clone(),
            read.clone(),
            corrupt,
            Arc::clone(&jobs),
        );
        let watch = VolumeWatch::new(
            volumes,
            card_roots,
            sink.clone(),
            cmd.clone(),
            Arc::clone(&jobs.cards),
            Arc::clone(&jobs.card_vols),
            Arc::clone(&jobs.mount_devs),
        );
        match std::thread::Builder::new()
            .name("lumen-catalog-w".to_owned())
            .spawn(move || writer.run(cmd_rx))
        {
            Ok(h) => threads.push(h),
            Err(e) => sink.send(CatalogEvent::OpenFailed(crate::OpenError::Io(format!(
                "Schreib-Thread: {e}"
            )))),
        }
        let (vol, vol_rx) = channel();
        let volumes = match std::thread::Builder::new()
            .name("lumen-volumes".to_owned())
            .spawn(move || watch.run(vol_rx))
        {
            Ok(h) => Some(h),
            Err(e) => {
                sink.send(CatalogEvent::Error(format!("Volume-Thread: {e}")));
                None
            }
        };
        jobs.start();
        Catalog {
            cmd,
            read,
            vol,
            events: Mutex::new(ev_rx),
            threads,
            volumes,
            jobs,
            own,
            thumbs_db,
        }
    }

    /// `false`: Writer beendet, der Auftrag verfaellt (nur nach
    /// shutdown/Panik); es kommt keine Antwort.
    fn send(&self, c: CatalogCmd) -> bool {
        self.cmd.send(c).is_ok()
    }

    /// Bearbeitung laden → `CatalogEvent::Edit` (ueber den Writer: sieht
    /// jedes vorher abgeschickte `upsert_edit`).
    pub fn load_edit(&self, id: ImageId, req: u64) {
        self.send(CatalogCmd::LoadEdit { id, req });
    }

    /// Bearbeitung lesen → `CatalogEvent::EditRead` (N7 Lupe, Ruling
    /// Preflight C-B1): auf `lumen-catalog-read`, wartet nie hinter Import
    /// oder Stapel auf dem Writer.
    pub fn read_edit(&self, id: ImageId, req: u64) {
        let _ = self.read.send(ReaderCmd::ReadEdit { id, req });
    }

    /// Nur nach `OpenFailed(Corrupt)` bzw. `Corrupt`: Sicherung einsetzen
    /// (`db::restore_backup`), dann erneut oeffnen.
    pub fn restore_backup(&self, backup: PathBuf) {
        self.send(CatalogCmd::RestoreBackup(backup));
    }

    /// Nur nach `OpenFailed(Corrupt)` bzw. `Corrupt`: beschaedigten Katalog
    /// beiseitelegen (`db::quarantine_and_recreate`), neu anlegen.
    pub fn recreate(&self) {
        self.send(CatalogCmd::Recreate);
    }

    /// Abfrage → `QueryDone`/`QueryFailed` mit dieser Generation.
    pub fn query(&self, q: LibraryQuery, generation: u64) {
        let _ = self.read.send(ReaderCmd::Query { q, generation });
    }

    /// Zeilen → `Rows`/`QueryFailed` mit dieser Generation.
    pub fn fetch_rows(&self, ids: Vec<ImageId>, generation: u64) {
        let _ = self.read.send(ReaderCmd::Rows { ids, generation });
    }

    /// N11 Schaerfe-Check: Bilder aus `ids` ohne gueltiges Urteil →
    /// `SharpnessCandidates` (Lese-Thread, Bloecke zu 500).
    pub fn sharpness_candidates(&self, ids: Vec<ImageId>, req: u64) {
        let _ = self.read.send(ReaderCmd::SharpnessCandidates { ids, req });
    }

    /// N11: Schaerfe-Urteil speichern → `ImagesChanged(vec![id])`, SQL-
    /// Fehler → `Error`. Bewertung, Label, Markierung und XMP bleiben.
    pub fn set_sharpness(&self, id: ImageId, rec: SharpnessRecord) {
        self.send(CatalogCmd::SetSharpness { id, rec });
    }

    /// Meta-Stapel → `MetaDone`, bei Erfolg `ImagesChanged`.
    pub fn set_meta(&self, ids: Vec<ImageId>, patch: ImageMetaPatch, req: u64) {
        self.send(CatalogCmd::SetMeta { ids, patch, req });
    }

    /// Bearbeitung speichern (N7: nur bei passender erwarteter Revision,
    /// `None` = es darf noch keine Zeile geben) → `EditStored` +
    /// `ImagesChanged`, bei falscher Revision `EditConflict` (nichts
    /// geschrieben), sonst `Error`.
    pub fn upsert_edit(
        &self,
        id: ImageId,
        state: &ImageEditState,
        at_ms: i64,
        expected_revision: Option<i64>,
        req: u64,
    ) {
        self.send(CatalogCmd::UpsertEdit {
            id,
            state: Box::new(state.clone()),
            at_ms,
            expected: expected_revision,
            req,
        });
    }

    /// Presets lesen (N7, `lumen-catalog-read`) → `PresetsListed` bzw.
    /// `PresetFailed`.
    pub fn list_presets(&self, req: u64) {
        let _ = self.read.send(ReaderCmd::ListPresets { req });
    }

    /// Preset anlegen (Name wird getrimmt) → `PresetCreated` bzw.
    /// `PresetFailed` (`NameTaken`, …). `false`: Writer beendet, keine
    /// Antwort (N7 Task 13).
    pub fn create_preset(
        &self,
        name: String,
        body: PresetBody,
        origin: PresetOrigin,
        req: u64,
    ) -> bool {
        self.send(CatalogCmd::CreatePreset {
            name,
            body: Box::new(body),
            origin,
            req,
        })
    }

    /// Body ersetzen (Name, Herkunft, `builtin_key` bleiben) →
    /// `PresetChanged` bzw. `PresetFailed`; `false` wie `create_preset`.
    pub fn replace_preset_body(&self, id: PresetId, body: PresetBody, req: u64) -> bool {
        self.send(CatalogCmd::ReplacePresetBody {
            id,
            body: Box::new(body),
            req,
        })
    }

    /// Preset loeschen (Default: Tombstone) → `PresetDeleted` bzw.
    /// `PresetFailed`; `false` wie `create_preset`.
    pub fn delete_preset(&self, id: PresetId, req: u64) -> bool {
        self.send(CatalogCmd::DeletePreset { id, req })
    }

    /// Preset aus dem Marketplace anlegen (N9, M7.4) →
    /// `MarketplacePresetAdded` (`Added` bzw. `AlreadyPresent` bei gleicher
    /// Server-ID); `false` wie `create_preset`.
    pub fn add_marketplace_preset(&self, dl: MarketplacePreset, req: u64) -> bool {
        self.send(CatalogCmd::AddMarketplacePreset {
            dl: Box::new(dl),
            req,
        })
    }

    /// Server-ID eines eigenen Presets (`own`/`yaml`) mit `publishedAt` des
    /// Servers (ms UTC) und Konto-Merkmal setzen bzw. mit `None` loeschen
    /// (N9) → `PresetChanged` bzw. `PresetFailed` (`NotFound` auch bei
    /// anderer Herkunft); `false` wie `create_preset`.
    pub fn set_preset_remote(&self, id: PresetId, remote: Option<OwnRemote>, req: u64) -> bool {
        self.send(CatalogCmd::SetPresetRemote { id, remote, req })
    }

    /// Nur aus dem Katalog (O2 = a) → `MetaDone`, `ImagesRemoved`, `Folders`.
    pub fn remove_images(&self, ids: Vec<ImageId>, req: u64) {
        self.send(CatalogCmd::RemoveImages { ids, req });
    }

    /// Karte bis zu ihrem Aushaengen ignorieren: kein weiteres
    /// `CardDetected` fuer sie (auch nicht nach Neu-Einhaengen an anderer
    /// Stelle), bis `CardGone` kam. Unbekannte Karten: ohne Wirkung.
    pub fn dismiss_card(&self, card: CardId) {
        let _ = self.vol.send(VolCmd::Dismiss(card));
    }

    /// Karten-Scan fuer den Import-Dialog → `Job` („Aufnahmedaten werden
    /// gelesen …“), `CardScan`, `JobDone { CardScan }`.
    pub fn card_scan(&self, card: CardId, target_root: PathBuf) -> JobId {
        self.jobs.spawn_card_scan(card, target_root)
    }

    /// Kamera-Import der gewaehlten Tage → `Job`, `ImagesAdded`,
    /// `JobDone { CardImport }` (mit `import_id`).
    pub fn card_import(&self, plan: CardImportPlan) -> JobId {
        self.jobs.spawn_card_import(plan)
    }

    /// Freier Platz am Pfad (bzw. naechsten existierenden Vorfahren) →
    /// `FreeSpace { req, path, bytes }`.
    pub fn free_space(&self, path: PathBuf, req: u64) {
        let sink = self.jobs.sink.clone();
        self.jobs.spawn_task("lumen-free-space", move || {
            let bytes = free_bytes(&path);
            sink.send(CatalogEvent::FreeSpace { req, path, bytes });
        });
    }

    /// Fotos-Wurzel des Kamera-Imports setzen: Ordner anlegen (auf einem
    /// Thread) → `MetaDone { req }`; die Wurzel zaehlt fuer das
    /// Temp-Aufraeumen. Liegt `root` auf einer Karte (A47), wird nichts
    /// angelegt und `MetaDone` traegt `Err(card::TARGET_ON_CARD_TEXT)`.
    pub fn set_photo_root(&self, root: PathBuf, req: u64) {
        let sink = self.jobs.sink.clone();
        let jobs = Arc::clone(&self.jobs);
        self.jobs.spawn_task("lumen-photo-root", move || {
            let result = jobs
                .check_target(&root, TARGET_WAIT)
                .and_then(|()| {
                    std::fs::create_dir_all(&root)
                        .map_err(|e| format!("Ordner nicht anlegbar: {e}"))
                })
                .map(|()| {
                    *jobs
                        .photo_root
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(root.clone());
                });
            sink.send(CatalogEvent::MetaDone { req, result });
        });
    }

    /// Liegt `path` auf einer Speicherkarte (A47)? Gleiche Pruefung wie
    /// `set_photo_root` und der Kamera-Import, gegen den aktuellen Stand
    /// (ohne Warten; vor der ersten Volume-Liste nur Pfadliste und Karten).
    /// Loest Pfade kanonisch auf (Dateizugriffe): nicht aus `ui()` rufen.
    pub fn target_on_card(&self, path: &std::path::Path) -> bool {
        crate::card::on_card(path, &self.card_guard_roots())
    }

    /// Wurzeln, unter denen Lumen nie schreibt (A47), ohne Dateizugriff:
    /// wer pruefen will, ruft `card::on_card(pfad, &wurzeln)` auf einem
    /// Hilfs-Thread (YAML-Export auf `lumen-io`, Abschluss-Review Nachlauf
    /// app-data 7). Gleicher Stand wie `target_on_card`.
    pub fn card_guard_roots(&self) -> Vec<std::path::PathBuf> {
        self.jobs.guard_roots().unwrap_or_else(|| {
            let over = self
                .jobs
                .card_override
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let cards = self
                .jobs
                .cards
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            crate::card::guard_roots(over.as_deref(), &cards, &[])
        })
    }

    /// Ordner in den Katalog aufnehmen (Referenz-Import, drei Phasen) →
    /// `Job`-Fortschritt, `ImagesAdded`, `JobDone`. Liegt der kanonische
    /// Ordner schon im Katalog, wird daraus ein Neu-Einlesen: alle Ereignisse
    /// dieses Jobs tragen `JobKind::Rescan`.
    pub fn import_folder(&self, root: PathBuf) -> JobId {
        self.jobs.spawn_import(Target::Path(root), JobKind::Import)
    }

    /// Katalog-Ordner neu einlesen (neue, geaenderte, fehlende Dateien).
    pub fn rescan_folder(&self, id: FolderId) -> JobId {
        self.jobs.spawn_import(Target::Folder(id), JobKind::Rescan)
    }

    /// Ordner samt Teilbaum nur aus dem Katalog nehmen (O2 = a): laufende
    /// Jobs dieses Teilbaums werden abgebrochen → `MetaDone`,
    /// `ImagesRemoved`, `Folders`, `SourceCounts`.
    pub fn remove_folder(&self, id: FolderId, req: u64) {
        self.send(CatalogCmd::RemoveFolder { id, req });
    }

    /// Sichtbare Bilder zuerst in Phase 2 (ersetzt die vorige Liste).
    pub fn prioritize(&self, visible: Vec<ImageId>) {
        self.jobs.prioritize(visible);
    }

    /// CPU-Budget (Kernzahlen und Interaktion aus der App, A68).
    pub fn set_cpu(&self, budget: CpuBudget) {
        self.jobs.set_budget(budget);
    }

    /// Job abbrechen (unbekannte Kennung: ohne Wirkung) → `JobDone` mit
    /// `cancelled`.
    pub fn cancel(&self, job: JobId) {
        self.jobs.cancel(job);
    }

    /// Fingerabdruck aus dem Editor (`StageEvent::Fingerprint`): uebernommen,
    /// wenn Groesse und mtime zur Zeile passen.
    pub fn take_fingerprint(&self, id: ImageId, size: u64, mtime_ns: i64, sha: [u8; 32]) {
        self.send(CatalogCmd::TakeFingerprint {
            id,
            size,
            mtime_ns,
            sha,
        });
    }

    /// Angemeldete eigene Schreibvorgaenge: die App meldet dort jede
    /// `.lumen` an, bevor `lumen-io` sie schreibt (Pfad, Laenge, SHA-256 des
    /// Inhalts, A61); ein Abgleich, der genau diese Datei findet, aendert
    /// nichts.
    pub fn own_writes(&self) -> Arc<OwnWrites> {
        Arc::clone(&self.own)
    }

    /// Abgleich ausloesen: Neuversuch der `pending_writes` im Bereich (Fokus:
    /// alle eingehaengten Volumes, `VolumeOnline`: das Volume, `Rescan`:
    /// Teilbaum des Ordners) → `PendingWrites`, wenn es etwas zu schreiben
    /// gibt; danach Auflisten + `diff` (Task 18) auf `lumen-reconcile`:
    /// `Focus` = Wurzeln ohne gesunden Watcher (Wechseldatentraeger, Netz,
    /// Watcher-Fehler), hoechstens alle 60 s (A29); `VolumeOnline` = Wurzeln
    /// des Volumes; `Rescan` = Teilbaum des Ordners → `ImagesChanged`,
    /// `ImagesAdded`, `Moved`. `Start` tut nichts: Neuversuch und Abgleich
    /// beim Start (erster Volume-Stand) und beim Einhaengen macht der
    /// Katalog selbst.
    pub fn reconcile(&self, reason: ReconcileReason) {
        self.send(CatalogCmd::Reconcile(reason));
    }

    /// Die App hat die Begleitdatei des Standes `version` (Revision und
    /// `edit_hash`) geschrieben (`lumen-io`). Ruling 10: passen Revision und
    /// Hash, Signatur und `savedAt` merken, Neuversuch erledigt, beim
    /// Rueckgaengig-Datensatz die SHA-256 merken (`new_sidecar_sha256`).
    /// Sonst (Zeile weg, neuere Revision oder anderer Stand mit derselben
    /// Revision nach geloeschter Zeile, Abschluss-Review R2 catalog 1) nichts
    /// stempeln, bei vorhandener Zeile neuen Neuversuch anlegen, das Loeschen
    /// der Datei dauerhaft vormerken und `SidecarObsolete` melden.
    pub fn sidecar_written(
        &self,
        id: ImageId,
        version: EditVersion,
        sig: DiskState,
        saved_at: String,
    ) {
        self.send(CatalogCmd::SidecarWritten {
            id,
            version,
            sig,
            saved_at,
        });
    }

    /// Die App hat eine veraltete Begleitdatei (`SidecarObsolete`)
    /// behandelt: geloescht oder sie hat nicht mehr diese SHA-256. Die
    /// vorgemerkte Loeschung mit genau dieser SHA-256 entfaellt.
    pub fn sidecar_delete_done(&self, id: ImageId, sha256: [u8; 32]) {
        self.send(CatalogCmd::SidecarDeleteDone { id, sha256 });
    }

    /// Preset `preset` mit den Gruppen `groups` auf `ids` anwenden (Spec
    /// „Batch-Apply“, eine Transaktion, alles oder nichts) →
    /// `BatchApplied` + `ImagesChanged(ids)` + ggf. `PendingWrites`, sonst
    /// `BatchFailed` (nichts geschrieben). `false`: Writer beendet, keine
    /// Antwort (Abschluss-Review Nachlauf app-data 6, wie `create_preset`).
    pub fn apply_batch(
        &self,
        ids: Vec<ImageId>,
        preset: PresetId,
        groups: GroupSet,
        req: u64,
    ) -> bool {
        self.send(CatalogCmd::ApplyBatch {
            ids,
            preset,
            groups,
            req,
        })
    }

    /// Gibt es eine rueckgaengig zu machende Anwendung? →
    /// `BatchUndoStatus` (ein ungueltiger Datensatz wird dabei geloescht,
    /// Ruling 19; ueber den Writer). `false` wie `apply_batch`.
    pub fn batch_undo_status(&self, req: u64) -> bool {
        self.send(CatalogCmd::BatchUndoStatus { req })
    }

    /// Letzte Anwendung zuruecknehmen → `BatchUndone` + `ImagesChanged` +
    /// ggf. `PendingWrites`/`SidecarObsolete`, sonst `BatchUndoFailed`.
    /// `false` wie `apply_batch`.
    pub fn undo_batch(&self, req: u64) -> bool {
        self.send(CatalogCmd::UndoBatch { req })
    }

    /// Die App konnte die Begleitdatei nicht schreiben (ausser „neuere
    /// Version“/„nicht lesbar“, die nie schreiben): Eintrag in
    /// `pending_writes` (nie auf Karten-Volumes, A47).
    pub fn sidecar_failed(&self, id: ImageId) {
        self.send(CatalogCmd::SidecarFailed(id));
    }

    /// „Bewertungen in XMP schreiben“ (`import.xmp_write`, Standard an, O1 =
    /// b): aus verwirft offene XMP-Auftraege, an schreibt nichts
    /// rueckwirkend (erst die naechste Meta-Aenderung eines Bildes, A74).
    /// Ohne Aufruf gilt an.
    pub fn set_xmp_write(&self, on: bool) {
        self.send(CatalogCmd::SetXmpWrite(on));
    }

    /// Sprache neuer `xmp:Label`-Werte (`import.xmp_label_names`, A62; eine
    /// Datei mit erkanntem Label behaelt ihre Schreibweise).
    pub fn set_xmp_label_lang(&self, lang: LabelLang) {
        self.send(CatalogCmd::SetXmpLabelLang(lang));
    }

    /// Vom Editor bzw. Hintergrund-Renderer erzeugtes Vorschaubild
    /// speichern → `ThumbStored`. Passt `t.src_sig` nicht mehr zur
    /// Dateiversion, die der Katalog kennt (Datei inzwischen geaendert),
    /// wird es verworfen und neu beauftragt (`ThumbWanted`).
    pub fn store_thumb(&self, id: ImageId, t: RenderedThumb) {
        self.send(CatalogCmd::StoreRendered {
            id,
            thumb: Box::new(t),
        });
    }

    /// 1600er gewuenscht (Kachel × dpr >= 480, Builder-Ruling 13, bzw.
    /// N7-Lupe): aus der eingebetteten Vorschau im Pool (nie hochskaliert),
    /// fuer Bilder mit Bearbeitung als `ThumbWanted { Developed }` → danach
    /// `ThumbStored`.
    pub fn want_1600(&self, id: ImageId) {
        self.send(CatalogCmd::Want1600(id));
    }

    /// „Vorschaubilder neu erzeugen“ fuer Auswahl bzw. Quelle → `Job`
    /// (`JobKind::Thumbs`), `ThumbStored`/`ThumbWanted`, `JobDone`.
    pub fn rebuild_thumbs(&self, scope: ThumbScope) -> JobId {
        self.jobs.spawn_rebuild(scope)
    }

    /// 1600er-Dateien auf hoechstens `max_bytes` raeumen (LRU nach
    /// `last_used_at`); die Grenze gilt danach auch fuer jeden neuen 1600er
    /// (`[cache] thumbs_1600_max_mb`).
    pub fn evict_1600(&self, max_bytes: u64) {
        self.send(CatalogCmd::Evict1600(max_bytes));
    }

    /// Cache-Datei fuer die lesenden App-Threads (`ThumbCache::open_reader`).
    pub fn thumbs_path(&self) -> PathBuf {
        self.thumbs_db.clone()
    }

    /// Testhaken: andere Decoder fuer Phase 2 und Vorschaubild-Auftraege.
    #[doc(hidden)]
    pub fn __set_decoders(&self, reg: lumen_raw::DecoderRegistry) {
        self.jobs.phase2.set_decoders(reg);
    }

    /// Testhaken: Begleitdateien dieser Bilder gegen den Katalog abgleichen
    /// (externe Aenderung; Watcher und Abgleich schicken denselben Auftrag). Kehrt
    /// zurueck, wenn der Writer das Ergebnis geschrieben hat.
    #[doc(hidden)]
    pub fn __check_sidecars(&self, ids: Vec<ImageId>) {
        let (done, wait) = sync_channel(1);
        self.jobs.sidecar(SidecarTask::Check {
            ids,
            done: Some(done),
        });
        let _ = wait.recv();
        self.__writer_barrier();
    }

    /// Testhaken: XMP-Dateien dieser Bilder gegen den Katalog abgleichen
    /// (Watcher und Abgleich schicken denselben Auftrag). Kehrt zurueck, wenn
    /// der Writer das Ergebnis geschrieben hat.
    #[doc(hidden)]
    pub fn __check_xmp(&self, ids: Vec<ImageId>) {
        let (done, wait) = sync_channel(1);
        self.jobs.sidecar(SidecarTask::CheckXmp {
            ids,
            done: Some(done),
        });
        let _ = wait.recv();
        self.__writer_barrier();
    }

    /// Testhaken: Zaehler von XMP-Schreiben und -Abgleich.
    #[doc(hidden)]
    pub fn __xmp_stats(&self) -> XmpStats {
        self.jobs.xmp_stats()
    }

    /// Testhaken: ueberwachte Wurzeln (kanonische Pfade).
    #[doc(hidden)]
    pub fn __watched_roots(&self) -> Vec<PathBuf> {
        self.jobs.watched()
    }

    /// Testhaken: Watcher an/aus (aus = alle Ueberwachungen weg, Ereignisse
    /// verworfen; an = Wurzeln neu anlegen).
    #[doc(hidden)]
    pub fn __watch_enabled(&self, on: bool) {
        self.jobs.watch(crate::watch::WatchMsg::Enabled(on));
    }

    /// Testhaken: Rescan-/Ueberlauf-Ereignis fuer die Wurzel dieses Pfades.
    #[doc(hidden)]
    pub fn __watch_inject_rescan(&self, path: PathBuf) {
        self.jobs.watch(crate::watch::WatchMsg::Inject(path));
    }

    /// Testhaken: das Hinzufuegen einer Ueberwachung scheitert mit der
    /// inotify-Grenze (`ENOSPC`), solange gesetzt.
    #[doc(hidden)]
    pub fn __watch_fail_limit(&self, on: bool) {
        self.jobs.set_watch_fail_limit(on);
    }

    /// Testhaken: Zaehler des Watchers.
    #[doc(hidden)]
    pub fn __watch_stats(&self) -> crate::WatchStats {
        self.jobs.watch_stats()
    }

    /// Selbsttest (A72): Dauer des letzten Hinzufuegens von Ueberwachungen
    /// in ms (unter Windows inklusive Datei-ID-Cache), `None` = noch keins.
    #[doc(hidden)]
    pub fn __watch_start_ms(&self) -> Option<i64> {
        self.jobs.watch_start_ms()
    }

    /// Alle angefallenen Ereignisse (nur aus `logic()`).
    pub fn poll(&self) -> Vec<CatalogEvent> {
        match self.events.lock() {
            Ok(rx) => rx.try_iter().collect(),
            Err(p) => p.into_inner().try_iter().collect(),
        }
    }

    /// Warteschlange abarbeiten, sauber schliessen (`db::close`), Threads
    /// beenden. Blockiert bis dahin (auf `lumen-volumes` hoechstens
    /// `VOLUMES_JOIN`).
    pub fn shutdown(self) {
        drop(self);
    }

    /// Testhaken: `Writer::volume_for_path` (Volume-Zeile finden oder
    /// anlegen). Blockiert bis zur Antwort; Fehler → `None`.
    #[doc(hidden)]
    pub fn __volume_for_path(&self, path: PathBuf) -> Option<(crate::VolumeId, String)> {
        let (reply, answer) = sync_channel(1);
        self.send(CatalogCmd::VolumeForPath { path, reply });
        answer.recv().ok().and_then(Result::ok).flatten()
    }

    /// Interne Hook-Registries (Tests).
    #[doc(hidden)]
    pub fn __hooks(&self) -> &HookRegistry {
        &self.jobs.hooks
    }

    /// Testhaken: Phase 1 wartet nach jedem geschriebenen Buendel, solange
    /// gesetzt.
    #[doc(hidden)]
    pub fn __hold_phase1(&self, on: bool) {
        self.jobs.set_hold1(on);
    }

    /// Testhaken: der Pool nimmt keine Phase-2-Arbeit, solange gesetzt.
    #[doc(hidden)]
    pub fn __hold_phase2(&self, on: bool) {
        self.jobs.set_hold2(on);
    }

    /// Testhaken: Groessen der geschriebenen Phase-2-Buendel.
    #[doc(hidden)]
    pub fn __phase2_bundles(&self) -> Vec<usize> {
        self.jobs.phase2_bundles()
    }

    /// Testhaken: Reihenfolge, in der der Pool Bilder bearbeitet hat.
    #[doc(hidden)]
    pub fn __phase2_order(&self) -> Vec<ImageId> {
        self.jobs.phase2_order()
    }

    /// Testhaken: laeuft im Hash-Job nach der ersten Groessenpruefung, vor
    /// dem Hashen.
    #[doc(hidden)]
    #[allow(clippy::type_complexity)]
    pub fn __on_hash(&self, f: Option<Box<dyn Fn(&std::path::Path) + Send + Sync>>) {
        self.jobs.set_on_hash(f.map(Arc::from));
    }

    /// Testhaken: die n-te Kopie (0-basiert) des naechsten Kamera-Imports
    /// scheitert vor dem `rename` (Temp geloescht, Job bricht ab).
    #[doc(hidden)]
    pub fn __fail_before_rename(&self, n: usize) {
        self.jobs.card_hooks_mut().fail_before_rename = Some(n);
    }

    /// Testhaken: vor jeder Kartendatei (Index, Quellpfad).
    #[doc(hidden)]
    #[allow(clippy::type_complexity)]
    pub fn __on_card_copy(&self, f: Option<Arc<dyn Fn(usize, &std::path::Path) + Send + Sync>>) {
        self.jobs.card_hooks_mut().before_copy = f;
    }

    /// Testhaken: direkt nach dem `rename` einer Kopie (Endname).
    #[doc(hidden)]
    #[allow(clippy::type_complexity)]
    pub fn __after_card_rename(&self, f: Option<Arc<dyn Fn(&std::path::Path) + Send + Sync>>) {
        self.jobs.card_hooks_mut().after_rename = f;
    }

    /// Testhaken: direkt vor jedem Umbenennungsversuch des Kamera-Imports.
    #[doc(hidden)]
    #[allow(clippy::type_complexity)]
    pub fn __before_card_rename(&self, f: Option<Arc<dyn Fn(&std::path::Path) + Send + Sync>>) {
        self.jobs.card_hooks_mut().before_rename = f;
    }

    /// Testhaken: nach jedem geschriebenen Kopierpuffer (Quelle, Bytes).
    #[doc(hidden)]
    #[allow(clippy::type_complexity)]
    pub fn __after_card_buffer(&self, f: Option<Arc<dyn Fn(&std::path::Path, u64) + Send + Sync>>) {
        self.jobs.card_hooks_mut().after_buffer = f;
    }

    /// Testhaken: Schreiben der n-ten Kopie scheitert mit „Platte voll“.
    #[doc(hidden)]
    pub fn __fail_card_write_full(&self, n: usize) {
        self.jobs.card_hooks_mut().fail_write_full = Some(n);
    }

    /// Testhaken: `st_dev` eines Einhaengepunkts vortaeuschen (`None` =
    /// echter Wert), z. B. „ausgehaengt, leerer Ordner bleibt“.
    #[doc(hidden)]
    pub fn __fake_mount_dev(&self, mount: PathBuf, dev: Option<u64>) {
        self.jobs.fake_mount_dev(mount, dev);
    }

    /// Testhaken: der naechste `restore_backup` scheitert beim letzten
    /// Umbenennen, und auch das Zurueckholen des alten Katalogs scheitert
    /// (CATALOGA-5/9: kein Neu-Oeffnen, `OpenFailed(Corrupt)`).
    #[doc(hidden)]
    pub fn __fail_restore_final(&self) {
        self.jobs
            .restore_fail_final
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Testhaken: laeuft im Abgleich direkt nach dem Lesen eines Ordners,
    /// vor dem Apply an den Writer.
    #[doc(hidden)]
    #[allow(clippy::type_complexity)]
    pub fn __after_reconcile_list(&self, f: Option<Arc<dyn Fn(&std::path::Path) + Send + Sync>>) {
        *self
            .jobs
            .after_reconcile_list
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = f;
    }

    /// Testhaken: Zugriffe auf Kartendateien beim Kamera-Import.
    #[doc(hidden)]
    pub fn __card_read_stats(&self) -> CardReadStats {
        self.jobs
            .card_reads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Testhaken: Aufrufe des Umschluesselns nach einem Hash (A70).
    #[doc(hidden)]
    pub fn __rekey_count(&self) -> usize {
        self.jobs.rekeys.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Testhaken: `insert_from_watcher` fuer einen kanonischen Pfad (A44).
    /// Blockiert bis zur Antwort.
    #[doc(hidden)]
    pub fn __insert_from_watcher(&self, path: PathBuf) -> Option<ImageId> {
        let (reply, answer) = sync_channel(1);
        self.send(CatalogCmd::InsertFromWatcher { path, reply });
        answer.recv().ok().flatten()
    }

    /// Testhaken: kehrt zurueck, sobald der Writer alles davor erledigt hat.
    #[doc(hidden)]
    pub fn __writer_barrier(&self) {
        let (reply, answer) = sync_channel(1);
        self.send(CatalogCmd::Barrier(reply));
        let _ = answer.recv();
    }

    /// Testhaken: der naechste Schreibvorgang scheitert mit `SQLITE_FULL`.
    #[doc(hidden)]
    pub fn __inject_sqlite_full(&self) {
        self.send(CatalogCmd::InjectFault(ErrorCode::DiskFull));
    }

    /// Testhaken: der naechste Schreibvorgang scheitert mit `SQLITE_CORRUPT`.
    #[doc(hidden)]
    pub fn __inject_sqlite_corrupt(&self) {
        self.send(CatalogCmd::InjectFault(ErrorCode::DatabaseCorrupt));
    }

    /// Testhaken: Writer fuegt `rows` Zeilen in eine Transaktion ein und haelt
    /// sie offen, bis der Rueckgabewert fallen gelassen wird (dann Rollback).
    /// Kehrt zurueck, sobald die Zeilen eingefuegt sind.
    #[doc(hidden)]
    pub fn __hold_write(&self, rows: usize) -> WriteHold {
        let (ready, is_ready) = sync_channel(1);
        let (release, wait) = channel();
        self.send(CatalogCmd::Hold {
            rows,
            ready,
            release: wait,
        });
        let _ = is_ready.recv();
        WriteHold { _release: release }
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        // Jobs zuerst (sie warten ggf. auf Antworten des Writers), dann die
        // Warteschlange des Writers abarbeiten und schliessen.
        self.jobs.shutdown();
        let _ = self.cmd.send(CatalogCmd::Shutdown);
        let _ = self.vol.send(VolCmd::Stop);
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
        if let Some(h) = self.volumes.take() {
            let end = Instant::now() + VOLUMES_JOIN;
            while !h.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}

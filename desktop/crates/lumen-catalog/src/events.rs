//! Ereignisse des Katalogs an die App (`Catalog::poll`, nur aus `logic()`).
//! Jedes Ereignis weckt die App ueber `Notify` (genau ein Aufruf je
//! Ereignis).

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use lumen_core::edit_state::ImageEditState;

use crate::Notify;
use crate::OpenError;
use crate::batch::{BatchDbError, BatchOutcome, BatchUndoInfo, UndoError};
use crate::card::{CardId, CardInfo};
use crate::card_import::CardScanResult;
use crate::db::OpenInfo;
use crate::edits::{EditRow, EditVersion};
use crate::ids::{FolderId, ImageId, ImportId, JobId, VolumeId};
use crate::jobs::{JobKind, JobProgress, JobSummary};
use crate::presets::{AddOutcome, PresetDbError, PresetId, PresetRow};
use crate::query::QueryResult;
use crate::schema::{ImageRow, SharpCandidate};
use crate::thumbs::ThumbKind;
use crate::volumes::VolumeStatus;

/// Spaetere Tasks ergaenzen Varianten (Jobs, Volumes, Karten, Vorschaubilder,
/// Watcher). `generation` = Generation der Abfrage (Plan: `gen`, in Edition
/// 2024 reserviert, Ruling Task 3).
/// Gemerkte Signatur der Begleitdatei eines Bildes (`edits.sidecar_saved_at`,
/// `sidecar_len`, `sidecar_mtime_ns`, `sidecar_sha256`). Verglichen wird
/// Laenge + SHA-256 des Inhalts (wie `OwnWrites`); `mtime_ns` nur zur
/// Auskunft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSidecar {
    pub saved_at: Option<String>,
    pub len: u64,
    pub mtime_ns: Option<i64>,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq)]
pub enum CatalogEvent {
    /// Katalog offen (auch nach `restore_backup`/`recreate`).
    Opened(OpenInfo),
    /// Oeffnen gescheitert; nach `Corrupt` sind `restore_backup`/`recreate`
    /// moeglich.
    OpenFailed(OpenError),
    QueryDone(QueryResult),
    /// Abfrage oder Seitenabruf gescheitert (`library-retry`).
    QueryFailed {
        generation: u64,
        msg: String,
    },
    /// Zeilen in der Reihenfolge der angefragten IDs (unbekannte fehlen).
    Rows {
        generation: u64,
        rows: Vec<ImageRow>,
    },
    /// Antwort auf `set_meta` und `remove_images`; `Err` = Text fuer
    /// „Änderung nicht gespeichert: <Grund>“.
    MetaDone {
        req: u64,
        result: Result<(), String>,
    },
    EditStored {
        req: u64,
        id: ImageId,
        revision: i64,
        edit_hash: [u8; 32],
    },
    /// Antwort auf `upsert_edit`, wenn die erwartete Revision nicht passt
    /// (N7): nichts geschrieben; `current_revision` 0 = keine Zeile.
    EditConflict {
        req: u64,
        id: ImageId,
        current_revision: i64,
    },
    /// Antwort auf `upsert_edit`, wenn der Writer nicht schreiben konnte
    /// (BUSY, voll, beschaedigt, nicht offen; N7 Task 10): nichts
    /// geschrieben. Zusaetzlich kommt wie bisher `Error(msg)`.
    EditFailed {
        req: u64,
        id: ImageId,
        msg: String,
    },
    /// Antwort auf `list_presets` (N7, Lese-Thread), sortiert.
    PresetsListed {
        req: u64,
        presets: Vec<PresetRow>,
    },
    /// Antwort auf `create_preset`.
    PresetCreated {
        req: u64,
        preset: PresetRow,
    },
    /// Antwort auf `replace_preset_body`.
    PresetChanged {
        req: u64,
        preset: PresetRow,
    },
    /// Antwort auf `delete_preset`.
    PresetDeleted {
        req: u64,
        id: PresetId,
    },
    /// Antwort auf `add_marketplace_preset` (N9, M7.4); Fehler als Text
    /// fuer die App.
    MarketplacePresetAdded {
        req: u64,
        result: Result<AddOutcome, String>,
    },
    /// Ein Preset-Befehl ist gescheitert (Text: `PresetDbError::text`).
    PresetFailed {
        req: u64,
        err: PresetDbError,
    },
    /// Antwort auf `load_edit`; `revision` 0 = keine Zeile. Stand als `Box`
    /// (sonst waere jedes Ereignis > 500 Byte, clippy `large_enum_variant`).
    /// `sidecar` = gemerkte Signatur der zuletzt geschriebenen bzw.
    /// uebernommenen Begleitdatei (`edits.sidecar_*`), `None` ohne Zeile oder
    /// solange keine geschrieben wurde; der Editor vergleicht sie beim
    /// Oeffnen mit der Datei (Spec „Oeffnen im Editor … Signaturpruefung“).
    Edit {
        req: u64,
        id: ImageId,
        state: Option<Box<ImageEditState>>,
        revision: i64,
        sidecar: Option<StoredSidecar>,
    },
    /// Antwort auf `read_edit` (N7, Lese-Thread): Zeile oder `None` ohne
    /// Bearbeitung bzw. bei Lesefehler (dann zusaetzlich `Error`). Als
    /// `Box` wie `Edit` (clippy `large_enum_variant`).
    EditRead {
        req: u64,
        id: ImageId,
        row: Option<Box<EditRow>>,
    },
    /// Neue Bilder im Katalog (Import: je geschriebenem Buendel mit neuen
    /// Zeilen).
    ImagesAdded,
    /// Meta oder Bearbeitung dieser Bilder geaendert (jede erfolgreiche
    /// Schreibaenderung; N7-Stapel-Undo haengt sich daran).
    ImagesChanged(Vec<ImageId>),
    /// N11: Antwort auf `sharpness_candidates` (Lese-Thread): Bilder ohne
    /// gueltiges Schaerfe-Urteil in angefragter Reihenfolge, `valid` = Zahl
    /// der angefragten Bilder mit gueltigem Urteil (unbekannte IDs zaehlen
    /// nirgends). Bei Lesefehler zusaetzlich `Error` und leere Antwort.
    SharpnessCandidates {
        req: u64,
        items: Vec<SharpCandidate>,
        valid: usize,
    },
    ImagesRemoved(Vec<ImageId>),
    /// Ordnerbaum (nach dem Oeffnen und nach Aenderungen der Zaehler).
    Folders(Vec<FolderNode>),
    /// Zustand aller Katalog-Volumes: nach dem Oeffnen und bei jeder
    /// Aenderung (online/offline, Einhaengepunkt, Label, Art, Karte).
    Volumes(Vec<VolumeStatus>),
    /// Karte eingesteckt (oder an anderer Stelle neu eingehaengt). Nie fuer
    /// eine ignorierte Karte vor ihrem Aushaengen.
    CardDetected(CardInfo),
    /// Karte ausgehaengt; ein `dismiss_card` verfaellt damit.
    CardGone(CardId),
    /// Ergebnis von `card_scan` (vor dem `JobDone { CardScan }`).
    CardScan {
        job: JobId,
        result: Box<CardScanResult>,
    },
    /// Antwort auf `free_space`: freie Bytes am Pfad (bzw. naechsten
    /// existierenden Vorfahren), `None` = nicht ermittelbar.
    FreeSpace {
        req: u64,
        path: PathBuf,
        bytes: Option<u64>,
    },
    /// Fortschritt eines Hintergrund-Jobs (gedrosselt).
    Job(JobProgress),
    /// Job beendet (auch abgebrochen). Die App leitet `AppEvent::ImportDone`
    /// (Plugin-Ereignis + Ende-Ansage) nur aus `kind: Import | CardImport`
    /// mit `summary.import_id: Some(_)` ab; ein Import eines schon
    /// katalogisierten Ordners meldet `Rescan`, das Fortsetzen offener
    /// Metadaten nach Start/Einhaengen `Reconcile` (ohne `import_id`).
    JobDone {
        job: JobId,
        kind: JobKind,
        summary: JobSummary,
    },
    /// Zahlen der Quellenleiste: nach dem Oeffnen und nach jeder Aenderung
    /// einer Zahl. `last_import` = juengster Import mit Bildern und seine
    /// heutige Bildzahl.
    SourceCounts {
        all: u64,
        last_import: Option<(ImportId, u64)>,
        missing: u64,
    },
    /// Liegengebliebene Begleitdateien (Neuversuch nach Start, Volume
    /// online, `reconcile`, Batch): Bild, Foto-Pfad, Katalog-Stand und dessen
    /// Version (Revision + `edit_hash`, Ruling 10). Die App schreibt ueber
    /// `lumen-io` und meldet `sidecar_written(id, version, …)` bzw.
    /// `sidecar_failed`.
    PendingWrites {
        sidecar: Vec<(ImageId, PathBuf, ImageEditState, EditVersion)>,
    },
    /// Eine geschriebene Begleitdatei gehoert zu keinem Katalog-Stand mehr
    /// (Ruling 10: `sidecar_written` mit veralteter Revision bzw. ohne
    /// Zeile; Rueckgaengig eines Batch fuer Bilder ohne vorherigen Stand).
    /// `photo` = Foto-Pfad (letzter Einhaengepunkt); die App loescht die
    /// Begleitdatei ueber `lumen-io` nur, wenn ihre SHA-256 gleich ist, und
    /// meldet danach `sidecar_delete_done`. Das Loeschen ist dauerhaft
    /// vorgemerkt (`pending_deletes`, nach Rueckgaengig und bei jeder
    /// veralteten Meldung, auch mit vorhandenem Stand: Abschluss-Review
    /// Nachlauf catalog 1; je Bild eine Vormerkung je SHA-256, also ggf.
    /// mehrere Meldungen fuer ein Foto, Nachlauf 2 catalog 3) und kommt nach
    /// jedem Start bzw. Volume-online erneut, ausserdem sofort, wenn Import
    /// oder Abgleich die vorgemerkte Datei antreffen (auch nach dem
    /// Uebernehmen der Vormerkung eines entfernten Bildes, Nachlauf 2
    /// catalog 2); bis dahin uebernimmt der Abgleich die Datei nicht.
    /// `on_card`: Karten-Volume, nie neben dem Foto loeschen (A47), nur die
    /// eigene Ausweichdatei.
    SidecarObsolete {
        id: ImageId,
        photo: PathBuf,
        sha256: [u8; 32],
        on_card: bool,
    },
    /// `Catalog::apply_batch` gespeichert (eine Transaktion); danach
    /// `ImagesChanged(ids)` und ggf. `PendingWrites`.
    BatchApplied {
        req: u64,
        outcome: BatchOutcome,
    },
    /// `Catalog::apply_batch` gescheitert: nichts geschrieben.
    BatchFailed {
        req: u64,
        err: BatchDbError,
    },
    /// Antwort auf `Catalog::batch_undo_status`: `None` = nichts
    /// rueckgaengig zu machen (ein ungueltiger Datensatz ist dann geloescht).
    BatchUndoStatus {
        req: u64,
        info: Option<BatchUndoInfo>,
    },
    /// `Catalog::undo_batch`: `n` Bilder zurueckgesetzt; danach
    /// `ImagesChanged`, ggf. `PendingWrites` und `SidecarObsolete`.
    BatchUndone {
        req: u64,
        n: usize,
    },
    /// `Catalog::undo_batch` gescheitert: nichts geaendert.
    BatchUndoFailed {
        req: u64,
        err: UndoError,
    },
    /// Vorschaubild dieses Bildes im Cache neu bzw. ersetzt (400er oder
    /// 1600er): die App laedt die Textur neu. Nicht nach dem Umschluesseln
    /// (A70).
    ThumbStored(ImageId),
    /// Vorschaubild, das nur die App (GPU) erzeugen kann: `Developed` (Bild
    /// mit Bearbeitung ohne gueltiges entwickeltes Vorschaubild, `edit` =
    /// Stand) bzw. `Decoded` (RAW ohne oder mit zu kleiner eingebetteter
    /// Vorschau). Die App gibt es beim Renderer in Auftrag (Task 20) und
    /// meldet das Ergebnis mit genau dieser `src_sig` ueber
    /// `Catalog::store_thumb`. `no_mmap`: Volume `Removable`/`Network`, die
    /// Datei nur mit `RawSource::open_read` lesen (A43). Stand als `Box`
    /// (clippy `large_enum_variant`, wie `Edit`).
    ThumbWanted {
        id: ImageId,
        kind: ThumbKind,
        path: PathBuf,
        no_mmap: bool,
        src_sig: [u8; 32],
        edit: Option<Box<ImageEditState>>,
    },
    /// Verschiebe-Erkennung ohne Umbenennungs-Ereignis (A24): so viele
    /// fehlende Bilder per Inhalts-Hash am neuen Ort wiedergefunden und
    /// umgehaengt (ID, Meta, Edit bleiben). Die App sagt „1 verschobenes
    /// Bild wiedergefunden.“ bzw. „n verschobene Bilder wiedergefunden.“ an.
    Moved {
        count: u64,
    },
    /// Eine Ueberwachung liess sich nicht anlegen (inotify-Grenze, `ENOSPC`);
    /// betroffene Wurzeln werden nur beim Fokus abgeglichen. Einmal je
    /// Sitzung; die App zeigt das Banner `watch-limit`.
    WatchLimit,
    /// `SQLITE_CORRUPT`/`SQLITE_NOTADB` im Betrieb: der Writer schreibt nicht
    /// mehr, die App zeigt `catalog-corrupt`.
    Corrupt,
    Error(String),
}

/// Ein Ordner der Quellenleiste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderNode {
    pub id: FolderId,
    pub parent: Option<FolderId>,
    pub volume_id: VolumeId,
    pub rel_path: String,
    pub abs_path: PathBuf,
    /// Letzter Pfadteil; Volume-Wurzel: Label bzw. Einhaengepunkt.
    pub name: String,
    /// Bilder im Teilbaum auf demselben Volume (wie `Source::Folder {
    /// recursive: true }`).
    pub count_recursive: usize,
    pub is_root: bool,
    /// Volume nicht eingehaengt.
    pub offline: bool,
}

/// Ereignis-Senke beider Threads: senden, dann wecken.
#[derive(Clone)]
pub(crate) struct Sink {
    tx: Sender<CatalogEvent>,
    notify: Notify,
}

impl Sink {
    pub(crate) fn new(tx: Sender<CatalogEvent>, notify: Notify) -> Self {
        Self { tx, notify }
    }

    pub(crate) fn send(&self, ev: CatalogEvent) {
        // Handle schon fallen gelassen: niemand hoert mehr zu.
        if self.tx.send(ev).is_ok() {
            (self.notify)();
        }
    }
}

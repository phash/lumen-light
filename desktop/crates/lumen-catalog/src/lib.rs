//! Zentraler SQLite-Katalog der Desktop-App (Spec N6
//! `docs/superpowers/specs/2026-12-05-n6-catalog-design.md`).
//!
//! Haengt nie an `lumen-gpu` oder egui. Task 2: Katalog-Datei (Schema 001,
//! Oeffnen, Sperre, Migrationen, Sicherung) in `db`, Kennungen in `ids`.
//! Task 3: Spalten-Abbildungen und `ImageRow` in `schema`, Bibliotheks-
//! Abfragen (Quelle, Filter, Sortierung, Sticky, Zeilen holen) in `query`.
//! Task 4: `Catalog` (Schreib-Thread `lumen-catalog-w`, Lese-Thread
//! `lumen-catalog-read`), Ereignisse in `events`, Edit-Hash in `edit_hash`.
//! Task 5: Volume-Identitaet, online/offline und Thread `lumen-volumes` in
//! `volumes`, Kartenerkennung in `card`, Thread-Prioritaet in `prio`.
//! Task 8: Job-System und Pool in `jobs`, Referenz-Import in `import`
//! (Durchlauf in `walk`), Hash-Job in `hash_job`, interne Hooks in `hooks`.
//! Task 9: Begleitdatei ↔ Katalog in `sidecar_sync` (Thread `lumen-sidecar`),
//! eigene Schreibvorgaenge in `own_writes`, `pending_writes` und
//! `ReconcileReason` in `pending`.
//! Task 10: Vorschaubild-Cache `thumbs.sqlite` (400er eingebettet im Import,
//! 1600er bei Bedarf, Umschluesseln nach dem Hash, Raeumung) in `thumbs`.
//! Task 12: Sprache der XMP-Labelnamen (`xmp::LabelLang`, Task 19 fuellt `xmp`).
//! Task 18: Watcher (`watch`, Thread `lumen-watch`) und Abgleich
//! (`reconcile`: `diff`, Verschiebe-Erkennung, Thread `lumen-reconcile`).
//! Task 19: XMP (`xmp`): `xmp:Rating`/`xmp:Label` lesen (Import, Abgleich)
//! und nach `<base>.xmp` schreiben (`pending_writes('xmp')`, Pool).
//! N7 Task 4: Bearbeitung lesen auf dem Lese-Thread in `edits`.
//! N7 Task 10: Migration 002, lokale Presets mit Default-Seeding in
//! `presets`, Edit-Revisionen (`edits::upsert`/`replace_unchecked`).
//! N9 Task 11: Migration 003, Herkunft von Marketplace-Presets
//! (`presets::add_marketplace`/`set_remote`).

use std::path::PathBuf;

pub mod batch;
pub mod card;
pub mod card_import;
mod catalog;
pub mod db;
pub mod edit_hash;
pub mod edits;
pub mod events;
mod hash_job;
pub mod hooks;
pub mod ids;
mod import;
pub mod jobs;
pub mod lumen_dir;
pub mod own_writes;
pub mod pending;
pub mod presets;
pub mod prio;
pub mod query;
mod reader;
pub mod reconcile;
pub mod schema;
pub mod sidecar_sync;
pub mod thumbs;
pub mod volumes;
pub mod walk;
mod watch;
mod writer;
pub mod xmp;

pub use batch::{BatchDbError, BatchOutcome, BatchUndoInfo, UndoError, UndoOutcome};
pub use card::{CardId, CardInfo, TARGET_ON_CARD_TEXT, TargetError};
pub use card_import::{CardFile, CardGroup, CardImportPlan, CardScanResult};
pub use catalog::{Catalog, WriteHold};
pub use db::{CatalogPaths, OpenInfo, OpenMode};
pub use edits::{EditConflict, EditRow, EditVersion};
pub use events::{CatalogEvent, FolderNode};
pub use hooks::{ActionHook, HookRegistry, ImportHook};
pub use ids::{FolderId, ImageId, ImportId, JobId, VolumeId};
pub use jobs::{JobKind, JobProgress, JobSummary, MAX_JOB_ERRORS};
/// Weck-Rueckruf der App, derselbe Typ wie bei `lumen_raw::open_staged`.
pub use lumen_raw::Notify;
pub use own_writes::OwnWrites;
pub use pending::ReconcileReason;
pub use presets::{
    AddOutcome, MarketplacePreset, OwnRemote, PresetBodyState, PresetDbError, PresetId,
    PresetOrigin, PresetRow, RemoteInfo,
};
pub use schema::SharpCandidate;
pub use thumbs::{RenderedThumb, ThumbCache, ThumbKind, ThumbReader, ThumbScope};
pub use volumes::{VolumeInfo, VolumeKind, VolumeSource, VolumeStatus};
pub use watch::WatchStats;

/// Fehlertext bei `SQLITE_FULL` (die App zeigt „Änderung nicht gespeichert:
/// <Text>“).
pub const DISK_FULL_TEXT: &str = "Kein Platz auf dem Datenträger.";
/// Fehlertext nach Laufzeit-Beschaedigung (keine Schreibvorgaenge mehr).
pub const CORRUPT_TEXT: &str = "Der Katalog ist beschädigt.";
/// Fehlertext, solange der Katalog nicht offen ist.
pub const NOT_OPEN_TEXT: &str = "Der Katalog ist nicht geöffnet.";
/// Fehlertext, wenn ein Bild eines Stapels nicht mehr im Katalog steht.
pub const MISSING_IMAGE_TEXT: &str = "Ein Bild ist nicht mehr im Katalog.";

/// Fehler beim Oeffnen des Katalogs (Spec „Start, Katalog öffnen,
/// Migration“). Die App bildet jede Variante auf eine eigene Fehlerseite ab.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    /// `catalog.lock` gehoert einer anderen Instanz.
    #[error("Der Katalog wird von einer anderen Lumen-Instanz verwendet.")]
    Locked,
    /// `user_version` groesser als bekannt: nie oeffnen, nie migrieren.
    #[error("Katalog-Version {found} ist neuer als die bekannte Version {known}.")]
    Newer { found: u32, known: u32 },
    /// Keine Lumen-Datei (fremde `application_id`, kein SQLite-Kopf oder
    /// `application_id = 0` mit fremden Tabellen). Datei bleibt unberuehrt.
    #[error("Die Datei ist kein Lumen-Katalog.")]
    Foreign,
    /// `quick_check` nach unsauberem Ende gescheitert (oder SQLite meldet
    /// Beschaedigung); `backup` = juengste Sicherung, falls vorhanden.
    #[error("Der Katalog ist beschädigt.")]
    Corrupt { backup: Option<PathBuf> },
    /// Migrationsstufe `step` gescheitert und zurueckgerollt.
    #[error("Migration auf Version {step} gescheitert: {cause} (Sicherung: {})", backup.display())]
    Migration {
        step: u32,
        backup: PathBuf,
        cause: String,
    },
    /// `OpenMode::MustExist` und `data_dir/catalog.sqlite` fehlt (Platte
    /// nicht angeschlossen, Ordner weg). Nichts wurde angelegt.
    #[error("Lumen-Ordner nicht erreichbar: {}", dir.display())]
    Missing { dir: PathBuf },
    #[error("Dateifehler: {0}")]
    Io(String),
    #[error("SQLite-Fehler: {0}")]
    Sqlite(String),
}

impl From<std::io::Error> for OpenError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// SQLITE_NOTADB → `Foreign`, SQLITE_CORRUPT → `Corrupt { backup: None }`
/// (`db::open_db_with` traegt die juengste Sicherung nach), sonst `Sqlite`.
impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::NotADatabase) => Self::Foreign,
            Some(rusqlite::ErrorCode::DatabaseCorrupt) => Self::Corrupt { backup: None },
            _ => Self::Sqlite(e.to_string()),
        }
    }
}

//! Thread `lumen-io` (Spec „Threads und Frame-Schleife“): Ordner auflisten,
//! Begleitdatei lesen und schreiben, YAML-Profile lesen und schreiben (N7),
//! strikt der Reihe nach. Die Bilddatei
//! liest `lumen-io` nur fuer liegengebliebene Begleitdateien des Katalogs,
//! deren Fingerabdruck die App nicht kennt (`IoJob::WritePending`, N6);
//! sonst liest sie nur `lumen-open`.
//!
//! Ergebnisse gehen ueber einen Kanal zurueck; danach ruft der Thread den
//! Weckruf (`ctx.request_repaint()` in der App, in Tests beliebig).
//!
//! Vorrang: `Load`, `Write`, `Recheck`, `List` und `Stat` (Oeffnen,
//! Autosave, Beenden) laufen vor wartenden `WritePending` und
//! `EncodeThumb` (die das ganze Foto hashen bzw. JPEG kodieren). Je Foto
//! bleibt die Reihenfolge erhalten (Review r2 APPEDITOR-1): vor einem
//! eiligen Auftrag, der die Begleitdatei von Foto P liest oder schreibt,
//! laufen zuerst die wartenden `WritePending` fuer P; sonst ueberholt
//! `Load` den alten Katalog-Stand und der ueberschreibt danach den
//! neueren Autosave. Jeder
//! Auftrag laeuft hinter `catch_unwind`, eine Panik liefert ein
//! Fehlerergebnis statt den Thread zu beenden.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

use lumen_catalog::{ImageId, OwnWrites, RenderedThumb};
use lumen_core::edit_state::ImageEditState;
use lumen_core::presets::{PresetBody, validate_preset_name};
use lumen_core::profile_yaml::{ProfileYamlError, parse_profile_yaml};
use lumen_sidecar::{
    DiskState, Fingerprint, ImageRef, Loaded, Location, SidecarFile, SidecarStore, WriteError,
    Written, rfc3339_utc_millis, to_bytes,
};
use sha2::{Digest, Sha256};

use crate::folder::{FolderList, list_folder};
use crate::strings;
use crate::thumb_jobs::RawThumb;

/// Hoechstgroesse einer YAML-Profil-Datei (Spec „YAML“, Web 256 KB).
pub const MAX_PROFILE_BYTES: u64 = 262_144;

/// Weckruf nach jedem Ergebnis.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Auftrag an `lumen-io`. `Write` ist gross (der ganze Stand), entsteht
/// aber hoechstens einmal je Autosave; ein `Box` waere nur Laerm.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum IoJob {
    /// Ordner auflisten (`folder::list_folder`).
    List(PathBuf),
    /// Begleitdatei des Fotos suchen und lesen.
    Load { generation: u64, photo: PathBuf },
    /// Begleitdatei schreiben (Task 15). `backup_first`: die vorhandene
    /// Begleitdatei vorher nach `.bak` umbenennen (daneben und eine eigene
    /// im Ausweichordner).
    Write {
        photo: PathBuf,
        file: SidecarFile,
        expected: Option<DiskState>,
        backup_first: bool,
        /// Nur in den Ausweichordner (Karten-Volume, A47); `backup_first`
        /// sichert dann nur die eigene Ausweichdatei.
        fallback_only: bool,
        ticket: u64,
    },
    /// Liegengebliebene Begleitdatei aus dem Katalog (N6
    /// `CatalogEvent::PendingWrites`): Groesse und Fingerabdruck des Fotos
    /// aus `known`, sonst liest `lumen-io` das Foto dafuer einmal; danach
    /// eigenes Schreiben bei `own` anmelden und schreiben. Eine Datei aus
    /// neuerer Version oder eine nicht lesbare bleibt unberuehrt.
    WritePending {
        ticket: u64,
        photo: PathBuf,
        edit_state: ImageEditState,
        known: Option<(u64, Fingerprint)>,
        own: Option<Arc<OwnWrites>>,
    },
    /// Veraltete Begleitdatei (N7 Task 11, `CatalogEvent::SidecarObsolete`):
    /// die Datei neben dem Foto bzw. die eigene Ausweichdatei loeschen, nur
    /// wenn ihre SHA-256 gleich `sha256` ist (sonst hat sie inzwischen
    /// jemand neu geschrieben).
    /// `on_card`: Karten-Volume, nie neben dem Foto loeschen (A47).
    DeleteObsolete {
        id: ImageId,
        photo: PathBuf,
        sha256: [u8; 32],
        on_card: bool,
    },
    /// Groesse und mtime des Fotos (N6: Fingerabdruck an den Katalog, der
    /// ihn nur zur bekannten Dateiversion uebernimmt).
    Stat {
        id: ImageId,
        photo: PathBuf,
        size: u64,
        sha: [u8; 32],
    },
    /// Begleitdatei erneut lesen (Fokus-Rueckkehr, Spec „Konflikt“): wie
    /// `Load`, aber ohne Generation; die App vergleicht den Plattenstand.
    Recheck(PathBuf),
    /// Gerendertes Vorschaubild zu JPEG kodieren (N6 Task 20; Editor bzw.
    /// Hintergrund-Renderer), Ergebnis an `Catalog::store_thumb`.
    EncodeThumb { id: ImageId, raw: RawThumb },
    /// YAML-Profil atomar schreiben (N7 Task 13, `write_profile`); nie
    /// unter `card_roots` (A47, geprueft hier statt in `logic()`, weil das
    /// kanonische Aufloesen auf einem haengenden Laufwerk dauern kann,
    /// Abschluss-Review Nachlauf app-data 7).
    WriteProfile {
        path: PathBuf,
        text: String,
        card_roots: Vec<PathBuf>,
    },
    /// YAML-Profil begrenzt lesen und pruefen (N7 Task 13, `read_profile`).
    ReadProfile { path: PathBuf },
    /// Datenordner (Ausweichordner der Begleitdateien) ab jetzt setzen (N11):
    /// nach `CatalogEvent::Opened`, wenn der Start ihn zurueckhielt
    /// (`AwaitFolder`, `Open(MustExist)`). Kein Ergebnis.
    SetDataDir(PathBuf),
    /// Testhaken: Panik im Thread (kein Ergebnis).
    #[doc(hidden)]
    __Panic,
    /// Testhaken: Thread beenden (`IoWorker::__stop_thread`).
    #[doc(hidden)]
    __Stop,
}

impl IoJob {
    /// Laeuft hinter den eiligen Auftraegen (Hash des ganzen Fotos bzw.
    /// JPEG-Kodierung).
    fn is_background(&self) -> bool {
        matches!(self, IoJob::WritePending { .. } | IoJob::EncodeThumb { .. })
    }

    /// Foto, dessen Begleitdatei ein eiliger Auftrag liest oder schreibt.
    fn sidecar_photo(&self) -> Option<&Path> {
        match self {
            IoJob::Load { photo, .. }
            | IoJob::Write { photo, .. }
            | IoJob::Recheck(photo)
            | IoJob::DeleteObsolete { photo, .. } => Some(photo),
            _ => None,
        }
    }

    /// Wartende liegengebliebene Begleitdatei fuer `photo`?
    fn is_pending_for(&self, photo: &Path) -> bool {
        matches!(self, IoJob::WritePending { photo: p, .. } if p == photo)
    }

    /// Ergebnis fuer den Fall einer Panik (vorher gemerkt, der Auftrag ist
    /// danach verbraucht). `None` = kein Ergebnis (Testhaken).
    fn panic_result(&self) -> Option<IoResult> {
        let fehler = || io::Error::other("Interner Fehler in lumen-io");
        Some(match self {
            IoJob::List(dir) => IoResult::List {
                dir: dir.clone(),
                result: Err(fehler()),
            },
            IoJob::Load { generation, photo } => IoResult::Loaded {
                generation: *generation,
                photo: photo.clone(),
                loaded: Loaded::Unreadable {
                    at: Location::Beside,
                    error: fehler(),
                },
            },
            IoJob::Write { photo, ticket, .. } => IoResult::Written {
                ticket: *ticket,
                photo: photo.clone(),
                result: Err(WriteError::Io(fehler())),
            },
            IoJob::WritePending { ticket, .. } => IoResult::PendingWritten {
                ticket: *ticket,
                outcome: PendingOutcome::Failed,
            },
            IoJob::Stat { id, size, sha, .. } => IoResult::Stat {
                id: *id,
                size: *size,
                sha: *sha,
                meta: None,
            },
            IoJob::Recheck(photo) => IoResult::Rechecked {
                photo: photo.clone(),
                loaded: Loaded::Unreadable {
                    at: Location::Beside,
                    error: fehler(),
                },
            },
            IoJob::EncodeThumb { id, .. } => IoResult::Thumb {
                id: *id,
                thumb: None,
            },
            // Ohne Kartenpruefung: der Ordner wird nicht Startordner
            // (Abschluss-Review Nachlauf 2 app-data 5).
            IoJob::WriteProfile { path, .. } => IoResult::ProfileWritten {
                path: path.clone(),
                result: Err(profile_write_failed(strings::IO_REASON_OTHER)),
                dir_checked: false,
            },
            IoJob::ReadProfile { path } => IoResult::ProfileRead {
                path: path.clone(),
                result: Err(profile_read_failed(strings::IO_REASON_OTHER)),
            },
            IoJob::DeleteObsolete {
                id, photo, sha256, ..
            } => IoResult::ObsoleteChecked {
                id: *id,
                photo: photo.clone(),
                sha256: *sha256,
                outcome: ObsoleteOutcome {
                    deleted: false,
                    retry: true,
                },
            },
            IoJob::SetDataDir(_) | IoJob::__Panic | IoJob::__Stop => return None,
        })
    }
}

/// Ergebnis eines Auftrags.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum IoResult {
    List {
        dir: PathBuf,
        result: io::Result<FolderList>,
    },
    Loaded {
        generation: u64,
        photo: PathBuf,
        loaded: Loaded,
    },
    Written {
        ticket: u64,
        photo: PathBuf,
        result: Result<Written, WriteError>,
    },
    Rechecked {
        photo: PathBuf,
        loaded: Loaded,
    },
    PendingWritten {
        ticket: u64,
        outcome: PendingOutcome,
    },
    /// `DeleteObsolete` erledigt.
    ObsoleteChecked {
        id: ImageId,
        photo: PathBuf,
        sha256: [u8; 32],
        outcome: ObsoleteOutcome,
    },
    Stat {
        id: ImageId,
        size: u64,
        sha: [u8; 32],
        /// (Laenge, mtime in ns) bzw. `None`, wenn `stat` scheiterte.
        meta: Option<(u64, i64)>,
    },
    /// Kodiertes Vorschaubild; `None` = keine brauchbaren Pixel.
    Thumb {
        id: ImageId,
        thumb: Option<RenderedThumb>,
    },
    /// `WriteProfile` erledigt; `Err` = fertiger Text fuer den Nutzer.
    /// `dir_checked`: der Ordner ist geprueft und liegt nicht auf einer Karte,
    /// er darf Startordner des naechsten Dialogs werden. `false` bei einem
    /// Ziel auf einer Karte (abgelehnt, nichts versucht) und beim
    /// Ersatzergebnis ohne `lumen-io` (nichts geprueft).
    ProfileWritten {
        path: PathBuf,
        result: Result<(), String>,
        dir_checked: bool,
    },
    /// `ReadProfile` erledigt: (getrimmter Name, Body) bzw. fertiger Text.
    ProfileRead {
        path: PathBuf,
        result: Result<(String, PresetBody), String>,
    },
}

/// Ergebnis eines `DeleteObsolete`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObsoleteOutcome {
    /// Mindestens eine Datei mit dieser SHA-256 geloescht (das offene Bild
    /// laedt neu).
    pub deleted: bool,
    /// Lesen oder Loeschen voruebergehend gescheitert (z. B. Ordner
    /// schreibgeschuetzt): Vormerkung bleibt, kein `sidecar_delete_done`.
    pub retry: bool,
}

/// Ergebnis eines `WritePending`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingOutcome {
    Written {
        disk: DiskState,
        saved_at: String,
    },
    /// E/A-Fehler (bleibt in `pending_writes`).
    Failed,
    /// Nicht geschrieben und kein Fehler (neuere Version, nicht lesbar,
    /// defekt, Konflikt).
    Skipped,
}

/// mtime in Nanosekunden seit 1970 (wie `lumen-catalog` `walk::mtime_ns`:
/// davor negativ, unbekannt 0).
pub fn mtime_ns(m: &std::fs::Metadata) -> i64 {
    match m.modified() {
        Ok(t) => match t.duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_nanos()).unwrap_or(i64::MAX),
            Err(e) => -i64::try_from(e.duration().as_nanos()).unwrap_or(i64::MAX),
        },
        Err(_) => 0,
    }
}

/// Wanduhr in ms seit 1970 (Katalog-Zeitstempel, eigene Schreibvorgaenge).
pub fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Laenge und SHA-256 der Bytes, die `store.write` neben das Foto schreibt
/// (`image.path` leer), fuer `OwnWrites::announce`.
pub fn beside_signature(file: &SidecarFile) -> (u64, [u8; 32]) {
    let mut f = file.clone();
    f.image.path = None;
    let b = to_bytes(&f);
    (b.len() as u64, Sha256::digest(&b).into())
}

/// Groesse und SHA-256 einer Datei, in Bloecken gelesen.
fn foto_signatur(photo: &Path) -> io::Result<(u64, Fingerprint)> {
    let mut f = std::fs::File::open(photo)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((n, Fingerprint(h.finalize().into())))
}

// ----- YAML-Profile (N7 Task 13) -----

/// Grund eines E/A-Fehlers fuer die Texte unten (mit Umlauten aus
/// `strings.rs`).
fn io_reason(e: &io::Error) -> &'static str {
    use io::ErrorKind as K;
    match e.kind() {
        K::NotFound => strings::IO_REASON_NOT_FOUND,
        K::PermissionDenied => strings::IO_REASON_NO_PERMISSION,
        K::ReadOnlyFilesystem => strings::IO_REASON_READ_ONLY,
        K::StorageFull | K::QuotaExceeded => strings::IO_REASON_DISK_FULL,
        K::IsADirectory | K::InvalidInput => strings::IO_REASON_NOT_A_FILE,
        // Windows: ERROR_WRITE_PROTECT (19).
        _ if lumen_sidecar::is_readonly_error(e) => strings::IO_REASON_READ_ONLY,
        _ => strings::IO_REASON_OTHER,
    }
}

/// „Profil konnte nicht gespeichert werden: <Grund>“.
pub fn profile_write_failed(reason: &str) -> String {
    format!("{}{reason}", strings::PROFILE_WRITE_FAILED_PREFIX)
}

/// „Profil konnte nicht gelesen werden: <Grund>“.
pub fn profile_read_failed(reason: &str) -> String {
    format!("{}{reason}", strings::PROFILE_READ_FAILED_PREFIX)
}

/// Liest und prueft ein YAML-Profil (Spec „YAML“, Reihenfolge wie Web):
/// Groesse per Metadaten vor dem Lesen (> `MAX_PROFILE_BYTES` = Web-Text),
/// dann hoechstens so viele Byte lesen (waechst die Datei inzwischen, gilt
/// dasselbe), nicht UTF-8 = „Ungültige YAML-Datei.“, dann
/// `parse_profile_yaml` (N1-Texte unveraendert) und `validate_preset_name`
/// (Trim, 1..=80). Fehler kommen als fertiger Text. Liest das Dateisystem,
/// laeuft daher auf `lumen-io`.
pub fn read_profile(path: &Path) -> Result<(String, PresetBody), String> {
    let meta = std::fs::metadata(path).map_err(|e| profile_read_failed(io_reason(&e)))?;
    if !meta.is_file() {
        return Err(profile_read_failed(strings::IO_REASON_NOT_A_FILE));
    }
    if meta.len() > MAX_PROFILE_BYTES {
        return Err(strings::PROFILE_TOO_LARGE.to_owned());
    }
    let bytes = match lumen_sidecar::read_regular_follow(path, MAX_PROFILE_BYTES) {
        None => return Err(profile_read_failed(strings::IO_REASON_NOT_FOUND)),
        Some(Ok((b, _))) => b,
        Some(Err(e)) if e.kind() == io::ErrorKind::FileTooLarge => {
            return Err(strings::PROFILE_TOO_LARGE.to_owned());
        }
        Some(Err(e)) => return Err(profile_read_failed(io_reason(&e))),
    };
    let text = String::from_utf8(bytes).map_err(|_| ProfileYamlError::InvalidYaml.to_string())?;
    let p = parse_profile_yaml(&text).map_err(|e| e.to_string())?;
    let name = validate_preset_name(&p.name).map_err(|e| e.to_string())?;
    Ok((
        name,
        PresetBody {
            adjustments: p.adjustments,
            masks: p.masks,
            geometry: p.geometry,
        },
    ))
}

/// Schreibt ein YAML-Profil atomar ueber `lumen_sidecar::write_atomic`
/// (Temp-Datei im Zielordner, `fsync`, Umbenennen; bei Fehler ist die
/// Temp-Datei weg und das Ziel unberuehrt). Eine vorhandene Datei ersetzt
/// es nur, weil der System-Dialog das Ueberschreiben bestaetigt hat.
pub fn write_profile(path: &Path, text: &str) -> Result<(), String> {
    lumen_sidecar::write_atomic(path, text.as_bytes(), |_| Ok(()))
        .map_err(|e| profile_write_failed(io_reason(&e)))
}

/// Griff auf den Thread. Faellt er, endet der Thread nach dem letzten
/// Auftrag.
pub struct IoWorker {
    tx: Sender<IoJob>,
    /// Nur fuer den Testhaken `__stop_thread`.
    handle: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
    rx: Receiver<IoResult>,
    /// Ergebnisse fuer Auftraege, die den Thread nicht mehr erreichten
    /// (Thread weg): Fehler statt still verlorener Auftraege.
    lost: std::sync::Mutex<VecDeque<IoResult>>,
}

fn sichern(sidecar: &Path, store: &SidecarStore) -> io::Result<()> {
    match store.backup(sidecar) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// Vor dem ersten Schreiben („anderes Bild“, „Trotzdem behalten“): die
/// Datei daneben und eine eigene Ausweichdatei nach `.bak`. Danach findet
/// `load` nichts mehr, das Schreiben ist also kein Konflikt.
///
/// Ist der Ordner des Fotos schreibgeschuetzt, scheitert das Umbenennen
/// daneben; dann bleibt die Datei dort unberuehrt (das „alte behalten“ ist
/// damit erfuellt) und `store.write` weicht in den Ausweichordner aus.
fn alte_sichern(photo: &Path, store: &SidecarStore, data_dir: Option<&Path>) -> io::Result<()> {
    match sichern(&lumen_sidecar::beside_path(photo), store) {
        Err(e) if lumen_sidecar::is_readonly_error(&e) => {}
        r => r?,
    }
    // `load` meldet eine Ausweichdatei nur, wenn sie diesem Foto gehoert.
    let ausweich = match lumen_sidecar::load(photo, data_dir) {
        Loaded::Ok { at, .. } | Loaded::Newer { at, .. } | Loaded::Corrupt { at, .. } => {
            at == Location::Fallback
        }
        Loaded::Missing | Loaded::Unreadable { .. } => false,
    };
    if let (true, Some(d), Ok(c)) = (ausweich, data_dir, std::fs::canonicalize(photo)) {
        sichern(&lumen_sidecar::fallback_path(&c, d), store)?;
    }
    Ok(())
}

/// Ein Schreibauftrag (auf `lumen-io`, beim Beenden auch synchron aus
/// `lifecycle::write_pending_sync`): `backup_first` sichert vorher die alte
/// Datei, dann `SidecarStore::write`.
#[allow(clippy::result_large_err)]
pub fn write_sidecar(
    photo: &Path,
    file: &SidecarFile,
    expected: Option<DiskState>,
    backup_first: bool,
    fallback_only: bool,
    store: &mut SidecarStore,
) -> Result<Written, WriteError> {
    if fallback_only {
        // Karte (A47): nie neben dem Foto umbenennen oder schreiben.
        if backup_first && let (Some(d), Ok(c)) = (store.data_dir(), std::fs::canonicalize(photo)) {
            let p = lumen_sidecar::fallback_path(&c, d);
            sichern(&p, store)?;
        }
        return store.write_fallback(photo, file, expected.as_ref());
    }
    if backup_first {
        let data_dir = store.data_dir().map(Path::to_path_buf);
        alte_sichern(photo, store, data_dir.as_deref())?;
    }
    store.write(photo, file, expected.as_ref())
}

/// `IoJob::WritePending` ausfuehren.
fn schreibe_liegengebliebene(
    photo: &Path,
    edit_state: ImageEditState,
    known: Option<(u64, Fingerprint)>,
    own: Option<&OwnWrites>,
    store: &mut SidecarStore,
) -> PendingOutcome {
    // Spec „Externe Aenderung“: neu geschrieben wird nur eine lesbare Datei
    // der Version 1 (oder keine). Defekt bleibt unberuehrt (kein Schreiben
    // ohne `.bak`, Review Task 16); die N3-Regel „defekt -> vorher .bak“
    // greift beim naechsten Speichern im Editor.
    let expected = match lumen_sidecar::load(photo, store.data_dir()) {
        Loaded::Newer { .. } | Loaded::Unreadable { .. } | Loaded::Corrupt { .. } => {
            return PendingOutcome::Skipped;
        }
        Loaded::Ok { disk, .. } => Some(disk),
        Loaded::Missing => None,
    };
    let (size, fp) = match known {
        Some(k) => k,
        None => match foto_signatur(photo) {
            Ok(k) => k,
            Err(_) => return PendingOutcome::Failed,
        },
    };
    let file = SidecarFile {
        writer: crate::autosave::WRITER.to_owned(),
        saved_at: rfc3339_utc_millis(SystemTime::now()),
        image: ImageRef::for_photo(photo, size, fp, None),
        edit_state,
    };
    if let Some(o) = own {
        let (len, sha) = beside_signature(&file);
        o.announce(lumen_sidecar::beside_path(photo), len, sha, unix_ms());
    }
    match store.write(photo, &file, expected.as_ref()) {
        Ok(w) => PendingOutcome::Written {
            disk: w.disk,
            saved_at: file.saved_at,
        },
        Err(WriteError::Conflict { .. }) => PendingOutcome::Skipped,
        // Ungueltiger Stand im Katalog: Wiederholen scheitert immer wieder
        // (CORE-2), nur melden.
        Err(WriteError::Invalid(e)) => {
            eprintln!(
                "lumen: Begleitdatei {} nicht nachgetragen: {e}",
                photo.display()
            );
            PendingOutcome::Skipped
        }
        Err(_) => PendingOutcome::Failed,
    }
}

fn ausfuehren(job: IoJob, store: &mut SidecarStore, data_dir: Option<&Path>) -> IoResult {
    match job {
        IoJob::List(dir) => {
            let result = list_folder(&dir);
            IoResult::List { dir, result }
        }
        IoJob::Load { generation, photo } => {
            let loaded = lumen_sidecar::load(&photo, data_dir);
            IoResult::Loaded {
                generation,
                photo,
                loaded,
            }
        }
        IoJob::Write {
            photo,
            file,
            expected,
            backup_first,
            fallback_only,
            ticket,
        } => {
            let result = write_sidecar(&photo, &file, expected, backup_first, fallback_only, store);
            IoResult::Written {
                ticket,
                photo,
                result,
            }
        }
        IoJob::WritePending {
            ticket,
            photo,
            edit_state,
            known,
            own,
        } => {
            let outcome =
                schreibe_liegengebliebene(&photo, edit_state, known, own.as_deref(), store);
            IoResult::PendingWritten { ticket, outcome }
        }
        IoJob::Stat {
            id,
            photo,
            size,
            sha,
        } => {
            let meta = std::fs::metadata(&photo)
                .ok()
                .map(|m| (m.len(), mtime_ns(&m)));
            IoResult::Stat {
                id,
                size,
                sha,
                meta,
            }
        }
        IoJob::Recheck(photo) => {
            let loaded = lumen_sidecar::load(&photo, data_dir);
            IoResult::Rechecked { photo, loaded }
        }
        IoJob::EncodeThumb { id, raw } => IoResult::Thumb {
            id,
            thumb: raw.encode(),
        },
        IoJob::WriteProfile {
            path,
            text,
            card_roots,
        } => {
            // Nie auf eine Karte schreiben (A47), auch nicht ueber einen
            // Symlink: kanonisch verglichen.
            if lumen_catalog::card::on_card(&path, &card_roots) {
                return IoResult::ProfileWritten {
                    path,
                    result: Err(profile_write_failed(strings::IO_REASON_ON_CARD)),
                    dir_checked: false,
                };
            }
            let result = write_profile(&path, &text);
            IoResult::ProfileWritten {
                path,
                result,
                dir_checked: true,
            }
        }
        IoJob::ReadProfile { path } => {
            let result = read_profile(&path);
            IoResult::ProfileRead { path, result }
        }
        IoJob::DeleteObsolete {
            id,
            photo,
            sha256,
            on_card,
        } => {
            let outcome = loesche_veraltete(&photo, &sha256, on_card, data_dir);
            IoResult::ObsoleteChecked {
                id,
                photo,
                sha256,
                outcome,
            }
        }
        IoJob::__Panic => panic!("lumen-io: Testhaken-Panik"),
        IoJob::__Stop => unreachable!("__Stop wird in der Schleife behandelt"),
        IoJob::SetDataDir(_) => unreachable!("SetDataDir wird in `einzeln` behandelt"),
    }
}

/// Begleitdatei(en) von `photo` mit genau dieser SHA-256 loeschen (neben
/// dem Foto, ausser auf einer Karte (A47), und die eigene Ausweichdatei).
/// Eine andere Datei (neu geschrieben, fremd) bleibt unberuehrt. Zwischen
/// Lesen und `remove_file` liegt ein enges Fenster: eine genau dann fremd
/// neu geschriebene Datei wuerde geloescht (bekannt, Review Task 11).
fn loesche_veraltete(
    photo: &Path,
    sha256: &[u8; 32],
    on_card: bool,
    data_dir: Option<&Path>,
) -> ObsoleteOutcome {
    let mut ziele = Vec::new();
    if !on_card {
        ziele.push(lumen_sidecar::beside_path(photo));
    }
    if let (Some(dir), Ok(kanonisch)) = (data_dir, std::fs::canonicalize(photo)) {
        ziele.push(lumen_sidecar::fallback_path(&kanonisch, dir));
    }
    let mut out = ObsoleteOutcome::default();
    for p in ziele {
        let bytes = match lumen_sidecar::read_regular(&p, lumen_sidecar::MAX_SIDECAR_BYTES) {
            None => continue,
            Some(Ok((b, _))) => b,
            // Keine regulaere Datei (Symlink, Ordner) oder zu gross: dauerhaft
            // nicht die eigene Batch-Datei, nichts zu loeschen (Fix-Runde 2).
            Some(Err(e)) if dauerhaft_fremd(&e) => continue,
            Some(Err(_)) => {
                out.retry = true;
                continue;
            }
        };
        let sha: [u8; 32] = Sha256::digest(&bytes).into();
        if sha != *sha256 {
            continue;
        }
        match std::fs::remove_file(&p) {
            Ok(()) => out.deleted = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => out.retry = true,
        }
    }
    out
}

/// Lesefehler, die sich nicht von selbst geben: an diesem Pfad liegt keine
/// von Lumen geschriebene Begleitdatei.
fn dauerhaft_fremd(e: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    matches!(e.kind(), ErrorKind::InvalidInput | ErrorKind::FileTooLarge)
}

/// Einen Auftrag hinter `catch_unwind` ausfuehren und das Ergebnis
/// abliefern. `false` = Thread beenden (Empfaenger weg bzw. Testhaken).
fn einzeln(
    job: IoJob,
    store: &mut SidecarStore,
    data_dir: &mut Option<PathBuf>,
    results: &Sender<IoResult>,
    waker: &Waker,
) -> bool {
    if matches!(job, IoJob::__Stop) {
        return false;
    }
    if let IoJob::SetDataDir(d) = job {
        *data_dir = Some(d);
        *store = SidecarStore::new(data_dir.clone());
        return true;
    }
    let ersatz = job.panic_result();
    let r = catch_unwind(AssertUnwindSafe(|| {
        ausfuehren(job, store, data_dir.as_deref())
    }));
    let r = match r {
        Ok(r) => r,
        Err(_) => {
            // Zustand des Stores kann halb sein: neu.
            *store = SidecarStore::new(data_dir.clone());
            match ersatz {
                Some(e) => e,
                None => return true,
            }
        }
    };
    if results.send(r).is_err() {
        return false;
    }
    waker();
    true
}

/// Neue Auftraege aus dem Kanal in die zwei Warteschlangen; `blockieren`:
/// auf den ersten warten. `false` = Kanal zu und nichts mehr da.
fn einsammeln(
    jobs: &Receiver<IoJob>,
    eilig: &mut VecDeque<IoJob>,
    hinten: &mut VecDeque<IoJob>,
    blockieren: bool,
) -> bool {
    let mut ablegen = |j: IoJob| {
        if j.is_background() {
            hinten.push_back(j);
        } else {
            eilig.push_back(j);
        }
    };
    if blockieren {
        match jobs.recv() {
            Ok(j) => ablegen(j),
            Err(_) => return false,
        }
    }
    while let Ok(j) = jobs.try_recv() {
        ablegen(j);
    }
    true
}

impl IoWorker {
    /// Startet `lumen-io`; `data_dir` = Datenordner fuer den Ausweichordner.
    pub fn new(data_dir: Option<PathBuf>, waker: Waker) -> io::Result<IoWorker> {
        let (tx, jobs) = channel::<IoJob>();
        let (results, rx) = channel::<IoResult>();
        let handle = std::thread::Builder::new()
            .name("lumen-io".to_owned())
            .spawn(move || {
                let mut data_dir = data_dir;
                let mut store = SidecarStore::new(data_dir.clone());
                let mut eilig = VecDeque::new();
                let mut hinten = VecDeque::new();
                loop {
                    let leer = eilig.is_empty() && hinten.is_empty();
                    if !einsammeln(&jobs, &mut eilig, &mut hinten, leer) {
                        return;
                    }
                    let Some(job) = eilig.pop_front().or_else(|| hinten.pop_front()) else {
                        continue;
                    };
                    // Reihenfolge je Foto: wartende liegengebliebene
                    // Begleitdateien desselben Fotos zuerst.
                    if let Some(p) = job.sidecar_photo() {
                        let mut vorher = Vec::new();
                        let mut rest = VecDeque::with_capacity(hinten.len());
                        for j in hinten.drain(..) {
                            if j.is_pending_for(p) {
                                vorher.push(j);
                            } else {
                                rest.push_back(j);
                            }
                        }
                        hinten = rest;
                        for v in vorher {
                            if !einzeln(v, &mut store, &mut data_dir, &results, &waker) {
                                return;
                            }
                        }
                    }
                    if !einzeln(job, &mut store, &mut data_dir, &results, &waker) {
                        return;
                    }
                }
            })?;
        Ok(IoWorker {
            tx,
            handle: std::sync::Mutex::new(Some(handle)),
            rx,
            lost: std::sync::Mutex::new(VecDeque::new()),
        })
    }

    /// Reiht einen Auftrag ein. Ist der Thread weg, kommt sofort ein
    /// Fehlerergebnis (wie nach einer Panik); `false` meldet das.
    pub fn send(&self, job: IoJob) -> bool {
        match self.tx.send(job) {
            Ok(()) => true,
            Err(e) => {
                if let Some(r) = e.0.panic_result() {
                    self.lost_queue().push_back(r);
                }
                false
            }
        }
    }

    /// Testhaken: beendet den Thread und wartet darauf (Pfad „Thread weg“).
    #[doc(hidden)]
    pub fn __stop_thread(&self) {
        let _ = self.tx.send(IoJob::__Stop);
        let h = self
            .handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(h) = h {
            let _ = h.join();
        }
    }

    fn lost_queue(&self) -> std::sync::MutexGuard<'_, VecDeque<IoResult>> {
        self.lost
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Naechstes Ergebnis, falls da.
    pub fn try_recv(&self) -> Option<IoResult> {
        if let Some(r) = self.lost_queue().pop_front() {
            return Some(r);
        }
        self.rx.try_recv().ok()
    }

    /// Naechstes Ergebnis, hoechstens `d` blockierend gewartet (Beenden,
    /// Grafikfehler).
    pub fn recv_timeout(&self, d: std::time::Duration) -> Option<IoResult> {
        if let Some(r) = self.lost_queue().pop_front() {
            return Some(r);
        }
        self.rx.recv_timeout(d).ok()
    }
}

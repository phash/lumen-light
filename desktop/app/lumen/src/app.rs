//! Die App (`LumenApp<R: Renderer>`): Bildsitzung, Laden in Stufen, Ordner
//! blaettern (Spec „Ablauf je Bild“, „Bildwechsel“, „Ordner blättern“).
//!
//! `logic()` ruft nur `tick_logic` (Ruling 16): Kanaele leeren, Verlauf
//! ticken, Autosave-Auftraege schicken, bei `dirty` rendern, Renderer
//! pollen, Fristen bestellen. `ui()` zeichnet nur und gibt Klicks als
//! Befehls-ID an den Befehlsbus.
//!
//! Autosave (Task 15, Spec „Begleitdatei `.lumen`“): jede Bearbeitung setzt
//! `edited`; `note_edit` reicht den Stand an die `AutosaveQueue`, die die
//! Auftraege fuer `lumen-io` erzeugt. Fokusverlust schreibt sofort,
//! Fokus-Rueckkehr liest die Begleitdatei neu (Konflikt).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

use lumen_core::adjustments::{
    AdjustmentKey, HslAxisKind, HslChannel, ProcessVersion, ToneCurve, format_adjustment_value,
};
use lumen_core::auto_adjust::{
    ANALYSIS_SIZE, analyze_pixels, area_average_rgba, compute_auto_tone, compute_auto_wb,
    wb_from_pixel,
};
use lumen_core::auto_straighten::{
    ANALYSIS_SIZE as STRAIGHTEN_ANALYSIS_SIZE, analyze_straighten_angle, next_straighten_angle,
};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::keys::{EscInput, EscStep, KeyContext, Overlay, cmd, escape_step};
use lumen_core::editor::overlay::{OverlayCtx, OverlayEdit};
use lumen_core::editor::slider_keys::SliderSpec;
use lumen_core::editor::view::{PAN_STEP_PX, View, uv_to_texel};
use lumen_core::editor::{AdjustmentsInput, EditorState, LensPartial, LensSource, LinearPoint};
use lumen_core::histogram::HistogramBins;
use lumen_core::history::Millis as CoreMillis;
use lumen_core::lens::LensCorrection;
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMetaPatch, next_grid_index};
use lumen_core::library::selection::selection_announce;
use lumen_core::library::view_prefs::{LibraryView, clamp_tile};
use lumen_core::mask::{LocalAdjKey, MaskId, MaskInstance, MaskKind, MaskShape, count_by_kind};
use lumen_core::transform::{AspectRatio, CropRect};
use lumen_gpu::{DevelopParams, Geometry, NoiseModel, ReadbackData};
use lumen_raw::{DecoderRegistry, OpenOptions, RawError, proxy_long_edge};
use lumen_sidecar::{Fingerprint, Loaded, SidecarStore};

use lumen_catalog::events::StoredSidecar;
use lumen_catalog::xmp::LabelLang;
use lumen_catalog::{
    CatalogEvent, EditVersion, ImageId, PresetBodyState, PresetDbError, PresetId, PresetOrigin,
    PresetRow, VolumeKind,
};
use lumen_core::edit_state::PresetGeometry;
use lumen_core::presets::{PresetBody, export_file_name, profile_state, validate_preset_name};
use lumen_core::profile_yaml::{ProfileFile, serialize_profile_yaml};
use lumen_core::sched::CpuBudget;
use lumen_core::suggest_preset::Genre;
use lumen_net::{BrowserOpener, NetEvent, NetRequest};

use crate::autosave::{
    AutosaveQueue, Block, FingerprintOutcome, LoadInfo, QuitProgress, SaveStatus, WriteOrder,
    WriteOutcome,
};
use crate::builtin_panels::{
    ASPECTS, PanelCache, ParamValues, SectionChrome, aspect_from_value, aspect_label, aspect_value,
    axis_value, hsl_axis_label, hsl_channel_label, mask_feather, panel_cmd, panel_id, param,
    param_def, parse_hsl_param, parse_mask_param,
};
use crate::catalog_bridge::thumb_io::ThumbIo;
use crate::catalog_bridge::{CatalogOpener, CatalogPort, system_cpu_budget};
use crate::clock::{Clock, FakeClock, Millis};
use crate::commands::{CommandBus, CommandEnv};
use crate::diag::DiagRun;
use crate::events::{AppEvent, EventBus, OpenedImage};
use crate::export_worker::{ExportBackend, ExportItem, ExportJobId, ExportJobs};
use crate::folder::{FolderList, NavDir, is_raw_ext};
use crate::input::{self, AppFlags};
use crate::io_worker::{IoJob, IoResult, IoWorker, PendingOutcome, Waker, beside_signature};
use crate::library::batch_bar::{self, BatchAction};
use crate::library::card_dialog::{self, CardAction, CardDialog};
use crate::library::filter_bar::{self, FilterAction};
use crate::library::meta_controls::PickerState;
use crate::library::pages::{self, PageAction};
use crate::library::sources::{self, SourceAction, SourcesView};
use crate::library::state::LibraryDialog;
use crate::library::state::{CatalogPhase, LibraryState, ReqKind};
use crate::library::states::{self, StateAction};
use crate::library::tile::TileAction;
use crate::library::{grid, import_ui, job_bar, list, navigation, remove};
use crate::lifecycle::{
    LostPage, QUIT_WAIT_MS, QuitFlow, RestartDecision, decide, restart_env_with, unix_ms,
    write_pending_sync,
};
use crate::loader::{Loader, LoaderEvent};
use crate::loupe::{FakeLoupeOpen, LoupeOpenPort, LoupeOpener, LoupePrep, LoupeView};
use crate::marketplace::previews::Previews;
use crate::marketplace::{MarketplaceState, MktAction};
use crate::net_bridge::NetPort;
use crate::open_ui::{dialog_start_dir, drop_hint_visible, first_openable};
use crate::params::params_for_state;
use crate::render::{
    PreparedKind, PreparedValue, ReadbackRequest, RenderError, RenderSlot, Renderer, Target,
};
use crate::session::{
    Banner, BannerAction, BannerKind, CatalogEdit, OpenOrigin, RebuildTimer, Session, Stage,
    SuggestPhase, banner_cmd, proxy_rebuild_needed, raw_error_text,
};
use crate::settings::{LibrarySource, Settings, SettingsWriter};
use crate::thumb_jobs::{EditorThumbReq, ThumbDeps, ThumbJobs, job_from_wanted};
use crate::ui::export_dialog::{self, ExportDialog, ExportDialogAction};
use crate::ui::mask_list::{MaskListAction, MaskListView};
use crate::ui::overlay::{self, OverlayOutput};
use crate::ui::panels::{Choice, CurveHost, CurveOps, Gesture, PanelHost, ParamView};
use crate::ui::preset_dialog::{PresetAction, PresetDialog};
use crate::ui::viewport::{self, ViewUi, ViewportInput};
use crate::ui::{
    self, about, announce, banners, help, histogram, ids, preset_dialog, quit, sidebar, slider,
    suggestion, toolbar,
};
use crate::view::View as MainView;
use crate::{START_WINDOW_SIZE, cli, device, strings, theme};

mod batch;
mod publish;
mod sharp;

/// Wofuer ein Readback von `out_full` laeuft (Spec „Auto-Ton und Auto-WB“,
/// „WB-Pipette“).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadbackPurpose {
    /// Auto-Ton bzw. Auto-WB: Bild-Generation und Schluessel des
    /// Regler-Standes bei der Anforderung (`adjustments_key`); weicht einer
    /// ab, gehoert die Statistik zu einem anderen Stand und wird verworfen.
    AutoTone {
        generation: u64,
        adjustments_key: u64,
    },
    AutoWb {
        generation: u64,
        adjustments_key: u64,
    },
    Picker,
    /// Auto-Begradigen (Spec „Begradigen“): Bild-Generation und
    /// `f64::to_bits` des Winkels bei der Anforderung. Weicht eines davon beim
    /// Ergebnis ab, wird es verworfen (Bits statt `f64`, damit `Eq` bleibt und
    /// NaN sich selbst gleicht).
    AutoStraighten {
        generation: u64,
        angle_at_request_bits: u64,
    },
}

/// Schluessel eines Regler-Standes (Auto-Ton/-WB verwerfen veraltete
/// Ergebnisse): Hash der serialisierten Werte.
fn adjustments_key(a: &lumen_core::adjustments::Adjustments) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_vec(a).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// Eingang von `analyze_straighten_angle`: der Readback flaechig auf
/// `ANALYSIS_SIZE`² = 256×256 gemittelt, Seitenverhaeltnis gestaucht
/// (Spec „Begradigen“ 2; Web: `drawImage` bilinear). Leer bei einem
/// kaputten Readback.
pub fn straighten_analysis_input(d: &ReadbackData) -> Vec<u8> {
    #[allow(clippy::cast_possible_truncation)]
    const N: u32 = STRAIGHTEN_ANALYSIS_SIZE as u32;
    area_average_rgba(&d.rgba, d.width, d.height, N, N)
}

/// So lange nach der letzten Interaktion gilt der Nutzer als aktiv
/// (`CpuBudget::set_interacting`, Pools schrumpfen auf 1; wie die Pause des
/// GPU-Schedulers nach Interaktion).
pub const CPU_INTERACTION_MS: Millis = 250;

/// Hoechstzahl gemerkter stderr-Zeilen (`LumenApp::stderr_lines`).
const STDERR_KEEP: usize = 32;

/// Lange Kante (Geraetepixel) der Vorschaubild-Anforderungen von Lupe und
/// Vergleich bis zum ersten gezeichneten Frame (danach die Bildflaeche).
const LOUPE_PX_START: u32 = 1600;

/// Verzoegerung beim Blaettern mit gehaltener Taste.
pub const HELD_NAV_DELAY_MS: Millis = 150;

/// Drag-Proxy nach der letzten Taste an Masken- oder Geometrie-Werten (wie
/// die Buendelung eines Zugs im Verlauf): gehaltene Pfeile rendern in den
/// Drag-Proxy, danach einmal scharf (Final-Review N4, Befund 1).
pub const KEY_DRAG_MS: Millis = lumen_core::history::DEBOUNCE_MS;

/// Startet die App nach einem Grafikfehler neu (echt:
/// `lifecycle::ProcessSpawner`).
pub trait RestartSpawner {
    fn spawn(&self, args: &[OsString], env: &[(String, String)]) -> io::Result<()>;
}

/// Weder Portal noch zenity: kein Dateidialog moeglich.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogMissing;

/// Dateidialog (echt: `open_ui::RfdDialog`). `pick` laeuft auf einem
/// kurzlebigen Thread (`lumen-dialog`), nie auf dem UI-Thread.
pub trait FileDialogPort: Send + Sync {
    fn pick(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing>;
    /// Ordnerwahl fuer „Ordner hinzufügen …“ (N6 Task 15); ohne eigene
    /// Umsetzung wie „kein Dialog verfuegbar“.
    fn pick_folder(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        let _ = start;
        Err(DialogMissing)
    }
    /// Ordnerwahl „Lumen-Ordner“ (N11, Titel `DIALOG_LUMEN_FOLDER_TITLE`);
    /// ohne eigene Umsetzung wie `pick_folder`.
    fn pick_lumen_folder(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        self.pick_folder(start)
    }
    /// YAML-Profil zum Import waehlen (N7 Task 13, Filter „YAML-Profil
    /// (*.yaml;*.yml)“); ohne eigene Umsetzung wie „kein Dialog“.
    fn pick_profile(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        let _ = start;
        Err(DialogMissing)
    }
    /// Ziel fuer den YAML-Export (Vorschlag `default_name`); das
    /// Ueberschreiben einer vorhandenen Datei bestaetigt der System-Dialog.
    fn save_profile(
        &self,
        start: Option<PathBuf>,
        default_name: &str,
    ) -> Result<Option<PathBuf>, DialogMissing> {
        let _ = (start, default_name);
        Err(DialogMissing)
    }
}

/// „Im Dateimanager zeigen“ (N6 Task 15, echt: `open_ui::SystemReveal` mit
/// `xdg-open` bzw. `explorer` auf einem Hilfs-Thread). `reveal` kehrt sofort
/// zurueck.
pub trait FolderRevealPort: Send + Sync {
    fn reveal(&self, path: &Path);
}

/// Alles, was die App von aussen bekommt. `proxy_edge_override` und
/// `open_tweak` sind Testhaken (`None` = echtes Verhalten);
/// `restart_spawner: None` = kein Neustart moeglich (Fehlerseite).
pub struct AppDeps<R> {
    pub renderer: R,
    pub clock: Arc<dyn Clock>,
    pub registry: Arc<DecoderRegistry>,
    /// Datenordner (Ausweichordner der Begleitdateien); `None` = keiner.
    pub data_dir: Option<PathBuf>,
    /// Aufgeloeste Wurzeln (N11, `app_dirs::storage_roots`); `None` = keine
    /// (Tests, Diagnose, Selbsttest, oder ohne Daten-/Cache-Ordner).
    pub roots: Option<lumen_sidecar::app_dirs::StorageRoots>,
    /// `settings.toml`; `None` = Einstellungen nur im Speicher.
    pub settings_path: Option<PathBuf>,
    pub start: cli::Args,
    /// Feste Proxy-Kante statt aus der Fenstergroesse (Tests, Selbsttest).
    pub proxy_edge_override: Option<u32>,
    pub open_tweak: Option<fn(&mut OpenOptions)>,
    pub restart_spawner: Option<Box<dyn RestartSpawner>>,
    pub file_dialog: Option<Box<dyn FileDialogPort>>,
    /// Zahl der Neustarts nach Grafikfehlern (`LUMEN_RESTARTS`), `None` =
    /// normaler Start.
    pub restarted: Option<u32>,
    /// Zeitpunkt des letzten Neustarts in Unix-ms (`LUMEN_RESTART_AT`).
    pub restart_at: Option<u64>,
    /// Nach einem Neustart wieder zu oeffnen (Katalog-Bild, Ansicht).
    pub restart_view: crate::lifecycle::RestartView,
    /// `LUMEN_DIAG=frames`.
    pub diag: Option<crate::diag::DiagMode>,
    /// Katalog (N6); `None` = ohne Bibliothek (Tests, Selbsttest), die App
    /// startet dann im Editor wie in N3.
    pub catalog: Option<Box<dyn CatalogPort>>,
    /// Katalog in Wurzeln oeffnen (N11: „Erneut versuchen“, Ordnerwahl,
    /// Start mit `AwaitFolder`); `None` = nicht moeglich (Tests, Diagnose).
    pub catalog_opener: Option<Box<dyn CatalogOpener>>,
    /// Volumes fuer die Ordnerpruefung `lumen-dir-check` (N11, Pre-Flight
    /// F3); `None` = `SystemVolumes`.
    pub volumes: Option<Box<dyn lumen_catalog::VolumeSource>>,
    /// „Im Dateimanager zeigen“; `None` = Menuepunkt tut nichts.
    pub reveal: Option<Arc<dyn FolderRevealPort>>,
    /// GPU-Scheduler und Hintergrund-Renderer (N6 Task 20); `None` = keine
    /// Hintergrund-Vorschaubilder, keine Pause (Tests, Selbsttest).
    pub thumbs: Option<ThumbDeps>,
    /// Export-Thread `lumen-export` (N8 Task 8); `None` = kein Export
    /// (Tests, Selbsttest).
    pub export: Option<Box<dyn ExportBackend>>,
    /// Schaerfe-Pruefung `lumen-sharp-batch` (N11 Task 10); `None` = keine
    /// (Tests, Selbsttest, Diagnose).
    pub sharp: Option<Box<dyn crate::sharp_batch::SharpBatchPort>>,
    /// Decode der Lupe (N7 Task 4); `None` = echter Thread
    /// `lumen-loupe-open` ueber `registry`.
    pub loupe_open: Option<Box<dyn LoupeOpenPort>>,
    /// Netz des Marketplace (N9); `None` = kein Marketplace (Tests,
    /// Diagnose). Echt: `net_bridge::LazyNet`, Thread erst beim ersten Auftrag.
    pub net: Option<Box<dyn NetPort>>,
    /// System-Browser fuer „Zur Download-Seite“ (N10 Task 5); `None` = der
    /// Knopf meldet einen Fehler (Tests, Diagnose).
    pub browser: Option<Box<dyn BrowserOpener>>,
}

impl<R> AppDeps<R> {
    /// Standard fuer Tests: Testuhr, eingebaute Decoder, sonst nichts.
    pub fn test(renderer: R, clock: Arc<FakeClock>) -> AppDeps<R> {
        AppDeps {
            renderer,
            clock,
            registry: Arc::new(DecoderRegistry::with_builtin()),
            data_dir: None,
            roots: None,
            settings_path: None,
            start: cli::Args::default(),
            proxy_edge_override: None,
            open_tweak: None,
            restart_spawner: None,
            file_dialog: None,
            restarted: None,
            restart_at: None,
            restart_view: Default::default(),
            diag: None,
            catalog: None,
            catalog_opener: None,
            volumes: None,
            reveal: None,
            thumbs: None,
            export: None,
            sharp: None,
            loupe_open: Some(Box::new(FakeLoupeOpen::default())),
            net: None,
            browser: None,
        }
    }
}

/// Ansage beim Blaettern: „2 nicht verfügbare Bilder übersprungen.“ (A65).
fn nav_skipped_text(n: usize) -> String {
    if n == 1 {
        strings::NAV_SKIPPED_ONE.to_owned()
    } else {
        format!("{n}{}", strings::NAV_SKIPPED_SUFFIX)
    }
}

/// Ergebnis eines Dialog- oder Ablege-Threads.
enum OpenUiResult {
    Dialog(Result<Option<PathBuf>, DialogMissing>),
    Drop(Option<PathBuf>),
    /// Ordnerwahl „Ordner hinzufügen …“.
    FolderDialog(Result<Option<PathBuf>, DialogMissing>),
    /// Ablegen auf die Bibliothek: aufzunehmende Ordner.
    DropFolders(import_ui::DropFolders),
    /// Zielwahl im Kamera-Import („Ändern …“).
    CardTarget(Result<Option<PathBuf>, DialogMissing>),
    /// Fester Zielordner im Export-Dialog („…“, N8).
    ExportFolder(Result<Option<PathBuf>, DialogMissing>),
    /// Smart-Suggestion (N7 Task 12): Genre aus der Statistik der
    /// Ausgabe des Bildes `generation`.
    Suggestion {
        generation: u64,
        genre: Option<Genre>,
    },
    /// YAML-Profil zum Import gewaehlt (N7 Task 13); der Auftrag steht in
    /// `LumenApp::profile_import`.
    ProfilePick(Result<Option<PathBuf>, DialogMissing>),
    /// Lumen-Ordner gewaehlt (N11, „Anderen Ordner wählen …“).
    LumenFolder {
        purpose: crate::storage::FolderPurpose,
        result: Result<Option<PathBuf>, DialogMissing>,
    },
    /// Ergebnis von `lumen-dir-check` fuer `target`.
    DirCheck {
        purpose: crate::storage::FolderPurpose,
        target: PathBuf,
        result: Result<lumen_catalog::lumen_dir::TargetOk, lumen_catalog::lumen_dir::TargetRefusal>,
    },
    /// Pruefung eines Ziels fuer „Lumen-Ordner verschieben …“ (N11 Task 5):
    /// Ergebnis der Ordnerpruefung, Groesse und Platz; Fehler als Text.
    MoveCheck {
        target: PathBuf,
        result: Result<(lumen_catalog::lumen_dir::TargetOk, u64), String>,
    },
    /// Groesse der alten Daten nach dem Verschieben (`lumen-dir-clean`).
    OldDataSize {
        paths: lumen_catalog::CatalogPaths,
        bytes: u64,
    },
    /// „Alte Daten löschen“ fertig (geloeschte Bytes oder Fehler).
    OldDataDeleted(Result<u64, String>),
    /// Ziel des YAML-Exports: Text und Dialog-Nummer beim Ausloesen.
    ProfileSave {
        result: Result<Option<PathBuf>, DialogMissing>,
        text: String,
        dialog: Option<u64>,
    },
}

/// Generation der `fetch_rows`-Anfragen des Exports: ihre `Rows` gehen an
/// den Export, nicht an die Bibliothek (deren Generationen zaehlen von 1).
const EXPORT_ROWS_GENERATION: u64 = u64::MAX;
/// Versuche des Export-Zeilenabrufs, bevor Bilder als nicht lieferbar
/// gelten.
const EXPORT_ROWS_TRIES: u32 = 3;
/// Hoechstens so viele Zeilen je Anfrage des Exports.
const EXPORT_ROWS_BATCH: usize = 1_000;

/// Nachricht des Kopier-Threads `lumen-dir-move` (N11 Task 5).
enum MoveMsg {
    Progress(lumen_catalog::lumen_dir::MoveProgress),
    /// Fertig: geprueftes Plan-Ergebnis (noch im Temp-Unterordner) oder
    /// Fehler/Abbruch (Teilkopie schon weggeraeumt).
    Done(Result<lumen_catalog::lumen_dir::MovePlan, lumen_catalog::lumen_dir::MoveError>),
}

/// Laufendes Verschieben: Ziel, alte Wurzeln, Abbruch, Kanal.
struct MoveRun {
    target: PathBuf,
    roots: lumen_sidecar::app_dirs::StorageRoots,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    rx: mpsc::Receiver<MoveMsg>,
}

/// Offener Export-Dialog (N8 Task 9) und woher die Bilder kommen.
struct ExportRequest {
    dialog: ExportDialog,
    /// `None` = das offene Bild (Editor); sonst Katalog-IDs der Auswahl bzw.
    /// des aktiven Bildes (Bibliothek).
    ids: Option<Vec<ImageId>>,
}

/// Zeilen fuer Dialog (Offline-Zaehlung) und Stapel (Pfade): aus dem Cache
/// oder per eigener `fetch_rows`-Anfrage (`EXPORT_ROWS_GENERATION`).
#[derive(Default)]
struct ExportRows {
    rows: HashMap<ImageId, lumen_catalog::schema::ImageRow>,
    /// Angefragt, Antwort steht aus (eine Anfrage zur Zeit).
    in_flight: Option<Vec<ImageId>>,
    /// Gescheiterte Abrufe in Folge (Review r2 APPLIBRARY-8: ein
    /// voruebergehender Lesefehler streicht die Bilder nicht sofort).
    failures: u32,
    /// Vom Katalog nicht geliefert (inzwischen entfernt).
    unknown: HashSet<ImageId>,
}

/// Bestaetigter Export, der noch auf Zeilen, Katalogstaende oder das volle
/// Bild wartet (Reihenfolge der Bilder bleibt).
struct PendingExport {
    /// Laufende Nummer (Jobleiste `export-waiting-{n}`).
    seq: u64,
    opts: lumen_export::ExportOptions,
    entries: Vec<PendingEntry>,
}

/// Ein Bild eines wartenden Exports.
enum PendingEntry {
    /// Das offene Bild: wartet auf sein volles Bild (`live_export_item`).
    /// `state` = sein Stand im Speicher (je Frame nachgefuehrt, solange es
    /// bearbeitbar offen ist). Wechselt das Bild vorher, geht genau dieser
    /// Stand in den Stapel (`ExportItem::state`), nie ein neu gelesener:
    /// der Autosave des Wechsels kann noch laufen (Begleitdatei auf
    /// `lumen-io`, Katalog bei laufendem Schreibauftrag ohne neues
    /// `upsert_edit`). Ohne Stand (nie bearbeitbar) gilt der Katalog- bzw.
    /// Dateiweg.
    Live {
        generation: u64,
        path: PathBuf,
        id: Option<ImageId>,
        state: Option<Box<ImageEditState>>,
    },
    /// Katalogbild: wartet auf seine Zeile.
    Row(ImageId),
    /// Wartet auf die Antwort auf `load_edit` (gestellt nach dem
    /// Autosave-Flush, ueber den Writer also nach jedem `upsert_edit`).
    Edit {
        req: u64,
        path: PathBuf,
    },
    Ready(Box<ExportItem>),
    /// Offline oder nicht mehr im Katalog: uebersprungen.
    Skip,
}

/// Ordner des offenen Bildes und Position darin.
#[derive(Debug, Default)]
struct FolderNav {
    /// Ordner, zu dem `list`/`unreadable` gehoeren.
    dir: Option<PathBuf>,
    list: Option<FolderList>,
    /// Auflisten scheiterte: Blaettern aus, „– von –“.
    unreadable: bool,
    /// Dateiname der Position (das offene oder beim Halten das naechste Bild).
    name: Option<OsString>,
    /// Index der Position; `exact = false`: die Datei fehlt in der Liste,
    /// `pos` ist ihr naechster vorhandener Nachbar.
    pos: Option<usize>,
    exact: bool,
    /// Auflisten laeuft fuer diesen Ordner.
    listing: Option<PathBuf>,
    /// Gehaltene Taste: Oeffnen zu diesem Zeitpunkt.
    open_due: Option<Millis>,
}

impl FolderNav {
    fn follow_name(&mut self) {
        let (Some(list), Some(name)) = (&self.list, &self.name) else {
            self.pos = None;
            return;
        };
        match list.position(name) {
            Some(i) => {
                self.pos = Some(i);
                self.exact = true;
            }
            None => {
                self.pos = Some(list.insertion_point(name));
                self.exact = false;
            }
        }
    }
}

/// Rauschmodell des offenen Bildes (N5 Task 9, Ruling 3): aus dem Proxy
/// (`full == false`) oder dem vollen Decode (`full == true`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseState {
    pub generation: u64,
    pub model: NoiseModel,
    pub full: bool,
}

/// Laufender Schreibauftrag des Preset-Dialogs (N7 Task 12): Anfrage,
/// Bild-Generation und Dialog-Nummer beim Absenden. Die Antwort setzt
/// `loaded` nur fuer dasselbe Bild und faerbt nur denselben Dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PresetWrite {
    req: u64,
    generation: Option<u64>,
    dialog: u64,
    /// YAML-Import (N7 Task 13): `Some(true)` aus dem Editor (das neue
    /// Preset wird `loaded`), `Some(false)` aus der Bibliothek (nur Ansage).
    import: Option<bool>,
}

/// Laufender YAML-Import (N7 Task 13): von der Dateiwahl bis zum
/// `create_preset`. Ein Import zur Zeit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProfileImport {
    /// Ausgeloest im Editor (sonst Bibliothek).
    editor: bool,
    /// Bild-Generation beim Ausloesen.
    generation: Option<u64>,
    /// Nummer des Preset-Dialogs, aus dem importiert wurde.
    dialog: Option<u64>,
}

pub struct LumenApp<R: Renderer> {
    /// Ablege-Hinweis im Leerzustand (Drag & Drop geht unter Wayland nicht).
    pub drop_hint: bool,
    /// Letzter ueber den Befehlsbus ausgeloeste Befehl.
    pub last_command: Option<&'static str>,
    pub commands: CommandBus,
    pub settings: Settings,
    pub settings_writer: SettingsWriter,
    pub events: EventBus,
    pub clock: Arc<dyn Clock>,
    renderer: R,
    loader: Loader<R::Prepared>,
    io: IoWorker,
    state: EditorState,
    session: Option<Session>,
    /// Vorschaubild-Auftraege, Editor-Vorschaubild, GPU-Scheduler (N6 Task 20).
    thumbs: ThumbJobs,
    banners: Vec<Banner>,
    /// Fehlerbanner (Decode, Render, Dateidialog), das ein Katalog-
    /// Schreibfehler (`CatalogWrite`, gleicher Platz) verdraengt hat: kommt
    /// zurueck, sobald der Schreibfehler erledigt bzw. geschlossen ist
    /// (Abschluss-Review R2 app-data 7).
    displaced_error: Option<Banner>,
    folder: FolderNav,
    /// Startpfad: erst als Ordner versuchen, sonst als Datei oeffnen.
    start_probe: Option<PathBuf>,
    generation: u64,
    proxy_edge_override: Option<u32>,
    /// Letzte echte Viewport-Groesse (logische Pixel) und Skalierung.
    viewport: Option<([u32; 2], f32)>,
    rebuild: RebuildTimer,
    /// Renderer haelt noch das alte Bild (abgedunkelt bis zur ersten Stufe).
    renderer_stale: bool,
    dirty: bool,
    /// Seit dem letzten `note_edit` bearbeitet (Autosave).
    edited: bool,
    autosave: AutosaveQueue,
    /// Generationen abgebrochener Bilder, deren Autosave auf den
    /// Fingerabdruck wartet (Spec „Bildwechsel vor dem Hash“).
    hash_wait: Vec<(u64, PathBuf)>,
    /// Stand der Begleitdatei fuer „Trotzdem anwenden“ (anderes Bild).
    sidecar_offer: Option<ImageEditState>,
    /// Fremder Stand fuer „Fremde Version übernehmen“ (bis zum Bildwechsel).
    foreign: Option<ImageEditState>,
    /// Zoom, Schwenk, Vergleich, Pipette (Spec „Ansichtszustand“).
    view_ui: ViewUi,
    /// Zuletzt gezeichnetes Bildrechteck (logische Pixel).
    image_rect: Option<egui::Rect>,
    /// Ein Zeiger-Ziehen an einem Bearbeitungs-Widget laeuft (Drag-Proxy).
    drag: bool,
    /// Das Ziehen bzw. die Tasten-Geste gilt einem Entrauschen-Regler:
    /// Entrauschen-Ziehbild statt Drag-Proxy (Ruling 15).
    drag_denoise: bool,
    /// Rauschmodell des offenen Bildes (N5 Task 9).
    noise: Option<NoiseState>,
    /// Tasten-Geste an Masken- oder Geometrie-Werten (Schubsen am Griff,
    /// Regler-Tasten): Drag-Proxy bis zu diesem Zeitpunkt, danach ein
    /// scharfer Render (`KEY_DRAG_MS` nach der letzten Taste).
    key_drag_until: Option<Millis>,
    /// `out_before` braucht einen Bypass-Render (Vergleich an, Proxy neu,
    /// Geometrie/Linse geaendert, Zielgroesse gewechselt).
    before_dirty: bool,
    /// Ziel und Parameter des letzten gelungenen Renders des angezeigten
    /// Ziels (Spec „Render überspringen“); `None` nach Bildwechsel bzw. neuem
    /// Proxy.
    last_render: Option<(Target, DevelopParams)>,
    /// Geometrie-Stand beim letzten Render (`before_dirty` bei Aenderung).
    geo_seen: Option<GeoKey>,
    /// Der Crop-Modus wurde eben verlassen: nach dem Render den Schwenk
    /// klemmen bzw. bei OOM den Modus wieder einschalten.
    crop_leaving: bool,
    /// Im naechsten `ui()` den Schwenk auf die neue Bildgroesse klemmen.
    pan_klemmen: bool,
    /// Viewport-Platz des letzten Frames (Anmeldung der Overlays vor der
    /// Seitenleiste, `ui::overlay`).
    viewport_rect: Option<egui::Rect>,
    /// Ein Crop-Griff oder die Crop-Flaeche hatte im letzten Frame den
    /// Fokus (ein Maskengriff bleibt beim Verlassen des Modus fokussiert).
    crop_focus: bool,
    /// Im naechsten `ui()` den Fokus auf den Viewport legen (Crop-Modus mit
    /// fokussiertem Griff verlassen, Spec „Fokus und Pfeile“).
    focus_viewport: bool,
    /// Letzte Ansage der `Polite`-Region (`editor-announce`), leer = keine.
    announcement: String,
    /// Gewuenschter Readback, gestellt im naechsten `logic()`.
    readback_wanted: Option<(ReadbackPurpose, ReadbackRequest)>,
    /// Readback unterwegs.
    readback_pending: Option<ReadbackPurpose>,
    /// N7 Task 14: Batch-Apply, Toast und Rueckgaengig (`app/batch.rs`).
    batch: batch::BatchUi,
    /// Schaerfe-Pruefung (N11 Task 10).
    sharp: sharp::SharpUi,
    /// N7 Task 12: offener Preset-Dialog.
    preset_dialog: Option<PresetDialog>,
    /// Ausloeser des Preset-Dialogs fuer die Fokus-Rueckgabe beim Schliessen
    /// (Spec „Dialoge“): `Some(test_id)` = Knopf, `None` = Taste/Menue
    /// (Viewport). Abschluss-Review R2 app-data 2.
    preset_return: Option<&'static str>,
    /// Der naechste `builtin.presets.open` kommt vom Knopf `editor-presets`.
    preset_from_button: bool,
    /// Fokuswunsch per Test-ID fuer das naechste `ui()` (Knoepfe mit
    /// Auto-ID, `a11y::request_focus_wish`).
    focus_wish: Option<&'static str>,
    /// Laufender Schreibauftrag des Dialogs (Speichern, Ueberschreiben,
    /// Loeschen); die Antwort zaehlt auch, wenn der Dialog schon zu ist.
    preset_write: Option<PresetWrite>,
    /// In `ui()` gesammelte Dialog-Aktionen, abgearbeitet in `logic()`;
    /// je Aktion Dialog-Nummer und Bild-Generation (sonst verworfen).
    preset_actions: Vec<(u64, u64, PresetAction)>,
    /// Laufende Nummer der Preset-Dialoge (`PresetDialog::serial`).
    preset_dialog_serial: u64,
    /// N9 Task 14: Veroeffentlichen aus dem Preset-Dialog.
    publish: publish::PublishUi,
    /// N7 Task 13: laufender YAML-Import (Dateiwahl, Lesen auf `lumen-io`).
    profile_import: Option<ProfileImport>,
    /// Export des geladenen Presets ueber das Menue: (Listenabfrage, Preset).
    profile_export_list: Option<(u64, PresetId)>,
    /// Laufende YAML-Schreibauftraege auf `lumen-io`: Ziel, Dialog-Nummer.
    profile_writes: Vec<(PathBuf, Option<u64>)>,
    /// Liste fuer „Anwenden“ der Smart-Suggestion: (Anfrage, Genre,
    /// Bild-Generation).
    suggest_req: Option<(u64, Genre, u64)>,
    /// Zuletzt auf stderr geschriebene Meldungen (`stderr_lines`).
    stderr_lines: Vec<String>,
    /// Letztes Histogramm des angezeigten Ziels.
    histogram: Option<HistogramBins>,
    /// Histogramm angefragt, noch nicht abgeholt.
    histogram_wait: bool,
    title: String,
    restart_spawner: Option<Box<dyn RestartSpawner>>,
    file_dialog: Option<Arc<dyn FileDialogPort>>,
    reveal: Option<Arc<dyn FolderRevealPort>>,
    /// Weckt den UI-Thread (Worker, Dialog, Ablegen).
    waker: Waker,
    /// Ergebnisse der Dialog- und Ablege-Threads.
    open_tx: mpsc::Sender<OpenUiResult>,
    open_rx: mpsc::Receiver<OpenUiResult>,
    /// Ein Dateidialog ist offen (ein zweiter wird nicht gestartet).
    dialog_open: bool,
    /// Pass, dessen abgelegte Dateien schon verarbeitet sind (verdeckt ruft
    /// eframe `logic()` mit der Eingabe des letzten Passes erneut).
    drop_pass: Option<u64>,
    /// Der Bypass-Knopf der Werkzeugleiste wird gehalten.
    bypass_button: bool,
    /// Ausgeloeste Befehle in Reihenfolge (Tests, Diagnose).
    dispatch_log: Vec<&'static str>,
    /// Beschreibungen der Seitenleisten-Panels (`describe` nur bei
    /// Aenderung eines `describe_affects`-Params).
    panels: PanelCache,
    /// Param-Werte der Panels inkl. UI-Params (`builtin.hsl.axis`).
    params: ParamValues,
    /// Maskenliste der Seitenleiste (in `logic()` gebaut; `None` ohne Masken).
    mask_list: Option<MaskListView>,
    /// Kopie der Tonkurve fuer den Kurveneditor dieses Frames (die
    /// Aenderungen leihen den Editor-Zustand, die Anzeige diese Kopie).
    curve_view: Option<ToneCurve>,
    /// Hilfe-Dialog „Tastenkürzel“ offen.
    help_open: bool,
    /// N10: Einfuehrung offen (Seite), `None` = zu.
    onboarding: Option<crate::ui::onboarding::OnboardingState>,
    /// Einfuehrung darf automatisch erscheinen (echte Nutzereinstellungen,
    /// kein Diagnosemodus); einmal im ersten `logic()` ausgewertet.
    onboarding_eligible: bool,
    onboarding_checked: bool,
    /// Konfigordner (`settings.toml`): ein Ziel dort darf die
    /// Einstellungsdateien enthalten (Final-Review storage-4).
    config_dir: Option<PathBuf>,
    /// Dialog „Über Lumen“ offen.
    about_open: bool,
    /// Der Blaetter-Befehl kommt von einer gehaltenen Taste (verzoegert
    /// oeffnen, `HELD_NAV_DELAY_MS`).
    nav_held: bool,
    /// Datenordner (synchrones Schreiben in `on_exit`).
    data_dir: Option<PathBuf>,
    /// Beenden (Fenster schliessen oder Menue).
    quit: QuitFlow,
    /// Nach einem Grafikfehler: Seite statt Editor, keine GPU-Arbeit mehr.
    lost: Option<LostPage>,
    restarted: Option<u32>,
    restart_at: Option<u64>,
    /// Nach einem Neustart: dieses Katalog-Bild oeffnen, sobald der Katalog
    /// offen ist.
    restart_open: Option<ImageId>,
    /// `LUMEN_DIAG=frames`.
    diag: Option<DiagRun>,
    /// `logic()`-Zeit des laufenden Mess-Frames (ohne Render-Submit), `ui()`
    /// kommt dazu.
    diag_logic: Option<Duration>,
    /// Katalog (N6), `None` ohne Bibliothek.
    catalog: Option<Box<dyn CatalogPort>>,
    /// Oeffnet den Katalog neu (N11), `None` = nicht moeglich.
    catalog_opener: Option<Box<dyn CatalogOpener>>,
    /// Benutzte Wurzeln (N11); `None` in Tests/Diagnose.
    roots: Option<lumen_sidecar::app_dirs::StorageRoots>,
    /// Start mit `AwaitFolder` (N11): noch kein Katalog, die Ordnerseite des
    /// Onboardings legt den Lumen-Ordner fest (`adopt_roots`).
    await_folder: bool,
    /// Laufende Ordnerwahl (N11): Zweck und Stand (gewaehlt, Pruefung).
    folder_purpose: Option<crate::storage::FolderPurpose>,
    folder_pick: crate::storage::FolderPick,
    /// Rueckfrage „Neuen, leeren Katalog anlegen?“ fuer diesen Ordner.
    new_catalog_ask: Option<(PathBuf, lumen_catalog::lumen_dir::TargetOk)>,
    /// Volumes fuer `lumen-dir-check` (geteilt mit dem Kurzlaeufer).
    volumes: Arc<Mutex<Box<dyn lumen_catalog::VolumeSource>>>,
    /// Testhaken: Kartenwurzeln fuer `lumen-dir-check` statt
    /// `LUMEN_CARD_ROOTS` (Pre-Flight F3).
    dir_check_card_roots: Option<Vec<PathBuf>>,
    /// „Lumen-Ordner verschieben …“ (N11 Task 5): offener Dialog und der
    /// laufende Kopier-Thread.
    move_view: Option<crate::storage::MoveView>,
    move_run: Option<MoveRun>,
    /// Hinweis auf die alten Daten nach dem Verschieben; einmal je Sitzung
    /// geprueft (`old_data_checked`).
    old_data: Option<crate::storage::OldDataView>,
    old_data_checked: bool,
    /// Testhaken: freier Platz im Ziel statt `free_bytes` (`Some`).
    move_free_bytes: Option<Option<u64>>,
    /// Testhaken: Kopier-Thread wartet vor dem Kopieren auf den Abbruch.
    move_hold: bool,
    /// Netz des Marketplace (N9), `None` ohne Marketplace.
    net: Option<Box<dyn NetPort>>,
    /// Update-Hinweis (N10 Task 5): Faelligkeit und Abruf unterwegs.
    update: crate::update_check::UpdateCheck,
    /// Version des gezeigten Hinweises „neue Version“ (fuer `dismissed`).
    update_shown: Option<lumen_net::__semver::Version>,
    browser: Option<Box<dyn BrowserOpener>>,
    /// Marketplace-Bereich (N9 Task 12).
    marketplace: MarketplaceState<egui::TextureHandle>,
    /// Bibliothek gegenueber dem Katalog.
    library: LibraryState<egui::TextureHandle>,
    /// Hauptansicht (ohne Katalog immer der Editor).
    view: MainView,
    /// CPU-Budget des Katalogs (Interaktion schaltet um).
    cpu: CpuBudget,
    /// Im Editor geoeffnete Katalog-Bilder dieser Sitzung (Foto -> ID,
    /// Karte): Autosave schreibt zuerst in den Katalog (N6 Task 16).
    catalog_photos: HashMap<PathBuf, CatalogPhoto>,
    /// Autosave-Auftrag eines Katalog-Bildes -> Katalog-Teil (ID,
    /// `savedAt`, Antwort auf sein `upsert_edit`, Ergebnis der Datei).
    catalog_tickets: HashMap<u64, CatalogTicket>,
    /// Je Katalog-Bild hoechstens ein `upsert_edit` unterwegs; der naechste
    /// Stand wartet (der juengste gewinnt) und geht mit der Revision der
    /// Antwort raus (N7 Task 10, Fix 1).
    upserts: HashMap<ImageId, UpsertLane>,
    /// Juengster Stand je Bild nach einem Writer-Fehler (`EditFailed`), fuer
    /// den naechsten Ausloeser (neuer Stand, Fokus zurueck).
    upsert_retry: HashMap<ImageId, PendingUpsert>,
    /// Katalog-Ereignisse, die das blockierende Warten (`write_blocking`)
    /// nicht selbst verarbeitet: danach normal in `poll_catalog`.
    deferred_catalog: Vec<CatalogEvent>,
    /// Edit-Revision von Katalog-Bildern, die nicht mehr offen sind, deren
    /// Autosave aber noch arbeitet (Wiederholung, Fingerabdruck, Beenden):
    /// beim Bildwechsel aus `Session::edit_revision` hierher verschoben, beim
    /// erneuten Oeffnen bzw. ohne offene Arbeit entfernt. Ein Bild steht nie
    /// zugleich hier und in der Sitzung (N7 Task 10).
    parked_revisions: HashMap<ImageId, i64>,
    /// Eigene Staende, die ein Katalog-Konflikt ueberholt hat (Batch, fremde
    /// Aenderung): nichts geht verloren, die Konfliktbehandlung (Task 14)
    /// bietet sie an. Je Bild der juengste (`at_ms`).
    lost_own: HashMap<ImageId, (i64, ImageEditState)>,
    /// Begleitdatei des offenen Bildes nach dem Neuladen des Katalog-Stands
    /// (`apply_reload`) neu schreiben, ohne `upsert_edit`: Bild -> Revision
    /// und `edit_hash` dieses Stands. Ein Autosave-Auftrag mit genau diesem
    /// Stand wird damit gestempelt; ein anderer Stand hebt den Eintrag auf
    /// (N7 Abschluss-Review R2 app-data 1/4).
    sidecar_resync: HashMap<ImageId, EditVersion>,
    /// Veraltete Begleitdateien, deren Loeschen wartet, bis der Autosave
    /// des Fotos ruht (N7 Task 11, Fix-Runde 1): (Foto, SHA-256) -> (Bild,
    /// Karte). Je Foto mehrere Dateien moeglich (eine Vormerkung je SHA-256,
    /// Abschluss-Review Nachlauf 2 catalog 3).
    obsolete_waiting: HashMap<(PathBuf, [u8; 32]), (ImageId, bool)>,
    /// Zaehler der Katalog-Edits (N7 Task 10: Revisionskonflikte bis zur
    /// Konfliktbehandlung im Editor, Task 14).
    edit_counters: crate::diag::EditCounters,
    /// Auftraege aus `CatalogEvent::PendingWrites` -> (ID, Version des
    /// Standes: Revision + `edit_hash`, Ruling 10).
    pending_tickets: HashMap<u64, (ImageId, EditVersion)>,
    /// Groesse und Fingerabdruck geoeffneter Katalog-Fotos (spart beim
    /// Neuversuch liegengebliebener Begleitdateien das Lesen des Fotos).
    known_fp: HashMap<PathBuf, (u64, Fingerprint)>,
    /// Hinweis der Bibliothek (Laufwerk offline, Datei fehlt).
    library_notice: Option<Banner>,
    /// Oeffnen aus der Bibliothek wartet auf die Zeile.
    library_open_wait: Option<ImageId>,
    /// Blaettern in der Ergebnisliste (gehaltene Taste bzw. Zeilen fehlen).
    catalog_nav: CatalogNav,
    /// Export-Thread (N8 Task 8), `None` = kein Export.
    export: Option<Box<dyn ExportBackend>>,
    /// Stapel dieser Sitzung (Jobleiste, Fehlerliste).
    export_jobs: ExportJobs,
    /// Beenden wartet auf die Rueckfrage „Export laeuft …“.
    export_quit_ask: bool,
    /// Rueckfrage bestaetigt: Beenden bricht den Export ab.
    export_quit_confirmed: bool,
    /// Offener Export-Dialog (N8 Task 9).
    export_request: Option<ExportRequest>,
    /// Zeilen fuer Dialog und wartende Stapel.
    export_rows: ExportRows,
    /// Bestaetigte Exporte, die noch warten (Jobleiste „Export wartet“,
    /// Beenden-Rueckfrage, N8 I3).
    export_pending: Vec<PendingExport>,
    /// Naechste Nummer eines wartenden Stapels.
    export_pending_seq: u64,
    /// Offene Liste `export-errors` dieses Stapels.
    export_result: Option<ExportJobId>,
    /// Offene Lupe (N7).
    loupe: Option<LoupeView>,
    loupe_open: Box<dyn LoupeOpenPort>,
    loupe_prep: LoupePrep<R::Prepared>,
    /// Eigenes Lesen aus `thumbs.sqlite` in Lupengroesse (ein Thread).
    loupe_io: Option<ThumbIo>,
    /// Generation je gezeigtem Bild (verwirft alte Decode-/Upload-Ergebnisse).
    loupe_gen: u64,
    /// Liste der Bibliothek beim letzten Abgleich.
    loupe_ids: Vec<i64>,
    loupe_picker: PickerState,
    /// Lange Kante der Lupe in Geraetepixeln (letzter Frame).
    loupe_px: u32,
    /// Naechster Zeitpunkt fuer „Vorschaubild auffrischen“.
    loupe_refresh_at: Option<Millis>,
    /// Naechster Zeitpunkt, ab dem ein schwerer Vorab-Render starten darf
    /// (250 ms Ruhe, Task 5).
    loupe_prefetch_at: Option<Millis>,
    /// Zuletzt an `lumen-loupe-open` gesendetes Fenster (nur bei Aenderung
    /// neu senden).
    loupe_sent: Option<(
        [Option<crate::loupe::open::WindowEntry>; 3],
        lumen_core::library::loupe::NavDir,
    )>,
    /// In diesem `logic()` wechselte das aktuelle Bild (Blaetter-Frame: kein
    /// Vorab-Render).
    loupe_stepped: bool,
    /// Vorschaubild-Anfragen der Lupe an ihren `ThumbIo` (Tests).
    loupe_thumb_log: Vec<(ImageId, u32)>,
    /// Vorschaubild-Lesen der Lupe bzw. des Vergleichs, das `ThumbIo` mit
    /// `retry` zurueckgab (Cache-Datei gerade nicht lesbar): Bild und Frist
    /// fuer den naechsten Versuch (Abschluss-Review R1).
    loupe_thumb_retry: Vec<(ImageId, Millis)>,
    /// Diagnosezaehler der Lupe (N7 Task 5).
    loupe_counters: crate::diag::LoupeCounters,
    /// Die GPU-Mittel des Editors sind seit dem Oeffnen der Lupe frei.
    editor_gpu_released: bool,
    /// Ruling A (Task 16 Fix-Runde 2): abgegebenes `Full` der ruhenden
    /// Sitzung, solange Lupe/Vergleich offen sind. `Weak`: lebt nur, solange
    /// die Lupe es haelt (Uebergabe); beim Zurueckwechseln zurueck an den
    /// Loader, sonst Neu-Decode.
    session_full_weak: Option<(u64, std::sync::Weak<lumen_raw::Rgb16Image>)>,
    /// Starke Referenz bis zur Uebergabe an die Lupe (`loupe_release_hold`:
    /// Bild nicht im Fenster, oder seine Zeile ist da und der Fensterauftrag
    /// hat es bereitgestellt).
    session_full_hold: Option<Arc<lumen_raw::Rgb16Image>>,
    /// Offene Lupen-Anforderungen aus `ui()`/`dispatch`, `tick_loupe` fuehrt
    /// sie aus.
    loupe_reqs: Vec<crate::loupe::LoupeReq>,
    /// Was der letzte Frame im 1:1-Zoom gezeichnet hat (Tests, Diagnose).
    loupe_zoom_drawn: Option<crate::loupe::zoom::ZoomDrawn>,
    /// Stand des Editors fuer die aus dem Editor geoeffnete Lupe (Task 15):
    /// (Katalog-ID, Stand); gilt dort vor dem Katalog-Edit.
    loupe_own: Option<(i64, ImageEditState)>,
    /// Offener Vergleich zweier Bilder (N7 Task 7); nie zugleich mit der
    /// Lupe.
    compare: Option<crate::loupe::compare::CompareView>,
    /// Lange Kante (Geraetepixel) einer Vergleichsflaeche (Vorschaubilder;
    /// getrennt von `loupe_px`).
    compare_px: u32,
    /// Farblabel-Menues der beiden Vergleichsbilder.
    compare_pickers: [PickerState; 2],
    /// Ausloeser des naechsten `builtin.library.compare_open` (Knopf
    /// `compare-open`); `None` = Befehl (Taste, Menue).
    compare_trigger: Option<crate::loupe::compare::CompareTrigger>,
    /// Schaerfe-Anzeige (N7 Task 7c): ein Zustand fuer Lupe und Vergleich,
    /// bewusst nicht in `settings.toml` (nach Neustart aus).
    sharpness: crate::loupe::SharpnessView,
    /// Messzeiten der Schaerfemessung je Bild (Diagnose).
    sharpness_diag: crate::diag::SharpnessDiag,
    /// Was der letzte Frame der Lupe vom Overlay zeichnete (Basis, Kachel).
    loupe_sharp_drawn: [bool; 2],
}

/// Ein im Editor geoeffnetes Katalog-Bild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CatalogPhoto {
    id: ImageId,
    /// Karten-Volume: Begleitdatei nur in den Ausweichordner (A47).
    card: bool,
}

/// Katalog-Teil eines Autosave-Auftrags (N7 Task 10, Fix 1).
#[derive(Debug)]
struct CatalogTicket {
    id: ImageId,
    /// `savedAt` der Datei (fuer `sidecar_written`).
    saved_at: String,
    /// `edit_hash` des geschriebenen Stands: `sidecar_written` meldet
    /// Revision und Hash (Abschluss-Review R2 catalog 1).
    edit_hash: [u8; 32],
    upsert: UpsertAnswer,
    /// Datei geschrieben, Stempel wartet auf `EditStored`.
    written: Option<lumen_sidecar::DiskState>,
}

/// Stand des `upsert_edit` eines Auftrags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpsertAnswer {
    /// Unterwegs oder wartend.
    Pending,
    /// `EditStored` mit dieser Revision: Datei darf gestempelt werden
    /// (`sidecar_written` traegt sie, Ruling 10).
    Stored(i64),
    /// Konflikt oder von einem neueren Stand ersetzt: nie stempeln.
    Never,
}

/// Ein `upsert_edit` unterwegs je Bild (mit seinem Stand), dahinter
/// hoechstens ein wartender Stand (der juengste).
#[derive(Debug)]
struct UpsertLane {
    req: u64,
    /// Erwartete Revision des unterwegs befindlichen `upsert_edit` (Basis
    /// der eigenen Kette, N7 Task 11).
    expected: Option<i64>,
    ticket: u64,
    state: Box<ImageEditState>,
    at_ms: i64,
    waiting: Option<PendingUpsert>,
}

/// Ein Stand fuer `upsert_edit`: `at_ms` = Entstehung (= `savedAt` seiner
/// Datei), `ticket` = sein Autosave-Auftrag. `base` = Revision, auf der er
/// aufbaut (nur fuer liegengebliebene Staende gesetzt: die erwartete
/// Revision des gescheiterten Versuchs, N7 Task 11).
#[derive(Debug)]
struct PendingUpsert {
    state: Box<ImageEditState>,
    at_ms: i64,
    ticket: u64,
    base: Option<i64>,
}

/// Antwort des Writers auf ein `upsert_edit`.
#[derive(Clone, Copy, Debug)]
enum UpsertReply {
    Stored(i64),
    Conflict(i64),
    Failed,
}

/// Blaettern im Editor ueber die Ergebnisliste der Bibliothek.
#[derive(Clone, Copy, Debug, Default)]
struct CatalogNav {
    /// Gehaltene Taste: Position (wandert sofort) und Oeffnen zu diesem
    /// Zeitpunkt.
    held: Option<(ImageId, Millis)>,
    /// Zeilen fehlten im Cache: nach dem Nachladen erneut blaettern.
    retry: Option<(NavDir, bool, ImageId)>,
}

/// Geometrie, die die Vorher-Seite betrifft: Zuschnitt, Winkel (Bits, damit
/// NaN sich selbst gleicht), Linse, Crop-Modus.
type GeoKey = (CropRect, u64, LensCorrection, bool);

/// Schriften, Thema und egui-Optionen (Spec „Zoom und Schwenken“: kein
/// UI-Zoom per Tastatur, sonst kaeme Strg+0 nie an).
pub fn setup_context(ctx: &egui::Context) {
    ctx.set_fonts(crate::fonts::font_definitions());
    theme::apply(ctx);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
}

/// Drag & Drop ist nur ohne nativen Wayland-Backend moeglich (winit 0.30.13).
fn drop_hint_from(cc: &eframe::CreationContext<'_>) -> bool {
    use wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    let wayland = matches!(
        cc.window_handle().map(|h| h.as_raw()),
        Ok(RawWindowHandle::Wayland(_))
    );
    drop_hint_visible(std::env::var_os("WAYLAND_DISPLAY").as_deref(), wayland)
}

fn viewport_of(ctx: &egui::Context) -> ([u32; 2], f32) {
    let r = ctx.content_rect();
    let groesse = [r.width(), r.height()].map(|v| {
        if v.is_finite() && v > 0.0 {
            v.round() as u32
        } else {
            0
        }
    });
    (groesse, ctx.pixels_per_point())
}

/// Banner „anderes Bild“ mit „Trotzdem anwenden“.
fn other_image_banner() -> Banner {
    let mut b = Banner::new(BannerKind::Sidecar, strings::SIDECAR_OTHER_IMAGE, true);
    b.actions.push(BannerAction {
        label: strings::SIDECAR_APPLY_ANYWAY,
        command: banner_cmd::SIDECAR_APPLY_ANYWAY,
        test_id: ids::SIDECAR_APPLY_ANYWAY,
    });
    b
}

/// N3-Konflikt „Datei aendert sich auf der Platte“: eigener Stand bleibt,
/// der fremde ist bis zum Bildwechsel uebernehmbar.
fn foreign_banner() -> Banner {
    let mut b = Banner::new(BannerKind::Sidecar, strings::SIDECAR_CHANGED_KEPT, true);
    b.actions.push(BannerAction {
        label: strings::SIDECAR_TAKE_FOREIGN,
        command: banner_cmd::SIDECAR_TAKE_FOREIGN,
        test_id: ids::SIDECAR_TAKE_FOREIGN,
    });
    b
}

/// Lupen-Aktion zu einem Meta-Patch einer Taste (Sterne, Label, Markierung).
fn loupe_meta_action(p: &ImageMetaPatch) -> Option<crate::loupe::ui::LoupeAction> {
    use crate::loupe::ui::LoupeAction;
    if let Some(r) = p.rating {
        Some(LoupeAction::Rate(r))
    } else if let Some(l) = p.color_label {
        Some(LoupeAction::Label(l))
    } else {
        p.flag.map(LoupeAction::Flag)
    }
}

/// Meta-Aenderung eines Bibliotheks-Befehls (Taste 0–5, 6–9, P/X/U).
fn library_patch(c: &str) -> Option<ImageMetaPatch> {
    let mut p = ImageMetaPatch::default();
    if let Some(r) = cmd::LIBRARY_RATE.iter().position(|x| *x == c) {
        p.rating = u8::try_from(r).ok();
        return Some(p);
    }
    let farben = [
        ColorLabel::Red,
        ColorLabel::Yellow,
        ColorLabel::Green,
        ColorLabel::Blue,
    ];
    if let Some(i) = cmd::LIBRARY_LABEL.iter().position(|x| *x == c) {
        p.color_label = Some(farben.get(i).copied());
        return Some(p);
    }
    p.flag = Some(match c {
        cmd::LIBRARY_FLAG_PICK => ImageFlag::Pick,
        cmd::LIBRARY_FLAG_REJECT => ImageFlag::Reject,
        cmd::LIBRARY_FLAG_NONE => ImageFlag::None,
        _ => return None,
    });
    Some(p)
}

impl<R: Renderer> LumenApp<R> {
    pub fn new(cc: &eframe::CreationContext<'_>, deps: AppDeps<R>) -> Self {
        let ctx = cc.egui_ctx.clone();
        setup_context(&ctx);
        let drop_hint = drop_hint_from(cc);
        let update_start = deps.clock.now();
        let wecker_ctx = ctx.clone();
        let waker: Waker = Arc::new(move || wecker_ctx.request_repaint());
        let loupe_open: Box<dyn LoupeOpenPort> = match deps.loupe_open {
            Some(p) => p,
            None => Box::new(LoupeOpener::spawn(
                Arc::clone(&deps.registry),
                Arc::clone(&waker),
            )),
        };
        let loupe_prep = LoupePrep::new(deps.renderer.preparer(), Arc::clone(&waker));
        let loader = Loader::new(
            deps.renderer.preparer(),
            deps.registry,
            Arc::clone(&waker),
            deps.open_tweak,
        );
        let mkt_waker = Arc::clone(&waker);
        let io = match IoWorker::new(deps.data_dir.clone(), Arc::clone(&waker)) {
            Ok(w) => w,
            // Ohne Thread laesst sich nichts lesen oder schreiben; ein
            // Fortfahren ohne Begleitdateien waere stiller Datenverlust.
            Err(e) => panic!("lumen-io: {e}"),
        };
        let (settings, warnung, beschreibbar) =
            Settings::load_checked(deps.settings_path.as_deref());
        if let Some(w) = &warnung {
            eprintln!("{w}");
        }
        // Defekt: vor dem Ersetzen nach `.bak` (APPEDITOR-3 r2); nicht
        // lesbar: Hinweis auch in der UI (nach dem Aufbau unten).
        let defekt = warnung.is_some() && beschreibbar;
        // Datei defekt oder unlesbar: nie auf den Plattform-Standard
        // ausweichen (gleiche Regel wie `lib.rs::run`, Final-Review storage-2).
        let settings_damaged = warnung.is_some();
        let settings_hinweis = warnung.filter(|_| !beschreibbar);
        // Nicht lesbar: in dieser Sitzung nur im Speicher (APPEDITOR-10).
        let settings_path = deps.settings_path.clone().filter(|_| beschreibbar);
        let (vp, dpr) = viewport_of(&ctx);
        let (open_tx, open_rx) = mpsc::channel();
        // Startansicht (A22): Bibliothek, mit Pfad auf der Kommandozeile der
        // Editor; ohne Katalog immer der Editor.
        let restart_open = deps
            .restart_view
            .image_id
            .filter(|_| deps.restarted.is_some() && deps.catalog.is_some())
            .map(ImageId);
        // N11: erster Start ohne Katalog (`AwaitFolder`, gleiche Regel wie
        // `lib.rs::run`): Bibliothek mit Platzhalter, Ordnerseite im
        // Onboarding.
        let await_folder = deps.catalog.is_none()
            && deps.catalog_opener.is_some()
            && deps.roots.as_ref().is_some_and(|r| {
                crate::storage::start_mode(
                    r,
                    deps.settings_path.is_some() && deps.diag.is_none(),
                    settings_damaged,
                ) == crate::storage::StartMode::AwaitFolder
            });
        let view = if (deps.catalog.is_some() || await_folder)
            && deps.start.paths.is_empty()
            && restart_open.is_none()
        {
            MainView::Library
        } else {
            MainView::Editor
        };
        // Kernzahlen fuer das CPU-Budget (A68), einmal beim Start.
        // N11: auch ohne Katalog, wenn er spaeter geoeffnet werden kann.
        let cpu = if deps.catalog.is_some() || deps.catalog_opener.is_some() {
            system_cpu_budget()
        } else {
            CpuBudget::new(1, 1)
        };
        if let Some(c) = &deps.catalog {
            c.set_cpu(cpu);
            // XMP-Einstellungen (N6 Task 19); der Katalog startet mit „an“
            // und Deutsch, gesendet wird trotzdem immer (eindeutig).
            c.set_xmp_write(settings.import.xmp_write);
            c.set_xmp_label_lang(settings.import.xmp_label_lang);
        }
        let mut app = LumenApp {
            drop_hint,
            last_command: None,
            commands: CommandBus::builtin(),
            settings,
            settings_writer: SettingsWriter::new(settings_path, deps.clock.clone()),
            events: EventBus::new(),
            clock: deps.clock,
            renderer: deps.renderer,
            loader,
            io,
            state: EditorState::new(),
            session: None,
            banners: Vec::new(),
            displaced_error: None,
            folder: FolderNav::default(),
            start_probe: None,
            generation: 0,
            proxy_edge_override: deps.proxy_edge_override,
            viewport: (vp[0] > 0 && vp[1] > 0).then_some((vp, dpr)),
            rebuild: RebuildTimer::new(),
            renderer_stale: false,
            dirty: false,
            edited: false,
            autosave: AutosaveQueue::new(),
            hash_wait: Vec::new(),
            sidecar_offer: None,
            foreign: None,
            view_ui: ViewUi::default(),
            image_rect: None,
            drag: false,
            drag_denoise: false,
            noise: None,
            key_drag_until: None,
            before_dirty: false,
            last_render: None,
            geo_seen: None,
            crop_leaving: false,
            pan_klemmen: false,
            viewport_rect: None,
            crop_focus: false,
            focus_viewport: false,
            announcement: String::new(),
            readback_wanted: None,
            readback_pending: None,
            batch: batch::BatchUi::default(),
            sharp: sharp::SharpUi::new(deps.sharp),
            preset_dialog: None,
            preset_return: None,
            preset_from_button: false,
            focus_wish: None,
            preset_write: None,
            preset_actions: Vec::new(),
            preset_dialog_serial: 0,
            publish: publish::PublishUi::default(),
            profile_import: None,
            profile_export_list: None,
            profile_writes: Vec::new(),
            suggest_req: None,
            stderr_lines: Vec::new(),
            histogram: None,
            histogram_wait: false,
            title: strings::APP_NAME.to_owned(),
            restart_spawner: deps.restart_spawner,
            file_dialog: deps.file_dialog.map(Arc::from),
            reveal: deps.reveal,
            thumbs: ThumbJobs::new(deps.thumbs),
            waker,
            open_tx,
            open_rx,
            dialog_open: false,
            drop_pass: None,
            bypass_button: false,
            dispatch_log: Vec::new(),
            panels: PanelCache::new(),
            params: ParamValues::new(),
            mask_list: None,
            curve_view: None,
            help_open: false,
            onboarding: None,
            onboarding_eligible: deps.settings_path.is_some() && deps.diag.is_none(),
            onboarding_checked: false,
            config_dir: deps
                .settings_path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
            about_open: false,
            nav_held: false,
            data_dir: deps.data_dir.clone(),
            quit: QuitFlow::default(),
            lost: None,
            restarted: deps.restarted,
            restart_at: deps.restart_at,
            restart_open,
            diag: deps.diag.map(DiagRun::new),
            diag_logic: None,
            catalog: deps.catalog,
            catalog_opener: deps.catalog_opener,
            roots: deps.roots,
            await_folder,
            folder_purpose: None,
            folder_pick: crate::storage::FolderPick::default(),
            new_catalog_ask: None,
            volumes: Arc::new(Mutex::new(deps.volumes.unwrap_or_else(|| {
                Box::new(lumen_catalog::volumes::SystemVolumes::new())
            }))),
            dir_check_card_roots: None,
            move_view: None,
            move_run: None,
            old_data: None,
            old_data_checked: false,
            move_free_bytes: None,
            move_hold: false,
            net: deps.net,
            update: crate::update_check::UpdateCheck::new(update_start),
            update_shown: None,
            browser: deps.browser,
            marketplace: MarketplaceState::new(Previews::new(Some(mkt_waker))),
            library: LibraryState::new(),
            view,
            cpu,
            catalog_photos: HashMap::new(),
            catalog_tickets: HashMap::new(),
            upserts: HashMap::new(),
            upsert_retry: HashMap::new(),
            deferred_catalog: Vec::new(),
            parked_revisions: HashMap::new(),
            lost_own: HashMap::new(),
            sidecar_resync: HashMap::new(),
            obsolete_waiting: HashMap::new(),
            edit_counters: crate::diag::EditCounters::default(),
            pending_tickets: HashMap::new(),
            known_fp: HashMap::new(),
            library_notice: None,
            library_open_wait: None,
            catalog_nav: CatalogNav::default(),
            export: deps.export,
            export_jobs: ExportJobs::default(),
            export_quit_ask: false,
            export_quit_confirmed: false,
            export_request: None,
            export_rows: ExportRows::default(),
            export_pending: Vec::new(),
            export_pending_seq: 1,
            export_result: None,
            loupe: None,
            loupe_open,
            loupe_prep,
            loupe_io: None,
            loupe_gen: 0,
            loupe_ids: Vec::new(),
            loupe_picker: PickerState::default(),
            loupe_px: LOUPE_PX_START,
            loupe_refresh_at: None,
            loupe_prefetch_at: None,
            loupe_sent: None,
            loupe_stepped: false,
            loupe_thumb_log: Vec::new(),
            loupe_thumb_retry: Vec::new(),
            loupe_counters: crate::diag::LoupeCounters::default(),
            loupe_reqs: Vec::new(),
            loupe_zoom_drawn: None,
            loupe_own: None,
            compare: None,
            compare_px: LOUPE_PX_START,
            compare_pickers: Default::default(),
            compare_trigger: None,
            sharpness: crate::loupe::SharpnessView::Off,
            sharpness_diag: crate::diag::SharpnessDiag::default(),
            loupe_sharp_drawn: [false; 2],
            editor_gpu_released: false,
            session_full_weak: None,
            session_full_hold: None,
        };
        if defekt {
            app.settings_writer.backup_before_first_write();
        }
        if app.await_folder {
            app.library.set_await_folder();
        }
        // Server-Adresse (N9): nur gemerkt, kein Netz beim Start.
        if let Some(n) = app.net.as_deref_mut() {
            let env = std::env::var(crate::settings::NET_SERVER_ENV).ok();
            n.set_server(&app.settings.net.effective_server(env.as_deref()));
        }
        if let Some(w) = settings_hinweis {
            // Sichtbar in beiden Ansichten (Review r2 APPEDITOR-3).
            app.set_banner(Banner::new(BannerKind::Settings, w.clone(), true));
            app.library_notice = Some(Banner::new(BannerKind::Settings, w, true));
        }
        if deps.restarted.is_some() {
            app.set_banner(Banner::new(
                BannerKind::Restart,
                strings::RESTART_NOTICE,
                true,
            ));
        }
        // Software-Rasterer: trotzdem starten, Banner und stderr (Spec
        // „Fehlerbehandlung“).
        let adapter = app.renderer.adapter();
        if let Some(zeile) = device::software_stderr(&adapter) {
            eprintln!("{zeile}");
            app.set_banner(Banner::new(
                BannerKind::Software,
                strings::SOFTWARE_NOTICE,
                true,
            ));
        }
        if let Some(p) = deps.start.paths.into_iter().next() {
            let p = cli::absolute(p);
            app.start_probe = Some(p.clone());
            app.io.send(IoJob::List(p));
        }
        app
    }

    // ----- Einstellungen und Befehle -----

    /// Uebernimmt geladene Einstellungen; `path` = Ziel fuers Schreiben.
    pub fn set_settings(&mut self, s: Settings, path: Option<PathBuf>) {
        let alt = (
            self.settings.import.xmp_write,
            self.settings.import.xmp_label_lang,
        );
        self.settings = s;
        self.settings_writer = SettingsWriter::new(path, self.clock.clone());
        self.sync_xmp_settings(alt);
    }

    /// Aendert die Einstellungen und merkt sie zum entprellten Schreiben vor.
    pub fn update_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        let alt = (
            self.settings.import.xmp_write,
            self.settings.import.xmp_label_lang,
        );
        f(&mut self.settings);
        self.settings_writer.changed(&self.settings);
        self.sync_xmp_settings(alt);
    }

    /// Reicht geaenderte XMP-Einstellungen (`import.xmp_write`,
    /// `import.xmp_label_names`) an den Katalog weiter (N6 Task 19).
    fn sync_xmp_settings(&self, alt: (bool, LabelLang)) {
        let Some(c) = &self.catalog else {
            return;
        };
        if alt.0 != self.settings.import.xmp_write {
            c.set_xmp_write(self.settings.import.xmp_write);
        }
        if alt.1 != self.settings.import.xmp_label_lang {
            c.set_xmp_label_lang(self.settings.import.xmp_label_lang);
        }
    }

    /// Menue „Bibliothek → Bewertungen in XMP schreiben“ (Haekchen, O1 = b):
    /// Einstellung umschalten, speichern, an den Katalog (aus verwirft offene
    /// Auftraege, an schreibt nichts rueckwirkend, A74).
    fn toggle_xmp_write(&mut self) {
        self.update_settings(|s| s.import.xmp_write = !s.import.xmp_write);
    }

    /// Freischaltung der Befehle: `selection` = Bild offen (auch HE),
    /// `editable` = bearbeitbar (Ruling 14).
    pub fn command_env(&self) -> CommandEnv {
        let stage = self.stage();
        let preview = self.session.as_ref().is_some_and(|s| s.preview_installed);
        let offen = matches!(stage, Stage::Preview | Stage::Editable | Stage::He)
            || (stage == Stage::Failed && preview);
        CommandEnv {
            editor: self.view == MainView::Editor,
            library: self.view == MainView::Library,
            selection: u32::from(offen),
            editable: stage == Stage::Editable,
            mask_counts: CommandEnv::count_masks(&self.state.masks),
            card: !self.library.cards().is_empty(),
            export: self.export.is_some()
                && match self.view {
                    MainView::Editor => stage == Stage::Editable,
                    // Spec N8 „Einstieg“: Auswahl, sonst aktives Bild,
                    // ohne beides deaktiviert.
                    MainView::Library => {
                        self.library.is_open()
                            && (!self.library.selection().ids().is_empty()
                                || self.library.active().is_some())
                    }
                    MainView::Marketplace => false,
                },
            surface: self.surface(),
            loupe_target: self.view == MainView::Library
                && self.library.is_open()
                && self.loupe_target().is_some(),
            loupe_can_zoom: self.loupe_can_zoom(),
            loupe_1to1: self.view == MainView::Editor && offen && self.loupe_1to1_target().is_ok(),
            // Erst die Anzahl (billig), dann die Reihenfolge der Liste.
            pair: self.view == MainView::Library
                && self.library.is_open()
                && self.library.selection().len() == 2
                && self.compare_pair_ids().is_some(),
            has_presets: self.has_presets(),
            catalog: self.catalog.is_some() && self.library.is_open(),
            loaded_preset: self.view == MainView::Editor && self.loaded_preset_id().is_some(),
            sharpness_check: self.sharpness_check_allowed(),
            batch_apply: self.batch_apply_enabled(),
            batch_undo: self.batch_undo_enabled(),
            move_lumen_folder: self.move_allowed(),
            loupe_edit: self.loupe_can_edit(),
        }
    }

    /// Preset-Dialog erreichbar (N7 Task 12): Editor mit offenem Bild und
    /// Katalog (die Presets liegen im Katalog).
    fn has_presets(&self) -> bool {
        let stage = self.stage();
        let preview = self.session.as_ref().is_some_and(|s| s.preview_installed);
        self.view == MainView::Editor
            && self.catalog.is_some()
            && (matches!(stage, Stage::Preview | Stage::Editable | Stage::He)
                || (stage == Stage::Failed && preview))
    }

    /// Ebene ueber der Hauptansicht (N7): Lupe vor Dialogen, weil die Lupe
    /// selbst keinen Dialog oeffnet.
    pub fn surface(&self) -> Overlay {
        if let Some(v) = &self.loupe {
            Overlay::Loupe {
                zoomed: v.state.zoom.is_some(),
            }
        } else if self.compare.is_some() {
            Overlay::Compare
        } else if self.modal_open() {
            Overlay::Dialog
        } else {
            Overlay::None
        }
    }

    /// Loest einen Befehl ueber den Bus aus; `None`, wenn er gesperrt ist.
    pub fn dispatch(&mut self, id: &str) -> Option<&'static str> {
        let env = self.command_env();
        let c = self.commands.dispatch(id, &env)?;
        self.last_command = Some(c);
        self.dispatch_log.push(c);
        match c {
            cmd::FILE_OPEN => self.start_dialog(),
            cmd::FILE_EXPORT => self.open_export_dialog(),
            cmd::FILE_QUIT => self.begin_quit(),
            // N11 Task 7: unter der Lupe oeffnet „Editor“ das Lupenbild (wie
            // der Knopf), „Bibliothek“/„Marketplace“ schliessen Lupe bzw.
            // Vergleich zuerst; die Arbeit laeuft in `logic()`.
            // Zeigt eine Lupe der Bibliothek gerade das Bild der Sitzung,
            // geht es zurueck in diese Sitzung (Verlauf, `Full`-Rueckgabe)
            // statt es neu zu oeffnen.
            cmd::VIEW_EDITOR if self.loupe.is_some() && !self.loupe_on_session_image() => {
                self.loupe_reqs.push(crate::loupe::LoupeReq::Action(
                    crate::loupe::ui::LoupeAction::Edit,
                ));
            }
            cmd::VIEW_LIBRARY | cmd::VIEW_MARKETPLACE
                if self.loupe.is_some() || self.compare.is_some() =>
            {
                let v = if c == cmd::VIEW_LIBRARY {
                    MainView::Library
                } else {
                    MainView::Marketplace
                };
                self.loupe_reqs.push(crate::loupe::LoupeReq::LeaveFor(v));
            }
            cmd::VIEW_LIBRARY => self.set_view(MainView::Library),
            cmd::VIEW_EDITOR => self.set_view(MainView::Editor),
            cmd::VIEW_MARKETPLACE => self.set_view(MainView::Marketplace),
            // N9 Task 13: Netz erst im naechsten `logic()` (`tick_marketplace`).
            cmd::ACCOUNT_LOGIN => self.marketplace.request_login(),
            cmd::ACCOUNT_LOGOUT => self.marketplace.request_logout(),
            cmd::EDIT_UNDO => self.undo(),
            cmd::EDIT_REDO => self.redo(),
            cmd::EDIT_RESET_ALL => self.reset_all(),
            cmd::NAV_PREV => self.navigate(NavDir::Prev, self.nav_held),
            cmd::NAV_NEXT => self.navigate(NavDir::Next, self.nav_held),
            cmd::VIEW_COMPARE => self.set_compare(!self.view_ui.compare),
            cmd::VIEW_WB_PICKER => self.view_ui.wb_picker = !self.view_ui.wb_picker,
            // Esc-Reihenfolge (Popup schliesst egui selbst): Dialog,
            // Pipette, Crop-Modus; der Vergleich bleibt.
            cmd::LIBRARY_TOGGLE_SELECT => {
                if let Some(id) = self.library_target() {
                    self.library.selection_mut().toggle(id.0);
                    self.selection_changed();
                }
            }
            cmd::LIBRARY_SELECT_ALL => {
                let order = self.library.order();
                self.library.selection_mut().select_all(&order);
                let n = self.library.selection().len();
                self.library.announce(selection_announce(n));
                self.selection_changed();
            }
            cmd::LIBRARY_LOUPE_OPEN
            | cmd::LOUPE_PREV
            | cmd::LOUPE_NEXT
            | cmd::LOUPE_CLOSE
            | cmd::LOUPE_ZOOM_TOGGLE
            | cmd::LIBRARY_AUTO_ADVANCE
            | cmd::COMPARE_CLOSE
            | cmd::LOUPE_SHARPNESS_CYCLE
            | cmd::LOUPE_SHARPNESS_SET_OFF
            | cmd::LOUPE_SHARPNESS_SET_EDGES
            | cmd::LOUPE_SHARPNESS_SET_HEATMAP => {
                self.loupe_reqs.push(crate::loupe::LoupeReq::Command(c));
            }
            // Vergleich (N7 Task 7): Ausloeser merken (Fokus-Rueckgabe),
            // ohne Paar sagt `open_compare` nur an.
            cmd::LIBRARY_COMPARE_OPEN => {
                let t = self
                    .compare_trigger
                    .take()
                    .unwrap_or(crate::loupe::compare::CompareTrigger::Command);
                self.loupe_reqs.push(crate::loupe::LoupeReq::CompareOpen(t));
            }
            // In der Lupe wirkt E auf das gezeigte Bild (wie der Knopf).
            cmd::LIBRARY_OPEN_EDITOR if self.loupe.is_some() => self.loupe_reqs.push(
                crate::loupe::LoupeReq::Action(crate::loupe::ui::LoupeAction::Edit),
            ),
            cmd::LIBRARY_OPEN_EDITOR => {
                if let Some(id) = self.library_target() {
                    self.library.request_open(id);
                }
            }
            cmd::IMPORT_ADD_FOLDER => self.start_folder_dialog(),
            cmd::FILE_MOVE_LUMEN_FOLDER => self.start_move(),
            cmd::LIBRARY_SHARPNESS_CHECK => self.start_sharp_check(),
            cmd::IMPORT_CARD => {
                // Dieselbe Karte wie im Banner (zuletzt erkannte, nicht
                // ausgeblendete), sonst die zuletzt erkannte.
                let karte = self
                    .library
                    .banner_card()
                    .or_else(|| self.library.cards().last())
                    .cloned();
                if let Some(c) = karte {
                    self.open_card_dialog(c);
                }
            }
            cmd::LIBRARY_RESCAN => self.rescan_source(),
            cmd::LIBRARY_REBUILD_THUMBS => self.rebuild_thumbs(),
            cmd::LIBRARY_TOGGLE_XMP_WRITE => self.toggle_xmp_write(),
            cmd::LIBRARY_REMOVE_SELECTED => {
                let ids: Vec<ImageId> = self
                    .library
                    .selection()
                    .ids()
                    .into_iter()
                    .map(ImageId)
                    .collect();
                if !ids.is_empty() && !self.library.dialog_open() {
                    self.library
                        .set_dialog(Some(LibraryDialog::RemoveSelected(ids)));
                }
            }
            c if cmd::LIBRARY_RATE.contains(&c)
                || cmd::LIBRARY_LABEL.contains(&c)
                || matches!(
                    c,
                    cmd::LIBRARY_FLAG_PICK | cmd::LIBRARY_FLAG_REJECT | cmd::LIBRARY_FLAG_NONE
                ) =>
            {
                // In der Lupe: das gezeigte Bild, danach Auto-Weiter (wie
                // die Knoepfe der Lupe).
                match (self.loupe.is_some(), library_patch(c)) {
                    (true, Some(p)) => {
                        if let Some(a) = loupe_meta_action(&p) {
                            self.loupe_reqs.push(crate::loupe::LoupeReq::Action(a));
                        }
                    }
                    (false, Some(p)) => {
                        if let Some(id) = self.library_target() {
                            self.library_set_meta(vec![id], p);
                        }
                    }
                    (_, None) => {}
                }
            }
            // Esc-Stapel (Builder-Ruling 17); ein offenes Popup schliesst
            // egui vorher selbst (`EscStep::ClosePopup`).
            cmd::ESCAPE => self.escape(),
            cmd::GEOMETRY_CROP_TOGGLE => self.set_crop_mode(!self.view_ui.crop_mode),
            cmd::GEOMETRY_RESET => self.reset_geometry(),
            cmd::MASK_ADD_LINEAR => {
                self.add_mask(MaskKind::Linear);
            }
            cmd::MASK_ADD_RADIAL => {
                self.add_mask(MaskKind::Radial);
            }
            cmd::MASK_REMOVE_SELECTED => self.remove_selected_mask(),
            cmd::GEOMETRY_AUTO_STRAIGHTEN => self.request_auto(ReadbackPurpose::AutoStraighten {
                generation: self.generation,
                angle_at_request_bits: self.state.straighten_angle.to_bits(),
            }),
            cmd::HELP_SHORTCUTS => {
                self.onboarding = None;
                self.about_open = false;
                self.help_open = true;
            }
            cmd::HELP_ONBOARDING => {
                self.help_open = false;
                self.about_open = false;
                self.onboarding = Some(crate::ui::onboarding::OnboardingState::new(
                    self.await_folder,
                ));
            }
            cmd::HELP_CHECK_UPDATE => self.check_update_now(),
            banner_cmd::UPDATE_DOWNLOAD => self.open_download_page(),
            cmd::HELP_ABOUT => {
                self.onboarding = None;
                self.help_open = false;
                self.about_open = true;
            }
            cmd::EDIT_AUTO_TONE => self.request_auto(ReadbackPurpose::AutoTone {
                generation: self.generation,
                adjustments_key: adjustments_key(&self.state.adjustments),
            }),
            cmd::EDIT_AUTO_WB => self.request_auto(ReadbackPurpose::AutoWb {
                generation: self.generation,
                adjustments_key: adjustments_key(&self.state.adjustments),
            }),
            cmd::EDIT_UPGRADE_PROCESS_VERSION => self.set_process_version(ProcessVersion::V2),
            panel_cmd::RESET_HSL => self.reset_hsl(),
            cmd::VIEW_BYPASS_ON => self.set_bypass(true),
            cmd::VIEW_BYPASS_OFF => self.set_bypass(false),
            cmd::VIEW_ZOOM_IN => self.change_view(|v| v.key_zoom(true)),
            cmd::VIEW_ZOOM_OUT => self.change_view(|v| v.key_zoom(false)),
            cmd::VIEW_RESET => self.change_view(|_| View::default()),
            // N7 Task 15: Arbeit in `logic()` (`tick_loupe`).
            cmd::VIEW_LOUPE_1TO1 => self.loupe_reqs.push(crate::loupe::LoupeReq::FromEditor),
            cmd::VIEW_PAN_LEFT => self.change_view(|v| v.pan_by([-PAN_STEP_PX, 0.0])),
            cmd::VIEW_PAN_RIGHT => self.change_view(|v| v.pan_by([PAN_STEP_PX, 0.0])),
            cmd::VIEW_PAN_UP => self.change_view(|v| v.pan_by([0.0, -PAN_STEP_PX])),
            cmd::VIEW_PAN_DOWN => self.change_view(|v| v.pan_by([0.0, PAN_STEP_PX])),
            banner_cmd::SIDECAR_APPLY_ANYWAY => self.sidecar_apply_anyway(),
            banner_cmd::SIDECAR_KEEP_ANYWAY => self.sidecar_keep_anyway(),
            banner_cmd::SIDECAR_DISCARD => self.sidecar_discard(),
            banner_cmd::SIDECAR_TAKE_FOREIGN => self.sidecar_take_foreign(),
            banner_cmd::CATALOG_ADD_FOLDER => self.add_open_folder_to_catalog(),
            cmd::PRESETS_OPEN => self.toggle_preset_dialog(),
            cmd::PRESETS_IMPORT_YAML => {
                let dialog = self.preset_dialog.as_ref().map(|d| d.serial);
                self.start_profile_import(dialog);
            }
            cmd::PRESETS_EXPORT_YAML => self.request_loaded_export(),
            cmd::PRESETS_BATCH_APPLY => self.open_batch_dialog(),
            cmd::PRESETS_BATCH_UNDO => self.start_batch_undo(),
            banner_cmd::SUGGESTION_APPLY => self.apply_suggestion(),
            _ => {}
        }
        Some(c)
    }

    // ----- Tasten -----

    /// Eine Esc-Stufe ausfuehren (Builder-Ruling 17). Jede Stufe wirkt
    /// einmal; die Stufe rechnet die App aus ihrem Zustand (Esc kommt auch
    /// ohne Taste, etwa aus Tests oder Plugins).
    fn escape(&mut self) {
        match escape_step(&self.esc_input()) {
            EscStep::ClosePanel => {
                let preset = self
                    .preset_dialog
                    .as_mut()
                    .is_some_and(PresetDialog::close_panel);
                // Die Rueckfrage der Bibliothek zaehlt nur in der Bibliothek
                // (sonst frisst sie das Esc im Marketplace, Review Runde 2).
                if !preset {
                    match self.view {
                        MainView::Library => {
                            if let Some(id) = self.library.confirm_delete() {
                                self.on_tile_action(TileAction::CancelRemove(id));
                            }
                        }
                        MainView::Marketplace => {
                            // Erst „Melden“, dann Rueckfrage, dann Detail.
                            if let Some(a) = self.marketplace.esc_action() {
                                self.marketplace.push_action(a);
                            }
                        }
                        MainView::Editor => {}
                    }
                }
            }
            EscStep::LeaveZoom => self.loupe_reqs.push(crate::loupe::LoupeReq::Action(
                crate::loupe::ui::LoupeAction::ZoomOut,
            )),
            EscStep::CloseOverlay | EscStep::CloseModal => self.close_top_layer(),
            EscStep::EndPicker => self.view_ui.wb_picker = false,
            EscStep::LeaveCrop => self.set_crop_mode(false),
            EscStep::ClearSelection => {
                self.library.selection_mut().clear();
                self.library.announce(strings::SELECTION_CLEARED.to_owned());
                self.selection_changed();
            }
            EscStep::ClosePopup | EscStep::Nothing => {}
        }
    }

    /// Oberste Ebene schliessen: Dialoge (Export-Rueckfrage, -Liste,
    /// -Dialog, Bibliotheks-Dialoge, Beenden, Hilfe/Info) vor Lupe und
    /// Vergleich.
    fn close_top_layer(&mut self) {
        if let Some(v) = &self.move_view {
            // Esc: Rueckfrage/Fehler/Warten schliessen, Kopieren abbrechen.
            let a = if matches!(v, crate::storage::MoveView::Running { .. }) {
                crate::ui::storage_move::MoveAction::Cancel
            } else {
                crate::ui::storage_move::MoveAction::Close
            };
            self.on_move_action(a);
        } else if self.old_data.as_ref().is_some_and(|o| !o.deleting) {
            self.on_old_data_action(crate::ui::storage_move::OldDataAction::Close);
        } else if self.old_data.is_some() {
            // Loeschen laeuft: Esc wartet.
        } else if self.sharp.confirm.is_some() {
            self.sharp.action = Some(crate::ui::sharp_dialog::SharpConfirmAction::Cancel);
        } else if self.batch.dialog.is_some() {
            self.close_batch_dialog();
        } else if self.preset_dialog.is_some() {
            self.close_preset_dialog();
        } else if self.export_quit_ask {
            self.keep_export_running();
        } else if self.export_result.is_some() {
            self.export_result = None;
        } else if self.export_request.is_some() {
            self.on_export_dialog_action(ExportDialogAction::Cancel);
        } else if self.library.card_dialog().is_some() {
            // Kamera-Import wie „Abbrechen“ (laufender Scan wird abgebrochen).
            self.on_card_action(CardAction::Cancel);
        } else if self.library.dialog().is_some() {
            self.close_library_dialog();
        } else if self.quit.dialog().is_some() {
            self.quit.cancel();
        } else if self.new_catalog_ask.is_some() {
            // Esc = „Abbrechen“: zurueck zur Seite „nicht erreichbar“.
            self.answer_new_catalog(false);
        } else if self.onboarding.is_some() {
            // Esc = Ueberspringen (auf der Ordnerseite: Standardort).
            self.finish_onboarding();
        } else if self.help_open || self.about_open {
            self.help_open = false;
            self.about_open = false;
        } else if self.loupe.is_some() {
            self.loupe_reqs
                .push(crate::loupe::LoupeReq::Command(cmd::LOUPE_CLOSE));
        } else if self.compare.is_some() {
            self.loupe_reqs
                .push(crate::loupe::LoupeReq::Command(cmd::COMPARE_CLOSE));
        }
    }

    /// Eingang des Esc-Stapels aus dem App-Zustand (ohne Popup: das kennt
    /// nur egui, `input::preprocess_keys` setzt es). Jeder offene Dialog
    /// steht als `overlay = Dialog` darin; `EscStep::CloseModal` erreicht die
    /// App darum nie (`CloseOverlay` greift vorher), `escape()` behandelt
    /// beide gleich ueber `close_top_layer`.
    pub fn esc_input(&self) -> EscInput {
        let overlay = self.key_surface();
        let library = self.view == MainView::Library;
        let editor = self.view == MainView::Editor;
        EscInput {
            popup_open: false,
            panel_open: (library
                && overlay == Overlay::None
                && self.library.confirm_delete().is_some())
                // Marketplace: Esc schliesst Melden, Rueckfrage bzw. das
                // Detail (Review Task 12, Task 13).
                || (self.view == MainView::Marketplace
                    && overlay == Overlay::None
                    && self.marketplace.esc_action().is_some())
                || self
                    .preset_dialog
                    .as_ref()
                    .is_some_and(PresetDialog::panel_open),
            overlay,
            modal_open: self.dialog_open(),
            picker_active: editor && self.view_ui.wb_picker,
            crop_mode: editor && self.view_ui.crop_mode,
            selection_nonempty: library && !self.library.selection().is_empty(),
        }
    }

    /// Ein Dialog ausser Lupe und Vergleich ist offen (Sperrregel 2 fuer
    /// Tasten; Lupe und Vergleich haben eigene Tasten).
    pub fn dialog_open(&self) -> bool {
        self.onboarding.is_some()
            || self.new_catalog_ask.is_some()
            || self.move_view.is_some()
            || self.old_data.is_some()
            || self.help_open
            || self.about_open
            || self.quit.dialog().is_some()
            || matches!(self.library.phase(), CatalogPhase::Corrupt { .. })
            || self.library.dialog_open()
            || self.export_request.is_some()
            || self.export_quit_ask
            || self.export_result.is_some()
            || self.preset_dialog.is_some()
            || self.batch.dialog.is_some()
            || self.sharp.confirm.is_some()
            || (self.folder_pick.checking
                && self.folder_purpose == Some(crate::storage::FolderPurpose::Move))
    }

    /// Ebene fuer Tasten und Esc: ein Dialog liegt immer oben (auch ueber
    /// der Lupe), sonst `surface()`.
    pub fn key_surface(&self) -> Overlay {
        if self.dialog_open() {
            Overlay::Dialog
        } else {
            self.surface()
        }
    }

    /// Ein modaler Dialog ist offen (Sperrregel 2, Esc-Stufe 2), auch der
    /// Dialog „Katalog beschädigt“.
    pub fn modal_open(&self) -> bool {
        self.loupe.is_some() || self.compare.is_some() || self.dialog_open()
    }

    // ----- Hauptansicht und Katalog (N6) -----

    /// Aktuelle Hauptansicht.
    /// Marketplace-Bereich (N9, Tests).
    pub fn marketplace(&self) -> &MarketplaceState<egui::TextureHandle> {
        &self.marketplace
    }

    pub fn view(&self) -> MainView {
        self.view
    }

    /// Bibliothek (Zustand gegenueber dem Katalog).
    pub fn library(&self) -> &LibraryState<egui::TextureHandle> {
        &self.library
    }

    /// Neue Bibliotheks-Abfrage (Tests, Filterwechsel ab Task 15).
    pub fn library_requery(&mut self) {
        if let Some(port) = self.catalog.as_deref() {
            self.library.set_now(self.clock.now());
            self.library.requery(port, &self.settings);
        }
    }

    /// Scroll-Position des Rasters setzen (Tests).
    pub fn library_scroll_to(&mut self, offset: f32) {
        self.library.request_scroll(offset);
    }

    /// Fortlaufendes Scrollen des Rasters (Bench-Scrollphase): wie Mausrad
    /// oder Rollbalken ohne Sprung-Vorabanforderung.
    pub fn library_scroll_continuous(&mut self, offset: f32) {
        self.library.request_scroll_continuous(offset);
    }

    /// Ziel der Bibliotheks-Tasten: die fokussierte (aktive) Kachel, nie
    /// die Auswahl (Spec „Tastenbelegung“).
    fn library_target(&self) -> Option<ImageId> {
        self.library.active()
    }

    /// Meta optimistisch setzen (Tasten, Kachel-Steuerelemente).
    fn library_set_meta(&mut self, ids: Vec<ImageId>, patch: ImageMetaPatch) {
        if let Some(port) = self.catalog.as_deref() {
            self.library.set_meta(port, ids, patch);
        }
    }

    /// Auswahl geaendert: entprelltes `selection_changed`-Ereignis.
    fn selection_changed(&mut self) {
        let ids: Vec<ImageId> = self
            .library
            .selection()
            .ids()
            .into_iter()
            .map(ImageId)
            .collect();
        let now = self.clock.now();
        self.events.selection_changed(ids.len(), ids, now);
    }

    /// Aktion aus Kachel/Zeile (nach dem Zeichnen).
    fn on_tile_action(&mut self, a: TileAction) {
        match a {
            TileAction::Click { id, ctrl, shift } => {
                if shift {
                    let order = self.library.order();
                    self.library.selection_mut().range(&order, id.0);
                    let n = self.library.selection().len();
                    self.library.announce(navigation::range_text(None, n));
                    self.selection_changed();
                } else {
                    if ctrl {
                        self.library.selection_mut().toggle(id.0);
                        self.selection_changed();
                    }
                    self.library.selection_mut().set_anchor(id.0);
                }
                self.library.set_active(id);
                self.library.request_focus(id);
            }
            TileAction::Open(id) => {
                self.library.set_active(id);
                self.dispatch(cmd::LIBRARY_OPEN_EDITOR);
            }
            TileAction::Loupe(id) => self
                .loupe_reqs
                .push(crate::loupe::LoupeReq::Tile(id, false)),
            TileAction::LoupeDouble(id) => {
                self.loupe_reqs.push(crate::loupe::LoupeReq::Tile(id, true));
            }
            TileAction::ToggleSelect(id) => {
                self.library.selection_mut().toggle(id.0);
                self.selection_changed();
            }
            TileAction::Meta(id, p) => self.library_set_meta(vec![id], p),
            TileAction::Remove(id) => {
                self.library.set_active(id);
                self.library.set_confirm_delete(Some(id));
                self.library
                    .request_widget_focus(ids::image_delete_confirm(id));
            }
            TileAction::ConfirmRemove(id) => {
                let ziel = remove::focus_target_after_remove(self.library.ids(), id);
                self.library.set_confirm_delete(None);
                if let Some(n) = remove::focus_after_remove(self.library.ids(), id) {
                    self.library.set_active(n);
                }
                self.remove_images(vec![id]);
                self.library.request_widget_focus(ziel);
            }
            TileAction::Command(id, c) => {
                self.library.set_active(id);
                self.dispatch(c);
            }
            TileAction::CancelRemove(id) => {
                self.library.set_confirm_delete(None);
                self.library.request_widget_focus(ids::image_delete(id));
            }
        }
    }

    // ----- Leisten, Entfernen, Import (N6 Task 15) -----

    /// Bilder aus dem Katalog entfernen (O2 = a): Antwort `MetaDone` +
    /// `ImagesRemoved`; Ansage sofort.
    fn remove_images(&mut self, ids: Vec<ImageId>) {
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        let req = self.library.next_req_for(ReqKind::Remove);
        port.remove_images(ids, req);
        self.library.announce(remove::removed_text(n));
    }

    /// Esc bzw. Abbrechen im offenen Bibliotheks-Dialog.
    fn close_library_dialog(&mut self) {
        let d = self.library.dialog().cloned();
        self.library.set_dialog(None);
        if let Some(LibraryDialog::RemoveFolder(id)) = d {
            self.library.request_widget_focus(ids::folder_menu(id));
        }
    }

    /// Filter, Sortierung oder Quelle geaendert: neue Abfrage (neue
    /// Generation), Sticky leer.
    fn library_refilter(&mut self) {
        self.library.clear_sticky();
        self.library_requery();
    }

    fn set_library_source(&mut self, src: LibrarySource) {
        if self.settings.library.source != src {
            self.update_settings(|s| s.library.source = src);
        }
        self.library_refilter();
    }

    /// „Vorschaubilder neu erzeugen“: die Auswahl, ohne Auswahl die
    /// aktuelle Quelle (ohne Filter).
    fn rebuild_thumbs(&mut self) {
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        let auswahl: Vec<ImageId> = self
            .library
            .selection()
            .ids()
            .into_iter()
            .map(ImageId)
            .collect();
        let scope = if auswahl.is_empty() {
            let mut q = crate::library::state::query_from(&self.settings);
            q.filter = lumen_core::library::filter::LibraryFilter::default();
            lumen_catalog::ThumbScope::Query(q)
        } else {
            lumen_catalog::ThumbScope::Images(auswahl)
        };
        port.rebuild_thumbs(scope);
    }

    /// F5 / `builtin.library.rescan`: Ordner-Quelle neu einlesen, sonst
    /// alle eingehaengten Wurzeln.
    fn rescan_source(&mut self) {
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        let ordner = match self.settings.library.source {
            LibrarySource::Folder(id) => vec![lumen_catalog::FolderId(id)],
            _ => self.library.online_roots(),
        };
        for f in ordner {
            port.rescan_folder(f);
        }
    }

    /// Ordner aufnehmen; liegt er auf einer Karte und `link_card` fehlt,
    /// erst der Hinweis (A23).
    fn import_folder_path(&mut self, root: PathBuf, link_card: bool) {
        if !link_card && self.library.card_root_for(&root).is_some() {
            if !self.library.dialog_open() {
                self.library.set_dialog(Some(LibraryDialog::CardHint(root)));
            }
            return;
        }
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        let job = port.import_folder(root.clone());
        self.library.note_import_started(job, root);
    }

    /// Ordnerwahl fuer „Ordner hinzufügen …“ auf einem eigenen Thread.
    fn start_folder_dialog(&mut self) {
        if self.catalog.is_none() || self.dialog_open {
            return;
        }
        let start = self.settings.import.photo_root.clone();
        let gestartet = match self.file_dialog.clone() {
            Some(d) => self.spawn_open_ui("lumen-dialog", move || {
                let r =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.pick_folder(start)));
                OpenUiResult::FolderDialog(r.unwrap_or(Err(DialogMissing)))
            }),
            None => false,
        };
        if gestartet {
            self.dialog_open = true;
        } else {
            self.dialog_missing();
        }
    }

    fn on_filter_action(&mut self, a: FilterAction) {
        match a {
            FilterAction::Filter(f) => {
                self.update_settings(|s| s.library.filter = f);
                self.library_refilter();
            }
            FilterAction::View(v) => self.update_settings(|s| s.library.view = v),
            FilterAction::TileSize(t) => {
                self.update_settings(|s| s.library.tile_size = clamp_tile(t));
            }
        }
    }

    fn on_source_action(&mut self, a: SourceAction) {
        match a {
            SourceAction::Select(src) => self.set_library_source(src),
            SourceAction::Toggle(id) => {
                if !self.library.expanded.remove(&id) {
                    self.library.expanded.insert(id);
                }
            }
            SourceAction::Menu(id) => {
                self.library.folder_menu = (self.library.folder_menu != Some(id)).then_some(id);
            }
            SourceAction::Rescan(id) => {
                self.library.folder_menu = None;
                if let Some(port) = self.catalog.as_deref() {
                    port.rescan_folder(id);
                }
            }
            SourceAction::Reveal(id) => {
                self.library.folder_menu = None;
                let pfad = self
                    .library
                    .folders()
                    .iter()
                    .find(|f| f.id == id)
                    .map(|f| f.abs_path.clone());
                if let (Some(r), Some(p)) = (self.reveal.as_deref(), pfad) {
                    r.reveal(&p);
                }
            }
            SourceAction::Remove(id) => {
                self.library.folder_menu = None;
                self.library
                    .set_dialog(Some(LibraryDialog::RemoveFolder(id)));
            }
            SourceAction::AddFolder => {
                self.dispatch(cmd::IMPORT_ADD_FOLDER);
            }
            SourceAction::CardImport => {
                self.dispatch(cmd::IMPORT_CARD);
            }
            SourceAction::Card(i) => {
                if let Some(c) = self.library.cards().get(i).cloned() {
                    self.open_card_dialog(c);
                }
            }
        }
    }

    // ----- Kamera-Import (N6 Task 17) -----

    /// Dialog „Von Karte importieren“ oeffnen und den Scan starten (Ziel =
    /// `import.photo_root` bzw. Standard).
    fn open_card_dialog(&mut self, card: lumen_catalog::CardInfo) {
        if self.library.dialog_open() || self.dialog_open {
            return;
        }
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        let target = self
            .settings
            .import
            .photo_root_or_default()
            .unwrap_or_default();
        // Gespeichertes Ziel auf einer Karte (A47): zeigen, nie importieren.
        // App-Pruefung und Urteil des Katalogs (Review r2 CATALOGA-4).
        let auf_karte = !target.as_os_str().is_empty()
            && (self.library.card_root_for_target(&target).is_some()
                || port.target_on_card(&target));
        let job = port.card_scan(card.id.clone(), target.clone());
        let mut d = CardDialog::new(card, target.clone(), job);
        if auf_karte {
            d.reject_target(target);
        }
        self.library.set_card_dialog(Some(d));
    }

    /// Aktion aus Banner oder Dialog.
    fn on_card_action(&mut self, a: CardAction) {
        match a {
            CardAction::Open(c) => self.open_card_dialog(c),
            CardAction::Dismiss(c) => {
                if let Some(port) = self.catalog.as_deref() {
                    port.dismiss_card(c.id.clone());
                }
                self.library.dismiss_card_banner(c.id);
            }
            CardAction::Toggle(day) => {
                if let Some(d) = self.library.card_dialog_mut() {
                    d.toggle(day);
                }
            }
            CardAction::ToggleAll => {
                if let Some(d) = self.library.card_dialog_mut() {
                    d.toggle_all();
                }
            }
            CardAction::ChangeTarget => self.start_card_target_dialog(),
            CardAction::Start => {
                let Some(d) = self.library.card_dialog().cloned() else {
                    return;
                };
                // Zweite Sperre direkt vor dem Start: Ziel kanonisch nicht auf
                // einer Karte (A47).
                let Some(port) = self.catalog.as_deref() else {
                    return;
                };
                if !d.can_start()
                    || self.library.card_root_for_target(&d.target).is_some()
                    || port.target_on_card(&d.target)
                {
                    return;
                }
                let job = port.card_import(lumen_catalog::CardImportPlan {
                    card: d.card.id.clone(),
                    target_root: d.target.clone(),
                    dates: d.chosen_days(),
                });
                self.library
                    .note_card_import(job, d.selection().0, d.target.clone());
                self.library.set_card_dialog(None);
            }
            CardAction::Cancel => {
                let job = self.library.card_dialog().and_then(|d| d.scan_job);
                if let (Some(j), Some(port)) = (job, self.catalog.as_deref()) {
                    port.cancel(j);
                }
                self.library.set_card_dialog(None);
            }
        }
    }

    /// Zielwahl „Ändern …“ auf einem eigenen Thread.
    fn start_card_target_dialog(&mut self) {
        if self.dialog_open {
            return;
        }
        let start = self
            .library
            .card_dialog()
            .map(|d| d.target.clone())
            .filter(|p| !p.as_os_str().is_empty());
        let gestartet = match self.file_dialog.clone() {
            Some(d) => self.spawn_open_ui("lumen-dialog", move || {
                let r =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.pick_folder(start)));
                OpenUiResult::CardTarget(r.unwrap_or(Err(DialogMissing)))
            }),
            None => false,
        };
        if gestartet {
            self.dialog_open = true;
        } else {
            self.dialog_missing();
        }
    }

    /// Neues Ziel: speichern (`import.photo_root`), Ordner anlegen lassen und
    /// den freien Platz neu erfragen.
    fn set_card_target(&mut self, p: PathBuf) {
        if self.library.card_dialog().is_none() {
            return;
        }
        // Ziel auf einer Karte (auch ueber Symlink): nichts speichern, nichts
        // anlegen, nichts erfragen (A47, Anti-Ziel „nichts auf der Karte
        // schreiben“).
        let katalog_sagt_karte = self
            .catalog
            .as_deref()
            .is_some_and(|port| port.target_on_card(&p));
        if self.library.card_root_for_target(&p).is_some() || katalog_sagt_karte {
            if let Some(d) = self.library.card_dialog_mut() {
                d.reject_target(p);
            }
            self.library
                .announce(strings::CARD_TARGET_ON_CARD.to_owned());
            return;
        }
        self.update_settings(|s| s.import.photo_root = Some(p.clone()));
        let req = self.library.next_req();
        let root_req = self.library.next_req_for(ReqKind::PhotoRoot);
        if let Some(d) = self.library.card_dialog_mut() {
            d.set_target(p.clone(), req);
        }
        self.library.note_photo_root_req(root_req, p.clone());
        if let Some(port) = self.catalog.as_deref() {
            port.free_space(p.clone(), req);
            port.set_photo_root(p, root_req);
        }
    }

    fn on_state_action(&mut self, a: StateAction) {
        match a {
            StateAction::AddFolder => {
                self.dispatch(cmd::IMPORT_ADD_FOLDER);
            }
            StateAction::CardImport => {
                self.dispatch(cmd::IMPORT_CARD);
            }
            StateAction::ResetFilter => {
                let f = filter_bar::reset(&self.settings.library.filter);
                self.on_filter_action(FilterAction::Filter(f));
            }
            StateAction::Retry => self.library_refilter(),
            StateAction::Shortcuts => {
                self.dispatch(cmd::HELP_SHORTCUTS);
            }
            StateAction::ToggleSources => {
                self.library.sources_open = !self.library.sources_open;
            }
        }
    }

    fn on_batch_action(&mut self, a: BatchAction) {
        match a {
            BatchAction::Meta(p) => {
                let ids: Vec<ImageId> = self
                    .library
                    .selection()
                    .ids()
                    .into_iter()
                    .map(ImageId)
                    .collect();
                self.library_set_meta(ids, p);
            }
            BatchAction::Clear => {
                self.library.selection_mut().clear();
                self.library.announce(strings::SELECTION_CLEARED.to_owned());
                self.selection_changed();
            }
            BatchAction::Export => {
                self.dispatch(cmd::FILE_EXPORT);
            }
            BatchAction::Compare => self.compare_from_button(),
            BatchAction::Command(c) => {
                self.dispatch(c);
            }
            // N7 Task 14: oeffnet in `logic()` (Liste anfragen).
            BatchAction::ApplyPreset => self.batch.open_wanted = true,
        }
    }

    /// Pfeile/Pos1/Ende in Raster und Liste (vor egui, nur bei Fokus auf
    /// einer Kachel/Zeile): Ziel per `next_grid_index`, ausserhalb des
    /// Sichtbereichs erst scrollen, dann fokussieren; Umschalt = Bereich.
    fn library_navigate(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput, kc: &KeyContext) {
        if self.view != MainView::Library
            || !kc.tile_focused
            || kc.overlay != Overlay::None
            || kc.modal_open
            || kc.popup_open
            || kc.text_input
        {
            return;
        }
        let liste = self.settings.library.view == LibraryView::List;
        let mut tasten = Vec::new();
        raw.events.retain(|e| match e {
            egui::Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } if !modifiers.alt && !modifiers.ctrl && !modifiers.command => {
                match navigation::grid_key(*key) {
                    Some(k) => {
                        if *pressed {
                            tasten.push((k, modifiers.shift));
                        }
                        false
                    }
                    None => true,
                }
            }
            _ => true,
        });
        let _ = ctx;
        for (k, umschalt) in tasten {
            if liste && !navigation::list_key(k) {
                continue;
            }
            let n = self.library.ids().len();
            let cols = if liste {
                1
            } else {
                self.library.layout().map_or(1, |l| l.cols)
            };
            let Some(aktiv) = self.library.active() else {
                continue;
            };
            let i = self.library.index_of(aktiv).unwrap_or(0);
            let Some(ziel) = next_grid_index(i, k, n, cols) else {
                continue;
            };
            let Some(id) = self.library.ids().get(ziel).copied() else {
                continue;
            };
            if umschalt {
                let order = self.library.order();
                self.library.selection_mut().range(&order, id.0);
                self.selection_changed();
            } else {
                self.library.selection_mut().set_anchor(id.0);
            }
            if let Some(s) = self.library.scroll_to_show(ziel) {
                self.library.request_scroll(s);
            }
            self.library.set_active(id);
            self.library.request_focus(id);
            let position = (ziel != i && navigation::announce_position(k, cols, liste))
                .then(|| navigation::position_text(ziel, n));
            if umschalt {
                // Bereichsauswahl wird immer angesagt, die Position davor
                // nur bei grossen Spruengen (Ruling Task 14 im Ledger).
                let auswahl = self.library.selection().len();
                self.library
                    .announce(navigation::range_text(position, auswahl));
            } else if let Some(p) = position {
                self.library.announce(p);
            }
        }
    }

    /// Laeuft die App mit Katalog?
    pub fn has_catalog(&self) -> bool {
        self.catalog.is_some()
    }

    /// CPU-Budget, das der Katalog zuletzt bekam.
    pub fn cpu_budget(&self) -> CpuBudget {
        self.cpu
    }

    /// Bypass los, Verlaufsschritt abschliessen, Autosave sofort (wie
    /// Fokusverlust): beim Verlassen des Editors und vor der Lupe aus dem
    /// Editor (N7 Task 15). Die Sitzung und ihr Verlauf bleiben.
    fn flush_editor_edits(&mut self, now: Millis) {
        self.set_bypass(false);
        self.state.flush();
        self.note_edit(now);
        self.autosave.on_focus_lost(now);
        for o in self.autosave.due(now) {
            self.send_write(o);
        }
    }

    /// Hauptansicht wechseln. Ohne Katalog gibt es keine Bibliothek, ohne
    /// offenes Bild keinen Editor. Beim Verlassen des Editors flusht der
    /// Autosave sofort (wie Fokusverlust); die Editor-Sitzung bleibt.
    pub fn set_view(&mut self, v: MainView) {
        if v == self.view
            || (v == MainView::Library && self.catalog.is_none())
            || (v == MainView::Editor && self.session.is_none())
            || (v == MainView::Marketplace && self.net.is_none())
        {
            return;
        }
        // Marketplace verlassen: alle Netzauftraege abbrechen (N9).
        // Ausnahme: ein Veroeffentlichen aus dem Preset-Dialog laeuft weiter.
        let abbrechen = !self.publishing();
        if self.view == MainView::Marketplace
            && let Some(n) = self.net.as_deref_mut()
        {
            self.marketplace.close(n, abbrechen);
        }
        if v == MainView::Marketplace {
            // Nutzeraktion: laden erst im naechsten `logic()`.
            self.marketplace.open();
        }
        if self.view == MainView::Editor {
            let now = self.clock.now();
            self.flush_editor_edits(now);
            // Verlassen: Editor-Vorschaubild des bearbeiteten Bildes.
            self.request_editor_thumb();
            // Aufgeschobene Fokusanfrage gilt nur fuer diesen Besuch, sonst
            // sprang der Fokus beim naechsten Betreten auf den Viewport
            // (Review R2 app-loupe, Finding 6).
            self.focus_viewport = false;
        }
        self.view = v;
        // In den Editor: eine offene Lupe schliesst (ohne Fokus-Rueckgabe),
        // die GPU-Mittel des Editors kommen zurueck (N7 Task 4) — in
        // `logic()`, `set_view` kommt auch aus `ui()`.
        if v == MainView::Editor {
            self.loupe_reqs.push(crate::loupe::LoupeReq::EnterEditor);
        }
        // Zurueck in die Bibliothek: das zuletzt gezeigte Bild wird die
        // aktive Kachel, fokussiert und sichtbar gescrollt.
        if v == MainView::Library
            && let Some(id) = self.session.as_ref().and_then(|s| s.image_id)
            && let Some(i) = self.library.index_of(id)
        {
            if let Some(sc) = self.library.scroll_to_show(i) {
                self.library.request_scroll(sc);
            }
            self.library.set_active(id);
            self.library.request_focus(id);
        }
    }

    /// Bild-Ereignis zum offenen Bild.
    fn opened_image(&self, path: PathBuf) -> OpenedImage {
        OpenedImage {
            id: self.session.as_ref().and_then(|s| s.image_id),
            path,
        }
    }

    /// Marketplace (N9 Task 12): Netz-Ereignisse abholen, Aktionen ausfuehren,
    /// Vorschaubilder hochladen (nur `logic()`). Ohne offenen Bereich kommt
    /// nichts mehr an (`cancel_all` beim Schliessen).
    fn tick_marketplace(&mut self, ctx: &egui::Context) {
        let Some(net) = self.net.as_deref_mut() else {
            return;
        };
        let events = net.poll();
        // N9 Task 14: Antworten des Veroeffentlichens zuerst (der
        // `LoginState` davor geht an das Konto).
        let mut rest = Vec::with_capacity(events.len());
        for e in events {
            // N10 Task 5: Update-Antworten gehoeren nicht dem Marketplace.
            let e = match e {
                NetEvent::Releases { request_id, result } => {
                    self.on_releases(request_id, result);
                    continue;
                }
                e => e,
            };
            if matches!(e, NetEvent::LoginState { .. }) {
                rest.push(e);
                continue;
            }
            if !rest.is_empty() {
                self.route_mkt_events(std::mem::take(&mut rest));
            }
            if let Some(e) = self.publish_net_event(e) {
                rest.push(e);
            }
        }
        self.route_mkt_events(rest);
        self.run_publish_actions();
        let Some(net) = self.net.as_deref_mut() else {
            return;
        };
        let catalog = self.catalog.as_deref();
        self.marketplace.tick(net, catalog);
        let n = self
            .marketplace
            .previews
            .upload_frame(|(id, size), w, h, rgba| {
                let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba);
                let name = format!("lumen-mkt-{id}-{size:?}");
                ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
            });
        // `lumen-net` weckt nicht: solange Antworten ausstehen, nachsehen.
        if n > 0 {
            ctx.request_repaint();
        } else if (self.marketplace.is_open() && self.marketplace.busy()) || self.publishing() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    /// Update-Hinweis (N10 Task 5): automatischer Abruf, wenn faellig, und
    /// Wecker fuer die Faelligkeit (`lumen-net` weckt nicht).
    fn tick_update(&mut self, ctx: &egui::Context) {
        if self.net.is_none() {
            return;
        }
        let now = self.clock.now();
        let utc = self.clock.utc_s();
        if self.update.pending().is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        if self.update.due(&self.settings.update, now, utc) {
            self.send_update_check(crate::update_check::Trigger::Auto);
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if let Some(ms) = self.update.next_due_in(&self.settings.update, now, utc) {
            // Hoechstens eine Stunde schlafen (Uhrspruenge).
            ctx.request_repaint_after(Duration::from_millis(ms.clamp(1, 3_600_000)));
        }
    }

    /// Sendet den Abruf; `last_check_at` zaehlt schon beim Senden (auch bei
    /// Fehlern kein Wiederholen vor 24 h, auch bei manuellem Abruf).
    fn send_update_check(&mut self, trigger: crate::update_check::Trigger) {
        let Some(net) = self.net.as_deref_mut() else {
            return;
        };
        let id = net.send(NetRequest::Releases);
        self.update.begin(id, trigger);
        let utc = self.clock.utc_s();
        self.update_settings(|s| s.update.last_check_at = Some(utc));
    }

    /// „Hilfe → Nach Updates suchen …“: sofort, auch ohne Opt-in.
    fn check_update_now(&mut self) {
        self.send_update_check(crate::update_check::Trigger::Manual);
    }

    /// Antwort auf `NetRequest::Releases`.
    fn on_releases(
        &mut self,
        request_id: u64,
        result: Result<lumen_net::Releases, lumen_net::NetError>,
    ) {
        use crate::update_check::UpdateOutcome;
        let Some(trigger) = self.update.take(request_id) else {
            return;
        };
        let own = lumen_net::client_version!();
        let outcome = self
            .update
            .on_result(trigger, &result, &own, &self.settings.update);
        match outcome {
            UpdateOutcome::Silent => {}
            UpdateOutcome::Available(v) => {
                let mut b = Banner::new(
                    BannerKind::Update,
                    format!(
                        "{}{v}{}",
                        strings::UPDATE_AVAILABLE_PREFIX,
                        strings::UPDATE_AVAILABLE_SUFFIX
                    ),
                    true,
                );
                b.actions.push(BannerAction {
                    label: strings::UPDATE_DOWNLOAD,
                    command: banner_cmd::UPDATE_DOWNLOAD,
                    test_id: ids::UPDATE_BANNER_DOWNLOAD,
                });
                self.update_shown = Some(v);
                self.set_banner(b);
            }
            UpdateOutcome::UpToDate => {
                self.update_shown = None;
                self.set_banner(Banner::new(
                    BannerKind::Update,
                    strings::UPDATE_UP_TO_DATE,
                    true,
                ));
            }
            UpdateOutcome::Failed(why) => {
                self.update_shown = None;
                self.set_banner(Banner::new(
                    BannerKind::Update,
                    format!("{}{why}", strings::UPDATE_FAILED_PREFIX),
                    true,
                ));
            }
        }
    }

    /// Quellcode-Link in „Über Lumen“: Tag-URL ueber den Browser-Port; ohne
    /// Opener oder bei Fehler derselbe Hinweis wie beim Download-Knopf.
    fn open_source_page(&mut self) {
        let url = about::source_url();
        let ok = self
            .browser
            .as_deref()
            .is_some_and(|b| b.open(&url).is_ok());
        if !ok {
            self.set_banner(Banner::new(
                BannerKind::Update,
                strings::UPDATE_BROWSER_FAILED,
                true,
            ));
        }
    }

    /// „Zur Download-Seite“: `<Server>/download` im System-Browser.
    fn open_download_page(&mut self) {
        let env = std::env::var(crate::settings::NET_SERVER_ENV).ok();
        let server = self.settings.net.effective_server(env.as_deref());
        let url = format!("{}/download", server.trim_end_matches('/'));
        let ok = self
            .browser
            .as_deref()
            .is_some_and(|b| b.open(&url).is_ok());
        if !ok {
            self.set_banner(Banner::new(
                BannerKind::Update,
                strings::UPDATE_BROWSER_FAILED,
                true,
            ));
            self.update_shown = None;
        }
    }

    /// Netz-Ereignisse an den Marketplace (Konto, Liste, Abgleich).
    fn route_mkt_events(&mut self, events: Vec<NetEvent>) {
        let Some(net) = self.net.as_deref_mut() else {
            return;
        };
        let catalog = self.catalog.as_deref();
        let library = &mut self.library;
        let mut next_req = || library.next_req();
        for e in events {
            self.marketplace
                .on_net_event(e, catalog, &mut next_req, net);
        }
    }

    /// Katalog-Ereignisse abholen und verarbeiten, Vorschaubilder laden und
    /// hochladen, CPU-Budget nach Interaktion umschalten (nur `logic()`).
    fn poll_catalog(&mut self, ctx: &egui::Context, now: Millis) {
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        self.library.set_now(now);
        let mut events = std::mem::take(&mut self.deferred_catalog);
        events.extend(port.poll());
        for e in events {
            // Editor-Ereignisse (Startzustand, liegengebliebene Dateien)
            // gehoeren der App, nicht der Bibliothek.
            let e = match e {
                // N7 Task 14: Batch-Apply und Rueckgaengig.
                e @ (CatalogEvent::BatchApplied { .. }
                | CatalogEvent::BatchFailed { .. }
                | CatalogEvent::BatchUndoStatus { .. }
                | CatalogEvent::BatchUndone { .. }
                | CatalogEvent::BatchUndoFailed { .. }) => {
                    self.on_batch_event(e, now);
                    continue;
                }
                // N7 Task 12: Preset-Dialog und Smart-Suggestion.
                e @ (CatalogEvent::PresetsListed { .. }
                | CatalogEvent::PresetCreated { .. }
                | CatalogEvent::PresetChanged { .. }
                | CatalogEvent::PresetDeleted { .. }
                | CatalogEvent::PresetFailed { .. }) => {
                    self.on_preset_event(e);
                    continue;
                }
                // N11 Task 10: Kandidaten fuer „Schärfe prüfen“.
                CatalogEvent::SharpnessCandidates { req, items, valid } => {
                    self.on_sharp_candidates(req, items, valid);
                    continue;
                }
                // N9: Marketplace-Preset angelegt (oder schon vorhanden).
                CatalogEvent::MarketplacePresetAdded { req, result } => {
                    self.marketplace.on_added(req, result);
                    continue;
                }
                CatalogEvent::Edit {
                    req,
                    id,
                    state,
                    revision,
                    sidecar,
                } => {
                    self.on_catalog_edit(req, id, state, revision, sidecar);
                    continue;
                }
                // Revision der eigenen Speicherung (N7 Task 10).
                CatalogEvent::EditStored {
                    req, id, revision, ..
                } => {
                    self.on_upsert_answer(id, req, UpsertReply::Stored(revision));
                    continue;
                }
                CatalogEvent::EditConflict {
                    req,
                    id,
                    current_revision,
                } => {
                    self.on_upsert_answer(id, req, UpsertReply::Conflict(current_revision));
                    continue;
                }
                CatalogEvent::EditFailed { req, id, .. } => {
                    self.on_upsert_answer(id, req, UpsertReply::Failed);
                    continue;
                }
                // Edit-Stand fuer die Lupe (N7, Lesethread).
                CatalogEvent::EditRead { req, row, .. } => {
                    self.on_loupe_edit_read(req, row);
                    continue;
                }
                CatalogEvent::Rows { generation, rows } if generation == EXPORT_ROWS_GENERATION => {
                    self.on_export_rows(rows);
                    continue;
                }
                // Fehler des Export-Zeilenabrufs: die gefragten Bilder gelten
                // als nicht lieferbar (der Export meldet sie), die Bibliothek
                // bleibt unberuehrt.
                CatalogEvent::QueryFailed { generation, .. }
                    if generation == EXPORT_ROWS_GENERATION =>
                {
                    self.on_export_rows_failed();
                    continue;
                }
                CatalogEvent::PendingWrites { sidecar } => {
                    self.on_pending_writes(sidecar);
                    continue;
                }
                CatalogEvent::SidecarObsolete {
                    id,
                    photo,
                    sha256,
                    on_card,
                } => {
                    self.on_sidecar_obsolete(id, photo, sha256, on_card);
                    continue;
                }
                CatalogEvent::ThumbWanted {
                    id,
                    kind,
                    path,
                    no_mmap,
                    src_sig,
                    edit,
                } => {
                    self.thumbs.on_wanted(job_from_wanted(
                        id,
                        kind,
                        path,
                        no_mmap,
                        src_sig,
                        edit.as_deref(),
                    ));
                    continue;
                }
                e => e,
            };
            // N7 Task 14: Statusabfrage, ruhende Sitzung, Dialog-Ziele.
            self.peek_batch_event(&e, now);
            if matches!(e, CatalogEvent::Opened(_)) {
                self.release_data_dir();
                self.check_old_data();
            }
            let Some(port) = self.catalog.as_deref() else {
                return;
            };
            let im_betrieb_kaputt = matches!(e, CatalogEvent::Corrupt);
            for a in self.library.handle(e, port, &self.settings) {
                self.events.emit(a);
            }
            if im_betrieb_kaputt {
                let backup = self.data_dir.as_ref().and_then(|d| {
                    lumen_catalog::db::latest_backup(&lumen_catalog::CatalogPaths {
                        data_dir: d.clone(),
                        cache_dir: d.clone(),
                    })
                });
                self.library.set_corrupt_backup(backup);
            }
        }
        if self.library.take_switch_last_import() {
            // Kamera-Import fertig: „Letzter Import“ zeigen.
            self.set_library_source(LibrarySource::LastImport);
        }
        if let Some(p) = self.library.take_rejected_photo_root()
            && self.settings.import.photo_root.as_deref() == Some(p.as_path())
        {
            // Katalog: Fotowurzel liegt auf einer Karte (A47). Nicht
            // gespeichert lassen, sonst endet jeder Import im Fehler
            // (Review r2 APPLIBRARY-5); danach gilt der Standard.
            self.update_settings(|s| s.import.photo_root = None);
        }
        if self.library.take_source_reset() {
            // Gespeicherter Ordner fehlt: „Alle Fotos“, Einstellung ueberschrieben.
            self.set_library_source(LibrarySource::All);
        }
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        if self.library.is_open() {
            self.library
                .start_thumb_io(port.thumbs_path(), Arc::clone(&self.waker));
        }
        if self.view == MainView::Library {
            self.library.tick_view(port, &self.settings);
        }
        self.library.tick(port, |id, w, h, px| {
            ctx.load_texture(
                format!("lumen-thumb-{}", id.0),
                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], px),
                egui::TextureOptions::LINEAR,
            )
        });
        if self.library.wants_frame() {
            ctx.request_repaint();
        }
        let aktiv = self.events.interacting()
            || self
                .events
                .last_interaction()
                .is_some_and(|t| now.saturating_sub(t) < CPU_INTERACTION_MS);
        if aktiv != self.cpu.interacting() {
            self.cpu.set_interacting(aktiv);
            port.set_cpu(self.cpu);
        }
        if aktiv && let Some(t) = self.events.last_interaction() {
            let rest = t.saturating_add(CPU_INTERACTION_MS).saturating_sub(now);
            ctx.request_repaint_after(Duration::from_millis(rest.max(1)));
        }
    }

    /// Oeffnen und Blaettern aus der Bibliothek (nur `logic()`): Wunsch aus
    /// `builtin.library.open_editor`, auf ihre Zeile wartendes Oeffnen,
    /// gehaltenes Blaettern und Blaettern nach nachgeladenen Zeilen.
    fn tick_catalog_open(&mut self, now: Millis) {
        if self.catalog.is_none() {
            return;
        }
        if self.library.is_open()
            && let Some(id) = self.restart_open.take()
        {
            self.open_catalog_image(id);
        }
        if let Some(id) = self.library.take_open_request() {
            self.open_catalog_image(id);
        }
        if let Some(id) = self.library_open_wait
            && self.library.rows.peek(id).is_some()
        {
            self.open_catalog_image(id);
        }
        if let Some((dir, held, warten)) = self.catalog_nav.retry
            && self.library.rows.peek(warten).is_some()
            && let Some(id) = self.session.as_ref().and_then(|s| s.image_id)
        {
            self.catalog_nav.retry = None;
            self.navigate_catalog(id, dir, held);
        }
        if let Some((id, t)) = self.catalog_nav.held
            && now >= t
        {
            self.catalog_nav.held = None;
            if let Some(row) = self.library.rows.peek(id).cloned() {
                self.open_catalog_row(row, OpenOrigin::Nav);
            }
        }
    }

    /// `load_edit` beantwortet: Startzustand des offenen Katalog-Bildes.
    fn on_catalog_edit(
        &mut self,
        req: u64,
        id: ImageId,
        state: Option<Box<ImageEditState>>,
        revision: i64,
        sidecar: Option<StoredSidecar>,
    ) {
        // Neuladen (veraltete Begleitdatei geloescht, Task 11; ruhende
        // Sitzung nach Batch, Konflikt, Task 14).
        if let Some(s) = self.session.as_mut()
            && s.image_id == Some(id)
            && s.catalog_reload == Some(req)
        {
            s.catalog_reload = None;
            let conflict = std::mem::take(&mut s.reload_conflict);
            self.on_catalog_reload(crate::session::ReloadAnswer {
                state,
                revision,
                sidecar,
                conflict,
            });
            return;
        }
        // Eigener, vom Katalog noch nicht bestaetigter Stand dieses Bildes
        // (wartend, unterwegs, liegengeblieben) gilt vor der Antwort: sie
        // kann ihn ueberholt haben (Review N2). Das gilt nur, solange die
        // Antwort auf seiner Kette liegt (Revision = seine Basis): hat ein
        // anderer Schreiber (Batch, „Datei gewinnt“) das Bild seitdem
        // geaendert, gewinnt der Katalog, der eigene Stand endet als
        // Konflikt (N7 Task 11).
        let eigen = self
            .unconfirmed_on_chain(id, revision)
            .cloned()
            .map(Box::new);
        // Antwort fuer einen wartenden Export (N8)? Gleiche Regel wie der
        // Editor (Task 10 R2).
        for p in &mut self.export_pending {
            for e in &mut p.entries {
                if let PendingEntry::Edit { req: r, path } = e
                    && *r == req
                {
                    let path = std::mem::take(path);
                    *e = PendingEntry::Ready(Box::new(ExportItem {
                        path,
                        catalog: eigen.or(state).map(|st| (st, sidecar)),
                        live: None,
                        state: None,
                    }));
                    return;
                }
            }
        }
        if let Some(s) = self.session.as_mut()
            && s.image_id == Some(id)
            && matches!(s.catalog_edit, CatalogEdit::Waiting(r) if r == req)
        {
            let verloren = eigen.is_none();
            let state = eigen.or(state);
            s.catalog_edit = CatalogEdit::Loaded { state, sidecar };
            s.edit_revision = revision;
            if verloren {
                self.drop_unconfirmed(id, revision);
            }
        }
    }

    /// Juengster unbestaetigter eigener Stand von `id`, wenn er auf der
    /// Katalog-Revision `revision` aufbaut (sonst `None`).
    fn unconfirmed_on_chain(&self, id: ImageId, revision: i64) -> Option<&ImageEditState> {
        let base = if let Some(l) = self.upserts.get(&id) {
            l.expected
        } else {
            self.upsert_retry.get(&id)?.base
        };
        if base.unwrap_or(0) == revision {
            self.newest_unconfirmed(id)
        } else {
            None
        }
    }

    /// Der Katalog hat `id` ausserhalb der eigenen Kette geaendert: wartende
    /// und liegengebliebene eigene Staende verwerfen (nie stempeln, nie
    /// senden; gezaehlt als Konflikt). Ein unterwegs befindliches
    /// `upsert_edit` beantwortet der Writer selbst mit `EditConflict`.
    fn drop_unconfirmed(&mut self, id: ImageId, revision: i64) {
        let mut weg = Vec::new();
        if let Some(l) = self.upserts.get_mut(&id)
            && let Some(w) = l.waiting.take()
        {
            weg.push(w);
        }
        if let Some(p) = self.upsert_retry.remove(&id) {
            weg.push(p);
            self.clear_write_notice_if_settled();
        }
        if weg.is_empty() {
            return;
        }
        for p in weg {
            self.stamp_never(p.ticket);
            self.keep_lost_own(id, p.at_ms, &p.state);
        }
        self.on_edit_conflict(id, revision);
    }

    /// Geparkte Revision von `id` verwerfen, sobald nichts mehr an ihr
    /// haengt: nicht offen, keine Spur, kein liegengebliebener Stand, kein
    /// offener Autosave (N7 Task 11, R1).
    fn unpark_if_idle(&mut self, id: ImageId) {
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.image_id == Some(id))
            || self.upserts.contains_key(&id)
            || self.upsert_retry.contains_key(&id)
        {
            return;
        }
        let arbeit = self.catalog_photos.iter().any(|(photo, cp)| {
            cp.id == id
                && self
                    .autosave
                    .get(photo)
                    .is_some_and(|e| e.has_pending_work())
        });
        if !arbeit {
            self.parked_revisions.remove(&id);
        }
    }

    /// Antwort auf das `upsert_edit` der Spur `id`. Fremde `req` (keine
    /// Spur, andere Anfrage) bleiben ohne Wirkung. Danach geht der
    /// wartende Stand raus; nach einem Writer-Fehler bleibt der juengste
    /// Stand fuer den naechsten Ausloeser liegen (`upsert_retry`).
    fn on_upsert_answer(&mut self, id: ImageId, req: u64, answer: UpsertReply) {
        if self.upserts.get(&id).is_none_or(|l| l.req != req) {
            return;
        }
        self.on_upsert_answer_inner(id, answer);
        // Lupe und Vergleich zeigen unbestaetigte eigene Staende (Review R2
        // app-loupe, Finding 4): nach der Antwort folgen sie.
        self.loupe_sync_own(id);
    }

    fn on_upsert_answer_inner(&mut self, id: ImageId, answer: UpsertReply) {
        let Some(lane) = self.upserts.remove(&id) else {
            return;
        };
        let expected = match answer {
            UpsertReply::Stored(revision) => {
                self.on_edit_stored(id, revision);
                self.stamp_stored(lane.ticket, revision);
                self.clear_edit_failed(id);
                Some(revision)
            }
            UpsertReply::Conflict(current) => {
                // Nichts geht verloren: der abgelehnte Stand bleibt abrufbar.
                self.keep_lost_own(id, lane.at_ms, &lane.state);
                self.on_edit_conflict(id, current);
                // Die Datei des abgelehnten Stands liegt (bald) neben dem
                // Foto: mit der Katalog-Revision melden. Der Writer stempelt
                // nur bei gleichem Stand, sonst legt er einen Neuversuch an
                // bzw. (keine Zeile mehr) merkt die Datei zum Loeschen vor
                // und meldet `SidecarObsolete` (Abschluss-Review R2 app-data
                // 1). Ohne Meldung bliebe sie liegen und sahe nach einem
                // Neustart wie eine neuere fremde Aenderung aus.
                self.stamp_stored(lane.ticket, current);
                // Offenes Bild (N7 Task 14, Spec „Editor-Sitzung und
                // Revision“): Katalog-Stand neu laden, der eigene Stand wird
                // Undo-Schritt davor, mit Banner; danach gilt die neue
                // Revision und die Sitzung speichert normal weiter. Ein
                // wartender Stand geht nicht mit der alten Revision raus (er
                // liegt im Verlauf).
                if self.session.as_ref().and_then(|s| s.image_id) == Some(id) {
                    if let Some(w) = lane.waiting {
                        self.stamp_stored(w.ticket, current);
                        self.keep_lost_own(id, w.at_ms, &w.state);
                    }
                    self.request_reload(true);
                    self.unpark_if_idle(id);
                    return;
                }
                self.expected_revision(id)
            }
            UpsertReply::Failed => {
                self.edit_counters.failures += 1;
                self.show_edit_failed(id);
                // Ein Writer-Fehler aendert die Revision nicht: Basis des
                // liegengebliebenen Standes = erwartete Revision des Versuchs.
                let juengster = match lane.waiting {
                    Some(w) => {
                        self.stamp_never(lane.ticket);
                        PendingUpsert {
                            base: lane.expected,
                            ..w
                        }
                    }
                    None => PendingUpsert {
                        state: lane.state,
                        at_ms: lane.at_ms,
                        ticket: lane.ticket,
                        base: lane.expected,
                    },
                };
                self.upsert_retry.insert(id, juengster);
                return;
            }
        };
        if let Some(w) = lane.waiting {
            self.send_upsert(id, w, expected);
        } else {
            self.unpark_if_idle(id);
        }
    }

    /// `upsert_edit` fuer `id` einreihen: ohne Spur sofort, sonst als
    /// wartender Stand (ersetzt einen aelteren; dessen Datei wird nie
    /// gestempelt, die neuere ueberschreibt sie). Ein liegengebliebener
    /// Stand (`upsert_retry`) ist damit ueberholt.
    fn queue_upsert(&mut self, id: ImageId, p: PendingUpsert) {
        if let Some(alt) = self.upsert_retry.remove(&id) {
            self.stamp_never(alt.ticket);
        }
        if let Some(lane) = self.upserts.get_mut(&id) {
            if let Some(alt) = lane.waiting.replace(p) {
                self.stamp_never(alt.ticket);
            }
            return;
        }
        let expected = self.expected_revision(id);
        self.send_upsert(id, p, expected);
    }

    fn send_upsert(&mut self, id: ImageId, p: PendingUpsert, expected: Option<i64>) {
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        let req = self.library.next_req();
        // `at_ms` = Entstehung des Standes (wie `savedAt` seiner Datei), nicht
        // die Sendezeit: sonst gewaenne ein verspaeteter Stand gegen eine
        // zwischendurch fremd geschriebene `.lumen` (Review N3).
        port.upsert_edit(id, &p.state, p.at_ms, expected, req);
        self.upserts.insert(
            id,
            UpsertLane {
                req,
                expected,
                ticket: p.ticket,
                state: p.state,
                at_ms: p.at_ms,
                waiting: None,
            },
        );
    }

    /// Liegengebliebene Staende (Writer-Fehler) erneut senden (Ausloeser:
    /// Fokus zurueck).
    fn retry_upserts(&mut self) {
        let ids: Vec<ImageId> = self.upsert_retry.keys().copied().collect();
        for id in ids {
            if self.upserts.contains_key(&id) {
                continue;
            }
            if let Some(p) = self.upsert_retry.remove(&id) {
                let expected = self.expected_revision(id);
                self.send_upsert(id, p, expected);
            }
        }
    }

    /// Juengster eigener Stand von `id`, den der Katalog noch nicht sicher
    /// hat (wartend, unterwegs, liegengeblieben): beim erneuten Oeffnen
    /// gilt er vor der Antwort von `load_edit` (Review N2).
    fn newest_unconfirmed(&self, id: ImageId) -> Option<&ImageEditState> {
        if let Some(l) = self.upserts.get(&id) {
            return Some(l.waiting.as_ref().map_or(&*l.state, |w| &*w.state));
        }
        self.upsert_retry.get(&id).map(|p| &*p.state)
    }

    /// Katalog neu angelegt bzw. Sicherung wiederhergestellt: alte Anfragen
    /// beantwortet niemand mehr; Spuren, liegengebliebene Staende, geparkte
    /// Revisionen und Stempel verfallen.
    fn forget_catalog_writes(&mut self) {
        self.upserts.clear();
        self.sidecar_resync.clear();
        self.upsert_retry.clear();
        self.clear_write_notice_if_settled();
        self.parked_revisions.clear();
        self.catalog_tickets.clear();
        self.deferred_catalog.clear();
        // Sitzungsende gegenueber dem Katalog: ueberholte Staende verfallen.
        self.lost_own.clear();
    }

    /// Datei des Auftrags mit `revision` melden (`sidecar_written`), sobald
    /// sie geschrieben ist (ggf. sofort): nach `EditStored` mit dessen
    /// Revision, nach einem Konflikt bzw. Neuladen mit der des Katalogs (der
    /// Writer stempelt nur bei gleichem Stand, Ruling 10).
    fn stamp_stored(&mut self, ticket: u64, revision: i64) {
        let Some(t) = self.catalog_tickets.get_mut(&ticket) else {
            return;
        };
        match t.written {
            Some(disk) => {
                let t = self.catalog_tickets.remove(&ticket).expect("eben gelesen");
                if let Some(port) = self.catalog.as_deref() {
                    let version = EditVersion {
                        revision,
                        edit_hash: t.edit_hash,
                    };
                    port.sidecar_written(t.id, version, disk, t.saved_at);
                }
            }
            None => t.upsert = UpsertAnswer::Stored(revision),
        }
    }

    /// Konflikt oder ersetzt: die Datei dieses Auftrags nie stempeln (der
    /// Katalog haelt einen anderen Stand).
    fn stamp_never(&mut self, ticket: u64) {
        let Some(t) = self.catalog_tickets.get_mut(&ticket) else {
            return;
        };
        if t.written.is_some() {
            self.catalog_tickets.remove(&ticket);
        } else {
            t.upsert = UpsertAnswer::Never;
        }
    }

    /// `EditStored`: neue Revision des offenen bzw. geparkten Bildes.
    fn on_edit_stored(&mut self, id: ImageId, revision: i64) {
        if let Some(s) = self.session.as_mut()
            && s.image_id == Some(id)
        {
            s.edit_revision = revision;
        } else if let Some(r) = self.parked_revisions.get_mut(&id) {
            *r = revision;
        }
    }

    /// `EditConflict`: gezaehlt (Diagnose); das offene Bild laedt danach den
    /// Katalog-Stand neu (`on_upsert_answer`, N7 Task 14).
    fn on_edit_conflict(&mut self, id: ImageId, current_revision: i64) {
        self.edit_counters.conflicts += 1;
        eprintln!(
            "lumen: Bearbeitung von Bild {} nicht gespeichert, Katalog hat Revision {current_revision}",
            id.0
        );
    }

    /// Erwartete Revision fuer `upsert_edit` (0 = keine Zeile = `None`).
    fn expected_revision(&self, id: ImageId) -> Option<i64> {
        let r = match self.session.as_ref() {
            Some(s) if s.image_id == Some(id) => s.edit_revision,
            _ => self.parked_revisions.get(&id).copied().unwrap_or(0),
        };
        (r > 0).then_some(r)
    }

    /// Zaehler der Katalog-Edits (Tests, Diagnose).
    pub fn edit_counters(&self) -> crate::diag::EditCounters {
        self.edit_counters
    }

    /// Liegengebliebene Begleitdateien: je Eintrag ein Auftrag an
    /// `lumen-io` mit Foto-Pfad und Katalog-Stand. Bilder mit offener
    /// Autosave-Arbeit schreibt der Autosave selbst (meldet danach
    /// `sidecar_written`). Das offene Bild ebenso: aendert der Katalog es
    /// (Batch, Rueckgaengig, Konflikt), laedt der Editor den Stand neu und
    /// `apply_reload` schreibt ihn als reinen Datei-Auftrag mit dessen
    /// Revision (`sidecar_resync`, Abschluss-Review R2 app-data 4).
    fn on_pending_writes(&mut self, list: Vec<(ImageId, PathBuf, ImageEditState, EditVersion)>) {
        let own = self.catalog.as_deref().map(|p| p.own_writes());
        for (id, photo, edit_state, version) in list {
            let offen = self.session.as_ref().is_some_and(|s| s.path == photo);
            let arbeit = self
                .autosave
                .get(&photo)
                .is_some_and(|e| e.has_pending_work());
            if offen || arbeit {
                continue;
            }
            let ticket = self.autosave.next_ticket();
            self.pending_tickets.insert(ticket, (id, version));
            let known = self.known_fp.get(&photo).copied();
            self.io.send(IoJob::WritePending {
                ticket,
                photo,
                edit_state,
                known,
                own: own.clone(),
            });
        }
    }

    /// Ruling 10 / Rueckgaengig: die Begleitdatei `photo` gehoert zu keinem
    /// Katalog-Stand mehr; `lumen-io` loescht sie nur bei gleicher SHA-256
    /// (auf einer Karte nie neben dem Foto) und meldet danach
    /// `sidecar_delete_done`. Arbeitet der Autosave des Fotos noch (er
    /// schreibt mit der vorhandenen Datei als Erwartung), wartet das Loeschen
    /// in `obsolete_waiting`, bis er ruht.
    fn on_sidecar_obsolete(
        &mut self,
        id: ImageId,
        photo: PathBuf,
        sha256: [u8; 32],
        on_card: bool,
    ) {
        let arbeit = self
            .autosave
            .get(&photo)
            .is_some_and(|e| e.has_pending_work());
        if arbeit {
            self.obsolete_waiting.insert((photo, sha256), (id, on_card));
            return;
        }
        self.obsolete_waiting.remove(&(photo.clone(), sha256));
        self.io.send(IoJob::DeleteObsolete {
            id,
            photo,
            sha256,
            on_card,
        });
    }

    /// Wartende Loeschungen, deren Autosave jetzt ruht, an `lumen-io`.
    fn flush_obsolete(&mut self) {
        if self.obsolete_waiting.is_empty() {
            return;
        }
        let frei: Vec<(PathBuf, [u8; 32])> = self
            .obsolete_waiting
            .keys()
            .filter(|(p, _)| !self.autosave.get(p).is_some_and(|e| e.has_pending_work()))
            .cloned()
            .collect();
        for key in frei {
            if let Some((id, on_card)) = self.obsolete_waiting.remove(&key) {
                let (photo, sha256) = key;
                self.on_sidecar_obsolete(id, photo, sha256, on_card);
            }
        }
    }

    /// `lumen-io` hat eine veraltete Begleitdatei behandelt. Erledigt (auch
    /// „passt nicht mehr“) an den Katalog. Geloescht beim offenen Bild: der
    /// Editor laedt den Katalog-Stand neu (Rueckgaengig: „ohne Bearbeitung“),
    /// als neue Baseline ohne Autosave; hat der Nutzer inzwischen weiter
    /// bearbeitet, bleibt sein Stand (das naechste Speichern erwartet keine
    /// Datei mehr).
    fn on_obsolete_checked(
        &mut self,
        id: ImageId,
        photo: PathBuf,
        sha256: [u8; 32],
        outcome: crate::io_worker::ObsoleteOutcome,
    ) {
        if !outcome.retry
            && let Some(port) = self.catalog.as_deref()
        {
            port.sidecar_delete_done(id, sha256);
        }
        if !outcome.deleted {
            return;
        }
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if s.path != photo || s.image_id != Some(id) {
            return;
        }
        if s.stage != Stage::Editable {
            // Noch beim Laden (Fix-Runde 2): die schon geladene Katalog-Antwort
            // kann der rueckgaengig gemachte Stand sein -> neu anfragen, der
            // Editor startet mit dem Stand danach.
            if s.sidecar.is_some() {
                s.sidecar = Some(Loaded::Missing);
            }
            let req = self.library.next_req();
            if let Some(s) = self.session.as_mut() {
                s.catalog_edit = CatalogEdit::Waiting(req);
            }
            if let Some(port) = self.catalog.as_deref() {
                port.load_edit(id, req);
            }
            return;
        }
        s.sidecar = Some(Loaded::Missing);
        let Some(e) = self.autosave.entry(&photo) else {
            return;
        };
        e.forget_disk();
        if e.has_pending_work() {
            return;
        }
        let req = self.library.next_req();
        if let Some(s) = self.session.as_mut() {
            s.catalog_reload = Some(req);
        }
        if let Some(port) = self.catalog.as_deref() {
            port.load_edit(id, req);
        }
    }

    /// Eigener Stand, den ein Katalog-Konflikt ueberholt hat (Task 14 bietet
    /// ihn an; Tests).
    pub fn lost_own_state(&self, id: ImageId) -> Option<&ImageEditState> {
        self.lost_own.get(&id).map(|(_, s)| s)
    }

    /// Eigenen Stand als verloren merken (juengster je Bild). Nur fuer das
    /// offene Bild: nach dem Schliessen bietet ihn niemand mehr an (N7 Task
    /// 14, ein spaeter Konflikt legt keinen Eintrag mehr an).
    fn keep_lost_own(&mut self, id: ImageId, at_ms: i64, state: &ImageEditState) {
        if self.session.as_ref().and_then(|s| s.image_id) != Some(id) {
            return;
        }
        let neuer = self.lost_own.get(&id).is_none_or(|(t, _)| at_ms >= *t);
        if neuer {
            self.lost_own.insert(id, (at_ms, state.clone()));
        }
    }

    /// Knopf einer Katalog-Seite ausfuehren.
    fn on_page_action(&mut self, a: PageAction) {
        match a {
            PageAction::Quit => {
                self.dispatch(cmd::FILE_QUIT);
            }
            PageAction::Restore(b) => {
                if let Some(c) = &self.catalog {
                    c.restore_backup(b);
                    self.library.set_loading();
                }
                self.forget_catalog_writes();
            }
            PageAction::Recreate => {
                if let Some(c) = &self.catalog {
                    c.recreate();
                    self.library.set_loading();
                }
                self.forget_catalog_writes();
            }
            PageAction::Retry => self.reopen_catalog(),
            PageAction::ChooseOtherFolder => {
                self.start_lumen_folder_dialog(crate::storage::FolderPurpose::Recover);
            }
        }
    }

    /// „Erneut versuchen“ (N11): alten Port schliessen (Threads enden), in
    /// denselben Wurzeln ohne Anlegen neu oeffnen, Bibliothek laedt.
    fn reopen_catalog(&mut self) {
        let (Some(opener), Some(roots)) = (self.catalog_opener.as_deref(), self.roots.as_ref())
        else {
            return;
        };
        self.catalog = None;
        self.library.set_loading();
        let port = opener.open(roots, lumen_catalog::OpenMode::MustExist);
        // Eine laufende Ordnerwahl der Seite „nicht erreichbar“ verfaellt
        // (ihr spaetes Ergebnis darf die Wahl nicht sperren, Review Task 4).
        self.folder_purpose = None;
        self.folder_pick = crate::storage::FolderPick::default();
        self.new_catalog_ask = None;
        self.install_catalog(port);
    }

    /// Neuen Katalog-Port einsetzen: wie beim Start CPU-Budget und
    /// XMP-Einstellungen an den Katalog, alte Schreibauftraege vergessen.
    fn install_catalog(&mut self, port: Box<dyn CatalogPort>) {
        port.set_cpu(self.cpu);
        port.set_xmp_write(self.settings.import.xmp_write);
        port.set_xmp_label_lang(self.settings.import.xmp_label_lang);
        self.catalog = Some(port);
        self.forget_catalog_writes();
    }

    /// Lumen-Ordner festlegen (N11): `[storage] dir` nur, wenn eine Wurzel
    /// aus der Einstellung kommt (nicht der Plattform-Standard), dann den
    /// Katalog in `roots` oeffnen. Der Ausweichordner der Begleitdateien
    /// (`data_dir` fuer `lumen-io`, Export, Beenden) folgt wie beim Start erst
    /// aus `Opened` (`release_data_dir`, Pre-Flight F1).
    /// `false` = nicht uebernommen: der Ort braucht `[storage] dir`, die
    /// Einstellungen lassen sich aber nicht schreiben (Text in
    /// `folder_pick.error`, Final-Review storage-2).
    fn adopt_roots(
        &mut self,
        roots: lumen_sidecar::app_dirs::StorageRoots,
        mode: lumen_catalog::OpenMode,
    ) -> bool {
        if self.catalog_opener.is_none() {
            return false;
        }
        let dir = crate::storage::setting_dir(&roots);
        if self.settings.storage.dir != dir {
            if !self.settings_writer.has_path() {
                self.folder_pick.checking = false;
                self.folder_pick.ok = None;
                self.folder_pick.error = Some(strings::FOLDER_SETTINGS_UNWRITABLE.to_owned());
                self.new_catalog_ask = None;
                return false;
            }
            self.update_settings(|s| s.storage.dir = dir);
        }
        self.data_dir = None;
        self.catalog = None;
        self.library.set_loading();
        self.await_folder = false;
        self.folder_purpose = None;
        self.folder_pick = crate::storage::FolderPick::default();
        self.new_catalog_ask = None;
        let Some(opener) = self.catalog_opener.as_deref() else {
            return false;
        };
        let port = opener.open(&roots, mode);
        self.roots = Some(roots);
        self.install_catalog(port);
        true
    }

    /// Ordnerwahl „Lumen-Ordner“ (N11) auf einem eigenen Thread.
    fn start_lumen_folder_dialog(&mut self, purpose: crate::storage::FolderPurpose) {
        if self.dialog_open || self.folder_pick.checking {
            return;
        }
        let start = self
            .folder_pick
            .chosen
            .clone()
            .or_else(|| self.roots.as_ref().map(|r| r.data_dir.clone()))
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .filter(|p| p.is_dir());
        let gestartet = match self.file_dialog.clone() {
            Some(d) => self.spawn_open_ui("lumen-dialog", move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    d.pick_lumen_folder(start)
                }));
                OpenUiResult::LumenFolder {
                    purpose,
                    result: r.unwrap_or(Err(DialogMissing)),
                }
            }),
            None => false,
        };
        if gestartet {
            self.dialog_open = true;
        } else {
            self.dialog_missing();
        }
    }

    /// Gilt eine Ordnerwahl fuer `purpose` noch (Onboarding: Ordner steht
    /// noch nicht fest; Wiederherstellen: Seite „nicht erreichbar“ offen)?
    fn folder_purpose_live(&self, purpose: crate::storage::FolderPurpose) -> bool {
        use crate::storage::FolderPurpose as P;
        match purpose {
            P::Onboarding => self.await_folder,
            P::Recover => matches!(
                self.library.phase(),
                CatalogPhase::Failed(lumen_catalog::OpenError::Missing { .. })
            ),
            P::Move => {
                matches!(
                    self.move_view,
                    None | Some(crate::storage::MoveView::Checking)
                ) && self.move_run.is_none()
                    && self.move_allowed()
            }
        }
    }

    /// Ordner gewaehlt: pruefen lassen (`lumen-dir-check`). Ein Pfad, den
    /// `settings.toml` nicht speichern kann (kein UTF-8), wird sofort
    /// abgelehnt statt still verloren zu gehen.
    fn on_lumen_folder(
        &mut self,
        purpose: crate::storage::FolderPurpose,
        result: Result<Option<PathBuf>, DialogMissing>,
    ) {
        self.dialog_open = false;
        let p = match result {
            Ok(Some(p)) => cli::absolute(p),
            Ok(None) => return,
            Err(DialogMissing) => {
                self.dialog_missing();
                return;
            }
        };
        if !self.folder_purpose_live(purpose) {
            return;
        }
        self.folder_purpose = Some(purpose);
        self.folder_pick = crate::storage::FolderPick {
            chosen: Some(p.clone()),
            ..Default::default()
        };
        let neu = crate::storage::roots_for_dir(self.roots.as_ref(), &p);
        let verschieben = purpose == crate::storage::FolderPurpose::Move;
        if crate::storage::setting_dir(&neu).is_some_and(|d| d.to_str().is_none()) {
            if verschieben {
                self.folder_purpose = None;
                self.folder_pick = crate::storage::FolderPick::default();
                self.move_view = Some(crate::storage::MoveView::Error(
                    strings::FOLDER_NOT_UTF8.to_owned(),
                ));
            } else {
                self.folder_pick.error = Some(strings::FOLDER_NOT_UTF8.to_owned());
            }
            return;
        }
        if verschieben {
            self.folder_pick.checking = self.spawn_move_check(p);
            if self.folder_pick.checking {
                // Modaler Zustand „Ziel wird geprüft …“: waehrend der
                // Pruefung oeffnet nichts anderes (Final-Review cross-1).
                self.move_view = Some(crate::storage::MoveView::Checking);
            } else {
                self.folder_purpose = None;
            }
            return;
        }
        // Pre-Flight F5: ohne Katalog (Onboarding, Wiederherstellen) die
        // Kartenwurzeln selbst bestimmen (`guard_roots` wie im Katalog).
        let current: Option<PathBuf> = None;
        let allow = purpose != crate::storage::FolderPurpose::Move;
        let vols = Arc::clone(&self.volumes);
        let karten = self.dir_check_card_roots.clone();
        let ziel = p;
        self.folder_pick.checking = self.spawn_open_ui("lumen-dir-check", move || {
            use lumen_catalog::card;
            let vs = vols
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .scan();
            let ueber = karten
                .or_else(|| card::card_roots_override(std::env::var_os(card::CARD_ROOTS_ENV)));
            let wurzeln = card::guard_roots(ueber.as_deref(), &card::cards_from_volumes(&vs), &vs);
            let result = lumen_catalog::lumen_dir::check_target(
                &ziel,
                current.as_deref(),
                &vs,
                &wurzeln,
                allow,
            );
            OpenUiResult::DirCheck {
                purpose,
                target: ziel,
                result,
            }
        });
    }

    /// Ergebnis von `lumen-dir-check`; veraltete Ergebnisse (anderer Ordner,
    /// Zweck erledigt) verfallen.
    fn on_dir_check(
        &mut self,
        purpose: crate::storage::FolderPurpose,
        target: PathBuf,
        result: Result<lumen_catalog::lumen_dir::TargetOk, lumen_catalog::lumen_dir::TargetRefusal>,
    ) {
        use lumen_catalog::lumen_dir::TargetKind;
        if self.folder_purpose != Some(purpose)
            || self.folder_pick.chosen.as_ref() != Some(&target)
            || !self.folder_pick.checking
        {
            return;
        }
        // Ergebnis zur laufenden Wahl: die Pruefung ist vorbei, auch wenn der
        // Zweck inzwischen erledigt ist (sonst sperrte `checking` jede
        // weitere Ordnerwahl, Review Task 4).
        self.folder_pick.checking = false;
        if !self.folder_purpose_live(purpose) {
            self.folder_purpose = None;
            self.folder_pick = crate::storage::FolderPick::default();
            return;
        }
        let ok = match result {
            Ok(ok) => ok,
            Err(r) => {
                self.folder_pick.error = Some(crate::storage::refusal_text(&r));
                return;
            }
        };
        self.folder_pick.ok = Some(ok);
        if purpose == crate::storage::FolderPurpose::Recover {
            match ok.kind {
                TargetKind::ExistingCatalog => {
                    let roots = crate::storage::roots_for_dir(self.roots.as_ref(), &target);
                    self.adopt_roots(roots, lumen_catalog::OpenMode::MustExist);
                }
                TargetKind::New | TargetKind::Empty => {
                    self.new_catalog_ask = Some((target, ok));
                }
            }
        }
    }

    /// Antwort auf „Neuen, leeren Katalog anlegen?“: Ja = anlegen und
    /// Einstellung schreiben, Nein = zurueck zur Seite „nicht erreichbar“.
    fn answer_new_catalog(&mut self, yes: bool) {
        let Some((dir, _)) = self.new_catalog_ask.take() else {
            return;
        };
        if yes {
            let roots = crate::storage::roots_for_dir(self.roots.as_ref(), &dir);
            if !self.adopt_roots(roots, lumen_catalog::OpenMode::CreateIfMissing) {
                // Wahl bleibt sichtbar mit dem Fehlertext (Recover-Seite).
                self.folder_pick.chosen = Some(dir);
            }
        } else {
            self.folder_purpose = None;
            self.folder_pick = crate::storage::FolderPick::default();
        }
    }

    /// „Weiter“ auf der Ordnerseite: gewaehlten, geprueften Ordner bzw. den
    /// Vorschlag uebernehmen. `false` = noch nicht moeglich (Pruefung laeuft
    /// oder Ablehnung).
    fn use_onboarding_folder(&mut self) -> bool {
        use lumen_catalog::OpenMode;
        use lumen_catalog::lumen_dir::TargetKind;
        if !self.await_folder {
            return true;
        }
        let pick = &self.folder_pick;
        if pick.checking || pick.error.is_some() {
            return false;
        }
        match (pick.chosen.clone(), pick.ok) {
            (None, _) => self.use_default_folder(),
            (Some(p), Some(ok)) => {
                let mode = if ok.kind == TargetKind::ExistingCatalog {
                    OpenMode::MustExist
                } else {
                    OpenMode::CreateIfMissing
                };
                let roots = crate::storage::roots_for_dir(self.roots.as_ref(), &p);
                return self.adopt_roots(roots, mode);
            }
            (Some(_), None) => return false,
        }
        true
    }

    /// Ueberspringen/Esc auf der Ordnerseite: Standardort (Plattform).
    fn use_default_folder(&mut self) {
        if !self.await_folder {
            return;
        }
        if let Some(r) = self.roots.clone() {
            self.adopt_roots(r, lumen_catalog::OpenMode::CreateIfMissing);
        }
    }

    // ----- Lumen-Ordner verschieben (N11 Task 5) -----

    /// Verschieben moeglich: Katalog offen, Oeffner da (Rueckweg bei Fehler),
    /// keine Wurzel aus der Umgebung (Env gewinnt, das Ziel waere wirkungslos).
    fn move_allowed(&self) -> bool {
        self.catalog.is_some()
            && self.library.is_open()
            && self.catalog_opener.is_some()
            && self.roots.as_ref().is_some_and(|r| !r.any_env())
    }

    /// Laufende Arbeit, die das Verschieben verbietet (Spec „Verschieben“
    /// Schritt 3, gleiche Grundlage wie `begin_quit_at`): Katalog-Jobs,
    /// Export (laufend, wartend, Veroeffentlichen), Schaerfe-Pruefung (N11
    /// Task 10) und Schreibauftraege.
    /// Final-Review cross-1: dazu eine gestellte oder offene
    /// Schaerfe-Rueckfrage, ein offener Export-Dialog sowie Lupe und
    /// Vergleich (darunter gibt es keine Datei-Aktionen, T7).
    fn work_in_flight(&self) -> bool {
        self.library.jobs().next().is_some()
            || self.export.as_ref().is_some_and(|e| e.running())
            || self.sharp_running()
            || self.sharp.request.is_some()
            || self.sharp.confirm.is_some()
            || self.export_request.is_some()
            || self.loupe.is_some()
            || self.compare.is_some()
            || !self.export_pending.is_empty()
            || self.publish_sent()
            || !self.upserts.is_empty()
            || matches!(self.autosave.quit_progress(), QuitProgress::Waiting { .. })
    }

    /// `builtin.file.move_lumen_folder`: erst laufende Arbeit pruefen
    /// (Pre-Flight F6), dann den Ordnerdialog.
    fn start_move(&mut self) {
        if self.move_view.is_some() || self.move_run.is_some() || !self.move_allowed() {
            return;
        }
        // Ohne schreibbare Einstellungen waere der neue Ort nach dem
        // Neustart vergessen (Final-Review storage-2).
        if !self.settings_writer.has_path() {
            self.move_view = Some(crate::storage::MoveView::Error(
                strings::FOLDER_SETTINGS_UNWRITABLE.to_owned(),
            ));
            return;
        }
        if self.work_in_flight() {
            self.move_view = Some(crate::storage::MoveView::Busy);
            return;
        }
        self.start_lumen_folder_dialog(crate::storage::FolderPurpose::Move);
    }

    /// Ziel pruefen (`lumen-dir-check`): Ordnerpruefung gegen den aktuellen
    /// Lumen-Ordner mit den Kartenwurzeln des offenen Katalogs (Pre-Flight
    /// F5), Groesse (`plan_move`) und freier Platz (+10 %).
    fn spawn_move_check(&self, ziel: PathBuf) -> bool {
        use lumen_catalog::lumen_dir as ld;
        let (Some(roots), Some(port)) = (self.roots.as_ref(), self.catalog.as_deref()) else {
            return false;
        };
        let karten = port.card_guard_roots();
        let paths = lumen_catalog::CatalogPaths {
            data_dir: roots.data_dir.clone(),
            cache_dir: roots.cache_dir.clone(),
        };
        // Fotowurzeln des Katalogs (Final-Review storage-1) und der
        // Konfigordner (storage-4).
        let fotos: Vec<PathBuf> = self
            .library
            .folders()
            .iter()
            .filter(|f| f.is_root)
            .map(|f| f.abs_path.clone())
            .collect();
        let konfig = self.config_dir.clone();
        let vols = Arc::clone(&self.volumes);
        let frei = self.move_free_bytes;
        self.spawn_open_ui("lumen-dir-check", move || {
            let vs = vols
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .scan();
            let result =
                ld::check_move_target(&ziel, &paths, &vs, &karten, konfig.as_deref(), &fotos)
                    .map_err(|r| crate::storage::refusal_text(&r))
                    .and_then(|ok| {
                        let plan = ld::plan_move(&paths, &ziel)
                            .map_err(|e| crate::storage::move_error_text(&e.into()))?;
                        let free =
                            frei.unwrap_or_else(|| lumen_catalog::card_import::free_bytes(&ziel));
                        ld::check_space(ld::space_needed(plan.total_bytes), free)
                            .map_err(|e| crate::storage::move_error_text(&e))?;
                        Ok((ok, plan.total_bytes))
                    });
            OpenUiResult::MoveCheck {
                target: ziel,
                result,
            }
        })
    }

    /// Ergebnis der Zielpruefung: Rueckfrage oder Fehler; veraltete
    /// Ergebnisse verfallen.
    fn on_move_check(
        &mut self,
        target: PathBuf,
        result: Result<(lumen_catalog::lumen_dir::TargetOk, u64), String>,
    ) {
        if self.folder_purpose != Some(crate::storage::FolderPurpose::Move)
            || self.folder_pick.chosen.as_ref() != Some(&target)
            || !self.folder_pick.checking
        {
            return;
        }
        self.folder_purpose = None;
        self.folder_pick = crate::storage::FolderPick::default();
        // Nur fuer die laufende Pruefung (`Checking`; abgebrochen = weg).
        if self.move_view != Some(crate::storage::MoveView::Checking) {
            return;
        }
        self.move_view = None;
        if !self.move_allowed() {
            return;
        }
        // Waehrend der Pruefung kam Arbeit dazu (z. B. die Antwort einer
        // vorher gestellten Schaerfe-Anfrage): keine Rueckfrage darueber
        // (Final-Review cross-1).
        if self.work_in_flight() {
            self.move_view = Some(crate::storage::MoveView::Busy);
            return;
        }
        self.move_view = Some(match result {
            Ok((ok, bytes)) => crate::storage::MoveView::Confirm {
                target,
                bytes,
                removable: ok.removable,
            },
            Err(t) => crate::storage::MoveView::Error(t),
        });
    }

    /// Knopf im Dialog des Verschiebens.
    fn on_move_action(&mut self, a: crate::ui::storage_move::MoveAction) {
        use crate::storage::MoveView;
        use crate::ui::storage_move::MoveAction;
        match a {
            MoveAction::Close | MoveAction::Cancel
                if self.move_view == Some(MoveView::Checking) =>
            {
                // Pruefung verwerfen: ihr Ergebnis verfaellt (`on_move_check`).
                self.move_view = None;
                self.folder_purpose = None;
                self.folder_pick = crate::storage::FolderPick::default();
            }
            MoveAction::Close => {
                if !matches!(self.move_view, Some(MoveView::Running { .. })) {
                    self.move_view = None;
                }
            }
            MoveAction::Confirm => {
                if let Some(MoveView::Confirm { target, .. }) = self.move_view.take() {
                    self.begin_move_copy(target);
                }
            }
            MoveAction::Cancel => {
                if let Some(r) = &self.move_run {
                    r.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                    if let Some(MoveView::Running { cancelling, .. }) = &mut self.move_view {
                        *cancelling = true;
                    }
                }
            }
        }
    }

    /// Nach „Verschieben“: laufende Arbeit erneut pruefen (Pre-Flight F6),
    /// offene Bearbeitungen schreiben, Katalog sauber schliessen (Drop:
    /// Warteschlange, Checkpoint, Sperre frei) und `lumen-dir-move` starten.
    fn begin_move_copy(&mut self, target: PathBuf) {
        use crate::storage::MoveView;
        use lumen_catalog::lumen_dir as ld;
        if !self.move_allowed() {
            return;
        }
        if self.work_in_flight() {
            self.move_view = Some(MoveView::Busy);
            return;
        }
        let Some(roots) = self.roots.clone() else {
            return;
        };
        if self.write_all_now() > 0 {
            self.write_blocking(Duration::from_millis(QUIT_WAIT_MS));
        }
        if let Err(e) = self.settings_writer.flush_now() {
            eprintln!("{}{e}", strings::SETTINGS_WRITE_FAILED_PREFIX);
        }
        self.catalog = None;
        self.library.set_loading();
        let old = lumen_catalog::CatalogPaths {
            data_dir: roots.data_dir.clone(),
            cache_dir: roots.cache_dir.clone(),
        };
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let wecker = Arc::clone(&self.waker);
        let halt = self.move_hold;
        let ab = Arc::clone(&cancel);
        let ziel = target.clone();
        let gestartet = std::thread::Builder::new()
            .name("lumen-dir-move".to_owned())
            .spawn(move || {
                use std::sync::atomic::Ordering;
                while halt && !ab.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let r = match ld::plan_move(&old, &ziel) {
                    Err(e) => Err(ld::MoveError::from(e)),
                    Ok(plan) => {
                        let mut zuletzt: Option<Instant> = None;
                        let r = ld::copy_and_verify(&plan, &ab, &mut |p| {
                            let _ = tx.send(MoveMsg::Progress(p));
                            // Hoechstens alle 30 ms einen Frame bestellen.
                            if zuletzt.is_none_or(|t| t.elapsed() >= Duration::from_millis(30)) {
                                zuletzt = Some(Instant::now());
                                wecker();
                            }
                        });
                        match r {
                            Ok(()) => Ok(plan),
                            Err(e) => {
                                ld::discard_move(&plan);
                                Err(e)
                            }
                        }
                    }
                };
                let _ = tx.send(MoveMsg::Done(r));
                wecker();
            })
            .is_ok();
        if !gestartet {
            self.reopen_catalog();
            self.move_view = Some(MoveView::Error(crate::storage::move_error_text(
                &ld::MoveError::Io(strings::MOVE_THREAD_FAILED.to_owned()),
            )));
            return;
        }
        self.move_run = Some(MoveRun {
            target,
            roots,
            cancel,
            rx,
        });
        self.move_view = Some(MoveView::Running {
            progress: None,
            cancelling: false,
        });
    }

    /// Nachrichten von `lumen-dir-move` abholen (in `logic()`).
    fn poll_move(&mut self, ctx: &egui::Context) {
        use lumen_catalog::lumen_dir::MoveError;
        let Some(run) = &self.move_run else {
            return;
        };
        let mut done = None;
        loop {
            match run.rx.try_recv() {
                Ok(MoveMsg::Progress(p)) => {
                    if let Some(crate::storage::MoveView::Running { progress, .. }) =
                        &mut self.move_view
                    {
                        *progress = Some(p);
                    }
                }
                Ok(MoveMsg::Done(r)) => {
                    done = Some(r);
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    done = Some(Err(MoveError::Io(strings::MOVE_THREAD_FAILED.to_owned())));
                    break;
                }
            }
        }
        if let Some(r) = done
            && let Some(run) = self.move_run.take()
        {
            self.on_move_done(ctx, run, r);
        }
    }

    /// Kopie fertig: Erfolg = an den Endnamen, Einstellung schreiben,
    /// neu starten; Fehler/Abbruch = alten Katalog wieder oeffnen, nichts
    /// geaendert.
    fn on_move_done(
        &mut self,
        ctx: &egui::Context,
        run: MoveRun,
        r: Result<lumen_catalog::lumen_dir::MovePlan, lumen_catalog::lumen_dir::MoveError>,
    ) {
        use crate::storage::MoveView;
        use lumen_catalog::lumen_dir as ld;
        let plan = match r {
            Ok(plan) => plan,
            Err(ld::MoveError::Cancelled) => {
                self.move_view = None;
                self.reopen_catalog();
                return;
            }
            Err(e) => {
                self.reopen_catalog();
                self.move_view = Some(MoveView::Error(crate::storage::move_error_text(&e)));
                return;
            }
        };
        if let Err(e) = ld::finish_move(&plan) {
            ld::discard_move(&plan);
            self.reopen_catalog();
            self.move_view = Some(MoveView::Error(crate::storage::move_error_text(&e.into())));
            return;
        }
        let neu = crate::storage::roots_for_dir(Some(&run.roots), &run.target);
        let vorher = self.settings.storage.clone();
        self.update_settings(|s| {
            s.storage.dir = crate::storage::setting_dir(&neu);
            s.storage.moved_from = Some(run.roots.data_dir.clone());
            s.storage.moved_from_cache = Some(run.roots.cache_dir.clone());
        });
        if let Err(e) = self.settings_writer.flush_required() {
            // Der alte Ort bleibt gueltig; die fertige Kopie im Ziel bleibt
            // liegen (wie ein Absturz an dieser Stelle, Spec-Nachtrag).
            self.update_settings(|s| s.storage = vorher);
            self.reopen_catalog();
            self.move_view = Some(MoveView::Error(format!(
                "{}{e}",
                strings::MOVE_SETTINGS_FAILED_PREFIX
            )));
            return;
        }
        self.move_view = None;
        let neustart = match &self.restart_spawner {
            Some(sp) => sp.spawn(&[], &crate::lifecycle::move_restart_env()),
            None => Err(io::Error::other(strings::MOVE_RESTART_FAILED)),
        };
        match neustart {
            Ok(()) => {
                self.quit.close_now();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(e) => {
                eprintln!("{e}");
                // Einstellung ist geschrieben (`flush_required`).
                let _ = self.adopt_roots(neu, lumen_catalog::OpenMode::MustExist);
                self.move_view = Some(MoveView::Error(strings::MOVE_RESTART_FAILED.to_owned()));
            }
        }
    }

    /// Nach `Opened` (einmal je Sitzung): stehen alte Wurzeln in
    /// `[storage] moved_from`, ihre Groesse auf `lumen-dir-clean` bestimmen
    /// (Pre-Flight F7). Ist eine alte Wurzel mit einer aktuellen verschachtelt, wird
    /// nichts angeboten (nie loeschen, was benutzt wird).
    fn check_old_data(&mut self) {
        use lumen_catalog::lumen_dir::is_inside;
        if self.old_data_checked {
            return;
        }
        let Some(from) = self.settings.storage.moved_from.clone() else {
            return;
        };
        if self.roots.is_none() {
            return;
        }
        self.old_data_checked = true;
        let cache = self
            .settings
            .storage
            .moved_from_cache
            .clone()
            .unwrap_or_else(|| from.join(lumen_sidecar::app_dirs::CACHE_SUBDIR));
        // Verschachtelt in beide Richtungen (alte Wurzel ist, enthaelt oder
        // liegt in einer aktuellen): nichts anbieten (Review Task 5).
        let live = self.live_roots();
        let nested = [&from, &cache]
            .iter()
            .any(|o| live.iter().any(|l| is_inside(l, o) || is_inside(o, l)));
        if nested {
            self.clear_moved_from();
            return;
        }
        let paths = lumen_catalog::CatalogPaths {
            data_dir: from,
            cache_dir: cache,
        };
        self.spawn_open_ui("lumen-dir-clean", move || {
            let live: Vec<&Path> = live.iter().map(PathBuf::as_path).collect();
            let bytes = lumen_catalog::lumen_dir::moved_parts_size_except(&paths, &live);
            OpenUiResult::OldDataSize { paths, bytes }
        });
    }

    /// Aktuelle Wurzeln (Daten, Cache): „Alte Daten löschen“ fasst nichts
    /// darunter an (Review Task 5).
    fn live_roots(&self) -> Vec<PathBuf> {
        self.roots
            .as_ref()
            .map(|r| vec![r.data_dir.clone(), r.cache_dir.clone()])
            .unwrap_or_default()
    }

    fn clear_moved_from(&mut self) {
        self.update_settings(|s| {
            s.storage.moved_from = None;
            s.storage.moved_from_cache = None;
        });
    }

    /// Groesse der alten Daten: 0 = nichts mehr da (Einstellung leeren),
    /// sonst den Hinweis zeigen.
    fn on_old_data_size(&mut self, paths: lumen_catalog::CatalogPaths, bytes: u64) {
        if bytes == 0 {
            self.clear_moved_from();
            return;
        }
        self.old_data = Some(crate::storage::OldDataView {
            paths,
            bytes,
            deleting: false,
        });
    }

    /// Knopf im Hinweis auf die alten Daten: Loeschen auf `lumen-dir-clean`,
    /// Schliessen leert `moved_from` (Hinweis nur einmal).
    fn on_old_data_action(&mut self, a: crate::ui::storage_move::OldDataAction) {
        use crate::ui::storage_move::OldDataAction;
        let live = self.live_roots();
        let Some(o) = self.old_data.as_mut() else {
            return;
        };
        if o.deleting {
            return;
        }
        match a {
            OldDataAction::Close => {
                self.old_data = None;
                self.clear_moved_from();
            }
            OldDataAction::Delete => {
                o.deleting = true;
                let paths = o.paths.clone();
                let gestartet = self.spawn_open_ui("lumen-dir-clean", move || {
                    let live: Vec<&Path> = live.iter().map(PathBuf::as_path).collect();
                    OpenUiResult::OldDataDeleted(
                        lumen_catalog::lumen_dir::delete_moved_parts_except(&paths, &live)
                            .map_err(|e| e.to_string()),
                    )
                });
                if !gestartet {
                    self.on_old_data_deleted(Err(strings::MOVE_THREAD_FAILED.to_owned()));
                }
            }
        }
    }

    fn on_old_data_deleted(&mut self, r: Result<u64, String>) {
        self.old_data = None;
        self.clear_moved_from();
        if let Err(e) = r {
            self.move_view = Some(crate::storage::MoveView::Error(format!(
                "{}{e}",
                strings::MOVE_OLD_DATA_FAILED_PREFIX
            )));
        }
    }

    /// Testhaken (N11 Task 5): freier Platz im Ziel (`None` = nicht
    /// bestimmbar) statt `free_bytes`.
    #[doc(hidden)]
    pub fn __set_free_bytes(&mut self, free: Option<u64>) {
        self.move_free_bytes = Some(free);
    }

    /// Testhaken (N11 Task 5): `lumen-dir-move` wartet vor dem Kopieren,
    /// bis abgebrochen wird (Abbrechen-Knopf zuverlaessig testbar).
    #[doc(hidden)]
    pub fn __hold_move_copy(&mut self, on: bool) {
        self.move_hold = on;
    }

    /// Testhaken (N11 Task 5): Dialog des Verschiebens.
    #[doc(hidden)]
    pub fn __move_view(&self) -> Option<&crate::storage::MoveView> {
        self.move_view.as_ref()
    }

    /// Testhaken (N11 Task 5): Hinweis auf die alten Daten.
    #[doc(hidden)]
    pub fn __old_data(&self) -> Option<&crate::storage::OldDataView> {
        self.old_data.as_ref()
    }

    /// Testhaken (N11, Pre-Flight F3): Kartenwurzeln fuer `lumen-dir-check`
    /// (statt `LUMEN_CARD_ROOTS`, prozessweite Env stoert parallele Tests).
    #[doc(hidden)]
    pub fn __set_dir_check_card_roots(&mut self, roots: Vec<PathBuf>) {
        self.dir_check_card_roots = Some(roots);
    }

    /// Testhaken (N11): Stand der Ordnerwahl (gewaehlt, Pruefung,
    /// Ergebnis); nach `adopt_roots` wieder leer.
    #[doc(hidden)]
    pub fn __folder_pick(&self) -> &crate::storage::FolderPick {
        &self.folder_pick
    }

    /// Testhaken (N11): steht die Rueckfrage „Neuen, leeren Katalog
    /// anlegen?“?
    #[doc(hidden)]
    pub fn __new_catalog_asked(&self) -> bool {
        self.new_catalog_ask.is_some()
    }

    /// Nach `CatalogEvent::Opened` (N11, Pre-Flight F1): den beim Start
    /// zurueckgehaltenen Datenordner an `lumen-io`, Export und Beenden geben.
    /// Ohne Wurzeln (Tests) oder schon gesetzt: nichts.
    fn release_data_dir(&mut self) {
        if self.data_dir.is_some() {
            return;
        }
        let Some(d) = self.roots.as_ref().map(|r| r.data_dir.clone()) else {
            return;
        };
        self.io.send(IoJob::SetDataDir(d.clone()));
        if let Some(e) = &self.export {
            e.set_data_dir(d.clone());
        }
        self.data_dir = Some(d);
    }

    /// Testhaken (N11): kein Katalog-Port (auch kein fehlgeschlagener).
    #[doc(hidden)]
    pub fn __catalog_is_none(&self) -> bool {
        self.catalog.is_none()
    }

    /// Testhaken (N11): laeuft `lumen-thumb-io`?
    #[doc(hidden)]
    pub fn __thumb_io_started(&self) -> bool {
        self.library.thumb_io_started()
    }

    /// Testhaken (N11): Datenordner fuer Begleitdateien (`None` =
    /// zurueckgehalten bzw. keiner).
    #[doc(hidden)]
    pub fn __data_dir(&self) -> Option<&std::path::Path> {
        self.data_dir.as_deref()
    }

    /// Testhaken: Fingerabdruecke des Loaders erst nach `gate = true`
    /// (Review r2 APPEDITOR-4).
    #[doc(hidden)]
    pub fn __hold_fingerprints(&mut self, gate: Arc<std::sync::atomic::AtomicBool>) {
        self.loader.__set_fingerprint_gate(gate);
    }

    /// Testhaken: Bibliotheks-Zustand veraendern (z. B. Zeilen aus dem
    /// Cache nehmen).
    #[doc(hidden)]
    pub fn __library_mut(&mut self) -> &mut LibraryState<egui::TextureHandle> {
        &mut self.library
    }

    /// Einfuehrung (N10) ist offen.
    pub fn onboarding_open(&self) -> bool {
        self.onboarding.is_some()
    }

    pub fn help_open(&self) -> bool {
        self.help_open
    }

    pub fn about_open(&self) -> bool {
        self.about_open
    }

    /// Dateiname im Dialog „konnte nicht gespeichert werden“, solange er
    /// offen ist.
    pub fn quit_dialog(&self) -> Option<&str> {
        self.quit.dialog()
    }

    /// Seite nach einem Grafikfehler, solange sie steht.
    pub fn lost_page(&self) -> Option<&LostPage> {
        self.lost.as_ref()
    }

    /// Diagnose-Lauf (`LUMEN_DIAG=frames`).
    pub fn diag(&self) -> Option<&DiagRun> {
        self.diag.as_ref()
    }

    /// Zustand fuer die Tasten-Sperrlogik (Fokus und Popups aus dem vorigen
    /// Frame).
    pub fn app_flags(&self, ctx: &egui::Context) -> AppFlags {
        let env = self.command_env();
        AppFlags {
            // Lupe und Vergleich sind kein Dialog fuer die Tasten (`overlay`).
            modal_open: self.dialog_open(),
            overlay: self.key_surface(),
            popup_open: egui::Popup::is_any_open(ctx),
            picker_active: self.view_ui.wb_picker,
            crop_mode: self.view_ui.crop_mode,
            compare: self.view_ui.compare,
            has_image: env.selection > 0,
            editable: env.editable,
            viewport_focused: ctx.memory(|m| m.focused()) == Some(viewport::id()),
            single_keys_enabled: self.settings.single_key_shortcuts,
            handle_focused: input::handle_focused(ctx),
        }
    }

    /// Tasten vor egui (`raw_input_hook`, Spec „Fokus und Pfeiltasten in
    /// egui“): Befehle ueber den Bus ausloesen, Blaettern und Esc-Stufen aus
    /// der Eingabe nehmen.
    pub fn handle_raw_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let flags = self.app_flags(ctx);
        let mut kc = input::context_from(ctx, &flags);
        kc.view = self.view.scope();
        self.library_navigate(ctx, raw, &kc);
        self.preset_toggle_key(raw, &kc);
        let esc = self.esc_input();
        for k in input::preprocess_keys(raw, &kc, &esc, flags.handle_focused) {
            self.nav_held = k.repeat;
            self.dispatch(k.command);
            self.nav_held = false;
        }
    }

    // ----- Testzugriffe -----

    /// Ausgeloeste Befehle in Reihenfolge.
    pub fn dispatch_log(&self) -> &[&'static str] {
        &self.dispatch_log
    }

    /// Aktueller Fenstertitel („DSC_0001.NEF – Lumen“, ohne Bild „Lumen“).
    pub fn window_title(&self) -> &str {
        &self.title
    }

    pub fn state(&self) -> &EditorState {
        &self.state
    }

    pub fn stage(&self) -> Stage {
        self.session.as_ref().map_or(Stage::Empty, |s| s.stage)
    }

    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    pub fn banners(&self) -> &[Banner] {
        &self.banners
    }

    /// Rauschmodell, mit dem die App rendert (Proxy- bzw. volles Modell).
    pub fn noise_state(&self) -> Option<&NoiseState> {
        self.noise.as_ref()
    }

    /// Rauschmodell der laufenden Bildgeneration.
    fn current_noise(&self) -> Option<NoiseModel> {
        let g = self.session.as_ref()?.generation;
        self.noise.filter(|n| n.generation == g).map(|n| n.model)
    }

    /// Neues Rauschmodell aus `lumen-prepare` (Ruling 3): nur fuer die
    /// laufende Generation; ein Proxy-Modell setzt nur, wenn noch keins
    /// (dieser Generation) da ist, das volle Modell ersetzt das Proxy-Modell,
    /// nie umgekehrt. Jedes Setzen macht `dirty`.
    fn set_noise(&mut self, generation: u64, model: NoiseModel, full: bool) {
        if self.session.as_ref().map(|s| s.generation) != Some(generation) {
            return;
        }
        if let Some(n) = self.noise
            && n.generation == generation
            && !full
        {
            return;
        }
        self.noise = Some(NoiseState {
            generation,
            model,
            full,
        });
        self.dirty = true;
    }

    pub fn banner(&self, kind: BannerKind) -> Option<&Banner> {
        self.banners.iter().find(|b| b.kind == kind)
    }

    /// Alle gepufferten Ereignisse (leert den Puffer).
    pub fn events(&mut self) -> Vec<AppEvent> {
        self.events.drain()
    }

    pub fn loader_slots(&self) -> (bool, bool) {
        self.loader.busy_slots()
    }

    /// Generation der wartenden Ladung (Test, Spec „Bildwechsel“ 4).
    /// `OpenOptions::no_mmap` des zuletzt gestarteten Oeffnens (Tests).
    pub fn loader_no_mmap(&self) -> Option<bool> {
        self.loader.last_no_mmap()
    }

    /// Hinweis der Bibliothek (Laufwerk offline, Datei fehlt).
    pub fn library_notice(&self) -> Option<&Banner> {
        self.library_notice.as_ref()
    }

    pub fn loader_waiting(&self) -> Option<u64> {
        self.loader.waiting_generation()
    }

    /// Zaehlt jede Ladung (Bildgeneration).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn renderer(&self) -> &R {
        &self.renderer
    }

    pub fn renderer_mut(&mut self) -> &mut R {
        &mut self.renderer
    }

    pub fn compare(&self) -> bool {
        self.view_ui.compare
    }

    /// Ansichtszustand (Zoom, Schwenk, Vergleich, Pipette).
    pub fn view_ui(&self) -> &ViewUi {
        &self.view_ui
    }

    /// Ansichtszustand zum Aendern (Tests; Zoom/Schwenk rendern nie).
    pub fn view_ui_mut(&mut self) -> &mut ViewUi {
        &mut self.view_ui
    }

    /// Zuletzt gezeichnetes Bildrechteck, `None` ohne Bild.
    pub fn image_rect(&self) -> Option<egui::Rect> {
        self.image_rect
    }

    /// Ein Auto-Ton/WB- oder Pipetten-Readback ist bestellt oder unterwegs
    /// (Auto-Knoepfe aus, Spec „Auto-Ton und Auto-WB“).
    pub fn auto_busy(&self) -> bool {
        self.readback_wanted.is_some() || self.readback_pending.is_some()
    }

    /// Die zuletzt von der App auf stderr geschriebenen Meldungen ohne
    /// Banner (Auto-Begradigen-Lesefehler), aelteste zuerst.
    pub fn stderr_lines(&self) -> &[String] {
        &self.stderr_lines
    }

    /// Meldung auf stderr, gemerkt fuer Tests und Diagnose.
    fn log_stderr(&mut self, line: String) {
        eprintln!("{line}");
        if self.stderr_lines.len() == STDERR_KEEP {
            self.stderr_lines.remove(0);
        }
        self.stderr_lines.push(line);
    }

    /// Letztes Histogramm des angezeigten Ziels.
    pub fn histogram(&self) -> Option<&HistogramBins> {
        self.histogram.as_ref()
    }

    /// Autosave aller Bilder (Speicherstatus, Tests).
    pub fn autosave(&self) -> &AutosaveQueue {
        &self.autosave
    }

    pub fn has_restart_spawner(&self) -> bool {
        self.restart_spawner.is_some()
    }

    pub fn file_dialog(&self) -> Option<&dyn FileDialogPort> {
        self.file_dialog.as_deref()
    }

    /// „DSC_0001.NEF · 12 von 148“; Ordner nicht lesbar: „… · – von –“.
    pub fn position_text(&self) -> String {
        // Katalog-Bild: Position in der Ergebnisliste der Bibliothek.
        if self.catalog.is_some()
            && let Some(s) = &self.session
            && let Some(id) = s.image_id
        {
            let pos = self.catalog_nav.held.map_or(id, |(t, _)| t);
            let name = self
                .library
                .rows
                .peek(pos)
                .map_or_else(|| s.file_name(), |r| r.file_name.clone());
            let zaehler = match self.library.index_of(pos) {
                Some(i) => format!(
                    "{}{}{}",
                    i + 1,
                    strings::POSITION_OF,
                    self.library.ids().len()
                ),
                None => strings::POSITION_UNKNOWN.to_owned(),
            };
            return format!("{name}{}{zaehler}", strings::POSITION_SEPARATOR);
        }
        let name = match (&self.folder.name, &self.session) {
            (Some(n), _) => n.to_string_lossy().into_owned(),
            (None, Some(s)) => s.file_name(),
            (None, None) => return String::new(),
        };
        let zaehler = match (&self.folder.list, self.folder.pos) {
            (Some(l), Some(i)) if !self.folder.unreadable && i < l.entries.len() => {
                format!("{}{}{}", i + 1, strings::POSITION_OF, l.entries.len())
            }
            _ => strings::POSITION_UNKNOWN.to_owned(),
        };
        format!("{name}{}{zaehler}", strings::POSITION_SEPARATOR)
    }

    // ----- Banner -----

    fn set_banner(&mut self, b: Banner) {
        let gleich = |k: BannerKind| {
            k == b.kind
                || matches!(
                    (k, b.kind),
                    (
                        BannerKind::Error | BannerKind::DialogMissing | BannerKind::CatalogWrite,
                        BannerKind::Error | BannerKind::DialogMissing | BannerKind::CatalogWrite
                    )
                )
        };
        if b.kind == BannerKind::CatalogWrite {
            // Ein Schreibfehler verdraengt einen Fehler, der weiter gilt
            // (z. B. Vollbild nicht dekodiert): merken statt verlieren.
            if let Some(alt) = self
                .banners
                .iter()
                .find(|x| matches!(x.kind, BannerKind::Error | BannerKind::DialogMissing))
            {
                self.displaced_error = Some(alt.clone());
            }
        } else if gleich(BannerKind::Error) {
            // Ein neuer Fehler ersetzt einen verdraengten.
            self.displaced_error = None;
        }
        self.banners.retain(|x| !gleich(x.kind));
        self.banners.push(b);
    }

    fn remove_banner(&mut self, kind: BannerKind) {
        let war = self.banners.iter().any(|b| b.kind == kind);
        self.banners.retain(|b| b.kind != kind);
        if war && kind == BannerKind::CatalogWrite {
            self.restore_displaced_error();
        }
    }

    /// Schliesst ein Banner (nur schliessbare).
    pub fn dismiss_banner(&mut self, kind: BannerKind) {
        let war = self.banners.iter().any(|b| b.kind == kind && b.closable);
        if war
            && kind == BannerKind::Update
            && let Some(v) = self.update_shown.take()
        {
            // Diese Version meldet der automatische Check nicht mehr.
            self.update_settings(|s| s.update.dismissed = Some(v.to_string()));
        }
        self.banners.retain(|b| b.kind != kind || !b.closable);
        if war && kind == BannerKind::CatalogWrite {
            self.restore_displaced_error();
        }
    }

    /// Ein vom Schreibfehler verdraengtes Fehlerbanner wieder zeigen.
    fn restore_displaced_error(&mut self) {
        if let Some(b) = self.displaced_error.take()
            && !self.banners.iter().any(|x| {
                matches!(
                    x.kind,
                    BannerKind::Error | BannerKind::DialogMissing | BannerKind::CatalogWrite
                )
            })
        {
            self.banners.push(b);
        }
    }

    // ----- Bearbeiten -----

    fn editable(&self) -> bool {
        self.stage() == Stage::Editable
    }

    fn interaction(&mut self, now: Millis) {
        self.events.emit(AppEvent::Interaction(now));
    }

    pub fn set_adjustment(&mut self, key: AdjustmentKey, v: f64) {
        let now = self.clock.now();
        self.set_adjustment_at(key, v, now);
    }

    /// `set_adjustment` mit festem `now` (Pipette: zwei Regler, ein Schritt).
    fn set_adjustment_at(&mut self, key: AdjustmentKey, v: f64, now: Millis) {
        if !self.editable() || !endlich(&[v]) {
            return;
        }
        self.state.set_adjustment(key, v, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
        self.interaction(now);
    }

    /// Doppelklick-Reset eines Reglers.
    pub fn reset_adjustment(&mut self, key: AdjustmentKey) {
        self.set_adjustment(key, key.definition().default);
    }

    pub fn apply_adjustments(&mut self, input: &AdjustmentsInput) {
        let werte: Vec<f64> = input
            .values
            .iter()
            .chain(input.desktop.iter())
            .flatten()
            .copied()
            .collect();
        if !self.editable() || !endlich(&werte) {
            return;
        }
        let now = self.clock.now();
        self.state.apply_adjustments(input, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
    }

    /// Ein HSL-Regler (`set_hsl_channel`).
    pub fn set_hsl_channel(&mut self, axis: HslAxisKind, ch: HslChannel, v: f64) {
        if !self.editable() || !endlich(&[v]) {
            return;
        }
        let now = self.clock.now();
        self.state.set_hsl_channel(axis, ch, v, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
        self.interaction(now);
    }

    /// „HSL zurücksetzen“.
    pub fn reset_hsl(&mut self) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        self.state.reset_hsl(CoreMillis(now));
        self.dirty = true;
        self.edited = true;
    }

    /// „Auf Version 2 aktualisieren“ (gleiche Version: nichts, kein Schritt).
    pub fn set_process_version(&mut self, v: ProcessVersion) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        self.state.set_process_version(v, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
    }

    pub fn reset_all(&mut self) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        self.state.reset_all(CoreMillis(now));
        self.dirty = true;
        self.edited = true;
    }

    pub fn undo(&mut self) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        if self.state.undo(CoreMillis(now)) {
            self.dirty = true;
            self.edited = true;
        }
        self.interaction(now);
    }

    pub fn redo(&mut self) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        if self.state.redo(CoreMillis(now)) {
            self.dirty = true;
            self.edited = true;
        }
        self.interaction(now);
    }

    /// Vergleichsansicht ein/aus. Einschalten nur mit bearbeitbarem Bild,
    /// dann `split_x = 0,5` und ein Bypass-Render in `out_before`.
    pub fn set_compare(&mut self, on: bool) {
        if self.view_ui.compare == on || (on && !self.editable()) {
            return;
        }
        self.view_ui.compare = on;
        if on {
            self.view_ui.split_x = 0.5;
            self.before_dirty = true;
            self.dirty = true;
        }
    }

    /// Bypass halten bzw. loslassen (nicht im Verlauf).
    pub fn set_bypass(&mut self, on: bool) {
        if self.state.bypass != on {
            self.state.set_bypass(on);
            self.dirty = true;
        }
    }

    /// Zeiger-Ziehen an Regler oder Kurvenpunkt beginnt/endet: rendert in
    /// den Drag-Proxy bzw. danach wieder in den vollen Proxy. Jedes Ende
    /// einer Geste vergisst das Entrauschen-Ziehbild (Ruling 15: nur eine
    /// Geste an den Entrauschen-Reglern nutzt es), auch ohne laufenden Zug.
    pub fn set_drag(&mut self, on: bool) {
        if !on {
            self.drag_denoise = false;
        }
        if self.drag != on {
            self.drag = on;
            self.dirty = true;
        }
    }

    /// Tasten-Geste an Masken- oder Geometrie-Werten: Drag-Proxy an, Ende
    /// `KEY_DRAG_MS` nach der letzten Taste (`end_key_drag`).
    fn key_drag(&mut self) {
        if !self.editable() {
            return;
        }
        self.key_drag_until = Some(self.clock.now().saturating_add(KEY_DRAG_MS));
        self.set_drag(true);
    }

    /// Beendet eine abgelaufene Tasten-Geste (scharfer Render im selben
    /// `logic()`), sonst Weckruf zum Ablauf.
    fn end_key_drag(&mut self, ctx: &egui::Context, now: Millis) {
        let Some(bis) = self.key_drag_until else {
            return;
        };
        if now >= bis {
            self.key_drag_until = None;
            if !self.events.interacting() {
                self.set_drag(false);
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(bis - now));
        }
    }

    /// Laeuft ein Zeiger-Ziehen (Drag-Proxy an)?
    pub fn drag_active(&self) -> bool {
        self.drag
    }

    /// Laeuft eine Overlay-Geste (`EventBus::interacting`)?
    pub fn interacting(&self) -> bool {
        self.events.interacting()
    }

    /// `out_before` wartet auf einen Bypass-Render (Test, Diagnose).
    pub fn before_dirty(&self) -> bool {
        self.before_dirty
    }

    /// Parameter des Develop-Passes aus dem ganzen Zustand (Spec „App“):
    /// Regler, Geometrie und Masken; im Crop-Modus ist der Zuschnitt
    /// Identitaet (das ganze gedrehte Bild ist sichtbar).
    pub fn develop_params(&self, bypass: bool) -> DevelopParams {
        // Dieselbe Abbildung wie der Hintergrund-Renderer (N6 Task 20).
        let mut p =
            params_for_state(&self.state.to_edit_state(), self.current_noise()).with_bypass(bypass);
        if self.view_ui.crop_mode {
            p.geometry.crop = CropRect::default();
        }
        p
    }

    /// Crop-Modus ein/aus (nicht im Verlauf). Einschalten nur mit
    /// bearbeitbarem Bild. Verlassen rendert mit dem Zuschnitt (neue
    /// Zielgroesse) und klemmt danach den Schwenk; scheitert die
    /// Ziel-Anlage am Grafikspeicher, bleibt der Modus an.
    pub fn set_crop_mode(&mut self, on: bool) {
        if self.view_ui.crop_mode == on || (on && !self.editable()) {
            return;
        }
        self.view_ui.crop_mode = on;
        self.crop_leaving = !on;
        self.dirty = true;
        if !on && self.crop_focus {
            // Der fokussierte Crop-Griff verschwindet: Fokus auf den Viewport.
            self.focus_viewport = true;
        }
        self.announce(if on {
            strings::ANNOUNCE_CROP_ON.to_owned()
        } else {
            strings::ANNOUNCE_CROP_OFF.to_owned()
        });
        let now = self.clock.now();
        self.interaction(now);
    }

    /// Setzt die Ansage der `Polite`-Region.
    fn announce(&mut self, text: String) {
        self.announcement = text;
    }

    /// Letzte Ansage (`editor-announce`), leer = keine.
    pub fn announcement(&self) -> &str {
        &self.announcement
    }

    /// Seitenverhaeltnis des Zuschnitts (Sitzungszustand, Builder-Ruling 12).
    /// Aendert keine Render-Parameter.
    pub fn set_aspect(&mut self, a: AspectRatio) {
        if self.view_ui.aspect != a {
            self.view_ui.aspect = a;
            self.dirty = true;
        }
    }

    /// Eine Aktion des Editor-Zustands mit Verlaufsschritt: rendern,
    /// Autosave, Interaktion.
    fn edit(&mut self, f: impl FnOnce(&mut EditorState, CoreMillis)) {
        if !self.editable() {
            return;
        }
        let now = self.clock.now();
        f(&mut self.state, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
        self.interaction(now);
    }

    /// Zuschnitt in Quell-UV (`set_crop_rect`, klemmt auf Mindestgroesse).
    pub fn set_crop_rect(&mut self, r: CropRect) {
        if !endlich(&[r.x0, r.y0, r.x1, r.y1]) {
            return;
        }
        self.edit(|s, now| s.set_crop_rect(r, now));
    }

    /// Overlay-Kontext fuer das Bildrechteck `image` (`None` ohne Proxy).
    pub fn overlay_ctx(&self, image: lumen_core::editor::view::Rect) -> Option<OverlayCtx> {
        let [w, h] = self.renderer.source_size()?;
        let s = &self.state;
        Some(OverlayCtx {
            image,
            crop: s.crop_rect,
            angle: s.straighten_angle,
            aspect: f64::from(w) / f64::from(h),
            crop_mode: self.view_ui.crop_mode,
        })
    }

    /// Wendet eine Overlay-Aenderung als Aktion an (Verlaufsschritt wie ein
    /// Regler: 250 ms gebuendelt).
    pub fn apply_overlay_edit(&mut self, e: OverlayEdit) {
        let ok = match &e {
            OverlayEdit::Crop(_) => true,
            OverlayEdit::LinearPoint { uv, .. } | OverlayEdit::RadialCenter { uv, .. } => {
                endlich(&[uv.u, uv.v])
            }
            OverlayEdit::RadialRadii { rx, ry, .. } => endlich(&[*rx, *ry]),
        };
        if !ok {
            return;
        }
        match e {
            OverlayEdit::Crop(r) => self.set_crop_rect(r),
            OverlayEdit::LinearPoint { id, which, uv } => {
                self.edit(|s, now| s.set_linear_mask_point(&id, which, uv, now));
            }
            OverlayEdit::RadialCenter { id, uv } => {
                self.edit(|s, now| s.set_radial_mask_center(&id, uv, now));
            }
            OverlayEdit::RadialRadii { id, rx, ry } => {
                self.edit(|s, now| s.set_radial_mask_radii(&id, rx, ry, now));
            }
        }
    }

    /// Ergebnis der Overlays eines Frames: Aenderungen anwenden, Drag-Proxy
    /// und `interaction`-Flag fuer den Zug, Pipetten-Klick.
    fn on_overlay(&mut self, o: Option<OverlayOutput>) {
        let o = o.unwrap_or_default();
        if !o.dragging {
            // Ohne Overlay (kein bearbeitbares Bild) endet ein laufender Zug.
            self.view_ui.overlay_drag = None;
        }
        for e in o.edits {
            self.apply_overlay_edit(e);
        }
        // Griff-Zug und Griff-Tasten sind keine Entrauschen-Geste: N4-Ziehbild.
        if o.dragging || o.nudged {
            self.drag_denoise = false;
        }
        if o.nudged && !o.dragging {
            self.key_drag();
        }
        if o.dragging != self.events.interacting() {
            self.events.set_interacting(o.dragging);
            let now = self.clock.now();
            self.interaction(now);
        }
        if o.dragging && !self.drag {
            self.set_drag(true);
        }
        self.crop_focus = o.crop_focused;
        if self.view_ui.wb_picker
            && let Some(uv) = o.click_uv
        {
            self.pick_at([uv.u, uv.v]);
        }
    }

    /// Begradigungswinkel in Radiant (`set_straighten_angle`, +-10 Grad).
    pub fn set_straighten_angle(&mut self, a: f64) {
        if !endlich(&[a]) {
            return;
        }
        self.edit(|s, now| s.set_straighten_angle(a, now));
    }

    /// Objektivkorrektur von Hand (`LensSource::Manual`).
    pub fn set_lens_correction(&mut self, partial: LensPartial) {
        let werte: Vec<f64> = [
            partial.distortion,
            partial.vignette,
            partial.tca_r,
            partial.tca_b,
        ]
        .into_iter()
        .flatten()
        .collect();
        if !endlich(&werte) {
            return;
        }
        self.edit(|s, now| s.set_lens_correction(partial, LensSource::Manual, now));
    }

    /// Neue Maske der Art `kind` (gewaehlt), angesagt („Verlauf 2
    /// hinzugefügt“); `None` bei voller Art (dann nichts, kein Verlauf).
    pub fn add_mask(&mut self, kind: MaskKind) -> Option<MaskId> {
        if !self.editable() || count_by_kind(&self.state.masks, kind) >= kind.max_count() {
            return None;
        }
        let mut id = None;
        self.edit(|s, now| id = s.add_mask(kind, now));
        if let Some((k, n)) = id
            .as_ref()
            .and_then(|i| announce::mask_number(&self.state.masks, i))
        {
            self.announce(announce::mask_added(k, n));
        }
        id
    }

    /// Entfernt die gewaehlte Maske (`remove_selected_mask`) und sagt sie an
    /// („Radial 1 entfernt“, Nummer vor dem Entfernen); ohne Auswahl nichts.
    pub fn remove_selected_mask(&mut self) {
        let Some(name) = self
            .state
            .selected_mask()
            .and_then(|m| announce::mask_number(&self.state.masks, &m.id))
        else {
            return;
        };
        self.edit(|s, now| s.remove_selected_mask(now));
        self.announce(announce::mask_removed(name.0, name.1));
    }

    /// „Geometrie zurücksetzen“: Crop, Winkel, Linse und Profil auf Standard
    /// (ein Verlaufsschritt).
    pub fn reset_geometry(&mut self) {
        self.edit(|s, now| s.reset_geometry(now));
    }

    /// Setzt Zuschnitt, Winkel, Linse (von Hand) und Masken ueber die
    /// Editor-Aktionen, wie der Nutzer sie ausloesen wuerde: vorhandene
    /// Masken entfernen, je Maske `add_mask`, Punkte bzw. Mitte und Radien
    /// als Overlay-Aenderung, Uebergang, lokale Regler; danach keine Auswahl.
    /// Masken ueber dem Kontingent je Art entfallen (wie `add_mask`). Fuer
    /// die Diagnose (`FRAME_EDIT`) und Tests; ohne bearbeitbares Bild nichts.
    pub fn apply_geometry_and_masks(&mut self, g: &Geometry, masks: &[MaskInstance]) {
        if !self.editable() {
            return;
        }
        self.set_crop_rect(g.crop);
        self.set_straighten_angle(g.straighten_angle);
        self.set_lens_correction(LensPartial {
            distortion: Some(g.lens.distortion),
            vignette: Some(g.lens.vignette),
            tca_r: Some(g.lens.tca_r),
            tca_b: Some(g.lens.tca_b),
        });
        let alte: Vec<MaskId> = self.state.masks.iter().map(|m| m.id.clone()).collect();
        for id in &alte {
            self.edit(|s, now| s.remove_mask(id, now));
        }
        for m in masks {
            let Some(id) = self.add_mask(m.kind()) else {
                continue;
            };
            let feather = match m.shape {
                MaskShape::Linear(l) => {
                    for (which, uv) in [(LinearPoint::P1, l.p1), (LinearPoint::P2, l.p2)] {
                        self.apply_overlay_edit(OverlayEdit::LinearPoint {
                            id: id.clone(),
                            which,
                            uv,
                        });
                    }
                    l.feather
                }
                MaskShape::Radial(r) => {
                    self.apply_overlay_edit(OverlayEdit::RadialCenter {
                        id: id.clone(),
                        uv: r.center,
                    });
                    self.apply_overlay_edit(OverlayEdit::RadialRadii {
                        id: id.clone(),
                        rx: r.rx,
                        ry: r.ry,
                    });
                    r.feather
                }
            };
            self.set_mask_feather(&id, feather);
            for key in LocalAdjKey::ALL {
                self.set_mask_local_adjustment(&id, key, m.local_adj.get(key));
            }
        }
        self.select_mask(None);
    }

    /// Maskenauswahl (kein Verlauf, keine Render-Parameter).
    pub fn select_mask(&mut self, id: Option<&MaskId>) {
        if !self.editable() {
            return;
        }
        self.state.select_mask(id);
        self.dirty = true;
    }

    /// Lokaler Regler einer Maske.
    pub fn set_mask_local_adjustment(&mut self, id: &MaskId, key: LocalAdjKey, v: f64) {
        if !endlich(&[v]) {
            return;
        }
        self.edit(|s, now| s.set_mask_local_adjustment(id, key, v, now));
    }

    /// Uebergang einer Maske (`set_mask_feather`).
    pub fn set_mask_feather(&mut self, id: &MaskId, f: f64) {
        if !endlich(&[f]) {
            return;
        }
        self.edit(|s, now| s.set_mask_feather(id, f, now));
    }

    /// Entfernt die Maske `id` (Loeschknopf der Maskenliste) und sagt sie an
    /// („Radial 1 entfernt“, Nummer vor dem Entfernen); unbekannte ID: nichts.
    pub fn remove_mask(&mut self, id: &MaskId) {
        let Some((kind, n)) = announce::mask_number(&self.state.masks, id) else {
            return;
        };
        if !self.editable() {
            return;
        }
        self.edit(|s, now| s.remove_mask(id, now));
        self.announce(announce::mask_removed(kind, n));
    }

    /// Bringt Param-Werte, Panel-Beschreibungen, ihre Darstellung und die
    /// Maskenliste auf den Stand des Editors (in `logic()`; `describe` nur
    /// bei Aenderung).
    fn refresh_sidebar_model(&mut self) {
        self.params.sync_from_state(&self.state);
        self.panels.update(&self.params, &self.state);
        self.mask_list = MaskListView::from_state(&self.state);
    }

    /// Beschreibungen der Seitenleiste (Test, Diagnose).
    pub fn panel_cache(&self) -> &PanelCache {
        &self.panels
    }

    /// Param-Werte der Panels.
    pub fn params(&self) -> &ParamValues {
        &self.params
    }

    /// Sektion auf- oder zuklappen (gespeichert in `settings.toml`); die
    /// HSL-Achse faellt beim Wiederoeffnen auf „Farbton“ zurueck.
    pub fn toggle_section(&mut self, id: &str) {
        // Ohne Kopfzeile (Lokal-Panel) kein Auf/Zu und kein Eintrag.
        if self
            .panels
            .section(id)
            .is_some_and(|v| v.chrome == SectionChrome::Bare)
        {
            return;
        }
        let open = !self.settings.section_open(id);
        self.update_settings(|s| s.set_section(id, open));
        if open && id == panel_id::HSL {
            self.params
                .set(param::HSL_AXIS, axis_value(HslAxisKind::Hue));
        }
    }

    /// Zoom/Schwenk per Befehl: nur Anzeige, kein Render.
    fn change_view(&mut self, f: impl FnOnce(View) -> View) {
        let neu = f(self.view_ui.view);
        if neu != self.view_ui.view {
            self.view_ui.view = neu;
            let now = self.clock.now();
            self.interaction(now);
        }
    }

    /// Auto-Ton/WB/Begradigen bestellen; laeuft schon ein Readback, zaehlt
    /// der Klick nicht.
    fn request_auto(&mut self, p: ReadbackPurpose) {
        if self.auto_busy() || !self.editable() {
            return;
        }
        self.readback_wanted = Some((p, ReadbackRequest::Whole));
    }

    /// Pipetten-Klick bei Bild-UV `uv`: Texel von `out_full` lesen.
    fn pick_at(&mut self, uv: [f64; 2]) {
        if self.auto_busy() || !self.editable() {
            return;
        }
        let Some((_, groesse)) = self.renderer.texture(Target::Full) else {
            return;
        };
        let texel = uv_to_texel(uv, groesse);
        self.readback_wanted = Some((ReadbackPurpose::Picker, ReadbackRequest::Texel(texel)));
    }

    // ----- Oeffnen per Dialog und Ablegen -----

    /// Merkt den Ordner des offenen Bildes als zuletzt genutzten (Dialog-
    /// Startordner), sobald das Bild wirklich etwas zeigt.
    fn remember_folder(&mut self) {
        let Some(dir) = self
            .session
            .as_ref()
            .and_then(|s| s.path.parent())
            .filter(|d| !d.as_os_str().is_empty())
            .map(Path::to_path_buf)
        else {
            return;
        };
        if self.settings.last_folder.as_deref() != Some(dir.as_path()) {
            self.update_settings(|s| s.set_last_folder(&dir));
        }
    }

    /// Startet einen kurzlebigen Thread; sein Ergebnis holt `tick_logic`.
    fn spawn_open_ui(&self, name: &str, f: impl FnOnce() -> OpenUiResult + Send + 'static) -> bool {
        let tx = self.open_tx.clone();
        let wecker = Arc::clone(&self.waker);
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let _ = tx.send(f());
                wecker();
            })
            .is_ok()
    }

    /// Dateidialog (Strg+O, Menue, Knopf im Leerzustand) auf einem eigenen
    /// Thread; laeuft schon einer, zaehlt der Aufruf nicht.
    fn start_dialog(&mut self) {
        if self.dialog_open {
            return;
        }
        let start = dialog_start_dir(
            &self.settings,
            self.session.as_ref().map(|s| s.path.as_path()),
        );
        let gestartet = match self.file_dialog.clone() {
            Some(d) => {
                // Eine Panik im Dialog-Backend darf `dialog_open` nicht fuer
                // immer setzen: sie zaehlt wie „kein Dialog verfuegbar“.
                self.spawn_open_ui("lumen-dialog", move || {
                    let r =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.pick(start)));
                    OpenUiResult::Dialog(r.unwrap_or(Err(DialogMissing)))
                })
            }
            None => false,
        };
        if gestartet {
            self.dialog_open = true;
        } else {
            self.dialog_missing();
        }
    }

    fn dialog_missing(&mut self) {
        self.set_banner(Banner::new(
            BannerKind::DialogMissing,
            strings::ERR_DIALOG_MISSING,
            true,
        ));
    }

    /// Abgelegte Dateien dieses Passes (einmal je Pass): das erste oeffenbare
    /// Ziel wird auf einem eigenen Thread bestimmt (ein Ordner wird gelesen).
    fn take_dropped(&mut self, ctx: &egui::Context) {
        let pass = ctx.cumulative_pass_nr();
        if self.drop_pass == Some(pass) {
            return;
        }
        self.drop_pass = Some(pass);
        let pfade: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if pfade.is_empty() {
            return;
        }
        // Bibliothek: Ordner bzw. Elternordner abgelegter Bilder aufnehmen
        // (A57); das Dateisystem liest der Hilfs-Thread.
        if self.view == MainView::Library && self.library.is_open() {
            self.spawn_open_ui("lumen-drop", move || {
                OpenUiResult::DropFolders(import_ui::folders_for_drop(&pfade))
            });
        } else {
            self.spawn_open_ui("lumen-drop", move || {
                OpenUiResult::Drop(first_openable(&pfade))
            });
        }
    }

    fn on_open_ui(&mut self, r: OpenUiResult) {
        match r {
            OpenUiResult::Suggestion { generation, genre } => {
                self.on_suggestion(generation, genre);
            }
            OpenUiResult::ProfilePick(r) => self.on_profile_pick(r),
            OpenUiResult::LumenFolder { purpose, result } => self.on_lumen_folder(purpose, result),
            OpenUiResult::DirCheck {
                purpose,
                target,
                result,
            } => self.on_dir_check(purpose, target, result),
            OpenUiResult::MoveCheck { target, result } => self.on_move_check(target, result),
            OpenUiResult::OldDataSize { paths, bytes } => self.on_old_data_size(paths, bytes),
            OpenUiResult::OldDataDeleted(r) => self.on_old_data_deleted(r),
            OpenUiResult::ProfileSave {
                result,
                text,
                dialog,
            } => self.on_profile_save(result, text, dialog),
            OpenUiResult::Dialog(r) => {
                self.dialog_open = false;
                match r {
                    Ok(Some(p)) => self.open(p),
                    Ok(None) => {}
                    Err(DialogMissing) => self.dialog_missing(),
                }
            }
            OpenUiResult::Drop(Some(p)) => self.open(p),
            OpenUiResult::Drop(None) => {}
            OpenUiResult::FolderDialog(r) => {
                self.dialog_open = false;
                match r {
                    Ok(Some(p)) => self.import_folder_path(p, false),
                    Ok(None) => {}
                    Err(DialogMissing) => self.dialog_missing(),
                }
            }
            OpenUiResult::CardTarget(r) => {
                self.dialog_open = false;
                match r {
                    Ok(Some(p)) => self.set_card_target(p),
                    Ok(None) => {}
                    Err(DialogMissing) => self.dialog_missing(),
                }
            }
            OpenUiResult::ExportFolder(r) => {
                self.dialog_open = false;
                match r {
                    Ok(Some(p)) => {
                        let roots = self.card_roots();
                        if let Some(req) = self.export_request.as_mut() {
                            req.dialog.set_folder(p);
                            req.dialog.update_card_target(&roots);
                        }
                    }
                    Ok(None) => {}
                    Err(DialogMissing) => self.dialog_missing(),
                }
            }
            OpenUiResult::DropFolders(d) => {
                if d.from_files > 0 {
                    self.library
                        .announce(import_ui::folders_announce(d.folders.len()));
                }
                for f in d.folders {
                    self.import_folder_path(f, false);
                }
            }
        }
    }

    // ----- Oeffnen und Blaettern -----

    /// Lange Kante des Proxys fuer die aktuelle Fenstergroesse.
    fn proxy_edge(&self) -> u32 {
        if let Some(e) = self.proxy_edge_override {
            return e.max(1);
        }
        let (groesse, dpr) = self
            .viewport
            .unwrap_or((START_WINDOW_SIZE.map(|v| v as u32), 1.0));
        proxy_long_edge(groesse[0].max(groesse[1]), dpr)
    }

    /// Oeffnet ein Bild (Dialog, Drag & Drop, Kommandozeile).
    pub fn open(&mut self, path: PathBuf) {
        self.open_with(path, OpenOrigin::User, false);
    }

    /// Lose Datei oeffnen (N3-Weg). `no_mmap`: ohne mmap lesen (F7/A43).
    fn open_with(&mut self, path: PathBuf, origin: OpenOrigin, no_mmap: bool) {
        self.open_inner(path, origin, no_mmap, false);
    }

    /// Katalog-Bild oeffnen (`builtin.library.open_editor`, Tests): Pfad aus
    /// der Zeile; offline bzw. fehlend -> Hinweis in der Bibliothek, kein
    /// Wechsel. Fehlt die Zeile im Cache, wird sie geholt und das Oeffnen
    /// folgt mit ihr.
    pub fn open_catalog_image(&mut self, id: ImageId) {
        let Some(row) = self.library.rows.peek(id).cloned() else {
            if let Some(port) = self.catalog.as_deref() {
                self.library.fetch_rows(port, vec![id]);
            }
            self.library_open_wait = Some(id);
            return;
        };
        self.library_open_wait = None;
        self.open_catalog_row(row, OpenOrigin::Library);
    }

    /// Kann das Bild geoeffnet werden? `Ok((no_mmap, karte))`, sonst der
    /// Hinweistext (Laufwerk offline, Datei fehlt).
    fn availability(&self, row: &lumen_catalog::schema::ImageRow) -> Result<(bool, bool), String> {
        let vol = self
            .library
            .volumes()
            .iter()
            .find(|v| v.id == row.volume_id);
        let offline = vol.map_or(row.offline, |v| !v.online);
        if offline {
            let label = vol
                .and_then(|v| {
                    v.label.clone().filter(|l| !l.is_empty()).or_else(|| {
                        v.mount_path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                    })
                })
                .unwrap_or_else(|| strings::VOLUME_UNKNOWN.to_owned());
            return Err(format!(
                "{}{label}{}",
                strings::VOLUME_OFFLINE_PREFIX,
                strings::VOLUME_OFFLINE_SUFFIX
            ));
        }
        if row.missing {
            return Err(strings::FILE_MISSING.to_owned());
        }
        let no_mmap =
            vol.is_some_and(|v| matches!(v.kind, VolumeKind::Removable | VolumeKind::Network));
        let card =
            vol.is_some_and(|v| v.is_card) || self.library.card_root_for(&row.path).is_some();
        Ok((no_mmap, card))
    }

    /// Katalog-Bild aus seiner Zeile oeffnen: Hinweis statt Oeffnen, wenn es
    /// nicht verfuegbar ist; sonst `open_inner` mit `image_id` und
    /// `load_edit` (Startzustand aus dem Katalog).
    fn open_catalog_row(&mut self, row: lumen_catalog::schema::ImageRow, origin: OpenOrigin) {
        let (no_mmap, card) = match self.availability(&row) {
            Ok(v) => v,
            Err(text) => {
                self.library_notice = Some(Banner::new(BannerKind::VolumeOffline, text, true));
                return;
            }
        };
        self.open_inner(row.path.clone(), origin, no_mmap, true);
        let req = self.library.next_req();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        s.image_id = Some(row.id);
        s.row_mtime_ns = Some(row.mtime_ns);
        s.row_focal_len = row.focal_len.map(f64::from);
        s.src_sig = Some(lumen_catalog::thumbs::src_sig_stat(row.size, row.mtime_ns));
        s.catalog_edit = CatalogEdit::Waiting(req);
        // Die Revision kommt mit `load_edit` (Writer, nach allen frueheren
        // `upsert_edit`).
        let path = s.path.clone();
        self.parked_revisions.remove(&row.id);
        self.catalog_photos
            .insert(path, CatalogPhoto { id: row.id, card });
        if let Some(port) = self.catalog.as_deref() {
            port.load_edit(row.id, req);
        }
    }

    /// Lose Datei: ihren Ordner in den Katalog aufnehmen (Banner-Knopf,
    /// A22). Liegt er auf einer Karte, erscheint der Hinweis in der
    /// Bibliothek.
    fn add_open_folder_to_catalog(&mut self) {
        let Some(dir) = self
            .session
            .as_ref()
            .and_then(|s| s.path.parent().map(Path::to_path_buf))
        else {
            return;
        };
        self.remove_banner(BannerKind::CatalogAddFolder);
        self.import_folder_path(dir, false);
        if self.library.dialog_open() {
            self.set_view(MainView::Library);
        }
    }

    fn open_inner(&mut self, path: PathBuf, origin: OpenOrigin, no_mmap: bool, katalog: bool) {
        // Ordner, Begleitdatei und Blaettern brauchen einen absoluten Pfad.
        let path = cli::absolute(path);
        // Bildwechsel 1: offener Schub wird ein Schritt. 2: weicht der Stand
        // ab, sofort ein Schreibauftrag, und zwar vor dem Lesen des neuen
        // Bildes (`lumen-io` ist geordnet, Review Focus 3).
        let now = self.clock.now();
        if let Some(d) = self.diag.as_mut() {
            d.on_open(now);
        }
        self.state.flush();
        self.note_edit(now);
        // Bildwechsel: Editor-Vorschaubild des bearbeiteten Bildes, solange
        // sein Proxy noch im Renderer liegt (N6 Task 20).
        self.request_editor_thumb();
        // Vordergrund-Decode beginnt: Hintergrund pausiert bis `Full`.
        self.thumbs.set_foreground_decode(true);
        if let Some(s) = &self.session
            && s.fingerprint.is_none()
            && !s.finished
            && self.autosave.get(&s.path).is_some()
        {
            self.hash_wait.push((s.generation, s.path.clone()));
        }
        if let Some(o) = self.autosave.switch_to(path.clone(), now) {
            self.send_write(o);
        }
        // Lose geoeffnet (Dialog, Ablegen, Kommandozeile, Ordner-Blaettern):
        // N3-Verhalten ohne Katalog-Bezug (A22), auch wenn das Foto frueher
        // aus der Bibliothek offen war. Kein `upsert_edit`, kein eigenes
        // Schreiben angemeldet: der Abgleich uebernimmt die `.lumen` als
        // externe Aenderung (N7 Task 10, Fix 2).
        if !katalog {
            self.catalog_photos.remove(&path);
        }
        self.sidecar_offer = None;
        self.foreign = None;
        // Oeffnen per Dialog, Ablegen oder Kommandozeile zeigt den Editor
        // (A22); lose Dateien haben keine Katalog-ID (Task 16 setzt sie).
        // Eine offene Lupe bzw. ein offener Vergleich schliesst dabei (ohne
        // Rueckweg in die alte Sitzung): `set_view` reiht sonst
        // `EnterEditor` ein, hier wird `view` direkt gesetzt (Abschluss-
        // Review R1).
        if origin != OpenOrigin::Nav {
            self.close_loupe_with(false, false);
            self.close_compare(false);
            self.view = MainView::Editor;
        }
        // Neue Sitzung: ihr Ladeweg (Proxy aus `lumen-prepare`) baut die
        // GPU-Mittel des Editors auf, solange nichts sie belegt; ein
        // abgegebenes `Full` gehoert der alten Sitzung.
        if self.loupe.is_none() && self.compare.is_none() {
            self.editor_gpu_released = false;
        }
        self.session_full_weak = None;
        self.session_full_hold = None;
        self.library_notice = None;
        self.catalog_nav = CatalogNav::default();
        self.generation += 1;
        let generation = self.generation;
        self.state.reset_for_new_image();
        // Ansicht zuruecksetzen (Spec „Ablauf je Bild“ 2): Zoom, Pipette und
        // Vergleich, `split_x` bleibt. Offene Readbacks gehoeren zum alten
        // Bild (`Renderer::clear` verwirft sie auf seiner Seite).
        self.view_ui.reset_for_new_image();
        self.readback_wanted = None;
        self.readback_pending = None;
        self.histogram = None;
        self.histogram_wait = false;
        self.drag = false;
        self.drag_denoise = false;
        self.noise = None;
        self.key_drag_until = None;
        self.before_dirty = false;
        self.last_render = None;
        self.geo_seen = None;
        self.crop_leaving = false;
        self.pan_klemmen = false;
        self.crop_focus = false;
        self.events.set_interacting(false);
        self.announcement.clear();
        self.image_rect = None;
        self.dirty = false;
        self.banners.retain(|b| !b.kind.per_image());
        self.displaced_error = None;
        // Lose Datei bei offenem Katalog: Aufnahme des Ordners anbieten (A22).
        if !katalog && self.catalog.is_some() && self.library.is_open() {
            let mut b = Banner::new(
                BannerKind::CatalogAddFolder,
                strings::CATALOG_ADD_FOLDER_NOTICE,
                true,
            );
            b.actions.push(BannerAction {
                label: strings::CATALOG_ADD_FOLDER,
                command: banner_cmd::CATALOG_ADD_FOLDER,
                test_id: ids::CATALOG_ADD_FOLDER,
            });
            self.set_banner(b);
        }
        let text = if is_raw_ext(&path) {
            strings::DECODING_RAW
        } else {
            strings::DECODING_IMAGE
        };
        self.set_banner(Banner::new(BannerKind::Decoding, text, false));
        let edge = self.proxy_edge();
        self.loader.request(path.clone(), generation, edge, no_mmap);
        self.io.send(IoJob::Load {
            generation,
            photo: path.clone(),
        });
        self.renderer_stale = true;
        if katalog {
            // Katalog-Bilder blaettern ueber die Ergebnisliste, nicht ueber
            // den Ordner (`FolderList` nur fuer lose Dateien).
            self.folder = FolderNav::default();
        } else {
            self.folder.open_due = None;
            self.folder.name = path.file_name().map(OsStr::to_os_string);
            let dir = path.parent().map(Path::to_path_buf);
            if dir != self.folder.dir {
                self.folder.dir = dir;
                self.folder.list = None;
                self.folder.unreadable = false;
                self.request_relist();
            } else if origin != OpenOrigin::Nav {
                self.request_relist();
            }
            self.folder.follow_name();
        }
        // Revision des alten Katalog-Bildes parken, solange sein Autosave
        // noch arbeitet oder ein eigener Stand unbestaetigt ist (unterwegs,
        // liegengeblieben; N7 Task 10, Task 11 R1): bis zur Bestaetigung.
        // Ueberholte eigene Staende gelten nur fuer die offene Sitzung (Task
        // 14 bietet sie dort an).
        if let Some(id) = self.session.as_ref().and_then(|s| s.image_id) {
            self.lost_own.remove(&id);
        }
        if let Some(old) = self.session.as_ref()
            && let Some(id) = old.image_id
            && (self
                .autosave
                .get(&old.path)
                .is_some_and(|e| e.has_pending_work())
                || self.upserts.contains_key(&id)
                || self.upsert_retry.contains_key(&id))
        {
            self.parked_revisions.insert(id, old.edit_revision);
        }
        self.session = Some(Session::new(generation, path, origin, edge));
    }

    fn request_relist(&mut self) {
        let Some(dir) = self.folder.dir.clone() else {
            return;
        };
        if self.folder.listing.as_ref() == Some(&dir) {
            return;
        }
        self.folder.listing = Some(dir.clone());
        self.io.send(IoJob::List(dir));
    }

    /// Blaettern (←/→): ohne Umbruch. `held`: die Position wandert sofort,
    /// geoeffnet wird 150 ms nach dem letzten Schritt; sonst sofort.
    pub fn navigate(&mut self, dir: NavDir, held: bool) {
        if self.catalog.is_some()
            && let Some(id) = self.session.as_ref().and_then(|s| s.image_id)
        {
            self.navigate_catalog(id, dir, held);
            return;
        }
        let now = self.clock.now();
        let (Some(list), Some(from)) = (&self.folder.list, self.folder.pos) else {
            return;
        };
        if self.folder.unreadable {
            return;
        }
        let ziel = if self.folder.exact {
            list.neighbour(from, dir)
        } else {
            match dir {
                NavDir::Next => (from < list.entries.len()).then_some(from),
                NavDir::Prev => from.checked_sub(1),
            }
        };
        let Some(t) = ziel else {
            return;
        };
        let path = list.entries[t].clone();
        self.folder.pos = Some(t);
        self.folder.exact = true;
        self.folder.name = path.file_name().map(OsStr::to_os_string);
        self.request_relist();
        if held {
            self.folder.open_due = Some(now.saturating_add(HELD_NAV_DELAY_MS));
        } else {
            self.open_with(path, OpenOrigin::Nav, false);
        }
    }

    /// Blaettern ueber die Ergebnisliste der Bibliothek (Quelle, Filter,
    /// Sortierung, Sticky), ohne Umbruch; fehlende und Offline-Bilder werden
    /// uebersprungen und angesagt (A65). Fehlen Zeilen im Cache, werden sie
    /// geholt und das Blaettern folgt, sobald sie da sind.
    fn navigate_catalog(&mut self, current: ImageId, dir: NavDir, held: bool) {
        let now = self.clock.now();
        let from = self.catalog_nav.held.map_or(current, |(t, _)| t);
        let Some(i) = self.library.index_of(from) else {
            return;
        };
        let ids = self.library.ids().to_vec();
        let mut skipped = 0usize;
        let mut j = i;
        let target = loop {
            let next = match dir {
                NavDir::Next => j.checked_add(1).filter(|k| *k < ids.len()),
                NavDir::Prev => j.checked_sub(1),
            };
            let Some(k) = next else {
                break None;
            };
            j = k;
            match self.library.rows.peek(ids[k]) {
                None => {
                    // Zeilen in Blaetterrichtung nachladen (eine Seite).
                    let page: Vec<ImageId> = match dir {
                        NavDir::Next => ids[k..]
                            .iter()
                            .take(crate::library::state::PAGE_IDS)
                            .copied()
                            .collect(),
                        NavDir::Prev => ids[..=k]
                            .iter()
                            .rev()
                            .take(crate::library::state::PAGE_IDS)
                            .copied()
                            .collect(),
                    };
                    if let Some(port) = self.catalog.as_deref() {
                        self.library.fetch_rows(port, page);
                    }
                    self.catalog_nav.retry = Some((dir, held, ids[k]));
                    return;
                }
                Some(r) if self.availability(r).is_err() => skipped += 1,
                Some(r) => break Some(r.clone()),
            }
        };
        self.catalog_nav.retry = None;
        // Kein oeffenbares Bild mehr in dieser Richtung: stehen bleiben.
        let Some(row) = target else {
            return;
        };
        if held {
            self.catalog_nav.held = Some((row.id, now.saturating_add(HELD_NAV_DELAY_MS)));
        } else {
            self.open_catalog_row(row, OpenOrigin::Nav);
        }
        if skipped > 0 {
            self.announce(nav_skipped_text(skipped));
        }
    }

    // ----- Frame-Logik -----

    /// Logik eines Frames (Ruling 16): Kanaele leeren, Verlauf ticken,
    /// rendern, Fristen bestellen.
    pub fn tick_logic(&mut self, ctx: &egui::Context) {
        let start = Instant::now();
        let now = self.clock.now();
        // Spec „Device lost“: in jedem `logic()` pruefen.
        if self.lost.is_none()
            && let Some(grund) = self.renderer.lost()
        {
            self.on_device_lost(ctx, &grund);
        }
        self.on_close_request(ctx, now);
        if !self.onboarding_checked {
            // Einmal: erster Start mit echten Nutzereinstellungen.
            self.onboarding_checked = true;
            // N11: ohne Katalog (`AwaitFolder`) immer mit Ordnerseite, auch
            // nach einem frueheren Onboarding (`done` bleibt dann).
            if self.await_folder {
                self.onboarding = Some(crate::ui::onboarding::OnboardingState::new(true));
            } else if self.onboarding_eligible && !self.settings.onboarding.done {
                self.onboarding = Some(crate::ui::onboarding::OnboardingState::default());
            }
        }
        if self.lost.is_some() {
            // Keine GPU-Arbeit mehr; Schliessen geht weiter.
            while let Some(r) = self.io.try_recv() {
                self.on_io(r, now);
            }
            self.poll_quit(ctx, now);
            return;
        }
        if self.state.tick(CoreMillis(now))
            && let Some(p) = self.session.as_ref().map(|s| s.path.clone())
        {
            let bild = self.opened_image(p);
            // Bibliothek: Zeile neu laden (Edit-Hash, `image-stale-{id}` bis
            // zum neuen Vorschaubild); lose Dateien ohne Wirkung.
            if let (Some(id), Some(port)) = (bild.id, self.catalog.as_deref()) {
                self.library.fetch_rows(port, vec![id]);
            }
            self.events.emit(AppEvent::EditChanged(bild));
        }
        self.events.tick(now);
        self.poll_move(ctx);
        self.poll_catalog(ctx, now);
        self.tick_marketplace(ctx);
        self.tick_update(ctx);
        self.run_preset_actions();
        self.run_batch_actions(now);
        self.tick_batch(now);
        if self.preset_dialog.is_some() && !self.has_presets() {
            self.close_preset_dialog();
        }
        self.poll_export();
        self.poll_publish_previews();
        self.tick_publish();
        self.tick_catalog_open(now);
        self.tick_loupe(ctx, now);
        // Nach Lupe und Export: Pause folgt ihrem Stand in diesem Frame.
        self.tick_sharp();
        self.note_edit(now);
        self.refresh_sidebar_model();
        if let Err(e) = self.settings_writer.tick() {
            eprintln!("{}{e}", strings::SETTINGS_WRITE_FAILED_PREFIX);
        }
        self.on_focus_events(ctx, now);
        self.take_dropped(ctx);
        while let Ok(r) = self.open_rx.try_recv() {
            self.on_open_ui(r);
        }
        while let Some(r) = self.io.try_recv() {
            self.on_io(r, now);
        }
        for e in self.loader.poll() {
            self.on_loader(e);
        }
        self.try_become_editable();
        // N7 Task 14: ruhende Sitzung neu laden, Neuladen nach einer Geste.
        self.tick_reload();
        // Export (N8): Dialog-Zeilen, wartende Stapel (volles Bild da?).
        self.tick_export_requests();
        if let Some(t) = self.folder.open_due
            && now >= t
        {
            self.folder.open_due = None;
            let ziel = self
                .folder
                .list
                .as_ref()
                .zip(self.folder.pos)
                .and_then(|(l, i)| l.entries.get(i).cloned());
            if let Some(p) = ziel {
                self.open_with(p, OpenOrigin::Nav, false);
            }
        }
        let mess_frame = self.diag_frame();
        self.note_edit(now);
        for o in self.autosave.due(now) {
            self.send_write(o);
        }
        self.flush_obsolete();
        self.check_rebuild(ctx, now);
        self.end_key_drag(ctx, now);
        let vor_render = Instant::now();
        self.render();
        let render_zeit = vor_render.elapsed();
        self.start_readback();
        self.request_suggestion();
        self.renderer.poll();
        self.take_gpu_results(now);
        self.tick_thumbs(ctx, now);
        self.diag_finish();
        self.poll_quit(ctx, now);
        self.update_title(ctx);
        self.schedule(ctx, now);
        if mess_frame {
            // `ui_cpu` ohne Render-Submit; `ui()` kommt dazu.
            self.diag_logic = Some(start.elapsed().saturating_sub(render_zeit));
            ctx.request_repaint();
        }
    }

    // ----- Presets und Smart-Suggestion (N7 Task 12) -----

    /// Preset-Dialog offen?
    pub fn preset_dialog_open(&self) -> bool {
        self.preset_dialog.is_some()
    }

    /// Zustand des offenen Preset-Dialogs (Tests).
    pub fn preset_dialog(&self) -> Option<&PresetDialog> {
        self.preset_dialog.as_ref()
    }

    /// Testhaken: Preset-Dialog veraendern (z. B. Fehlertext leeren).
    #[doc(hidden)]
    pub fn __preset_dialog_mut(&mut self) -> Option<&mut PresetDialog> {
        self.preset_dialog.as_mut()
    }

    /// Geladenes Preset der Editor-Sitzung (Web `loadedPresetId`).
    pub fn loaded_preset_id(&self) -> Option<PresetId> {
        self.session.as_ref().and_then(|s| s.loaded_preset_id)
    }

    fn set_loaded_preset(&mut self, id: Option<PresetId>) {
        if let Some(s) = self.session.as_mut() {
            s.loaded_preset_id = id;
        }
    }

    /// `builtin.presets.open`: oeffnet (Liste anfragen) bzw. schliesst den
    /// Dialog (Web `togglePresetDialog`).
    fn toggle_preset_dialog(&mut self) {
        let vom_knopf = std::mem::take(&mut self.preset_from_button);
        if self.preset_dialog.is_some() {
            self.close_preset_dialog();
            return;
        }
        if self.catalog.is_none() {
            return;
        }
        self.preset_return = vom_knopf.then_some(ids::EDITOR_PRESETS);
        let req = self.library.next_req();
        if let Some(port) = self.catalog.as_deref() {
            port.list_presets(req);
        }
        self.preset_dialog_serial += 1;
        let mut d = PresetDialog::new(req);
        d.serial = self.preset_dialog_serial;
        // Laeuft noch ein Auftrag eines frueheren Dialogs, bleiben die
        // Schreibknoepfe bis zu seiner Antwort aus.
        d.busy = self.preset_write.map(|w| w.req);
        self.preset_dialog = Some(d);
    }

    fn session_generation(&self) -> Option<u64> {
        self.session.as_ref().map(|s| s.generation)
    }

    /// Nimmt den Schreibauftrag `req` an sich (`None`, wenn er nicht der
    /// laufende ist) und gibt die Schreibknoepfe frei.
    fn take_preset_write(&mut self, req: u64) -> Option<PresetWrite> {
        let w = self.preset_write.filter(|w| w.req == req)?;
        self.preset_write = None;
        if let Some(d) = self.preset_dialog.as_mut()
            && d.busy == Some(req)
        {
            d.busy = None;
        }
        Some(w)
    }

    /// Gehoert der offene Dialog zu `w`?
    fn same_preset_dialog(&self, w: PresetWrite) -> bool {
        self.preset_dialog
            .as_ref()
            .is_some_and(|d| d.serial == w.dialog)
    }

    /// Schreibauftrag `req` merken (Generation, Dialog), Knoepfe aus. Nur
    /// nach erfolgreichem Senden (sonst kaeme nie eine Antwort und die
    /// Knoepfe blieben aus, Uebertrag Task 12). Ein YAML-Import bringt
    /// Generation und Dialog vom Ausloesen mit.
    fn begin_preset_write(&mut self, req: u64, import: Option<ProfileImport>) {
        let (generation, dialog) = match import {
            Some(i) => (i.generation, i.dialog.unwrap_or(0)),
            None => (
                self.session_generation(),
                self.preset_dialog.as_ref().map_or(0, |d| d.serial),
            ),
        };
        self.preset_write = Some(PresetWrite {
            req,
            generation,
            dialog,
            import: import.map(|i| i.editor),
        });
        if let Some(d) = self.preset_dialog.as_mut() {
            d.busy = Some(req);
            d.error = None;
        }
    }

    /// Liste neu anfragen; die angezeigte bleibt bis zur Antwort.
    fn relist_presets(&mut self) {
        if self.preset_dialog.is_none() {
            return;
        }
        let req = self.library.next_req();
        if let Some(port) = self.catalog.as_deref() {
            port.list_presets(req);
        }
        if let Some(d) = self.preset_dialog.as_mut() {
            d.list_req = Some(req);
        }
    }

    /// Erneutes `P` bei offenem Preset-Dialog schliesst ihn (Spec „Presets im
    /// Editor“). Die Taste laeuft wie ohne Dialog durch `key_action`
    /// (`BINDINGS` bleibt einzige Quelle); Texteingabe, Panel und
    /// Bestaetigung sperren weiter.
    fn preset_toggle_key(&mut self, raw: &mut egui::RawInput, kc: &KeyContext) {
        let Some(d) = self.preset_dialog.as_ref() else {
            return;
        };
        if kc.text_input || kc.popup_open || d.panel_open() {
            return;
        }
        let frei = KeyContext {
            overlay: Overlay::None,
            modal_open: false,
            ..*kc
        };
        let mut umschalten = false;
        // AltGr-Zeichen (AltGr+P = „þ“) sind kein `P` (Review R2 app-loupe).
        let fremd = input::fremdes_zeichen(&raw.events);
        let mut i = 0;
        raw.events.retain(|e| {
            let fremd = fremd.get(i).copied().unwrap_or(false);
            i += 1;
            match e {
                egui::Event::Key {
                    key,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } if !fremd => {
                    let ev = lumen_core::editor::keys::KeyEvent {
                        key: input::map_key(*key),
                        pressed: *pressed,
                        repeat: *repeat,
                        mods: input::mods_from(*modifiers),
                    };
                    if lumen_core::editor::keys::key_action(&ev, &frei) == Some(cmd::PRESETS_OPEN) {
                        umschalten = true;
                        false
                    } else {
                        true
                    }
                }
                _ => true,
            }
        });
        if umschalten {
            self.dispatch(cmd::PRESETS_OPEN);
        }
    }

    /// Antworten des Katalogs auf Preset-Auftraege (Ruling C-K16).
    fn on_preset_event(&mut self, e: CatalogEvent) {
        match e {
            CatalogEvent::PresetsListed { req, presets } => {
                self.on_batch_presets(req, &presets);
                // N9 Task 13: nach dem Zurueckziehen `remote_id` loeschen.
                {
                    let catalog = self.catalog.as_deref();
                    let library = &mut self.library;
                    let mut next_req = || library.next_req();
                    self.marketplace
                        .on_presets_listed(req, &presets, catalog, &mut next_req);
                }
                if let Some((r, genre, generation)) = self.suggest_req
                    && r == req
                {
                    self.suggest_req = None;
                    self.finish_suggestion(genre, generation, &presets);
                }
                if let Some((r, id)) = self.profile_export_list
                    && r == req
                {
                    self.profile_export_list = None;
                    match presets.iter().find(|p| p.id == id) {
                        Some(row) => {
                            let row = row.clone();
                            let dialog = self.preset_dialog.as_ref().map(|d| d.serial);
                            self.start_profile_export(&row, dialog);
                        }
                        None => self.preset_error(PresetDbError::NotFound.text().to_owned(), None),
                    }
                }
                if let Some(d) = self.preset_dialog.as_mut()
                    && d.list_req == Some(req)
                {
                    d.list_req = None;
                    d.set_rows(presets);
                    // M7.4: Auswahl aus „In Presets anzeigen“.
                    if let Some(id) = self.publish.select.take()
                        && d.row(id).is_some()
                    {
                        d.selected = Some(id);
                        d.scroll_to_selected = true;
                    }
                }
            }
            CatalogEvent::PresetCreated { req, preset } => {
                let Some(w) = self.take_preset_write(req) else {
                    return;
                };
                let id = preset.id;
                // Nur fuer das Bild, dessen Stand gespeichert wurde (ein
                // anderes Bild zeigte sonst „Ueberschreiben“ mit fremdem Stand);
                // ein Import aus der Bibliothek laedt nichts (Spec „YAML“).
                if w.import != Some(false)
                    && w.generation.is_some()
                    && w.generation == self.session_generation()
                {
                    self.set_loaded_preset(Some(id));
                }
                if let Some(editor) = w.import {
                    let text = format!(
                        "{}{}{}",
                        strings::PRESET_IMPORTED_PREFIX,
                        preset.name,
                        strings::PRESET_IMPORTED_SUFFIX
                    );
                    if editor {
                        self.announce(text);
                    } else {
                        self.library.announce(text);
                    }
                }
                let gleich = self.same_preset_dialog(w);
                if let Some(d) = self.preset_dialog.as_mut() {
                    if gleich {
                        d.error = None;
                        // Das Namensfeld gehoert zu „Speichern“, nicht zum Import.
                        if w.import.is_none() {
                            d.name.clear();
                        }
                    }
                    let mut rows = d.rows.take().unwrap_or_default();
                    rows.retain(|r| r.id != id);
                    rows.push(preset);
                    rows.sort_by(lumen_catalog::presets::order);
                    d.set_rows(rows);
                }
                self.relist_presets();
            }
            CatalogEvent::PresetChanged { req, preset } => {
                // N9 Task 13: Verknuepfung geloescht (Abgleich/Zurueckziehen).
                self.marketplace.on_preset_changed(req);
                // Zeile immer auffrischen (auch Abgleich/Veroeffentlichen,
                // Task 14), Fehlertext nur bei eigenem Schreibauftrag.
                let gleich = self
                    .take_preset_write(req)
                    .is_some_and(|w| self.same_preset_dialog(w));
                let Some(d) = self.preset_dialog.as_mut() else {
                    return;
                };
                if gleich {
                    d.error = None;
                }
                if let Some(rows) = d.rows.as_mut() {
                    for r in rows.iter_mut().filter(|r| r.id == preset.id) {
                        *r = preset.clone();
                    }
                }
            }
            CatalogEvent::PresetDeleted { req, id } => {
                let Some(w) = self.take_preset_write(req) else {
                    return;
                };
                if self.loaded_preset_id() == Some(id) {
                    self.set_loaded_preset(None);
                }
                let gleich = self.same_preset_dialog(w);
                let Some(d) = self.preset_dialog.as_mut() else {
                    return;
                };
                if let Some(rows) = d.rows.as_mut() {
                    rows.retain(|r| r.id != id);
                }
                if gleich {
                    d.confirm_delete = None;
                    d.focus = Some(preset_dialog::Focus::Title);
                }
            }
            CatalogEvent::PresetFailed { req, err } => {
                self.on_batch_preset_failed(req, err.text().to_owned());
                self.marketplace.on_presets_failed(req, &err);
                if let Some((r, _, _)) = self.suggest_req
                    && r == req
                {
                    self.suggest_req = None;
                    self.set_banner(Banner::error(err.text()));
                }
                if let Some(w) = self.take_preset_write(req) {
                    if self.same_preset_dialog(w)
                        && let Some(d) = self.preset_dialog.as_mut()
                    {
                        d.error = Some(err.text().to_owned());
                    } else {
                        // Dialog zu oder neuer Dialog: nicht still verwerfen,
                        // aber den neuen Dialog nicht faerben.
                        self.error_banner(err.text().to_owned());
                    }
                }
                if let Some((r, _)) = self.profile_export_list
                    && r == req
                {
                    self.profile_export_list = None;
                    self.error_banner(err.text().to_owned());
                }
                if let Some(d) = self.preset_dialog.as_mut()
                    && d.list_req == Some(req)
                {
                    d.list_req = None;
                    if d.rows.is_none() {
                        d.rows = Some(Vec::new());
                        d.list_failed = true;
                    }
                    d.error = Some(err.text().to_owned());
                }
            }
            _ => {}
        }
    }

    /// Body aus dem aktuellen Stand (Spec „Speichern“): Adjustments mit
    /// expliziter Prozessversion, Masken, Geometrie.
    fn current_preset_body(&self) -> PresetBody {
        let s = self.state.to_edit_state();
        let mut adjustments = s.adjustments;
        adjustments.process_version = Some(lumen_core::adjustments::normalize_process_version(
            adjustments.process_version,
        ));
        PresetBody {
            adjustments,
            masks: s.masks,
            geometry: Some(PresetGeometry {
                crop: s.crop,
                straighten_angle: s.straighten_angle,
                lens_correction: s.lens_correction,
                lens_profile_id: s.lens_profile_id,
                manual_lens_override: s.manual_lens_override,
            }),
        }
    }

    /// Zeichnet den Dialog; die Aktionen arbeitet `logic()` ab
    /// (`run_preset_actions`), `ui()` zeichnet nur.
    fn draw_preset_dialog(&mut self, ctx: &egui::Context) {
        let loaded = self.loaded_preset_id();
        let editable = self.editable();
        let Some(d) = self.preset_dialog.as_mut() else {
            return;
        };
        let serial = d.serial;
        let aktionen = preset_dialog::show(ctx, d, loaded, editable);
        let view = self.publish_form_view();
        if let Some(d) = self.preset_dialog.as_mut()
            && let Some(f) = d.publish.as_mut()
        {
            for a in crate::marketplace::publish::show(ctx, f, &view) {
                self.publish.actions.push((serial, a));
                ctx.request_repaint();
            }
        }
        if !aktionen.is_empty() {
            let generation = self.session_generation().unwrap_or(0);
            for a in aktionen {
                // Gleiche Aktion im selben Frame (Enter + Klick) nur einmal.
                if !self
                    .preset_actions
                    .iter()
                    .any(|(s, g, x)| *s == serial && *g == generation && *x == a)
                {
                    self.preset_actions.push((serial, generation, a));
                }
            }
            ctx.request_repaint();
        }
    }

    /// Arbeitet die gesammelten Aktionen ab; Aktionen eines geschlossenen
    /// Dialogs oder eines anderen Bildes verfallen.
    fn run_preset_actions(&mut self) {
        for (serial, generation, a) in std::mem::take(&mut self.preset_actions) {
            let offen = self
                .preset_dialog
                .as_ref()
                .is_some_and(|d| d.serial == serial);
            if !offen || self.session_generation().unwrap_or(0) != generation {
                continue;
            }
            self.on_preset_action(a);
        }
    }

    fn on_preset_action(&mut self, a: PresetAction) {
        let schreibt = matches!(
            a,
            PresetAction::Save
                | PresetAction::Update
                | PresetAction::ConfirmDelete(_)
                | PresetAction::Import
        );
        // Ein Schreibauftrag zur Zeit (die Knoepfe sind dann aus).
        if schreibt && self.preset_write.is_some() {
            return;
        }
        match a {
            PresetAction::Close => self.close_preset_dialog(),
            PresetAction::OpenPublish(id) => self.open_publish(id),
            PresetAction::ApplyConfirm => self.apply_preset_from_dialog(),
            PresetAction::Export(id) => {
                let Some(d) = self.preset_dialog.as_ref() else {
                    return;
                };
                let dialog = Some(d.serial);
                if let Some(row) = d.row(id).cloned() {
                    self.start_profile_export(&row, dialog);
                }
            }
            PresetAction::Import => {
                let dialog = self.preset_dialog.as_ref().map(|d| d.serial);
                self.start_profile_import(dialog);
            }
            PresetAction::ConfirmDelete(id) => {
                let req = self.library.next_req();
                let sent = self
                    .catalog
                    .as_deref()
                    .is_some_and(|port| port.delete_preset(id, req));
                self.after_preset_send(req, sent, None);
            }
            // Ohne bearbeitbares Bild sind die Knoepfe aus; doppelt
            // abgesichert, damit nie der Stand eines Vorschaubilds landet.
            PresetAction::Save | PresetAction::Update if !self.editable() => {}
            PresetAction::Save => {
                let name = self
                    .preset_dialog
                    .as_ref()
                    .map(|d| d.name.clone())
                    .unwrap_or_default();
                match validate_preset_name(&name) {
                    Err(e) => {
                        if let Some(d) = self.preset_dialog.as_mut() {
                            d.error = Some(e.to_string());
                        }
                    }
                    Ok(name) => {
                        let body = self.current_preset_body();
                        let req = self.library.next_req();
                        let sent = self.catalog.as_deref().is_some_and(|port| {
                            port.create_preset(name, body, PresetOrigin::Own, req)
                        });
                        self.after_preset_send(req, sent, None);
                    }
                }
            }
            PresetAction::Update => {
                let Some(id) = self.loaded_preset_id() else {
                    return;
                };
                let body = self.current_preset_body();
                let req = self.library.next_req();
                let sent = self
                    .catalog
                    .as_deref()
                    .is_some_and(|port| port.replace_preset_body(id, body, req));
                self.after_preset_send(req, sent, None);
            }
        }
    }

    /// Nach dem Absenden eines Preset-Auftrags: angenommen -> Auftrag
    /// merken (Knoepfe aus bis zur Antwort); nicht angenommen (Writer
    /// beendet) -> es kommt keine Antwort, also Banner statt haengender
    /// Knoepfe (Uebertrag Task 12).
    fn after_preset_send(&mut self, req: u64, sent: bool, import: Option<ProfileImport>) {
        if sent {
            self.begin_preset_write(req, import);
        } else {
            self.error_banner(PresetDbError::Busy.text().to_owned());
        }
    }

    /// Fehlerbanner: im Editor oben (`editor-error`), in der Bibliothek als
    /// Hinweis ueber dem Raster.
    fn error_banner(&mut self, text: String) {
        if self.view == MainView::Library {
            self.library_notice = Some(Banner::error(text));
        } else {
            self.set_banner(Banner::error(text));
        }
    }

    /// Fehler eines Preset-/YAML-Ablaufs: im Dialog `dialog`, wenn er noch
    /// offen ist, sonst als Banner (nie still verworfen).
    fn preset_error(&mut self, text: String, dialog: Option<u64>) {
        if let Some(d) = self.preset_dialog.as_mut()
            && dialog == Some(d.serial)
        {
            d.error = Some(text);
            return;
        }
        self.error_banner(text);
    }

    // ----- YAML-Profile (N7 Task 13, Spec „YAML“) -----

    /// Startordner der YAML-Dialoge merken (`[presets] last_dir`).
    fn remember_profile_dir(&mut self, p: &Path) {
        let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) else {
            return;
        };
        if self.settings.presets.last_dir.as_deref() != Some(dir) {
            let dir = dir.to_path_buf();
            self.update_settings(|s| s.presets.last_dir = Some(dir));
        }
    }

    /// Import: Dateiwahl auf einem Hilfs-Thread (`pick_profile`), dann
    /// Lesen und Pruefen auf `lumen-io`, dann `create_preset(origin =
    /// yaml)`. Laeuft schon ein Dialog oder ein Import, zaehlt der Aufruf
    /// nicht.
    fn start_profile_import(&mut self, dialog: Option<u64>) {
        if self.dialog_open || self.profile_import.is_some() || self.catalog.is_none() {
            return;
        }
        let import = ProfileImport {
            editor: self.view == MainView::Editor && self.session.is_some(),
            generation: self.session_generation(),
            dialog,
        };
        let start = self.settings.presets.last_dir.clone();
        let gestartet = match self.file_dialog.clone() {
            Some(d) => self.spawn_open_ui("lumen-dialog", move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    d.pick_profile(start)
                }));
                OpenUiResult::ProfilePick(r.unwrap_or(Err(DialogMissing)))
            }),
            None => false,
        };
        if !gestartet {
            self.dialog_missing();
            return;
        }
        self.dialog_open = true;
        self.profile_import = Some(import);
        if let Some(d) = self.preset_dialog.as_mut()
            && dialog == Some(d.serial)
        {
            d.error = None;
        }
    }

    fn on_profile_pick(&mut self, r: Result<Option<PathBuf>, DialogMissing>) {
        self.dialog_open = false;
        match r {
            Ok(Some(path)) => {
                self.remember_profile_dir(&path);
                // Thread weg: das Fehlerergebnis kommt ueber `try_recv`.
                self.io.send(IoJob::ReadProfile { path });
            }
            Ok(None) => self.profile_import = None,
            Err(DialogMissing) => {
                self.profile_import = None;
                self.dialog_missing();
            }
        }
    }

    /// Gelesenes Profil (oder fertiger Fehlertext) anlegen.
    fn on_profile_read(&mut self, result: Result<(String, PresetBody), String>) {
        let Some(import) = self.profile_import.take() else {
            return;
        };
        match result {
            Err(text) => self.preset_error(text, import.dialog),
            // Ein Schreibauftrag zur Zeit (Task 12).
            Ok(_) if self.preset_write.is_some() => {
                self.preset_error(PresetDbError::Busy.text().to_owned(), import.dialog);
            }
            Ok((name, body)) => {
                let req = self.library.next_req();
                let sent = self
                    .catalog
                    .as_deref()
                    .is_some_and(|port| port.create_preset(name, body, PresetOrigin::Yaml, req));
                self.after_preset_send(req, sent, Some(import));
            }
        }
    }

    /// Menue „Als YAML exportieren …“: das geladene Preset frisch aus dem
    /// Katalog holen (der Dialog kann zu sein), dann wie der Knopf.
    fn request_loaded_export(&mut self) {
        let Some(id) = self.loaded_preset_id() else {
            return;
        };
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        let req = self.library.next_req();
        port.list_presets(req);
        self.profile_export_list = Some((req, id));
    }

    /// Export: Text nach N1 (`serialize_profile_yaml`, byte-gleich zu TS)
    /// bzw. die Rohdaten einer beschaedigten oder neueren Zeile, Vorschlag
    /// `export_file_name`, Ziel per `save_profile` auf einem Hilfs-Thread.
    fn start_profile_export(&mut self, row: &PresetRow, dialog: Option<u64>) {
        if self.dialog_open {
            return;
        }
        let text = match &row.body {
            PresetBodyState::Ok(b) => serialize_profile_yaml(&ProfileFile {
                name: row.name.clone(),
                adjustments: b.adjustments.clone(),
                masks: b.masks.clone(),
                geometry: b.geometry.clone(),
            }),
            PresetBodyState::Damaged(roh) | PresetBodyState::Newer(roh) => roh.clone(),
        };
        let name = export_file_name(&row.name);
        let start = self.settings.presets.last_dir.clone();
        let gestartet = match self.file_dialog.clone() {
            Some(d) => self.spawn_open_ui("lumen-dialog", move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    d.save_profile(start, &name)
                }));
                OpenUiResult::ProfileSave {
                    result: r.unwrap_or(Err(DialogMissing)),
                    text,
                    dialog,
                }
            }),
            None => false,
        };
        if gestartet {
            self.dialog_open = true;
        } else {
            self.dialog_missing();
        }
    }

    fn on_profile_save(
        &mut self,
        r: Result<Option<PathBuf>, DialogMissing>,
        text: String,
        dialog: Option<u64>,
    ) {
        self.dialog_open = false;
        let path = match r {
            Ok(Some(p)) => p,
            Ok(None) => return,
            Err(DialogMissing) => {
                self.dialog_missing();
                return;
            }
        };
        // Nie auf eine Karte schreiben (A47), auch nicht ueber einen Symlink:
        // die Wurzeln (Bibliothek und Katalog) ohne Dateizugriff hier, das
        // kanonische Pruefen auf `lumen-io` (Abschluss-Review Nachlauf
        // app-data 7); der Ordner wird erst mit dem Ergebnis gemerkt.
        let mut card_roots = self.library.card_roots();
        if let Some(port) = self.catalog.as_deref() {
            card_roots.extend(port.card_guard_roots());
        }
        self.profile_writes.push((path.clone(), dialog));
        // Thread weg: das Fehlerergebnis kommt ueber `try_recv`.
        self.io.send(IoJob::WriteProfile {
            path,
            text,
            card_roots,
        });
    }

    /// Bestaetigtes Anwenden-Panel: `apply_profile_groups` (ein
    /// Undo-Schritt), Preset geladen, Ansage, Dialog zu.
    fn apply_preset_from_dialog(&mut self) {
        let Some(d) = self.preset_dialog.as_ref() else {
            return;
        };
        let Some((id, groups)) = d.apply.clone() else {
            return;
        };
        let Some(row) = d.row(id).cloned() else {
            return;
        };
        let PresetBodyState::Ok(body) = &row.body else {
            return;
        };
        if groups.is_empty() || !self.editable() {
            return;
        }
        let profil = profile_state(body);
        self.edit(|s, now| s.apply_profile_groups(&profil, &groups, now));
        self.set_loaded_preset(Some(id));
        self.announce(format!(
            "{}{}{}",
            strings::PRESET_APPLIED_PREFIX,
            row.name,
            strings::PRESET_APPLIED_SUFFIX
        ));
        self.close_preset_dialog();
    }

    /// Preset-Dialog schliessen (Esc, „Schließen“, Anwenden, `P`); der Fokus
    /// geht zurueck auf den Ausloeser: Knopf `editor-presets`, nach Taste
    /// bzw. Menue der Viewport (Spec „Dialoge“, Abschluss-Review R2
    /// app-data 2). Ausserhalb des Editors (Bild weg) wie in der Bibliothek.
    fn close_preset_dialog(&mut self) {
        if self.preset_dialog.take().is_none() {
            return;
        }
        let ziel = self.preset_return.take();
        if self.view != MainView::Editor {
            self.focus_library_fallback();
        } else if let Some(t) = ziel.filter(|_| self.has_presets()) {
            self.focus_wish = Some(t);
        } else {
            self.focus_viewport = true;
        }
    }

    /// Fokus in der Bibliothek, wenn der Ausloeser eines Dialogs nicht mehr
    /// bedienbar ist: aktive Kachel bzw. Zeile, sonst die Ueberschrift (wie
    /// beim Schliessen des Vergleichs).
    fn focus_library_fallback(&mut self) {
        match self.library.active() {
            Some(id) => {
                if let Some(i) = self.library.index_of(id)
                    && let Some(s) = self.library.scroll_to_show(i)
                {
                    self.library.request_scroll(s);
                }
                self.library.request_focus(id);
            }
            None => self
                .library
                .request_widget_focus(ids::LIBRARY_HEADING.to_owned()),
        }
    }

    /// Nach dem ersten fertigen Render des geoeffneten Bildes die
    /// entwickelte Ausgabe lesen (eigener Readback-Puffer, Spec
    /// „Smart-Suggestion im Editor“).
    fn request_suggestion(&mut self) {
        let bereit = self.render_ready()
            && !self.dirty
            && !self.state.bypass
            && !self.drag
            && matches!(self.last_render, Some((Target::Full, _)));
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if s.suggest != SuggestPhase::Waiting || !bereit {
            return;
        }
        if self.renderer.request_stats_readback(Target::Full) {
            s.suggest = SuggestPhase::Reading;
        }
    }

    /// Ausgabe zurueck: Statistik und Genre auf einem Kurzlaeufer-Thread.
    fn on_stats_readback(&mut self, r: Result<lumen_gpu::ReadbackData, RenderError>) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if s.suggest != SuggestPhase::Reading {
            return;
        }
        let Ok(daten) = r else {
            // Kein Vorschlag, kein Banner (der Vorschlag ist nur ein Hinweis).
            s.suggest = SuggestPhase::Done(None);
            return;
        };
        let focal = s
            .row_focal_len
            .or_else(|| s.meta.as_ref().and_then(|m| m.focal_len).map(f64::from));
        let generation = s.generation;
        s.suggest = SuggestPhase::Computing;
        let gestartet = self.spawn_open_ui("lumen-suggest", move || OpenUiResult::Suggestion {
            generation,
            genre: suggestion::genre_from_output(&daten, focal),
        });
        if !gestartet && let Some(s) = self.session.as_mut() {
            s.suggest = SuggestPhase::Done(None);
        }
    }

    /// Ergebnis des Kurzlaeufers; nur fuer die laufende Sitzung.
    fn on_suggestion(&mut self, generation: u64, genre: Option<Genre>) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if s.generation != generation || s.suggest != SuggestPhase::Computing {
            return;
        }
        s.suggest = SuggestPhase::Done(genre);
        if let Some(g) = genre {
            self.set_banner(suggestion::banner(g));
        }
    }

    /// „Anwenden“ im Vorschlags-Banner: Liste frisch anfragen (Web
    /// `api.listPresets()`), Antwort in `finish_suggestion`.
    fn apply_suggestion(&mut self) {
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let SuggestPhase::Done(Some(genre)) = s.suggest else {
            return;
        };
        let generation = s.generation;
        self.remove_banner(BannerKind::Suggestion);
        if self.catalog.is_none() {
            return;
        }
        let req = self.library.next_req();
        if let Some(port) = self.catalog.as_deref() {
            port.list_presets(req);
        }
        self.suggest_req = Some((req, genre, generation));
    }

    /// Preset des Genres anwenden (nur Adjustments, wie Web) oder Fehler.
    fn finish_suggestion(&mut self, genre: Genre, generation: u64, presets: &[PresetRow]) {
        if self.session.as_ref().map(|s| s.generation) != Some(generation) {
            return;
        }
        let Some(p) = suggestion::find_preset(presets, genre) else {
            self.set_banner(Banner::error(suggestion::missing_text(genre)));
            return;
        };
        let PresetBodyState::Ok(body) = &p.body else {
            return;
        };
        let id = p.id;
        self.apply_adjustments(&AdjustmentsInput::from(&body.adjustments));
        self.set_loaded_preset(Some(id));
    }

    // ----- Export (N8 Task 8) -----

    /// Startet einen Export-Stapel. Vorher wird ein ausstehender Autosave
    /// sofort ausgeloest (Spec „Quelle und Edit-State“) und die Wurzeln der
    /// erkannten Karten weitergereicht. `None` ohne Export-Thread oder ohne
    /// Bilder.
    pub fn start_export(
        &mut self,
        items: Vec<ExportItem>,
        opts: lumen_export::ExportOptions,
    ) -> Option<ExportJobId> {
        // Waehrend des Verschiebens ist der Katalog zu, danach folgt der
        // Neustart (Final-Review cross-1).
        if items.is_empty() || self.move_run.is_some() {
            return None;
        }
        let now = self.clock.now();
        if self.session.is_some() {
            self.state.flush();
            self.note_edit(now);
            self.autosave.on_focus_lost(now);
            for o in self.autosave.due(now) {
                self.send_write(o);
            }
        }
        let export = self.export.as_ref()?;
        export.set_card_roots(
            self.library
                .cards()
                .iter()
                .map(|c| c.root.clone())
                .collect(),
        );
        let total = items.len() as u64;
        let id = export.start(items, opts);
        self.export_jobs.started(id, total);
        Some(id)
    }

    /// Wurzeln der erkannten Karten (N6).
    fn card_roots(&self) -> Vec<PathBuf> {
        self.library
            .cards()
            .iter()
            .map(|c| c.root.clone())
            .collect()
    }

    /// Ausstehenden Autosave sofort ausloesen (wie Fokusverlust): danach
    /// gestellte `load_edit` sehen jedes damit geschickte `upsert_edit`
    /// (beide laufen ueber den Writer des Katalogs).
    fn flush_autosave_now(&mut self) {
        if self.session.is_none() {
            return;
        }
        let now = self.clock.now();
        self.state.flush();
        self.note_edit(now);
        self.autosave.on_focus_lost(now);
        for o in self.autosave.due(now) {
            self.send_write(o);
        }
    }

    /// Ist das Katalogbild offline (Volume nicht eingehaengt)?
    fn row_offline(&self, row: &lumen_catalog::schema::ImageRow) -> bool {
        self.library
            .volumes()
            .iter()
            .find(|v| v.id == row.volume_id)
            .map_or(row.offline, |v| !v.online)
    }

    /// `builtin.file.export` (Strg+E, Menue, Stapelleiste): Dialog oeffnen.
    /// Editor: das offene Bild; Bibliothek: die Auswahl, ohne Auswahl das
    /// aktive Bild (Spec N8 „Einstieg“).
    fn open_export_dialog(&mut self) {
        if self.export_request.is_some() || self.export.is_none() {
            return;
        }
        let ids = match self.view {
            MainView::Editor => {
                if self.stage() != Stage::Editable {
                    return;
                }
                None
            }
            MainView::Library => {
                let mut v: Vec<ImageId> = self
                    .library
                    .selection()
                    .ids()
                    .into_iter()
                    .map(ImageId)
                    .collect();
                if v.is_empty() {
                    v.extend(self.library.active());
                }
                if v.is_empty() {
                    return;
                }
                // Reihenfolge der Ergebnisliste.
                v.sort_by_key(|id| self.library.index_of(*id).unwrap_or(usize::MAX));
                Some(v)
            }
            MainView::Marketplace => return,
        };
        let count = ids.as_ref().map_or(1, Vec::len);
        let mut dialog = ExportDialog::new(&self.settings.export, count, 0);
        dialog.update_card_target(&self.card_roots());
        self.export_request = Some(ExportRequest { dialog, ids });
        self.tick_export_requests();
    }

    /// Aktion aus dem Export-Dialog (nur `logic()`/nach dem Zeichnen).
    pub fn on_export_dialog_action(&mut self, a: ExportDialogAction) {
        match a {
            ExportDialogAction::Cancel => self.export_request = None,
            ExportDialogAction::Confirm => self.confirm_export(),
            ExportDialogAction::PickFolder => self.start_export_folder_dialog(),
            a => {
                let roots = self.card_roots();
                let Some(req) = self.export_request.as_mut() else {
                    return;
                };
                let effect = req.dialog.apply(&a);
                req.dialog.update_card_target(&roots);
                if effect == export_dialog::Effect::PickFolder {
                    self.start_export_folder_dialog();
                }
            }
        }
    }

    /// Ordnerwahl „…“ des Export-Dialogs auf einem eigenen Thread.
    fn start_export_folder_dialog(&mut self) {
        if self.dialog_open {
            return;
        }
        let start = self
            .export_request
            .as_ref()
            .and_then(|r| r.dialog.folder.clone());
        let gestartet = match self.file_dialog.clone() {
            Some(d) => self.spawn_open_ui("lumen-dialog", move || {
                let r =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.pick_folder(start)));
                OpenUiResult::ExportFolder(r.unwrap_or(Err(DialogMissing)))
            }),
            None => false,
        };
        if gestartet {
            self.dialog_open = true;
        } else {
            self.dialog_missing();
        }
    }

    /// „Exportieren“: Werte nach `[export]`, Autosave sofort, dann den
    /// Stapel aufbauen. Das offene Bild nimmt seinen Stand im Speicher und
    /// wartet auf sein volles Bild; Katalogbilder holen ihren Stand per
    /// `load_edit` erst nach dem Flush; Offline-Bilder fallen weg.
    fn confirm_export(&mut self) {
        let Some(req) = self.export_request.take() else {
            return;
        };
        if !req.dialog.can_confirm() {
            self.export_request = Some(req);
            return;
        }
        let d = req.dialog;
        self.update_settings(|s| d.store(&mut s.export));
        self.flush_autosave_now();
        let offen = self
            .session
            .as_ref()
            .filter(|s| !matches!(s.stage, Stage::Failed | Stage::He | Stage::Empty))
            .map(|s| (s.generation, s.path.clone(), s.image_id));
        let entries = match req.ids {
            None => match offen {
                Some((generation, path, id)) => vec![PendingEntry::Live {
                    generation,
                    path,
                    id,
                    state: None,
                }],
                None => return,
            },
            Some(ids) => ids
                .into_iter()
                .map(|id| match &offen {
                    Some((generation, path, Some(o))) if *o == id => PendingEntry::Live {
                        generation: *generation,
                        path: path.clone(),
                        id: Some(id),
                        state: None,
                    },
                    _ => PendingEntry::Row(id),
                })
                .collect(),
        };
        let seq = self.export_pending_seq;
        self.export_pending_seq += 1;
        self.export_pending.push(PendingExport {
            seq,
            opts: d.opts,
            entries,
        });
        self.tick_export_requests();
    }

    /// Zeilen der Export-Anfrage (`EXPORT_ROWS_GENERATION`): fehlende IDs
    /// sind nicht mehr im Katalog.
    fn on_export_rows(&mut self, rows: Vec<lumen_catalog::schema::ImageRow>) {
        self.export_rows.failures = 0;
        let gefragt = self.export_rows.in_flight.take().unwrap_or_default();
        for r in rows {
            self.export_rows.rows.insert(r.id, r);
        }
        for id in gefragt {
            if !self.export_rows.rows.contains_key(&id) {
                self.export_rows.unknown.insert(id);
            }
        }
    }

    /// Export-Zeilenabruf gescheitert (z. B. `SQLITE_BUSY`): bis zu
    /// `EXPORT_ROWS_TRIES` Versuche, erst dann gelten die Bilder als nicht
    /// lieferbar (der Export meldet sie).
    fn on_export_rows_failed(&mut self) {
        self.export_rows.failures += 1;
        if self.export_rows.failures >= EXPORT_ROWS_TRIES {
            self.on_export_rows(Vec::new());
        } else {
            // Naechster `tick_export_requests` fragt erneut.
            self.export_rows.in_flight = None;
        }
    }

    /// Je Frame (`logic()`): Zeilen fuer Dialog und wartende Stapel holen,
    /// Offline-Zahl und Kartenpruefung des Dialogs, wartende Stapel
    /// weiterschalten und fertige starten.
    fn tick_export_requests(&mut self) {
        if self.export_request.is_none() && self.export_pending.is_empty() {
            self.export_rows = ExportRows::default();
            return;
        }
        // Gebrauchte Zeilen: Dialog-IDs und wartende `Row`-Eintraege.
        let mut wanted: Vec<ImageId> = Vec::new();
        if let Some(ids) = self.export_request.as_ref().and_then(|r| r.ids.as_ref()) {
            wanted.extend(ids.iter().copied());
        }
        for p in &self.export_pending {
            for e in &p.entries {
                match e {
                    PendingEntry::Row(id) => wanted.push(*id),
                    PendingEntry::Live { id: Some(id), .. } => wanted.push(*id),
                    _ => {}
                }
            }
        }
        let mut fehlt = Vec::new();
        for id in wanted {
            if self.export_rows.rows.contains_key(&id) || self.export_rows.unknown.contains(&id) {
                continue;
            }
            if let Some(r) = self.library.rows.peek(id) {
                self.export_rows.rows.insert(id, r.clone());
            } else if fehlt.len() < EXPORT_ROWS_BATCH && !fehlt.contains(&id) {
                fehlt.push(id);
            }
        }
        if self.export_rows.in_flight.is_none()
            && !fehlt.is_empty()
            && let Some(port) = self.catalog.as_deref()
        {
            port.fetch_rows(fehlt.clone(), EXPORT_ROWS_GENERATION);
            self.export_rows.in_flight = Some(fehlt);
        }
        // Dialog: Offline-Zahl und Kartenziel.
        let roots = self.card_roots();
        if let Some(ids) = self.export_request.as_ref().and_then(|r| r.ids.clone()) {
            let offen = self.session.as_ref().and_then(|s| s.image_id);
            let offline = ids
                .iter()
                .filter(|id| Some(**id) != offen)
                .filter_map(|id| self.export_rows.rows.get(id))
                .filter(|r| self.row_offline(r))
                .count();
            if let Some(req) = self.export_request.as_mut() {
                req.dialog.offline = offline;
            }
        }
        if let Some(req) = self.export_request.as_mut() {
            req.dialog.update_card_target(&roots);
        }
        self.advance_pending_exports();
    }

    /// Wartende Stapel weiterschalten; ein Stapel, dessen Bilder alle fertig
    /// oder uebersprungen sind, geht an den Export-Thread.
    fn advance_pending_exports(&mut self) {
        if self.export_pending.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.export_pending);
        let mut flushed = false;
        for p in &mut pending {
            for e in &mut p.entries {
                if let PendingEntry::Live {
                    generation,
                    path,
                    id,
                    state,
                } = e
                {
                    let gleich = self.session.as_ref().is_some_and(|s| {
                        s.generation == *generation
                            && !matches!(s.stage, Stage::Failed | Stage::He | Stage::Empty)
                    });
                    if gleich {
                        if let Some(item) = self.live_export_item() {
                            *e = PendingEntry::Ready(Box::new(item));
                            continue;
                        }
                        if self.stage() == Stage::Editable {
                            *state = Some(Box::new(self.state.to_edit_state()));
                        }
                        // Vollbild kommt nicht mehr (Neu-Decode gescheitert,
                        // Abschluss-Review R2 app-data 3): ueber die Datei.
                        if !self.session.as_ref().is_some_and(|s| s.full_lost) {
                            continue;
                        }
                    }
                    // Bild gewechselt oder gescheitert (bzw. Vollbild
                    // verloren): der zuletzt gesehene Stand im Speicher;
                    // ohne ihn Katalog- bzw. Dateiweg.
                    *e = match (state.take(), id) {
                        (Some(st), _) => PendingEntry::Ready(Box::new(ExportItem {
                            path: std::mem::take(path),
                            catalog: None,
                            live: None,
                            state: Some(st),
                        })),
                        (None, Some(id)) => PendingEntry::Row(*id),
                        (None, None) => {
                            PendingEntry::Ready(Box::new(ExportItem::file(std::mem::take(path))))
                        }
                    };
                }
                if let PendingEntry::Row(id) = e {
                    if self.export_rows.unknown.contains(id) {
                        *e = PendingEntry::Skip;
                        continue;
                    }
                    let Some(row) = self.export_rows.rows.get(id).cloned() else {
                        continue;
                    };
                    if self.row_offline(&row) {
                        *e = PendingEntry::Skip;
                        continue;
                    }
                    if self.catalog.is_none() {
                        *e = PendingEntry::Ready(Box::new(ExportItem::file(row.path)));
                        continue;
                    }
                    if !flushed {
                        // Reihenfolge: erst Autosave (upsert_edit), dann
                        // load_edit, sonst kaeme ein veralteter Stand.
                        self.flush_autosave_now();
                        flushed = true;
                    }
                    let req = self.library.next_req();
                    if let Some(port) = self.catalog.as_deref() {
                        port.load_edit(*id, req);
                    }
                    *e = PendingEntry::Edit {
                        req,
                        path: row.path,
                    };
                }
            }
        }
        let mut rest = Vec::new();
        for p in pending {
            let fertig = p
                .entries
                .iter()
                .all(|e| matches!(e, PendingEntry::Ready(_) | PendingEntry::Skip));
            if !fertig {
                rest.push(p);
                continue;
            }
            let items: Vec<ExportItem> = p
                .entries
                .into_iter()
                .filter_map(|e| match e {
                    PendingEntry::Ready(i) => Some(*i),
                    _ => None,
                })
                .collect();
            self.start_export(items, p.opts);
        }
        // Waehrend des Startens kann kein neuer Stapel entstehen.
        rest.append(&mut self.export_pending);
        self.export_pending = rest;
    }

    /// Offener Export-Dialog (Tests).
    pub fn export_dialog(&self) -> Option<&ExportDialog> {
        self.export_request.as_ref().map(|r| &r.dialog)
    }

    /// Zahl der bestaetigten, noch wartenden Exporte (Tests).
    pub fn export_waiting(&self) -> usize {
        self.export_pending.len()
    }

    /// Wartende Stapel fuer die Jobleiste: (Nummer, Bilder).
    fn export_waiting_bar(&self) -> Vec<(u64, u64)> {
        self.export_pending
            .iter()
            .map(|p| (p.seq, p.entries.len() as u64))
            .collect()
    }

    /// Wartenden Stapel verwerfen (Jobleiste „Abbrechen“); spaete Antworten
    /// auf seine `load_edit` finden ihn nicht mehr und verfallen.
    pub fn cancel_waiting_export(&mut self, seq: u64) {
        self.export_pending.retain(|p| p.seq != seq);
    }

    /// Offene Liste `export-errors` (Tests).
    pub fn export_result_open(&self) -> Option<ExportJobId> {
        self.export_result
    }

    /// Aktion der Ende-Meldung eines Exports in der Jobleiste.
    fn on_export_done(&mut self, job: ExportJobId, a: job_bar::DoneAction) {
        match a {
            job_bar::DoneAction::ShowList => self.export_result = Some(job),
            job_bar::DoneAction::OpenFolder => {
                let dir = self
                    .export_jobs
                    .get(job)
                    .and_then(|j| j.out_dirs.first().cloned());
                if let (Some(r), Some(d)) = (self.reveal.as_deref(), dir) {
                    r.reveal(&d);
                }
            }
            job_bar::DoneAction::Close => {
                if self.export_result == Some(job) {
                    self.export_result = None;
                }
                self.dismiss_export(job);
            }
        }
    }

    /// Zuletzt fertiger, nicht geschlossener Stapel (Ende-Meldung).
    fn export_done_job(&self) -> Option<&crate::export_worker::ExportJob> {
        self.export_jobs.jobs().iter().rev().find(|j| j.finished)
    }

    /// Bricht einen Stapel ab (Jobleiste).
    pub fn cancel_export(&mut self, job: ExportJobId) {
        if let Some(e) = &self.export {
            e.cancel(job);
        }
    }

    /// Stapel dieser Sitzung (Jobleiste, Fehlerliste).
    pub fn export_jobs(&self) -> &ExportJobs {
        &self.export_jobs
    }

    /// Meldung eines fertigen Stapels schliessen.
    pub fn dismiss_export(&mut self, job: ExportJobId) {
        self.export_jobs.dismiss(job);
    }

    /// Beenden wartet auf die Rueckfrage: (bearbeitet, gesamt) der offenen
    /// Stapel fuer „Export laeuft ({d} / {t}). Beenden bricht ihn ab.“
    /// Gesamt 0 = nur ein gesendetes Veroeffentlichen haelt auf
    /// ([`LumenApp::publish_sent`]).
    pub fn export_quit_question(&self) -> Option<(u64, u64)> {
        if !self.export_quit_ask {
            return None;
        }
        let (mut d, mut t) = self.export_jobs.open_progress().unwrap_or((0, 0));
        // Wartende Stapel zaehlen mit (0 bearbeitet), N8 I3.
        for p in &self.export_pending {
            t += p.entries.len() as u64;
        }
        d = d.min(t);
        Some((d, t))
    }

    /// Rueckfrage bestaetigt: alle offenen Stapel abbrechen und beenden.
    pub fn confirm_quit_export(&mut self) {
        self.export_quit_ask = false;
        self.export_quit_confirmed = true;
        let offen: Vec<ExportJobId> = self.export_jobs.open().map(|j| j.progress.job).collect();
        for id in offen {
            self.cancel_export(id);
        }
        self.export_pending.clear();
        // N11: die Schaerfe-Pruefung bricht mit ab (fertige Urteile sind
        // schon gespeichert).
        self.cancel_sharp();
        self.begin_quit();
    }

    /// Rueckfrage verneint: weiter exportieren, nicht beenden.
    pub fn keep_export_running(&mut self) {
        self.export_quit_ask = false;
    }

    /// Testhaken: Panik in `lumen-io` ausloesen.
    #[doc(hidden)]
    pub fn __io_panic(&mut self) {
        self.io.send(IoJob::__Panic);
    }

    /// Testhaken: `lumen-io` beenden (Pfad „Thread weg“: jeder weitere
    /// Auftrag bekommt sein Ersatzergebnis).
    #[doc(hidden)]
    pub fn __io_stop_thread(&mut self) {
        self.io.__stop_thread();
    }

    /// Testhaken: beliebigen Auftrag an `lumen-io` schicken (Review r1
    /// APPEDITOR-14: Thread mit einem haengenden Auftrag belegen).
    #[doc(hidden)]
    pub fn __io_send(&mut self, job: IoJob) -> bool {
        self.io.send(job)
    }

    /// Testhaken: Panik des Lade-Workers fuer das offene Bild melden
    /// (`LoaderEvent::PanicEnd` der aktuellen Generation).
    #[doc(hidden)]
    pub fn __loader_panic_end(&mut self) {
        if let Some(generation) = self.session.as_ref().map(|s| s.generation) {
            self.on_loader(LoaderEvent::PanicEnd { generation });
        }
    }

    /// Testhaken: das Vollbild der Sitzung abgeben und im Hintergrund neu
    /// dekodieren, wie nach einer Lupe, die es nicht mehr haelt (Abschluss-
    /// Review R2 app-data 3).
    #[doc(hidden)]
    pub fn __reload_full(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        drop(self.loader.take_full());
        s.full_available = false;
        let no_mmap = self.loader.last_no_mmap().unwrap_or(false);
        self.loader
            .reload_full(s.path.clone(), s.generation, no_mmap);
    }

    /// Testhaken: das offene Bild hat (wieder) kein Vollbild (Export-
    /// Rueckfall nach Bildwechsel, N8 Task 9). Hinterlaesst den Zustand wie
    /// `__reload_full`, nur ohne Neu-Decode: Vollbild abgegeben,
    /// `full_available` aus. Nur nach `full_available` aufrufen, sonst setzt
    /// ein spaetes `StageEvent::Full` das Vollbild wieder (N11 Task 1).
    #[doc(hidden)]
    pub fn __forget_full_image(&mut self) {
        const NOCH_NICHT: &str =
            "__forget_full_image: Vollbild noch nicht da, erst auf full_available warten";
        let s = self.session.as_mut().expect(NOCH_NICHT);
        assert!(s.full_available, "{NOCH_NICHT}");
        drop(self.loader.take_full());
        s.full_available = false;
    }

    /// Das offene Bild als Export-Eintrag: Stand im Speicher, volles Bild,
    /// volles Rauschmodell (falls schon da, sonst schaetzt der Export es auf
    /// dem vollen Bild). `None`, solange das volle Bild fehlt.
    pub fn live_export_item(&self) -> Option<ExportItem> {
        let s = self.session.as_ref()?;
        let full = self.loader.full_image(s.generation)?;
        let noise = self
            .noise
            .filter(|n| n.full && n.generation == s.generation)
            .map(|n| n.model);
        let meta = s.meta.clone().unwrap_or_default();
        Some(ExportItem {
            path: s.path.clone(),
            catalog: None,
            live: Some((self.state.to_edit_state(), full, noise, meta)),
            state: None,
        })
    }

    /// Ereignisse des Export-Threads abholen (nur aus `logic()`).
    fn poll_export(&mut self) {
        let Some(e) = &self.export else {
            return;
        };
        let mut fertig = false;
        for ev in e.poll() {
            fertig |= matches!(ev, crate::export_worker::ExportEvent::Finished { .. });
            self.export_jobs.on_event(ev);
        }
        // Eine Ende-Meldung zur Zeit (die neueste): aeltere fertige Stapel
        // schliessen, aber nur reine Erfolgsmeldungen. Meldungen mit Fehlern,
        // Hinweisen oder Abbruch bleiben und erscheinen nach dem Schliessen
        // der neueren (Review Minor 1); ebenso der Stapel mit offener Liste.
        if fertig {
            let fertige: Vec<ExportJobId> = self
                .export_jobs
                .jobs()
                .iter()
                .filter(|j| j.finished && !export_needs_attention(j))
                .map(|j| j.progress.job)
                .collect();
            let neuester = self
                .export_jobs
                .jobs()
                .iter()
                .rev()
                .find(|j| j.finished)
                .map(|j| j.progress.job);
            for id in fertige {
                if Some(id) != neuester && self.export_result != Some(id) {
                    self.export_jobs.dismiss(id);
                }
            }
        }
        self.resolve_quit_question();
    }

    /// Export und gesendetes Veroeffentlichen inzwischen fertig: die
    /// Rueckfrage beim Beenden erledigt sich.
    pub(crate) fn resolve_quit_question(&mut self) {
        if self.export_quit_ask
            && self.export_jobs.open_progress().is_none()
            && self.export_pending.is_empty()
            && !self.publish_sent()
            && !self.sharp_running()
        {
            self.export_quit_ask = false;
            self.begin_quit();
        }
    }

    // ----- Beenden und Grafikfehler -----

    /// Fenster-Schliessen (Titelleiste, Alt+F4): aufhalten und das Beenden
    /// starten, ausser es ist schon freigegeben oder die Fehlerseite steht.
    fn on_close_request(&mut self, ctx: &egui::Context, now: Millis) {
        if !ctx.input(|i| i.viewport().close_requested()) || !self.quit.hold_close() {
            return;
        }
        // Fehlerseite: alles ist schon geschrieben, das Fenster schliesst.
        if self.lost.is_some() {
            self.quit.close_now();
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        self.begin_quit_at(now);
    }

    /// Beenden starten (Menue „Beenden“, Fenster-Schliessen): Verlauf
    /// abschliessen, alle offenen Auftraege an `lumen-io`, Einstellungen
    /// sofort schreiben. Geschlossen wird in `poll_quit`.
    fn begin_quit(&mut self) {
        let now = self.clock.now();
        self.begin_quit_at(now);
    }

    fn begin_quit_at(&mut self, now: Millis) {
        // Verschieben laeuft (N11): Beenden bricht es ab, der alte Katalog
        // oeffnet wieder; erst danach laesst sich beenden.
        if self.move_run.is_some() {
            self.on_move_action(crate::ui::storage_move::MoveAction::Cancel);
            return;
        }
        // Laufender Export: erst fragen (Spec „Fortschritt, Abbruch,
        // Fehler“); die Rueckfrage zeichnet Task 9.
        if !self.export_quit_confirmed
            && *self.quit.phase() == crate::lifecycle::QuitPhase::Idle
            && (self.export.as_ref().is_some_and(|e| e.running())
                || !self.export_pending.is_empty()
                || self.publish_sent()
                || self.sharp_running())
        {
            self.export_quit_ask = true;
            return;
        }
        if !self.quit.start(now) {
            return;
        }
        self.help_open = false;
        self.about_open = false;
        self.onboarding = None;
        self.write_all_now();
        if let Err(e) = self.settings_writer.flush_now() {
            eprintln!("{}{e}", strings::SETTINGS_WRITE_FAILED_PREFIX);
        }
    }

    /// Stand des Beendens pruefen; fertig = `Close`.
    fn poll_quit(&mut self, ctx: &egui::Context, now: Millis) {
        if self.quit.deadline().is_none() {
            return;
        }
        let progress = self.autosave.quit_progress();
        // Antworten auf `upsert_edit` abwarten (Frist des Beendens; danach
        // uebernimmt der Abgleich beim naechsten Start die Dateien).
        if progress == QuitProgress::Done
            && !self.upserts.is_empty()
            && self.quit.deadline().is_some_and(|d| now < d)
        {
            return;
        }
        if self.quit.poll(&progress, now) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Grafikfehler (Spec „Device lost“): Begleitdateien blockierend
    /// schreiben (hoechstens 3 s), dann neu starten (hoechstens einmal je
    /// 60 s) oder die Fehlerseite zeigen.
    fn on_device_lost(&mut self, ctx: &egui::Context, grund: &str) {
        // Hintergrund-Renderer haelt an, seine Auftraege bleiben (Neubau mit
        // dem N3-Neustart).
        self.thumbs.device_lost();
        // Lupe zu, ihre Plaetze frei (N7 Task 4).
        self.loupe_device_lost();
        eprintln!(
            "{}{}{grund}{}",
            strings::DEVICE_LOST_RESTARTING,
            strings::DETAILS_PREFIX,
            strings::DETAILS_SUFFIX
        );
        let jetzt = unix_ms(SystemTime::now());
        let entscheidung = decide(self.restarted, self.restart_at, jetzt);
        self.help_open = false;
        self.about_open = false;
        self.write_blocking(Duration::from_millis(QUIT_WAIT_MS));
        if let Err(e) = self.settings_writer.flush_now() {
            eprintln!("{}{e}", strings::SETTINGS_WRITE_FAILED_PREFIX);
        }
        self.lost = Some(match entscheidung {
            RestartDecision::ErrorPage => LostPage::GaveUp(grund.to_owned()),
            RestartDecision::Restart { n } => {
                // Katalog vor dem Start der neuen Instanz schliessen: sie
                // traefe sonst auf die eigene Sperre (`OpenError::Locked`).
                // Dieser Prozess endet ohnehin.
                self.library = LibraryState::new();
                self.catalog = None;
                // Katalog-Kontext (Review r1): ein Katalog-Bild per ID statt
                // als lose Datei, die Bibliothek als Ansicht.
                let bibliothek = self.view == MainView::Library;
                let katalog_bild = self.session.as_ref().and_then(|s| s.image_id);
                let ansicht = crate::lifecycle::RestartView {
                    image_id: katalog_bild.filter(|_| !bibliothek).map(|i| i.0),
                    library: bibliothek,
                };
                let args: Vec<OsString> = self
                    .session
                    .iter()
                    .filter(|_| !bibliothek && katalog_bild.is_none())
                    .map(|s| s.path.clone().into_os_string())
                    .collect();
                match &self.restart_spawner {
                    Some(sp) => match sp.spawn(&args, &restart_env_with(n, jetzt, ansicht)) {
                        Ok(()) => LostPage::Restarting,
                        Err(e) => LostPage::NoRestart(format!("{grund}; {e}")),
                    },
                    None => LostPage::NoRestart(grund.to_owned()),
                }
            }
        });
        if let Some(p) = &self.lost
            && *p != LostPage::Restarting
        {
            eprintln!("{}", p.text());
        }
        if self.lost == Some(LostPage::Restarting) {
            // Alles geschrieben: ohne Rueckfrage schliessen.
            self.quit.close_now();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Alle offenen Auftraege ueber `lumen-io` schreiben und blockierend
    /// auf die Ergebnisse warten (hoechstens `limit`; auch auf ausstehende
    /// Fingerabdruecke). Andere Ladeereignisse werden verworfen: danach
    /// wird nur noch beendet.
    fn write_blocking(&mut self, limit: Duration) {
        let bis = Instant::now() + limit;
        self.write_all_now();
        loop {
            let now = self.clock.now();
            for e in self.loader.poll() {
                if matches!(
                    e,
                    LoaderEvent::FileSize { .. }
                        | LoaderEvent::Fingerprint { .. }
                        | LoaderEvent::Finished { .. }
                ) {
                    self.on_loader(e);
                }
            }
            for o in self.autosave.due(now) {
                self.send_write(o);
            }
            self.poll_upsert_answers();
            if !matches!(self.autosave.quit_progress(), QuitProgress::Waiting { .. })
                && self.upserts.is_empty()
            {
                return;
            }
            let rest = bis.saturating_duration_since(Instant::now());
            if rest.is_zero() {
                return;
            }
            if let Some(r) = self.io.recv_timeout(rest.min(Duration::from_millis(10))) {
                self.on_io(r, now);
            }
        }
    }

    /// Nur Antworten auf `upsert_edit` verarbeiten (blockierendes
    /// Schreiben); andere Katalog-Ereignisse werden gepuffert und danach in
    /// `poll_catalog` verarbeitet (Review N4).
    fn poll_upsert_answers(&mut self) {
        let Some(port) = self.catalog.as_deref() else {
            return;
        };
        for e in port.poll() {
            match e {
                CatalogEvent::EditStored {
                    req, id, revision, ..
                } => self.on_upsert_answer(id, req, UpsertReply::Stored(revision)),
                CatalogEvent::EditConflict {
                    req,
                    id,
                    current_revision,
                } => self.on_upsert_answer(id, req, UpsertReply::Conflict(current_revision)),
                CatalogEvent::EditFailed { req, id, .. } => {
                    self.on_upsert_answer(id, req, UpsertReply::Failed);
                }
                e => self.deferred_catalog.push(e),
            }
        }
    }

    /// Letztes Netz beim Ende des Prozesses (`App::on_exit`): auf laufende
    /// Auftraege warten (hoechstens 3 s), was dann noch offen ist synchron
    /// schreiben, Einstellungen ebenso. Liefert die Fehler.
    pub fn exit_sync(&mut self) -> Vec<io::Error> {
        self.write_blocking(Duration::from_millis(QUIT_WAIT_MS));
        let now = self.clock.now();
        let rest = if self.diag.is_some() {
            Vec::new()
        } else {
            self.autosave.on_quit(now)
        };
        let mut store = SidecarStore::new(self.data_dir.clone());
        write_pending_sync(rest, &mut store, &mut self.settings_writer)
    }

    // ----- Diagnose (`LUMEN_DIAG=frames`) -----

    /// Naechster Mess-Frame (vor dem Rendern): Frame-Set, Belichtung,
    /// Drag. `true`, wenn dieser `logic()` ein Mess-Frame ist.
    fn diag_frame(&mut self) -> bool {
        if !self.render_ready() || *self.quit.phase() != crate::lifecycle::QuitPhase::Idle {
            return false;
        }
        let Some(d) = self.diag.as_mut() else {
            return false;
        };
        if d.finished() {
            return false;
        }
        let schritt = match d.next_frame() {
            Ok(Some(s)) => s,
            Ok(None) => return false,
            Err(e) => {
                eprintln!("LUMEN_DIAG: {e}");
                return false;
            }
        };
        if schritt.apply_edit {
            // N4: N3-Zeiten merken, Fenster leeren, dann `FRAME_EDIT`.
            d.record_n3(self.renderer.timings());
            self.renderer.reset_timings();
        }
        if schritt.apply_set
            && let Some(set) = d.frame_set().cloned()
        {
            self.apply_adjustments(&AdjustmentsInput::from(&set));
        }
        if schritt.apply_edit {
            match crate::diag::frame_edit_parts() {
                Ok((g, masks)) => self.apply_geometry_and_masks(&g, &masks),
                Err(e) => eprintln!("LUMEN_DIAG: {e}"),
            }
        }
        self.set_adjustment(AdjustmentKey::Exposure, schritt.exposure);
        self.set_drag(schritt.drag);
        self.dirty = true;
        true
    }

    /// Nach dem letzten Mess-Frame (oder wenn das Bild nicht bearbeitbar
    /// wird): `lumen-diag.json` schreiben, Befunde auf stderr, beenden.
    fn diag_finish(&mut self) {
        let stage = self.stage();
        let Some(d) = self.diag.as_mut() else {
            return;
        };
        let gescheitert = matches!(stage, Stage::Failed | Stage::He);
        if d.finished() || !(d.frames_done() || gescheitert) {
            return;
        }
        let j = d.finish(self.renderer.timings(), &self.renderer.adapter());
        let ziel = d.mode.out.clone();
        match crate::diag::write_json(&ziel, &j) {
            Ok(()) => eprintln!("LUMEN_DIAG: {}", ziel.display()),
            Err(e) => eprintln!("LUMEN_DIAG: {}: {e}", ziel.display()),
        }
        for f in crate::diag::check(&j) {
            eprintln!("LUMEN_DIAG: {f}");
        }
        self.set_drag(false);
        self.begin_quit();
    }

    fn on_io(&mut self, r: IoResult, now: Millis) {
        match r {
            IoResult::List { dir, result } => self.on_list(dir, result),
            IoResult::Loaded {
                generation, loaded, ..
            } => {
                if let Some(s) = self.session.as_mut()
                    && s.generation == generation
                {
                    s.sidecar = Some(loaded);
                }
            }
            IoResult::Written { ticket, result, .. } => {
                // Katalog-Bild: Ergebnis der Datei an den Katalog (Signatur
                // bzw. `pending_writes`); ein Konflikt loest der Autosave.
                if let Some(mut t) = self.catalog_tickets.remove(&ticket)
                    && let Some(port) = self.catalog.as_deref()
                {
                    // Eine neuere Datei dieses Bildes macht aeltere, noch
                    // nicht gestempelte ungueltig (nur die zuletzt
                    // geschriebene Datei darf ihre Signatur bekommen).
                    if result.is_ok() {
                        self.catalog_tickets
                            .retain(|_, o| !(o.id == t.id && o.written.is_some()));
                        // Katalog-Stand nach dem Neuladen steht auf der
                        // Platte: der reine Datei-Auftrag ist erledigt.
                        if self
                            .sidecar_resync
                            .get(&t.id)
                            .is_some_and(|v| v.edit_hash == t.edit_hash)
                        {
                            self.sidecar_resync.remove(&t.id);
                        }
                    }
                    match &result {
                        // Stempeln nur fuer einen gespeicherten Stand (N7
                        // Task 10, Fix 1); sonst nach `EditStored` bzw. nie.
                        Ok(w) => match t.upsert {
                            UpsertAnswer::Stored(revision) => {
                                let version = EditVersion {
                                    revision,
                                    edit_hash: t.edit_hash,
                                };
                                port.sidecar_written(t.id, version, w.disk, t.saved_at)
                            }
                            UpsertAnswer::Never => {}
                            UpsertAnswer::Pending => {
                                t.written = Some(w.disk);
                                self.catalog_tickets.insert(ticket, t);
                            }
                        },
                        // Ungueltiger Stand: nicht als „ausstehend“ merken,
                        // eine Wiederholung scheitert immer wieder (CORE-2).
                        Err(
                            lumen_sidecar::WriteError::Conflict { .. }
                            | lumen_sidecar::WriteError::Invalid(_),
                        ) => {}
                        Err(_) => port.sidecar_failed(t.id),
                    }
                }
                if let Some((photo, outcome)) = self.autosave.on_write_result(ticket, result, now) {
                    // Geparkte Revision ohne offene Arbeit faellt weg.
                    if let Some(id) = self.catalog_photos.get(&photo).map(|cp| cp.id) {
                        self.unpark_if_idle(id);
                    }
                    self.on_write_outcome(&photo, outcome);
                }
            }
            IoResult::Rechecked { photo, loaded } => self.on_recheck(&photo, loaded, now),
            IoResult::PendingWritten { ticket, outcome } => {
                if let Some((id, version)) = self.pending_tickets.remove(&ticket)
                    && let Some(port) = self.catalog.as_deref()
                {
                    match outcome {
                        PendingOutcome::Written { disk, saved_at } => {
                            port.sidecar_written(id, version, disk, saved_at)
                        }
                        PendingOutcome::Failed => port.sidecar_failed(id),
                        PendingOutcome::Skipped => {}
                    }
                }
            }
            IoResult::Thumb { id, thumb } => self.on_thumb_encoded(id, thumb),
            IoResult::ProfileRead { result, .. } => self.on_profile_read(result),
            IoResult::ProfileWritten {
                path,
                result,
                dir_checked,
            } => {
                let dialog = match self.profile_writes.iter().position(|(p, _)| *p == path) {
                    Some(i) => self.profile_writes.remove(i).1,
                    None => None,
                };
                // Ein Kartenordner wird nie Startordner des naechsten
                // Dialogs (wie vor dem Verlegen der Pruefung), ein
                // ungepruefter (Ersatzergebnis ohne `lumen-io`) auch nicht.
                if dir_checked {
                    self.remember_profile_dir(&path);
                }
                if let Err(text) = result {
                    self.preset_error(text, dialog);
                }
            }
            IoResult::ObsoleteChecked {
                id,
                photo,
                sha256,
                outcome,
            } => self.on_obsolete_checked(id, photo, sha256, outcome),
            IoResult::Stat {
                id,
                size,
                sha,
                meta,
            } => {
                // Datei seit dem Lesen veraendert (andere Laenge): nichts.
                if let (Some((len, mtime_ns)), Some(port)) = (meta, self.catalog.as_deref())
                    && len == size
                {
                    port.take_fingerprint(id, size, mtime_ns, sha);
                }
            }
        }
    }

    fn on_list(&mut self, dir: PathBuf, result: io::Result<FolderList>) {
        if self.start_probe.as_ref() == Some(&dir) {
            self.start_probe = None;
            // Schon ein anderes Bild geoeffnet (Dialog, Drag & Drop): das gilt.
            if self.session.is_some() {
                return;
            }
            match result {
                Ok(list) => {
                    let erstes = list.entries.first().cloned();
                    self.folder.dir = Some(dir);
                    self.folder.list = Some(list);
                    self.folder.unreadable = false;
                    if let Some(p) = erstes {
                        self.open_with(p, OpenOrigin::Start, false);
                    }
                }
                // Kein Ordner: als Datei oeffnen (fehlt sie, meldet das
                // `lumen-open`).
                Err(_) => self.open_with(dir, OpenOrigin::Start, false),
            }
            return;
        }
        if self.folder.listing.as_ref() == Some(&dir) {
            self.folder.listing = None;
        }
        if self.folder.dir.as_ref() != Some(&dir) {
            return;
        }
        match result {
            Ok(list) => {
                self.folder.list = Some(list);
                self.folder.unreadable = false;
            }
            Err(_) => {
                self.folder.list = None;
                self.folder.unreadable = true;
            }
        }
        self.folder.follow_name();
    }

    fn current(&mut self, generation: u64) -> Option<&mut Session> {
        self.session.as_mut().filter(|s| s.generation == generation)
    }

    /// Erste Stufe des neuen Bildes: das alte Bild weg.
    fn clear_stale(&mut self) {
        if self.renderer_stale {
            self.renderer.clear();
            self.renderer_stale = false;
        }
    }

    /// Proxy in den Editor-Platz: aus `lumen-prepare` (N3) und beim
    /// Neuaufbau nach der Lupe (N7) derselbe Ablauf. Neuer Proxy = auch die
    /// Vorher-Seite neu (Spec „Vergleich“), der letzte Render gilt nicht mehr.
    /// `platz`: ueber `install_slot(Editor)` (Neuaufbau aus `lumen-loupe-prep`).
    fn install_editor_proxy(&mut self, generation: u64, value: R::Prepared, platz: bool) {
        let modell = value.noise();
        self.clear_stale();
        if platz {
            self.renderer.install_slot(RenderSlot::Editor, value);
        } else {
            self.renderer.install(value);
        }
        if let Some((g, m)) = modell {
            self.set_noise(g, m, false);
        }
        if let Some(s) = self.current(generation) {
            s.proxy_installed = true;
        }
        self.dirty = true;
        self.before_dirty = true;
        self.last_render = None;
    }

    fn on_loader(&mut self, e: LoaderEvent<R::Prepared>) {
        match e {
            LoaderEvent::Preview { .. } => {}
            LoaderEvent::Editable {
                generation,
                meta,
                format,
                proxy,
                ..
            } => {
                let raw = self.current(generation).map(|s| {
                    s.decoded = true;
                    s.meta = Some(meta.clone());
                    s.format = format;
                    s.proxy = Some(proxy);
                    is_raw_ext(&s.path)
                });
                let kamera = format!("{} {}", meta.make, meta.model);
                if raw == Some(true) && !kamera.trim().is_empty() {
                    self.set_banner(Banner::new(BannerKind::CameraInfo, kamera.trim(), false));
                }
            }
            LoaderEvent::Full { generation } => {
                if let Some(s) = self.current(generation) {
                    s.full_available = true;
                    s.full_lost = false;
                }
                // Kommt `Full` bei offener Lupe bzw. offenem Vergleich, gibt
                // die ruhende Sitzung es gleich wieder ab (Ruling A); zeigt
                // die Lupe dieses Bild, bekommt sie es (kein zweiter Decode).
                if self.loupe.is_some() || self.compare.is_some() {
                    self.loupe_on_session_full();
                }
            }
            LoaderEvent::FileSize { generation, size } => {
                if let Some(s) = self.current(generation) {
                    s.file_size = Some(size);
                }
            }
            LoaderEvent::Fingerprint {
                generation,
                fingerprint,
            } => self.on_fingerprint(generation, fingerprint),
            LoaderEvent::Finished { generation } => self.on_finished(generation),
            LoaderEvent::Failed { generation, error } => self.on_failed(generation, &error),
            LoaderEvent::PanicEnd { generation } => {
                if self.current(generation).is_some() {
                    self.fail(Some(strings::ERR_WORKER_PANIC.to_owned()));
                }
            }
            LoaderEvent::RefillFailed { generation, error } => {
                self.on_refill_failed(generation, error.as_ref());
            }
            LoaderEvent::Prepared {
                generation,
                kind,
                value,
            } => {
                if self.current(generation).is_none() {
                    return;
                }
                let modell = value.noise();
                if kind == PreparedKind::Noise {
                    // Volles Modell: kein `install`, das alte Bild bleibt,
                    // wie es ist (kein `clear_stale`).
                    if let Some((g, m)) = modell {
                        self.set_noise(g, m, true);
                    }
                    return;
                }
                if kind == PreparedKind::Proxy && self.editor_gpu_released {
                    // Die Lupe haelt die GPU-Mittel des Editors frei (N7):
                    // kein Proxy in den Editor; `rebuild_editor_gpu` baut ihn
                    // beim Zurueckwechseln in der dann gueltigen Kante.
                    if let Some((g, m)) = modell {
                        self.set_noise(g, m, false);
                    }
                    return;
                }
                if kind == PreparedKind::Proxy {
                    self.install_editor_proxy(generation, value, false);
                    return;
                }
                self.clear_stale();
                self.renderer.install(value);
                if let Some(s) = self.current(generation) {
                    s.preview_installed = true;
                    if s.stage == Stage::Opening {
                        s.stage = Stage::Preview;
                    }
                }
                self.remember_folder();
            }
            LoaderEvent::PrepareFailed {
                generation,
                kind,
                error,
            } => {
                if kind == PreparedKind::Noise {
                    // Kein Fehler des Bildes: das Proxy-Modell bleibt.
                    if self.current(generation).is_some() {
                        eprintln!("lumen-prepare: Rauschschaetzung: {}", error.text);
                    }
                    return;
                }
                let Some(s) = self.current(generation) else {
                    return;
                };
                // Ohne Proxy wird das Bild nicht bearbeitbar; eine Vorschau bleibt.
                if s.stage == Stage::Opening {
                    s.stage = Stage::Failed;
                }
                self.clear_stale();
                self.remove_banner(BannerKind::Decoding);
                self.set_banner(Banner::error(error.text));
            }
        }
    }

    fn on_failed(&mut self, generation: u64, error: &RawError) {
        let Some(s) = self.current(generation) else {
            return;
        };
        if let RawError::UnsupportedCompression(c) = error
            && c.is_high_efficiency()
        {
            s.stage = Stage::He;
            self.remember_folder();
            self.clear_stale();
            self.remove_banner(BannerKind::Decoding);
            self.set_banner(Banner::new(BannerKind::He, strings::HE_NOTICE, false));
            return;
        }
        let fehlt = matches!(error, RawError::Io(e) if e.kind() == io::ErrorKind::NotFound);
        let (origin, pfad, katalog) =
            (s.origin, s.path.display().to_string(), s.image_id.is_some());
        let text = if fehlt && origin == OpenOrigin::Nav {
            if !katalog {
                self.request_relist();
            }
            Some(format!("{}{pfad}", strings::ERR_FILE_GONE_PREFIX))
        } else if fehlt {
            Some(format!("{}{pfad}", strings::ERR_FILE_NOT_FOUND_PREFIX))
        } else {
            raw_error_text(error)
        };
        self.fail(text);
    }

    /// Neu-Decode des Vollbilds gescheitert (Abschluss-Review R2 app-data
    /// 3): Hinweis im Editor; Bearbeiten geht weiter (Proxy), ein wartender
    /// bzw. spaeterer Export des offenen Bildes liest die Datei selbst.
    fn on_refill_failed(&mut self, generation: u64, error: Option<&RawError>) {
        let Some(s) = self.current(generation) else {
            return;
        };
        s.full_lost = true;
        let ursache = error
            .and_then(raw_error_text)
            .unwrap_or_else(|| strings::ERR_WORKER_PANIC.to_owned());
        self.set_banner(Banner::error(format!(
            "{}{ursache}",
            strings::ERR_FULL_RELOAD_PREFIX
        )));
        self.advance_pending_exports();
    }

    /// Bild gescheitert: Fehlerbanner, eine gezeigte Vorschau bleibt.
    fn fail(&mut self, text: Option<String>) {
        // Schon bearbeitbar (Fehler/Panik nach `Editable`): Bearbeitung und
        // Autosave bleiben, nur der Hinweis kommt.
        if let Some(s) = self.session.as_mut()
            && s.stage != Stage::Editable
        {
            s.stage = Stage::Failed;
        }
        self.clear_stale();
        self.remove_banner(BannerKind::Decoding);
        if let Some(t) = text {
            self.set_banner(Banner::error(t));
        }
    }

    /// Bearbeitbar, sobald Proxy hochgeladen und Begleitdatei gelesen sind
    /// (Spec „Ablauf je Bild“ 5). Wendet den gelesenen Stand an.
    fn try_become_editable(&mut self) {
        let katalog_offen = self.library.is_open();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        // Katalog nicht (mehr) offen: keine Antwort auf `load_edit` zu
        // erwarten, Startzustand wie ohne Zeile.
        if !katalog_offen && matches!(s.catalog_edit, CatalogEdit::Waiting(_)) {
            s.catalog_edit = CatalogEdit::Loaded {
                state: None,
                sidecar: None,
            };
            s.edit_revision = 0;
        }
        if !s.ready_for_editing() {
            return;
        }
        s.stage = Stage::Editable;
        let path = s.path.clone();
        if let Some(d) = self.diag.as_mut() {
            d.on_editable(self.clock.now());
        }
        self.remember_folder();
        // Profil-Automatik (Spec „Objektivkorrektur“): Standard-Stand fuer
        // alle Faelle ohne passende Begleitdatei, vor `autosave.loaded`.
        let standard = self.default_state_for_open_image();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let file_size = s.file_size;
        let name = s.file_name();
        let (fingerprint, finished) = (s.fingerprint, s.finished);
        let info = s
            .sidecar
            .as_ref()
            .map(|l| LoadInfo::of(l, file_size))
            .unwrap_or(LoadInfo {
                kind: crate::autosave::LoadKind::Missing,
                disk: None,
                size: file_size,
            });
        // Katalog-Bild mit Bearbeitungszeile: deren Stand ist der Start (der
        // Katalog ist zur Laufzeit die Quelle, Spec „Begleitdatei und
        // Katalog“); die Begleitdatei laeuft danach wie in N3 (Banner,
        // Konflikt, Fingerabdruck) mit Signaturpruefung gegen die gemerkte
        // Signatur, ihr Stand gilt nur ohne Zeile. Regel geteilt mit dem
        // Export (`start_state`).
        let (katalog_stand, katalog_sig) = match &s.catalog_edit {
            CatalogEdit::Loaded {
                state: Some(st),
                sidecar,
                ..
            } => (Some((**st).clone()), sidecar.clone()),
            _ => (None, None),
        };
        let (start, hint) = crate::start_state::start_state(
            katalog_stand.as_ref(),
            katalog_sig.as_ref(),
            s.sidecar.as_ref(),
            file_size,
            standard,
        );
        let datei_stand = match &s.sidecar {
            Some(Loaded::Ok { file, .. }) => Some(file.edit_state.clone()),
            _ => None,
        };
        use crate::start_state::StartHint;
        let banner = match hint {
            StartHint::None => None,
            StartHint::SidecarForeign => {
                // Die Sitzung (Katalog-Stand) gewinnt, die Datei bleibt
                // uebernehmbar (Review Task 16).
                self.foreign = datei_stand;
                Some(foreign_banner())
            }
            StartHint::SidecarOtherImage => {
                self.sidecar_offer = datei_stand;
                Some(other_image_banner())
            }
            StartHint::SidecarNewer => Some(Banner::new(
                BannerKind::Sidecar,
                strings::SIDECAR_NEWER,
                false,
            )),
            StartHint::SidecarBroken => Some(Banner::new(
                BannerKind::Sidecar,
                format!(
                    "{}{name}{}",
                    strings::SIDECAR_CORRUPT_PREFIX,
                    strings::SIDECAR_CORRUPT_SUFFIX
                ),
                true,
            )),
            StartHint::SidecarUnreadable => Some(Banner::new(
                BannerKind::Sidecar,
                strings::SIDECAR_UNREADABLE,
                false,
            )),
        };
        self.state.apply_edit_state(start);
        // Ein noch nicht geschriebener Stand dieses Bildes (erneut geoeffnet)
        // gilt vor dem gelesenen.
        if let Some(eigen) = self
            .autosave
            .loaded(&path, info, &self.state.to_edit_state())
        {
            self.state.apply_edit_state(eigen);
        }
        // Karten-Volume (auch lose Datei von der Karte): nie neben das Foto
        // schreiben, immer der Ausweichordner (A47).
        let karte = self.catalog_photos.get(&path).is_some_and(|c| c.card)
            || self.library.card_root_for(&path).is_some();
        if let Some(e) = self.autosave.open_entry() {
            e.set_fallback_only(karte);
        }
        self.remove_banner(BannerKind::Decoding);
        if let Some(b) = banner {
            self.set_banner(b);
        }
        self.dirty = true;
        let bild = self.opened_image(path);
        self.events.emit(AppEvent::ImageOpened(bild));
        if let Some(fp) = fingerprint {
            self.check_fingerprint(fp);
        } else if finished && let Some(e) = self.autosave.open_entry() {
            e.on_hash_missing();
        }
        // N7 Task 14: beim Oeffnen verworfener eigener Stand als Undo-Schritt.
        self.offer_lost_own();
    }

    // ----- Autosave -----

    // ----- Vorschaubilder (N6 Task 20) -----

    /// Editor-Vorschaubild des offenen Katalog-Bildes beauftragen, wenn
    /// seit dem letzten eine Edit-Aenderung kam und der Stand neu ist:
    /// `render_uncached` auf dem UI-`Developer` (Editor-Caches unberuehrt),
    /// lange Kante min(1600, Proxy-Kante), Readback in `logic()`.
    fn request_editor_thumb(&mut self) {
        if self.thumbs.editor_changed().is_none() {
            return;
        }
        let Some((id, src_sig)) = self
            .session
            .as_ref()
            .filter(|s| s.proxy_installed)
            .and_then(|s| s.image_id.zip(s.src_sig))
        else {
            self.thumbs.editor_started(None);
            return;
        };
        let stand = self.state.to_edit_state();
        let hash = lumen_catalog::edit_hash::edit_hash(&stand);
        if self.thumbs.editor_already(id, hash) {
            return;
        }
        let p = params_for_state(&stand, self.current_noise());
        match self
            .renderer
            .request_thumb(&p, lumen_gpu::thumb::THUMB_RENDER_EDGE)
        {
            Ok(()) => self.thumbs.editor_started(Some(EditorThumbReq {
                id,
                src_sig,
                edit_hash: hash,
            })),
            Err(e) => {
                eprintln!("lumen: Editor-Vorschaubild: {e}");
                self.thumbs.editor_started(None);
            }
        }
    }

    /// Je `logic()`: Vordergrund-Decode und Frame-Zeiten an den Scheduler,
    /// sichtbare Bilder zuerst, fertige Vorschaubilder an `lumen-io`,
    /// Editor-Vorschaubild nach `EDITOR_THUMB_QUIET_MS` Ruhe (nie waehrend
    /// eines Zugs oder einer Geste).
    fn tick_thumbs(&mut self, ctx: &egui::Context, now: Millis) {
        let decodiert = self.session.as_ref().is_some_and(|s| {
            !s.full_available && !s.finished && !matches!(s.stage, Stage::Failed | Stage::Empty)
        });
        // Lupen-Decode des aktuellen Bildes zaehlt wie der Editor (N7 Task 5).
        self.thumbs
            .set_foreground_decode(decodiert || self.loupe_foreground_decode());
        let frames = self.renderer.drain_frame_ms();
        let editor_aktiv = self.view == MainView::Editor && self.editable();
        self.thumbs.note_frames(&frames, editor_aktiv, now);
        if self.library.is_open() {
            let sichtbar = self.library.visible().to_vec();
            self.thumbs.prioritize(&sichtbar);
        }
        for (id, raw) in self.thumbs.take_outputs() {
            self.io.send(IoJob::EncodeThumb { id, raw });
        }
        if self.thumbs.editor_pending()
            && let Some((w, h, px)) = self.renderer.poll_thumb()
            && let Some((id, raw)) = self.thumbs.editor_finished(w, h, px)
        {
            self.io.send(IoJob::EncodeThumb { id, raw });
        }
        if self.thumbs.editor_pending() {
            ctx.request_repaint();
        }
        if let Some(rest) = self.thumbs.editor_quiet_rest(now) {
            let gesperrt = self.drag || self.events.interacting() || self.view != MainView::Editor;
            if rest == 0 && !gesperrt {
                self.request_editor_thumb();
            } else if rest > 0 {
                ctx.request_repaint_after(Duration::from_millis(rest));
            }
        }
    }

    /// `lumen-io` hat ein Vorschaubild kodiert: an den Katalog.
    fn on_thumb_encoded(&mut self, id: ImageId, thumb: Option<lumen_catalog::RenderedThumb>) {
        match (thumb, self.catalog.as_deref()) {
            (Some(t), Some(port)) => port.store_thumb(id, t),
            (None, _) => eprintln!("lumen: Vorschaubild {} nicht kodierbar", id.0),
            _ => {}
        }
    }

    /// Reicht einen geaenderten Stand an den Autosave des offenen Bildes.
    fn note_edit(&mut self, now: Millis) {
        if !std::mem::take(&mut self.edited) || !self.editable() {
            return;
        }
        // N6 Task 20: jede Edit-Aenderung pausiert den Hintergrund; ein
        // Katalog-Bild bekommt danach ein Editor-Vorschaubild (nicht in der
        // Diagnose, die kuenstlich bearbeitet).
        let katalog = self.session.as_ref().is_some_and(|s| s.image_id.is_some());
        self.thumbs
            .on_edit_change(now, katalog && self.diag.is_none());
        // Die Diagnose bearbeitet kuenstlich und schreibt nie.
        if self.diag.is_some() {
            return;
        }
        let s = self.state.to_edit_state();
        if let Some(e) = self.autosave.open_entry() {
            e.on_change(&s, now);
        }
    }

    /// Auftrag an `lumen-io`; `savedAt` = jetzt (beim Einreihen). Katalog-
    /// Bild (N6): das eigene Schreiben anmelden (Pfad, Laenge, SHA-256, A61),
    /// `upsert_edit` einreihen (N7: eins je Bild unterwegs), dann die Datei.
    fn send_write(&mut self, o: WriteOrder) {
        // Ein Zeitpunkt fuer `savedAt` der Datei und `at_ms` des Katalogs.
        let entstanden = SystemTime::now();
        let file = o.to_file_at(entstanden);
        if let Some(cp) = self.catalog_photos.get(&o.photo).copied()
            && let Some(port) = self.catalog.as_deref()
        {
            // Im Ausweichordner (Karte) beobachtet kein Watcher.
            if !o.fallback_only {
                let (len, sha) = beside_signature(&file);
                port.own_writes().announce(
                    lumen_sidecar::beside_path(&o.photo),
                    len,
                    sha,
                    crate::io_worker::unix_ms(),
                );
            }
            let edit_hash = lumen_catalog::edit_hash::edit_hash(&o.edit_state);
            // Katalog-Stand nach dem Neuladen (`apply_reload`): nur die
            // Datei, gestempelt mit dessen Revision; ein anderer Stand ist
            // eine eigene Aenderung und geht normal ueber `upsert_edit`.
            let resync = match self.sidecar_resync.get(&cp.id) {
                Some(v) if v.edit_hash == edit_hash => Some(v.revision),
                Some(_) => {
                    self.sidecar_resync.remove(&cp.id);
                    None
                }
                None => None,
            };
            self.catalog_tickets.insert(
                o.ticket,
                CatalogTicket {
                    id: cp.id,
                    saved_at: file.saved_at.clone(),
                    edit_hash,
                    upsert: resync.map_or(UpsertAnswer::Pending, UpsertAnswer::Stored),
                    written: None,
                },
            );
            // Die Datei geht sofort raus, das `upsert_edit` hoechstens eins
            // je Bild (Fix 1); gestempelt wird erst nach `EditStored`.
            if resync.is_none() {
                self.queue_upsert(
                    cp.id,
                    PendingUpsert {
                        state: Box::new(o.edit_state.clone()),
                        at_ms: i64::try_from(unix_ms(entstanden)).unwrap_or(i64::MAX),
                        ticket: o.ticket,
                        base: None,
                    },
                );
            }
        }
        self.io.send(IoJob::Write {
            photo: o.photo,
            file,
            expected: o.expected,
            backup_first: o.backup_first,
            fallback_only: o.fallback_only,
            ticket: o.ticket,
        });
    }

    /// Alle offenen Auftraege sofort (Beenden, Grafikfehler); offene Fragen
    /// gelten als „Trotzdem behalten“. Liefert die Zahl der Auftraege.
    /// Liegengebliebene Katalog-Staende (Writer-Fehler) gehen noch einmal
    /// raus; das Warten auf `upsert_edit` (Frist des Beendens) gilt auch
    /// ihnen (Abschluss-Review Nachlauf app-data 5). Scheitern sie wieder,
    /// bleibt es bei diesem einen Versuch.
    pub fn write_all_now(&mut self) -> usize {
        let now = self.clock.now();
        self.state.flush();
        self.note_edit(now);
        self.retry_upserts();
        let orders = self.autosave.on_quit(now);
        let n = orders.len();
        for o in orders {
            self.send_write(o);
        }
        n
    }

    fn on_focus_events(&mut self, ctx: &egui::Context, now: Millis) {
        let wechsel: Vec<bool> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::WindowFocused(f) => Some(*f),
                    _ => None,
                })
                .collect()
        });
        for fokus in wechsel {
            if fokus {
                // Spec „Watcher und Abgleich“: Abgleich beim Zurueckkehren
                // (Katalog entscheidet: Wurzeln ohne gesunden Watcher,
                // hoechstens alle 60 s; liegengebliebene Schreibvorgaenge).
                if let Some(port) = self.catalog.as_deref() {
                    port.reconcile(lumen_catalog::ReconcileReason::Focus);
                }
                // Liegengebliebene Katalog-Staende erneut senden (Review N1).
                self.retry_upserts();
                // Spec „Konflikt“: beim Zurueckkehren des Fokus pruefen.
                if self.editable()
                    && let Some(s) = &self.session
                {
                    self.io.send(IoJob::Recheck(s.path.clone()));
                }
            } else {
                // Fokusverlust: Bypass los (Spec „Bypass“), sofort schreiben.
                self.set_bypass(false);
                self.state.flush();
                self.autosave.on_focus_lost(now);
            }
        }
    }

    fn on_fingerprint(&mut self, generation: u64, fp: Fingerprint) {
        if let Some(i) = self.hash_wait.iter().position(|(g, _)| *g == generation) {
            let (_, photo) = self.hash_wait.swap_remove(i);
            // Dasselbe Bild ist wieder offen: dessen eigene Ladung liefert
            // den Fingerabdruck und laeuft ueber `check_fingerprint` (Banner).
            // Hier verbraucht, bliebe eine Frage ohne Banner offen.
            if self.reopened(&photo) {
                return;
            }
            if let Some(e) = self.autosave.entry(&photo) {
                let geaendert = e.unsaved();
                e.on_fingerprint(fp, geaendert);
            }
            return;
        }
        let Some(s) = self.current(generation) else {
            return;
        };
        s.fingerprint = Some(fp);
        let editable = s.stage == Stage::Editable;
        // Katalog-Bild: Fingerabdruck an den Katalog, mit mtime der Datei
        // (`lumen-io`), damit er nur zur bekannten Version passt.
        if let (Some(id), Some(size)) = (s.image_id, s.file_size) {
            let photo = s.path.clone();
            self.known_fp.insert(photo.clone(), (size, fp));
            self.io.send(IoJob::Stat {
                id,
                photo,
                size,
                sha: fp.0,
            });
        }
        if editable {
            self.check_fingerprint(fp);
        }
    }

    fn on_finished(&mut self, generation: u64) {
        if let Some(i) = self.hash_wait.iter().position(|(g, _)| *g == generation) {
            let (_, photo) = self.hash_wait.swap_remove(i);
            // Wie `on_fingerprint`: die neue Ladung entscheidet.
            if self.reopened(&photo) {
                return;
            }
            if let Some(e) = self.autosave.entry(&photo) {
                e.on_hash_missing();
            }
            return;
        }
        let Some(s) = self.current(generation) else {
            return;
        };
        s.finished = true;
        // Ohne Fingerabdruck kommt keiner mehr: auch nach einem Fehler oder
        // einer Panik (sonst wartet das Beenden auf ihn).
        if s.fingerprint.is_none()
            && let Some(e) = self.autosave.open_entry()
        {
            e.on_hash_missing();
        }
    }

    /// `photo` (aus `hash_wait`, also eine alte Ladung) ist wieder das
    /// offene Bild.
    fn reopened(&self, photo: &Path) -> bool {
        self.session.as_ref().is_some_and(|s| s.path == photo)
    }

    /// Fingerabdruck des offenen Bildes gegen den der Begleitdatei (Spec
    /// „Fingerabdruck später prüfen“).
    fn check_fingerprint(&mut self, fp: Fingerprint) {
        let Some(e) = self.autosave.open_entry() else {
            return;
        };
        let geaendert = e.unsaved();
        match e.on_fingerprint(fp, geaendert) {
            FingerprintOutcome::Match => {}
            FingerprintOutcome::ForeignUnchanged => {
                // Wie „anderes Bild“: Standard (mit Profil-Automatik), Verlauf
                // leer, als Baseline.
                self.sidecar_offer = self.loaded_sidecar_state();
                let standard = self.default_state_for_open_image();
                self.state.apply_edit_state(standard);
                let s = self.state.to_edit_state();
                if let Some(e) = self.autosave.open_entry() {
                    e.set_baseline(&s);
                }
                self.dirty = true;
                self.set_banner(other_image_banner());
            }
            FingerprintOutcome::ForeignChanged => {
                let mut b = Banner::new(
                    BannerKind::Sidecar,
                    strings::SIDECAR_MAYBE_OTHER_FILE,
                    false,
                );
                b.actions.push(BannerAction {
                    label: strings::SIDECAR_KEEP_ANYWAY,
                    command: banner_cmd::SIDECAR_KEEP_ANYWAY,
                    test_id: ids::SIDECAR_KEEP_ANYWAY,
                });
                b.actions.push(BannerAction {
                    label: strings::SIDECAR_DISCARD,
                    command: banner_cmd::SIDECAR_DISCARD,
                    test_id: ids::SIDECAR_DISCARD,
                });
                self.set_banner(b);
            }
        }
    }

    /// Standard-Stand des offenen Bildes: `start_state::default_state_for`
    /// (dieselbe Ableitung wie Export und Lupe, N7 Ruling 16;
    /// `EditorState::new()` plus Profil-Automatik bei RAW mit Profiltreffer,
    /// Web `Editor.tsx:806-816`). Nur aus `session` (aktuelle Generation);
    /// genutzt genau an den drei Stellen der Spec („Ablauf in der
    /// Ereignisfolge“). Die Profilsuche laeuft in `logic()`.
    pub fn default_state_for_open_image(&self) -> ImageEditState {
        let s = self.session.as_ref();
        crate::start_state::default_state_for(
            s.and_then(|s| s.format),
            s.and_then(|s| s.meta.as_ref()),
        )
    }

    /// Stand der gelesenen Begleitdatei des offenen Bildes, falls gueltig.
    fn loaded_sidecar_state(&self) -> Option<ImageEditState> {
        match self.session.as_ref()?.sidecar.as_ref()? {
            Loaded::Ok { file, .. } => Some(file.edit_state.clone()),
            _ => None,
        }
    }

    fn is_open(&self, photo: &Path) -> bool {
        self.editable() && self.session.as_ref().is_some_and(|s| s.path == photo)
    }

    fn on_write_outcome(&mut self, photo: &Path, outcome: WriteOutcome) {
        if !self.is_open(photo) {
            // Fehler alter Bilder meldet nur der Speicherstatus.
            return;
        }
        match outcome {
            WriteOutcome::Saved | WriteOutcome::Failed => {}
            WriteOutcome::Conflict { foreign: Some(f) } => {
                // Spec „Konflikt“: eigener Stand wird geschrieben, der fremde
                // bleibt bis zum Bildwechsel uebernehmbar.
                self.foreign = Some(f);
                self.set_banner(foreign_banner());
            }
            WriteOutcome::Conflict { foreign: None } => {}
            WriteOutcome::Blocked(b) => self.blocked_banner(b),
            WriteOutcome::Invalid => self.set_banner(Banner::new(
                BannerKind::Sidecar,
                strings::SIDECAR_INVALID,
                false,
            )),
        }
    }

    fn blocked_banner(&mut self, b: Block) {
        let text = match b {
            Block::Newer => strings::SIDECAR_NEWER,
            Block::Unreadable => strings::SIDECAR_UNREADABLE,
            Block::AwaitingFingerprint | Block::AwaitingAnswer => return,
        };
        self.set_banner(Banner::new(BannerKind::Sidecar, text, false));
    }

    /// Begleitdatei nach Fokus-Rueckkehr neu gelesen (Spec „Konflikt“).
    fn on_recheck(&mut self, photo: &Path, loaded: Loaded, now: Millis) {
        if !self.is_open(photo) {
            return;
        }
        let (file_size, foto_fp) = self
            .session
            .as_ref()
            .map_or((None, None), |s| (s.file_size, s.fingerprint));
        let Some(e) = self.autosave.open_entry() else {
            return;
        };
        let erwartet = e.expected();
        match loaded {
            // Geloescht ist kein Konflikt; beim naechsten Schreiben neu.
            Loaded::Missing => {}
            Loaded::Ok { file, at, disk } => {
                if Some(disk) == erwartet {
                    return;
                }
                if e.unsaved() {
                    // Eigene Aenderung offen: sofort schreiben, der Store
                    // meldet den Konflikt, der eigene Stand gewinnt.
                    e.on_focus_lost(now);
                    return;
                }
                // Bearbeitbar heisst: `FileSize` kam vor `Editable` (ein
                // Kanal). Fehlt sie trotzdem, nichts entscheiden; der Store
                // erkennt die Aenderung beim naechsten Schreiben.
                let Some(file_size) = file_size else {
                    return;
                };
                // Final-Review 5: nur ein Stand fuer dieses Bild wird
                // uebernommen (Groesse, Fingerabdruck sobald bekannt); sonst
                // Fall „anderes Bild“ mit „Trotzdem anwenden“.
                let groesse_passt = file.image.size == file_size;
                let fp_passt = foto_fp.is_none_or(|fp| fp == file.image.fingerprint);
                if !(groesse_passt && fp_passt) {
                    e.foreign_other_image(disk);
                    self.sidecar_offer = Some(file.edit_state);
                    self.set_banner(other_image_banner());
                    return;
                }
                if foto_fp.is_none() {
                    e.set_sidecar_fingerprint(file.image.fingerprint);
                }
                e.set_expected(Some(disk));
                let edit_state = file.edit_state.clone();
                // Passt der spaeter eintreffende Hash nicht, bietet
                // „Trotzdem anwenden“ diesen Stand an (`loaded_sidecar_state`),
                // nicht den beim Oeffnen gelesenen.
                if let Some(s) = self.session.as_mut() {
                    s.sidecar = Some(Loaded::Ok { file, at, disk });
                }
                self.state.apply_external_edit(edit_state, CoreMillis(now));
                let s = self.state.to_edit_state();
                if let Some(e) = self.autosave.open_entry() {
                    e.set_baseline(&s);
                }
                self.dirty = true;
                self.set_banner(Banner::new(
                    BannerKind::Sidecar,
                    strings::SIDECAR_CHANGED_RELOADED,
                    true,
                ));
            }
            Loaded::Newer { disk, .. } => {
                if Some(disk) != erwartet {
                    e.set_blocked(Block::Newer);
                    self.blocked_banner(Block::Newer);
                }
            }
            Loaded::Unreadable { .. } => {
                e.set_blocked(Block::Unreadable);
                self.blocked_banner(Block::Unreadable);
            }
            // Wird vor dem naechsten Schreiben gesichert (Store).
            Loaded::Corrupt { .. } => {}
        }
    }

    // ----- Knoepfe im Begleitdatei-Banner -----

    fn sidecar_apply_anyway(&mut self) {
        let now = self.clock.now();
        self.note_edit(now);
        let Some(s) = self.sidecar_offer.take() else {
            return;
        };
        self.state.apply_external_edit(s, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
        self.remove_banner(BannerKind::Sidecar);
    }

    fn sidecar_keep_anyway(&mut self) {
        let now = self.clock.now();
        self.note_edit(now);
        if let Some(e) = self.autosave.open_entry() {
            e.answer_keep(now);
        }
        self.remove_banner(BannerKind::Sidecar);
    }

    /// „Verwerfen“: Standard (mit Profil-Automatik) als ein Undo-Schritt,
    /// danach „anderes Bild“.
    fn sidecar_discard(&mut self) {
        let now = self.clock.now();
        self.note_edit(now);
        let standard = self.default_state_for_open_image();
        self.state.apply_external_edit(standard, CoreMillis(now));
        let s = self.state.to_edit_state();
        if let Some(e) = self.autosave.open_entry() {
            e.answer_discard(&s);
        }
        self.dirty = true;
        self.sidecar_offer = self.loaded_sidecar_state();
        self.set_banner(other_image_banner());
    }

    fn sidecar_take_foreign(&mut self) {
        let now = self.clock.now();
        self.note_edit(now);
        let Some(f) = self.foreign.take() else {
            return;
        };
        self.state.apply_external_edit(f, CoreMillis(now));
        self.dirty = true;
        self.edited = true;
        self.remove_banner(BannerKind::Sidecar);
    }

    /// Proxy-Neuaufbau bei Groessen- oder DPR-Wechsel (Review Focus 1).
    fn check_rebuild(&mut self, ctx: &egui::Context, now: Millis) {
        let (groesse, dpr) = viewport_of(ctx);
        if groesse[0] > 0 && groesse[1] > 0 {
            self.viewport = Some((groesse, dpr));
        }
        self.rebuild.on_size(now, groesse, dpr);
        if self.session.is_none() {
            return;
        }
        let Some(edge) = self.rebuild.due(now) else {
            return;
        };
        if self.proxy_edge_override.is_some() {
            return;
        }
        let Some(s) = self.session.as_mut() else {
            return;
        };
        if !matches!(s.stage, Stage::Opening | Stage::Preview | Stage::Editable)
            || !proxy_rebuild_needed(s.proxy_edge, edge)
        {
            return;
        }
        s.proxy_edge = edge;
        let generation = s.generation;
        self.loader.rebuild(generation, edge);
    }

    /// Bearbeitbar und Proxy im Renderer: es darf gerendert werden.
    fn render_ready(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.stage == Stage::Editable && s.proxy_installed)
    }

    /// Geometrie-Schluessel des Zustands (Vorher-Seite).
    fn geo_key(&self) -> GeoKey {
        let s = &self.state;
        (
            s.crop_rect,
            s.straighten_angle.to_bits(),
            s.lens_correction,
            self.view_ui.crop_mode,
        )
    }

    /// Rendert bei `dirty` (Spec „Gerendert wird nur bei `dirty`“), aber nur,
    /// wenn Ziel oder Parameter vom letzten Render abweichen (Spec „Render
    /// überspringen“: Crop-Ziehen im Crop-Modus, Maskenauswahl,
    /// Seitenverhaeltnis). Geometrie, Linse und ein Wechsel der Zielgroesse
    /// machen die Vorher-Seite schmutzig, Masken nicht (sie wirken im Bypass
    /// nicht).
    fn render(&mut self) {
        if !self.dirty || !self.render_ready() {
            return;
        }
        self.dirty = false;
        let geo = self.geo_key();
        if self.geo_seen.as_ref() != Some(&geo) {
            self.geo_seen = Some(geo);
            self.before_dirty = true;
        }
        let p = self.develop_params(self.state.bypass);
        // Beim Ziehen der Drag-Proxy (ohne eigene Textur misst der Renderer
        // `out_full` im Drag-Fenster), an einem Entrauschen-Regler das
        // Entrauschen-Ziehbild (ohne eigene Textur wie Drag), sonst der volle
        // Proxy.
        let ziel = match (self.drag, self.drag_denoise) {
            (true, true) => Target::DenoiseDrag,
            (true, false) => Target::Drag,
            (false, _) => Target::Full,
        };
        let groesse_vor = self.renderer.texture(Target::Full).map(|t| t.1);
        let mut fehler = None;
        if self.last_render.as_ref().map(|(t, q)| (*t, q)) != Some((ziel, &p)) {
            match self.renderer.render(ziel, &p) {
                Ok(()) => {
                    self.last_render = Some((ziel, p.clone()));
                    // Histogramm des angezeigten Ziels (bei Bypass dessen Ausgabe).
                    self.renderer.request_histogram(ziel);
                    self.histogram_wait = true;
                }
                Err(e) => fehler = Some(e),
            }
        }
        if self.renderer.texture(Target::Full).map(|t| t.1) != groesse_vor {
            // Neue Zielgroesse: die Vorher-Textur ist neu angelegt (leer).
            self.before_dirty = true;
        }
        if fehler.is_none() && self.view_ui.compare && self.before_dirty {
            self.before_dirty = false;
            let vorher = p.with_bypass(true);
            fehler = self.renderer.render(Target::Before, &vorher).err();
        }
        if std::mem::take(&mut self.crop_leaving) {
            if fehler.as_ref().is_some_and(|e| e.oom) {
                // Spec „Fehlerbehandlung“: letzte Ziele bleiben, Crop-Modus an.
                self.view_ui.crop_mode = true;
                self.geo_seen = Some(self.geo_key());
            } else {
                self.pan_klemmen = true;
            }
        }
        if let Some(e) = fehler {
            self.set_banner(Banner::error(e.text));
        }
    }

    /// Stellt einen bestellten Readback von `out_full`. Ist Bypass gehalten
    /// oder laeuft ein Ziehen, rendert sie vorher `out_full` normal (ohne
    /// Bypass, voller Proxy) und laesst danach die gehaltene Ansicht neu
    /// rendern.
    fn start_readback(&mut self) {
        if self.readback_pending.is_some() {
            return;
        }
        let Some((zweck, anfrage)) = self.readback_wanted.take() else {
            return;
        };
        if !self.render_ready() {
            return;
        }
        if self.state.bypass || self.drag {
            let p = self.develop_params(false);
            if let Err(e) = self.renderer.render(Target::Full, &p) {
                self.set_banner(Banner::error(e.text));
                return;
            }
            self.last_render = Some((Target::Full, p));
            self.dirty = true;
        }
        if self.renderer.request_readback(Target::Full, anfrage) {
            self.readback_pending = Some(zweck);
        }
    }

    /// Histogramm und Readback abholen.
    fn take_gpu_results(&mut self, now: Millis) {
        if let Some(h) = self.renderer.take_histogram() {
            self.histogram = Some(h);
        }
        // Weiter warten, solange ein Lauf oder ein Nachlauf (neuere Anfrage
        // hinter dem abgeholten Lauf) offen ist: die letzte gewinnt.
        if self.histogram_wait {
            self.histogram_wait = self.renderer.histogram_pending();
        }
        if let Some(r) = self.renderer.take_readback() {
            self.on_readback(r, now);
        }
        if let Some(r) = self.renderer.take_stats_readback() {
            self.on_stats_readback(r);
        }
    }

    fn on_readback(&mut self, r: Result<ReadbackData, RenderError>, now: Millis) {
        let Some(zweck) = self.readback_pending.take() else {
            return;
        };
        if zweck == ReadbackPurpose::Picker {
            // Spec „WB-Pipette“: danach aus, auch nach einem Lesefehler.
            self.view_ui.wb_picker = false;
        }
        let daten = match r {
            Ok(d) => d,
            // Auto-Begradigen: nichts aendern, nur stderr (Spec
            // „Fehlerbehandlung“).
            Err(e) if matches!(zweck, ReadbackPurpose::AutoStraighten { .. }) => {
                self.log_stderr(format!(
                    "{}{}",
                    strings::AUTO_STRAIGHTEN_READBACK_FAILED_PREFIX,
                    e.text
                ));
                return;
            }
            Err(e) => {
                self.set_banner(Banner::error(e.text));
                return;
            }
        };
        let aktuell = self.state.adjustments.clone();
        match zweck {
            ReadbackPurpose::Picker => {
                let Some(&[r, g, b, _]) = daten.rgba.first_chunk::<4>() else {
                    return;
                };
                let wb = wb_from_pixel([r, g, b], &aktuell);
                self.set_adjustment_at(AdjustmentKey::Temperature, wb.temperature, now);
                self.set_adjustment_at(AdjustmentKey::Tint, wb.tint, now);
            }
            ReadbackPurpose::AutoTone {
                generation,
                adjustments_key: key,
            }
            | ReadbackPurpose::AutoWb {
                generation,
                adjustments_key: key,
            } => {
                // Bild gewechselt oder Regler seit der Anforderung geaendert:
                // Statistik passt zu keinem Stand mehr, verwerfen.
                if generation != self.generation || key != adjustments_key(&aktuell) {
                    return;
                }
                let klein = area_average_rgba(
                    &daten.rgba,
                    daten.width,
                    daten.height,
                    ANALYSIS_SIZE,
                    ANALYSIS_SIZE,
                );
                // Kein Ergebnis: nichts aendern, kein Verlaufsschritt.
                let Some(stats) = analyze_pixels(&klein) else {
                    return;
                };
                let mut neu = aktuell.clone();
                if matches!(zweck, ReadbackPurpose::AutoTone { .. }) {
                    compute_auto_tone(&stats, &aktuell).apply_to(&mut neu);
                } else {
                    compute_auto_wb(&stats, &aktuell).apply_to(&mut neu);
                }
                // Voller Stand plus Delta: HSL, Kurve und PV bleiben.
                self.apply_adjustments(&AdjustmentsInput::from(&neu));
            }
            ReadbackPurpose::AutoStraighten {
                generation,
                angle_at_request_bits,
            } => {
                // Bild gewechselt oder Winkel seit der Anforderung geaendert:
                // Ergebnis verwerfen.
                let winkel = self.state.straighten_angle;
                if generation != self.generation || winkel.to_bits() != angle_at_request_bits {
                    return;
                }
                let ergebnis = analyze_straighten_angle(&straighten_analysis_input(&daten));
                match next_straighten_angle(winkel, ergebnis.as_ref()) {
                    // Ein `set_straighten_angle` = ein Undo-Schritt.
                    Some(neu) => self.set_straighten_angle(neu),
                    None => self.announce(strings::STRAIGHTEN_NO_RESULT.to_owned()),
                }
            }
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let name = self
            .folder
            .name
            .as_ref()
            .map(|n| n.to_string_lossy().into_owned())
            .or_else(|| self.session.as_ref().map(Session::file_name));
        let titel = match name {
            Some(n) => format!("{n}{}", strings::WINDOW_TITLE_SUFFIX),
            None => strings::APP_NAME.to_owned(),
        };
        if titel != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(titel.clone()));
            self.title = titel;
        }
    }

    /// Bestellt einen Frame zur naechsten Frist (Verlauf, gehaltene Taste,
    /// Neuaufbau, Einstellungen, Lupen-Vorschaubild); ohne sie liefe `logic()` erst bei der
    /// naechsten Eingabe wieder.
    fn schedule(&self, ctx: &egui::Context, now: Millis) {
        let mut fristen = vec![
            self.state.next_deadline().map(|m| m.0),
            self.events.next_deadline(),
            self.folder.open_due,
            self.autosave.next_deadline(),
            self.quit.deadline(),
            self.library.next_deadline(),
        ];
        if self.session.is_some() {
            fristen.push(self.rebuild.next_deadline());
        }
        // Lupe: Vorschaubild nach 2 s auf demselben Bild auffrischen.
        fristen.push(self.loupe_refresh_at.filter(|&t| t > now));
        // Lupe: schwerer Vorab-Render nach 250 ms Ruhe.
        fristen.push(self.loupe_prefetch_at.filter(|&t| t > now));
        // GPU-6: Editor-p95 altert, Hinweis „wartet auf GPU-Budget“ (nur
        // kuenftige Fristen, sonst Dauerschleife).
        fristen.push(self.thumbs.p95_deadline().filter(|&t| t > now));
        // N7 Task 14: Statusabfrage, Toast, Fortschritt.
        fristen.push(self.batch_deadline(now));
        if self.export_jobs.open().next().is_some() {
            fristen.push(self.thumbs.gpu_wait_hint_deadline().filter(|&t| t > now));
        }
        // Offene GPU-Ergebnisse und ein Nach-Render (gehaltener Bypass nach
        // einem Readback) brauchen den naechsten Frame, ebenso noch offene
        // Lupen-Anforderungen.
        if (self.dirty && self.render_ready())
            || !self.loupe_reqs.is_empty()
            || self.readback_pending.is_some()
            || self.histogram_wait
        {
            ctx.request_repaint();
        }
        let naechste = fristen.into_iter().flatten().min();
        if let Some(t) = naechste {
            ctx.request_repaint_after(std::time::Duration::from_millis(t.saturating_sub(now)));
        }
        if let Some(rest) = self.settings_writer.due_in() {
            ctx.request_repaint_after(rest);
        }
    }

    /// Menueleiste aus dem Befehlsbus.
    pub fn menu_model(&self) -> ui::MenuModel {
        ui::MenuModel::new(
            &self.commands,
            &self.command_env(),
            ui::HistoryAvail {
                can_undo: self.state.can_undo(),
                can_redo: self.state.can_redo(),
            },
        )
        .with_checked(
            cmd::LIBRARY_TOGGLE_XMP_WRITE,
            self.settings.import.xmp_write,
            ids::SETTINGS_XMP_WRITE,
        )
        .with_toggle(
            cmd::LIBRARY_AUTO_ADVANCE,
            self.settings.library.auto_advance,
        )
        .with_radio(
            cmd::LOUPE_SHARPNESS_SET_OFF,
            self.sharpness == crate::loupe::SharpnessView::Off,
        )
        .with_radio(
            cmd::LOUPE_SHARPNESS_SET_EDGES,
            self.sharpness == crate::loupe::SharpnessView::Edges,
        )
        .with_radio(
            cmd::LOUPE_SHARPNESS_SET_HEATMAP,
            self.sharpness == crate::loupe::SharpnessView::Heatmap,
        )
        .with_hover(cmd::PRESETS_BATCH_UNDO, self.batch_undo_title())
        .with_hover(
            cmd::VIEW_LOUPE_1TO1,
            self.loupe_1to1_target()
                .err()
                .flatten()
                .filter(|_| self.view == MainView::Editor)
                .map(str::to_owned),
        )
    }

    // ----- Zeichnen -----

    /// Was der Viewport zeigt: Proxy-Render (beim Ziehen der Drag-Render),
    /// sonst Vorschau, sonst das alte Bild abgedunkelt; `None` ohne etwas
    /// zum Zeigen.
    fn viewport_input(&self) -> Option<ViewportInput> {
        let stage = self.stage();
        let full = self.renderer.texture(Target::Full);
        let (after, layout_size) = match stage {
            Stage::Editable => {
                let f = full?;
                let drag = || self.renderer.texture(Target::Drag);
                let a = match (self.drag, self.drag_denoise) {
                    (true, true) => self
                        .renderer
                        .texture(Target::DenoiseDrag)
                        .or_else(drag)
                        .unwrap_or(f),
                    (true, false) => drag().unwrap_or(f),
                    (false, _) => f,
                };
                (a, f.1)
            }
            _ if self.renderer_stale => {
                let t = full.or_else(|| self.renderer.preview_texture())?;
                (t, t.1)
            }
            _ => {
                let t = self.renderer.preview_texture()?;
                (t, t.1)
            }
        };
        let before = (self.view_ui.compare && stage == Stage::Editable)
            .then(|| self.renderer.texture(Target::Before).map(|t| t.0))
            .flatten();
        Some(ViewportInput {
            after,
            layout_size,
            before,
            dimmed: self.renderer_stale || stage == Stage::Failed,
        })
    }

    /// Seitenleiste rechts: Histogramm (nur bei bearbeitbarem Bild), dann
    /// die Sektionen aus `PanelDesc` mit der App als `PanelHost`.
    fn sidebar(&mut self, ui: &mut egui::Ui) -> sidebar::SidebarOutput {
        // Stand aus `logic()`; Aenderungen aus diesem Frame (vor der
        // Seitenleiste, z. B. Werkzeugleiste) kommen ohne Neubau nach (kein
        // `describe` ohne Aenderung).
        self.refresh_sidebar_model();
        let cache = std::mem::take(&mut self.panels);
        let open: Vec<bool> = cache
            .views()
            .map(|(d, v)| v.chrome == SectionChrome::Bare || self.settings.section_open(&d.id))
            .collect();
        let mask_list = self.mask_list.clone();
        let stage = self.stage();
        let out = egui::Panel::right("lumen-sidebar")
            .exact_size(sidebar::WIDTH)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(theme::STONE_900)
                    .inner_margin(egui::Margin::same(sidebar::MARGIN)),
            )
            .show(ui, |ui| {
                // Vorschau und HE: Flaeche bleibt leer.
                let bins = self.histogram.as_ref().filter(|_| stage == Stage::Editable);
                histogram::show(ui, bins);
                sidebar::show(
                    ui,
                    &sidebar::SidebarView {
                        panels: &cache,
                        open: &open,
                        mask_list,
                        he: stage == Stage::He,
                        enabled: stage == Stage::Editable,
                    },
                    self,
                )
            })
            .inner;
        self.panels = cache;
        out
    }

    /// Werkzeugleiste aus Befehlsbus, Verlauf und Ansicht; `layout_size`
    /// = Einpass-Groesse des Viewports (Zoom-Abzeichen, Task 15).
    fn toolbar_model(&self, layout_size: [u32; 2]) -> toolbar::ToolbarModel {
        let env = self.command_env();
        toolbar::ToolbarModel::new(
            &self.commands,
            &env,
            ui::HistoryAvail {
                can_undo: self.state.can_undo(),
                can_redo: self.state.can_redo(),
            },
            &self.view_ui,
            self.auto_busy(),
            self.state.bypass,
        )
        .with_zoom_preview(
            &self.commands,
            &env,
            self.zoom_preview_for(layout_size),
            self.loupe_1to1_target().err().flatten(),
        )
    }

    /// Zoom-Anzeige ab 100 % (N7 Task 15, Manuel O4 = a): `full_scale` aus
    /// Zoom, eingepasster Groesse (Viewport des letzten Frames) und
    /// `pixels_per_point`, Abzeichen nur bei Proxy kleiner als die Quelle.
    /// `None` ohne Bild bzw. ohne Viewport. Nur Lesen, kein Render.
    pub fn zoom_preview(&self) -> Option<toolbar::ZoomPreview> {
        let e = self.viewport_input()?;
        self.zoom_preview_for(e.layout_size)
    }

    fn zoom_preview_for(&self, layout_size: [u32; 2]) -> Option<toolbar::ZoomPreview> {
        let s = self.session.as_ref()?;
        let platz = self.viewport_rect?;
        let meta = s.meta.as_ref()?;
        let quelle = [meta.width?, meta.height?];
        // Volle Ausgabe nach Crop; im Crop-Modus zeigt der Editor den
        // Identitaets-Crop (wie `develop_params`).
        let crop = if self.view_ui.crop_mode {
            CropRect::default()
        } else {
            self.state.crop_rect
        };
        let aus = lumen_core::transform::crop_output_size(quelle[0], quelle[1], &crop);
        let fit = lumen_core::editor::view::fit_rect(viewport::to_core(platz), layout_size);
        let ppp = self.viewport.map_or(1.0, |v| f64::from(v.1));
        let full_scale = lumen_core::editor::view::full_scale(
            self.view_ui.view.zoom,
            fit,
            [aus.width, aus.height],
            ppp,
        );
        let ab_100 = full_scale >= 1.0;
        let proxy_kleiner = s
            .proxy
            .as_ref()
            .is_some_and(|p| p.width.max(p.height) < quelle[0].max(quelle[1]));
        Some(toolbar::ZoomPreview {
            full_scale,
            badge: ab_100 && proxy_kleiner,
            loupe_button: ab_100,
        })
    }

    /// Viewport-Flaeche des letzten Frames (Tests: Anker der Lupe).
    pub fn viewport_rect(&self) -> Option<egui::Rect> {
        self.viewport_rect
    }

    /// Ziel von `builtin.view.loupe_1to1`: das Katalogbild der Sitzung.
    /// `Err(Some(titel))` = aus mit Begruendung (lose Datei, Datei fehlt,
    /// Laufwerk offline wie `loupe-edit`), `Err(None)` ohne Bild.
    fn loupe_1to1_target(&self) -> Result<ImageId, Option<&'static str>> {
        let s = self.session.as_ref().ok_or(None)?;
        let Some(id) = s.image_id.filter(|_| self.catalog.is_some()) else {
            return Err(Some(strings::LOUPE_1TO1_CATALOG_ONLY));
        };
        // Aus dem Katalog entfernt: die Sitzung behaelt ihre ID, eine Zeile
        // kommt nie mehr (Review R2 app-loupe, Finding 2).
        if self.library.is_removed(id) {
            return Err(Some(strings::LOUPE_1TO1_CATALOG_ONLY));
        }
        match self.library.rows.peek(id).map(|r| self.loupe_reach(r)) {
            Some(crate::loupe::Reach::Missing) => Err(Some(strings::LOUPE_FILE_MISSING)),
            Some(crate::loupe::Reach::Offline) => Err(Some(strings::LOUPE_OFFLINE)),
            _ => Ok(id),
        }
    }

    /// Anker der Lupe aus dem Editor (Task 15): Mitte des sichtbaren
    /// Ausschnitts in Ausgabe-UV. Im Crop-Modus zeigt der Viewport den
    /// Identitaets-Crop: Anzeige-UV -> Ausgabe-UV ueber das Crop-Rechteck in
    /// Anzeige-UV (`crop_display_rect`).
    fn editor_visible_anchor(&self) -> lumen_core::library::zoom::ZoomAnchor {
        use lumen_core::library::zoom::{CENTER_ANCHOR, ZoomAnchor};
        let (Some(platz), Some(bild)) = (self.viewport_rect, self.image_rect) else {
            return CENTER_ANCHOR;
        };
        let [mut x, mut y] = lumen_core::editor::view::visible_center_out_uv(
            viewport::to_core(platz),
            viewport::to_core(bild),
        );
        if self.view_ui.crop_mode
            && let Some([w, h]) = self.renderer.source_size()
            && w > 0
            && h > 0
        {
            let r = lumen_core::transform::crop_display_rect(
                &self.state.crop_rect,
                self.state.straighten_angle,
                f64::from(w) / f64::from(h),
            );
            let (bw, bh) = (r.x1 - r.x0, r.y1 - r.y0);
            if bw > 0.0 && bh > 0.0 {
                x = ((x - r.x0) / bw).clamp(0.0, 1.0);
                y = ((y - r.y0) / bh).clamp(0.0, 1.0);
            }
        }
        ZoomAnchor { x, y }
    }
}

/// Die App ist Wirt der Seitenleisten-Panels: Werte aus dem Editor-Zustand,
/// Aenderungen ueber dieselben Aktionen wie Menue und Tasten.
impl<R: Renderer> PanelHost for LumenApp<R> {
    fn value(&self, p: &str) -> ParamView {
        let enabled = self.editable();
        if let Some(k) = AdjustmentKey::from_wire(p) {
            let d = k.definition();
            let v = self.state.adjustments.get(k);
            // Luminanz-Entrauschen: App-Text statt TS-Text (Ruling 7).
            let (label, tooltip) = if k == AdjustmentKey::NoiseReduction {
                (strings::NR_LUMA, strings::NR_LUMA_TOOLTIP)
            } else {
                (d.label, d.tooltip)
            };
            return ParamView {
                value: v,
                spec: SliderSpec::from(d),
                default: d.default,
                enabled,
                value_text: format_adjustment_value(k, v),
                a11y_value: None,
                choices: None,
                label: Cow::Borrowed(label),
                tooltip: Some(Cow::Borrowed(tooltip)),
            };
        }
        if let Some((a, c)) = parse_hsl_param(p) {
            let v = self
                .state
                .adjustments
                .hsl
                .as_ref()
                .map_or(0.0, |h| h.axis(a).get(c));
            return ParamView {
                value: v,
                spec: SliderSpec::HSL,
                default: SliderSpec::HSL.default,
                enabled,
                value_text: slider::signed_percent(v),
                a11y_value: None,
                choices: None,
                label: Cow::Borrowed(hsl_channel_label(c)),
                tooltip: None,
            };
        }
        if p == param::HSL_AXIS {
            let v = self.params.get(p).unwrap_or(0.0);
            let a = crate::builtin_panels::axis_from_value(v);
            return ParamView {
                value: axis_value(a),
                spec: SliderSpec {
                    min: 0.0,
                    max: 2.0,
                    step: 1.0,
                    default: 0.0,
                },
                default: 0.0,
                enabled,
                value_text: String::new(),
                a11y_value: None,
                choices: Some(
                    HslAxisKind::ALL
                        .iter()
                        .map(|&x| Choice {
                            value: axis_value(x),
                            label: hsl_axis_label(x),
                            test_id: ids::hsl_axis(x),
                        })
                        .collect(),
                ),
                label: Cow::Borrowed(hsl_axis_label(a)),
                tooltip: None,
            };
        }
        if p == param::ASPECT {
            let a = self.view_ui.aspect;
            return ParamView {
                value: aspect_value(a),
                spec: SliderSpec {
                    min: 0.0,
                    max: (ASPECTS.len() - 1) as f64,
                    step: 1.0,
                    default: 0.0,
                },
                default: 0.0,
                enabled,
                value_text: aspect_label(a).to_owned(),
                a11y_value: None,
                choices: Some(
                    ASPECTS
                        .iter()
                        .map(|&x| Choice {
                            value: aspect_value(x),
                            label: aspect_label(x),
                            test_id: ids::aspect_option(x),
                        })
                        .collect(),
                ),
                label: Cow::Borrowed(strings::ASPECT_LABEL),
                tooltip: None,
            };
        }
        if let Some(def) = param_def(p) {
            let s = &self.state;
            let l = s.lens_correction;
            let gewaehlt = s.selected_mask();
            let (value, da) = match p {
                param::STRAIGHTEN => (s.straighten_angle, true),
                param::LENS_DISTORTION => (l.distortion, true),
                param::LENS_VIGNETTE => (l.vignette, true),
                param::LENS_TCA_R => (l.tca_r, true),
                param::LENS_TCA_B => (l.tca_b, true),
                _ => match (gewaehlt, parse_mask_param(p)) {
                    (Some(m), Some(Some(k))) => (m.local_adj.get(k), true),
                    (Some(m), Some(None)) => (mask_feather(&m.shape), true),
                    _ => (def.spec.default, false),
                },
            };
            return ParamView {
                value,
                spec: def.spec,
                default: def.spec.default,
                enabled: enabled && da,
                value_text: def.value_text(value),
                a11y_value: Some(def.a11y_text(value)),
                choices: None,
                label: Cow::Borrowed(def.label),
                tooltip: def.tooltip.map(Cow::Borrowed),
            };
        }
        ParamView::unknown()
    }

    fn set(&mut self, p: &str, v: f64, gesture: Gesture) {
        match gesture {
            Gesture::Release => {
                self.set_drag(false);
                return;
            }
            Gesture::Drag => {
                self.drag_denoise = is_denoise_param(p);
                self.set_drag(true);
            }
            // Tasten an Masken-, Geometrie- und Entrauschen-Reglern
            // (gehalten: viele Frames) wie ein Zug: Drag-Proxy bzw.
            // Entrauschen-Ziehbild, danach scharf. Andere Tasten waehrend
            // einer laufenden Geste rendern auf den Drag-Proxy.
            Gesture::Key => {
                self.drag_denoise = is_denoise_param(p);
                if is_key_drag_param(p) {
                    self.key_drag();
                }
            }
            Gesture::Press | Gesture::DoubleClick => {}
        }
        if let Some(k) = AdjustmentKey::from_wire(p) {
            self.set_adjustment(k, v);
        } else if let Some((a, c)) = parse_hsl_param(p) {
            self.set_hsl_channel(a, c, v);
        } else if p == param::HSL_AXIS && self.editable() {
            self.params.set(p, v);
        } else if p == param::ASPECT && self.editable() {
            self.set_aspect(aspect_from_value(v));
        } else if p == param::STRAIGHTEN {
            self.set_straighten_angle(v);
        } else if let Some(partial) = lens_partial(p, v) {
            self.set_lens_correction(partial);
        } else if let Some(key) = parse_mask_param(p) {
            let Some(id) = self.state.selected_mask().map(|m| m.id.clone()) else {
                return;
            };
            match key {
                Some(k) => self.set_mask_local_adjustment(&id, k, v),
                None => self.set_mask_feather(&id, v),
            }
        }
    }

    /// Lokale Regler: Praefix nach Art der gewaehlten Maske.
    fn param_ids(&self, p: &str) -> ids::ParamIds {
        match (parse_mask_param(p), self.state.selected_mask()) {
            (Some(_), Some(m)) => ids::mask_param_ids(m.kind(), p),
            (Some(_), None) => ids::ParamIds::default(),
            (None, _) => ids::param_ids(p),
        }
    }

    /// „Verlauf entfernen“ / „Radial entfernen“ nach Art der gewaehlten Maske.
    fn command_test_id(&self, command: &str) -> Option<&'static str> {
        if command == cmd::MASK_REMOVE_SELECTED {
            return self
                .state
                .selected_mask()
                .map(|m| ids::remove_mask_button(m.kind()));
        }
        ids::command_test_id(command)
    }

    /// „Auto“ (Begradigen) ist aus, solange ein Readback bestellt oder
    /// unterwegs ist (Spec „Begradigen“ 5).
    fn command_enabled(&self, command: &str) -> bool {
        command != cmd::GEOMETRY_AUTO_STRAIGHTEN || !self.auto_busy()
    }

    fn run(&mut self, command: &str) {
        self.dispatch(command);
    }

    /// Kurveneditor: Anzeige aus einer Kopie der Kurve, Aenderungen ueber
    /// dieselben Aktionen wie im Web (`set_tone_curve_point` …).
    fn curve(&mut self) -> Option<CurveHost<'_>> {
        let editable = self.editable();
        let clock = Arc::clone(&self.clock);
        self.curve_view = self.state.adjustments.tone_curve.clone();
        let LumenApp {
            state,
            dirty,
            edited,
            drag,
            drag_denoise,
            events,
            curve_view,
            ..
        } = self;
        Some(CurveHost::with_ops(
            curve_view.as_ref(),
            editable,
            AppCurveOps {
                state,
                dirty,
                edited,
                drag,
                drag_denoise,
                events,
                clock,
                editable,
            },
        ))
    }
}

/// Ende-Meldung, die nicht still verschwinden darf: Fehler, Hinweise
/// (Liste `export-errors`) oder vorzeitiger Abbruch (Review Minor 1).
fn export_needs_attention(j: &crate::export_worker::ExportJob) -> bool {
    let p = &j.progress;
    p.failed > 0
        || !j.failures.is_empty()
        || j.notes
            .iter()
            .any(|n| export_dialog::hint_text(n).is_some())
        || (j.cancelled && p.done + p.failed < p.total)
}

/// Regler, deren Tasten-Gesten in den Drag-Proxy rendern: Masken
/// (lokale Werte, Weiche), Geometrie (Begradigen, Objektiv) und die drei
/// Entrauschen-Regler (Entrauschen-Ziehbild, Ruling 15).
fn is_key_drag_param(p: &str) -> bool {
    p == param::STRAIGHTEN
        || lens_partial(p, 0.0).is_some()
        || parse_mask_param(p).is_some()
        || is_denoise_param(p)
}

/// Die drei Entrauschen-Regler (`noiseReduction`, `noiseReductionColor`,
/// `noiseReductionDetail`).
fn is_denoise_param(p: &str) -> bool {
    matches!(
        AdjustmentKey::from_wire(p),
        Some(
            AdjustmentKey::NoiseReduction
                | AdjustmentKey::NoiseReductionColor
                | AdjustmentKey::NoiseReductionDetail
        )
    )
}

/// Teilobjekt der Objektivkorrektur fuer einen Objektiv-Regler.
fn lens_partial(p: &str, v: f64) -> Option<LensPartial> {
    let mut l = LensPartial::default();
    match p {
        param::LENS_DISTORTION => l.distortion = Some(v),
        param::LENS_VIGNETTE => l.vignette = Some(v),
        param::LENS_TCA_R => l.tca_r = Some(v),
        param::LENS_TCA_B => l.tca_b = Some(v),
        _ => return None,
    }
    Some(l)
}

/// Aenderungen des Kurveneditors auf den Editor-Zustand (wie
/// `set_adjustment`: bearbeitbar pruefen, Aktion, `dirty`, `edited`,
/// Interaktion; Ziehen schaltet den Drag-Proxy).
struct AppCurveOps<'a> {
    state: &'a mut EditorState,
    dirty: &'a mut bool,
    edited: &'a mut bool,
    drag: &'a mut bool,
    drag_denoise: &'a mut bool,
    events: &'a mut EventBus,
    clock: Arc<dyn Clock>,
    editable: bool,
}

/// Aktionsgrenze (Ruling CORE-2, Review r2 APPEDITOR-7): nicht endliche
/// Werte (NaN, +-Unendlich) werden verworfen, nie uebernommen (kein
/// Verlaufsschritt, kein Autosave). `lumen_core` reicht NaN nach JS-
/// Semantik durch, die Begleitdatei saehe sonst `null` und gaelte als defekt.
fn endlich(werte: &[f64]) -> bool {
    werte.iter().all(|v| v.is_finite())
}

impl AppCurveOps<'_> {
    /// Kurvenzug beginnt/endet; er ist nie eine Entrauschen-Geste und
    /// rendert auf das N4-Ziehbild (Ruling 15).
    fn set_drag(&mut self, on: bool) {
        *self.drag_denoise = false;
        if *self.drag != on {
            *self.drag = on;
            *self.dirty = true;
        }
    }

    /// Nach einer Aktion: neu rendern, Autosave, Interaktion.
    fn changed(&mut self, now: Millis) {
        *self.dirty = true;
        *self.edited = true;
        self.events.emit(AppEvent::Interaction(now));
    }
}

impl CurveOps for AppCurveOps<'_> {
    fn set_point(&mut self, i: usize, x: f64, y: f64, g: Gesture) {
        if !self.editable || (g != Gesture::Release && !endlich(&[x, y])) {
            return;
        }
        match g {
            Gesture::Release => {
                self.set_drag(false);
                return;
            }
            Gesture::Drag => self.set_drag(true),
            Gesture::Press | Gesture::DoubleClick | Gesture::Key => {}
        }
        let now = self.clock.now();
        self.state.set_tone_curve_point(i, x, y, CoreMillis(now));
        self.changed(now);
    }

    fn add_point(&mut self, x: f64, y: f64) -> Option<usize> {
        if !self.editable || !endlich(&[x, y]) {
            return None;
        }
        let now = self.clock.now();
        let i = self.state.add_tone_curve_point(x, y, CoreMillis(now));
        if i.is_some() {
            self.changed(now);
        }
        i
    }

    fn remove_point(&mut self, i: usize) {
        if !self.editable {
            return;
        }
        let now = self.clock.now();
        self.state.remove_tone_curve_point(i, CoreMillis(now));
        self.changed(now);
    }

    fn reset(&mut self) {
        if !self.editable {
            return;
        }
        let now = self.clock.now();
        self.state.reset_tone_curve(CoreMillis(now));
        self.changed(now);
    }
}

impl<R: Renderer> eframe::App for LumenApp<R> {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.handle_raw_input(ctx, raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let start = Instant::now();
        // Fokus-Rueckgabe nach Dialogen (Knoepfe mit Auto-ID): neuer Wunsch
        // oder den alten altern lassen.
        match self.focus_wish.take() {
            Some(t) => crate::ui::a11y::request_focus_wish(ui.ctx(), t),
            None => crate::ui::a11y::age_focus_wish(ui.ctx()),
        }
        self.draw(ui);
        // In `ui()` vorgemerkte Lupen-Anforderungen fuehrt erst `logic()`
        // aus: den naechsten Frame bestellen (sonst erst bei der naechsten
        // Eingabe).
        if !self.loupe_reqs.is_empty() {
            ui.ctx().request_repaint();
        }
        if let Some(l) = self.diag_logic.take()
            && let Some(d) = self.diag.as_mut()
        {
            d.record_cpu(l + start.elapsed());
        }
    }

    fn on_exit(&mut self) {
        for e in self.exit_sync() {
            eprintln!("{e}");
        }
        // Katalog sauber schliessen (Warteschlange abarbeiten, Sicherung,
        // Sperre frei), bevor eframe den Prozess beendet.
        self.library = LibraryState::new();
        self.catalog = None;
    }
}

impl<R: Renderer> LumenApp<R> {
    /// Dialoge beider Ansichten: Beenden, Hilfe (Zeilen der Ansicht), Ueber,
    /// Katalog beschädigt.
    fn draw_dialogs(&mut self, ui: &mut egui::Ui) {
        if let Some(name) = self.quit.dialog().map(str::to_owned) {
            match quit::show(ui.ctx(), &name) {
                quit::Answer::QuitAnyway => {
                    self.quit.close_now();
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                quit::Answer::Cancel => self.quit.cancel(),
                quit::Answer::None => {}
            }
        }
        // Beenden laeuft: `logic()` muss die Ergebnisse abholen.
        if self.quit.deadline().is_some() {
            ui.ctx().request_repaint();
        }
        if self.help_open {
            let h = help::show(
                ui.ctx(),
                &self.commands,
                self.settings.single_key_shortcuts,
                self.view.scope(),
            );
            if let Some(an) = h.single_keys {
                self.update_settings(|s| s.single_key_shortcuts = an);
            }
            if h.close {
                self.help_open = false;
            }
        }
        if self.about_open {
            let a = about::show(ui.ctx());
            if a.open_source {
                self.open_source_page();
            }
            if a.close {
                self.about_open = false;
            }
        }
        self.draw_onboarding(ui.ctx());
        if let Some((dir, ok)) = &self.new_catalog_ask
            && let Some(ja) = pages::new_catalog_dialog(ui.ctx(), dir, ok.removable)
        {
            self.answer_new_catalog(ja);
        }
        if let Some(v) = &self.move_view
            && let Some(a) = crate::ui::storage_move::show(ui.ctx(), v)
        {
            self.on_move_action(a);
        }
        if let Some(o) = &self.old_data
            && let Some(a) = crate::ui::storage_move::show_old_data(ui.ctx(), o)
        {
            self.on_old_data_action(a);
        }
        // N11 Task 10: Rueckfrage „Schärfe prüfen“ (Starten in `logic()`).
        if self.sharp.action.is_none()
            && let Some(c) = self.sharp.confirm.as_mut()
            && let Some(a) = crate::ui::sharp_dialog::show(ui.ctx(), c.items.len(), &mut c.focus)
        {
            self.sharp.action = Some(a);
        }
        if let CatalogPhase::Corrupt { backup } = self.library.phase() {
            let backup = backup.clone();
            if let Some(a) = pages::corrupt_dialog(ui.ctx(), backup.as_deref()) {
                self.on_page_action(a);
            }
        }
        self.draw_export_dialogs(ui.ctx());
        self.draw_preset_dialog(ui.ctx());
        self.draw_batch_dialog(ui.ctx());
    }

    /// Einfuehrung (N10): zeichnen und die Aktion des Frames ausfuehren.
    fn draw_onboarding(&mut self, ctx: &egui::Context) {
        use crate::ui::onboarding::{self as onb, OnboardingOutput as O};
        let Some(mut st) = self.onboarding else {
            return;
        };
        // Katalogpfad aus den Wurzeln (N11: nach `adopt_roots` der gewaehlte
        // Ordner), ohne Wurzeln (Tests) aus dem Datenordner.
        let katalog = self
            .roots
            .as_ref()
            .map(|r| r.data_dir.clone())
            .or_else(|| self.data_dir.clone())
            .map_or_else(
                || PathBuf::from("catalog.sqlite"),
                |d| d.join("catalog.sqlite"),
            );
        let check = self.settings.update.check.unwrap_or(false);
        let pick = &self.folder_pick;
        let ordner_pfad = pick
            .chosen
            .clone()
            .or_else(|| self.roots.as_ref().map(|r| r.data_dir.clone()))
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let ordner = onb::FolderView {
            path: &ordner_pfad,
            error: pick.error.as_deref(),
            removable: pick.ok.is_some_and(|o| o.removable),
            adopt: pick
                .ok
                .is_some_and(|o| o.kind == lumen_catalog::lumen_dir::TargetKind::ExistingCatalog),
            checking: pick.checking,
        };
        let out = onb::show(ctx, &st, &ordner, &katalog.display().to_string(), check);
        match out {
            O::None => {}
            O::Next => st.page = (st.page + 1).min(onb::PAGES - 1),
            O::Back => st.page = st.page.saturating_sub(1).max(1),
            O::ChooseFolder => {
                self.start_lumen_folder_dialog(crate::storage::FolderPurpose::Onboarding);
            }
            O::UseFolder => {
                if self.use_onboarding_folder() {
                    st.page = 1;
                }
            }
            O::Skip | O::Finish => {
                self.finish_onboarding();
                return;
            }
            O::AddFolder => {
                let _ = self.dispatch(cmd::IMPORT_ADD_FOLDER);
            }
            O::SetUpdate(an) => self.update_settings(|s| s.update.check = Some(an)),
        }
        if self.onboarding.is_some() {
            self.onboarding = Some(st);
        }
    }

    /// Einfuehrung schliessen und `[onboarding] done = true` merken. Steht
    /// der Lumen-Ordner noch nicht fest (Ordnerseite), gilt der Standardort.
    fn finish_onboarding(&mut self) {
        self.use_default_folder();
        self.onboarding = None;
        self.update_settings(|s| s.onboarding.done = true);
    }

    /// Export (N8): Dialog, Liste `export-errors`, Rueckfrage beim Beenden.
    fn draw_export_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(req) = self.export_request.as_mut() {
            let a = export_dialog::show(ctx, &req.dialog);
            req.dialog.focus_confirm = false;
            if let Some(a) = a {
                self.on_export_dialog_action(a);
            }
        }
        if let Some(job) = self.export_result {
            match self.export_jobs.get(job) {
                Some(j) => {
                    if export_dialog::result_dialog(ctx, j) {
                        self.export_result = None;
                    }
                }
                None => self.export_result = None,
            }
        }
        if let Some((done, total)) = self.export_quit_question() {
            let export = (total > 0).then_some((done, total));
            let sharp = self.sharp_quit_progress();
            match quit::show_export(ctx, export, sharp, self.publish_sent()) {
                quit::Answer::QuitAnyway => self.confirm_quit_export(),
                quit::Answer::Cancel => self.keep_export_running(),
                quit::Answer::None => {}
            }
        }
    }

    /// Jobleiste im Editor: nur Export-Stapel und ihre Ende-Meldung (die
    /// Katalog-Jobs zeigt die Bibliothek).
    fn draw_editor_job_bar(&mut self, ui: &mut egui::Ui) {
        let laufend: Vec<crate::export_worker::ExportProgress> =
            self.export_jobs.open().map(|j| j.progress).collect();
        let wartend = self.export_waiting_bar();
        let fertig = self.export_done_job().cloned();
        let schaerfe = self.sharp_line();
        let schaerfe_fertig = self.sharp_done();
        if laufend.is_empty()
            && wartend.is_empty()
            && fertig.is_none()
            && schaerfe.is_none()
            && schaerfe_fertig.is_none()
        {
            return;
        }
        let gpu_wartet = self.thumbs.gpu_budget_waiting(self.clock.now());
        let (out, aktion) = egui::Panel::bottom("lumen-export-bar")
            .exact_size(job_bar::BAR_H)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(theme::STONE_900)
                    .inner_margin(egui::Margin::symmetric(16, 4)),
            )
            .show(ui, |ui| {
                job_bar::show(
                    ui,
                    std::iter::empty(),
                    &job_bar::JobBarView {
                        export: &laufend,
                        gpu_wartet,
                        waiting: &wartend,
                        done: fertig.as_ref(),
                        sharp: schaerfe,
                        sharp_done: schaerfe_fertig,
                    },
                )
            })
            .inner;
        self.on_sharp_bar(out.sharp_cancel, out.sharp_done_close);
        for j in out.export {
            self.cancel_export(j);
        }
        for n in out.waiting {
            self.cancel_waiting_export(n);
        }
        if let (Some(a), Some(j)) = (aktion, fertig) {
            self.on_export_done(j.progress.job, a);
        }
    }

    /// Bibliotheks-Ansicht: Jobleiste unten, Quellenleiste links, Kopf,
    /// Filter- und Stapelleiste, Hinweise, Leerzustaende bzw. Raster/Liste
    /// (Spec N6 „Bibliothek: Aufbau“). Aktionen laufen nach dem Zeichnen.
    fn draw_library(&mut self, ui: &mut egui::Ui, menu: Option<&'static str>) {
        // Lupe oder Vergleich (N11): Bereich unter Menueleiste und Reitern
        // statt Bibliothek. Keine Jobleiste, keine Quellen, kein Raster
        // (sonst ~3 ms `ui()` je Frame fuer unsichtbare Kacheln, N7 Task 16);
        // das Layout bleibt stehen, nach dem Schliessen zeichnet der naechste
        // Frame wieder (Fokus-Rueckgabe wartet darauf). Die Ansage-Region
        // liegt im Bereich. Seiten ohne Katalog (Ordner nicht erreichbar,
        // Warten auf den Lumen-Ordner) gibt es mit offener Lupe nicht;
        // Dialoge (Einfuehrung, Verschieben) zeichnet `draw_dialogs`.
        if self.loupe.is_some() || self.compare.is_some() {
            self.draw_loupe(ui);
            self.draw_compare(ui);
            if let Some(c) = menu {
                self.dispatch(c);
            }
            self.draw_dialogs(ui);
            self.draw_library_dialog(ui.ctx());
            return;
        }
        let mut aktion = None;
        let mut kacheln = Vec::new();
        let mut job_abbruch = Vec::new();
        let mut quelle = None;
        let mut zustand = None;
        let mut karte = None;
        let card_prompt = self.settings.import.card_prompt;
        let paar = self.command_env().pair;
        let mut filter = None;
        let mut stapel = None;
        let now = self.clock.now();
        let liste = self.settings.library.view == LibraryView::List;
        let kachel = clamp_tile(self.settings.library.tile_size);
        let einstellungen = self.settings.library.clone();
        let offen = matches!(self.library.phase(), CatalogPhase::Open);
        // Ablehnung eines auf „nicht erreichbar“ gewaehlten Ordners (N11).
        let ordner_fehler = self
            .folder_pick
            .error
            .clone()
            .filter(|_| self.folder_purpose == Some(crate::storage::FolderPurpose::Recover));
        let fenster_w = ui.ctx().content_rect().width();
        // Hinweis der Bibliothek vor dem Update-Hinweis (je ein Banner unten).
        let notiz = self
            .library_notice
            .clone()
            .or_else(|| self.banner(BannerKind::Update).cloned());
        let mut notiz_aus = banners::BannerOutput::default();
        let mut toast_flaeche = None;
        let export_laufend: Vec<crate::export_worker::ExportProgress> =
            self.export_jobs.open().map(|j| j.progress).collect();
        let gpu_wartet = self.thumbs.gpu_budget_waiting(now);
        let export_wartend = self.export_waiting_bar();
        let export_fertig = self.export_done_job().cloned();
        let mut export_abbruch = Vec::new();
        let mut wartend_abbruch = Vec::new();
        let mut export_aktion = None;
        let schaerfe = self.sharp_line();
        let schaerfe_fertig = self.sharp_done();
        let mut schaerfe_aus = (false, false);
        let lib = &mut self.library;
        if offen
            && (lib.jobs().next().is_some()
                || !export_laufend.is_empty()
                || !export_wartend.is_empty()
                || export_fertig.is_some()
                || schaerfe.is_some()
                || schaerfe_fertig.is_some())
        {
            egui::Panel::bottom("lumen-job-bar")
                .exact_size(job_bar::BAR_H)
                .resizable(false)
                .frame(
                    egui::Frame::NONE
                        .fill(theme::STONE_900)
                        .inner_margin(egui::Margin::symmetric(16, 4)),
                )
                .show(ui, |ui| {
                    let (out, a) = job_bar::show(
                        ui,
                        lib.jobs(),
                        &job_bar::JobBarView {
                            export: &export_laufend,
                            gpu_wartet,
                            waiting: &export_wartend,
                            done: export_fertig.as_ref(),
                            sharp: schaerfe,
                            sharp_done: schaerfe_fertig,
                        },
                    );
                    schaerfe_aus = (out.sharp_cancel, out.sharp_done_close);
                    job_abbruch = out.catalog;
                    export_abbruch = out.export;
                    wartend_abbruch = out.waiting;
                    export_aktion = a;
                });
        }
        if offen && lib.sources_open && fenster_w >= sources::MIN_WINDOW_W {
            egui::Panel::left("lumen-sources")
                .exact_size(sources::WIDTH)
                .resizable(false)
                .frame(
                    egui::Frame::NONE
                        .fill(theme::STONE_900)
                        .inner_margin(egui::Margin::same(12)),
                )
                .show(ui, |ui| {
                    let v = SourcesView {
                        current: einstellungen.source,
                        counts: lib.source_counts(),
                        folders: lib.folders(),
                        expanded: &lib.expanded,
                        menu: lib.folder_menu,
                        has_card: !lib.cards().is_empty(),
                        cards: lib.cards(),
                    };
                    quelle = sources::show(ui, &v);
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme::STONE_950)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ui, |ui| {
                let ganz = ui.max_rect();
                match lib.phase().clone() {
                    CatalogPhase::AwaitFolder => {
                        lib.clear_layout();
                        pages::await_folder(ui);
                    }
                    CatalogPhase::Loading => {
                        lib.clear_layout();
                        pages::loading(ui);
                    }
                    CatalogPhase::Open => {
                        // Breite vor den Leisten: zu schmale Fenster lassen die
                        // Leisten ueberstehen, das Raster nicht.
                        let breite = ui.available_width();
                        let aktiv = einstellungen.filter.is_active();
                        let (gefiltert, gesamt) = lib.totals();
                        let zaehler = lib
                            .loaded()
                            .then(|| states::count_text(gefiltert, gesamt, aktiv));
                        zustand = states::head(ui, zaehler, lib.sources_open);
                        if card_prompt && let Some(c) = lib.banner_card() {
                            ui.add_space(4.0);
                            karte = card_dialog::banner(ui, c);
                        }
                        if lib.watch_limit() {
                            ui.add_space(4.0);
                            states::watch_limit(ui);
                        }
                        let area = ui.available_rect_before_wrap();
                        announce::show_library(ui, area, lib.announcement());
                        if filter_bar::visible(lib.loaded(), lib.ids().len(), &einstellungen.filter)
                        {
                            ui.add_space(4.0);
                            filter = filter_bar::show(
                                ui,
                                &einstellungen.filter,
                                einstellungen.view,
                                kachel,
                            );
                        }
                        // Stapelleiste: Platz fest reserviert (kein Springen).
                        let n = lib.selection().len();
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), batch_bar::BAR_H),
                            egui::Sense::hover(),
                        );
                        if n > 0 {
                            let ids: Vec<ImageId> =
                                lib.selection().ids().into_iter().map(ImageId).collect();
                            let c = batch_bar::common(lib, &ids);
                            let mut zeile = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(rect)
                                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            );
                            stapel = batch_bar::show(&mut zeile, n, c, &mut lib.batch_picker, paar);
                        } else if lib.loaded() && !lib.ids().is_empty() {
                            // N7 Task 14: „Preset anwenden (0)“ steht aus da
                            // (Web: Knopf ohne Auswahl deaktiviert).
                            let mut zeile = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(rect)
                                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            );
                            batch_bar::apply_button(&mut zeile, 0);
                        }
                        if let Some(h) = lib.hidden_notice() {
                            states::hidden_notice(ui, h);
                        }
                        if let Some(e) = lib.last_error().map(str::to_owned)
                            && let Some(a) = states::error(ui, &e, lib.load_failed())
                        {
                            zustand = Some(a);
                        }
                        let leer = states::empty_kind(
                            lib.loaded(),
                            lib.load_failed(),
                            lib.ids().len(),
                            aktiv,
                            einstellungen.source == LibrarySource::All,
                            lib.source_counts().all,
                        );
                        if let Some(k) = leer {
                            lib.clear_layout();
                            if let Some(a) = states::empty(ui, k, !lib.cards().is_empty()) {
                                zustand = Some(a);
                            }
                        } else if lib.load_failed() {
                            lib.clear_layout();
                        } else {
                            // Eigene Flaeche mit der Breite vor den Leisten
                            // (ueberstehende Leisten verbreitern das Raster nicht).
                            let rest = egui::Rect::from_min_size(
                                ui.cursor().min,
                                egui::vec2(breite, ui.available_height()),
                            );
                            let mut flaeche = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(rest)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            kacheln = if liste {
                                list::show_list(&mut flaeche, lib, now)
                            } else {
                                grid::show_grid(&mut flaeche, lib, kachel, now)
                            };
                            ui.advance_cursor_after_rect(flaeche.min_rect());
                        }
                    }
                    CatalogPhase::Failed(e) => {
                        lib.clear_layout();
                        aktion = pages::failure(ui, &e, ordner_fehler.as_deref());
                    }
                    CatalogPhase::Corrupt { .. } => lib.clear_layout(),
                }
                // Hinweis (Laufwerk offline, Datei fehlt) ueber dem Raster.
                if let Some(b) = &notiz {
                    notiz_aus = banners::show_library(ui, ganz, b);
                }
                toast_flaeche = Some(ganz);
            });
        // N7 Task 14: Toast nach Anwenden bzw. Rueckgaengig.
        if let Some(f) = toast_flaeche {
            self.draw_batch_toast(ui, f);
        }
        if let Some(k) = notiz_aus.dismiss {
            if k == BannerKind::Update {
                self.dismiss_banner(k);
            } else {
                self.library_notice = None;
            }
        }
        if let Some(c) = notiz_aus.command {
            self.dispatch(c);
        }
        // Fokuswunsch (Entfernen, Abbrechen): bis das Ziel ihn hat.
        if let Some(t) = self.library.take_focus_try() {
            let id = crate::library::tile_widgets::widget_id(&t);
            if ui.ctx().memory(|m| m.has_focus(id)) {
                self.library.focus_reached();
            } else {
                ui.ctx().memory_mut(|m| m.request_focus(id));
                ui.ctx().request_repaint();
            }
        }
        for a in kacheln {
            self.on_tile_action(a);
        }
        for j in job_abbruch {
            if let Some(port) = self.catalog.as_deref() {
                port.cancel(j);
            }
        }
        for j in export_abbruch {
            self.cancel_export(j);
        }
        self.on_sharp_bar(schaerfe_aus.0, schaerfe_aus.1);
        for n in wartend_abbruch {
            self.cancel_waiting_export(n);
        }
        if let (Some(a), Some(j)) = (export_aktion, &export_fertig) {
            self.on_export_done(j.progress.job, a);
        }
        if let Some(a) = quelle {
            self.on_source_action(a);
        }
        if let Some(a) = karte {
            self.on_card_action(a);
        }
        if let Some(a) = filter {
            self.on_filter_action(a);
        }
        if let Some(a) = stapel {
            self.on_batch_action(a);
        }
        if let Some(a) = zustand {
            self.on_state_action(a);
        }
        if let Some(c) = menu {
            self.dispatch(c);
        }
        if let Some(a) = aktion {
            self.on_page_action(a);
        }
        // Lupe/Vergleich zeichnet der fruehe Ausstieg oben.
        self.draw_dialogs(ui);
        self.draw_library_dialog(ui.ctx());
    }

    /// Marketplace-Bereich (N9 Task 12): zeichnet nur, Aktionen laufen im
    /// naechsten `logic()`.
    fn draw_marketplace(&mut self, ui: &mut egui::Ui, menu: Option<&'static str>) {
        let katalog = self.catalog.is_some() && self.library.is_open();
        let editor = self.session.is_some();
        let aktionen = crate::marketplace::ui::show(ui, &self.marketplace, katalog, editor);
        if !aktionen.is_empty() {
            for a in aktionen {
                match a {
                    // Anmelden/Abmelden ueber den Befehlsbus (Task 13).
                    MktAction::Command(c) => {
                        self.dispatch(c);
                    }
                    // M7.4 (Task 14): Bereich wechseln wie ein Befehl.
                    MktAction::ShowInPresets(id) => self.show_in_presets(id),
                    a => self.marketplace.push_action(a),
                }
            }
            ui.ctx().request_repaint();
        }
        if let Some(c) = menu {
            self.dispatch(c);
        }
        self.draw_dialogs(ui);
    }

    /// Offener Bibliotheks-Dialog (Entfernen, Karten-Hinweis, Import-Fehler).
    fn draw_library_dialog(&mut self, ctx: &egui::Context) {
        if let Some(a) = self
            .library
            .card_dialog()
            .and_then(|d| card_dialog::show(ctx, d))
        {
            self.on_card_action(a);
        }
        let Some(d) = self.library.dialog().cloned() else {
            return;
        };
        match d {
            LibraryDialog::RemoveSelected(sel) => {
                let text = remove::remove_selected_text(sel.len());
                match remove::confirm_dialog(
                    ctx,
                    "selected",
                    &text,
                    Some(strings::REMOVE_SELECTED_HINT),
                    (
                        Some(ids::REMOVE_SELECTED_DIALOG),
                        ids::REMOVE_SELECTED_CONFIRM,
                        ids::REMOVE_SELECTED_CANCEL,
                    ),
                ) {
                    Some(true) => {
                        self.library.set_dialog(None);
                        self.library.selection_mut().clear();
                        self.selection_changed();
                        self.remove_images(sel);
                        self.library
                            .request_widget_focus(ids::LIBRARY_HEADING.to_owned());
                    }
                    Some(false) => self.close_library_dialog(),
                    None => {}
                }
            }
            LibraryDialog::RemoveFolder(id) => {
                let Some(f) = self.library.folders().iter().find(|f| f.id == id).cloned() else {
                    self.library.set_dialog(None);
                    return;
                };
                let text = sources::remove_folder_text(&f.name, f.count_recursive);
                let ok = ids::folder_remove_confirm(id);
                let ab = ids::folder_remove_cancel(id);
                match remove::confirm_dialog(ctx, "folder", &text, None, (None, &ok, &ab)) {
                    Some(true) => {
                        self.library.set_dialog(None);
                        if let Some(port) = self.catalog.as_deref() {
                            let req = self.library.next_req_for(ReqKind::Remove);
                            port.remove_folder(id, req);
                        }
                        if self.settings.library.source == LibrarySource::Folder(id.0) {
                            self.set_library_source(LibrarySource::All);
                        }
                        self.library
                            .request_widget_focus(ids::LIBRARY_HEADING.to_owned());
                    }
                    Some(false) => self.close_library_dialog(),
                    None => {}
                }
            }
            LibraryDialog::CardHint(p) => match import_ui::card_hint(ctx) {
                Some(import_ui::CardHintAnswer::Link) => {
                    self.library.set_dialog(None);
                    self.import_folder_path(p, true);
                }
                Some(import_ui::CardHintAnswer::Copy) => {
                    self.library.set_dialog(None);
                    self.dispatch(cmd::IMPORT_CARD);
                }
                None => {}
            },
            LibraryDialog::ImportResult(sum) => {
                if import_ui::import_result(ctx, &sum) {
                    self.library.set_dialog(None);
                }
            }
        }
    }

    /// Zeichnet einen Frame (`ui()`).
    fn draw(&mut self, ui: &mut egui::Ui) {
        // Nach einem Grafikfehler nur die Seite (keine Texturen des
        // verlorenen Geraets).
        if let Some(p) = &self.lost {
            ui::lost_page(ui, &p.text());
            return;
        }
        let modell = self.menu_model();
        let menu = egui::Panel::top("lumen-menu")
            .show(ui, |ui| ui::menu_bar(ui, &modell))
            .inner;
        // Umschalter Bibliothek/Editor nur mit Katalog (N6).
        if self.catalog.is_some() {
            let editor_an = self
                .commands
                .is_enabled(cmd::VIEW_EDITOR, &self.command_env());
            let view = self.view;
            let marketplace = self.net.is_some();
            let overlay = self.loupe.is_some() || self.compare.is_some();
            let wahl = egui::Panel::top("lumen-view-tabs")
                .show(ui, |ui| {
                    pages::view_tabs(ui, view, editor_an, marketplace, overlay)
                })
                .inner;
            if let Some(v) = wahl {
                self.dispatch(match v {
                    MainView::Library => cmd::VIEW_LIBRARY,
                    MainView::Editor => cmd::VIEW_EDITOR,
                    MainView::Marketplace => cmd::VIEW_MARKETPLACE,
                });
            }
        }
        if self.view == MainView::Library {
            self.draw_library(ui, menu);
            return;
        }
        if self.view == MainView::Marketplace {
            self.draw_marketplace(ui, menu);
            return;
        }
        // Lupe aus dem Editor (N7 Task 15, `OpenedFrom::Editor`): Bereich
        // unter Menueleiste und Reitern statt Editor (N11), Dialoge darueber.
        if self.loupe.is_some() {
            self.draw_loupe(ui);
            if let Some(c) = menu {
                self.dispatch(c);
            }
            self.draw_dialogs(ui);
            return;
        }
        self.draw_editor_job_bar(ui);
        let eingabe = self.viewport_input();
        // Tab-Reihenfolge: Viewport vor der Seitenleiste (angemeldet im
        // Platz des zentralen Bereichs).
        let flaeche_vp = eingabe.is_some().then(|| {
            let rest = ui.available_rect_before_wrap();
            let zentral = egui::Rect::from_min_max(
                rest.min,
                egui::pos2(rest.max.x - sidebar::WIDTH, rest.max.y),
            );
            viewport::register(ui, zentral)
        });
        // Liegt noch ein Modal (Lupe aus dem Editor, bis zum Ende ihres
        // letzten Frames) darueber, verwirft egui die Fokusanfrage: dann im
        // naechsten Frame (N7 Task 15).
        if let Some(r) = &flaeche_vp
            && self.focus_viewport
        {
            if ui.ctx().memory(|m| m.is_above_modal_layer(r.layer_id)) {
                self.focus_viewport = false;
                r.request_focus();
            } else if self.loupe.is_none() && self.compare.is_none() && !self.dialog_open() {
                // Das Modal ist schon zu, egui kennt seine Ebene noch bis
                // zum Ende des Frames: naechsten Frame sicher bestellen
                // (ohne Eingabe kaeme sonst keiner, KWin/DPMS; Review R2
                // app-loupe, Finding 6). Ein noch offener Dialog bestellt
                // beim Schliessen selbst einen Frame.
                ui.ctx().request_repaint();
            }
        }
        // Overlays direkt nach dem Viewport anmelden (Tab-Reihenfolge,
        // `ui::overlay`), mit dem Viewport-Platz des letzten Frames. Die
        // Kind-Ebene entsteht in jedem Frame: `new_child` zaehlt die
        // Auto-IDs des Elternteils weiter, sonst wechselten die IDs spaeterer
        // Widgets mit der Bearbeitbarkeit (Fokusverlust beim Blaettern).
        let platz = self
            .viewport_rect
            .or(flaeche_vp.as_ref().map(|r| r.rect))
            .unwrap_or_else(|| ui.max_rect());
        let mut ebene = ui.new_child(egui::UiBuilder::new().max_rect(platz));
        ebene.set_clip_rect(platz);
        let overlay_aus = match (&eingabe, &flaeche_vp) {
            (Some(e), Some(_)) if self.editable() => {
                let bild = viewport::image_rect(platz, e.layout_size, self.view_ui.view);
                self.overlay_ctx(bild)
                    .map(|c| overlay::show(&mut ebene, &c, &self.state, &mut self.view_ui))
            }
            _ => None,
        };
        self.on_overlay(overlay_aus);
        // Vorlage fuer das Zeichnen (Bildrechteck kommt aus dem Viewport).
        let overlay_vorlage = if self.editable() {
            self.overlay_ctx(lumen_core::editor::view::Rect {
                min: [0.0, 0.0],
                size: [0.0, 0.0],
            })
        } else {
            None
        };
        let overlay_maske = self.state.selected_mask().cloned();
        // Werkzeugleiste nur mit Bild (Spec „Werkzeugleiste“).
        let leiste = eingabe.as_ref().map(|e| self.toolbar_model(e.layout_size));
        let position = self.position_text();
        let gespeichert_nicht = matches!(self.autosave.status(), SaveStatus::Failed { .. });
        let ziehen = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let seite = self.sidebar(ui);
        let klemmen = eingabe.is_some() && std::mem::take(&mut self.pan_klemmen);
        let (leer, banner_aus, leiste_aus, ansicht) = egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::STONE_950))
            .show(ui, |ui| {
                let flaeche = ui.available_rect_before_wrap();
                self.viewport_rect = Some(flaeche);
                let (ansicht, leer) = match (&eingabe, &flaeche_vp) {
                    (Some(e), Some(r)) => {
                        if klemmen {
                            // Crop-Modus verlassen: Schwenk auf die neue
                            // Bildgroesse (Spec „Crop-Modus“).
                            self.view_ui.view =
                                viewport::clamp_pan(self.view_ui.view, flaeche, e.layout_size);
                        }
                        let mut ebene = |p: &egui::Painter, bild| {
                            if let Some(c) = overlay_vorlage {
                                overlay::paint(
                                    p,
                                    &OverlayCtx { image: bild, ..c },
                                    overlay_maske.as_ref(),
                                );
                            }
                        };
                        (
                            Some(viewport::show(ui, &mut self.view_ui, e, r, &mut ebene)),
                            false,
                        )
                    }
                    _ => (None, ui::empty_state(ui, self.drop_hint)),
                };
                // Ueber dem Bild (spaeter gezeichnet = ihre Knoepfe bekommen
                // den Klick vor dem Viewport).
                let leiste_aus = leiste.as_ref().map(|m| toolbar::show(ui, flaeche, m));
                let banner_aus = banners::show(
                    ui,
                    flaeche,
                    &banners::BannerView {
                        banners: &self.banners,
                        save_failed: gespeichert_nicht,
                        position: &position,
                        toolbar: leiste.is_some(),
                    },
                );
                if eingabe.is_some() {
                    announce::show(ui, flaeche, &self.announcement);
                }
                if ziehen {
                    ui::drop_zone(ui, flaeche);
                }
                (leer, banner_aus, leiste_aus, ansicht)
            })
            .inner;
        let gezeigt = ansicht.is_some();
        self.image_rect = ansicht.and_then(|a| a.image_rect);
        if let Some(a) = ansicht {
            let now = self.clock.now();
            for _ in 0..a.interactions {
                self.interaction(now);
            }
            if let Some(uv) = a.picked {
                self.pick_at(uv);
            }
        }
        if let Some(k) = banner_aus.dismiss {
            self.dismiss_banner(k);
        }
        // Bypass-Knopf: an beim Halten, aus beim Loslassen (Loslassen ist
        // nie gesperrt).
        let halten = leiste_aus.is_some_and(|l| l.bypass_hold);
        if halten != self.bypass_button {
            self.bypass_button = halten;
            self.dispatch(if halten {
                cmd::VIEW_BYPASS_ON
            } else {
                cmd::VIEW_BYPASS_OFF
            });
        }
        let von_leiste = menu.is_none() && banner_aus.command.is_none();
        let befehl = menu
            .or(banner_aus.command)
            .or(leiste_aus.and_then(|l| l.command))
            .or(leer.then_some(cmd::FILE_OPEN));
        if let Some(c) = befehl {
            // Ausloeser des Preset-Dialogs (Fokus-Rueckgabe beim Schliessen).
            self.preset_from_button = von_leiste && c == cmd::PRESETS_OPEN;
            self.dispatch(c);
            self.preset_from_button = false;
        }
        // Toast nach Anwenden bzw. Rueckgaengig auch im Editor (der Befehl
        // „Preset-Anwendung rückgängig“ liegt unter „Bearbeiten“, Spec:
        // Ansage und Toast; Abschluss-Review R2 app-data 6), ueber der
        // Werkzeugleiste.
        if let Some(f) = self.viewport_rect {
            let unten = (f.max.y - toolbar::MARGIN - toolbar::HEIGHT).max(f.min.y);
            let ueber_leiste = egui::Rect::from_min_max(f.min, egui::pos2(f.max.x, unten));
            self.draw_batch_toast(ui, ueber_leiste);
        }
        // Lupe aus dem Editor: frueher Ausstieg nach den Leisten.
        self.draw_dialogs(ui);
        if let Some(d) = self.diag.as_mut()
            && gezeigt
            && self
                .session
                .as_ref()
                .is_some_and(|s| s.preview_installed || s.proxy_installed)
        {
            d.on_painted(self.clock.now());
        }
        if let Some(id) = seite.toggled {
            self.toggle_section(&id);
        }
        match seite.mask_action {
            Some(MaskListAction::Select(id)) => self.select_mask(Some(&id)),
            Some(MaskListAction::Delete(id)) => self.remove_mask(&id),
            None => {}
        }
        // Ein Regler verschwand mitten im Ziehen (Sektion zu, Bildwechsel):
        // Drag-Proxy aus.
        if self.drag
            && !seite.panel.drag_active
            && !self.events.interacting()
            && self.key_drag_until.is_none()
        {
            self.set_drag(false);
        }
        // Bestellter Readback: `logic()` stellt ihn im naechsten Frame; eine
        // Aenderung aus `ui()` rendert `logic()` im naechsten Frame.
        if self.readback_wanted.is_some() || (self.dirty && self.render_ready()) {
            ui.ctx().request_repaint();
        }
    }
}

// Lupe (N7 Task 4): Verdrahtung in eigener Datei, braucht die privaten
// Felder von `LumenApp`.
#[path = "loupe/compare_app.rs"]
mod compare_app;
#[path = "loupe/app.rs"]
mod loupe_app;

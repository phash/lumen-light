//! Zustand der Bibliothek gegenueber dem Katalog (Plan N6 Task 12). Alle
//! Katalog-Ereignisse laufen nur aus `logic()` durch `handle`; `ui()` liest
//! nur `rows.peek` und `textures.get` (Builder-Ruling 8).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use lumen_catalog::query::{LibraryQuery, Source};
use lumen_catalog::{
    CardId, CardInfo, CatalogEvent, FolderId, FolderNode, ImageId, ImportId, JobId, JobKind,
    JobProgress, JobSummary, OpenError, VolumeStatus,
};
use lumen_core::library::meta::{ImageFlag, ImageMetaPatch, announce_patch};
use lumen_core::library::selection::Selection;

use crate::catalog_bridge::CatalogPort;
use crate::catalog_bridge::row_cache::{ROW_CACHE_CAP, RowCache};
use crate::catalog_bridge::textures::TextureLru;
use crate::catalog_bridge::thumb_io::{HIRES_MIN_DEVICE_PX, ThumbIo, ThumbLoaded};
use crate::clock::Millis;
use crate::events::AppEvent;
use crate::io_worker::Waker;
use crate::library::anchor::anchor_offset;
use crate::library::card_dialog::{self, CardDialog};
use crate::library::import_ui;
use crate::library::meta_controls::PickerState;
use crate::settings::{LibrarySource, Settings};
use crate::strings;

/// Versuche, einen Fokuswunsch (`request_widget_focus`) zu erfuellen.
pub const FOCUS_TRIES: u8 = 8;
/// Nach so vielen neuen 1600ern raeumt `logic()` erneut (`evict_1600`).
pub const EVICT_EVERY_1600: u32 = 50;
const MIB: u64 = 1024 * 1024;
/// Seitengroesse der Zeilenabrufe (Spec „Virtualisierung“).
pub const PAGE_IDS: usize = 256;
/// Unbeantworteter Seitenabruf wird nach so vielen ms erneut gestellt.
pub const PAGE_RETRY_MS: Millis = 2_000;
/// Generation der Auffrisch-Abrufe (`fetch_rows` einzelner Zeilen nach
/// `ImagesChanged`, Oeffnen, Blaettern): ihre `Rows` aktualisieren nur den
/// Zeilen-Cache und zaehlen nie als Antwort eines Seitenabrufs (Review r2
/// APPLIBRARY-1; der Export nutzt `u64::MAX`).
pub const REFRESH_ROWS_GENERATION: u64 = u64::MAX - 1;
/// Cache-Leser nicht verfuegbar: so lange warten, bevor dasselbe
/// Vorschaubild erneut angefordert wird.
pub const THUMB_RETRY_MS: Millis = 1_000;
/// Neuabfrage nach `ImagesAdded` hoechstens so oft (Spec „Raster“).
pub const REQUERY_MIN_MS: Millis = 500;
/// Solange der Nutzer in den letzten so vielen ms gescrollt hat, wartet
/// die Neuabfrage ...
pub const SCROLL_QUIET_MS: Millis = 300;
/// ... hoechstens so lange.
pub const SCROLL_HOLD_MAX_MS: Millis = 2_000;

/// Gezeichnetes Raster bzw. Liste (aus `ui()`, fuer Tasten und Anker).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLayout {
    /// Spalten (Liste 1).
    pub cols: usize,
    /// Zeilenabstand in logischen Pixeln (Kachel/Zeile plus Luecke).
    pub row_h: f32,
    /// Sichtbare Hoehe des Scrollbereichs.
    pub view_h: f32,
}

/// Zahlen der Quellenleiste (`CatalogEvent::SourceCounts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceCounts {
    pub all: u64,
    /// Juengster Import mit Bildern und seine heutige Bildzahl.
    pub last_import: Option<(ImportId, u64)>,
    pub missing: u64,
}

/// Offener Dialog bzw. offenes Menue der Bibliothek (Task 15); hoechstens
/// einer zugleich.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryDialog {
    /// „n Bilder aus dem Katalog entfernen?“ (`builtin.library.remove_selected`).
    RemoveSelected(Vec<ImageId>),
    /// „Ordner „Fotos“ mit … aus dem Katalog entfernen?“.
    RemoveFolder(FolderId),
    /// Ordner auf einer Karte (A23): „Trotzdem verknüpfen“ / „Von Karte
    /// importieren“.
    CardHint(PathBuf),
    /// Ergebnis eines Imports mit Fehlern (`import-result`).
    ImportResult(JobSummary),
}

/// Art einer Anfrage mit Antwort `MetaDone` (Fehlertexte und Aufraeumen
/// je Art).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReqKind {
    /// Bewertung/Label/Markierung (und alles ohne eigene Art).
    Meta,
    /// Bilder bzw. Ordner aus dem Katalog entfernen.
    Remove,
    /// Fotowurzel des Kamera-Imports setzen (Ordner anlegen).
    PhotoRoot,
}

/// Herkunft von `last_error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ErrSource {
    /// Abfrage unbeantwortet gescheitert (`library-retry`).
    Load,
    /// Seitenabruf gescheitert (Raster bleibt, Seite wird erneut gestellt).
    Page,
    Req(ReqKind),
}

/// Stand des Katalogs aus Sicht der App.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogPhase {
    /// Erster Start (N11, `AwaitFolder`): noch kein Katalog, bis der
    /// Lumen-Ordner feststeht; Platzhalter statt Fehlerseite.
    AwaitFolder,
    /// Bis `Opened`/`OpenFailed` (auch nach `restore_backup`/`recreate`).
    Loading,
    Open,
    /// Oeffnen gescheitert (ausser beschaedigt): Fehlerseite.
    Failed(OpenError),
    /// Beschaedigt (beim Oeffnen oder im Betrieb): Dialog `catalog-corrupt`.
    Corrupt {
        backup: Option<PathBuf>,
    },
}

pub struct LibraryState<T> {
    phase: CatalogPhase,
    pub rows: RowCache,
    pub textures: TextureLru<T>,
    thumb_io: Option<ThumbIo>,
    /// Zuletzt gewuenschte Geraetepixel je Bild.
    wanted: HashMap<ImageId, u32>,
    /// Auftraege, solange `lumen-thumb-io` noch nicht laeuft.
    queued: Vec<(ImageId, u32)>,
    /// Bilder ohne Eintrag im Cache (Platzhalter).
    no_thumb: HashSet<ImageId>,
    /// `want_1600` gestellt (einmal je Bild), Wert = schon als neu gezaehlt.
    asked_1600: HashMap<ImageId, bool>,
    /// Neue 1600er seit der letzten Raeumung.
    stored_1600: u32,
    generation: u64,
    ids: Vec<ImageId>,
    filtered_total: usize,
    source_total: usize,
    /// Letzter Fehler (Abfrage, Meta) fuer `library-error` (Task 14/15).
    last_error: Option<String>,
    /// Herkunft von `last_error` (geloescht beim naechsten Erfolg derselben
    /// Art).
    last_error_src: Option<ErrSource>,
    /// Art je ausstehender `MetaDone`-Kennung (ohne Eintrag: `Meta`).
    req_kinds: HashMap<u64, ReqKind>,
    /// Generation der letzten beantworteten Abfrage.
    answered: u64,
    /// Geaenderte, nicht gecachte Bilder mit laufendem Seitenabruf: nach
    /// dessen Antwort erneut holen (Antwort kann aelter sein).
    changed_inflight: HashSet<ImageId>,
    /// Generation, fuer die wegen fehlender Zeilen schon neu abgefragt
    /// wurde (hoechstens einmal je Generation).
    missing_requery_gen: u64,
    /// Cache-Leser nicht verfuegbar: erneuter Versuch fruehestens dann.
    thumb_retry_at: HashMap<ImageId, Millis>,
    /// Entfernte Bilder (spaete Ladeergebnisse verwerfen).
    removed: HashSet<ImageId>,
    // ----- Raster und Liste (Task 14) -----
    /// Position je ID in `ids`.
    index: HashMap<ImageId, usize>,
    selection: Selection,
    /// Aktive Kachel (Roving-Tab-Halt); fehlt sie, gilt Index 0.
    active: Option<ImageId>,
    /// Letzte Ansage fuer `library-announce`.
    announcement: String,
    /// `LIBRARY_OPEN_EDITOR` angefordert (`logic()` oeffnet, Task 16).
    open_request: Option<ImageId>,
    /// Bilder mit Meta-Aenderung, die bis zum Filterwechsel sichtbar bleiben.
    sticky: Vec<ImageId>,
    /// Dieselben IDs als Menge (Stapel-Meta ohne quadratischen Aufwand).
    sticky_set: HashSet<ImageId>,
    meta_seq: u64,
    /// Seitenabrufe (erste ID der Seite -> Zeitpunkt des letzten Abrufs,
    /// Wiederholung fruehestens nach `PAGE_RETRY_MS`; `Millis::MAX` = bis
    /// zur Antwort der Neuabfrage nicht).
    inflight: HashMap<usize, Millis>,
    /// Noch unbeantwortete Seitenabrufe der aktuellen Generation mit den
    /// angefragten IDs (Review r2 APPLIBRARY-1: nur deren Antwort zaehlt,
    /// und eine Luecke ist eine angefragte ID, die in der Antwort fehlt,
    /// nicht eine vom Zeilen-Cache verdraengte Zeile).
    pending_pages: HashMap<usize, Vec<ImageId>>,
    /// Zuletzt an `prioritize` gemeldete IDs (sichtbare, dann Vorlauf).
    prioritized: Vec<ImageId>,
    /// Aus `ui()`: Raster-Geometrie, Scroll-Position, sichtbare IDs.
    layout: Option<GridLayout>,
    scroll_offset: f32,
    visible: Vec<ImageId>,
    /// Naechster Frame setzt die Scroll-Position (Anker, Tasten).
    scroll_request: Option<f32>,
    /// `scroll_request` ist ein Sprung (Tasten, Anker, Tests): `tick_view`
    /// fordert die Kacheln des Ziels vorab an. Fortlaufendes Scrollen
    /// (`request_scroll_continuous`, Bench-Treiber) nicht, wie Mausrad und
    /// Rollbalken in egui.
    scroll_jump: bool,
    /// Kachel, die den Fokus bekommt, sobald sie gezeichnet ist.
    focus_request: Option<ImageId>,
    /// Farblabel-Menues je Kachel/Zeile.
    pub pickers: HashMap<ImageId, PickerState>,
    /// Uhrzeit des laufenden Frames (`set_now`, nur `logic()`).
    now: Millis,
    last_query_at: Millis,
    /// Erstes noch nicht abgefragtes `ImagesAdded`.
    added_since: Option<Millis>,
    last_user_scroll: Option<Millis>,
    /// Angeforderte, noch nicht geladene Vorschaubilder.
    loading: HashSet<ImageId>,
    /// Geraetepixel der sichtbaren Vorschaubilder.
    thumb_px: u32,
    // ----- Leisten, Zustaende, Import (Task 15) -----
    folders: Vec<FolderNode>,
    counts: SourceCounts,
    volumes: Vec<VolumeStatus>,
    /// Erkannte Karten in Reihenfolge der Erkennung.
    cards: Vec<CardInfo>,
    jobs: BTreeMap<JobId, JobProgress>,
    /// Erste Antwort der aktuellen Abfrage da.
    loaded: bool,
    /// Letzte Abfrage gescheitert (`library-retry`).
    load_failed: bool,
    hidden_last_import: usize,
    /// In dieser Sitzung endete ein Import (`import-hidden-notice`).
    imported_this_session: bool,
    /// Der Katalog konnte nicht alle Ordner ueberwachen (Banner
    /// `watch-limit`, bleibt fuer die Sitzung).
    watch_limit: bool,
    /// Gespeicherte Ordner-Quelle gibt es nicht mehr (die App setzt „Alle“).
    source_reset: bool,
    /// Aus der App gestartete Ordner-Importe (Meldung „schon im Katalog“).
    started_imports: HashMap<JobId, PathBuf>,
    /// Bestaetigung „Aus Katalog entfernen?“ an dieser Kachel/Zeile.
    confirm_delete: Option<ImageId>,
    /// Test-ID, die den Fokus bekommen soll (bis sie ihn hat, hoechstens
    /// einige Frames).
    pending_focus: Option<(String, u8)>,
    dialog: Option<LibraryDialog>,
    /// Kamera-Import-Dialog (Task 17), zaehlt als offener Dialog.
    card_dialog: Option<CardDialog>,
    /// Banner „Speicherkarte … erkannt“ fuer diese Karten ausgeblendet.
    card_dismissed: HashSet<CardId>,
    /// Kamera-Importe aus dem Dialog: geplante Fotos (Ende-Ansage) und
    /// Ziel (Ablehnung „auf Karte“, Review r2 CATALOGA-4).
    card_imports: HashMap<JobId, (u64, PathBuf)>,
    /// Vom Katalog als „auf Karte“ abgelehnte Fotowurzel: die App nimmt
    /// sie aus den Einstellungen (`take_rejected_photo_root`).
    rejected_photo_root: Option<PathBuf>,
    /// Letzte `set_photo_root`-Anfrage (Kennung, Pfad): nur ihre Antwort
    /// zaehlt, spaete Antworten frueherer Ziele nicht (Review r2
    /// APPLIBRARY-4).
    photo_root_req: Option<(u64, PathBuf)>,
    /// Nach einem Kamera-Import auf „Letzter Import“ wechseln (einmal).
    switch_last_import: bool,
    /// Quellenleiste eingeblendet.
    pub sources_open: bool,
    /// Aufgeklappte Ordner.
    pub expanded: HashSet<FolderId>,
    /// Offenes Ordner-Menue.
    pub folder_menu: Option<FolderId>,
    /// Farblabel-Menue der Stapelleiste.
    pub batch_picker: PickerState,
}

impl<T> Default for LibraryState<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Abfrage aus den Einstellungen (Quelle, Filter), ohne Sticky.
pub fn query_from(settings: &Settings) -> LibraryQuery {
    let source = match settings.library.source {
        LibrarySource::All => Source::All,
        LibrarySource::LastImport => Source::LastImport,
        LibrarySource::Missing => Source::Missing,
        LibrarySource::Folder(id) => Source::Folder {
            id: FolderId(id),
            recursive: true,
        },
    };
    LibraryQuery {
        source,
        filter: settings.library.filter.clone(),
        sticky: Vec::new(),
    }
}

impl<T> LibraryState<T> {
    pub fn new() -> Self {
        LibraryState {
            phase: CatalogPhase::Loading,
            rows: RowCache::new(),
            textures: TextureLru::new(),
            thumb_io: None,
            wanted: HashMap::new(),
            queued: Vec::new(),
            no_thumb: HashSet::new(),
            asked_1600: HashMap::new(),
            stored_1600: 0,
            generation: 0,
            ids: Vec::new(),
            filtered_total: 0,
            source_total: 0,
            last_error: None,
            last_error_src: None,
            req_kinds: HashMap::new(),
            answered: 0,
            changed_inflight: HashSet::new(),
            missing_requery_gen: 0,
            thumb_retry_at: HashMap::new(),
            removed: HashSet::new(),
            index: HashMap::new(),
            selection: Selection::default(),
            active: None,
            announcement: String::new(),
            open_request: None,
            sticky: Vec::new(),
            sticky_set: HashSet::new(),
            meta_seq: 0,
            inflight: HashMap::new(),
            pending_pages: HashMap::new(),
            prioritized: Vec::new(),
            layout: None,
            scroll_offset: 0.0,
            visible: Vec::new(),
            scroll_request: None,
            scroll_jump: false,
            focus_request: None,
            pickers: HashMap::new(),
            now: 0,
            last_query_at: 0,
            added_since: None,
            last_user_scroll: None,
            loading: HashSet::new(),
            thumb_px: 0,
            folders: Vec::new(),
            counts: SourceCounts::default(),
            volumes: Vec::new(),
            cards: Vec::new(),
            card_dialog: None,
            card_dismissed: HashSet::new(),
            card_imports: HashMap::new(),
            rejected_photo_root: None,
            photo_root_req: None,
            switch_last_import: false,
            jobs: BTreeMap::new(),
            loaded: false,
            load_failed: false,
            hidden_last_import: 0,
            imported_this_session: false,
            watch_limit: false,
            source_reset: false,
            started_imports: HashMap::new(),
            confirm_delete: None,
            pending_focus: None,
            dialog: None,
            sources_open: true,
            expanded: HashSet::new(),
            folder_menu: None,
            batch_picker: PickerState::default(),
        }
    }

    pub fn phase(&self) -> &CatalogPhase {
        &self.phase
    }

    pub fn is_open(&self) -> bool {
        self.phase == CatalogPhase::Open
    }

    /// Nach `restore_backup`/`recreate`: warten auf die Antwort. Alles aus
    /// dem alten Katalog verfaellt (Zeilen, Texturen, Auswahl, Sticky,
    /// Lade- und Seitenstand; IDs koennen neu vergeben werden); UI-Vorlieben
    /// (Leisten, aufgeklappte Ordner) bleiben. Die Generation zaehlt weiter.
    pub fn set_loading(&mut self) {
        self.phase = CatalogPhase::Loading;
        self.reset_catalog_state();
    }

    /// Start ohne Katalog (N11, `AwaitFolder`): Platzhalter, bis die App den
    /// Katalog im festgelegten Lumen-Ordner oeffnet (dann `set_loading`).
    pub fn set_await_folder(&mut self) {
        self.phase = CatalogPhase::AwaitFolder;
    }

    fn reset_catalog_state(&mut self) {
        self.rows = RowCache::new();
        self.textures = TextureLru::new();
        // Neuer Leser beim naechsten `start_thumb_io` (Cache-Datei kann neu
        // sein); `Drop` wartet nicht auf den Rueckstand.
        self.thumb_io = None;
        self.wanted.clear();
        self.queued.clear();
        self.no_thumb.clear();
        self.asked_1600.clear();
        self.stored_1600 = 0;
        self.generation += 1;
        self.ids.clear();
        self.filtered_total = 0;
        self.source_total = 0;
        self.last_error = None;
        self.last_error_src = None;
        self.req_kinds.clear();
        self.changed_inflight.clear();
        self.thumb_retry_at.clear();
        self.removed.clear();
        self.index.clear();
        self.selection = Selection::default();
        self.active = None;
        self.open_request = None;
        self.sticky.clear();
        self.sticky_set.clear();
        self.inflight.clear();
        self.pending_pages.clear();
        self.prioritized.clear();
        self.visible.clear();
        self.scroll_request = None;
        self.focus_request = None;
        self.pickers.clear();
        self.added_since = None;
        self.loading.clear();
        self.loaded = false;
        self.load_failed = false;
        self.confirm_delete = None;
        self.folders.clear();
        self.counts = SourceCounts::default();
        self.folder_menu = None;
        self.dialog = None;
    }

    /// Beschaedigt im Betrieb: Sicherung nachtragen (die App kennt den
    /// Datenordner).
    pub fn set_corrupt_backup(&mut self, backup: Option<PathBuf>) {
        if let CatalogPhase::Corrupt { backup: b } = &mut self.phase {
            *b = backup;
        }
    }

    /// Sortierte IDs der letzten Abfrage.
    pub fn ids(&self) -> &[ImageId] {
        &self.ids
    }

    /// (gefiltert, Quelle gesamt) der letzten Abfrage.
    pub fn totals(&self) -> (usize, usize) {
        (self.filtered_total, self.source_total)
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Hat das Bild keinen Eintrag im Vorschaubild-Cache?
    pub fn no_thumb(&self, id: ImageId) -> bool {
        self.no_thumb.contains(&id)
    }

    /// Auftraege, die auf `lumen-thumb-io` warten.
    pub fn queued_requests(&self) -> &[(ImageId, u32)] {
        &self.queued
    }

    /// `lumen-thumb-io` starten (nach `Opened`, einmal).
    /// Laeuft `lumen-thumb-io` (N11 Testhaken)?
    pub fn thumb_io_started(&self) -> bool {
        self.thumb_io.is_some()
    }

    pub fn start_thumb_io(&mut self, db: PathBuf, waker: Waker) {
        if self.thumb_io.is_none() {
            self.thumb_io = Some(ThumbIo::new(db, waker));
        }
    }

    // ----- Leisten, Zustaende, Import (Task 15) -----

    pub fn folders(&self) -> &[FolderNode] {
        &self.folders
    }

    pub fn source_counts(&self) -> SourceCounts {
        self.counts
    }

    pub fn volumes(&self) -> &[VolumeStatus] {
        &self.volumes
    }

    /// Erkannte Karten in Reihenfolge der Erkennung.
    pub fn cards(&self) -> &[CardInfo] {
        &self.cards
    }

    /// Laufende Jobs (nach Kennung).
    pub fn jobs(&self) -> impl Iterator<Item = &JobProgress> {
        self.jobs.values()
    }

    /// Erste Antwort der aktuellen Abfrage da?
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    pub fn load_failed(&self) -> bool {
        self.load_failed
    }

    /// Hinweis `import-hidden-notice`: Zahl der ausgeblendeten Bilder des
    /// letzten Imports, nur nach einem Import dieser Sitzung.
    pub fn hidden_notice(&self) -> Option<usize> {
        (self.imported_this_session && self.hidden_last_import > 0)
            .then_some(self.hidden_last_import)
    }

    /// Gespeicherte Ordner-Quelle verschwunden: einmal `true`, danach
    /// zurueckgesetzt.
    pub fn take_source_reset(&mut self) -> bool {
        std::mem::take(&mut self.source_reset)
    }

    /// Ordner-Import aus der App merken (Meldung „schon im Katalog“).
    pub fn note_import_started(&mut self, job: JobId, root: PathBuf) {
        self.started_imports.insert(job, root);
    }

    pub fn confirm_delete(&self) -> Option<ImageId> {
        self.confirm_delete
    }

    pub fn set_confirm_delete(&mut self, id: Option<ImageId>) {
        self.confirm_delete = id;
    }

    /// Fokus auf das Steuerelement mit dieser Test-ID (bis es ihn hat,
    /// hoechstens `FOCUS_TRIES` Frames).
    pub fn request_widget_focus(&mut self, test_id: String) {
        self.pending_focus = Some((test_id, FOCUS_TRIES));
    }

    /// Ausstehender Fokuswunsch (ein Versuch je Aufruf).
    pub fn take_focus_try(&mut self) -> Option<String> {
        let (t, n) = self.pending_focus.take()?;
        if n > 1 {
            self.pending_focus = Some((t.clone(), n - 1));
        }
        Some(t)
    }

    /// Fokuswunsch erfuellt.
    pub fn focus_reached(&mut self) {
        self.pending_focus = None;
    }

    pub fn pending_focus(&self) -> Option<&str> {
        self.pending_focus.as_ref().map(|(t, _)| t.as_str())
    }

    pub fn dialog(&self) -> Option<&LibraryDialog> {
        self.dialog.as_ref()
    }

    pub fn set_dialog(&mut self, d: Option<LibraryDialog>) {
        self.dialog = d;
    }

    /// Ein modaler Dialog der Bibliothek ist offen.
    pub fn dialog_open(&self) -> bool {
        self.dialog.is_some() || self.card_dialog.is_some()
    }

    // ----- Kamera-Import (Task 17) -----

    pub fn card_dialog(&self) -> Option<&CardDialog> {
        self.card_dialog.as_ref()
    }

    pub fn card_dialog_mut(&mut self) -> Option<&mut CardDialog> {
        self.card_dialog.as_mut()
    }

    pub fn set_card_dialog(&mut self, d: Option<CardDialog>) {
        self.card_dialog = d;
    }

    /// Karte fuer das Banner: die zuletzt erkannte, nicht ausgeblendete.
    pub fn banner_card(&self) -> Option<&CardInfo> {
        self.cards
            .iter()
            .rev()
            .find(|c| !self.card_dismissed.contains(&c.id))
    }

    /// Banner fuer diese Karte ausblenden (bis zum Aushaengen).
    pub fn dismiss_card_banner(&mut self, id: CardId) {
        self.card_dismissed.insert(id);
    }

    /// Kamera-Import aus dem Dialog gestartet (geplante Fotos, Ziel).
    pub fn note_card_import(&mut self, job: JobId, planned: u64, target: PathBuf) {
        self.card_imports.insert(job, (planned, target));
    }

    /// Die App schickt `set_photo_root(path, req)`: nur die Antwort auf die
    /// zuletzt gemeldete Anfrage aendert Dialog und Einstellungen.
    pub fn note_photo_root_req(&mut self, req: u64, path: PathBuf) {
        self.photo_root_req = Some((req, path));
    }

    /// Fotowurzel, die der Katalog als „auf Karte“ ablehnte (einmal); die
    /// App entfernt sie aus `import.photo_root` (Review r2 APPLIBRARY-5).
    pub fn take_rejected_photo_root(&mut self) -> Option<PathBuf> {
        self.rejected_photo_root.take()
    }

    /// Nach einem Kamera-Import: einmal `true` (die App wechselt auf
    /// „Letzter Import“).
    pub fn take_switch_last_import(&mut self) -> bool {
        std::mem::take(&mut self.switch_last_import)
    }

    /// Naechste Kennung fuer `remove_images`/`remove_folder` (gleiche Folge
    /// wie `set_meta`, Antwort jeweils `MetaDone`).
    pub fn next_req(&mut self) -> u64 {
        self.meta_seq += 1;
        self.meta_seq
    }

    /// Naechste Kennung fuer eine Anfrage der Art `k` (Fehlertext und
    /// Aufraeumen der Meldung je Art).
    pub fn next_req_for(&mut self, k: ReqKind) -> u64 {
        let req = self.next_req();
        if k != ReqKind::Meta {
            self.req_kinds.insert(req, k);
        }
        req
    }

    /// Wurzelordner, die online sind (F5 ohne Ordner-Quelle).
    pub fn online_roots(&self) -> Vec<FolderId> {
        self.folders
            .iter()
            .filter(|f| f.is_root && !f.offline)
            .map(|f| f.id)
            .collect()
    }

    /// Liegt `path` auf einer erkannten Karte?
    pub fn card_root_for(&self, path: &std::path::Path) -> Option<PathBuf> {
        import_ui::card_root_for(path, &self.cards, &self.volumes)
    }

    /// Wurzeln aller erkannten Karten (Karten und eingehaengte Karten-
    /// Volumes), ohne Dateizugriff: fuer Pruefungen auf einem Hilfs-Thread
    /// (`lumen_catalog::card::on_card`, YAML-Export).
    pub fn card_roots(&self) -> Vec<PathBuf> {
        self.cards
            .iter()
            .map(|c| c.root.clone())
            .chain(
                self.volumes
                    .iter()
                    .filter(|v| v.is_card && v.online)
                    .map(|v| v.mount_path.clone()),
            )
            .collect()
    }

    /// Liegt das Schreibziel `path` auf einer Karte (auch kanonisch, ueber
    /// Symlinks)? Liest das Dateisystem, nur aus `logic()`.
    pub fn card_root_for_target(&self, path: &std::path::Path) -> Option<PathBuf> {
        import_ui::card_root_for_target(path, &self.cards, &self.volumes)
    }

    /// Zeilen holen (Antwort `Rows` mit der aktuellen Generation), etwa fuer
    /// das Oeffnen und Blaettern im Editor oder nach `EditChanged`.
    pub fn fetch_rows(&mut self, port: &dyn CatalogPort, ids: Vec<ImageId>) {
        if !ids.is_empty() {
            port.fetch_rows(ids, REFRESH_ROWS_GENERATION);
        }
    }

    /// Neue Abfrage mit naechster Generation (Sticky-IDs dabei).
    pub fn requery(&mut self, port: &dyn CatalogPort, settings: &Settings) {
        self.generation += 1;
        self.last_query_at = self.now;
        self.added_since = None;
        let mut q = query_from(settings);
        q.sticky = self.sticky.clone();
        port.query(q, self.generation);
    }

    // ----- Raster und Liste (Task 14) -----

    /// Uhrzeit des Frames (vor `handle`, aus `logic()`).
    pub fn set_now(&mut self, now: Millis) {
        self.now = now;
    }

    /// Wurde `id` in dieser Katalog-Sitzung aus dem Katalog entfernt
    /// (`ImagesRemoved`)?
    pub fn is_removed(&self, id: ImageId) -> bool {
        self.removed.contains(&id)
    }

    pub fn index_of(&self, id: ImageId) -> Option<usize> {
        self.index.get(&id).copied()
    }

    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    pub fn selection_mut(&mut self) -> &mut Selection {
        &mut self.selection
    }

    /// Reihenfolge der Abfrage als `i64` (fuer `Selection`).
    pub fn order(&self) -> Vec<i64> {
        self.ids.iter().map(|i| i.0).collect()
    }

    /// Aktive Kachel; ohne (oder verschwunden) Index 0.
    pub fn active(&self) -> Option<ImageId> {
        self.active
            .filter(|a| self.index.contains_key(a))
            .or_else(|| self.ids.first().copied())
    }

    pub fn set_active(&mut self, id: ImageId) {
        self.active = Some(id);
    }

    pub fn announcement(&self) -> &str {
        &self.announcement
    }

    /// Banner `watch-limit` zeigen (inotify-Grenze, Spec „Watcher und
    /// Abgleich“)?
    pub fn watch_limit(&self) -> bool {
        self.watch_limit
    }

    /// Ansage setzen; gleicher Text wie zuvor bekommt abwechselnd ein
    /// geschuetztes Leerzeichen, damit er erneut angesagt wird (N7, Spec
    /// „Ansage-Region“).
    pub fn announce(&mut self, text: String) {
        self.announcement = crate::loupe::repeat_announcement(&self.announcement, text);
    }

    pub fn open_request(&self) -> Option<ImageId> {
        self.open_request
    }

    pub fn request_open(&mut self, id: ImageId) {
        self.open_request = Some(id);
    }

    pub fn take_open_request(&mut self) -> Option<ImageId> {
        self.open_request.take()
    }

    pub fn sticky(&self) -> &[ImageId] {
        &self.sticky
    }

    /// Filter/Quelle gewechselt: Sticky-IDs verfallen (Task 15).
    pub fn clear_sticky(&mut self) {
        self.sticky.clear();
        self.sticky_set.clear();
    }

    pub fn layout(&self) -> Option<GridLayout> {
        self.layout
    }

    pub fn scroll_offset(&self) -> f32 {
        self.scroll_offset
    }

    pub fn visible(&self) -> &[ImageId] {
        &self.visible
    }

    pub fn first_visible(&self) -> Option<ImageId> {
        self.visible.first().copied()
    }

    /// Scroll-Position fuer den naechsten Frame.
    pub fn request_scroll(&mut self, offset: f32) {
        self.scroll_request = Some(offset.max(0.0));
        self.scroll_jump = true;
    }

    /// Scroll-Position fuer den naechsten Frame ohne Sprung-Vorabanforderung
    /// (fortlaufendes Scrollen wie Mausrad/Rollbalken; `LUMEN_DIAG=library`).
    pub fn request_scroll_continuous(&mut self, offset: f32) {
        self.scroll_request = Some(offset.max(0.0));
        self.scroll_jump = false;
    }

    pub fn take_scroll_request(&mut self) -> Option<f32> {
        self.scroll_request.take()
    }

    pub fn request_focus(&mut self, id: ImageId) {
        self.focus_request = Some(id);
    }

    pub fn take_focus_request(&mut self, id: ImageId) -> bool {
        if self.focus_request == Some(id) {
            self.focus_request = None;
            true
        } else {
            false
        }
    }

    /// Ergebnis des Zeichnens: Geometrie, Scroll-Position, sichtbare IDs;
    /// `user_scrolled` = Nutzer hat gescrollt (haelt die Neuabfrage an).
    pub fn note_drawn(
        &mut self,
        layout: GridLayout,
        offset: f32,
        visible: Vec<ImageId>,
        user_scrolled: Option<Millis>,
        thumb_px: u32,
    ) {
        self.thumb_px = thumb_px;
        self.layout = Some(layout);
        self.scroll_offset = offset;
        self.visible = visible;
        if let Some(t) = user_scrolled {
            self.last_user_scroll = Some(t);
        }
    }

    /// Ansicht ohne Raster (z. B. Ladeseite): keine Geometrie.
    pub fn clear_layout(&mut self) {
        self.layout = None;
        self.visible.clear();
    }

    /// Scroll-Position, bei der Index `i` ganz sichtbar ist (`None` = schon
    /// sichtbar oder kein Raster).
    pub fn scroll_to_show(&self, i: usize) -> Option<f32> {
        let l = self.layout?;
        let top = (i / l.cols.max(1)) as f32 * l.row_h;
        let bottom = top + l.row_h;
        if top < self.scroll_offset {
            Some(top)
        } else if bottom > self.scroll_offset + l.view_h {
            Some((bottom - l.view_h).max(0.0))
        } else {
            None
        }
    }

    /// Sichtbare IDs bei Scroll-Position `offset`, vorausberechnet aus der
    /// letzten Geometrie mit der Zeilenrechnung von `ScrollArea::show_rows`
    /// (erste Zeile abgerundet, letzte aufgerundet plus eine, am Ende
    /// zurueckgeschoben); der Offset wird wie in der ScrollArea an den Rand
    /// geklemmt (ohne die Luecke nach der letzten Zeile: hoechstens eine
    /// Zeile mehr als gezeichnet). Ohne Raster leer.
    pub fn visible_at(&self, offset: f32) -> Vec<ImageId> {
        let Some(l) = self.layout else {
            return Vec::new();
        };
        let cols = l.cols.max(1);
        let n = self.ids.len();
        let zeilen = n.div_ceil(cols);
        if zeilen == 0 || l.row_h.is_nan() || l.row_h <= 0.0 {
            return Vec::new();
        }
        let rand = (zeilen as f32 * l.row_h - l.view_h).max(0.0);
        let o = if offset.is_nan() {
            0.0
        } else {
            offset.clamp(0.0, rand)
        };
        let mut erste = (o / l.row_h).floor() as usize;
        let mut ende = ((o + l.view_h.max(0.0)) / l.row_h).ceil() as usize + 1;
        if ende > zeilen {
            let zahl = ende.saturating_sub(erste);
            ende = zeilen;
            erste = zeilen.saturating_sub(zahl);
        }
        let a = (erste * cols).min(n);
        let b = (ende * cols).min(n);
        self.ids[a..b].to_vec()
    }

    /// Meta optimistisch setzen und an den Katalog schicken; Ansage wie im
    /// Web (`announce_patch`), Bild bleibt bis zum Filterwechsel sichtbar.
    pub fn set_meta(&mut self, port: &dyn CatalogPort, ids: Vec<ImageId>, patch: ImageMetaPatch) {
        if ids.is_empty() {
            return;
        }
        self.meta_seq += 1;
        let req = self.meta_seq;
        self.rows.apply_optimistic(&ids, patch, req);
        for id in &ids {
            if self.sticky_set.insert(*id) {
                self.sticky.push(*id);
            }
            // Abgelehnt -> Graustufen: Textur neu laden.
            if patch.flag.is_some() {
                self.textures.remove(*id);
                if let Some(px) = self.wanted.get(id).copied() {
                    self.request_thumb(*id, px);
                }
            }
        }
        self.announce(announce_patch(&patch, ids.len()));
        port.set_meta(ids, patch, req);
    }

    /// Seiten um die sichtbaren IDs nachladen (±2 Bildschirme), Prioritaet
    /// melden, sichtbare Zeilen und Texturen auffrischen; Neuabfrage nach
    /// `ImagesAdded` takten. Nur aus `logic()`.
    pub fn tick_view(&mut self, port: &dyn CatalogPort, settings: &Settings) {
        if !self.is_open() {
            return;
        }
        self.pump_requery(port, settings);
        if self.ids.is_empty() {
            return;
        }
        // Sprung (Scroll-Anforderung, Scroll-Anker): die Kacheln des Ziels
        // im selben Frame anfordern, in dem `ui()` sie zum ersten Mal zeigt,
        // nicht erst im Frame danach (Manuel 2026-12-11, G3b = A3). Die
        // Anforderung selbst bleibt fuer `ui()` stehen.
        // Die Ziele gehoeren fuer diesen Frame zur Vorrang-Menge, sonst
        // verwirft `lumen-thumb-io` sie gegen den alten `keep`-Filter
        // (Review r2 APPLIBRARY-2): erst `keep` erweitern, dann anfordern.
        let mut sprung: Vec<ImageId> = Vec::new();
        if let Some(o) = self.scroll_request
            && self.scroll_jump
            && self.thumb_px > 0
        {
            sprung = self.visible_at(o);
            if let Some(io) = &self.thumb_io {
                io.keep_only(Some(
                    sprung
                        .iter()
                        .chain(self.prioritized.iter())
                        .copied()
                        .collect(),
                ));
            }
            for id in sprung.clone() {
                self.ensure_thumb(id, self.thumb_px);
            }
        }
        // Sichtbarer Indexbereich und ein Bildschirm (Kacheln) fuer den
        // Textur-Vorlauf.
        let sicht = match (self.layout, self.visible.first(), self.visible.last()) {
            (Some(l), Some(a), Some(b)) => {
                let a = self.index_of(*a).unwrap_or(0);
                let b = self.index_of(*b).unwrap_or(a);
                // `visible` stammt aus dem letzten Frame; hat sich `ids`
                // seitdem geaendert (Import, neue Sortierung), kann das
                // erste sichtbare Bild jetzt hinter dem letzten stehen
                // (sonst Ueberlauf bei `b - a`, Windows-VM).
                let (a, b) = (a.min(b), a.max(b));
                let schirm = ((l.view_h / l.row_h.max(1.0)).ceil() as usize + 1) * l.cols.max(1);
                Some((a, b, schirm))
            }
            _ => None,
        };
        // Seiten-Vorlauf ±2 Bildschirme, aber nie mehr als in den
        // Zeilen-Cache passt (sonst verdraengt jede Seite eine andere und
        // alles wird alle `PAGE_RETRY_MS` neu geholt): Rand fuer die
        // Ausrichtung auf Seiten (je Ende bis eine Seite).
        let (von, bis) = match sicht {
            Some((a, b, schirm)) => {
                let platz = ROW_CACHE_CAP.saturating_sub(b - a + 1 + 2 * PAGE_IDS) / 2;
                let rand = (2 * schirm).min(platz);
                (a.saturating_sub(rand), b + rand)
            }
            None => (0, PAGE_IDS),
        };
        let bis = bis.min(self.ids.len());
        let mut seite = von / PAGE_IDS * PAGE_IDS;
        while seite < bis {
            let ende = (seite + PAGE_IDS).min(self.ids.len());
            let fehlt = self.ids[seite..ende]
                .iter()
                .any(|id| self.rows.peek(*id).is_none());
            let offen = self
                .inflight
                .get(&seite)
                .is_some_and(|t| self.now.saturating_sub(*t) < PAGE_RETRY_MS);
            if fehlt && !offen {
                self.inflight.insert(seite, self.now);
                let ids = self.ids[seite..ende].to_vec();
                self.pending_pages.insert(seite, ids.clone());
                port.fetch_rows(ids, self.generation);
            }
            seite = ende;
        }
        // Vorlauf (Spec „Anzeige“, A50): je ein Bildschirm darunter und
        // darueber, nach den sichtbaren.
        let vorlauf: Vec<ImageId> = match sicht {
            Some((a, b, schirm)) => {
                let n = self.ids.len();
                let unten = (b + 1).min(n)..(b + 1 + schirm).min(n);
                let oben = a.saturating_sub(schirm)..a.min(n);
                self.ids[unten]
                    .iter()
                    .chain(self.ids[oben].iter().rev())
                    .copied()
                    .collect()
            }
            None => Vec::new(),
        };
        // Phase 2 bekommt die sichtbaren zuerst, dann den Vorlauf (Manuel
        // 2026-12-09, 1A): die naechsten Kacheln werden vor dem Scrollen
        // fertig, die Wiederaufnahme der uebrigen `pending`-Zeilen kommt danach.
        let vorrang: Vec<ImageId> = sprung
            .iter()
            .chain(self.visible.iter())
            .chain(&vorlauf)
            .copied()
            .collect();
        if vorrang != self.prioritized {
            port.prioritize(vorrang.clone());
            // `lumen-thumb-io` verwirft Auftraege ausserhalb von Sicht und
            // Vorlauf (Rollbalken ueber tausende Bilder).
            if let Some(io) = &self.thumb_io {
                io.keep_only(Some(vorrang.iter().copied().collect()));
            }
            self.prioritized = vorrang;
        }
        // Farblabel-Menues nur fuer sichtbare Kacheln bzw. offene Menues.
        let sicht_menge: HashSet<ImageId> = self.visible.iter().copied().collect();
        self.pickers
            .retain(|id, p| p.open || sicht_menge.contains(id));
        let sichtbar = self.visible.clone();
        self.rows.touch(&sichtbar);
        self.textures.touch(&sichtbar);
        if self.thumb_px > 0 {
            let px = u64::from(self.thumb_px);
            let bytes = px
                .saturating_mul(px)
                .saturating_mul(4)
                .saturating_mul(sichtbar.len() as u64);
            self.textures.set_visible_bytes(bytes);
            for id in sichtbar {
                self.ensure_thumb(id, self.thumb_px);
            }
            // Vorlauf (Spec „Anzeige“, A50: Textur-LRU fuer „sichtbar ± die
            // vorausgeholten Bildschirme“), nach den sichtbaren angefordert.
            // Kacheln, die beim Scrollen hereinkommen, haben ihre Textur dann
            // meist schon.
            for id in vorlauf {
                self.ensure_thumb(id, self.thumb_px);
            }
        }
    }

    /// Neuabfrage nach `ImagesAdded`: hoechstens alle 500 ms, nicht waehrend
    /// gescrollt wird (hoechstens 2 s zurueckgehalten).
    fn pump_requery(&mut self, port: &dyn CatalogPort, settings: &Settings) {
        let Some(seit) = self.added_since else {
            return;
        };
        let takt = self.now.saturating_sub(self.last_query_at) >= REQUERY_MIN_MS;
        let ruhig = self
            .last_user_scroll
            .is_none_or(|t| self.now.saturating_sub(t) >= SCROLL_QUIET_MS);
        let zu_lange = self.now.saturating_sub(seit) >= SCROLL_HOLD_MAX_MS;
        if takt && (ruhig || zu_lange) {
            self.requery(port, settings);
        }
    }

    /// Naechster Zeitpunkt, zu dem `logic()` laufen muss: `pump_requery`,
    /// erneuter Versuch eines Vorschaubilds (`THUMB_RETRY_MS`) bzw. eines
    /// Seitenabrufs (`PAGE_RETRY_MS`; Review r2 APPLIBRARY-3, ohne Eingabe
    /// laeuft `logic()` sonst nicht).
    pub fn next_deadline(&self) -> Option<Millis> {
        let requery = self.added_since.map(|seit| {
            let takt = self.last_query_at + REQUERY_MIN_MS;
            let ruhig = self
                .last_user_scroll
                .map_or(0, |t| (t + SCROLL_QUIET_MS).min(seit + SCROLL_HOLD_MAX_MS));
            takt.max(ruhig).max(self.now + 1)
        });
        let vorschau = self
            .thumb_retry_at
            .values()
            .copied()
            .filter(|t| *t > self.now)
            .min();
        let seite = self
            .inflight
            .values()
            .filter(|t| **t != Millis::MAX)
            .map(|t| t.saturating_add(PAGE_RETRY_MS))
            .filter(|t| *t > self.now)
            .min();
        [requery, vorschau, seite].into_iter().flatten().min()
    }

    /// Vorschaubild fuer eine Kachel mit `device_px` Geraetepixeln laden.
    pub fn request_thumb(&mut self, id: ImageId, device_px: u32) {
        self.wanted.insert(id, device_px);
        self.loading.insert(id);
        match &self.thumb_io {
            Some(io) => io.request(id, device_px),
            None => {
                self.queued.retain(|(q, _)| *q != id);
                self.queued.push((id, device_px));
            }
        }
    }

    /// Angeforderte Vorschaubilder ohne Textur (Diagnose
    /// `LUMEN_DIAG=library`, G3b).
    pub fn loading_ids(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.loading.iter().copied()
    }

    /// Sichtbare Kachel: Vorschaubild anfordern, falls weder geladen noch
    /// unterwegs noch bekannt fehlend; eine vorhandene Textur wird groesser
    /// nachgeladen, wenn die Kachel mehr Geraetepixel braucht als zuletzt
    /// angefordert (Liste -> Raster, Kachelgroesse, Pixeldichte). Die alte
    /// Textur bleibt bis dahin stehen.
    pub fn ensure_thumb(&mut self, id: ImageId, device_px: u32) {
        if self.loading.contains(&id)
            || self.no_thumb.contains(&id)
            || self.thumb_retry_at.get(&id).is_some_and(|t| self.now < *t)
        {
            return;
        }
        if let Some(t) = self.textures.get(id) {
            let da = self.wanted.get(&id).copied().unwrap_or(t.w.max(t.h));
            if device_px <= da {
                return;
            }
        }
        self.thumb_retry_at.remove(&id);
        self.request_thumb(id, device_px);
    }

    /// Cache-Leser nicht verfuegbar (nicht „kein Eintrag“): spaeter erneut
    /// versuchen, nicht dauerhaft als fehlend merken.
    pub fn on_thumb_retry(&mut self, id: ImageId) {
        self.loading.remove(&id);
        self.thumb_retry_at
            .insert(id, self.now.saturating_add(THUMB_RETRY_MS));
    }

    /// Auftrag verworfen (ausserhalb von Sicht und Vorlauf): beim naechsten
    /// Hereinscrollen neu anfordern. Eine vorhandene Textur kann veraltet
    /// sein (`ThumbStored`, Abgelehnt) und faellt mit weg.
    fn on_thumb_dropped(&mut self, id: ImageId) {
        self.loading.remove(&id);
        if !self.visible.contains(&id) {
            self.textures.remove(id);
        }
    }

    /// Graustufen der Textur an die angezeigte Markierung angleichen
    /// (nach `Rows`, Bestaetigung, Rollback).
    fn sync_grey(&mut self, ids: &[ImageId]) {
        for id in ids {
            let grau = self
                .rows
                .peek(*id)
                .is_some_and(|r| r.meta.flag == ImageFlag::Reject);
            if self.textures.get(*id).is_some_and(|t| t.grey != grau) {
                self.textures.remove(*id);
                if let Some(px) = self.wanted.get(id).copied() {
                    self.request_thumb(*id, px);
                }
            }
        }
    }

    /// Fehlermeldung setzen.
    fn set_error(&mut self, src: ErrSource, text: String) {
        self.last_error = Some(text);
        self.last_error_src = Some(src);
    }

    /// Fehlermeldung dieser Herkunft loeschen (naechster Erfolg).
    fn clear_error(&mut self, src: ErrSource) {
        if self.last_error_src == Some(src) {
            self.last_error = None;
            self.last_error_src = None;
        }
    }

    /// Ein Katalog-Ereignis verarbeiten; liefert abgeleitete App-Ereignisse.
    pub fn handle(
        &mut self,
        e: CatalogEvent,
        port: &dyn CatalogPort,
        settings: &Settings,
    ) -> Vec<AppEvent> {
        let mut out = Vec::new();
        match e {
            CatalogEvent::Opened(_) => {
                self.phase = CatalogPhase::Open;
                self.last_error = None;
                self.last_error_src = None;
                port.evict_1600(settings.cache.thumbs_1600_max_mb.saturating_mul(MIB));
                self.stored_1600 = 0;
                self.requery(port, settings);
            }
            CatalogEvent::OpenFailed(OpenError::Corrupt { backup }) => {
                self.phase = CatalogPhase::Corrupt { backup };
            }
            CatalogEvent::OpenFailed(err) => self.phase = CatalogPhase::Failed(err),
            CatalogEvent::Corrupt => {
                if !matches!(self.phase, CatalogPhase::Corrupt { .. }) {
                    self.phase = CatalogPhase::Corrupt { backup: None };
                }
            }
            CatalogEvent::QueryDone(r) if r.generation == self.generation => {
                let alt = std::mem::replace(&mut self.ids, r.ids);
                self.filtered_total = r.filtered_total;
                self.source_total = r.source_total;
                self.hidden_last_import = r.hidden_last_import;
                self.loaded = true;
                self.answered = r.generation;
                if self.load_failed {
                    self.load_failed = false;
                    self.clear_error(ErrSource::Load);
                }
                self.index = self
                    .ids
                    .iter()
                    .enumerate()
                    .map(|(i, id)| (*id, i))
                    .collect();
                self.inflight.clear();
                self.pending_pages.clear();
                // Scroll-Anker (A60): aktive Kachel, wenn sichtbar, sonst
                // die erste sichtbare.
                let anker = self
                    .active
                    .filter(|a| self.visible.contains(a))
                    .or_else(|| self.visible.first().copied());
                if let (Some(l), Some(a)) = (self.layout, anker)
                    && !alt.is_empty()
                    && alt != self.ids
                {
                    let s = anchor_offset(&alt, &self.ids, a, l.cols, l.row_h, self.scroll_offset);
                    self.scroll_request = Some(s);
                    self.scroll_jump = true;
                    self.scroll_offset = s;
                }
                let order = self.order();
                self.selection.prune(&order);
                if self.active.is_some_and(|a| !self.index.contains_key(&a)) {
                    self.active = None;
                }
                self.visible.retain(|id| self.index.contains_key(id));
            }
            CatalogEvent::ImagesAdded => {
                if self.added_since.is_none() {
                    self.added_since = Some(self.now);
                }
                self.pump_requery(port, settings);
            }
            // Nur eine noch unbeantwortete aktuelle Abfrage ist ein
            // Ladefehler; ein gescheiterter Seitenabruf der aktuellen
            // Generation laesst das Raster stehen (die Seite wird nach
            // `PAGE_RETRY_MS` erneut gestellt); alte Generationen und der
            // Export-Zeilenabruf (eigene Generation) zaehlen nicht.
            // Gescheiterter Auffrisch-Abruf: wie ein Seitenfehler.
            CatalogEvent::QueryFailed { generation, msg }
                if generation == REFRESH_ROWS_GENERATION && self.answered == self.generation =>
            {
                let text = format!("{}{msg}", strings::LIBRARY_LOAD_FAILED_PREFIX);
                self.set_error(ErrSource::Page, text);
            }
            CatalogEvent::QueryFailed { generation, msg } if generation == self.generation => {
                let text = format!("{}{msg}", strings::LIBRARY_LOAD_FAILED_PREFIX);
                if self.answered == self.generation {
                    self.set_error(ErrSource::Page, text);
                } else {
                    self.load_failed = true;
                    self.loaded = true;
                    self.set_error(ErrSource::Load, text);
                }
            }
            CatalogEvent::Rows { generation, rows } => {
                let ids: Vec<ImageId> = rows.iter().map(|r| r.id).collect();
                self.rows.reconcile_page(rows);
                // Abgelehnt-Status geaendert -> Textur neu (Graustufen).
                self.sync_grey(&ids);
                if generation == self.generation {
                    self.clear_error(ErrSource::Page);
                    self.after_rows(&ids, port, settings);
                } else if generation == REFRESH_ROWS_GENERATION {
                    self.clear_error(ErrSource::Page);
                }
            }
            CatalogEvent::MetaDone { req, result } => {
                let kind = self.req_kinds.remove(&req).unwrap_or(ReqKind::Meta);
                // Antwort auf ein frueheres Ziel: aendert den Dialog des
                // aktuellen nicht (Review r2 APPLIBRARY-4).
                let aktuelles_ziel = kind == ReqKind::PhotoRoot
                    && self.photo_root_req.as_ref().is_some_and(|(r, _)| *r == req);
                let ziel_pfad = if aktuelles_ziel {
                    self.photo_root_req.take().map(|(_, p)| p)
                } else {
                    None
                };
                match result {
                    Ok(()) => {
                        let ids = self.rows.confirm(req);
                        self.sync_grey(&ids);
                        self.clear_error(ErrSource::Req(kind));
                        if kind == ReqKind::PhotoRoot
                            && aktuelles_ziel
                            && let Some(d) = &mut self.card_dialog
                        {
                            d.target_error = None;
                        }
                    }
                    Err(msg) => {
                        let ids = self.rows.rollback(req);
                        self.sync_grey(&ids);
                        match kind {
                            ReqKind::PhotoRoot if !aktuelles_ziel => {}
                            ReqKind::PhotoRoot if msg == lumen_catalog::TARGET_ON_CARD_TEXT => {
                                // Urteil des Katalogs (A47): wie die eigene
                                // Pruefung, Ziel aus den Einstellungen.
                                self.announcement = strings::CARD_TARGET_ON_CARD.to_owned();
                                if let Some(d) = &mut self.card_dialog {
                                    let t = d.target.clone();
                                    d.reject_target(t);
                                }
                                self.rejected_photo_root = ziel_pfad;
                            }
                            ReqKind::PhotoRoot => {
                                let text = format!("{}{msg}", strings::CARD_TARGET_FAILED_PREFIX);
                                self.announcement = text.clone();
                                if let Some(d) = &mut self.card_dialog {
                                    d.target_error = Some(text);
                                }
                            }
                            ReqKind::Meta | ReqKind::Remove => {
                                let prefix = if kind == ReqKind::Remove {
                                    strings::REMOVE_FAILED_PREFIX
                                } else {
                                    strings::META_SAVE_FAILED_PREFIX
                                };
                                let text = format!("{prefix}{msg}");
                                self.announcement = text.clone();
                                self.set_error(ErrSource::Req(kind), text);
                            }
                        }
                    }
                }
            }
            CatalogEvent::ImagesChanged(ids) => {
                let mut cached = Vec::new();
                for id in ids {
                    if self.rows.peek(id).is_some() {
                        cached.push(id);
                    } else if let Some(i) = self.index_of(id)
                        && self.pending_pages.contains_key(&(i / PAGE_IDS * PAGE_IDS))
                    {
                        // Seite unterwegs: ihre Antwort kann den alten Stand
                        // tragen.
                        self.changed_inflight.insert(id);
                    }
                }
                if !cached.is_empty() {
                    port.fetch_rows(cached, REFRESH_ROWS_GENERATION);
                }
            }
            CatalogEvent::ImagesRemoved(ids) => {
                self.rows.remove(&ids);
                let weg: HashSet<ImageId> = ids.iter().copied().collect();
                for id in &ids {
                    self.textures.remove(*id);
                    self.wanted.remove(id);
                    self.no_thumb.remove(id);
                    self.pickers.remove(id);
                    self.loading.remove(id);
                    self.asked_1600.remove(id);
                    self.thumb_retry_at.remove(id);
                    self.changed_inflight.remove(id);
                    self.removed.insert(*id);
                }
                self.queued.retain(|(q, _)| !weg.contains(q));
                // Sofort aus der Liste (Fokus des Entfernens), die
                // Neuabfrage bringt Zaehler und Sticky in Ordnung.
                let vorher = self.ids.len();
                self.ids.retain(|i| !weg.contains(i));
                let entfernt = vorher - self.ids.len();
                self.filtered_total = self.filtered_total.saturating_sub(entfernt);
                self.source_total = self.source_total.saturating_sub(entfernt);
                self.index = self
                    .ids
                    .iter()
                    .enumerate()
                    .map(|(i, id)| (*id, i))
                    .collect();
                self.sticky.retain(|i| !weg.contains(i));
                self.sticky_set.retain(|i| !weg.contains(i));
                let order = self.order();
                self.selection.prune(&order);
                self.visible.retain(|i| !weg.contains(i));
                if self.confirm_delete.is_some_and(|c| weg.contains(&c)) {
                    self.confirm_delete = None;
                }
                if entfernt > 0 {
                    self.requery(port, settings);
                }
            }
            CatalogEvent::Folders(f) => {
                self.folders = f;
                if let crate::settings::LibrarySource::Folder(id) = settings.library.source
                    && !self.folders.iter().any(|n| n.id.0 == id)
                {
                    self.source_reset = true;
                }
                if let Some(m) = self.folder_menu
                    && !self.folders.iter().any(|n| n.id == m)
                {
                    self.folder_menu = None;
                }
            }
            CatalogEvent::SourceCounts {
                all,
                last_import,
                missing,
            } => {
                self.counts = SourceCounts {
                    all,
                    last_import,
                    missing,
                };
            }
            CatalogEvent::Volumes(v) => self.volumes = v,
            CatalogEvent::WatchLimit => self.watch_limit = true,
            CatalogEvent::Moved { count } => {
                self.announcement = moved_text(count);
            }
            CatalogEvent::CardDetected(c) => {
                if let Some(alt) = self.cards.iter_mut().find(|k| k.id == c.id) {
                    *alt = c;
                } else {
                    self.cards.push(c);
                }
            }
            CatalogEvent::CardGone(id) => {
                // Laufender Scan der gezogenen Karte endet mit dem Dialog.
                if let Some(j) = self
                    .card_dialog
                    .as_ref()
                    .filter(|d| d.card.id == id)
                    .and_then(|d| d.scan_job)
                {
                    port.cancel(j);
                }
                self.remove_card(&id);
            }
            CatalogEvent::CardScan { job, result } => {
                if let Some(d) = &mut self.card_dialog
                    && d.scan_job == Some(job)
                {
                    d.take_scan(*result);
                }
            }
            CatalogEvent::FreeSpace { req, bytes, .. } => {
                if let Some(d) = &mut self.card_dialog {
                    d.take_free(req, bytes);
                }
            }
            CatalogEvent::Job(p) => {
                if let Some(d) = &mut self.card_dialog
                    && d.scan_job == Some(p.job)
                {
                    d.progress = Some((p.done, p.total));
                }
                self.note_rescan(p.job, p.kind);
                self.jobs.insert(p.job, p);
            }
            CatalogEvent::ThumbStored(id) => {
                self.no_thumb.remove(&id);
                if let Some(counted) = self.asked_1600.get_mut(&id)
                    && !*counted
                {
                    *counted = true;
                    self.stored_1600 += 1;
                    if self.stored_1600 >= EVICT_EVERY_1600 {
                        self.stored_1600 = 0;
                        port.evict_1600(settings.cache.thumbs_1600_max_mb.saturating_mul(MIB));
                    }
                }
                // Die alte Textur bleibt sichtbar, bis die neue geladen ist.
                if let Some(px) = self.wanted.get(&id).copied() {
                    self.request_thumb(id, px);
                }
            }
            CatalogEvent::JobDone { job, kind, summary } => {
                self.jobs.remove(&job);
                if let Some(d) = &mut self.card_dialog
                    && d.scan_job == Some(job)
                {
                    d.scan_job = None;
                }
                let (geplant, ziel) = match self.card_imports.remove(&job) {
                    Some((n, z)) => (Some(n), Some(z)),
                    None => (None, None),
                };
                self.note_rescan(job, kind);
                let eigen = self.started_imports.remove(&job).is_some();
                let import = matches!(kind, JobKind::Import | JobKind::CardImport);
                if import && summary.import_id.is_some() {
                    out.push(AppEvent::ImportDone {
                        count: summary.added,
                    });
                    self.imported_this_session = true;
                    self.announcement = if kind == JobKind::CardImport {
                        self.switch_last_import = true;
                        card_dialog::card_done_text(&summary, geplant)
                    } else {
                        import_ui::import_done_text(&summary)
                    };
                    // Endstand fuer `import-hidden-notice` und Zaehler.
                    self.requery(port, settings);
                }
                // Katalog lehnte das Ziel ab (A47, Review r2 CATALOGA-4):
                // Grund ansagen, Dialog sperren, Ziel aus den Einstellungen.
                if kind == JobKind::CardImport && summary.target_on_card {
                    self.announcement = strings::CARD_TARGET_ON_CARD.to_owned();
                    if let Some(d) = &mut self.card_dialog {
                        let t = d.target.clone();
                        d.reject_target(t);
                    }
                    self.rejected_photo_root = ziel;
                    return out;
                }
                let fehler = !summary.errors.is_empty() || summary.errors_more > 0;
                if fehler && (import || eigen) && self.dialog.is_none() {
                    self.dialog = Some(LibraryDialog::ImportResult(summary));
                }
            }
            _ => {}
        }
        out
    }

    /// Nach `Rows` der aktuellen Generation (Antwort eines Seitenabrufs):
    /// in der Zwischenzeit geaenderte Zeilen erneut holen; fehlen in der
    /// Antwort angefragte Zeilen (Bild inzwischen weg), einmal je
    /// Generation neu abfragen statt die Seite endlos nachzuladen. Ein vom
    /// Zeilen-Cache verdraengter Eintrag ist keine Luecke (Review r2
    /// APPLIBRARY-1).
    fn after_rows(&mut self, ids: &[ImageId], port: &dyn CatalogPort, settings: &Settings) {
        let nochmal: Vec<ImageId> = ids
            .iter()
            .copied()
            .filter(|id| self.changed_inflight.remove(id))
            .collect();
        if !nochmal.is_empty() {
            port.fetch_rows(nochmal, REFRESH_ROWS_GENERATION);
        }
        let antwort: HashSet<ImageId> = ids.iter().copied().collect();
        let seiten: Vec<usize> = self
            .pending_pages
            .iter()
            .filter(|(_, angefragt)| angefragt.iter().any(|id| antwort.contains(id)))
            .map(|(p, _)| *p)
            .collect();
        let mut luecken = Vec::new();
        for p in seiten {
            let angefragt = self.pending_pages.remove(&p).unwrap_or_default();
            if angefragt.iter().any(|id| !antwort.contains(id)) {
                luecken.push(p);
            }
        }
        if luecken.is_empty() {
            return;
        }
        if self.missing_requery_gen != self.generation {
            self.requery(port, settings);
            self.missing_requery_gen = self.generation;
            // Bis zur Antwort der Neuabfrage nicht erneut holen
            // (`QueryDone` leert `inflight`).
            for p in luecken {
                self.inflight.insert(p, Millis::MAX);
            }
        }
        // Sonst (schon neu abgefragt): die Seite folgt der normalen
        // Wiederholung nach `PAGE_RETRY_MS`, nie dauerhaft gesperrt.
    }

    fn remove_card(&mut self, id: &CardId) {
        self.cards.retain(|k| &k.id != id);
        self.card_dismissed.remove(id);
        if self.card_dialog.as_ref().is_some_and(|d| &d.card.id == id) {
            self.card_dialog = None;
        }
    }

    /// Job aus `import_folder` meldet `Rescan`: der Ordner war schon im
    /// Katalog (einmal je Job).
    fn note_rescan(&mut self, job: JobId, kind: JobKind) {
        if kind == JobKind::Rescan
            && let Some(p) = self.started_imports.get_mut(&job)
            && !p.as_os_str().is_empty()
        {
            // Leerer Pfad = schon gemeldet.
            *p = PathBuf::new();
            self.announcement = strings::IMPORT_ALREADY.to_owned();
        }
    }

    /// Geladenes Vorschaubild: zum Hochladen einreihen (abgelehnt →
    /// Graustufen); fehlt bei ≥ 480 Geraetepixeln die 1600er, einmal je Bild
    /// `want_1600` (bis dahin die 400er hochskaliert).
    pub fn on_thumb_loaded(&mut self, l: ThumbLoaded, port: &dyn CatalogPort) {
        if self.removed.contains(&l.id) {
            return;
        }
        let px = self.wanted.get(&l.id).copied().unwrap_or(0);
        if px >= HIRES_MIN_DEVICE_PX && !l.is_1600 && !self.asked_1600.contains_key(&l.id) {
            self.asked_1600.insert(l.id, false);
            port.want_1600(l.id);
        }
        let grey = self
            .rows
            .peek(l.id)
            .is_some_and(|r| r.meta.flag == ImageFlag::Reject);
        self.no_thumb.remove(&l.id);
        self.textures.queue(l, grey);
    }

    /// Ein Frame aus `logic()`: wartende Auftraege abschicken, geladene
    /// Vorschaubilder abholen, Texturen hochladen: die zuletzt gezeichneten
    /// sichtbaren Kacheln zuerst und alle, Vorlauf bis 8 je Frame (A31).
    pub fn tick(
        &mut self,
        port: &dyn CatalogPort,
        make: impl FnMut(ImageId, u32, u32, &[u8]) -> T,
    ) {
        if let Some(io) = &self.thumb_io {
            for (id, px) in self.queued.drain(..) {
                io.request(id, px);
            }
        }
        let mut geladen = Vec::new();
        let mut fehlt = Vec::new();
        let mut spaeter = Vec::new();
        let mut verworfen = Vec::new();
        if let Some(io) = &self.thumb_io {
            while let Some(l) = io.try_recv() {
                geladen.push(l);
            }
            while let Some(id) = io.try_recv_missing() {
                fehlt.push(id);
            }
            while let Some(id) = io.try_recv_retry() {
                spaeter.push(id);
            }
            while let Some(id) = io.try_recv_dropped() {
                verworfen.push(id);
            }
        }
        for l in geladen {
            self.on_thumb_loaded(l, port);
        }
        for id in &fehlt {
            self.loading.remove(id);
        }
        self.no_thumb.extend(fehlt);
        for id in spaeter {
            self.on_thumb_retry(id);
        }
        for id in verworfen {
            self.on_thumb_dropped(id);
        }
        // Wartende Uploads ausserhalb von Sicht und Vorlauf verfallen
        // (RGBA-Puffer beim schnellen Scrollen); sie werden beim
        // Hereinscrollen neu angefordert.
        if !self.prioritized.is_empty() {
            let behalten: HashSet<ImageId> = self.prioritized.iter().copied().collect();
            for id in self.textures.retain_queued(&behalten) {
                self.on_thumb_dropped(id);
            }
        }
        self.textures.upload_frame_with(&self.visible, make);
        let t = &self.textures;
        self.loading.retain(|id| t.get(*id).is_none());
    }

    /// Wartet noch Arbeit auf einen Frame (Uploads)?
    pub fn wants_frame(&self) -> bool {
        self.textures.queued() > 0
    }
}

/// Ansage der Verschiebe-Erkennung: „1 verschobenes Bild wiedergefunden.“ /
/// „n verschobene Bilder wiedergefunden.“
pub fn moved_text(count: u64) -> String {
    if count == 1 {
        strings::MOVED_ONE.to_owned()
    } else {
        format!(
            "{}{}",
            super::states::format_count_de(count),
            strings::MOVED_SUFFIX
        )
    }
}

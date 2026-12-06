//! Zustand der Bibliothek gegenueber dem Katalog (Plan N6 Task 12). Alle
//! Katalog-Ereignisse laufen nur aus `logic()` durch `handle`; `ui()` liest
//! nur `rows.peek` und `textures.get` (Builder-Ruling 8).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use lumen_catalog::query::{LibraryQuery, Source};
use lumen_catalog::{CatalogEvent, FolderId, ImageId, JobKind, OpenError};
use lumen_core::library::meta::ImageFlag;

use crate::catalog_bridge::CatalogPort;
use crate::catalog_bridge::row_cache::RowCache;
use crate::catalog_bridge::textures::TextureLru;
use crate::catalog_bridge::thumb_io::{HIRES_MIN_DEVICE_PX, ThumbIo, ThumbLoaded};
use crate::events::AppEvent;
use crate::io_worker::Waker;
use crate::settings::{LibrarySource, Settings};

/// Nach so vielen neuen 1600ern raeumt `logic()` erneut (`evict_1600`).
pub const EVICT_EVERY_1600: u32 = 50;
const MIB: u64 = 1024 * 1024;

/// Stand des Katalogs aus Sicht der App.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogPhase {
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
        }
    }

    pub fn phase(&self) -> &CatalogPhase {
        &self.phase
    }

    pub fn is_open(&self) -> bool {
        self.phase == CatalogPhase::Open
    }

    /// Nach `restore_backup`/`recreate`: warten auf die Antwort.
    pub fn set_loading(&mut self) {
        self.phase = CatalogPhase::Loading;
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
    pub fn start_thumb_io(&mut self, db: PathBuf, waker: Waker) {
        if self.thumb_io.is_none() {
            self.thumb_io = Some(ThumbIo::new(db, waker));
        }
    }

    /// Neue Abfrage mit naechster Generation.
    pub fn requery(&mut self, port: &dyn CatalogPort, settings: &Settings) {
        self.generation += 1;
        port.query(query_from(settings), self.generation);
    }

    /// Vorschaubild fuer eine Kachel mit `device_px` Geraetepixeln laden.
    pub fn request_thumb(&mut self, id: ImageId, device_px: u32) {
        self.wanted.insert(id, device_px);
        match &self.thumb_io {
            Some(io) => io.request(id, device_px),
            None => {
                self.queued.retain(|(q, _)| *q != id);
                self.queued.push((id, device_px));
            }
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
                self.ids = r.ids;
                self.filtered_total = r.filtered_total;
                self.source_total = r.source_total;
            }
            CatalogEvent::QueryFailed { msg, .. } => self.last_error = Some(msg),
            CatalogEvent::Rows { rows, .. } => self.rows.reconcile_page(rows),
            CatalogEvent::MetaDone { req, result } => match result {
                Ok(()) => self.rows.confirm(req),
                Err(msg) => {
                    self.rows.rollback(req);
                    self.last_error = Some(msg);
                }
            },
            CatalogEvent::ImagesChanged(ids) => {
                let cached: Vec<ImageId> = ids
                    .into_iter()
                    .filter(|id| self.rows.peek(*id).is_some())
                    .collect();
                if !cached.is_empty() {
                    port.fetch_rows(cached, self.generation);
                }
            }
            CatalogEvent::ImagesRemoved(ids) => {
                self.rows.remove(&ids);
                for id in &ids {
                    self.textures.remove(*id);
                    self.wanted.remove(id);
                    self.no_thumb.remove(id);
                }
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
            CatalogEvent::JobDone { kind, summary, .. }
                if matches!(kind, JobKind::Import | JobKind::CardImport)
                    && summary.import_id.is_some() =>
            {
                out.push(AppEvent::ImportDone {
                    count: summary.added,
                });
            }
            _ => {}
        }
        out
    }

    /// Geladenes Vorschaubild: zum Hochladen einreihen (abgelehnt →
    /// Graustufen); fehlt bei ≥ 480 Geraetepixeln die 1600er, einmal je Bild
    /// `want_1600` (bis dahin die 400er hochskaliert).
    pub fn on_thumb_loaded(&mut self, l: ThumbLoaded, port: &dyn CatalogPort) {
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
    /// Vorschaubilder abholen, hoechstens 8 Texturen hochladen.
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
        if let Some(io) = &self.thumb_io {
            while let Some(l) = io.try_recv() {
                geladen.push(l);
            }
            while let Some(id) = io.try_recv_missing() {
                fehlt.push(id);
            }
        }
        for l in geladen {
            self.on_thumb_loaded(l, port);
        }
        self.no_thumb.extend(fehlt);
        self.textures.upload_frame(make);
    }

    /// Wartet noch Arbeit auf einen Frame (Uploads)?
    pub fn wants_frame(&self) -> bool {
        self.textures.queued() > 0
    }
}

//! Sitzung je Bild (Spec „Ablauf je Bild“), Banner (Spec „Banner und
//! Anzeigen“), Fehlertexte (Spec „Fehlerbehandlung“) und der Zeitgeber fuer
//! den Proxy-Neuaufbau (Review Focus 1).

use std::path::PathBuf;
use std::sync::Arc;

use lumen_catalog::events::StoredSidecar;
use lumen_catalog::{ImageId, PresetId};
use lumen_core::edit_state::ImageEditState;
use lumen_core::suggest_preset::Genre;
use lumen_raw::{RawError, RawMeta, Rgb16Image, SourceFormat, proxy_long_edge};
use lumen_sidecar::{Fingerprint, Loaded};

use crate::clock::Millis;
use crate::strings;

/// Stufe des offenen Bildes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Kein Bild (Leerzustand).
    Empty,
    /// Geoeffnet, noch keine Stufe da.
    Opening,
    /// Eingebettete Vorschau sichtbar, nicht bearbeitbar.
    Preview,
    /// Proxy und Begleitdatei sind da: bearbeitbar.
    Editable,
    /// Nikon HE/HE★: Vorschau, nichts bearbeitbar, kein Schreiben.
    He,
    /// Fehler; eine schon gezeigte Vorschau bleibt.
    Failed,
}

/// Woher ein Oeffnen kam (bestimmt den Text bei fehlender Datei).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenOrigin {
    /// Kommandozeile beim Start.
    Start,
    /// Dialog, Drag & Drop, `open()`.
    User,
    /// Blaettern im Ordner bzw. in der Ergebnisliste der Bibliothek.
    Nav,
    /// Aus der Bibliothek (`builtin.library.open_editor`, N6).
    Library,
}

/// Bearbeitung des Katalogs fuer ein Katalog-Bild (N6, `load_edit`).
#[derive(Clone, Debug, PartialEq)]
pub enum CatalogEdit {
    /// Lose Datei (nicht im Katalog).
    None,
    /// `load_edit(id, req)` gestellt, Antwort steht aus: noch nicht
    /// bearbeitbar.
    Waiting(u64),
    /// Antwort da; `state` `None` = keine Zeile (Standard). Die Revision
    /// steht allein in `Session::edit_revision` (N7 Task 10).
    /// `sidecar` = gemerkte Begleitdatei-Signatur (Review Task 16).
    Loaded {
        state: Option<Box<ImageEditState>>,
        sidecar: Option<StoredSidecar>,
    },
}

/// Zustand des offenen Bildes.
#[derive(Debug)]
pub struct Session {
    pub generation: u64,
    pub path: PathBuf,
    pub origin: OpenOrigin,
    pub stage: Stage,
    pub file_size: Option<u64>,
    pub fingerprint: Option<Fingerprint>,
    /// Worker und `lumen-hash` sind zu Ende (`LoaderEvent::Finished`).
    pub finished: bool,
    /// Ergebnis der Suche nach der Begleitdatei, sobald `lumen-io` fertig ist.
    pub sidecar: Option<Loaded>,
    pub meta: Option<RawMeta>,
    /// Quellformat aus `LoaderEvent::Editable` (Profil-Automatik nur bei
    /// `Some(SourceFormat::Raw(_))`, N4).
    pub format: Option<SourceFormat>,
    /// `Editable` vom Decoder gesehen.
    pub decoded: bool,
    /// Proxy dieser Generation ist im Renderer.
    pub proxy_installed: bool,
    /// Vorschau dieser Generation ist im Renderer.
    pub preview_installed: bool,
    /// Vollbild fuer den Neuaufbau ist da.
    pub full_available: bool,
    /// Der Neu-Decode des abgegebenen Vollbilds ist gescheitert
    /// (`LoaderEvent::RefillFailed`): ein Export des offenen Bildes liest die
    /// Datei selbst (Abschluss-Review R2 app-data 3).
    pub full_lost: bool,
    /// Lange Kante, mit der der aktuelle Proxy bestellt wurde.
    pub proxy_edge: u32,
    /// Lange Kante beim Oeffnen = Kante des behaltenen `proxy` (N7); weicht
    /// sie von `proxy_edge` ab, ist der behaltene Proxy veraltet.
    pub proxy_open_edge: u32,
    /// Katalog-ID (N6); `None` = lose Datei.
    pub image_id: Option<ImageId>,
    /// Bearbeitung aus dem Katalog (Startzustand, N6).
    pub catalog_edit: CatalogEdit,
    /// Revision der `edits`-Zeile (N7 Task 10; 0 = keine Zeile): aus
    /// `CatalogEvent::Edit` beim Oeffnen, danach aus jedem `EditStored`
    /// dieses Bildes. Der Autosave schickt sie als erwartete Revision
    /// (`Some(r)`, bei 0 `None`). Einziger Speicherort, solange das Bild
    /// offen ist.
    pub edit_revision: i64,
    /// Neuladen des Katalog-Stands nach geloeschter veralteter Begleitdatei
    /// (N7 Task 11, Fix-Runde 1): `req` des `load_edit`.
    pub catalog_reload: Option<u64>,
    /// mtime der Zeile beim Oeffnen (ns), nur Katalog-Bilder.
    pub row_mtime_ns: Option<i64>,
    /// Quellsignatur der Zeile beim Oeffnen (Groesse ‖ mtime, `src_sig_stat`)
    /// fuer das Editor-Vorschaubild (N6 Task 20), nur Katalog-Bilder.
    pub src_sig: Option<[u8; 32]>,
    /// CPU-Proxy aus `Editable` (N7 Ruling 5): Neuaufbau der GPU-Mittel,
    /// wenn die Lupe sie freigegeben hat.
    pub proxy: Option<Arc<Rgb16Image>>,
    /// N7 Task 12: zuletzt angewandtes bzw. gespeichertes Preset (Web
    /// `loadedPresetId`); jede neue Sitzung (Bildwechsel) beginnt ohne.
    pub loaded_preset_id: Option<PresetId>,
    /// Brennweite aus der Katalog-Zeile (mm), Vorrang vor `meta.focal_len`.
    pub row_focal_len: Option<f64>,
    /// Smart-Suggestion dieser Sitzung (einmal je Oeffnen).
    pub suggest: SuggestPhase,
    /// N7 Task 14: das laufende Neuladen (`catalog_reload`) loest einen
    /// Konflikt (Banner, eigener Stand als Undo-Schritt).
    pub reload_conflict: bool,
    /// N7 Task 14: Antwort eines Neuladens, die waehrend einer Geste kam;
    /// angewandt, sobald die Geste endet (nur `logic()`).
    pub reload_waiting: Option<ReloadAnswer>,
    /// N7 Task 14: ein `ImagesChanged` dieses Bildes kam, waehrend die
    /// Sitzung ruhte (Bibliothek): beim Zurueckwechseln neu laden, wenn die
    /// Revision abweicht (Spec „Editor-Sitzung und Revision“).
    pub catalog_touched: bool,
}

/// Antwort von `load_edit` fuer ein Neuladen (N7 Task 14).
#[derive(Clone, Debug)]
pub struct ReloadAnswer {
    pub state: Option<Box<ImageEditState>>,
    pub revision: i64,
    pub sidecar: Option<StoredSidecar>,
    pub conflict: bool,
}

/// Ablauf der Smart-Suggestion je Sitzung (Spec „Smart-Suggestion im
/// Editor“).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SuggestPhase {
    /// Wartet auf den ersten fertigen Render.
    #[default]
    Waiting,
    /// Readback der entwickelten Ausgabe ist bestellt bzw. unterwegs.
    Reading,
    /// Statistik wird ausserhalb des UI-Threads gerechnet.
    Computing,
    /// Ergebnis (Genre oder keins); kein weiterer Readback.
    Done(Option<Genre>),
}

impl Session {
    pub fn new(generation: u64, path: PathBuf, origin: OpenOrigin, proxy_edge: u32) -> Session {
        Session {
            generation,
            path,
            origin,
            stage: Stage::Opening,
            file_size: None,
            fingerprint: None,
            finished: false,
            sidecar: None,
            meta: None,
            format: None,
            decoded: false,
            proxy_installed: false,
            preview_installed: false,
            full_available: false,
            full_lost: false,
            proxy_edge,
            proxy_open_edge: proxy_edge,
            image_id: None,
            catalog_edit: CatalogEdit::None,
            edit_revision: 0,
            catalog_reload: None,
            row_mtime_ns: None,
            src_sig: None,
            proxy: None,
            loaded_preset_id: None,
            row_focal_len: None,
            suggest: SuggestPhase::Waiting,
            reload_conflict: false,
            reload_waiting: None,
            catalog_touched: false,
        }
    }

    /// Dateiname (verlustbehaftet bei Nicht-UTF-8).
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    /// Bearbeitbar werden darf es, sobald Proxy hochgeladen, Begleitdatei
    /// gelesen und (Katalog-Bild) die Bearbeitung des Katalogs da ist (auf
    /// den Fingerabdruck wird nicht gewartet).
    pub fn ready_for_editing(&self) -> bool {
        matches!(self.stage, Stage::Opening | Stage::Preview)
            && self.decoded
            && self.proxy_installed
            && self.sidecar.is_some()
            && !matches!(self.catalog_edit, CatalogEdit::Waiting(_))
    }
}

/// Art eines Banners; hoechstens eins je Art.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    Error,
    Decoding,
    CameraInfo,
    He,
    Sidecar,
    Restart,
    Software,
    DialogMissing,
    /// Lose Datei bei offenem Katalog: „Dieses Bild ist nicht im Katalog.“
    /// mit „Ordner in den Katalog aufnehmen“ (N6, A22).
    CatalogAddFolder,
    /// In der Bibliothek: Laufwerk nicht verbunden bzw. Datei fehlt (N6,
    /// Oeffnen im Editor ging nicht).
    VolumeOffline,
    /// `settings.toml` nicht lesbar: in dieser Sitzung wird nichts
    /// gespeichert (Review r2 APPEDITOR-3).
    Settings,
    /// N7 Task 12: Smart-Suggestion `preset-suggestion` (bis zum naechsten
    /// Bild ausblendbar).
    Suggestion,
    /// N7 Task 14: Katalogstand nach Konflikt neu geladen, eigener Stand
    /// liegt als Undo-Schritt davor (`editor-conflict-notice`).
    Conflict,
    /// N7 Task 14: Katalog-Schreibfehler beim Speichern (`EditFailed`),
    /// zeigt wie ein Fehler (`editor-error`).
    CatalogWrite,
    /// N10 Task 5: Update-Hinweis (neue Version, „aktuell“, Fehler der
    /// manuellen Pruefung); gehoert nicht zum Bild.
    Update,
}

impl BannerKind {
    /// Gehoert zum Bild und verschwindet beim Bildwechsel.
    pub fn per_image(self) -> bool {
        !matches!(
            self,
            BannerKind::Restart | BannerKind::Software | BannerKind::Settings | BannerKind::Update
        )
    }
}

/// Knopf in einem Banner; laeuft ueber den Befehlsbus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerAction {
    pub label: &'static str,
    pub command: &'static str,
    pub test_id: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub kind: BannerKind,
    pub text: String,
    pub actions: Vec<BannerAction>,
    pub closable: bool,
}

impl Banner {
    pub fn new(kind: BannerKind, text: impl Into<String>, closable: bool) -> Banner {
        Banner {
            kind,
            text: text.into(),
            actions: Vec::new(),
            closable,
        }
    }

    pub fn error(text: impl Into<String>) -> Banner {
        Banner::new(BannerKind::Error, text, true)
    }
}

/// Befehle der Banner-Knoepfe der Begleitdatei (laufen ueber den
/// Befehlsbus, `CommandBus::builtin`).
pub mod banner_cmd {
    /// „Trotzdem anwenden“ (anderes Bild).
    pub const SIDECAR_APPLY_ANYWAY: &str = "builtin.sidecar.apply_anyway";
    /// „Trotzdem behalten“ (fremder Fingerabdruck nach eigener Aenderung).
    pub const SIDECAR_KEEP_ANYWAY: &str = "builtin.sidecar.keep_anyway";
    /// „Verwerfen“ (ebenda).
    pub const SIDECAR_DISCARD: &str = "builtin.sidecar.discard";
    /// „Fremde Version übernehmen“ (Konflikt, eigener Stand gewann).
    pub const SIDECAR_TAKE_FOREIGN: &str = "builtin.sidecar.take_foreign";
    /// „Ordner in den Katalog aufnehmen“ (lose Datei, N6 A22).
    pub const CATALOG_ADD_FOLDER: &str = "builtin.catalog.add_folder";
    /// „Anwenden“ der Smart-Suggestion (N7 Task 12).
    pub const SUGGESTION_APPLY: &str = "builtin.suggestion.apply";
    /// „Zur Download-Seite“ im Update-Hinweis (N10 Task 5).
    pub const UPDATE_DOWNLOAD: &str = "builtin.update.download";
    /// Alle, in Reihenfolge der Registrierung.
    pub const ALL: [&str; 7] = [
        SIDECAR_APPLY_ANYWAY,
        SIDECAR_KEEP_ANYWAY,
        SIDECAR_DISCARD,
        SIDECAR_TAKE_FOREIGN,
        CATALOG_ADD_FOLDER,
        SUGGESTION_APPLY,
        UPDATE_DOWNLOAD,
    ];
}

/// Text mit angehaengten technischen Details.
fn mit_details(basis: &str, details: Option<String>) -> String {
    match details {
        Some(d) if !d.is_empty() => format!(
            "{basis}{}{d}{}",
            strings::DETAILS_PREFIX,
            strings::DETAILS_SUFFIX
        ),
        _ => basis.to_owned(),
    }
}

/// Deutscher Text eines Decode-Fehlers (Spec „Fehlerbehandlung“): eigener
/// Text je Variante aus `strings`, Details angehaengt und nicht uebersetzt;
/// HE wortgleich `HE_UNSUPPORTED_MESSAGE`; `Cancelled` zeigt nichts.
pub fn raw_error_text(e: &RawError) -> Option<String> {
    let (basis, details) = match e {
        RawError::Cancelled => return None,
        RawError::Io(err) => (strings::ERR_IO, Some(err.to_string())),
        RawError::Unsupported { detail } => (strings::ERR_UNSUPPORTED, Some(detail.clone())),
        RawError::Corrupt { code, detail } => {
            let d = if *code < 0 {
                detail.clone()
            } else {
                format!("LibRaw {code}: {detail}")
            };
            (strings::ERR_CORRUPT, Some(d))
        }
        RawError::OutOfMemory => (strings::ERR_OUT_OF_MEMORY, None),
        RawError::TooLarge { width, height } => {
            (strings::ERR_TOO_LARGE, Some(format!("{width}x{height}")))
        }
        RawError::UnsupportedCompression(c) if c.is_high_efficiency() => {
            return Some(strings::HE_NOTICE.to_owned());
        }
        RawError::UnsupportedCompression(c) => (strings::ERR_COMPRESSION, Some(format!("{c:?}"))),
    };
    Some(mit_details(basis, details))
}

/// Proxy-Neuaufbau noetig: gebraucht groesser als vorhanden oder kleiner als
/// 75 % davon (Speicher sparen nach Verkleinern).
pub fn proxy_rebuild_needed(current: u32, needed: u32) -> bool {
    needed > current || f64::from(needed) < 0.75 * f64::from(current)
}

/// Wartezeit nach der letzten Groessenaenderung.
pub const REBUILD_DELAY_MS: Millis = 300;

/// Zeitgeber fuer den Neuaufbau: 300 ms nach der letzten Groessenaenderung,
/// sofort bei DPR-Wechsel; Groessen mit 0 in einer Achse (minimiert)
/// zaehlen nicht (Review Focus 1).
#[derive(Clone, Debug, Default)]
pub struct RebuildTimer {
    size: Option<[u32; 2]>,
    dpr: Option<f32>,
    changed_at: Option<Millis>,
    immediate: bool,
}

impl RebuildTimer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aktuelle Viewport-Groesse in logischen Pixeln und Skalierung.
    pub fn on_size(&mut self, now: Millis, size: [u32; 2], dpr: f32) {
        if size[0] == 0 || size[1] == 0 || !dpr.is_finite() || dpr <= 0.0 {
            return;
        }
        if self.dpr.is_some_and(|d| d != dpr) {
            self.immediate = true;
        }
        if self.size != Some(size) {
            self.changed_at = Some(now);
        }
        self.size = Some(size);
        self.dpr = Some(dpr);
    }

    /// Faellig: lange Kante des gebrauchten Proxys.
    pub fn due(&mut self, now: Millis) -> Option<u32> {
        let faellig = self.immediate
            || self
                .changed_at
                .is_some_and(|t| now >= t.saturating_add(REBUILD_DELAY_MS));
        if !faellig {
            return None;
        }
        self.immediate = false;
        self.changed_at = None;
        let (size, dpr) = (self.size?, self.dpr?);
        Some(proxy_long_edge(size[0].max(size[1]), dpr))
    }

    /// Zeitpunkt, zu dem `due` etwas liefert (fuer `request_repaint_after`).
    pub fn next_deadline(&self) -> Option<Millis> {
        if self.immediate {
            return Some(0);
        }
        self.changed_at.map(|t| t.saturating_add(REBUILD_DELAY_MS))
    }
}

//! `settings.toml` (Spec „Einstellungen“): im Konfigordner
//! (`lumen_sidecar::app_dirs::config_dir()`), gelesen beim Start, geschrieben
//! entprellt (1 s) und beim Beenden, atomar ueber
//! `lumen_sidecar::write_atomic` (Ruling 12). Keine eframe-`persistence`.
//!
//! Inhalt N3: `single_key_shortcuts` (true), `sections.<panelId>`
//! (offen/zu), `last_folder`. N6 (Spec „Einstellungen“): `[library]` (Ansicht,
//! Kachelgroesse, Quelle, `[library.filter]` als `filter_to_pairs` ohne
//! Standardwerte), `[import]` (Fotowurzel, Karten-Banner, XMP schreiben,
//! Sprache der Labelnamen), `[cache]` (1600er-Grenze). N8: `[export]`
//! (zuletzt benutzte Export-Werte, Spec N8 „Dialog“). N7: `[presets]`
//! `last_dir` (letzter Ordner der YAML-Dialoge). N11: `[storage]` (`dir`,
//! `moved_from`, `moved_from_cache`; Spec „Lumen-Ordner“). Unbekannte Schluessel
//! bleiben erhalten (privater `toml::Table`, auch in den N6-Tabellen). Eine defekte Datei (kein TOML, oder ein bekannter Schluessel
//! mit falschem Typ) ergibt Standardwerte plus Warnung fuer stderr; das
//! naechste Schreiben ersetzt sie (vorher Kopie nach `settings.toml.bak`,
//! Review r2 APPEDITOR-3; ungueltiges UTF-8 zaehlt als defekt). Eine nicht lesbare Datei (Rechte, E/A-Fehler,
//! nicht `NotFound`) ergibt ebenfalls Standardwerte, wird in dieser Sitzung aber
//! nie beschrieben (`load_checked`, Review r1 APPEDITOR-10).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use lumen_catalog::xmp::LabelLang;
use lumen_core::library::filter::{
    FILTER_PARAM_KEYS, LibraryFilter, filter_from_pairs, filter_to_pairs,
};
use lumen_core::library::view_prefs::{LibraryView, TILE_DEFAULT, clamp_tile};

use crate::clock::{Clock, Millis};
use crate::strings;

/// Dateiname im Konfigordner.
pub const FILE_NAME: &str = "settings.toml";
/// Entprellzeit fuer das Schreiben.
pub const DEBOUNCE_MS: Millis = 1_000;

const KEY_SINGLE: &str = "single_key_shortcuts";
const KEY_SECTIONS: &str = "sections";
const KEY_LAST_FOLDER: &str = "last_folder";
const KEY_LIBRARY: &str = "library";
const KEY_IMPORT: &str = "import";
const KEY_CACHE: &str = "cache";
const KEY_VIEW: &str = "view";
const KEY_TILE_SIZE: &str = "tile_size";
const KEY_AUTO_ADVANCE: &str = "auto_advance";
const KEY_SOURCE: &str = "source";
const KEY_FILTER: &str = "filter";
const KEY_PHOTO_ROOT: &str = "photo_root";
const KEY_CARD_PROMPT: &str = "card_prompt";
const KEY_XMP_WRITE: &str = "xmp_write";
const KEY_XMP_LABEL_NAMES: &str = "xmp_label_names";
const KEY_THUMBS_1600_MAX_MB: &str = "thumbs_1600_max_mb";
const KEY_EXPORT: &str = "export";
const KEY_FORMAT: &str = "format";
const KEY_QUALITY: &str = "quality";
const KEY_TIFF_DEFLATE: &str = "tiff_deflate";
const KEY_SIZE: &str = "size";
const KEY_META: &str = "meta";
const KEY_TARGET: &str = "target";
const KEY_FOLDER: &str = "folder";
const KEY_PRESETS: &str = "presets";
const KEY_LAST_DIR: &str = "last_dir";
const KEY_NET: &str = "net";
const KEY_SERVER: &str = "server";
const KEY_UPDATE: &str = "update";
const KEY_CHECK: &str = "check";
const KEY_LAST_CHECK_AT: &str = "last_check_at";
const KEY_DISMISSED: &str = "dismissed";
const KEY_ONBOARDING: &str = "onboarding";
const KEY_DONE: &str = "done";
/// N11: `[storage]` (Spec „Lumen-Ordner“).
pub const KEY_STORAGE: &str = "storage";
/// `[storage] dir`: absoluter Pfad des Lumen-Ordners.
pub const KEY_DIR: &str = "dir";
/// `[storage] moved_from`: alter Datenordner nach dem Verschieben.
pub const KEY_MOVED_FROM: &str = "moved_from";
/// `[storage] moved_from_cache`: alter Cache-Ordner nach dem Verschieben.
pub const KEY_MOVED_FROM_CACHE: &str = "moved_from_cache";
/// Standard-Server des Marketplace (N9, `[net] server`).
pub const NET_SERVER_DEFAULT: &str = "https://lumen.mr-development.de";
/// Umgebungsvariable, die `[net] server` ueberschreibt (Tests, Spec „Crate lumen-net“).
pub const NET_SERVER_ENV: &str = "LUMEN_SERVER_URL";
/// Standard der 1600er-Grenze in MB.
pub const THUMBS_1600_MAX_MB_DEFAULT: u64 = 2_048;
/// Ordner unter dem Bilder-Ordner fuer den Kamera-Import (A11).
const PHOTO_ROOT_SUBDIR: &str = "Fotos";

/// Sektion, die ohne gespeicherten Wert offen ist (Spec „Seitenleiste“:
/// Licht offen, Farbe/HSL/Tonkurve zu).
const OPEN_BY_DEFAULT: &[&str] = &["builtin.light"];

/// Quelle der Bibliothek (`library.source`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LibrarySource {
    #[default]
    All,
    LastImport,
    Missing,
    /// Katalog-Ordner (inklusive Unterordner, A32).
    Folder(i64),
}

impl LibrarySource {
    /// "all" | "last-import" | "missing" | "folder:<id>".
    pub fn wire_name(self) -> String {
        match self {
            LibrarySource::All => "all".into(),
            LibrarySource::LastImport => "last-import".into(),
            LibrarySource::Missing => "missing".into(),
            LibrarySource::Folder(id) => format!("folder:{id}"),
        }
    }

    pub fn from_wire(s: &str) -> Option<LibrarySource> {
        match s {
            "all" => Some(LibrarySource::All),
            "last-import" => Some(LibrarySource::LastImport),
            "missing" => Some(LibrarySource::Missing),
            _ => s
                .strip_prefix("folder:")
                .and_then(|n| n.parse().ok())
                .map(LibrarySource::Folder),
        }
    }
}

/// `[library]`.
#[derive(Clone, Debug, PartialEq)]
pub struct LibrarySettings {
    pub view: LibraryView,
    /// Kachelbreite in logischen Pixeln (`clamp_tile`).
    pub tile_size: u32,
    pub source: LibrarySource,
    pub filter: LibraryFilter,
    /// Lupe: nach Bewertung/Label/Markierung zum naechsten Bild (N7, Web
    /// `lumen.library.autoAdvance`, Standard aus).
    pub auto_advance: bool,
    extra: toml::Table,
    filter_extra: toml::Table,
}

impl Default for LibrarySettings {
    fn default() -> Self {
        LibrarySettings {
            view: LibraryView::Grid,
            tile_size: TILE_DEFAULT,
            source: LibrarySource::All,
            filter: LibraryFilter::default(),
            auto_advance: false,
            extra: toml::Table::new(),
            filter_extra: toml::Table::new(),
        }
    }
}

/// `[import]`.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportSettings {
    /// Kamera-Import-Wurzel; `None` = Standard (`photo_root_or_default`).
    pub photo_root: Option<PathBuf>,
    /// Banner bei erkannter Karte.
    pub card_prompt: bool,
    /// „Bewertungen in XMP schreiben“ (O1 = b, Standard an).
    pub xmp_write: bool,
    /// Sprache neuer `xmp:Label`-Werte (TOML `xmp_label_names`, A62).
    pub xmp_label_lang: LabelLang,
    extra: toml::Table,
}

impl Default for ImportSettings {
    fn default() -> Self {
        ImportSettings {
            photo_root: None,
            card_prompt: true,
            xmp_write: true,
            xmp_label_lang: LabelLang::De,
            extra: toml::Table::new(),
        }
    }
}

impl ImportSettings {
    /// Gesetzte Wurzel, sonst der Standard der Plattform (A11).
    pub fn photo_root_or_default(&self) -> Option<PathBuf> {
        self.photo_root.clone().or_else(system_photo_root)
    }
}

/// `[cache]`.
#[derive(Clone, Debug, PartialEq)]
pub struct CacheSettings {
    pub thumbs_1600_max_mb: u64,
    extra: toml::Table,
}

impl Default for CacheSettings {
    fn default() -> Self {
        CacheSettings {
            thumbs_1600_max_mb: THUMBS_1600_MAX_MB_DEFAULT,
            extra: toml::Table::new(),
        }
    }
}

/// Format im Export-Dialog (ohne Qualitaet bzw. Kompression).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormatKind {
    Jpeg,
    Png,
    Tiff,
}

impl ExportFormatKind {
    pub fn wire_name(self) -> &'static str {
        match self {
            ExportFormatKind::Jpeg => "jpeg",
            ExportFormatKind::Png => "png",
            ExportFormatKind::Tiff => "tiff",
        }
    }

    pub fn from_wire(s: &str) -> Option<ExportFormatKind> {
        match s {
            "jpeg" => Some(ExportFormatKind::Jpeg),
            "png" => Some(ExportFormatKind::Png),
            "tiff" => Some(ExportFormatKind::Tiff),
            _ => None,
        }
    }

    pub fn of(f: lumen_export::Format) -> ExportFormatKind {
        match f {
            lumen_export::Format::Jpeg { .. } => ExportFormatKind::Jpeg,
            lumen_export::Format::Png => ExportFormatKind::Png,
            lumen_export::Format::Tiff { .. } => ExportFormatKind::Tiff,
        }
    }
}

/// `[export]`: zuletzt benutzte Werte des Export-Dialogs (Spec N8 „Dialog“).
/// `quality`, `tiff_deflate` und `long_edge` bleiben auch gemerkt, wenn das
/// Format bzw. die Groesse gerade anders steht; `folder` auch bei Ziel
/// „neben dem Original“. TOML: `size` = `"original"` oder Zahl,
/// `meta` = `"camera"`/`"none"`, `target` = `"beside"`/`"folder"`.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportSettings {
    pub format: ExportFormatKind,
    pub quality: u8,
    pub tiff_deflate: bool,
    /// `None` = Original.
    pub size: Option<u32>,
    /// Gemerkte lange Kante (auch bei „Original“).
    pub long_edge: u32,
    pub meta: lumen_export::MetaMode,
    /// Fester Ordner gewaehlt (sonst `Export/` neben dem Original).
    pub fixed: bool,
    pub folder: Option<PathBuf>,
    extra: toml::Table,
}

/// Standard-Qualitaet und -Kante = Vorgabe „Web“.
const EXPORT_DEFAULT_QUALITY: u8 = 85;
const EXPORT_DEFAULT_LONG_EDGE: u32 = 2048;

impl Default for ExportSettings {
    fn default() -> Self {
        ExportSettings {
            format: ExportFormatKind::Jpeg,
            quality: EXPORT_DEFAULT_QUALITY,
            tiff_deflate: true,
            size: Some(EXPORT_DEFAULT_LONG_EDGE),
            long_edge: EXPORT_DEFAULT_LONG_EDGE,
            meta: lumen_export::MetaMode::CameraLens,
            fixed: false,
            folder: None,
            extra: toml::Table::new(),
        }
    }
}

impl ExportSettings {
    /// Export-Optionen aus den gemerkten Werten. Fester Ordner ohne Ordner =
    /// neben dem Original.
    pub fn options(&self) -> lumen_export::ExportOptions {
        use lumen_export::{Format, Size, Target};
        let format = match self.format {
            ExportFormatKind::Jpeg => Format::Jpeg {
                quality: self.quality,
            },
            ExportFormatKind::Png => Format::Png,
            ExportFormatKind::Tiff => Format::Tiff {
                deflate: self.tiff_deflate,
            },
        };
        let size = self.size.map_or(Size::Original, Size::long_edge);
        let target = match (&self.folder, self.fixed) {
            (Some(f), true) => Target::Folder(f.clone()),
            _ => Target::BesideOriginal,
        };
        lumen_export::ExportOptions {
            format,
            size,
            meta: self.meta,
            target,
        }
    }

    /// Uebernimmt Optionen (Bestaetigen im Dialog); gemerkte Werte anderer
    /// Formate bleiben.
    pub fn take_options(&mut self, o: &lumen_export::ExportOptions) {
        use lumen_export::{Format, Size, Target};
        self.format = ExportFormatKind::of(o.format);
        match o.format {
            Format::Jpeg { quality } => self.quality = quality,
            Format::Tiff { deflate } => self.tiff_deflate = deflate,
            Format::Png => {}
        }
        match o.size {
            Size::Original => self.size = None,
            Size::LongEdge(n) => {
                self.size = Some(n);
                self.long_edge = n;
            }
        }
        self.meta = o.meta;
        match &o.target {
            Target::BesideOriginal => self.fixed = false,
            Target::Folder(f) => {
                self.fixed = true;
                self.folder = Some(f.clone());
            }
        }
    }

    fn from_table(mut t: toml::Table) -> Result<ExportSettings, String> {
        let mut s = ExportSettings::default();
        if let Some(v) = take_str(&mut t, KEY_EXPORT, KEY_FORMAT)? {
            s.format = ExportFormatKind::from_wire(&v).unwrap_or(s.format);
        }
        if let Some(v) = take_int(&mut t, KEY_EXPORT, KEY_QUALITY)? {
            s.quality = u8::try_from(v.clamp(1, 100)).unwrap_or(EXPORT_DEFAULT_QUALITY);
        }
        if let Some(v) = take_bool(&mut t, KEY_EXPORT, KEY_TIFF_DEFLATE)? {
            s.tiff_deflate = v;
        }
        match t.remove(KEY_SIZE) {
            None => {}
            Some(toml::Value::String(v)) if v == "original" => s.size = None,
            Some(toml::Value::Integer(n)) => {
                let n = u32::try_from(n.max(0)).unwrap_or(u32::MAX).clamp(
                    lumen_export::Size::MIN_LONG_EDGE,
                    lumen_export::Size::MAX_LONG_EDGE,
                );
                s.size = Some(n);
                s.long_edge = n;
            }
            Some(_) => {
                return Err(format!(
                    "{KEY_EXPORT}.{KEY_SIZE}: \"original\" oder Zahl erwartet"
                ));
            }
        }
        if let Some(v) = take_str(&mut t, KEY_EXPORT, KEY_META)? {
            s.meta = match v.as_str() {
                "none" => lumen_export::MetaMode::None,
                _ => lumen_export::MetaMode::CameraLens,
            };
        }
        if let Some(v) = take_str(&mut t, KEY_EXPORT, KEY_TARGET)? {
            s.fixed = v == "folder";
        }
        if let Some(v) = take_str(&mut t, KEY_EXPORT, KEY_FOLDER)? {
            s.folder = (!v.is_empty()).then(|| PathBuf::from(v));
        }
        s.extra = t;
        Ok(s)
    }

    fn to_table(&self) -> toml::Table {
        let mut t = self.extra.clone();
        t.insert(KEY_FORMAT.into(), self.format.wire_name().into());
        t.insert(KEY_QUALITY.into(), i64::from(self.quality).into());
        t.insert(KEY_TIFF_DEFLATE.into(), self.tiff_deflate.into());
        match self.size {
            None => t.insert(KEY_SIZE.into(), "original".into()),
            Some(n) => t.insert(KEY_SIZE.into(), i64::from(n).into()),
        };
        let meta = match self.meta {
            lumen_export::MetaMode::CameraLens => "camera",
            lumen_export::MetaMode::None => "none",
        };
        t.insert(KEY_META.into(), meta.into());
        let target = if self.fixed { "folder" } else { "beside" };
        t.insert(KEY_TARGET.into(), target.into());
        if let Some(p) = self.folder.as_deref().and_then(Path::to_str) {
            t.insert(KEY_FOLDER.into(), p.into());
        }
        t
    }
}

/// `[presets]` (N7 Task 13): letzter Ordner der YAML-Dialoge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PresetSettings {
    pub last_dir: Option<PathBuf>,
    extra: toml::Table,
}

impl PresetSettings {
    fn from_table(mut t: toml::Table) -> Result<PresetSettings, String> {
        let mut s = PresetSettings::default();
        if let Some(v) = take_str(&mut t, KEY_PRESETS, KEY_LAST_DIR)? {
            s.last_dir = (!v.is_empty()).then(|| PathBuf::from(v));
        }
        s.extra = t;
        Ok(s)
    }

    /// Tabelle; ein Pfad ohne gueltiges UTF-8 faellt weg (wie
    /// `last_folder`).
    fn to_table(&self) -> toml::Table {
        let mut t = self.extra.clone();
        if let Some(p) = self.last_dir.as_deref().and_then(Path::to_str) {
            t.insert(KEY_LAST_DIR.into(), p.into());
        }
        t
    }
}

/// `[net]` (N9): Server des Marketplace. Geprueft wird die Adresse erst beim
/// ersten Netzauftrag (`lumen_net::ServerUrl::parse`), nie beim Start.
#[derive(Clone, Debug, PartialEq)]
pub struct NetSettings {
    pub server: String,
    extra: toml::Table,
}

impl Default for NetSettings {
    fn default() -> Self {
        NetSettings {
            server: NET_SERVER_DEFAULT.to_owned(),
            extra: toml::Table::new(),
        }
    }
}

impl NetSettings {
    fn from_table(mut t: toml::Table) -> Result<NetSettings, String> {
        let mut s = NetSettings::default();
        if let Some(v) = take_str(&mut t, KEY_NET, KEY_SERVER)? {
            s.server = v;
        }
        s.extra = t;
        Ok(s)
    }

    /// Tabelle; der Standard-Server wird nicht geschrieben.
    fn to_table(&self) -> toml::Table {
        let mut t = self.extra.clone();
        if self.server != NET_SERVER_DEFAULT {
            t.insert(KEY_SERVER.into(), self.server.clone().into());
        }
        t
    }

    /// Wirksame Adresse: `LUMEN_SERVER_URL` (nicht leer) vor `server`.
    pub fn effective_server(&self, env: Option<&str>) -> String {
        match env.map(str::trim) {
            Some(e) if !e.is_empty() => e.to_owned(),
            _ => self.server.clone(),
        }
    }
}

/// `[update]` (N10): Update-Check. `check` fehlt = aus (keine Zustimmung).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpdateSettings {
    pub check: Option<bool>,
    /// Sekunden UTC (Wanduhr) der letzten Pruefung.
    pub last_check_at: Option<i64>,
    /// Version, deren Banner ausgeblendet wurde.
    pub dismissed: Option<String>,
    extra: toml::Table,
}

impl UpdateSettings {
    fn from_table(mut t: toml::Table) -> Result<UpdateSettings, String> {
        let mut s = UpdateSettings {
            check: take_bool(&mut t, KEY_UPDATE, KEY_CHECK)?,
            last_check_at: take_int(&mut t, KEY_UPDATE, KEY_LAST_CHECK_AT)?,
            dismissed: take_str(&mut t, KEY_UPDATE, KEY_DISMISSED)?,
            extra: toml::Table::new(),
        };
        s.extra = t;
        Ok(s)
    }

    fn to_table(&self) -> toml::Table {
        let mut t = self.extra.clone();
        if let Some(c) = self.check {
            t.insert(KEY_CHECK.into(), c.into());
        }
        if let Some(a) = self.last_check_at {
            t.insert(KEY_LAST_CHECK_AT.into(), a.into());
        }
        if let Some(d) = &self.dismissed {
            t.insert(KEY_DISMISSED.into(), d.clone().into());
        }
        t
    }
}

/// `[onboarding]` (N10): Einfuehrung schon gezeigt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OnboardingSettings {
    pub done: bool,
    extra: toml::Table,
}

impl OnboardingSettings {
    fn from_table(mut t: toml::Table) -> Result<OnboardingSettings, String> {
        let done = take_bool(&mut t, KEY_ONBOARDING, KEY_DONE)?.unwrap_or(false);
        Ok(OnboardingSettings { done, extra: t })
    }

    fn to_table(&self) -> toml::Table {
        let mut t = self.extra.clone();
        if self.done {
            t.insert(KEY_DONE.into(), true.into());
        }
        t
    }
}

/// `[storage]` (N11, Spec „Lumen-Ordner“): Ort des Lumen-Ordners und nach
/// dem Verschieben die alten Wurzeln. Alle Pfade muessen absolut sein (sonst
/// ist die Datei defekt); leerer Text = nicht gesetzt. Ein Pfad ohne gueltiges
/// UTF-8 faellt beim Schreiben weg (wie `last_folder`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StorageSettings {
    pub dir: Option<PathBuf>,
    pub moved_from: Option<PathBuf>,
    pub moved_from_cache: Option<PathBuf>,
    extra: toml::Table,
}

impl StorageSettings {
    fn from_table(mut t: toml::Table) -> Result<StorageSettings, String> {
        let dir = take_abs_path(&mut t, KEY_DIR)?;
        let moved_from = take_abs_path(&mut t, KEY_MOVED_FROM)?;
        let moved_from_cache = take_abs_path(&mut t, KEY_MOVED_FROM_CACHE)?;
        Ok(StorageSettings {
            dir,
            moved_from,
            moved_from_cache,
            extra: t,
        })
    }

    fn to_table(&self) -> toml::Table {
        let mut t = self.extra.clone();
        for (key, p) in [
            (KEY_DIR, &self.dir),
            (KEY_MOVED_FROM, &self.moved_from),
            (KEY_MOVED_FROM_CACHE, &self.moved_from_cache),
        ] {
            if let Some(p) = p.as_deref().and_then(Path::to_str) {
                t.insert(key.into(), p.into());
            }
        }
        t
    }
}

/// `[storage]` nachsichtig aus einer TOML-Tabelle: jeder Schluessel fuer
/// sich, ein falscher Wert (kein Text, relativ) gilt als nicht gesetzt.
fn storage_lenient(mut t: toml::Table) -> StorageSettings {
    let Some(toml::Value::Table(mut st)) = t.remove(KEY_STORAGE) else {
        return StorageSettings::default();
    };
    let mut pfad = |key: &str| take_abs_path(&mut st, key).ok().flatten();
    let dir = pfad(KEY_DIR);
    let moved_from = pfad(KEY_MOVED_FROM);
    let moved_from_cache = pfad(KEY_MOVED_FROM_CACHE);
    StorageSettings {
        dir,
        moved_from,
        moved_from_cache,
        extra: st,
    }
}

/// `[storage]` aus `settings.toml.bak` (nachsichtig); fehlt oder ist sie
/// unlesbar: leer.
fn storage_from_backup(path: &Path) -> StorageSettings {
    std::fs::read_to_string(backup_path(path))
        .ok()
        .and_then(|t| t.parse::<toml::Table>().ok())
        .map(storage_lenient)
        .unwrap_or_default()
}

/// `[storage].<key>` als absoluter Pfad; leer = `None`.
fn take_abs_path(t: &mut toml::Table, key: &str) -> Result<Option<PathBuf>, String> {
    match take_str(t, KEY_STORAGE, key)? {
        None => Ok(None),
        Some(v) if v.is_empty() => Ok(None),
        Some(v) => {
            let p = PathBuf::from(v);
            if p.is_absolute() {
                Ok(Some(p))
            } else {
                Err(format!("{KEY_STORAGE}.{key}: absoluter Pfad erwartet"))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub single_key_shortcuts: bool,
    pub sections: BTreeMap<String, bool>,
    pub last_folder: Option<PathBuf>,
    pub library: LibrarySettings,
    pub import: ImportSettings,
    pub cache: CacheSettings,
    pub export: ExportSettings,
    pub presets: PresetSettings,
    /// N9: `[net]`.
    pub net: NetSettings,
    /// N10: `[update]`.
    pub update: UpdateSettings,
    /// N10: `[onboarding]`.
    pub onboarding: OnboardingSettings,
    /// N11: `[storage]`.
    pub storage: StorageSettings,
    /// Unbekannte Schluessel, unveraendert zurueckgeschrieben.
    extra: toml::Table,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            single_key_shortcuts: true,
            sections: BTreeMap::new(),
            last_folder: None,
            library: LibrarySettings::default(),
            import: ImportSettings::default(),
            cache: CacheSettings::default(),
            export: ExportSettings::default(),
            presets: PresetSettings::default(),
            net: NetSettings::default(),
            update: UpdateSettings::default(),
            onboarding: OnboardingSettings::default(),
            storage: StorageSettings::default(),
            extra: toml::Table::new(),
        }
    }
}

/// Unterabschnitt `key` als Tabelle (fehlt → leer; anderer Typ → Fehler).
fn take_table(t: &mut toml::Table, key: &str) -> Result<toml::Table, String> {
    match t.remove(key) {
        None => Ok(toml::Table::new()),
        Some(toml::Value::Table(x)) => Ok(x),
        Some(_) => Err(format!("{key}: Tabelle erwartet")),
    }
}

fn take_str(t: &mut toml::Table, sec: &str, key: &str) -> Result<Option<String>, String> {
    match t.remove(key) {
        None => Ok(None),
        Some(toml::Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("{sec}.{key}: Text erwartet")),
    }
}

fn take_bool(t: &mut toml::Table, sec: &str, key: &str) -> Result<Option<bool>, String> {
    match t.remove(key) {
        None => Ok(None),
        Some(toml::Value::Boolean(b)) => Ok(Some(b)),
        Some(_) => Err(format!("{sec}.{key}: bool erwartet")),
    }
}

fn take_int(t: &mut toml::Table, sec: &str, key: &str) -> Result<Option<i64>, String> {
    match t.remove(key) {
        None => Ok(None),
        Some(toml::Value::Integer(i)) => Ok(Some(i)),
        Some(_) => Err(format!("{sec}.{key}: Zahl erwartet")),
    }
}

impl LibrarySettings {
    fn from_table(mut t: toml::Table) -> Result<LibrarySettings, String> {
        let mut s = LibrarySettings::default();
        if let Some(v) = take_str(&mut t, KEY_LIBRARY, KEY_VIEW)? {
            s.view = LibraryView::from_wire(&v).unwrap_or_default();
        }
        if let Some(v) = take_int(&mut t, KEY_LIBRARY, KEY_TILE_SIZE)? {
            s.tile_size = clamp_tile(u32::try_from(v.max(0)).unwrap_or(u32::MAX));
        }
        if let Some(v) = take_str(&mut t, KEY_LIBRARY, KEY_SOURCE)? {
            s.source = LibrarySource::from_wire(&v).unwrap_or_default();
        }
        if let Some(v) = take_bool(&mut t, KEY_LIBRARY, KEY_AUTO_ADVANCE)? {
            s.auto_advance = v;
        }
        let mut f = take_table(&mut t, KEY_FILTER)?;
        let mut pairs: Vec<(String, String)> = Vec::new();
        for key in FILTER_PARAM_KEYS {
            match f.remove(key) {
                Some(toml::Value::String(v)) => pairs.push((key.to_owned(), v)),
                Some(toml::Value::Array(a)) => {
                    pairs.extend(
                        a.into_iter()
                            .filter_map(|v| v.as_str().map(|v| (key.to_owned(), v.to_owned()))),
                    );
                }
                Some(_) => return Err(format!("{KEY_LIBRARY}.{KEY_FILTER}.{key}: Text erwartet")),
                None => {}
            }
        }
        s.filter = filter_from_pairs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        s.filter_extra = f;
        s.extra = t;
        Ok(s)
    }

    fn to_table(&self) -> toml::Table {
        let mut t = self.extra.clone();
        t.insert(KEY_VIEW.into(), self.view.wire_name().into());
        t.insert(KEY_TILE_SIZE.into(), i64::from(self.tile_size).into());
        t.insert(KEY_SOURCE.into(), self.source.wire_name().into());
        t.insert(KEY_AUTO_ADVANCE.into(), self.auto_advance.into());
        let mut f = self.filter_extra.clone();
        for (k, v) in filter_to_pairs(&self.filter, &[]) {
            if k == "colorLabel" {
                let e = f.entry(k).or_insert_with(|| toml::Value::Array(Vec::new()));
                if let toml::Value::Array(a) = e {
                    a.push(v.into());
                }
            } else {
                f.insert(k, v.into());
            }
        }
        if !f.is_empty() {
            t.insert(KEY_FILTER.into(), toml::Value::Table(f));
        }
        t
    }
}

impl ImportSettings {
    fn from_table(mut t: toml::Table) -> Result<ImportSettings, String> {
        let mut s = ImportSettings::default();
        if let Some(v) = take_str(&mut t, KEY_IMPORT, KEY_PHOTO_ROOT)? {
            s.photo_root = (!v.is_empty()).then(|| PathBuf::from(v));
        }
        if let Some(v) = take_bool(&mut t, KEY_IMPORT, KEY_CARD_PROMPT)? {
            s.card_prompt = v;
        }
        if let Some(v) = take_bool(&mut t, KEY_IMPORT, KEY_XMP_WRITE)? {
            s.xmp_write = v;
        }
        if let Some(v) = take_str(&mut t, KEY_IMPORT, KEY_XMP_LABEL_NAMES)? {
            s.xmp_label_lang = LabelLang::from_wire(&v).unwrap_or_default();
        }
        s.extra = t;
        Ok(s)
    }

    fn to_table(&self) -> toml::Table {
        let mut t = self.extra.clone();
        if let Some(p) = self.photo_root.as_deref().and_then(Path::to_str) {
            t.insert(KEY_PHOTO_ROOT.into(), p.into());
        }
        t.insert(KEY_CARD_PROMPT.into(), self.card_prompt.into());
        t.insert(KEY_XMP_WRITE.into(), self.xmp_write.into());
        t.insert(
            KEY_XMP_LABEL_NAMES.into(),
            self.xmp_label_lang.wire_name().into(),
        );
        t
    }
}

impl CacheSettings {
    fn from_table(mut t: toml::Table) -> Result<CacheSettings, String> {
        let mut s = CacheSettings::default();
        if let Some(v) = take_int(&mut t, KEY_CACHE, KEY_THUMBS_1600_MAX_MB)? {
            s.thumbs_1600_max_mb = u64::try_from(v).unwrap_or(0);
        }
        s.extra = t;
        Ok(s)
    }

    fn to_table(&self) -> toml::Table {
        let mut t = self.extra.clone();
        t.insert(
            KEY_THUMBS_1600_MAX_MB.into(),
            i64::try_from(self.thumbs_1600_max_mb)
                .unwrap_or(i64::MAX)
                .into(),
        );
        t
    }
}

/// Standard-Fotowurzel unter Linux (A11): `XDG_PICTURES_DIR` aus dem Text
/// von `~/.config/user-dirs.dirs` (`"$HOME/…"` oder absolut), sonst
/// `~/Pictures`, jeweils plus `Fotos`. Rein (Windows: `system_photo_root`).
pub fn default_photo_root(user_dirs: Option<&str>, home: &Path) -> PathBuf {
    let bilder = user_dirs.and_then(|text| {
        text.lines().find_map(|z| {
            let wert = z.trim().strip_prefix("XDG_PICTURES_DIR=")?;
            let wert = wert.trim().trim_matches('"');
            if wert == "$HOME" {
                Some(home.to_path_buf())
            } else if let Some(rest) = wert.strip_prefix("$HOME/") {
                Some(home.join(rest))
            } else if wert.starts_with('/') {
                Some(PathBuf::from(wert))
            } else {
                None
            }
        })
    });
    bilder
        .unwrap_or_else(|| home.join("Pictures"))
        .join(PHOTO_ROOT_SUBDIR)
}

/// Standard-Fotowurzel dieses Rechners; `None` ohne Benutzerordner.
#[cfg(not(windows))]
pub fn system_photo_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    let home = PathBuf::from(home);
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).ok();
    Some(default_photo_root(text.as_deref(), &home))
}

/// Windows: `FOLDERID_Pictures` (`SHGetKnownFolderPath`) plus `Fotos`.
#[cfg(windows)]
pub fn system_photo_root() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: gueltige GUID, kein Token (aktueller Nutzer), `raw` ist ein
    // Ausgabezeiger und wird unten freigegeben (CoTaskMemFree(NULL) erlaubt).
    let hr = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_Pictures,
            KF_FLAG_DEFAULT as u32,
            std::ptr::null_mut(),
            &mut raw,
        )
    };
    let path = if hr >= 0 && !raw.is_null() {
        // SAFETY: bei Erfolg ein nullterminierter UTF-16-String.
        let wide = unsafe {
            let mut len = 0usize;
            while *raw.add(len) != 0 {
                len += 1;
            }
            std::slice::from_raw_parts(raw, len)
        };
        Some(PathBuf::from(OsString::from_wide(wide)))
    } else {
        None
    };
    // SAFETY: `raw` stammt von SHGetKnownFolderPath (oder ist NULL).
    unsafe { CoTaskMemFree(raw as *const core::ffi::c_void) };
    path.filter(|p| p.is_absolute())
        .map(|p| p.join(PHOTO_ROOT_SUBDIR))
}

impl Settings {
    /// Pfad der Datei im Konfigordner; `None` ohne Konfigordner (dann bleiben
    /// die Einstellungen nur im Speicher).
    pub fn default_path() -> Option<PathBuf> {
        lumen_sidecar::app_dirs::config_dir().map(|d| d.join(FILE_NAME))
    }

    /// Liest die Einstellungen. `None` oder fehlende Datei: Standard ohne
    /// Warnung. Unlesbar oder defekt: Standard plus Warnung fuer stderr.
    pub fn load(path: Option<&Path>) -> (Settings, Option<String>) {
        let (s, w, _) = Settings::load_checked(path);
        (s, w)
    }

    /// Wie `load`, dazu: darf die Datei in dieser Sitzung geschrieben
    /// werden? `false` nur bei einem Lesefehler ausser `NotFound` (die
    /// intakte Datei samt unbekannter Schluessel bliebe sonst nicht erhalten).
    /// Ungueltiges UTF-8 (`InvalidData`) ist inhaltlich defekt, nicht
    /// unlesbar: Standardwerte, Schreiben erlaubt (Review r2 APPEDITOR-3;
    /// die App sichert vorher nach `.bak`).
    ///
    /// N11 (Final-Review storage-2): `[storage]` ist der einzige Verweis auf
    /// den Lumen-Ordner. Bei defekter oder unlesbarer Datei kommt er deshalb
    /// nachsichtig aus der Datei selbst (nur `[storage]`, andere kaputte
    /// Schluessel stoeren nicht) bzw., wenn die Datei kein TOML ist oder
    /// nicht lesbar, aus `settings.toml.bak`; sonst bleibt er leer.
    pub fn load_checked(path: Option<&Path>) -> (Settings, Option<String>, bool) {
        let Some(path) = path else {
            return (Settings::default(), None, true);
        };
        let gerettet = |storage: StorageSettings| Settings {
            storage,
            ..Settings::default()
        };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return (Settings::default(), None, true);
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                return (
                    gerettet(storage_from_backup(path)),
                    Some(warning(path, &e.to_string())),
                    true,
                );
            }
            Err(e) => {
                let w = warning_with(strings::SETTINGS_UNREADABLE_PREFIX, path, &e.to_string());
                return (gerettet(storage_from_backup(path)), Some(w), false);
            }
        };
        match Settings::from_toml(&text) {
            Ok(s) => (s, None, true),
            Err(e) => {
                let storage = match text.parse::<toml::Table>() {
                    Ok(t) => storage_lenient(t),
                    Err(_) => storage_from_backup(path),
                };
                (gerettet(storage), Some(warning(path, &e)), true)
            }
        }
    }

    fn from_toml(text: &str) -> Result<Settings, String> {
        let mut extra: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let mut s = Settings::default();
        if let Some(v) = extra.remove(KEY_SINGLE) {
            s.single_key_shortcuts = v
                .as_bool()
                .ok_or_else(|| format!("{KEY_SINGLE}: bool erwartet"))?;
        }
        if let Some(v) = extra.remove(KEY_SECTIONS) {
            let t = v
                .as_table()
                .ok_or_else(|| format!("{KEY_SECTIONS}: Tabelle erwartet"))?;
            for (id, open) in t {
                let open = open
                    .as_bool()
                    .ok_or_else(|| format!("{KEY_SECTIONS}.{id}: bool erwartet"))?;
                s.sections.insert(id.clone(), open);
            }
        }
        if let Some(v) = extra.remove(KEY_LAST_FOLDER) {
            let p = v
                .as_str()
                .ok_or_else(|| format!("{KEY_LAST_FOLDER}: Text erwartet"))?;
            s.last_folder = Some(PathBuf::from(p));
        }
        s.library = LibrarySettings::from_table(take_table(&mut extra, KEY_LIBRARY)?)?;
        s.import = ImportSettings::from_table(take_table(&mut extra, KEY_IMPORT)?)?;
        s.cache = CacheSettings::from_table(take_table(&mut extra, KEY_CACHE)?)?;
        s.export = ExportSettings::from_table(take_table(&mut extra, KEY_EXPORT)?)?;
        s.presets = PresetSettings::from_table(take_table(&mut extra, KEY_PRESETS)?)?;
        s.net = NetSettings::from_table(take_table(&mut extra, KEY_NET)?)?;
        s.update = UpdateSettings::from_table(take_table(&mut extra, KEY_UPDATE)?)?;
        s.onboarding = OnboardingSettings::from_table(take_table(&mut extra, KEY_ONBOARDING)?)?;
        s.storage = StorageSettings::from_table(take_table(&mut extra, KEY_STORAGE)?)?;
        s.extra = extra;
        Ok(s)
    }

    /// TOML-Text: unbekannte Schluessel plus die bekannten. `last_folder`
    /// fehlt, wenn der Pfad kein gueltiges UTF-8 ist (TOML kann ihn nicht
    /// verlustfrei halten).
    pub fn to_toml(&self) -> String {
        let mut t = self.extra.clone();
        t.insert(
            KEY_SINGLE.into(),
            toml::Value::Boolean(self.single_key_shortcuts),
        );
        if !self.sections.is_empty() {
            let sec: toml::Table = self
                .sections
                .iter()
                .map(|(k, v)| (k.clone(), toml::Value::Boolean(*v)))
                .collect();
            t.insert(KEY_SECTIONS.into(), toml::Value::Table(sec));
        }
        if let Some(p) = self.last_folder.as_deref().and_then(Path::to_str) {
            t.insert(KEY_LAST_FOLDER.into(), toml::Value::String(p.into()));
        }
        t.insert(
            KEY_LIBRARY.into(),
            toml::Value::Table(self.library.to_table()),
        );
        t.insert(
            KEY_IMPORT.into(),
            toml::Value::Table(self.import.to_table()),
        );
        t.insert(KEY_CACHE.into(), toml::Value::Table(self.cache.to_table()));
        t.insert(
            KEY_EXPORT.into(),
            toml::Value::Table(self.export.to_table()),
        );
        let presets = self.presets.to_table();
        if !presets.is_empty() {
            t.insert(KEY_PRESETS.into(), toml::Value::Table(presets));
        }
        let net = self.net.to_table();
        if !net.is_empty() {
            t.insert(KEY_NET.into(), toml::Value::Table(net));
        }
        let update = self.update.to_table();
        if !update.is_empty() {
            t.insert(KEY_UPDATE.into(), toml::Value::Table(update));
        }
        let onboarding = self.onboarding.to_table();
        if !onboarding.is_empty() {
            t.insert(KEY_ONBOARDING.into(), toml::Value::Table(onboarding));
        }
        let storage = self.storage.to_table();
        if !storage.is_empty() {
            t.insert(KEY_STORAGE.into(), toml::Value::Table(storage));
        }
        toml::to_string(&t).unwrap_or_default()
    }

    /// Ist die Sektion offen? Gespeicherter Wert schlaegt den Standard.
    pub fn section_open(&self, id: &str) -> bool {
        self.sections
            .get(id)
            .copied()
            .unwrap_or_else(|| OPEN_BY_DEFAULT.contains(&id))
    }

    pub fn set_section(&mut self, id: &str, open: bool) {
        self.sections.insert(id.to_string(), open);
    }

    pub fn set_last_folder(&mut self, dir: &Path) {
        self.last_folder = Some(dir.to_path_buf());
    }
}

fn warning(path: &Path, detail: &str) -> String {
    warning_with(strings::SETTINGS_DEFECT_PREFIX, path, detail)
}

fn warning_with(prefix: &str, path: &Path, detail: &str) -> String {
    format!(
        "{}{}{}{}{}",
        prefix,
        path.display(),
        strings::DETAILS_PREFIX,
        detail,
        strings::DETAILS_SUFFIX
    )
}

/// Zustand zwischen `SettingsWriter` und Thread `lumen-settings`.
#[derive(Default)]
struct Shared {
    /// Abgegebener, noch nicht begonnener Stand (neuester gewinnt).
    latest: Option<String>,
    /// Der Thread schreibt gerade.
    busy: bool,
    /// Fehler des letzten Hintergrund-Schreibens (meldet `tick`).
    err: Option<io::Error>,
    writes: u64,
    /// Vor dem ersten Schreiben die vorhandene Datei nach `.bak`.
    backup: bool,
    /// Writer weg: nach dem letzten Stand enden.
    stop: bool,
    /// Testhaken: Verzoegerung vor jedem Hintergrund-Schreiben.
    delay_ms: u64,
}

type SharedPair = Arc<(std::sync::Mutex<Shared>, std::sync::Condvar)>;

fn sperre(p: &SharedPair) -> std::sync::MutexGuard<'_, Shared> {
    p.0.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Pfad der Sicherung einer defekten Datei.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut n = path.as_os_str().to_owned();
    n.push(".bak");
    PathBuf::from(n)
}

/// Ein Schreibvorgang (Thread oder `flush_now`).
fn schreibe(path: &Path, text: &str, backup: bool) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if backup {
        match std::fs::rename(path, backup_path(path)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    lumen_sidecar::write_atomic(path, text.as_bytes(), |_| Ok(()))
}

/// Erledigt ein Schreiben: Zaehler, Fehler, `.bak` nur einmal.
fn fertig(z: &mut Shared, r: io::Result<()>, backup: bool) -> io::Result<()> {
    match r {
        Ok(()) => {
            z.writes += 1;
            if backup {
                z.backup = false;
            }
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// Schreibt `settings.toml` entprellt: `DEBOUNCE_MS` nach der letzten
/// Aenderung gibt `tick` (aus `logic()`) den Stand an den Kurzlaeufer
/// `lumen-settings` ab, der `create_dir_all` + `write_atomic` (fsync) nie
/// auf dem UI-Thread macht (Review r2 APPEDITOR-6, Ruling APPEDITOR-12;
/// neuester Stand gewinnt, Fehler meldet der naechste `tick`).
/// `flush_now` (Beenden, Grafikfehler) schreibt synchron, nachdem ein
/// laufendes Hintergrund-Schreiben fertig ist. Ohne Pfad bleibt alles im
/// Speicher.
pub struct SettingsWriter {
    path: Option<PathBuf>,
    clock: Arc<dyn Clock>,
    pending: Option<String>,
    due: Millis,
    shared: SharedPair,
    thread: bool,
}

impl Drop for SettingsWriter {
    fn drop(&mut self) {
        // Ein abgegebener Stand wird noch geschrieben, danach endet der
        // Thread; kein Warten auf dem UI-Thread.
        sperre(&self.shared).stop = true;
        self.shared.1.notify_all();
    }
}

impl SettingsWriter {
    pub fn new(path: Option<PathBuf>, clock: Arc<dyn Clock>) -> Self {
        SettingsWriter {
            path,
            clock,
            pending: None,
            due: 0,
            shared: Arc::default(),
            thread: false,
        }
    }

    /// Die geladene Datei war defekt (kein TOML, ungueltiges UTF-8): vor
    /// dem ersten Schreiben nach `settings.toml.bak` sichern (Review r2
    /// APPEDITOR-3).
    pub fn backup_before_first_write(&mut self) {
        sperre(&self.shared).backup = true;
    }

    /// Testhaken: jedes Hintergrund-Schreiben wartet `ms` vorher.
    #[doc(hidden)]
    pub fn __set_write_delay(&mut self, ms: u64) {
        sperre(&self.shared).delay_ms = ms;
    }

    /// Gibt es eine Datei, in die geschrieben wird? `false` ohne Konfigordner
    /// oder wenn `settings.toml` beim Start nicht lesbar war (dann bleibt
    /// alles im Speicher).
    pub fn has_path(&self) -> bool {
        self.path.is_some()
    }

    /// Wie `flush_now`, aber ohne Datei ein Fehler: fuer Aenderungen, die
    /// den Neustart ueberleben muessen (`[storage] dir` nach dem
    /// Verschieben, Final-Review storage-2). Ein Schreiben ohne Datei ist
    /// kein Erfolg.
    pub fn flush_required(&mut self) -> io::Result<()> {
        if self.path.is_none() {
            return Err(io::Error::other(strings::FOLDER_SETTINGS_UNWRITABLE));
        }
        self.flush_now()
    }

    /// Merkt den neuen Stand; geschrieben wird `DEBOUNCE_MS` nach der letzten
    /// Aenderung.
    pub fn changed(&mut self, s: &Settings) {
        if self.path.is_none() {
            return;
        }
        self.pending = Some(s.to_toml());
        self.due = self.clock.now().saturating_add(DEBOUNCE_MS);
    }

    /// Gibt den Stand ab, wenn die Entprellzeit um ist. `Ok(true)` =
    /// abgegeben (geschrieben wird auf `lumen-settings`). `Err` = das
    /// letzte Hintergrund-Schreiben scheiterte (der Stand ist verworfen,
    /// die naechste Aenderung oder `flush_now` versucht es neu).
    pub fn tick(&mut self) -> io::Result<bool> {
        if let Some(e) = sperre(&self.shared).err.take() {
            return Err(e);
        }
        if self.pending.is_none() || self.clock.now() < self.due {
            return Ok(false);
        }
        let (Some(path), Some(text)) = (self.path.clone(), self.pending.take()) else {
            return Ok(false);
        };
        if !self.thread {
            let shared = Arc::clone(&self.shared);
            let gestartet = std::thread::Builder::new()
                .name("lumen-settings".to_owned())
                .spawn(move || schreib_thread(&path, &shared))
                .is_ok();
            if !gestartet {
                // Ohne Thread: synchron wie frueher (besser als verlieren).
                self.pending = Some(text);
                return self.write().map(|()| true);
            }
            self.thread = true;
        }
        sperre(&self.shared).latest = Some(text);
        self.shared.1.notify_all();
        Ok(true)
    }

    /// Schreibt einen offenen Stand sofort (synchron). Wartet vorher auf
    /// ein laufendes Hintergrund-Schreiben, damit kein aelterer Stand den
    /// neuen ueberholt.
    pub fn flush_now(&mut self) -> io::Result<()> {
        let alt_fehler = {
            let mut z = sperre(&self.shared);
            // Eigener offener Stand ist neuer als ein abgegebener.
            let abgegeben = z.latest.take();
            if self.pending.is_none() {
                self.pending = abgegeben;
            }
            while z.busy {
                z = self
                    .shared
                    .1
                    .wait(z)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            z.err.take()
        };
        if self.pending.is_none() {
            return alt_fehler.map_or(Ok(()), Err);
        }
        self.write()
    }

    fn write(&mut self) -> io::Result<()> {
        let (Some(path), Some(text)) = (self.path.clone(), self.pending.take()) else {
            return Ok(());
        };
        let backup = sperre(&self.shared).backup;
        let r = schreibe(&path, &text, backup);
        fertig(&mut sperre(&self.shared), r, backup)
    }

    /// Wartet hoechstens `max`, bis kein abgegebener Stand mehr offen ist
    /// (Tests). `true` = fertig.
    pub fn wait_idle(&self, max: Duration) -> bool {
        let bis = std::time::Instant::now() + max;
        let mut z = sperre(&self.shared);
        while z.busy || z.latest.is_some() {
            let rest = bis.saturating_duration_since(std::time::Instant::now());
            if rest.is_zero() {
                return false;
            }
            z = self
                .shared
                .1
                .wait_timeout(z, rest)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        true
    }

    /// Restzeit bis zum entprellten Schreiben (`Duration::ZERO`, wenn
    /// faellig), `None` ohne offenen Stand. Die App bestellt damit einen
    /// Frame (egui zeichnet nur auf Anlass, sonst bliebe der Stand bis zur
    /// naechsten Eingabe liegen).
    pub fn due_in(&self) -> Option<Duration> {
        self.pending.as_ref()?;
        Some(Duration::from_millis(
            self.due.saturating_sub(self.clock.now()),
        ))
    }

    /// Ein Stand wartet aufs Schreiben (auch abgegeben, aber noch nicht
    /// fertig).
    pub fn pending(&self) -> bool {
        let z = sperre(&self.shared);
        self.pending.is_some() || z.latest.is_some() || z.busy
    }

    /// Anzahl erfolgreicher Schreibvorgaenge (Tests).
    pub fn writes(&self) -> u64 {
        sperre(&self.shared).writes
    }
}

/// Thread `lumen-settings`: schreibt den jeweils neuesten abgegebenen Stand.
fn schreib_thread(path: &Path, shared: &SharedPair) {
    let mut z = sperre(shared);
    loop {
        if let Some(text) = z.latest.take() {
            z.busy = true;
            let (delay, backup) = (z.delay_ms, z.backup);
            drop(z);
            if delay > 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
            let r = schreibe(path, &text, backup);
            z = sperre(shared);
            z.busy = false;
            if let Err(e) = fertig(&mut z, r, backup) {
                z.err = Some(e);
            }
            shared.1.notify_all();
            continue;
        }
        if z.stop {
            return;
        }
        z = shared
            .1
            .wait(z)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}

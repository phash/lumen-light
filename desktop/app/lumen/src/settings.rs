//! `settings.toml` (Spec „Einstellungen“): im Konfigordner
//! (`lumen_sidecar::app_dirs::config_dir()`), gelesen beim Start, geschrieben
//! entprellt (1 s) und beim Beenden, atomar ueber
//! `lumen_sidecar::write_atomic` (Ruling 12). Keine eframe-`persistence`.
//!
//! Inhalt N3: `single_key_shortcuts` (true), `sections.<panelId>`
//! (offen/zu), `last_folder`. Unbekannte Schluessel bleiben erhalten (privater
//! `toml::Table`). Eine defekte Datei (kein TOML, oder ein bekannter Schluessel
//! mit falschem Typ) ergibt Standardwerte plus Warnung fuer stderr; das
//! naechste Schreiben ersetzt sie.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::clock::{Clock, Millis};
use crate::strings;

/// Dateiname im Konfigordner.
pub const FILE_NAME: &str = "settings.toml";
/// Entprellzeit fuer das Schreiben.
pub const DEBOUNCE_MS: Millis = 1_000;

const KEY_SINGLE: &str = "single_key_shortcuts";
const KEY_SECTIONS: &str = "sections";
const KEY_LAST_FOLDER: &str = "last_folder";

/// Sektion, die ohne gespeicherten Wert offen ist (Spec „Seitenleiste“:
/// Licht offen, Farbe/HSL/Tonkurve zu).
const OPEN_BY_DEFAULT: &[&str] = &["builtin.light"];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub single_key_shortcuts: bool,
    pub sections: BTreeMap<String, bool>,
    pub last_folder: Option<PathBuf>,
    /// Unbekannte Schluessel, unveraendert zurueckgeschrieben.
    extra: toml::Table,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            single_key_shortcuts: true,
            sections: BTreeMap::new(),
            last_folder: None,
            extra: toml::Table::new(),
        }
    }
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
        let Some(path) = path else {
            return (Settings::default(), None);
        };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Settings::default(), None),
            Err(e) => return (Settings::default(), Some(warning(path, &e.to_string()))),
        };
        match Settings::from_toml(&text) {
            Ok(s) => (s, None),
            Err(e) => (Settings::default(), Some(warning(path, &e))),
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
    format!(
        "{}{}{}{}{}",
        strings::SETTINGS_DEFECT_PREFIX,
        path.display(),
        strings::DETAILS_PREFIX,
        detail,
        strings::DETAILS_SUFFIX
    )
}

/// Schreibt `settings.toml` entprellt: `DEBOUNCE_MS` nach der letzten
/// Aenderung (`tick` aus `logic()`), sofort mit `flush_now` (Beenden).
/// Ohne Pfad bleibt alles im Speicher.
pub struct SettingsWriter {
    path: Option<PathBuf>,
    clock: Arc<dyn Clock>,
    pending: Option<String>,
    due: Millis,
    writes: u64,
}

impl SettingsWriter {
    pub fn new(path: Option<PathBuf>, clock: Arc<dyn Clock>) -> Self {
        SettingsWriter {
            path,
            clock,
            pending: None,
            due: 0,
            writes: 0,
        }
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

    /// Schreibt, wenn die Entprellzeit um ist. `Ok(true)` = geschrieben.
    /// Bei einem Fehler wird der Stand verworfen (naechste Aenderung oder
    /// `flush_now` versucht es neu), damit kein Fehler je Sekunde entsteht.
    pub fn tick(&mut self) -> io::Result<bool> {
        if self.pending.is_none() || self.clock.now() < self.due {
            return Ok(false);
        }
        self.write().map(|()| true)
    }

    /// Schreibt einen offenen Stand sofort.
    pub fn flush_now(&mut self) -> io::Result<()> {
        if self.pending.is_none() {
            return Ok(());
        }
        self.write()
    }

    fn write(&mut self) -> io::Result<()> {
        let (Some(path), Some(text)) = (self.path.as_deref(), self.pending.take()) else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        lumen_sidecar::write_atomic(path, text.as_bytes(), |_| Ok(()))?;
        self.writes += 1;
        Ok(())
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

    /// Ein Stand wartet aufs Schreiben.
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Anzahl erfolgreicher Schreibvorgaenge (Tests).
    pub fn writes(&self) -> u64 {
        self.writes
    }
}

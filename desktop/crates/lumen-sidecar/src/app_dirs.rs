//! Daten- und Konfigordner ohne `dirs` (dessen `option-ext` ist MPL-2.0).
//!
//! | | `data_dir()` | `config_dir()` | `cache_dir()` (N6) |
//! |---|---|---|---|
//! | Linux | `$XDG_DATA_HOME/lumen`, sonst `~/.local/share/lumen` | `$XDG_CONFIG_HOME/lumen`, sonst `~/.config/lumen` | `$XDG_CACHE_HOME/lumen`, sonst `~/.cache/lumen` |
//! | Windows | `FOLDERID_LocalAppData` + `\Lumen` | dasselbe | `FOLDERID_LocalAppData` + `\Lumen\cache` |
//!
//! `LUMEN_DATA_DIR`, `LUMEN_CONFIG_DIR` bzw. `LUMEN_CACHE_DIR` (gesetzt und
//! nicht leer) ersetzen das Ergebnis vollstaendig, auch unter Windows (Tests).
//!
//! N11 (Spec „Lumen-Ordner“): die App loest Daten- und Cache-Wurzel genau
//! einmal ueber `storage_roots` auf. Je Wurzel gilt Env > `[storage] dir`
//! (Daten = `dir`, Cache = `dir/cache`) > Plattform. `data_dir()`/`cache_dir()`
//! bleiben fuer Diagnose und Selbsttest (dort entscheidet die Env-Variable).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Unterordner des Lumen-Ordners fuer den Vorschaubild-Cache.
pub const CACHE_SUBDIR: &str = "cache";

/// Woher eine Wurzel stammt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootSource {
    /// `LUMEN_DATA_DIR` bzw. `LUMEN_CACHE_DIR`.
    Env,
    /// `settings.toml` `[storage] dir`.
    Setting,
    /// Standard der Plattform.
    Platform,
}

/// Aufgeloeste Daten- und Cache-Wurzel samt Quelle je Wurzel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageRoots {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub data_source: RootSource,
    pub cache_source: RootSource,
}

impl StorageRoots {
    /// Stammt mindestens eine Wurzel aus der Umgebung?
    pub fn any_env(&self) -> bool {
        self.data_source == RootSource::Env || self.cache_source == RootSource::Env
    }
}

/// Reine Aufloesung: je Wurzel Env > Einstellung > Plattform. Die Einstellung
/// ergibt Daten = `setting`, Cache = `setting/cache`. `None`, wenn eine der
/// beiden Wurzeln keine Quelle hat.
pub fn resolve_roots(
    env_data: Option<PathBuf>,
    env_cache: Option<PathBuf>,
    setting: Option<&Path>,
    platform_data: Option<PathBuf>,
    platform_cache: Option<PathBuf>,
) -> Option<StorageRoots> {
    let (data_dir, data_source) = match (env_data, setting) {
        (Some(e), _) => (e, RootSource::Env),
        (None, Some(s)) => (s.to_path_buf(), RootSource::Setting),
        (None, None) => (platform_data?, RootSource::Platform),
    };
    let (cache_dir, cache_source) = match (env_cache, setting) {
        (Some(e), _) => (e, RootSource::Env),
        (None, Some(s)) => (s.join(CACHE_SUBDIR), RootSource::Setting),
        (None, None) => (platform_cache?, RootSource::Platform),
    };
    Some(StorageRoots {
        data_dir,
        cache_dir,
        data_source,
        cache_source,
    })
}

/// Wurzeln der App: liest `LUMEN_DATA_DIR`/`LUMEN_CACHE_DIR` (nur nicht
/// leer) und die Plattform-Ordner, dann `resolve_roots`.
pub fn storage_roots(setting: Option<&Path>) -> Option<StorageRoots> {
    resolve_roots(
        env_path("LUMEN_DATA_DIR"),
        env_path("LUMEN_CACHE_DIR"),
        setting,
        platform_data_dir(),
        platform_cache_dir(),
    )
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Ordner fuer App-Daten (Ausweichordner der Begleitdateien). `None`, wenn
/// es keinen gibt (kein `HOME`, Windows-Aufruf gescheitert).
pub fn data_dir() -> Option<PathBuf> {
    resolve("LUMEN_DATA_DIR", "XDG_DATA_HOME", ".local/share")
}

/// Ordner fuer `settings.toml`. `None` wie bei `data_dir()`.
pub fn config_dir() -> Option<PathBuf> {
    resolve("LUMEN_CONFIG_DIR", "XDG_CONFIG_HOME", ".config")
}

/// Ordner fuer den Vorschaubild-Cache (`thumbs.sqlite`, `thumbs/`; Spec N6
/// A4/A5). `None` wie bei `data_dir()`.
pub fn cache_dir() -> Option<PathBuf> {
    match std::env::var_os("LUMEN_CACHE_DIR").filter(|v| !v.is_empty()) {
        Some(v) => Some(PathBuf::from(v)),
        None => platform_cache_dir(),
    }
}

/// Cache-Ordner der Plattform ohne `LUMEN_CACHE_DIR`.
pub fn platform_cache_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        local_app_data().map(|p| p.join("Lumen").join("cache"))
    }
    #[cfg(not(windows))]
    {
        platform_dir("XDG_CACHE_HOME", ".cache")
    }
}

/// Datenordner der Plattform ohne `LUMEN_DATA_DIR` (Selbsttest: unter
/// Windows `LocalAppData`, auch wenn die Umlenkung gesetzt ist).
pub fn platform_data_dir() -> Option<PathBuf> {
    platform_dir("XDG_DATA_HOME", ".local/share")
}

/// XDG-Regel als reine Funktion: `var` zaehlt nur gesetzt, nicht leer und
/// absolut; sonst `home/default_rel`; ohne (nicht leeres) `home` `None`.
/// Ergebnis jeweils plus `lumen`.
pub fn xdg_dir(var: Option<&OsStr>, home: Option<&OsStr>, default_rel: &str) -> Option<PathBuf> {
    let base = match var.map(Path::new) {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        _ => {
            let home = home.filter(|h| !h.is_empty())?;
            Path::new(home).join(default_rel)
        }
    };
    Some(base.join("lumen"))
}

fn resolve(override_var: &str, xdg_var: &str, default_rel: &str) -> Option<PathBuf> {
    if let Some(v) = std::env::var_os(override_var).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    platform_dir(xdg_var, default_rel)
}

#[cfg(windows)]
fn platform_dir(_xdg_var: &str, _default_rel: &str) -> Option<PathBuf> {
    local_app_data().map(|p| p.join("Lumen"))
}

#[cfg(all(unix, not(windows)))]
fn platform_dir(xdg_var: &str, default_rel: &str) -> Option<PathBuf> {
    xdg_dir(
        std::env::var_os(xdg_var).as_deref(),
        std::env::var_os("HOME").as_deref(),
        default_rel,
    )
}

#[cfg(not(any(unix, windows)))]
fn platform_dir(_xdg_var: &str, _default_rel: &str) -> Option<PathBuf> {
    None
}

/// `%LOCALAPPDATA%` ueber `SHGetKnownFolderPath` (lokal, nicht Roaming).
#[cfg(windows)]
fn local_app_data() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{
        FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };

    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: gueltige GUID, kein Token (aktueller Nutzer), `raw` ist ein
    // Ausgabezeiger; der Puffer gehoert danach uns und wird unten freigegeben
    // (auch im Fehlerfall laut Doku, CoTaskMemFree(NULL) ist erlaubt).
    let hr = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_LocalAppData,
            KF_FLAG_DEFAULT as u32,
            std::ptr::null_mut(),
            &mut raw,
        )
    };
    let path = if hr >= 0 && !raw.is_null() {
        // SAFETY: bei Erfolg ist `raw` ein nullterminierter UTF-16-String.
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
}

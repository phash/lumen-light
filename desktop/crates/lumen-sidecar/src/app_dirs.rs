//! Daten- und Konfigordner ohne `dirs` (dessen `option-ext` ist MPL-2.0).
//!
//! | | `data_dir()` | `config_dir()` | `cache_dir()` (N6) |
//! |---|---|---|---|
//! | Linux | `$XDG_DATA_HOME/lumen`, sonst `~/.local/share/lumen` | `$XDG_CONFIG_HOME/lumen`, sonst `~/.config/lumen` | `$XDG_CACHE_HOME/lumen`, sonst `~/.cache/lumen` |
//! | Windows | `FOLDERID_LocalAppData` + `\Lumen` | dasselbe | `FOLDERID_LocalAppData` + `\Lumen\cache` |
//!
//! `LUMEN_DATA_DIR`, `LUMEN_CONFIG_DIR` bzw. `LUMEN_CACHE_DIR` (gesetzt und
//! nicht leer) ersetzen das Ergebnis vollstaendig, auch unter Windows (Tests).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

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

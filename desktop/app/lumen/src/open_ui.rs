//! Oeffnen per Dateidialog und Drag & Drop (Spec „Öffnen“).
//!
//! Der Dialog laeuft nie auf dem UI-Thread: die App startet fuer jede
//! Anfrage einen kurzlebigen Thread (`lumen-dialog`), der
//! `FileDialogPort::pick` aufruft; ebenso loest ein Ablegen den Ordner auf
//! einem kurzlebigen Thread auf (`first_openable` liest den Ordner).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::app::{DialogMissing, FileDialogPort};
use crate::folder::{SUPPORTED_EXT, list_folder};
use crate::settings::Settings;
use crate::strings;

/// Ablege-Hinweis zeigen: Drag & Drop geht mit winit 0.30.13 nur nicht unter
/// nativem Wayland (Spec „Drag & Drop unter Wayland“, Entscheidung (a)).
/// `false` nur, wenn `WAYLAND_DISPLAY` gesetzt ist und das Fenster wirklich
/// ein Wayland-Fenster ist (unter XWayland geht Drag & Drop ueber X11).
pub fn drop_hint_visible(wayland_display: Option<&OsStr>, winit_wayland: bool) -> bool {
    !(wayland_display.is_some_and(|d| !d.is_empty()) && winit_wayland)
}

/// Erstes oeffenbares Ziel einer Ablage: der erste Eintrag; ist er ein
/// Ordner, dessen erstes Bild in Sortierreihenfolge (`None`, wenn der Ordner
/// keins hat oder nicht lesbar ist). Liest das Dateisystem, laeuft daher nie
/// auf dem UI-Thread.
pub fn first_openable(paths: &[PathBuf]) -> Option<PathBuf> {
    let erstes = paths.first()?;
    if erstes.is_dir() {
        return list_folder(erstes).ok()?.entries.into_iter().next();
    }
    Some(erstes.clone())
}

/// Startordner des Dateidialogs: zuletzt genutzter Ordner, sonst der Ordner
/// des offenen Bildes.
pub fn dialog_start_dir(settings: &Settings, current: Option<&Path>) -> Option<PathBuf> {
    settings.last_folder.clone().or_else(|| {
        current
            .and_then(Path::parent)
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
    })
}

/// Gibt es einen Weg fuer den Dialog? Unter Linux braucht rfd (ohne `gtk3`)
/// das XDG-Desktop-Portal ueber den Session-Bus oder zenity; ohne beides
/// liefert `pick_file` still `None` wie beim Abbrechen. Anderswo immer.
pub fn dialog_backend_present(session_bus: bool, zenity: bool) -> bool {
    !cfg!(target_os = "linux") || session_bus || zenity
}

/// Session-Bus erreichbar (Adresse gesetzt oder Standard-Socket da).
#[cfg(target_os = "linux")]
fn session_bus() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|a| !a.is_empty())
        || std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|d| !d.is_empty() && Path::new(&d).join("bus").exists())
}

#[cfg(not(target_os = "linux"))]
fn session_bus() -> bool {
    true
}

/// `zenity` liegt im `PATH`.
fn zenity_on_path() -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("zenity").is_file()))
}

/// Endungen fuer den Filter „Bilder“, klein und gross: das Portal vergleicht
/// Globs mit Gross/Klein (Spec: Gross/Klein egal).
pub fn filter_extensions() -> Vec<String> {
    SUPPORTED_EXT
        .iter()
        .flat_map(|e| [e.to_string(), e.to_ascii_uppercase()])
        .collect()
}

/// Rohe Fenster-Griffe des Hauptfensters fuer den Dialog-Thread.
struct Parent {
    window: wgpu::rwh::RawWindowHandle,
    display: wgpu::rwh::RawDisplayHandle,
}

// SAFETY: Die Griffe zeigen auf das Hauptfenster, das bis zum Ende des
// Prozesses lebt; rfd liest sie nur beim Start des Dialogs (Portal:
// Fensterkennung, Windows: Besitzerfenster des modalen Dialogs).
unsafe impl Send for Parent {}
// SAFETY: siehe `Send`; die Griffe werden nur gelesen.
unsafe impl Sync for Parent {}

impl wgpu::rwh::HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<wgpu::rwh::WindowHandle<'_>, wgpu::rwh::HandleError> {
        // SAFETY: das Fenster lebt laenger als jeder Dialog (siehe oben).
        Ok(unsafe { wgpu::rwh::WindowHandle::borrow_raw(self.window) })
    }
}

impl wgpu::rwh::HasDisplayHandle for Parent {
    fn display_handle(&self) -> Result<wgpu::rwh::DisplayHandle<'_>, wgpu::rwh::HandleError> {
        // SAFETY: wie beim Fenster.
        Ok(unsafe { wgpu::rwh::DisplayHandle::borrow_raw(self.display) })
    }
}

/// Echter Dateidialog ueber rfd (Portal bzw. zenity unter Linux, IFileDialog
/// unter Windows), mit dem Hauptfenster als Elternfenster.
pub struct RfdDialog {
    parent: Option<Parent>,
}

impl RfdDialog {
    /// Dialog mit Elternfenster; ohne Griffe (Fehler des Backends) ohne.
    pub fn new(w: &(impl wgpu::rwh::HasWindowHandle + wgpu::rwh::HasDisplayHandle)) -> Self {
        let parent = match (w.window_handle(), w.display_handle()) {
            (Ok(win), Ok(disp)) => Some(Parent {
                window: win.as_raw(),
                display: disp.as_raw(),
            }),
            _ => None,
        };
        RfdDialog { parent }
    }
}

impl FileDialogPort for RfdDialog {
    fn pick(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        if !dialog_backend_present(session_bus(), zenity_on_path()) {
            return Err(DialogMissing);
        }
        let mut d = rfd::FileDialog::new()
            .set_title(strings::DIALOG_TITLE)
            .add_filter(strings::DIALOG_FILTER_IMAGES, &filter_extensions())
            .add_filter(strings::DIALOG_FILTER_ALL, &["*"]);
        if let Some(s) = start {
            d = d.set_directory(s);
        }
        if let Some(p) = &self.parent {
            d = d.set_parent(p);
        }
        Ok(d.pick_file())
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::PathBuf;

    use super::*;
    use crate::settings::Settings;

    #[test]
    fn wayland_erkennung() {
        assert!(!drop_hint_visible(Some(OsStr::new("wayland-0")), true));
        assert!(drop_hint_visible(None, false));
        // XWayland: Drag & Drop geht ueber X11.
        assert!(drop_hint_visible(Some(OsStr::new("wayland-0")), false));
        assert!(drop_hint_visible(None, true));
    }

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Self {
            let p =
                std::env::temp_dir().join(format!("lumen-openui-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn erstes_oeffenbares() {
        let a = PathBuf::from("/fotos/a.jpg");
        let b = PathBuf::from("/fotos/b.jpg");
        assert_eq!(first_openable(&[a.clone(), b]), Some(a));
        assert_eq!(first_openable(&[]), None);
        let d = Tmp::new("erstes");
        for n in ["b10.NEF", "b2.NEF", "x.txt"] {
            std::fs::write(d.0.join(n), b"x").unwrap();
        }
        assert_eq!(
            first_openable(std::slice::from_ref(&d.0)),
            Some(d.0.join("b2.NEF"))
        );
        let leer = Tmp::new("leer");
        assert_eq!(first_openable(std::slice::from_ref(&leer.0)), None);
    }

    #[test]
    fn dialog_weg_erkannt() {
        assert!(dialog_backend_present(true, false));
        assert!(dialog_backend_present(false, true));
        assert_eq!(
            dialog_backend_present(false, false),
            !cfg!(target_os = "linux")
        );
    }

    #[test]
    fn filter_gross_und_klein() {
        let f = filter_extensions();
        assert!(f.contains(&"nef".to_string()) && f.contains(&"NEF".to_string()));
        assert_eq!(f.len(), 2 * SUPPORTED_EXT.len());
    }

    #[test]
    fn startordner() {
        let mut s = Settings::default();
        let bild = PathBuf::from("/fotos/urlaub/a.jpg");
        assert_eq!(dialog_start_dir(&s, None), None);
        assert_eq!(
            dialog_start_dir(&s, Some(&bild)),
            Some(PathBuf::from("/fotos/urlaub"))
        );
        s.set_last_folder(&PathBuf::from("/fotos/zuletzt"));
        assert_eq!(
            dialog_start_dir(&s, Some(&bild)),
            Some(PathBuf::from("/fotos/zuletzt"))
        );
        assert_eq!(
            dialog_start_dir(&s, None),
            Some(PathBuf::from("/fotos/zuletzt"))
        );
    }
}

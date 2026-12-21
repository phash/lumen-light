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
/// ein nutzbares XDG-Desktop-Portal (`portal_usable`) oder zenity; ohne
/// beides liefert `pick_file` still `None` wie beim Abbrechen (rfd 0.17.2
/// `xdg_desktop_portal.rs`: Portal-Fehler -> zenity -> nur Log). Anderswo
/// immer.
pub fn dialog_backend_present(portal: bool, zenity: bool) -> bool {
    !cfg!(target_os = "linux") || portal || zenity
}

/// Was `portal_usable` ueber die Umgebung wissen muss.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PortalEnv {
    /// Session-Bus erreichbar (Adresse gesetzt oder Standard-Socket da).
    pub session_bus: bool,
    /// Flatpak/Snap: das Portal laeuft ausserhalb der Sandbox, seine
    /// Dateien sind von innen nicht zu sehen.
    pub sandboxed: bool,
    /// Ordner, unter denen `dbus-1/services` gesucht wird.
    pub data_dirs: Vec<PathBuf>,
    /// Ordner mit den `*.portal`-Beschreibungen der Portal-Backends.
    pub portal_dirs: Vec<PathBuf>,
}

/// Name des Portal-Dienstes; seine Aktivierungsdatei heisst so plus
/// `.service`.
const PORTAL_SERVICE: &str = "org.freedesktop.portal.Desktop.service";
/// Schnittstelle, die ein Backend fuer den Dateidialog anbieten muss.
const FILE_CHOOSER_IMPL: &str = "org.freedesktop.impl.portal.FileChooser";

impl PortalEnv {
    /// Liest die echte Umgebung (Suchordner wie `<standard_session_servicedirs/>`
    /// des Session-Busses bzw. wie xdg-desktop-portal seine Backends sucht).
    pub fn from_env() -> Self {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
        let mut data_dirs = Vec::new();
        if let Some(run) = var("XDG_RUNTIME_DIR") {
            data_dirs.push(PathBuf::from(run));
        }
        match var("XDG_DATA_HOME") {
            Some(h) => data_dirs.push(PathBuf::from(h)),
            None => {
                if let Some(home) = var("HOME") {
                    data_dirs.push(PathBuf::from(home).join(".local/share"));
                }
            }
        }
        match var("XDG_DATA_DIRS") {
            Some(d) => data_dirs.extend(std::env::split_paths(&d)),
            None => data_dirs.extend([
                PathBuf::from("/usr/local/share"),
                PathBuf::from("/usr/share"),
            ]),
        }
        // Der Bus sucht immer auch in seinem eigenen DATADIR.
        let usr_share = PathBuf::from("/usr/share");
        if !data_dirs.contains(&usr_share) {
            data_dirs.push(usr_share);
        }
        let mut portal_dirs: Vec<PathBuf> = var("XDG_DESKTOP_PORTAL_DIR")
            .map(PathBuf::from)
            .into_iter()
            .collect();
        portal_dirs.extend(
            data_dirs
                .iter()
                .map(|d| d.join("xdg-desktop-portal/portals")),
        );
        PortalEnv {
            session_bus: session_bus(),
            sandboxed: Path::new("/.flatpak-info").exists() || var("SNAP").is_some(),
            data_dirs,
            portal_dirs,
        }
    }
}

/// Ist das Portal wirklich da? Ein erreichbarer Session-Bus allein reicht
/// nicht (minimale Sway/i3-Systeme ohne xdg-desktop-portal): der Dienst
/// muss aktivierbar sein und ein Backend muss den Dateidialog anbieten
/// (`xdg-desktop-portal-wlr` allein kann es nicht). In einer Sandbox zaehlt
/// nur der Bus.
pub fn portal_usable(env: &PortalEnv) -> bool {
    if !env.session_bus {
        return false;
    }
    if env.sandboxed {
        return true;
    }
    let dienst = env
        .data_dirs
        .iter()
        .any(|d| d.join("dbus-1/services").join(PORTAL_SERVICE).is_file());
    dienst && env.portal_dirs.iter().any(|d| offers_file_chooser(d))
}

/// Ein `*.portal` in `dir` nennt die Dateidialog-Schnittstelle unter
/// `Interfaces=`.
fn offers_file_chooser(dir: &Path) -> bool {
    let Ok(eintraege) = std::fs::read_dir(dir) else {
        return false;
    };
    eintraege.flatten().any(|e| {
        let p = e.path();
        p.extension() == Some(OsStr::new("portal"))
            && std::fs::read_to_string(&p).is_ok_and(|text| {
                text.lines().any(|l| {
                    l.trim()
                        .strip_prefix("Interfaces")
                        .and_then(|r| r.trim_start().strip_prefix('='))
                        .is_some_and(|v| v.split(';').any(|i| i.trim() == FILE_CHOOSER_IMPL))
                })
            })
    })
}

/// Session-Bus erreichbar (Adresse gesetzt oder Standard-Socket da).
fn session_bus() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|a| !a.is_empty())
        || std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|d| !d.is_empty() && Path::new(&d).join("bus").exists())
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

impl RfdDialog {
    /// Dialog mit Titel, Startordner und Elternfenster; `DialogMissing`
    /// ohne Portal und zenity (Linux).
    fn dialog(
        &self,
        title: &str,
        start: Option<PathBuf>,
    ) -> Result<rfd::FileDialog, DialogMissing> {
        let portal = cfg!(target_os = "linux") && portal_usable(&PortalEnv::from_env());
        if !dialog_backend_present(portal, zenity_on_path()) {
            return Err(DialogMissing);
        }
        let mut d = rfd::FileDialog::new().set_title(title);
        if let Some(s) = start {
            d = d.set_directory(s);
        }
        if let Some(p) = &self.parent {
            d = d.set_parent(p);
        }
        Ok(d)
    }
}

/// Endungen des Filters „YAML-Profil“.
const PROFILE_EXTENSIONS: [&str; 2] = ["yaml", "yml"];

impl FileDialogPort for RfdDialog {
    fn pick_profile(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        let d = self
            .dialog(strings::DIALOG_PROFILE_IMPORT_TITLE, start)?
            .add_filter(strings::DIALOG_FILTER_PROFILE, &PROFILE_EXTENSIONS)
            .add_filter(strings::DIALOG_FILTER_ALL, &["*"]);
        Ok(d.pick_file())
    }

    fn save_profile(
        &self,
        start: Option<PathBuf>,
        default_name: &str,
    ) -> Result<Option<PathBuf>, DialogMissing> {
        let d = self
            .dialog(strings::DIALOG_PROFILE_EXPORT_TITLE, start)?
            .add_filter(strings::DIALOG_FILTER_PROFILE, &PROFILE_EXTENSIONS)
            .set_file_name(default_name);
        Ok(d.save_file())
    }

    fn pick(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        let portal = cfg!(target_os = "linux") && portal_usable(&PortalEnv::from_env());
        if !dialog_backend_present(portal, zenity_on_path()) {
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

    fn pick_folder(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        self.folder(start, strings::DIALOG_FOLDER_TITLE)
    }

    fn pick_lumen_folder(&self, start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        self.folder(start, strings::DIALOG_LUMEN_FOLDER_TITLE)
    }
}

impl RfdDialog {
    /// Ordnerwahl mit Titel (`pick_folder`, `pick_lumen_folder`).
    fn folder(
        &self,
        start: Option<PathBuf>,
        title: &str,
    ) -> Result<Option<PathBuf>, DialogMissing> {
        let portal = cfg!(target_os = "linux") && portal_usable(&PortalEnv::from_env());
        if !dialog_backend_present(portal, zenity_on_path()) {
            return Err(DialogMissing);
        }
        let mut d = rfd::FileDialog::new().set_title(title);
        if let Some(s) = start {
            d = d.set_directory(s);
        }
        if let Some(p) = &self.parent {
            d = d.set_parent(p);
        }
        Ok(d.pick_folder())
    }
}

/// „Im Dateimanager zeigen“: `xdg-open` (Linux) bzw. `explorer` (Windows)
/// auf einem kurzlebigen Thread, der auf das Ende wartet (keine Zombies).
pub struct SystemReveal;

impl crate::app::FolderRevealPort for SystemReveal {
    fn reveal(&self, path: &Path) {
        let path = path.to_path_buf();
        let _ = std::thread::Builder::new()
            .name("lumen-reveal".into())
            .spawn(move || {
                let prog = if cfg!(windows) {
                    "explorer"
                } else {
                    "xdg-open"
                };
                if let Err(e) = std::process::Command::new(prog).arg(&path).status() {
                    eprintln!("{prog}: {e}");
                }
            });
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

    /// Datenordner mit Portal-Dienst und/oder Portal-Backends.
    fn daten(name: &str, dienst: bool, backends: &[(&str, &str)]) -> Tmp {
        let d = Tmp::new(name);
        if dienst {
            let s = d.0.join("dbus-1/services");
            std::fs::create_dir_all(&s).unwrap();
            std::fs::write(
                s.join("org.freedesktop.portal.Desktop.service"),
                "[D-BUS Service]\nName=org.freedesktop.portal.Desktop\n",
            )
            .unwrap();
        }
        let p = d.0.join("xdg-desktop-portal/portals");
        std::fs::create_dir_all(&p).unwrap();
        for (datei, interfaces) in backends {
            std::fs::write(
                p.join(datei),
                format!("[portal]\nDBusName=org.freedesktop.impl.portal.desktop.x\nInterfaces={interfaces}\n"),
            )
            .unwrap();
        }
        d
    }

    fn umgebung(bus: bool, sandbox: bool, d: &Tmp) -> PortalEnv {
        PortalEnv {
            session_bus: bus,
            sandboxed: sandbox,
            data_dirs: vec![d.0.clone()],
            portal_dirs: vec![d.0.join("xdg-desktop-portal/portals")],
        }
    }

    const MIT_DATEIWAHL: &str =
        "org.freedesktop.impl.portal.FileChooser;org.freedesktop.impl.portal.Screenshot;";

    #[test]
    fn portal_wirklich_da() {
        let gtk = daten("portal-gtk", true, &[("gtk.portal", MIT_DATEIWAHL)]);
        assert!(portal_usable(&umgebung(true, false, &gtk)));
        // Kein Session-Bus: nichts geht.
        assert!(!portal_usable(&umgebung(false, false, &gtk)));

        // Bus ja, Portal-Dienst fehlt (minimales Sway/i3), kein zenity:
        // Dialog fehlt -> Banner statt stillem Nichts.
        let ohne = daten("portal-ohne", false, &[]);
        let env = umgebung(true, false, &ohne);
        assert!(!portal_usable(&env));
        assert_eq!(
            dialog_backend_present(portal_usable(&env), false),
            !cfg!(target_os = "linux")
        );
        assert!(dialog_backend_present(portal_usable(&env), true));

        // Dienst da, aber nur ein Backend ohne Dateiwahl (z. B. nur -wlr).
        let wlr = daten(
            "portal-wlr",
            true,
            &[(
                "wlr.portal",
                "org.freedesktop.impl.portal.Screenshot;org.freedesktop.impl.portal.ScreenCast;",
            )],
        );
        assert!(!portal_usable(&umgebung(true, false, &wlr)));
        // Backend ohne Dienst-Datei.
        let nur_backend = daten(
            "portal-nur-backend",
            false,
            &[("gtk.portal", MIT_DATEIWAHL)],
        );
        assert!(!portal_usable(&umgebung(true, false, &nur_backend)));

        // Flatpak/Snap: das Portal liegt ausserhalb der Sandbox.
        assert!(portal_usable(&umgebung(true, true, &ohne)));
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

//! Beenden und Grafikfehler (Spec „Begleitdatei“ Beenden, „Fehlerbehandlung“
//! Device lost, Plan Task 20, Ruling 7).
//!
//! Beenden (`QuitFlow`): Fenster-Schliessen (`close_requested` in `logic()`,
//! aufgehalten mit `ViewportCommand::CancelClose`) und Menue „Beenden“
//! laufen denselben Weg: Verlauf abschliessen, alle offenen Auftraege an
//! `lumen-io`, Einstellungen sofort schreiben, hoechstens `QUIT_WAIT_MS` auf
//! die Ergebnisse warten, dann `ViewportCommand::Close`. Scheitert ein
//! Auftrag (oder laeuft die Zeit ab), fragt ein Dialog „Trotzdem beenden“ /
//! „Abbrechen“. `App::on_exit` schreibt als letztes Netz synchron
//! (`write_pending_sync`).
//!
//! Grafikfehler: `restart_decision` entscheidet ueber `LUMEN_RESTARTS` und
//! `LUMEN_RESTART_AT`, ob neu gestartet wird (hoechstens einmal je 60 s).

use std::ffi::OsString;
use std::io;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use lumen_sidecar::{SidecarStore, WriteError};

use crate::app::RestartSpawner;
use crate::autosave::{QuitProgress, WriteOrder};
use crate::clock::Millis;
use crate::io_worker::write_sidecar;
use crate::settings::SettingsWriter;
use crate::strings;

/// Umgebungsvariable mit der Zahl der Neustarts nach Grafikfehlern.
pub const ENV_RESTARTS: &str = "LUMEN_RESTARTS";
/// Umgebungsvariable mit dem Zeitpunkt des letzten Neustarts (Unix-ms).
pub const ENV_RESTART_AT: &str = "LUMEN_RESTART_AT";
/// Katalog-Bild, das nach dem Neustart wieder im Editor geoeffnet wird.
pub const ENV_RESTART_IMAGE_ID: &str = "LUMEN_RESTART_IMAGE_ID";
/// Ansicht nach dem Neustart (`library`).
pub const ENV_RESTART_VIEW: &str = "LUMEN_RESTART_VIEW";
/// Ein weiterer Grafikfehler innerhalb dieser Zeit nach einem Neustart
/// zeigt die Fehlerseite statt eines Neustarts.
pub const RESTART_WINDOW_MS: u64 = 60_000;
/// Hoechstens so lange wird beim Beenden bzw. nach einem Grafikfehler auf
/// die Schreibergebnisse gewartet.
pub const QUIT_WAIT_MS: Millis = 3_000;

/// Was nach einem Grafikfehler geschieht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartDecision {
    /// Neu starten; `n` = Wert fuer `LUMEN_RESTARTS` des neuen Prozesses.
    Restart { n: u32 },
    /// Kein weiterer Neustart: Fehlerseite mit der Ursache.
    ErrorPage,
}

/// Zahl der bisherigen Neustarts; `None` bei fehlendem, unlesbarem oder
/// 0-Wert.
pub fn parse_restarts(v: Option<&str>) -> Option<u32> {
    v.and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|n| *n > 0)
}

/// Zeitpunkt des letzten Neustarts (Unix-ms).
pub fn parse_restart_at(v: Option<&str>) -> Option<u64> {
    v.and_then(|s| s.trim().parse::<u64>().ok())
}

/// Entscheidung aus den Umgebungswerten (Ruling 7).
pub fn restart_decision(
    env_restarts: Option<&str>,
    env_at: Option<&str>,
    now_ms: u64,
) -> RestartDecision {
    decide(
        parse_restarts(env_restarts),
        parse_restart_at(env_at),
        now_ms,
    )
}

/// Wie `restart_decision`, mit gelesenen Werten. Ein Neustart ohne
/// Zeitpunkt zaehlt als lange her; ein Zeitpunkt in der Zukunft als eben.
pub fn decide(restarted: Option<u32>, at: Option<u64>, now_ms: u64) -> RestartDecision {
    match (restarted, at) {
        (None, _) => RestartDecision::Restart { n: 1 },
        (Some(_), Some(t)) if now_ms.saturating_sub(t) < RESTART_WINDOW_MS => {
            RestartDecision::ErrorPage
        }
        (Some(n), _) => RestartDecision::Restart {
            n: n.saturating_add(1),
        },
    }
}

/// Unix-Zeit in Millisekunden (0 vor 1970).
pub fn unix_ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Was nach dem Neustart wieder offen sein soll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestartView {
    /// Offenes Katalog-Bild (Editor).
    pub image_id: Option<i64>,
    /// Bibliothek war die Ansicht.
    pub library: bool,
}

/// Umgebung des neuen Prozesses.
pub fn restart_env(n: u32, now_ms: u64) -> Vec<(String, String)> {
    restart_env_with(n, now_ms, RestartView::default())
}

/// Umgebung des neuen Prozesses samt Katalog-Kontext (Bild bzw. Ansicht).
pub fn restart_env_with(n: u32, now_ms: u64, v: RestartView) -> Vec<(String, String)> {
    let mut env = vec![
        (ENV_RESTARTS.to_owned(), n.to_string()),
        (ENV_RESTART_AT.to_owned(), now_ms.to_string()),
    ];
    if let Some(id) = v.image_id {
        env.push((ENV_RESTART_IMAGE_ID.to_owned(), id.to_string()));
    }
    if v.library {
        env.push((ENV_RESTART_VIEW.to_owned(), "library".to_owned()));
    }
    env
}

/// Umgebung des neuen Prozesses nach „Lumen-Ordner verschieben …“ (N11):
/// nur die Bibliothek als Ansicht, kein Neustart-Zaehler (kein Grafikfehler).
pub fn move_restart_env() -> Vec<(String, String)> {
    vec![(ENV_RESTART_VIEW.to_owned(), "library".to_owned())]
}

/// Werte aus der Umgebung beim Start (`main.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartEnv {
    pub restarted: Option<u32>,
    pub restart_at: Option<u64>,
    /// Nach einem Neustart wieder zu oeffnen (`LUMEN_RESTART_IMAGE_ID`,
    /// `LUMEN_RESTART_VIEW`); nur mit `restarted`.
    pub restart_view: RestartView,
    pub diag: Option<crate::diag::DiagMode>,
}

impl StartEnv {
    pub fn from_env() -> StartEnv {
        let var = |k: &str| std::env::var(k).ok();
        StartEnv {
            restarted: parse_restarts(var(ENV_RESTARTS).as_deref()),
            restart_at: parse_restart_at(var(ENV_RESTART_AT).as_deref()),
            restart_view: RestartView {
                image_id: var(ENV_RESTART_IMAGE_ID).and_then(|s| s.trim().parse().ok()),
                library: var(ENV_RESTART_VIEW).as_deref() == Some("library"),
            },
            diag: crate::diag::DiagMode::from_env(),
        }
    }
}

/// Startet `restart_exe()` (`$APPIMAGE` bzw. `current_exe()`) mit den
/// Argumenten und der Umgebung neu; der neue Prozess laeuft unabhaengig
/// weiter.
pub struct ProcessSpawner;

/// Befehl fuer den Neustart. Der Kontext eines frueheren Neustarts
/// (`LUMEN_RESTART_IMAGE_ID`/`LUMEN_RESTART_VIEW`, seit N11 auch
/// `LUMEN_RESTARTS`/`LUMEN_RESTART_AT`) wird nie vererbt: nur was `env`
/// traegt, gilt (Review r2 APPEDITOR-2; der Neustart nach dem Verschieben
/// zaehlt nicht als Grafikfehler-Neustart).
pub fn restart_command(
    exe: &std::path::Path,
    args: &[OsString],
    env: &[(String, String)],
) -> Command {
    let mut c = Command::new(exe);
    c.args(args)
        .env_remove(ENV_RESTARTS)
        .env_remove(ENV_RESTART_AT)
        .env_remove(ENV_RESTART_IMAGE_ID)
        .env_remove(ENV_RESTART_VIEW)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    c
}

/// Vom AppImage-Laufzeitprogramm gesetzt: Pfad der `.AppImage`-Datei.
pub const ENV_APPIMAGE: &str = "APPIMAGE";

/// Programm fuer den Neustart: im AppImage die `.AppImage`-Datei selbst
/// (`$APPIMAGE`), denn `current_exe()` liegt im FUSE-Mount `/tmp/.mount_*`,
/// den die Laufzeit mit dem alten Prozess aushaengt (Final-Review
/// storage-5); sonst `current_exe()`.
pub fn restart_exe(
    appimage: Option<OsString>,
    current: io::Result<std::path::PathBuf>,
) -> io::Result<std::path::PathBuf> {
    match appimage {
        Some(a) if !a.is_empty() => Ok(std::path::PathBuf::from(a)),
        _ => current,
    }
}

impl RestartSpawner for ProcessSpawner {
    fn spawn(&self, args: &[OsString], env: &[(String, String)]) -> io::Result<()> {
        let exe = restart_exe(std::env::var_os(ENV_APPIMAGE), std::env::current_exe())?;
        restart_command(&exe, args, env).spawn().map(drop)
    }
}

/// Anzeige nach einem Grafikfehler (statt des Editors).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LostPage {
    /// Neuer Prozess gestartet, dieses Fenster schliesst.
    Restarting,
    /// Zweiter Fehler kurz nach einem Neustart: Ursache.
    GaveUp(String),
    /// Neustart nicht moeglich: Ursache.
    NoRestart(String),
}

impl LostPage {
    pub fn text(&self) -> String {
        match self {
            LostPage::Restarting => strings::DEVICE_LOST_RESTARTING.to_owned(),
            LostPage::GaveUp(c) => format!("{}{c}", strings::DEVICE_LOST_GIVE_UP_PREFIX),
            LostPage::NoRestart(c) => format!("{}{c}", strings::DEVICE_LOST_NO_RESTART_PREFIX),
        }
    }
}

/// Phase des Beendens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum QuitPhase {
    #[default]
    Idle,
    /// Auftraege laufen; bis `deadline` wird gewartet.
    Waiting { deadline: Millis },
    /// Dialog „Bearbeitung von `file_name` konnte nicht gespeichert werden.“
    Failed { file_name: String },
    /// Schliessen ist freigegeben (`Close` gesendet oder kommt gleich).
    Closing,
}

/// Ablauf des Beendens (rein, die App fuehrt die Schritte aus).
#[derive(Debug, Default)]
pub struct QuitFlow {
    phase: QuitPhase,
}

impl QuitFlow {
    pub fn phase(&self) -> &QuitPhase {
        &self.phase
    }

    /// Startet das Beenden; `true`, wenn die App jetzt Auftraege und
    /// Einstellungen schreiben muss (nur aus `Idle`).
    pub fn start(&mut self, now: Millis) -> bool {
        if self.phase != QuitPhase::Idle {
            return false;
        }
        self.phase = QuitPhase::Waiting {
            deadline: now.saturating_add(QUIT_WAIT_MS),
        };
        true
    }

    /// Das Fenster soll schliessen: `true` = mit `CancelClose` aufhalten
    /// (alles ausser `Closing`).
    pub fn hold_close(&self) -> bool {
        self.phase != QuitPhase::Closing
    }

    /// Stand der Auftraege pruefen; `true` = jetzt `Close` senden.
    pub fn poll(&mut self, progress: &QuitProgress, now: Millis) -> bool {
        let QuitPhase::Waiting { deadline } = self.phase else {
            return false;
        };
        match progress {
            QuitProgress::Done => {
                self.phase = QuitPhase::Closing;
                true
            }
            QuitProgress::Failed { file_name } => {
                self.phase = QuitPhase::Failed {
                    file_name: file_name.clone(),
                };
                false
            }
            QuitProgress::Waiting { file_name } if now >= deadline => {
                self.phase = QuitPhase::Failed {
                    file_name: file_name.clone(),
                };
                false
            }
            QuitProgress::Waiting { .. } => false,
        }
    }

    /// „Trotzdem beenden“ (bzw. Schliessen ohne Fragen nach einem Neustart).
    pub fn close_now(&mut self) {
        self.phase = QuitPhase::Closing;
    }

    /// „Abbrechen“: zurueck in den Editor.
    pub fn cancel(&mut self) {
        if matches!(self.phase, QuitPhase::Failed { .. }) {
            self.phase = QuitPhase::Idle;
        }
    }

    /// Dateiname des offenen Dialogs.
    pub fn dialog(&self) -> Option<&str> {
        match &self.phase {
            QuitPhase::Failed { file_name } => Some(file_name),
            _ => None,
        }
    }

    /// Frist, zu der `poll` spaetestens wieder laufen muss.
    pub fn deadline(&self) -> Option<Millis> {
        match self.phase {
            QuitPhase::Waiting { deadline } => Some(deadline),
            _ => None,
        }
    }
}

/// Schreibt offene Auftraege und die Einstellungen synchron auf diesem
/// Thread (`on_exit`, letztes Netz). Liefert alle Fehler; ein Konflikt
/// zaehlt als Fehler (nichts geschrieben).
pub fn write_pending_sync(
    orders: Vec<WriteOrder>,
    store: &mut SidecarStore,
    settings: &mut SettingsWriter,
) -> Vec<io::Error> {
    let mut fehler = Vec::new();
    for o in orders {
        let file = o.to_file();
        match write_sidecar(
            &o.photo,
            &file,
            o.expected,
            o.backup_first,
            o.fallback_only,
            store,
        ) {
            Ok(_) => {}
            Err(WriteError::Io(e)) => fehler.push(e),
            Err(e) => fehler.push(io::Error::other(e.to_string())),
        }
    }
    if let Err(e) = settings.flush_now() {
        fehler.push(e);
    }
    fehler
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;

    use lumen_core::adjustments::Adjustments;
    use lumen_core::edit_state::ImageEditState;
    use lumen_sidecar::{Fingerprint, ImageRef};

    use crate::clock::FakeClock;
    use crate::settings::Settings;

    #[test]
    fn neustart_zaehler() {
        let jetzt = 1_000_000_000;
        assert_eq!(
            restart_decision(None, None, jetzt),
            RestartDecision::Restart { n: 1 }
        );
        let vor10 = (jetzt - 10_000).to_string();
        assert_eq!(
            restart_decision(Some("1"), Some(&vor10), jetzt),
            RestartDecision::ErrorPage
        );
        let vor70 = (jetzt - 70_000).to_string();
        assert_eq!(
            restart_decision(Some("1"), Some(&vor70), jetzt),
            RestartDecision::Restart { n: 2 }
        );
        // Unlesbare Werte zaehlen wie keine.
        assert_eq!(
            restart_decision(Some("x"), Some(&vor10), jetzt),
            RestartDecision::Restart { n: 1 }
        );
        assert_eq!(
            restart_decision(Some("2"), None, jetzt),
            RestartDecision::Restart { n: 3 }
        );
    }

    #[test]
    fn beenden_ablauf() {
        let warten = QuitProgress::Waiting {
            file_name: "a.jpg".into(),
        };
        let mut q = QuitFlow::default();
        assert!(q.hold_close());
        assert!(q.start(100));
        assert!(!q.start(150), "nur einmal schreiben");
        assert_eq!(q.deadline(), Some(100 + QUIT_WAIT_MS));
        assert!(!q.poll(&warten, 200));
        assert!(q.poll(&QuitProgress::Done, 300));
        assert_eq!(*q.phase(), QuitPhase::Closing);
        assert!(!q.hold_close(), "eigenes Close nicht aufhalten");

        // Fehler: Dialog, „Abbrechen“ zurueck in den Editor.
        let mut q = QuitFlow::default();
        q.start(0);
        assert!(!q.poll(
            &QuitProgress::Failed {
                file_name: "b.NEF".into()
            },
            10
        ));
        assert_eq!(q.dialog(), Some("b.NEF"));
        assert!(q.hold_close());
        q.cancel();
        assert_eq!(*q.phase(), QuitPhase::Idle);
        assert!(q.start(20));

        // Frist abgelaufen: Dialog mit der wartenden Datei.
        assert!(!q.poll(&warten, 20 + QUIT_WAIT_MS));
        assert_eq!(q.dialog(), Some("a.jpg"));
        q.close_now();
        assert!(!q.hold_close());
    }

    #[test]
    fn seite_nach_grafikfehler() {
        assert_eq!(LostPage::Restarting.text(), strings::DEVICE_LOST_RESTARTING);
        assert_eq!(
            LostPage::GaveUp("x".into()).text(),
            format!("{}x", strings::DEVICE_LOST_GIVE_UP_PREFIX)
        );
        assert_eq!(
            restart_env(2, 7),
            vec![
                (ENV_RESTARTS.to_owned(), "2".to_owned()),
                (ENV_RESTART_AT.to_owned(), "7".to_owned())
            ]
        );
    }

    /// R2-APPEDITOR-2: der zweite Neustart erbt Bild bzw. Ansicht des
    /// ersten nicht.
    #[test]
    fn neustart_umgebung_ohne_alten_kontext() {
        let envs = |v: RestartView| -> Vec<(String, Option<String>)> {
            restart_command(
                std::path::Path::new("lumen"),
                &[],
                &restart_env_with(2, 7, v),
            )
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect()
        };
        let ohne = envs(RestartView::default());
        assert!(
            ohne.contains(&(ENV_RESTART_IMAGE_ID.to_owned(), None)),
            "{ohne:?}"
        );
        assert!(
            ohne.contains(&(ENV_RESTART_VIEW.to_owned(), None)),
            "{ohne:?}"
        );
        let mit = envs(RestartView {
            image_id: Some(42),
            library: false,
        });
        assert!(
            mit.contains(&(ENV_RESTART_IMAGE_ID.to_owned(), Some("42".to_owned()))),
            "{mit:?}"
        );
        assert!(
            mit.contains(&(ENV_RESTART_VIEW.to_owned(), None)),
            "{mit:?}"
        );
    }

    /// N11 Task 5: Neustart nach dem Verschieben nur mit der Bibliothek als
    /// Ansicht, ein geerbter Neustart-Zaehler gilt nicht.
    #[test]
    fn verschieben_neustart_ohne_zaehler() {
        assert_eq!(
            move_restart_env(),
            vec![(ENV_RESTART_VIEW.to_owned(), "library".to_owned())]
        );
        let envs: Vec<(String, Option<String>)> =
            restart_command(std::path::Path::new("lumen"), &[], &move_restart_env())
                .get_envs()
                .map(|(k, v)| {
                    (
                        k.to_string_lossy().into_owned(),
                        v.map(|v| v.to_string_lossy().into_owned()),
                    )
                })
                .collect();
        for k in [ENV_RESTARTS, ENV_RESTART_AT, ENV_RESTART_IMAGE_ID] {
            assert!(envs.contains(&(k.to_owned(), None)), "{k}: {envs:?}");
        }
        assert!(
            envs.contains(&(ENV_RESTART_VIEW.to_owned(), Some("library".to_owned()))),
            "{envs:?}"
        );
    }

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lumen-lifecycle-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn on_exit_schreibt_synchron() {
        let d = temp("exit");
        let foto = d.join("a.jpg");
        std::fs::write(&foto, b"\xff\xd8\xff\xe0 kein echtes Bild").unwrap();
        let adj = serde_json::to_value(Adjustments::new_image()).unwrap();
        let mut stand: ImageEditState =
            serde_json::from_value(serde_json::json!({ "adjustments": adj })).unwrap();
        stand.adjustments.exposure = 0.5;
        let order = WriteOrder {
            ticket: 1,
            photo: foto.clone(),
            edit_state: stand,
            image: ImageRef::for_photo(&foto, 20, Fingerprint([3; 32]), None),
            expected: None,
            backup_first: false,
            fallback_only: false,
        };
        let pfad = d.join("konfig").join("settings.toml");
        let mut w = SettingsWriter::new(Some(pfad.clone()), Arc::new(FakeClock::new(0)));
        let mut s = Settings::default();
        s.single_key_shortcuts = false;
        w.changed(&s);
        let mut store = SidecarStore::new(None);
        let fehler = write_pending_sync(vec![order], &mut store, &mut w);
        assert!(fehler.is_empty(), "{fehler:?}");
        assert!(lumen_sidecar::beside_path(&foto).exists());
        assert!(pfad.exists());
        assert!(!w.pending());
        let reste: Vec<_> = [d.clone(), d.join("konfig")]
            .iter()
            .flat_map(|o| std::fs::read_dir(o).unwrap())
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(reste.is_empty(), "{reste:?}");
        let _ = std::fs::remove_dir_all(&d);
    }
}

//! Lumen-Ordner beim Start (N11, Spec „Lumen-Ordner“): wie der Katalog
//! geoeffnet wird, bevor er geoeffnet wird.
//!
//! Regeln (`start_mode`, Pre-Flight F2):
//! - Daten aus `[storage] dir` (`Setting`): `Open(MustExist)`, fehlt der
//!   Ordner oder `catalog.sqlite`, legt Lumen nichts an.
//! - Daten aus der Umgebung (`Env`): `Open(CreateIfMissing)`, ausser der
//!   Cache kommt aus `[storage] dir` und dieser Ordner fehlt: dann
//!   `Open(MustExist)` (sonst entstuende `dir/cache` auf einer fehlenden
//!   Platte).
//! - Daten am Plattform-Standard mit `catalog.sqlite`: `Open(CreateIfMissing)`
//!   (bestehende Installation, oeffnet wie bisher).
//! - Plattform-Standard ohne Katalog, keine Wurzel aus der Umgebung und
//!   `eligible` (echte Einstellungsdatei, keine Diagnose): `AwaitFolder`
//!   (erster Start, der Ordner-Schritt des Onboardings legt den Ort fest).
//! - sonst `Open(CreateIfMissing)`.
//!
//! Ordnerwahl (Task 4): `FolderPurpose` sagt, wofuer ein Ordner gewaehlt
//! wird; die Pruefung (`lumen_catalog::lumen_dir::check_target`) laeuft auf
//! dem Kurzlaeufer `lumen-dir-check`, `refusal_text` macht aus einer
//! Ablehnung den Text fuer die Oberflaeche.

use std::path::{Path, PathBuf};

use lumen_catalog::OpenMode;
use lumen_catalog::lumen_dir::{TargetOk, TargetRefusal};
use lumen_sidecar::app_dirs::{CACHE_SUBDIR, RootSource, StorageRoots};

use crate::strings;

/// Wofuer ein Lumen-Ordner gewaehlt wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderPurpose {
    /// Seite „Lumen-Ordner“ des Onboardings (erster Start, `AwaitFolder`).
    Onboarding,
    /// „Anderen Ordner wählen …“ auf der Seite „nicht erreichbar“.
    Recover,
    /// „Lumen-Ordner verschieben …“ (Task 5).
    Move,
}

/// Stand einer Ordnerwahl: gewaehlter Ordner und Ergebnis der Pruefung.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderPick {
    /// Gewaehlter Ordner (`None` = Vorschlag bzw. noch keiner).
    pub chosen: Option<PathBuf>,
    /// `lumen-dir-check` laeuft fuer `chosen`.
    pub checking: bool,
    /// Ergebnis der Pruefung von `chosen`.
    pub ok: Option<TargetOk>,
    /// Ablehnung als Text (`refusal_text`, oder Pfad nicht UTF-8).
    pub error: Option<String>,
}

/// Text fuer eine Ablehnung der Ordnerpruefung (`ForeignCatalog` zeigt wie
/// ein Ordner mit fremden Dateien „Bitte einen leeren Ordner wählen.“).
pub fn refusal_text(r: &TargetRefusal) -> String {
    match r {
        TargetRefusal::NotEmpty | TargetRefusal::ForeignCatalog => {
            strings::FOLDER_NOT_EMPTY.to_owned()
        }
        TargetRefusal::Card => strings::FOLDER_CARD.to_owned(),
        TargetRefusal::Network => strings::FOLDER_NETWORK.to_owned(),
        TargetRefusal::NotWritable(grund) => format!("{}{grund}", strings::FOLDER_NOT_WRITABLE),
        TargetRefusal::InsideCurrent => strings::FOLDER_INSIDE_CURRENT.to_owned(),
        TargetRefusal::NewerCatalog => strings::FOLDER_NEWER_CATALOG.to_owned(),
    }
}

/// Wurzeln, wenn `dir` der Lumen-Ordner wird: Wurzeln aus der Umgebung
/// bleiben (Env gewinnt), der Rest kommt aus `dir` wie aus `[storage] dir`.
/// Ist `dir` der Datenordner einer Plattform-Wurzel (`current`), bleibt es
/// bei der Plattform (keine Einstellung).
pub fn roots_for_dir(current: Option<&StorageRoots>, dir: &Path) -> StorageRoots {
    if let Some(c) = current
        && c.data_source == RootSource::Platform
        && c.cache_source == RootSource::Platform
        && lumen_catalog::own_writes::same_key(&c.data_dir)
            == lumen_catalog::own_writes::same_key(dir)
    {
        return c.clone();
    }
    let env_data = current.filter(|c| c.data_source == RootSource::Env);
    let env_cache = current.filter(|c| c.cache_source == RootSource::Env);
    StorageRoots {
        data_dir: env_data.map_or_else(|| dir.to_path_buf(), |c| c.data_dir.clone()),
        cache_dir: env_cache.map_or_else(|| dir.join(CACHE_SUBDIR), |c| c.cache_dir.clone()),
        data_source: if env_data.is_some() {
            RootSource::Env
        } else {
            RootSource::Setting
        },
        cache_source: if env_cache.is_some() {
            RootSource::Env
        } else {
            RootSource::Setting
        },
    }
}

/// Wert fuer `[storage] dir` zu diesen Wurzeln: der Ordner, aus dem eine
/// Wurzel per Einstellung kommt; `None` = keine (Plattform bzw. Umgebung).
pub fn setting_dir(roots: &StorageRoots) -> Option<PathBuf> {
    if roots.data_source == RootSource::Setting {
        return Some(roots.data_dir.clone());
    }
    if roots.cache_source == RootSource::Setting {
        return roots.cache_dir.parent().map(Path::to_path_buf);
    }
    None
}

/// Wie die App beim Start mit dem Katalog umgeht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartMode {
    /// Sofort oeffnen.
    Open(OpenMode),
    /// Erst oeffnen, wenn der Lumen-Ordner feststeht (Onboarding, Task 4).
    AwaitFolder,
}

/// Siehe Modulkommentar. `eligible` = `settings_path.is_some() &&
/// diag.is_none()`.
pub fn start_mode(roots: &StorageRoots, eligible: bool) -> StartMode {
    let setting_cache_missing = roots.cache_source == RootSource::Setting
        && roots.cache_dir.parent().is_some_and(|d| !d.is_dir());
    match roots.data_source {
        RootSource::Setting => StartMode::Open(OpenMode::MustExist),
        RootSource::Env if setting_cache_missing => StartMode::Open(OpenMode::MustExist),
        RootSource::Env => StartMode::Open(OpenMode::CreateIfMissing),
        RootSource::Platform => {
            let katalog = lumen_catalog::CatalogPaths {
                data_dir: roots.data_dir.clone(),
                cache_dir: roots.cache_dir.clone(),
            }
            .catalog()
            .is_file();
            if !katalog && eligible && !roots.any_env() {
                StartMode::AwaitFolder
            } else {
                StartMode::Open(OpenMode::CreateIfMissing)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!(
                "lumen-storage-{}-{}-{name}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn wurzeln(data: &Path, ds: RootSource, cache: &Path, cs: RootSource) -> StorageRoots {
        StorageRoots {
            data_dir: data.to_path_buf(),
            cache_dir: cache.to_path_buf(),
            data_source: ds,
            cache_source: cs,
        }
    }

    const ANLEGEN: StartMode = StartMode::Open(OpenMode::CreateIfMissing);
    const MUSS: StartMode = StartMode::Open(OpenMode::MustExist);

    #[test]
    fn start_mode_regeln() {
        use RootSource::{Env, Platform, Setting};
        let t = Tmp::new("regeln");
        let leer = t.0.join("leer");
        std::fs::create_dir_all(&leer).unwrap();
        let mit = t.0.join("mit");
        std::fs::create_dir_all(&mit).unwrap();
        std::fs::write(mit.join("catalog.sqlite"), b"x").unwrap();
        let weg = t.0.join("weg");

        // Env: anlegen (auch ohne Katalog, auch nicht berechtigt).
        for e in [true, false] {
            let r = wurzeln(&leer, Env, &leer.join("cache"), Env);
            assert_eq!(start_mode(&r, e), ANLEGEN);
        }
        // Einstellung: nie anlegen, egal ob Ordner/Katalog da.
        for d in [&leer, &mit, &weg] {
            for e in [true, false] {
                let r = wurzeln(d, Setting, &d.join("cache"), Setting);
                assert_eq!(start_mode(&r, e), MUSS, "{}", d.display());
            }
        }
        // Plattform mit Katalog: anlegen (bestehende Installation).
        for e in [true, false] {
            let r = wurzeln(&mit, Platform, &mit.join("cache"), Platform);
            assert_eq!(start_mode(&r, e), ANLEGEN);
        }
        // Plattform ohne Katalog, berechtigt: auf den Ordner warten.
        let r = wurzeln(&leer, Platform, &leer.join("cache"), Platform);
        assert_eq!(start_mode(&r, true), StartMode::AwaitFolder);
        let r = wurzeln(&weg, Platform, &weg.join("cache"), Platform);
        assert_eq!(start_mode(&r, true), StartMode::AwaitFolder);
        // ... nicht berechtigt (Tests, Diagnose): anlegen.
        assert_eq!(start_mode(&r, false), ANLEGEN);
        // ... Cache aus der Umgebung (F2): kein erster Start, anlegen.
        let r = wurzeln(&leer, Platform, &t.0.join("c"), Env);
        assert_eq!(start_mode(&r, true), ANLEGEN);
        // Daten aus Env, Cache aus der Einstellung auf fehlendem Ordner (F2).
        let r = wurzeln(&leer, Env, &weg.join("cache"), Setting);
        assert_eq!(start_mode(&r, true), MUSS);
        // ... Einstellungsordner da: anlegen.
        let r = wurzeln(&leer, Env, &mit.join("cache"), Setting);
        assert_eq!(start_mode(&r, true), ANLEGEN);
    }

    #[test]
    fn wurzeln_fuer_ordner() {
        use RootSource::{Env, Platform, Setting};
        let plattform = wurzeln(
            Path::new("/p/lumen"),
            Platform,
            Path::new("/c/lumen"),
            Platform,
        );
        // Vorschlag gewaehlt: Plattform, keine Einstellung.
        let r = roots_for_dir(Some(&plattform), Path::new("/p/lumen"));
        assert_eq!(r, plattform);
        assert_eq!(setting_dir(&r), None);
        // Anderer Ordner: Einstellung, Cache darunter.
        let r = roots_for_dir(Some(&plattform), Path::new("/d/Lumen"));
        assert_eq!(
            r,
            wurzeln(
                Path::new("/d/Lumen"),
                Setting,
                Path::new("/d/Lumen/cache"),
                Setting
            )
        );
        assert_eq!(setting_dir(&r), Some(PathBuf::from("/d/Lumen")));
        // Cache aus der Umgebung bleibt.
        let env = wurzeln(Path::new("/x"), Setting, Path::new("/e/c"), Env);
        let r = roots_for_dir(Some(&env), Path::new("/d/Lumen"));
        assert_eq!(
            r,
            wurzeln(Path::new("/d/Lumen"), Setting, Path::new("/e/c"), Env)
        );
        assert_eq!(setting_dir(&r), Some(PathBuf::from("/d/Lumen")));
        // Daten aus der Umgebung: nur der Cache folgt dem Ordner.
        let env = wurzeln(Path::new("/e/d"), Env, Path::new("/x/cache"), Setting);
        let r = roots_for_dir(Some(&env), Path::new("/d/Lumen"));
        assert_eq!(setting_dir(&r), Some(PathBuf::from("/d/Lumen")));
        assert_eq!(r.data_dir, PathBuf::from("/e/d"));
    }

    #[test]
    fn ablehnungstexte() {
        assert_eq!(
            refusal_text(&TargetRefusal::ForeignCatalog),
            strings::FOLDER_NOT_EMPTY
        );
        assert_eq!(
            refusal_text(&TargetRefusal::NotWritable("Zugriff verweigert".into())),
            "In diesen Ordner kann Lumen nicht schreiben: Zugriff verweigert"
        );
    }

    #[test]
    fn env_nur_cache_bleibt_must_exist() {
        let t = Tmp::new("env-cache");
        let d = t.0.join("lumen");
        let r = wurzeln(&d, RootSource::Setting, &t.0.join("c"), RootSource::Env);
        assert_eq!(start_mode(&r, true), MUSS);
        assert_eq!(start_mode(&r, false), MUSS);
    }
}

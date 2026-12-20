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

use lumen_catalog::OpenMode;
use lumen_sidecar::app_dirs::{RootSource, StorageRoots};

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
    use std::path::{Path, PathBuf};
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
    fn env_nur_cache_bleibt_must_exist() {
        let t = Tmp::new("env-cache");
        let d = t.0.join("lumen");
        let r = wurzeln(&d, RootSource::Setting, &t.0.join("c"), RootSource::Env);
        assert_eq!(start_mode(&r, true), MUSS);
        assert_eq!(start_mode(&r, false), MUSS);
    }
}

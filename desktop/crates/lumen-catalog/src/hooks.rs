//! Interne Hook-Registries (Plugin-Spec Zeile N6: „interne Registries, kein
//! Plugin-Code läuft“). Heute registriert nur ein Test etwas; spaeter haengt
//! der Plugin-Host hier an.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use crate::ids::{ImageId, ImportId};

/// Bekommt nach Phase 1 jedes Kandidaten-Buendel (≤ 256 absolute Pfade, vor
/// dem Einfuegen) und darf Pfade entfernen.
pub trait ImportHook: Send + Sync {
    fn filter(&self, batch: &mut Vec<PathBuf>);
}

/// Aktionen nach Katalog-Ereignissen.
pub trait ActionHook: Send + Sync {
    /// Import (Referenz oder Karte) fertig; `count` = hinzugefuegte Bilder.
    fn on_import_done(&self, import: ImportId, count: u64);
    /// Bewertung, Label oder Markierung dieser Bilder geaendert.
    fn on_meta_changed(&self, ids: &[ImageId]);
}

/// Registrierte Hooks in Registrierungsreihenfolge.
#[derive(Default)]
pub struct HookRegistry {
    import: RwLock<Vec<Arc<dyn ImportHook>>>,
    action: RwLock<Vec<Arc<dyn ActionHook>>>,
}

impl HookRegistry {
    #[doc(hidden)]
    pub fn register_import(&self, hook: Arc<dyn ImportHook>) {
        self.import
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(hook);
    }

    #[doc(hidden)]
    pub fn register_action(&self, hook: Arc<dyn ActionHook>) {
        self.action
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(hook);
    }

    fn imports(&self) -> Vec<Arc<dyn ImportHook>> {
        self.import
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn actions(&self) -> Vec<Arc<dyn ActionHook>> {
        self.action
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// `true`, wenn mindestens ein Import-Hook registriert ist.
    pub(crate) fn has_import(&self) -> bool {
        !self
            .import
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    }

    /// Alle Import-Hooks nacheinander auf das Buendel.
    pub(crate) fn filter_import(&self, batch: &mut Vec<PathBuf>) {
        for h in self.imports() {
            h.filter(batch);
        }
    }

    pub(crate) fn import_done(&self, import: ImportId, count: u64) {
        for h in self.actions() {
            h.on_import_done(import, count);
        }
    }

    pub(crate) fn meta_changed(&self, ids: &[ImageId]) {
        for h in self.actions() {
            h.on_meta_changed(ids);
        }
    }
}

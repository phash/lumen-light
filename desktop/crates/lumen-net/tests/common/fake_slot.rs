//! Attrappe eines Schluesselbund-Eintrags: nie der echte Schluesselbund.

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lumen_net::{SecretSlot, SlotError};

/// Geteilter Inhalt, damit Tests nach dem Login hineinsehen koennen.
#[derive(Clone, Default)]
pub struct FakeSlot {
    pub inhalt: Arc<Mutex<Option<String>>>,
    /// `false` = kein Schluesselbund (jeder Zugriff scheitert).
    pub verfuegbar: bool,
    /// `true` = Schreiben scheitert (z. B. Schluesselbund gesperrt), Lesen/Loeschen gehen.
    pub set_scheitert: Arc<AtomicBool>,
}

impl FakeSlot {
    pub fn da() -> Self {
        Self {
            inhalt: Arc::default(),
            verfuegbar: true,
            set_scheitert: Arc::default(),
        }
    }

    pub fn fehlt() -> Self {
        Self {
            inhalt: Arc::default(),
            verfuegbar: false,
            set_scheitert: Arc::default(),
        }
    }

    pub fn wert(&self) -> Option<String> {
        self.inhalt.lock().expect("lock").clone()
    }
}

impl SecretSlot for FakeSlot {
    fn get(&self) -> Result<Option<String>, SlotError> {
        if !self.verfuegbar {
            return Err(SlotError::Unavailable);
        }
        Ok(self.wert())
    }

    fn set(&self, secret: &str) -> Result<(), SlotError> {
        if !self.verfuegbar || self.set_scheitert.load(Ordering::SeqCst) {
            return Err(SlotError::Unavailable);
        }
        *self.inhalt.lock().expect("lock") = Some(secret.to_string());
        Ok(())
    }

    fn delete(&self) -> Result<(), SlotError> {
        if !self.verfuegbar {
            return Err(SlotError::Unavailable);
        }
        *self.inhalt.lock().expect("lock") = None;
        Ok(())
    }
}

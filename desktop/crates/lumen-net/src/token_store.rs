//! Ablage des Refresh-Tokens (Spec „Konto in der App“, M6/M7.1).
//!
//! - [`KeyringStore`]: OS-Schluesselbund (Linux Secret Service, Windows Credential Manager), Dienst `lumen`,
//!   Konto = Server-URL, also ein Eintrag je Server.
//! - [`MemoryStore`]: nur im Speicher, wenn es keinen Schluesselbund gibt. Nie Klartext auf der Platte.
//!
//! Der Access-Token liegt nie in einem Store, nur im Speicher des Threads `lumen-net`.
//! Tests nutzen [`MemoryStore`] oder eine eigene [`SecretSlot`]-Attrappe, nie den echten Schluesselbund.

use std::fmt;
use std::sync::Mutex;

use thiserror::Error;

use crate::client::ServerUrl;

/// Dienstname des Schluesselbund-Eintrags.
pub const KEYRING_SERVICE: &str = "lumen";

/// Fehler beim Speichern. Der Text enthaelt nie das Token.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StoreError {
    /// Kein Schluesselbund erreichbar (kein Secret Service, gesperrt, abgelehnt).
    #[error("Schlüsselbund nicht verfügbar.")]
    Unavailable,
    /// Schluesselbund hat den Eintrag abgelehnt (z. B. zu lang).
    #[error("Schlüsselbund hat die Anmeldung abgelehnt.")]
    Rejected,
}

/// Ablage genau eines Refresh-Tokens.
pub trait TokenStore: Send {
    /// Gespeichertes Token, `None` ohne Eintrag oder bei Fehler.
    fn load(&self) -> Option<String>;
    fn save(&self, refresh: &str) -> Result<(), StoreError>;
    /// Loescht den Eintrag; Fehler werden geschluckt (nichts mehr zu tun).
    fn clear(&self);
    /// `true`, wenn die Anmeldung einen Neustart ueberlebt.
    fn persistent(&self) -> bool;
}

/// Nur im Speicher (M7.1: „Anmeldung wird nicht gespeichert.“).
#[derive(Default)]
pub struct MemoryStore {
    token: Mutex<Option<String>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryStore").finish_non_exhaustive()
    }
}

impl TokenStore for MemoryStore {
    fn load(&self) -> Option<String> {
        self.token.lock().ok()?.clone()
    }

    fn save(&self, refresh: &str) -> Result<(), StoreError> {
        let mut t = self.token.lock().map_err(|_| StoreError::Unavailable)?;
        *t = Some(refresh.to_string());
        Ok(())
    }

    fn clear(&self) {
        if let Ok(mut t) = self.token.lock() {
            *t = None;
        }
    }

    fn persistent(&self) -> bool {
        false
    }
}

/// Fehler einer [`SecretSlot`]-Operation (ohne Inhalt).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotError {
    /// Kein Schluesselbund oder kein Zugriff.
    Unavailable,
    /// Eintrag abgelehnt (Format, Laenge).
    Rejected,
}

/// Ein Eintrag im Schluesselbund. Naht fuer Tests: der echte Eintrag ist [`KeyringSlot`].
pub trait SecretSlot: Send {
    /// `Ok(None)` = kein Eintrag.
    fn get(&self) -> Result<Option<String>, SlotError>;
    fn set(&self, secret: &str) -> Result<(), SlotError>;
    /// Kein Eintrag gilt als Erfolg.
    fn delete(&self) -> Result<(), SlotError>;
}

/// Echter Eintrag ueber die Crate `keyring` (Dienst [`KEYRING_SERVICE`], Konto = Server-URL).
pub struct KeyringSlot {
    entry: keyring::Entry,
}

impl KeyringSlot {
    pub fn new(server: &ServerUrl) -> Result<Self, SlotError> {
        keyring::Entry::new(KEYRING_SERVICE, server.as_str())
            .map(|entry| Self { entry })
            .map_err(slot_error)
    }
}

fn slot_error(e: keyring::Error) -> SlotError {
    match e {
        keyring::Error::BadEncoding(_)
        | keyring::Error::TooLong(..)
        | keyring::Error::Invalid(..) => SlotError::Rejected,
        _ => SlotError::Unavailable,
    }
}

impl SecretSlot for KeyringSlot {
    fn get(&self) -> Result<Option<String>, SlotError> {
        match self.entry.get_password() {
            Ok(s) => Ok(Some(s)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(slot_error(e)),
        }
    }

    fn set(&self, secret: &str) -> Result<(), SlotError> {
        self.entry.set_password(secret).map_err(slot_error)
    }

    fn delete(&self) -> Result<(), SlotError> {
        match self.entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(slot_error(e)),
        }
    }
}

/// Refresh-Token im OS-Schluesselbund.
pub struct KeyringStore {
    slot: Box<dyn SecretSlot>,
}

impl fmt::Debug for KeyringStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyringStore").finish_non_exhaustive()
    }
}

impl KeyringStore {
    /// Eintrag fuer `server` (ohne Zugriff auf den Schluesselbund).
    pub fn new(server: &ServerUrl) -> Result<Self, StoreError> {
        let slot = KeyringSlot::new(server).map_err(|_| StoreError::Unavailable)?;
        Ok(Self::with_slot(Box::new(slot)))
    }

    /// Store ueber einen beliebigen Eintrag (Tests: Attrappe).
    pub fn with_slot(slot: Box<dyn SecretSlot>) -> Self {
        Self { slot }
    }

    /// Schluesselbund, wenn er antwortet; sonst [`MemoryStore`] (M7.1).
    pub fn open_or_memory(server: &ServerUrl) -> Box<dyn TokenStore> {
        match KeyringSlot::new(server) {
            Ok(slot) => Self::open_or_memory_with(Box::new(slot)),
            Err(_) => Box::new(MemoryStore::new()),
        }
    }

    /// Wie [`Self::open_or_memory`] mit eigenem Eintrag: ein Lesezugriff prueft, ob der Schluesselbund da ist.
    pub fn open_or_memory_with(slot: Box<dyn SecretSlot>) -> Box<dyn TokenStore> {
        match slot.get() {
            Ok(_) => Box::new(Self::with_slot(slot)),
            Err(_) => Box::new(MemoryStore::new()),
        }
    }
}

impl TokenStore for KeyringStore {
    fn load(&self) -> Option<String> {
        self.slot.get().ok().flatten().filter(|s| !s.is_empty())
    }

    fn save(&self, refresh: &str) -> Result<(), StoreError> {
        self.slot.set(refresh).map_err(|e| match e {
            SlotError::Unavailable => StoreError::Unavailable,
            SlotError::Rejected => StoreError::Rejected,
        })
    }

    fn clear(&self) {
        let _ = self.slot.delete();
    }

    fn persistent(&self) -> bool {
        true
    }
}

//! Token-Ablage (Spec „Konto in der App“, M7.1): Schluesselbund-Eintrag je Server, Rueckfall Speicher.
//! Nie der echte Schluesselbund: Eintraege sind Attrappen (`common/fake_slot.rs`).

#[path = "common/fake_slot.rs"]
mod fake_slot;

use fake_slot::FakeSlot;
use lumen_net::{KEYRING_SERVICE, KeyringStore, MemoryStore, StoreError, TokenStore};

#[test]
fn memory_store_haelt_nur_im_speicher() {
    let s = MemoryStore::new();
    assert!(!s.persistent());
    assert_eq!(s.load(), None);
    s.save("rt-geheim").expect("speichern");
    assert_eq!(s.load().as_deref(), Some("rt-geheim"));
    s.clear();
    assert_eq!(s.load(), None);
}

#[test]
fn keyring_store_speichert_im_eintrag() {
    let slot = FakeSlot::da();
    let s = KeyringStore::with_slot(Box::new(slot.clone()));
    assert!(s.persistent());
    assert_eq!(s.load(), None);
    s.save("rt-geheim").expect("speichern");
    assert_eq!(slot.wert().as_deref(), Some("rt-geheim"));
    assert_eq!(s.load().as_deref(), Some("rt-geheim"));
    s.clear();
    assert_eq!(slot.wert(), None);
    assert_eq!(s.load(), None);
}

#[test]
fn ohne_schluesselbund_memory_store_nicht_persistent() {
    let slot = FakeSlot::fehlt();
    let s = KeyringStore::open_or_memory_with(Box::new(slot.clone()));
    assert!(!s.persistent(), "Rueckfall Speicher");
    s.save("rt-geheim").expect("Speicher nimmt an");
    assert_eq!(s.load().as_deref(), Some("rt-geheim"));
    assert_eq!(slot.wert(), None, "nichts im (fehlenden) Schluesselbund");

    let da = FakeSlot::da();
    let s = KeyringStore::open_or_memory_with(Box::new(da.clone()));
    assert!(s.persistent(), "Schluesselbund antwortet");
    s.save("rt-2").expect("speichern");
    assert_eq!(da.wert().as_deref(), Some("rt-2"));
}

#[test]
fn speichern_scheitert_ohne_zugriff() {
    let s = KeyringStore::with_slot(Box::new(FakeSlot::fehlt()));
    assert_eq!(s.save("rt"), Err(StoreError::Unavailable));
    assert_eq!(s.load(), None);
    s.clear();
}

#[test]
fn debug_zeigt_kein_token() {
    let m = MemoryStore::new();
    m.save("rt-sehr-geheim").expect("speichern");
    let k = KeyringStore::with_slot(Box::new(FakeSlot::da()));
    k.save("rt-sehr-geheim").expect("speichern");
    for text in [format!("{m:?}"), format!("{k:?}")] {
        assert!(!text.contains("rt-sehr-geheim"), "{text}");
    }
}

#[test]
fn dienstname_lumen() {
    assert_eq!(KEYRING_SERVICE, "lumen");
}

//! Edit-Hash (A13): SHA-256 ueber das kompakte JSON des normalisierten
//! Bearbeitungsstands (`serde_json::to_vec`, Feldreihenfolge der Structs,
//! keine Leerzeichen). Gleicher Stand → gleicher Hash, unabhaengig davon, ob
//! er schon normalisiert gespeichert war.

use lumen_core::edit_state::ImageEditState;
use sha2::{Digest, Sha256};

/// `SHA-256(serde_json::to_vec(&state.clone().normalized()))`.
pub fn edit_hash(state: &ImageEditState) -> [u8; 32] {
    // Die Wire-Structs haben nur Zeichenketten-Schluessel und Zahlen
    // (NaN wird `null`): Serialisieren scheitert nicht.
    let json = serde_json::to_vec(&state.clone().normalized()).unwrap_or_default();
    Sha256::digest(&json).into()
}

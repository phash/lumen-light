//! lumen-core: reine Editor- und Bibliothekslogik der Web-Oberflaeche als Rust
//! (kein I/O, keine GPU). Seit N9 ist dieser Rust-Code die Wahrheit: das
//! TS-Orakel (`frontend/src/editor`, `frontend/scripts/vectors`) ist entfernt,
//! die Referenzvektoren in `tests/fixtures` sind eingefroren.

// JS-Zahlensemantik (Math.max/min/round, toFixed, String). Crate-intern gedacht,
// nur fuer die Integrationstests sichtbar.
#[doc(hidden)]
pub mod js;

pub mod adjustments;
pub mod auto_adjust;
pub mod auto_straighten;
pub mod batch;
pub mod edit_state;
pub mod editor;
pub mod formats;
pub mod genre_label;
pub mod histogram;
pub mod history;
pub mod lens;
pub mod lens_profile;
pub mod library;
pub mod mask;
pub mod mask_serializer;
pub mod overlay_keys;
pub mod presets;
pub mod profile_groups;
pub mod profile_yaml;
pub mod sched;
pub mod suggest_preset;
pub mod tone_curve;
pub mod tonemap;
pub mod transform;
pub mod util;
pub mod validate;

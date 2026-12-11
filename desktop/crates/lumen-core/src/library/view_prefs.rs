//! Ansichtsdaten der Bibliothek (Spec N6 „Raster“, Web `viewPrefs.ts`):
//! Raster/Liste, Kachelgroesse, Spaltenzahl.

/// Raster oder Liste (Web `LibraryView`, Standard Raster).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LibraryView {
    #[default]
    Grid,
    List,
}

impl LibraryView {
    pub fn wire_name(self) -> &'static str {
        match self {
            LibraryView::Grid => "grid",
            LibraryView::List => "list",
        }
    }

    pub fn from_wire(s: &str) -> Option<LibraryView> {
        match s {
            "grid" => Some(LibraryView::Grid),
            "list" => Some(LibraryView::List),
            _ => None,
        }
    }
}

/// Kachelkante in logischen Pixeln.
pub const TILE_MIN: u32 = 140;
pub const TILE_MAX: u32 = 320;
pub const TILE_STEP: u32 = 20;
pub const TILE_DEFAULT: u32 = 200;

/// Klemmt auf `TILE_MIN..=TILE_MAX` und rundet auf den naechsten Schritt
/// (halber Schritt rundet auf).
pub fn clamp_tile(v: u32) -> u32 {
    let k = v.clamp(TILE_MIN, TILE_MAX) - TILE_MIN;
    (TILE_MIN + (k + TILE_STEP / 2) / TILE_STEP * TILE_STEP).min(TILE_MAX)
}

/// Spalten im Raster: `max(1, floor((width + gap) / (tile + gap)))`;
/// mindestens 1 fuer `width <= 0`, NaN, unendlich und unsinnige Kacheln
/// (Review Focus 5: nie Teilen durch 0).
pub fn grid_columns(width: f32, tile: f32, gap: f32) -> usize {
    let n = ((width + gap) / (tile + gap)).floor();
    if n.is_finite() && n >= 1.0 && tile + gap > 0.0 {
        n as usize
    } else {
        1
    }
}

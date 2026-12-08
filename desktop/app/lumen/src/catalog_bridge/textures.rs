//! Textur-LRU der Vorschaubilder (Spec N6 „Vorschaubild-Cache“, „Anzeige“,
//! A31, A50): Groesse = Kachel × Pixeldichte, begrenzt ueber **Bytes**
//! (`TEX_BUDGET`, angehoben bis `TEX_BUDGET_MAX`, wenn 3 × sichtbar nicht
//! hineinpasst), hoechstens `UPLOADS_PER_FRAME` Uploads je Frame (aus
//! `logic()`). Abgelehnte Bilder bekommen beim Hochladen einmal eine
//! Graustufen-Variante. Generisch ueber den Texturtyp, damit die Logik ohne
//! GPU testbar ist (App: `egui::TextureHandle`).

use std::collections::{HashMap, VecDeque};

use lumen_catalog::{ImageId, ThumbKind};

use super::thumb_io::ThumbLoaded;

const MIB: u64 = 1024 * 1024;
/// Grund-Budget.
pub const TEX_BUDGET: u64 = 192 * MIB;
/// Obergrenze, wenn 3 × sichtbar nicht ins Grund-Budget passt.
pub const TEX_BUDGET_MAX: u64 = 384 * MIB;
/// Uploads je Frame.
pub const UPLOADS_PER_FRAME: usize = 8;

/// Budget fuer `visible_bytes` (sichtbare Kacheln samt vorausgeholten
/// Bildschirmen in Bytes): 3 × sichtbar, mindestens `TEX_BUDGET`, hoechstens
/// `TEX_BUDGET_MAX`.
pub fn budget_for(visible_bytes: u64) -> u64 {
    visible_bytes
        .saturating_mul(3)
        .clamp(TEX_BUDGET, TEX_BUDGET_MAX)
}

/// Graustufen in place (Luminanz wie CSS `grayscale(1)`: 0,2126 / 0,7152 /
/// 0,0722), Alpha bleibt.
pub fn to_grayscale(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let y = 0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]);
        let y = y.round().clamp(0.0, 255.0) as u8;
        px[0] = y;
        px[1] = y;
        px[2] = y;
    }
}

/// Eine hochgeladene Textur mit ihrer Herkunft.
#[derive(Debug)]
pub struct TexEntry<T> {
    pub tex: T,
    pub w: u32,
    pub h: u32,
    pub bytes: u64,
    /// Graustufen-Variante (abgelehnt).
    pub grey: bool,
    pub is_1600: bool,
    pub kind: ThumbKind,
    pub edit_hash: Option<[u8; 32]>,
    pub src_sig: [u8; 32],
    used: u64,
}

pub struct TextureLru<T> {
    entries: HashMap<ImageId, TexEntry<T>>,
    queue: VecDeque<(ThumbLoaded, bool)>,
    bytes: u64,
    budget: u64,
    tick: u64,
}

impl<T> Default for TextureLru<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> TextureLru<T> {
    pub fn new() -> Self {
        TextureLru {
            entries: HashMap::new(),
            queue: VecDeque::new(),
            bytes: 0,
            budget: TEX_BUDGET,
            tick: 0,
        }
    }

    /// Bytes der sichtbaren (und vorausgeholten) Kacheln: setzt das Budget
    /// und raeumt bei Bedarf sofort.
    pub fn set_visible_bytes(&mut self, visible_bytes: u64) {
        self.budget = budget_for(visible_bytes);
        self.evict();
    }

    pub fn budget(&self) -> u64 {
        self.budget
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Wartende Uploads.
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// Geladenes Vorschaubild zum Hochladen einreihen; ein wartendes fuer
    /// dasselbe Bild wird ersetzt. `grey` = abgelehnt.
    pub fn queue(&mut self, l: ThumbLoaded, grey: bool) {
        self.queue.retain(|(q, _)| q.id != l.id);
        self.queue.push_back((l, grey));
    }

    /// Hoechstens `UPLOADS_PER_FRAME` Texturen hochladen: `make(id, w, h,
    /// rgba)` erzeugt die Textur. Liefert die Zahl der Uploads.
    pub fn upload_frame(&mut self, mut make: impl FnMut(ImageId, u32, u32, &[u8]) -> T) -> usize {
        let mut n = 0;
        while n < UPLOADS_PER_FRAME {
            let Some((mut l, grey)) = self.queue.pop_front() else {
                break;
            };
            if grey {
                to_grayscale(&mut l.rgba);
            }
            let tex = make(l.id, l.w, l.h, &l.rgba);
            self.tick += 1;
            let bytes = u64::from(l.w) * u64::from(l.h) * 4;
            if let Some(alt) = self.entries.insert(
                l.id,
                TexEntry {
                    tex,
                    w: l.w,
                    h: l.h,
                    bytes,
                    grey,
                    is_1600: l.is_1600,
                    kind: l.kind,
                    edit_hash: l.edit_hash,
                    src_sig: l.src_sig,
                    used: self.tick,
                },
            ) {
                self.bytes -= alt.bytes;
            }
            self.bytes += bytes;
            n += 1;
            self.evict();
        }
        n
    }

    /// Bilder mit Textur (Diagnose `LUMEN_DIAG=library`, G3b).
    pub fn ids(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.entries.keys().copied()
    }

    /// Textur ohne Befoerderung (`ui()`).
    pub fn get(&self, id: ImageId) -> Option<&TexEntry<T>> {
        self.entries.get(&id)
    }

    /// Die zuletzt gezeichneten Texturen befoerdern (aus `logic()`).
    pub fn touch(&mut self, ids: &[ImageId]) {
        for id in ids {
            self.tick += 1;
            if let Some(e) = self.entries.get_mut(id) {
                e.used = self.tick;
            }
        }
    }

    /// Textur verwerfen (Bild entfernt, Vorschaubild neu).
    pub fn remove(&mut self, id: ImageId) {
        if let Some(e) = self.entries.remove(&id) {
            self.bytes -= e.bytes;
        }
        self.queue.retain(|(q, _)| q.id != id);
    }

    /// Aelteste zuerst, bis das Budget passt (die juengste bleibt immer).
    fn evict(&mut self) {
        while self.bytes > self.budget && self.entries.len() > 1 {
            let Some(id) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(id, _)| *id)
            else {
                break;
            };
            if let Some(e) = self.entries.remove(&id) {
                self.bytes -= e.bytes;
            }
        }
    }
}

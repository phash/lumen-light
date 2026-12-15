//! Lupe der Bibliothek (N7, Spec „Lupe“): Vollbild-Dialog ueber der
//! Bibliothek mit Sofortbild aus dem Vorschaubild-Cache, live entwickeltem
//! Bild aus einem eigenen Render-Platz, Blaettern, Bewertungsleiste und den
//! Fokusregeln von `Loupe.tsx`/`Library.tsx`.
//!
//! - `open`: Decode auf `lumen-loupe-open` (`LoupeOpenPort`).
//! - `prep`: Hochladen auf `lumen-loupe-prep` (`LoupePrepJob`).
//! - `ui`: Zeichnen (nur Zeichnen, Aktionen gehen an `logic()` zurueck).
//! - `app`: Verdrahtung in `LumenApp` (Teilmodul von `app`).
//!
//! Die reine Zustandslogik (Blaettern, verlorenes Bild, Auto-Weiter) liegt
//! in `lumen_core::library::loupe`.

pub mod open;
pub mod prep;
pub mod ui;

use std::sync::Arc;

use lumen_catalog::schema::{ImageRow, SidecarState};
use lumen_catalog::{EditRow, ThumbKind};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::defaults::default_edit_state;
use lumen_core::library::loupe::LoupeState;
use lumen_gpu::NoiseModel;
use lumen_raw::{RawMeta, Rgb16Image};

use crate::clock::Millis;
use crate::render::RenderSlot;
use crate::strings;

pub use open::{FakeLoupeOpen, LoupeOpenEvent, LoupeOpenPort, LoupeOpener};
pub use prep::{LoupePrep, LoupePrepJob};

/// Anforderung an die Lupe aus `ui()` bzw. `dispatch` (Menue, Tasten,
/// Kachel, Leiste). `logic()` (`tick_loupe`) fuehrt sie aus: Plaetze
/// freigeben, Editor-GPU freigeben, Decode und Lesezugriffe starten
/// (N3-Regel „Arbeit nur in `logic()`“, wie `request_open` in N6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoupeReq {
    /// Lupen-Befehl aus `dispatch` (`builtin.library.loupe_open`,
    /// `builtin.loupe.*`, Auto-Weiter).
    Command(&'static str),
    /// Aktion aus dem Lupen-Frame.
    Action(ui::LoupeAction),
    /// Kachel- bzw. Zeilenaktion „Lupe“; `true` = Doppelklick.
    Tile(lumen_catalog::ImageId, bool),
    /// Wechsel in den Editor (`set_view`): offene Lupe schliessen (ohne
    /// Fokus-Rueckgabe), GPU-Mittel des Editors neu aufbauen.
    EnterEditor,
}

/// Platz des aktuellen Bildes (Task 5 ergaenzt die Nachbarn).
pub const CURRENT_SLOT: RenderSlot = RenderSlot::Loupe(0);

/// Ruhezeit auf einem Bild, bevor ein veraltetes Vorschaubild erneuert wird
/// (Spec „Vorschaubild auffrischen“).
pub const THUMB_REFRESH_MS: Millis = 2_000;

/// Mindestweg eines Wischens (logische Pixel, Spec „Blättern“).
pub const SWIPE_MIN_PX: f32 = 50.0;

/// Ruhe zwischen zwei Touchpad-Wischern (Sekunden): danach beginnt die
/// Summe neu.
pub const SWIPE_GAP_S: f64 = 0.25;

/// Herkunft des Sofortbilds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstantSource {
    /// Kachel-Textur aus der N6-LRU (400er bzw. 1600er der Kachel).
    TileLru,
    /// Eigener Lesezugriff auf `thumbs.sqlite` in Lupengroesse.
    Cache,
    /// Eingebettete Vorschau aus dem Decode.
    Embedded,
}

/// Sofortbild der Lupe (Spec „Bildfläche und Quellen“ 1).
#[derive(Clone)]
pub struct Instant {
    pub tex: egui::TextureHandle,
    pub size: [u32; 2],
    pub source: InstantSource,
    /// Art und Edit-Hash des Cache-Eintrags (nur `TileLru`/`Cache`).
    pub kind: Option<ThumbKind>,
    pub edit_hash: Option<[u8; 32]>,
    pub is_1600: bool,
}

/// Wie das Bild erreichbar ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Zeile noch nicht im Cache der App.
    Unknown,
    Ok {
        no_mmap: bool,
    },
    Missing,
    Offline,
}

/// Bearbeitung des aktuellen Bildes.
#[derive(Clone, Debug, PartialEq)]
pub enum EditWait {
    /// Ohne Katalog-Antwort (noch kein Auftrag).
    None,
    Waiting(u64),
    Loaded(Option<Box<EditRow>>),
}

/// Wohin der Fokus beim Schliessen geht (`Library.tsx:312-324`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenedFrom {
    /// Knopf `image-loupe-{id}` bzw. Doppelklick in der Liste.
    Button,
    /// Befehl (Enter, Menue) von der Kachel bzw. Zeile.
    Key,
    /// Doppelklick auf eine Kachel.
    Tile,
}

/// Zustand der offenen Lupe.
pub struct LoupeView {
    pub state: LoupeState,
    pub opened_from: OpenedFrom,
    /// Generation des aktuellen Bildes (je Bildwechsel neu).
    pub generation: u64,
    pub row: Option<ImageRow>,
    pub reach: Reach,
    pub instant: Option<Instant>,
    /// Live-Bild im Platz `CURRENT_SLOT` gerendert.
    pub live: bool,
    /// Proxy im Platz installiert.
    pub installed: bool,
    pub proxy: Option<Arc<Rgb16Image>>,
    pub meta: Option<RawMeta>,
    pub noise: Option<NoiseModel>,
    pub edit: EditWait,
    /// Decode-Fehler (Detail aus `lumen-raw`).
    pub failed: Option<String>,
    /// Edit-Stand des letzten Renders.
    pub rendered: Option<ImageEditState>,
    /// Seit wann das Bild gezeigt wird (Auffrischen nach 2 s).
    pub since: Millis,
    /// Auffrischen schon beauftragt.
    pub refreshed: bool,
    /// Fokus beim ersten Frame auf `loupe-close`.
    pub focus_close: bool,
    /// Ein Decode laeuft (Platzhaltertext).
    pub decoding: bool,
    /// Summe des laufenden Touchpad-Wischers und Zeit des letzten Ereignisses.
    pub swipe: ([f32; 2], f64),
}

impl LoupeView {
    pub fn new(state: LoupeState, opened_from: OpenedFrom, generation: u64, now: Millis) -> Self {
        LoupeView {
            state,
            opened_from,
            generation,
            row: None,
            reach: Reach::Unknown,
            instant: None,
            live: false,
            installed: false,
            proxy: None,
            meta: None,
            noise: None,
            edit: EditWait::None,
            failed: None,
            rendered: None,
            since: now,
            refreshed: false,
            focus_close: true,
            decoding: false,
            swipe: ([0.0, 0.0], 0.0),
        }
    }

    /// Alles, was am Bild haengt, fuer ein neues Bild zuruecksetzen.
    pub fn reset_image(&mut self, generation: u64, now: Millis) {
        self.generation = generation;
        self.row = None;
        self.reach = Reach::Unknown;
        self.instant = None;
        self.live = false;
        self.installed = false;
        self.proxy = None;
        self.meta = None;
        self.noise = None;
        self.edit = EditWait::None;
        self.failed = None;
        self.rendered = None;
        self.since = now;
        self.refreshed = false;
        self.decoding = false;
    }

    /// Dateiname des aktuellen Bildes (leer, solange die Zeile fehlt).
    pub fn file_name(&self) -> String {
        self.row
            .as_ref()
            .map(|r| r.file_name.clone())
            .unwrap_or_default()
    }

    /// Edit-Stand fuer das Live-Bild (Spec „Bildfläche und Quellen“ 5):
    /// Katalog-Edit, sonst `default_edit_state`; Begleitdatei neuer/defekt/
    /// fremd = Standard. `None`, solange Zeile oder Katalog-Antwort fehlen.
    pub fn edit_state(&self) -> Option<ImageEditState> {
        let row = self.row.as_ref()?;
        let EditWait::Loaded(edit) = &self.edit else {
            return None;
        };
        let fremd = matches!(
            row.sidecar_state,
            SidecarState::Newer
                | SidecarState::Corrupt
                | SidecarState::Unreadable
                | SidecarState::Mismatch
        );
        if !fremd && let Some(e) = edit {
            return Some(e.state.clone());
        }
        let is_raw = row.format.as_deref().is_some_and(|f| f.starts_with("raw:"));
        Some(default_edit_state(
            is_raw,
            row.make.as_deref(),
            row.model.as_deref(),
            row.focal_len.map(f64::from),
        ))
    }

    /// Edit-Hash der Katalog-Zeile (`None` = unbearbeitet).
    pub fn catalog_edit_hash(&self) -> Option<[u8; 32]> {
        match &self.edit {
            EditWait::Loaded(Some(e)) => Some(e.edit_hash),
            _ => self.row.as_ref().and_then(|r| r.edit_hash),
        }
    }

    /// `loupe-stale`: nur fuer ein entwickeltes Vorschaubild eines anderen
    /// Edit-Hashes, nie fuer eingebettete Kamera-Vorschauen und nie nach dem
    /// Live-Bild.
    pub fn stale(&self) -> bool {
        if self.live {
            return false;
        }
        let Some(i) = &self.instant else {
            return false;
        };
        i.kind == Some(ThumbKind::Developed) && i.edit_hash != self.catalog_edit_hash()
    }
}

/// N6-Abzeichentext der Begleitdatei (`loupe-sidecar`, wie
/// `library::tile::badges`); `None` ohne Abzeichen.
pub fn sidecar_text(s: SidecarState) -> Option<&'static str> {
    match s {
        SidecarState::Newer => Some(strings::BADGE_SIDECAR_NEWER),
        SidecarState::Corrupt | SidecarState::Unreadable => Some(strings::BADGE_SIDECAR_UNREADABLE),
        SidecarState::Mismatch => Some(strings::BADGE_SIDECAR_MISMATCH),
        _ => None,
    }
}

/// Doppeltes Ansagen gleichen Textes (Spec „Ansage-Region“): bei gleichem
/// Text wie zuvor abwechselnd ein geschuetztes Leerzeichen anhaengen.
pub fn repeat_announcement(prev: &str, text: String) -> String {
    const NBSP: char = '\u{a0}';
    let ohne = prev.strip_suffix(NBSP).unwrap_or(prev);
    if text.is_empty() || ohne != text {
        return text;
    }
    if prev.ends_with(NBSP) {
        text
    } else {
        format!("{text}{NBSP}")
    }
}

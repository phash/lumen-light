//! Lupe der Bibliothek (N7, Spec „Lupe“): Vollbild-Dialog ueber der
//! Bibliothek mit Sofortbild aus dem Vorschaubild-Cache, live entwickeltem
//! Bild aus einem eigenen Render-Platz, Blaettern, Bewertungsleiste und den
//! Fokusregeln von `Loupe.tsx`/`Library.tsx`.
//!
//! - `open`: Decode auf `lumen-loupe-open` (`LoupeOpenPort`).
//! - `prep`: Hochladen auf `lumen-loupe-prep` (`LoupePrepJob`).
//! - `prefetch`: Fenster, Vorab-Entwickeln der Nachbarn (Regeln, Konstanten).
//! - `ui`: Zeichnen (nur Zeichnen, Aktionen gehen an `logic()` zurueck).
//! - `zoom`: nativer 1:1-Zoom (Lage, Kachel-Schluessel, Zustand; Task 6).
//! - `compare`: Vergleich zweier Bilder mit denselben Bildquellen (Task 7).
//! - `app`, `compare_app`: Verdrahtung in `LumenApp` (Teilmodule von `app`).
//!
//! Die reine Zustandslogik (Blaettern, verlorenes Bild, Auto-Weiter) liegt
//! in `lumen_core::library::loupe`.

pub mod compare;
pub mod open;
pub mod prefetch;
pub mod prep;
pub mod sharpness;
pub mod ui;
pub mod zoom;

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
pub use prefetch::{HEAVY_RENDER_MS, NEIGHBOR_SLOTS, PREFETCH_IDLE_MS};
pub use prep::{LoupePrep, LoupePrepJob};
pub use sharpness::{SharpFail, SharpnessView};

/// Anforderung an die Lupe aus `ui()` bzw. `dispatch` (Menue, Tasten,
/// Kachel, Leiste). `logic()` (`tick_loupe`) fuehrt sie aus: Plaetze
/// freigeben, Editor-GPU freigeben, Decode und Lesezugriffe starten
/// (N3-Regel „Arbeit nur in `logic()`“, wie `request_open` in N6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoupeReq {
    /// Lupen-Befehl aus `dispatch` (`builtin.library.loupe_open`,
    /// `builtin.loupe.*`, Auto-Weiter).
    Command(&'static str),
    /// Aktion aus dem Lupen-Frame.
    Action(ui::LoupeAction),
    /// Kachel- bzw. Zeilenaktion „Lupe“; `true` = Doppelklick.
    Tile(lumen_catalog::ImageId, bool),
    /// Wechsel in den Editor (`set_view`): offene Lupe bzw. offenen
    /// Vergleich schliessen (ohne Fokus-Rueckgabe), GPU-Mittel des Editors
    /// neu aufbauen.
    EnterEditor,
    /// `builtin.library.compare_open` (Task 7): Vergleich oeffnen bzw. ohne
    /// Paar ansagen.
    CompareOpen(compare::CompareTrigger),
    /// Aktion aus dem Vergleichs-Frame.
    CompareAction(crate::ui::library_compare::CompareAction),
    /// `builtin.view.loupe_1to1` (Task 15, Manuel O4 = a): Autosave
    /// flushen, Lupe am Bild des Editors sofort 1:1 am sichtbaren Ausschnitt
    /// oeffnen; Schliessen kehrt in den Editor zurueck.
    FromEditor,
    /// Reiter bzw. Menue „Bibliothek“/„Marketplace“ bei offener Lupe oder
    /// offenem Vergleich (N11 Task 7): erst schliessen, dann die Ansicht
    /// wechseln (`leave_overlay_for`).
    LeaveFor(crate::view::View),
}

/// Platz des aktuellen Bildes; die Nachbarn liegen in `NEIGHBOR_SLOTS`,
/// beim Blaettern tauscht `Renderer::swap_slots` die Plaetze.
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
    /// „In der Lupe 1:1 prüfen“ im Editor (Task 15): Schliessen kehrt in
    /// den Editor zurueck (GPU-Neuaufbau, Fokus auf den Viewport), nicht in
    /// die Bibliothek.
    Editor,
}

/// Ein Bild des Lupen-Fensters {aktuell, naechster, voriger} (Spec „Vorab
/// laden und vorab entwickeln“): Zeile, Sofortbild, Decode-Stufen, CPU-Proxy,
/// Vollbild, Rauschmodell, Edit-Stand und Render-Platz.
pub struct LoupeImage {
    /// Katalog-ID.
    pub id: i64,
    /// Generation, mit der das Bild ins Fenster kam (eindeutig je Eintrag):
    /// Decode-Ereignisse zaehlen ab dieser Generation, Upload-Ergebnisse nur
    /// mit genau ihr.
    pub generation: u64,
    /// Render-Platz: aktuelles Bild immer `CURRENT_SLOT`, Nachbarn
    /// `Loupe(1)`/`Loupe(2)`.
    pub slot: RenderSlot,
    pub row: Option<ImageRow>,
    pub reach: Reach,
    pub instant: Option<Instant>,
    /// Ausgabe des Platzes gilt (entwickeltes Bild).
    pub live: bool,
    /// Quelle im Platz hochgeladen.
    pub installed: bool,
    /// Upload auf `lumen-loupe-prep` unterwegs.
    pub uploading: bool,
    /// CPU-Proxy (bleibt, auch wenn die GPU-Quelle frei ist).
    pub proxy: Option<Arc<Rgb16Image>>,
    /// Voller Decode; nur aktuelles Bild und Nachbar in Blaetterrichtung
    /// behalten ihn (Spec „Speicherbudget“).
    pub full: Option<Arc<Rgb16Image>>,
    /// `Full` kam an (auch wenn er schon wieder verworfen ist).
    pub full_seen: bool,
    pub meta: Option<RawMeta>,
    pub noise: Option<NoiseModel>,
    /// Rauschmodell aus dem vollen Decode (ersetzt das Proxy-Modell).
    pub noise_full: bool,
    pub edit: EditWait,
    /// Decode-Fehler (Detail aus `lumen-raw`).
    pub failed: Option<String>,
    /// Edit-Stand des letzten Renders.
    pub rendered: Option<ImageEditState>,
    /// Der letzte Render nutzte das volle Rauschmodell.
    pub rendered_full_noise: bool,
    /// Ein Decode laeuft (Platzhaltertext).
    pub decoding: bool,
    /// GPU-Upload oder Render scheiterte (z. B. Grafikspeicher): kein neuer
    /// Versuch und kein Warten mehr, bis ein neuer Proxy kommt; das Bild
    /// bleibt beim Sofortbild bzw. Platzhalter.
    pub gpu_failed: bool,
    /// Schaerfemessung und Overlay des Platzes (Task 7c).
    pub sharp: sharpness::Sharpness,
    /// Stand des Editors (Task 15, Lupe aus dem Editor): gilt vor dem
    /// Katalog-Edit, auch solange dessen Upsert unbestaetigt bzw. abgelehnt
    /// ist (Warteschlange, `lost_own`); nur fuer das Bild der
    /// Editor-Sitzung.
    pub own: Option<ImageEditState>,
}

impl LoupeImage {
    pub fn new(id: i64, generation: u64, slot: RenderSlot) -> Self {
        LoupeImage {
            id,
            generation,
            slot,
            row: None,
            reach: Reach::Unknown,
            instant: None,
            live: false,
            installed: false,
            uploading: false,
            proxy: None,
            full: None,
            full_seen: false,
            meta: None,
            noise: None,
            noise_full: false,
            edit: EditWait::None,
            failed: None,
            rendered: None,
            rendered_full_noise: false,
            decoding: false,
            gpu_failed: false,
            sharp: sharpness::Sharpness::default(),
            own: None,
        }
    }

    /// Dateiname (leer, solange die Zeile fehlt).
    pub fn file_name(&self) -> String {
        self.row
            .as_ref()
            .map(|r| r.file_name.clone())
            .unwrap_or_default()
    }

    /// Edit-Stand fuer das Live-Bild (Spec „Bildfläche und Quellen“ 5):
    /// Stand des Editors (`own`, Task 15), sonst Katalog-Edit, sonst
    /// `default_edit_state`; Begleitdatei neuer/defekt/
    /// fremd = Standard. `None`, solange Zeile oder Katalog-Antwort fehlen.
    pub fn edit_state(&self) -> Option<ImageEditState> {
        let row = self.row.as_ref()?;
        // Aus dem Editor geoeffnet: der Stand des Editors (Task 15).
        if let Some(own) = &self.own {
            return Some(own.clone());
        }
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

/// Zustand der offenen Lupe. Die Felder des aktuellen Bildes liegen in
/// `img` und sind ueber `Deref` direkt lesbar (`v.live`, `v.instant` …);
/// die Nachbarn in `neighbors` (Platz `Loupe(1)` bzw. `Loupe(2)`).
pub struct LoupeView {
    pub state: LoupeState,
    pub opened_from: OpenedFrom,
    /// Aktuelles Bild (Platz `CURRENT_SLOT`).
    pub img: LoupeImage,
    /// Nachbarn in den Plaetzen `Loupe(1)` (Index 0) und `Loupe(2)`.
    pub neighbors: [Option<LoupeImage>; 2],
    /// Vorab-Entwickeln aus (Grafikspeicher voll, nur noch das aktuelle
    /// Bild).
    pub prefetch_off: bool,
    /// Seit wann das aktuelle Bild gezeigt wird (Auffrischen nach 2 s).
    pub since: Millis,
    /// Auffrischen schon beauftragt.
    pub refreshed: bool,
    /// Fokus beim ersten Frame auf `loupe-close`.
    pub focus_close: bool,
    /// Eigene Liste aus genau dem Bild des Editors (Task 15: das Bild steht
    /// nicht im Ergebnis der Bibliothek); folgt der Bibliothek nicht.
    pub fixed_list: bool,
    /// Summe des laufenden Touchpad-Wischers und Zeit des letzten Ereignisses.
    pub swipe: ([f32; 2], f64),
    /// 1:1-Zoom des aktuellen Bildes (Task 6); der Anker liegt in
    /// `state.zoom`.
    pub zoom: zoom::ZoomView,
    /// Schaerfe-Overlay der Zoom-Kachel (Task 7c).
    pub zoom_sharp: sharpness::ZoomSharpness,
}

impl std::ops::Deref for LoupeView {
    type Target = LoupeImage;

    fn deref(&self) -> &LoupeImage {
        &self.img
    }
}

impl std::ops::DerefMut for LoupeView {
    fn deref_mut(&mut self) -> &mut LoupeImage {
        &mut self.img
    }
}

impl LoupeView {
    pub fn new(state: LoupeState, opened_from: OpenedFrom, generation: u64, now: Millis) -> Self {
        let id = state.current;
        LoupeView {
            state,
            opened_from,
            img: LoupeImage::new(id, generation, CURRENT_SLOT),
            neighbors: [None, None],
            prefetch_off: false,
            since: now,
            refreshed: false,
            focus_close: true,
            fixed_list: false,
            swipe: ([0.0, 0.0], 0.0),
            zoom: zoom::ZoomView::default(),
            zoom_sharp: sharpness::ZoomSharpness::default(),
        }
    }

    /// Alle Bilder des Fensters (aktuell zuerst).
    pub fn images(&self) -> impl Iterator<Item = &LoupeImage> {
        std::iter::once(&self.img).chain(self.neighbors.iter().flatten())
    }

    /// Alle Bilder des Fensters, veraenderlich.
    pub fn images_mut(&mut self) -> impl Iterator<Item = &mut LoupeImage> {
        std::iter::once(&mut self.img).chain(self.neighbors.iter_mut().flatten())
    }

    /// Bild des Fensters mit dieser ID.
    pub fn image(&self, id: i64) -> Option<&LoupeImage> {
        self.images().find(|i| i.id == id)
    }

    /// Bild des Fensters mit dieser ID, veraenderlich.
    pub fn image_mut(&mut self, id: i64) -> Option<&mut LoupeImage> {
        self.images_mut().find(|i| i.id == id)
    }

    /// Render-Platz des Bildes (Tests).
    pub fn slot_of(&self, id: i64) -> Option<RenderSlot> {
        self.image(id).map(|i| i.slot)
    }

    /// IDs der Bilder, deren `Full` gerade behalten wird (Tests, Budget).
    pub fn kept_full(&self) -> Vec<i64> {
        self.images()
            .filter(|i| i.full.is_some())
            .map(|i| i.id)
            .collect()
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

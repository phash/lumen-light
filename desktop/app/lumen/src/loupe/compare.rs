//! Zustand des Vergleichs zweier Bilder (Spec N7 „Vergleich“). Die Bilder
//! nutzen die Bildquellen der Lupe (Sofortbild, Decode auf
//! `lumen-loupe-open`, Upload auf `lumen-loupe-prep`, Live-Bild in
//! Proxy-Ausgabegroesse), aber ohne Nachbarn und ohne Zoom: das linke bzw.
//! obere Bild liegt immer im Platz `Loupe(0)`, das rechte bzw. untere in
//! `Loupe(1)`. Ein spaeteres Overlay je Bild (Schaerfe, Task 7b/7c) haengt
//! sich an diesen festen Platz.

use lumen_catalog::ImageId;

use super::LoupeImage;
use crate::render::RenderSlot;

/// Feste Plaetze der beiden Vergleichsbilder (Anzeige-Reihenfolge).
pub const COMPARE_SLOTS: [RenderSlot; 2] = [RenderSlot::Loupe(0), RenderSlot::Loupe(1)];

/// Wer den Vergleich ausgeloest hat (fuer die Fokus-Rueckgabe).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareTrigger {
    /// Knopf `compare-open` der Auswahlleiste.
    Button,
    /// Befehl (Taste C, Menue, Plugin): Fokus zurueck auf das aktive Bild.
    Command,
}

/// Wohin der Fokus beim Schliessen geht (`Modal.tsx`: zum Ausloeser).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareReturn {
    /// Knopf `compare-open`.
    OpenButton,
    /// Kachel bzw. Zeile des Bildes, das beim Oeffnen aktiv war.
    Image(ImageId),
    /// Kein Ziel (leere Liste).
    Nothing,
}

/// Offener Vergleich.
pub struct CompareView {
    /// Links/oben (`Loupe(0)`) und rechts/unten (`Loupe(1)`).
    pub images: [LoupeImage; 2],
    pub ret: CompareReturn,
    /// Fokus beim ersten Frame auf `compare-close`.
    pub focus_close: bool,
}

impl CompareView {
    /// IDs in Anzeige-Reihenfolge.
    pub fn ids(&self) -> [i64; 2] {
        [self.images[0].id, self.images[1].id]
    }

    /// Bild mit dieser ID.
    pub fn image(&self, id: i64) -> Option<&LoupeImage> {
        self.images.iter().find(|i| i.id == id)
    }

    /// Bild mit dieser ID, veraenderlich.
    pub fn image_mut(&mut self, id: i64) -> Option<&mut LoupeImage> {
        self.images.iter_mut().find(|i| i.id == id)
    }
}

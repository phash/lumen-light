//! `LUMEN_DIAG=frames` (Spec „F9 und Leistung in der App“, Plan Task 20).
//!
//! Misst im laufenden Fenster: `preview_ms` (vom Oeffnen bis das erste Bild
//! gezeichnet ist: eingebettete Vorschau, bei Bildern ohne Vorschau der
//! Proxy) und `editable_ms` (bis `Editable`), beide ab dem Aufruf des
//! Oeffnens. Danach 200 Frames mit `combo-pv2` + Dynamik 0.3 + HSL aus
//! `hsl-mix` + Kurve aus `curve-s` (wie das Frame-Set von `lumen-bench`),
//! jeder Frame mit kleinem Belichtungs-Wechsel (dirty), die letzten 50 mit
//! Drag-Proxy, ueber den normalen `logic()`-Weg. N4 (Plan Task 18): danach
//! `FRAME_EDIT` (`lumen_gpu::frame_sets::frame_edit`: Linse aus dem Profil,
//! ein Verlauf, ein Radial) ueber die Editor-Aktionen der App, Messfenster
//! geleert, 100 volle Frames mit demselben Belichtungs-Wechsel ->
//! `edit_p95_ms`; `core_p95_ms`/`drag_p95_ms` sind der Stand vor dem
//! Wechsel (nur N3-Set). `ui_cpu` = `logic()` +
//! `ui()` ohne Render-Submit. Ergebnis `lumen-diag.json` im aktuellen
//! Ordner, danach normales Beenden. Die Diagnose schreibt nie eine
//! Begleitdatei (ihre Einstellungen sind kuenstlich).

use std::path::PathBuf;
use std::time::Duration;

use lumen_core::adjustments::Adjustments;
use lumen_core::mask::MaskInstance;
use lumen_gpu::{DevelopParams, Geometry};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::clock::Millis;

/// Dateiname der Ausgabe im aktuellen Ordner.
pub const FILE_NAME: &str = "lumen-diag.json";
/// Umgebungsvariable und Wert des Modus.
pub const ENV_DIAG: &str = "LUMEN_DIAG";
pub const MODE_FRAMES: &str = "frames";
/// Gemessene Frames insgesamt, davon die letzten mit Drag-Proxy.
pub const FRAMES: u32 = 200;
pub const DRAG_FRAMES: u32 = 50;
/// Volle Frames mit `FRAME_EDIT` nach dem N3-Set (Fenster 30 plus Ring).
pub const EDIT_FRAMES: u32 = 100;
/// Belichtungs-Wechsel je Frame (macht jeden Frame dirty).
pub const EXPOSURE_DELTA: f64 = 0.001;

/// Abnahmegrenzen (Spec „Leistung“, F8/F9).
pub const PREVIEW_MS_LIMIT: u64 = 150;
pub const EDITABLE_MS_LIMIT: u64 = 1_250;
pub const UI_CPU_MS_LIMIT: f64 = 2.0;
pub const CORE_P95_MS_LIMIT: f64 = 8.0;
/// `edit_p95` (Manuel E2 = A): 8 ms + 10 %.
pub const EDIT_P95_MS_LIMIT: f64 = 8.8;

const SETS_JSON: &str = include_str!("../../../../tests-fixtures/goldens/sets.json");

/// Eintrag des Golden-Sets `id` aus `sets.json` (roh, mit `edit` seit N4).
pub fn set_value(id: &str) -> Result<Value, String> {
    let sets: Value = serde_json::from_str(SETS_JSON).map_err(|e| e.to_string())?;
    sets.as_array()
        .and_then(|a| a.iter().find(|s| s["id"] == id))
        .cloned()
        .ok_or_else(|| format!("Set {id} fehlt in sets.json"))
}

/// Einstellungen des Golden-Sets `id` aus `sets.json` (wie `lumen-bench`).
pub fn set_adjustments(id: &str) -> Result<Adjustments, String> {
    let s = set_value(id)?;
    serde_json::from_value(s["adjustments"].clone()).map_err(|e| format!("{id}: {e}"))
}

/// Frame-Set: `combo-pv2` + Dynamik 0.3 + HSL aus `hsl-mix` + Kurve aus
/// `curve-s` (gleich `lumen-bench` `frame_adjustments`).
pub fn frame_adjustments() -> Result<Adjustments, String> {
    let mut a = set_adjustments("combo-pv2")?;
    a.vibrance = 0.3;
    a.hsl = set_adjustments("hsl-mix")?.hsl;
    a.tone_curve = set_adjustments("curve-s")?.tone_curve;
    Ok(a)
}

/// Geometrie und Masken von `FRAME_EDIT` auf dem Frame-Set (gleich
/// `lumen-bench`); die App setzt sie ueber ihre Editor-Aktionen.
pub fn frame_edit_parts() -> Result<(Geometry, Vec<MaskInstance>), String> {
    let p =
        lumen_gpu::frame_sets::frame_edit(DevelopParams::from_adjustments(&frame_adjustments()?));
    Ok((p.geometry, p.masks))
}

/// Diagnosemodus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagMode {
    /// Ziel von `lumen-diag.json`.
    pub out: PathBuf,
}

impl DiagMode {
    /// `LUMEN_DIAG=frames`; andere Werte schalten nichts ein.
    pub fn from_env() -> Option<DiagMode> {
        Self::from_value(std::env::var(ENV_DIAG).ok().as_deref())
    }

    pub fn from_value(v: Option<&str>) -> Option<DiagMode> {
        (v.map(str::trim) == Some(MODE_FRAMES)).then(|| DiagMode {
            out: PathBuf::from(FILE_NAME),
        })
    }
}

/// Inhalt von `lumen-diag.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiagJson {
    /// Das Geraet hat Zeitstempel (`TIMESTAMP_QUERY`).
    pub timestamps: bool,
    pub core_p95_ms: Option<f64>,
    pub drag_p95_ms: Option<f64>,
    pub ui_cpu_p95_ms: Option<f64>,
    pub preview_ms: Option<u64>,
    pub editable_ms: Option<u64>,
    /// p95 der vollen Frames mit `FRAME_EDIT` (N4, Gate < 8,8 ms).
    #[serde(default)]
    pub edit_p95_ms: Option<f64>,
    pub adapter: String,
    pub device_type: String,
    /// Gerenderte Mess-Frames.
    pub frames: u32,
}

/// Verfehlte Abnahmegrenzen (`preview_ms` < 150, `editable_ms` <= 1 250,
/// `ui_cpu_p95_ms` <= 2, `core_p95_ms` < 8, `edit_p95_ms` < 8,8); ein
/// fehlender Wert ist auch ein Befund. Leer = alles eingehalten.
pub fn check(j: &DiagJson) -> Vec<String> {
    let mut f = Vec::new();
    match j.preview_ms {
        Some(v) if v < PREVIEW_MS_LIMIT => {}
        Some(v) => f.push(format!("preview_ms {v} nicht < {PREVIEW_MS_LIMIT}")),
        None => f.push("preview_ms fehlt".to_owned()),
    }
    match j.editable_ms {
        Some(v) if v <= EDITABLE_MS_LIMIT => {}
        Some(v) => f.push(format!("editable_ms {v} nicht <= {EDITABLE_MS_LIMIT}")),
        None => f.push("editable_ms fehlt".to_owned()),
    }
    match j.ui_cpu_p95_ms {
        Some(v) if v <= UI_CPU_MS_LIMIT => {}
        Some(v) => f.push(format!("ui_cpu_p95_ms {v:.3} nicht <= {UI_CPU_MS_LIMIT}")),
        None => f.push("ui_cpu_p95_ms fehlt".to_owned()),
    }
    match j.core_p95_ms {
        Some(v) if v < CORE_P95_MS_LIMIT => {}
        Some(v) => f.push(format!("core_p95_ms {v:.3} nicht < {CORE_P95_MS_LIMIT}")),
        None => f.push(format!("core_p95_ms fehlt (timestamps: {})", j.timestamps)),
    }
    match j.edit_p95_ms {
        Some(v) if v < EDIT_P95_MS_LIMIT => {}
        Some(v) => f.push(format!("edit_p95_ms {v:.3} nicht < {EDIT_P95_MS_LIMIT:.1}")),
        None => f.push(format!("edit_p95_ms fehlt (timestamps: {})", j.timestamps)),
    }
    f
}

/// p95 (naechster Rang) in Millisekunden; `None` ohne Werte.
pub fn p95_ms(werte: &[Duration]) -> Option<f64> {
    if werte.is_empty() {
        return None;
    }
    let mut v: Vec<Duration> = werte.to_vec();
    v.sort();
    let rang = (v.len() * 95).div_ceil(100).max(1);
    Some(v[rang - 1].as_secs_f64() * 1_000.0)
}

/// Diagnosezaehler der Lupe (N7 Task 5; `LUMEN_DIAG=loupe` schreibt sie ab
/// Task 16 nach `lumen-diag.json`). Laufen immer mit, auch ohne Diagnose.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LoupeCounters {
    /// Wie oft ein Grafikspeicher-Fehler beim Vorab-Entwickeln das
    /// Vorab-Entwickeln abschaltete (Spec „Vorab laden …“, kein Banner).
    pub prefetch_disabled_oom: u64,
    /// Grafikspeicher-Fehler beim Hochladen oder Entwickeln eines
    /// angezeigten Bildes (aktuelles Lupenbild oder Vergleichsbild).
    pub shown_oom: u64,
    /// Wie oft das `Full` der ruhenden Editor-Sitzung an `lumen-loupe-open`
    /// ging statt eines Decodes (Fix-Runde 1 Task 16).
    pub session_full_provided: u64,
    /// Wie oft das abgegebene `Full` der Sitzung beim Zurueckwechseln noch
    /// bei der Lupe lag und zurueckging (Ruling A, Fix-Runde 2).
    pub session_full_restored: u64,
    /// `malloc_trim` nach Lupe/Vergleich zu (Ruling B, Fix-Runde 2).
    pub heap_trims: u64,
}

/// Zaehler der Katalog-Edits (N7 Task 10). Laufen immer mit.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EditCounters {
    /// `upsert_edit` mit veralteter Revision abgelehnt (`EditConflict`);
    /// die Konfliktbehandlung im Editor kommt mit Task 14.
    pub conflicts: u64,
    /// `upsert_edit` vom Writer nicht geschrieben (`EditFailed`).
    pub failures: u64,
}

/// Hoechstens so viele Messzeiten haelt `SharpnessDiag` (die juengsten).
pub const SHARPNESS_DIAG_MAX: usize = 64;

/// Diagnose der Schaerfemessung (N7 Task 7c): `sharpness_ms` je gemessenem
/// Bild (CPU-Zeit von `lumen_gpu::sharpness::measure` auf `Full`), in
/// Reihenfolge der Ergebnisse. Die Ausgabe in `LUMEN_DIAG=loupe` baut
/// Task 16. Laeuft immer mit, auch ohne Diagnose.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SharpnessDiag {
    /// (Katalog-ID, ms) je Messung, hoechstens `SHARPNESS_DIAG_MAX`.
    pub sharpness_ms: Vec<(i64, f64)>,
}

impl SharpnessDiag {
    /// Eine Messung merken (aelteste faellt bei vollem Puffer weg).
    pub fn push(&mut self, id: i64, ms: f64) {
        if self.sharpness_ms.len() >= SHARPNESS_DIAG_MAX {
            self.sharpness_ms.remove(0);
        }
        self.sharpness_ms.push((id, ms));
    }
}

/// Fenster fuer `interactive_p95` des GPU-Schedulers (N6 Task 20): GPU-
/// Zeiten der letzten Editor-Frames.
pub const INTERACTIVE_FRAMES: usize = 120;

/// Gleitendes Fenster der GPU-Zeiten (ms) der letzten
/// `INTERACTIVE_FRAMES` Editor-Frames; p95 nach naechstem Rang.
#[derive(Debug, Default, Clone)]
pub struct InteractiveWindow {
    werte: std::collections::VecDeque<f64>,
}

impl InteractiveWindow {
    /// Nimmt einen Messwert auf; nicht endliche oder negative fallen weg.
    pub fn push(&mut self, ms: f64) {
        if !ms.is_finite() || ms < 0.0 {
            return;
        }
        if self.werte.len() >= INTERACTIVE_FRAMES {
            self.werte.pop_front();
        }
        self.werte.push_back(ms);
    }

    /// p95 (naechster Rang); 0 ohne Werte.
    pub fn p95(&self) -> f64 {
        let werte: Vec<Duration> = self
            .werte
            .iter()
            .map(|v| Duration::from_secs_f64(v / 1_000.0))
            .collect();
        p95_ms(&werte).unwrap_or(0.0)
    }

    pub fn len(&self) -> usize {
        self.werte.len()
    }

    pub fn is_empty(&self) -> bool {
        self.werte.is_empty()
    }
}

/// Ein Mess-Frame: Belichtung setzen, Drag an/aus.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameStep {
    /// Erster Frame: vorher das ganze Frame-Set anwenden.
    pub apply_set: bool,
    /// Erster Frame nach dem N3-Set: Zeiten merken, Messfenster leeren,
    /// `FRAME_EDIT` (Geometrie und Masken) anwenden.
    pub apply_edit: bool,
    pub exposure: f64,
    pub drag: bool,
}

/// Lauf der Diagnose in der App.
#[derive(Debug)]
pub struct DiagRun {
    pub mode: DiagMode,
    base: Option<Adjustments>,
    opened_at: Option<Millis>,
    pub preview_ms: Option<u64>,
    pub editable_ms: Option<u64>,
    frames: u32,
    cpu: Vec<Duration>,
    /// Zeiten am Ende des N3-Sets (vor `FRAME_EDIT`).
    n3: Option<crate::render::FrameTimings>,
    finished: bool,
}

impl DiagRun {
    pub fn new(mode: DiagMode) -> DiagRun {
        DiagRun {
            mode,
            base: None,
            opened_at: None,
            preview_ms: None,
            editable_ms: None,
            frames: 0,
            cpu: Vec::new(),
            n3: None,
            finished: false,
        }
    }

    /// Gemessen wird das erste geoeffnete Bild.
    pub fn on_open(&mut self, now: Millis) {
        if self.opened_at.is_none() {
            self.opened_at = Some(now);
        }
    }

    pub fn on_painted(&mut self, now: Millis) {
        if self.preview_ms.is_none()
            && let Some(t) = self.opened_at
        {
            self.preview_ms = Some(now.saturating_sub(t));
        }
    }

    pub fn on_editable(&mut self, now: Millis) {
        if self.editable_ms.is_none()
            && let Some(t) = self.opened_at
        {
            self.editable_ms = Some(now.saturating_sub(t));
        }
    }

    /// Naechster Mess-Frame; `None`, wenn alle gerendert sind.
    pub fn next_frame(&mut self) -> Result<Option<FrameStep>, String> {
        if self.frames >= FRAMES + EDIT_FRAMES {
            return Ok(None);
        }
        let apply_set = self.base.is_none();
        if apply_set {
            self.base = Some(frame_adjustments()?);
        }
        let e0 = self.base.as_ref().map_or(0.0, |a| a.exposure);
        let i = self.frames;
        self.frames += 1;
        Ok(Some(FrameStep {
            apply_set,
            apply_edit: i == FRAMES,
            exposure: if i.is_multiple_of(2) {
                e0 + EXPOSURE_DELTA
            } else {
                e0
            },
            drag: (FRAMES - DRAG_FRAMES..FRAMES).contains(&i),
        }))
    }

    /// Frame-Set des ersten Frames.
    pub fn frame_set(&self) -> Option<&Adjustments> {
        self.base.as_ref()
    }

    /// Alle Mess-Frames sind ausgegeben.
    pub fn frames_done(&self) -> bool {
        self.frames >= FRAMES + EDIT_FRAMES
    }

    /// Zeiten am Ende des N3-Sets merken (vor dem Leeren der Fenster).
    pub fn record_n3(&mut self, t: crate::render::FrameTimings) {
        self.n3 = Some(t);
    }

    pub fn frames(&self) -> u32 {
        self.frames
    }

    pub fn record_cpu(&mut self, d: Duration) {
        self.cpu.push(d);
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Ergebnis; danach gilt der Lauf als beendet.
    pub fn finish(
        &mut self,
        timings: crate::render::FrameTimings,
        adapter: &lumen_gpu::AdapterSummary,
    ) -> DiagJson {
        self.finished = true;
        // Ohne zweite Phase (Abbruch vorher) sind die Zeiten das N3-Set.
        let (n3, edit) = match self.n3 {
            Some(n3) => (n3, timings.core_p95_ms),
            None => (timings, None),
        };
        DiagJson {
            timestamps: timings.timestamps,
            core_p95_ms: n3.core_p95_ms,
            drag_p95_ms: n3.drag_p95_ms,
            ui_cpu_p95_ms: p95_ms(&self.cpu),
            preview_ms: self.preview_ms,
            editable_ms: self.editable_ms,
            edit_p95_ms: edit,
            adapter: adapter.name.clone(),
            device_type: format!("{:?}", adapter.device_type),
            frames: self.frames,
        }
    }
}

// ------------------------------------------------- LUMEN_DIAG=library (N6)

/// Wert von `LUMEN_DIAG` fuer die Bibliotheks-Messung (N6 Task 21).
pub const MODE_LIBRARY: &str = "library";
/// Phase der Bibliotheks-Messung (`open5k|open10k|grid|cold|empty`).
pub const ENV_DIAG_PHASE: &str = "LUMEN_DIAG_PHASE";
/// Unix-ms kurz vor dem Start des Prozesses (setzt `lumen-bench`), fuer
/// `app_start_ms` (G1c); fehlt sie, zaehlt der Beginn von `main`.
pub const ENV_DIAG_SPAWN_MS: &str = "LUMEN_DIAG_SPAWN_MS";

/// Phase von `LUMEN_DIAG=library` (Plan N6 Task 21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryPhase {
    /// G1/G1c: Katalog mit 5 000 Bildern und warmem Cache oeffnen.
    Open5k,
    /// G1b: dasselbe mit 10 000 Bildern.
    Open10k,
    /// G2/G2b/G3b/G10: 10 000 Bilder, skriptgesteuert durchscrollen.
    Grid,
    /// G3: Kacheln ohne Cache-Eintrag bis zur eingebetteten Vorschau.
    Cold,
    /// G10: leere App (RSS-Basis).
    Empty,
}

impl LibraryPhase {
    pub const ALL: [LibraryPhase; 5] = [
        LibraryPhase::Open5k,
        LibraryPhase::Open10k,
        LibraryPhase::Grid,
        LibraryPhase::Cold,
        LibraryPhase::Empty,
    ];

    pub fn name(self) -> &'static str {
        match self {
            LibraryPhase::Open5k => "open5k",
            LibraryPhase::Open10k => "open10k",
            LibraryPhase::Grid => "grid",
            LibraryPhase::Cold => "cold",
            LibraryPhase::Empty => "empty",
        }
    }

    /// Fehlertext nennt alle erlaubten Phasen.
    pub fn parse(s: &str) -> Result<LibraryPhase, String> {
        let s = s.trim();
        Self::ALL
            .into_iter()
            .find(|p| p.name() == s)
            .ok_or_else(|| {
                let alle: Vec<&str> = Self::ALL.iter().map(|p| p.name()).collect();
                format!(
                    "unbekannte Phase '{s}' in {ENV_DIAG_PHASE} (erlaubt: {})",
                    alle.join(", ")
                )
            })
    }
}

/// `LUMEN_DIAG=library` mit Phase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryDiag {
    pub phase: LibraryPhase,
    /// Ziel von `lumen-diag.json`.
    pub out: PathBuf,
}

impl LibraryDiag {
    /// Aus `LUMEN_DIAG` und `LUMEN_DIAG_PHASE`.
    pub fn from_env() -> Result<Option<LibraryDiag>, String> {
        Self::from_values(
            std::env::var(ENV_DIAG).ok().as_deref(),
            std::env::var(ENV_DIAG_PHASE).ok().as_deref(),
        )
    }

    /// `Ok(None)` = kein Bibliotheks-Modus; `library` ohne gueltige Phase
    /// ist ein Fehler.
    pub fn from_values(
        diag: Option<&str>,
        phase: Option<&str>,
    ) -> Result<Option<LibraryDiag>, String> {
        if diag.map(str::trim) != Some(MODE_LIBRARY) {
            return Ok(None);
        }
        let phase =
            phase.ok_or_else(|| format!("{ENV_DIAG}={MODE_LIBRARY} braucht {ENV_DIAG_PHASE}"))?;
        Ok(Some(LibraryDiag {
            phase: LibraryPhase::parse(phase)?,
            out: PathBuf::from(FILE_NAME),
        }))
    }
}

/// Inhalt von `lumen-diag.json` im Bibliotheks-Modus. Zeiten in ms,
/// `grid_frame_*` = CPU `logic()` + `ui()` + `tessellate` je Frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LibraryDiagJson {
    pub phase: String,
    /// `Catalog::open` bis zum ersten Frame, in dem alle sichtbaren
    /// Kacheln ihr Vorschaubild zeigen (G1/G1b).
    pub catalog_open_ms: Option<f64>,
    /// Prozessstart bis zu diesem Frame (G1c).
    pub app_start_ms: Option<f64>,
    pub grid_frame_p95_ms: Option<f64>,
    pub grid_frame_max_ms: Option<f64>,
    /// Kachel ohne Cache-Eintrag (RAW) ohne Textur sichtbar bis Vorschaubild
    /// gezeichnet (G3, `TileProbe`; Vorlauf-Kacheln zaehlen nicht).
    pub thumb_visible_p95_ms: Option<f64>,
    /// Sichtbare Kachel wartet auf einen Cache-Treffer bis Textur da (G3b,
    /// `RequestProbe`, Vorlauf zaehlt nicht; Manuel 2026-12-09, 2A).
    pub thumb_cached_p95_ms: Option<f64>,
    /// `VmRSS` nach 200 Frames.
    pub rss_mb: Option<f64>,
    /// Bilder der Abfrage.
    pub images: usize,
    pub frames: u32,
    pub samples_visible: usize,
    pub samples_cached: usize,
    /// Kacheln, die beim ersten Sichtbarwerden schon eine Textur hatten
    /// (Vorlauf): `cold` keine G3-Messung, `grid` nur zur Einordnung.
    #[serde(default)]
    pub prefetched_visible: usize,
    /// `grid`: Spruenge nach dem Durchscrollen (Anfang, 10 Spruenge, Ende;
    /// Manuel 2026-12-10, G3b = B).
    #[serde(default)]
    pub jumps: usize,
    /// `grid`: davon G3b-Messwerte aus den Spruengen (in `samples_cached`
    /// enthalten; der Rest kommt aus dem Scrollen).
    #[serde(default)]
    pub samples_cached_jumps: usize,
    /// `grid`: G3b nicht messbar (0 Messwerte trotz Spruengen, Kacheln
    /// nach einem Sprung ohne Textur): Fehler des Benches, kein Gruen.
    #[serde(default)]
    pub g3b_error: Option<String>,
    /// `cold`: sichtbare Kacheln bekamen bis zum Bildschirm-Timeout kein
    /// Vorschaubild (zensiert in `thumb_visible_p95_ms` gezaehlt): Fehler des
    /// Benches, kein Gruen (Review r1 EB-3).
    #[serde(default)]
    pub g3_error: Option<String>,
    pub adapter: String,
    pub device_type: String,
    pub software: bool,
}

/// G3: Wartezeit je Kachel vom ersten Frame, in dem sie ohne Textur
/// sichtbar ist, bis zum ersten Frame, in dem sie mit Textur gezeichnet
/// wird. Kacheln, die beim Sichtbarwerden schon eine Textur haben (Vorlauf),
/// sind keine Messung: sie zaehlen nur in `prefetched()` (Review Task 21,
/// frueher als 0 ms gezaehlt).
#[derive(Debug, Default, Clone)]
pub struct TileProbe {
    seit: std::collections::HashMap<i64, u64>,
    fertig: std::collections::HashSet<i64>,
    samples: Vec<f64>,
    vorab: usize,
    haengend: usize,
}

impl TileProbe {
    /// Ein gezeichneter Frame: `(id, mit Textur)` je sichtbarer Kachel.
    pub fn frame(&mut self, now_ms: u64, tiles: &[(i64, bool)]) {
        for &(id, textur) in tiles {
            if self.fertig.contains(&id) {
                continue;
            }
            match (self.seit.get(&id).copied(), textur) {
                (None, true) => {
                    // Schon beim Sichtbarwerden fertig (Vorlauf): getrennt
                    // gezaehlt, kein Messwert.
                    self.fertig.insert(id);
                    self.vorab += 1;
                }
                (None, false) => {
                    self.seit.insert(id, now_ms);
                }
                (Some(t), true) => {
                    self.fertig.insert(id);
                    self.samples.push(now_ms.saturating_sub(t) as f64);
                }
                (Some(_), false) => {}
            }
        }
    }

    /// Kacheln, die beim ersten Sichtbarwerden schon eine Textur hatten.
    pub fn prefetched(&self) -> usize {
        self.vorab
    }

    /// Bildschirm-Timeout (Review r1 EB-3): jede noch wartende Kachel zaehlt
    /// als zensierter Messwert (`now_ms - seit`, also mindestens die
    /// Wartezeit bis hier) und als haengend. Liefert die Zahl dieser Kacheln.
    pub fn timeout(&mut self, now_ms: u64) -> usize {
        let mut offen: Vec<(i64, u64)> = self
            .seit
            .iter()
            .filter(|(id, _)| !self.fertig.contains(id))
            .map(|(&id, &t)| (id, t))
            .collect();
        offen.sort_unstable();
        for &(id, t) in &offen {
            self.fertig.insert(id);
            self.samples.push(now_ms.saturating_sub(t) as f64);
        }
        self.haengend += offen.len();
        offen.len()
    }

    /// Kacheln, die bis zu einem Timeout kein Vorschaubild bekamen.
    pub fn hung(&self) -> usize {
        self.haengend
    }

    /// Kacheln, die vor der Messung schon zu sehen waren (erster Bildschirm),
    /// zaehlen nicht.
    pub fn skip(&mut self, tiles: &[(i64, bool)]) {
        self.fertig
            .extend(tiles.iter().filter(|(_, t)| *t).map(|(id, _)| *id));
    }

    /// Gemessene Wartezeiten in ms (Reihenfolge des Fertigwerdens).
    pub fn samples_ms(&self) -> Vec<f64> {
        self.samples.clone()
    }

    /// Alle sichtbaren Kacheln haben eine Textur (und es gibt welche).
    pub fn all_textured(&self, tiles: &[(i64, bool)]) -> bool {
        !tiles.is_empty() && tiles.iter().all(|(_, t)| *t)
    }
}

/// G3b (Spec: „Cache-Treffer bis Textur sichtbar“; Manuel 2026-12-09, 2A):
/// Wartezeit je Anforderung einer **sichtbaren** Kachel, vom ersten Frame,
/// in dem die Kachel sichtbar ist und wartet (von der Bibliothek angefordert,
/// `ensure_thumb`, oder ohne Textur), bis zum ersten Frame, in dem ihre
/// Textur da ist. Vorlauf-Anforderungen, die fertig werden, bevor ihre
/// Kachel wartend sichtbar war, sind keine Messung (nur `prefetched()`,
/// nicht als 0 ms); eine Vorlauf-Anforderung, deren Kachel noch wartend
/// sichtbar wird, zaehlt ab dem Sichtbarwerden. Eine Messung laeuft weiter,
/// wenn die Kachel vor dem Ende wieder verschwindet, solange die
/// Anforderung unterwegs ist. Anforderungen von vor `start` zaehlen nicht;
/// nach Raeumung erneut angeforderte zaehlen erneut. Frames sind die
/// Aufloesung (Review Task 21: frueher jede Anforderung, auch Vorlauf).
#[derive(Debug, Default, Clone)]
pub struct RequestProbe {
    /// Wartend sichtbar gesehen seit (ms).
    seit: std::collections::HashMap<i64, u64>,
    /// Vor dem Start unterwegs: keine Messung.
    alt: std::collections::HashSet<i64>,
    /// Mit Textur im letzten Frame.
    textur: std::collections::HashSet<i64>,
    samples: Vec<f64>,
    vorab: usize,
}

impl RequestProbe {
    /// Stand vor der Messung: `loading` = wartend, `textured` = mit Textur.
    pub fn start(&mut self, loading: &[i64], textured: &[i64]) {
        self.alt = loading.iter().copied().collect();
        self.textur = textured.iter().copied().collect();
        self.seit.clear();
        self.samples.clear();
        self.vorab = 0;
    }

    /// Stand nach einem Frame (Zeit `now_ms`): `loading` = angefordert
    /// ohne Textur, `textured` = mit Textur, `visible` = sichtbare Kacheln.
    pub fn frame(&mut self, now_ms: u64, loading: &[i64], textured: &[i64], visible: &[i64]) {
        let unterwegs: std::collections::HashSet<i64> = loading.iter().copied().collect();
        let jetzt: std::collections::HashSet<i64> = textured.iter().copied().collect();
        for id in visible {
            if !jetzt.contains(id) && !self.alt.contains(id) {
                self.seit.entry(*id).or_insert(now_ms);
            }
        }
        for id in textured {
            if self.textur.contains(id) {
                continue;
            }
            if self.alt.remove(id) {
                continue;
            }
            match self.seit.remove(id) {
                Some(t) => self.samples.push(now_ms.saturating_sub(t) as f64),
                None if visible.contains(id) => self.vorab += 1,
                None => {}
            }
        }
        let sichtbar: std::collections::HashSet<i64> = visible.iter().copied().collect();
        // Weder unterwegs noch sichtbar noch mit Textur (z. B. kein
        // Cache-Eintrag, weggescrollt vor der Anforderung): weg.
        self.seit
            .retain(|id, _| unterwegs.contains(id) || jetzt.contains(id) || sichtbar.contains(id));
        self.alt
            .retain(|id| unterwegs.contains(id) || jetzt.contains(id));
        self.textur = jetzt;
    }

    /// Gemessene Wartezeiten in ms (Reihenfolge des Fertigwerdens).
    pub fn samples_ms(&self) -> Vec<f64> {
        self.samples.clone()
    }

    /// Kacheln, deren Textur beim Sichtbarwerden schon da war bzw. im
    /// selben Frame kam (Vorlauf): keine Messung.
    pub fn prefetched(&self) -> usize {
        self.vorab
    }
}

/// G3b aus den Messwerten der Raster-Phase (Scrollen und Spruenge,
/// Manuel 2026-12-10, B): p95 nach naechstem Rang. Ohne einen Messwert
/// trotz `spruenge` Spruengen misst das Bench nichts: Fehler, kein Gruen.
pub fn g3b_ergebnis(samples: &[f64], spruenge: usize) -> Result<f64, String> {
    p95_of_ms(samples).ok_or_else(|| {
        format!(
            "G3b: 0 Messwerte trotz {spruenge} Spruenge (keine sichtbare Kachel wartete auf einen Cache-Treffer; Fehler des Benches)"
        )
    })
}

/// p95 (naechster Rang) von Millisekunden-Werten; `None` ohne Werte.
pub fn p95_of_ms(v: &[f64]) -> Option<f64> {
    let d: Vec<Duration> = v
        .iter()
        .filter(|x| x.is_finite() && **x >= 0.0)
        .map(|x| Duration::from_secs_f64(x / 1_000.0))
        .collect();
    p95_ms(&d)
}

/// `VmRSS` des eigenen Prozesses in MB (nur Linux).
pub fn rss_mb() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb: f64 = s
        .lines()
        .find(|l| l.starts_with("VmRSS:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some(kb / 1024.0)
}

/// Schreibt `lumen-diag.json` des Bibliotheks-Modus.
pub fn write_library_json(path: &std::path::Path, j: &LibraryDiagJson) -> std::io::Result<()> {
    let mut text = serde_json::to_string_pretty(j).map_err(std::io::Error::other)?;
    text.push('\n');
    std::fs::write(path, text)
}

// ------------------------------------------------------------ Lupe (N7 Task 16)

/// `LUMEN_DIAG=loupe`: Lupen-Ablauf ohne Fenster (`diag_loupe.rs`).
pub const MODE_LOUPE: &str = "loupe";
/// Ordner mit den Bildern fuer `LUMEN_DIAG=loupe` (lokale SSD).
pub const ENV_DIAG_DIR: &str = "LUMEN_DIAG_DIR";
/// Blaettern je Takt (Spec: 20x im 2-s-Takt, 20x im 200-ms-Takt).
pub const LOUPE_PAGES: usize = 20;
/// Mindestzahl unterstuetzter Dateien in `LUMEN_DIAG_DIR` (Spec „Leistung“:
/// mindestens 20). Der Ablauf blaettert vom ersten Bild 2 x `LOUPE_PAGES`
/// vorwaerts ohne Umlauf, braucht also so viele Bilder plus das Startbild;
/// mit 20 stand die Lupe ab Schritt 20 auf dem letzten, schon entwickelten
/// Bild (Abschluss-Review R2 tooling). `scripts/loupe-corpus.sh` legt genau
/// so viele an (Test `loupe_korpus_reicht_fuer_alle_schritte`).
pub const LOUPE_MIN_FILES: usize = 2 * LOUPE_PAGES + 1;
pub const LOUPE_SLOW_MS: u64 = 2_000;
pub const LOUPE_FAST_MS: u64 = 200;
/// Zooms je Takt und Verschiebe-Frames je Zoom.
pub const LOUPE_ZOOMS: usize = 5;
pub const LOUPE_PAN_FRAMES: usize = 100;
/// Blaettern im Abschnitt „Lupe auf dem Bild der Sitzung“ (2-s-Takt).
pub const LOUPE_SAME_PAGES: usize = 4;

/// Bilder des Ablaufs mit Editor-Sitzung (Fix-Runde 1 Task 16): `(Bild der
/// Sitzung, erstes Lupenbild des Hauptablaufs)`. Die Sitzung liegt in der
/// Mitte der Liste, nie auf dem ersten Lupenbild; `None` bei weniger als
/// zwei Bildern.
pub fn loupe_session_images<T: Copy>(ids: &[T]) -> Option<(T, T)> {
    if ids.len() < 2 {
        return None;
    }
    Some((ids[ids.len() / 2], ids[0]))
}

/// Prueft nach dem ersten Frame nach `LOUPE_NEXT` (der Befehl laeuft im
/// naechsten `logic()`), dass die Lupe ein anderes Bild zeigt; am
/// Listenende bliebe sie stehen und der Ablauf maesse das schon entwickelte
/// Bild (Abschluss-Review R2 tooling).
pub fn loupe_page_moved(t: f64, vorher: i64, nachher: Option<i64>) -> Result<(), String> {
    match nachher {
        Some(n) if n != vorher => Ok(()),
        _ => Err(format!(
            "Blaettern bei {t:.0} ms ohne Bildwechsel (Bild {vorher} -> {nachher:?}, Listenende?), mindestens {LOUPE_MIN_FILES} Bilder noetig"
        )),
    }
}

/// `cpu_peak_mb` = schlechterer der beiden Abschnitte (fehlt einer, zaehlt
/// der andere).
pub fn loupe_cpu_worst(other: Option<f64>, same: Option<f64>) -> Option<f64> {
    match (other, same) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

/// `LUMEN_DIAG=loupe` mit Ordner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoupeDiag {
    pub dir: PathBuf,
    /// Ziel von `lumen-diag.json`.
    pub out: PathBuf,
}

impl LoupeDiag {
    /// Aus `LUMEN_DIAG` und `LUMEN_DIAG_DIR`.
    pub fn from_env() -> Result<Option<LoupeDiag>, String> {
        Self::from_values(
            std::env::var(ENV_DIAG).ok().as_deref(),
            std::env::var(ENV_DIAG_DIR).ok().as_deref(),
        )
    }

    /// `Ok(None)` = kein Lupen-Modus; `loupe` ohne Ordner ist ein Fehler.
    pub fn from_values(diag: Option<&str>, dir: Option<&str>) -> Result<Option<LoupeDiag>, String> {
        if diag.map(str::trim) != Some(MODE_LOUPE) {
            return Ok(None);
        }
        let dir = dir
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .ok_or_else(|| format!("{ENV_DIAG}={MODE_LOUPE} braucht {ENV_DIAG_DIR}"))?;
        Ok(Some(LoupeDiag {
            dir: PathBuf::from(dir),
            out: PathBuf::from(FILE_NAME),
        }))
    }
}

/// Takt des Blaetterns (Spec: 20x im 2-s-Takt, 20x im 200-ms-Takt).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoupeTakt {
    #[default]
    Slow,
    Fast,
}

/// Eine Blaetter-Probe: Zeit ab dem Blaettern in ms. `censored` = das
/// Ereignis kam nicht, bevor weitergeblaettert wurde bzw. der Ablauf
/// endete; `ms` ist dann die Zeit bis dahin (Untergrenze, mindestens der
/// Takt) und zaehlt so in die p95 (Abschluss-Review R1 tooling).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSample {
    pub ms: f64,
    pub takt: LoupeTakt,
    pub censored: bool,
}

/// Messwerte des Lupen-Ablaufs. Zeiten in ms ab einem beliebigen Nullpunkt
/// (der Ablauf nutzt `Instant`, der Test feste Werte).
///
/// - `cache`: Blaettern bis zum ersten Frame, in dem das neue Bild etwas
///   zeigt (Sofortbild oder schon entwickelt).
/// - `live`: Blaettern bis das neue Bild live entwickelt ist. Der Ablauf
///   ruft `frame` in jedem Frame (auch beim Warten auf `Full` vor dem Zoom),
///   ein spaet live gewordenes Bild zaehlt also mit seiner echten Zeit. Kommt
///   vorher das naechste Blaettern bzw. `end`, zaehlt die Probe zensiert
///   (`live_missed`, `cache_missed`).
/// - `zoom_*`: Zoom-Befehl bis die Kachel gezeichnet ist; der erste Zoom des
///   Ablaufs = `zoom_first_ms`, die uebrigen = `zoom_tile_ms_p95`.
/// - `ui_cpu`: CPU je Frame beim Verschieben im Zoom.
/// - Speicher: GPU-Allocator in MB als Delta zum Stand bei Lupen-Start
///   (`gpu_base`, vor den Lupen-Ausgaben), getrennt ohne/mit Zoom; CPU =
///   Spitze `VmHWM`.
#[derive(Clone, Debug, Default)]
pub struct LoupeProbe {
    page_at: Option<(f64, LoupeTakt)>,
    /// Bild der Lupe beim Blaettern (Frames darauf zaehlen nicht).
    page_from: Option<i64>,
    shown: bool,
    pub cache: Vec<PageSample>,
    pub live: Vec<PageSample>,
    zoom_at: Option<f64>,
    pub zoom_ms: Vec<f64>,
    pub pan_cpu_ms: Vec<f64>,
    pan_parts_ms: [Vec<f64>; 3],
    gpu_base: Option<f64>,
    gpu_peak: Option<f64>,
    gpu_zoom_peak: Option<f64>,
    cpu_peak: Option<f64>,
}

fn max_opt(a: Option<f64>, b: f64) -> Option<f64> {
    Some(a.map_or(b, |a| a.max(b)))
}

/// p95 der Proben (`takt = None`: alle), zensierte eingeschlossen.
fn p95_samples(v: &[PageSample], takt: Option<LoupeTakt>) -> Option<f64> {
    let ms: Vec<f64> = v
        .iter()
        .filter(|s| takt.is_none_or(|t| s.takt == t))
        .map(|s| s.ms)
        .collect();
    p95_of_ms(&ms)
}

impl LoupeProbe {
    /// Offene Probe des vorigen Bildes zensiert abschliessen.
    fn censor(&mut self, t: f64) {
        if let Some((t0, takt)) = self.page_at.take() {
            let s = PageSample {
                ms: t - t0,
                takt,
                censored: true,
            };
            if !self.shown {
                self.cache.push(s);
            }
            self.live.push(s);
        }
    }

    /// Blaettern ausgeloest, die Lupe stand auf Bild `from`. Ein noch nicht
    /// gezeigtes bzw. nicht live gewordenes voriges Bild zaehlt zensiert.
    pub fn page(&mut self, t: f64, takt: LoupeTakt, from: i64) {
        self.censor(t);
        self.page_at = Some((t, takt));
        self.page_from = Some(from);
        self.shown = false;
    }

    /// Ende des Blaetterns: eine noch offene Probe zaehlt zensiert.
    pub fn end(&mut self, t: f64) {
        self.censor(t);
    }

    /// Ein Frame nach dem Blaettern: `current` = Bild der Lupe, `shown` =
    /// das aktuelle Bild zeigt etwas, `live` = entwickelt. Zeigt die Lupe
    /// noch das Bild von vor dem Blaettern (Befehl noch nicht verarbeitet
    /// oder Listenende), zaehlt der Frame nicht: sonst ging das schon
    /// entwickelte Bild als Messwert ein (Abschluss-Review R2 tooling).
    pub fn frame(&mut self, t: f64, current: Option<i64>, shown: bool, live: bool) {
        let Some((t0, takt)) = self.page_at else {
            return;
        };
        if current.is_none() || current == self.page_from {
            return;
        }
        let s = PageSample {
            ms: t - t0,
            takt,
            censored: false,
        };
        if !self.shown && (shown || live) {
            self.shown = true;
            self.cache.push(s);
        }
        if live {
            self.live.push(s);
            self.page_at = None;
        }
    }

    /// Zoom eingeschaltet.
    pub fn zoom(&mut self, t: f64) {
        self.zoom_at = Some(t);
    }

    /// Frame im Zoom: `tile` = Kachel gezeichnet.
    pub fn zoom_frame(&mut self, t: f64, tile: bool) {
        if tile && let Some(t0) = self.zoom_at.take() {
            self.zoom_ms.push(t - t0);
        }
    }

    /// CPU eines Verschiebe-Frames; `parts` = `logic()`, `ui()`,
    /// `tessellate` (ms).
    pub fn pan(&mut self, cpu_ms: f64, parts: [f64; 3]) {
        self.pan_cpu_ms.push(cpu_ms);
        for (v, p) in self.pan_parts_ms.iter_mut().zip(parts) {
            v.push(p);
        }
    }

    /// Allocator-Stand bei Lupen-Start (vor den Lupen-Ausgaben).
    pub fn gpu_base(&mut self, mb: f64) {
        self.gpu_base = Some(mb);
    }

    /// Allocator-Stand in einem Frame (`zoomed` = Zoom an).
    pub fn gpu(&mut self, mb: f64, zoomed: bool) {
        if zoomed {
            self.gpu_zoom_peak = max_opt(self.gpu_zoom_peak, mb);
        } else {
            self.gpu_peak = max_opt(self.gpu_peak, mb);
        }
    }

    /// CPU-Spitze (`VmHWM`).
    pub fn cpu(&mut self, mb: f64) {
        self.cpu_peak = max_opt(self.cpu_peak, mb);
    }

    /// Bisherige CPU-Spitze (`VmHWM`) dieser Probe.
    pub fn cpu_peak(&self) -> Option<f64> {
        self.cpu_peak
    }

    /// Ergebnis; `images`/Adapter setzt der Ablauf.
    pub fn finish(&self, sharp: &SharpnessDiag, counters: LoupeCounters) -> LoupeDiagJson {
        let delta = |peak: Option<f64>| match (peak, self.gpu_base) {
            (Some(p), Some(b)) => Some(p - b),
            _ => None,
        };
        let sharp_ms: Vec<f64> = sharp.sharpness_ms.iter().map(|(_, m)| *m).collect();
        let tile = self.zoom_ms.get(1..).unwrap_or(&[]);
        let gemessen = |v: &[PageSample]| v.iter().filter(|s| !s.censored).count();
        LoupeDiagJson {
            loupe_cache_ms_p95: p95_samples(&self.cache, None),
            loupe_live_ms_p95: p95_samples(&self.live, None),
            loupe_cache_ms_p95_slow: p95_samples(&self.cache, Some(LoupeTakt::Slow)),
            loupe_cache_ms_p95_fast: p95_samples(&self.cache, Some(LoupeTakt::Fast)),
            loupe_live_ms_p95_slow: p95_samples(&self.live, Some(LoupeTakt::Slow)),
            loupe_live_ms_p95_fast: p95_samples(&self.live, Some(LoupeTakt::Fast)),
            zoom_tile_ms_p95: p95_of_ms(tile),
            zoom_first_ms: self.zoom_ms.first().copied(),
            sharpness_ms_p95: p95_of_ms(&sharp_ms),
            ui_cpu_p95_ms: p95_of_ms(&self.pan_cpu_ms),
            ui_cpu_parts_p95_ms: self.pan_parts_ms.each_ref().map(|v| p95_of_ms(v)),
            gpu_peak_mb: delta(self.gpu_peak),
            gpu_zoom_delta_mb: delta(self.gpu_zoom_peak),
            cpu_peak_mb: self.cpu_peak,
            gpu_base_mb: self.gpu_base,
            prefetch_disabled_oom: counters.prefetch_disabled_oom,
            shown_oom: counters.shown_oom,
            session_full_provided: counters.session_full_provided,
            samples_cache: gemessen(&self.cache),
            samples_live: gemessen(&self.live),
            live_missed: self.live.len() - gemessen(&self.live),
            cache_missed: self.cache.len() - gemessen(&self.cache),
            samples_zoom: self.zoom_ms.len(),
            samples_sharpness: sharp_ms.len(),
            pan_frames: self.pan_cpu_ms.len(),
            ..LoupeDiagJson::default()
        }
    }
}

/// Inhalt von `lumen-diag.json` im Lupen-Modus.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LoupeDiagJson {
    /// p95 ueber beide Takte; zensierte Proben (Ereignis kam vor dem
    /// Weiterblaettern nicht) zaehlen mit ihrer Untergrenze.
    pub loupe_cache_ms_p95: Option<f64>,
    pub loupe_live_ms_p95: Option<f64>,
    /// Dasselbe getrennt fuer den 2-s-Takt (`_slow`) und den 200-ms-Takt
    /// (`_fast`).
    #[serde(default)]
    pub loupe_cache_ms_p95_slow: Option<f64>,
    #[serde(default)]
    pub loupe_cache_ms_p95_fast: Option<f64>,
    #[serde(default)]
    pub loupe_live_ms_p95_slow: Option<f64>,
    #[serde(default)]
    pub loupe_live_ms_p95_fast: Option<f64>,
    pub zoom_tile_ms_p95: Option<f64>,
    pub zoom_first_ms: Option<f64>,
    pub sharpness_ms_p95: Option<f64>,
    /// CPU `logic()` + `ui()` + `tessellate` je Verschiebe-Frame im Zoom.
    pub ui_cpu_p95_ms: Option<f64>,
    /// p95 der Anteile `logic()`, `ui()`, `tessellate` (Diagnose).
    #[serde(default)]
    pub ui_cpu_parts_p95_ms: [Option<f64>; 3],
    /// GPU-Allocator-Spitze ohne Zoom minus Stand bei Lupen-Start.
    pub gpu_peak_mb: Option<f64>,
    /// GPU-Allocator-Spitze im Zoom minus Stand bei Lupen-Start (wie
    /// `ZOOM_PEAK_MB`, Task 1).
    pub gpu_zoom_delta_mb: Option<f64>,
    /// `VmHWM` (Spitze des Prozesses), schlechterer Fall der beiden
    /// Abschnitte mit ruhender Editor-Sitzung (Spec „Speicherbudget“: inkl.
    /// Editor-Sitzung, Fix-Runde 1 Task 16).
    pub cpu_peak_mb: Option<f64>,
    /// Spitze im Hauptablauf: Editor-Sitzung auf einem anderen Bild als dem
    /// ersten Lupenbild, `Full` der Sitzung geladen.
    #[serde(default)]
    pub cpu_peak_other_mb: Option<f64>,
    /// Spitze im Abschnitt „Lupe auf dem Bild der Sitzung“ (Oeffnen, Zoom,
    /// Blaettern).
    #[serde(default)]
    pub cpu_peak_same_mb: Option<f64>,
    /// `VmHWM` vor dem Ruecksetzen (Referenz-Import, Vorschaubilder) und
    /// `VmRSS` beim Oeffnen der Lupe (nach dem Ruecksetzen; Bericht).
    #[serde(default)]
    pub cpu_import_peak_mb: Option<f64>,
    #[serde(default)]
    pub cpu_base_mb: Option<f64>,
    /// `false` = `VmHWM` liess sich nicht zuruecksetzen, `cpu_peak_mb`
    /// enthaelt dann den Import.
    #[serde(default)]
    pub cpu_hwm_reset: bool,
    /// Allocator-Stand bei Lupen-Start.
    pub gpu_base_mb: Option<f64>,
    pub prefetch_disabled_oom: u64,
    pub shown_oom: u64,
    /// Siehe `LoupeCounters::session_full_provided` (ganzer Ablauf).
    #[serde(default)]
    pub session_full_provided: u64,
    /// Gemessene (nicht zensierte) Proben; `live_missed`/`cache_missed` =
    /// zensierte.
    pub samples_cache: usize,
    pub samples_live: usize,
    pub live_missed: usize,
    #[serde(default)]
    pub cache_missed: usize,
    pub samples_zoom: usize,
    pub samples_sharpness: usize,
    pub pan_frames: usize,
    pub images: usize,
    pub adapter: String,
    pub device_type: String,
    pub software: bool,
}

impl LoupeDiagJson {
    /// Probenzaehler unter ihrem Minimum (Bericht unvollstaendig,
    /// `LUMEN_DIAG=loupe` endet dann mit Exit != 0). `samples_zoom` braucht
    /// zwei Zooms (`zoom_tile_ms_p95` nutzt die ab dem zweiten),
    /// `samples_sharpness` eine Schaerfemessung (Abschluss-Review R2
    /// tooling).
    pub fn missing_samples(&self) -> Vec<&'static str> {
        [
            ("samples_cache", self.samples_cache, 1),
            ("samples_live", self.samples_live, 1),
            ("samples_zoom", self.samples_zoom, 2),
            ("samples_sharpness", self.samples_sharpness, 1),
            ("pan_frames", self.pan_frames, 1),
        ]
        .into_iter()
        .filter(|(_, n, min)| n < min)
        .map(|(k, _, _)| k)
        .collect()
    }
}

/// Schreibt `lumen-diag.json` des Lupen-Modus.
pub fn write_loupe_json(path: &std::path::Path, j: &LoupeDiagJson) -> std::io::Result<()> {
    let mut text = serde_json::to_string_pretty(j).map_err(std::io::Error::other)?;
    text.push('\n');
    std::fs::write(path, text)
}

/// `VmHWM` (Spitze des residenten Speichers) des eigenen Prozesses in MB
/// (nur Linux).
pub fn hwm_mb() -> Option<f64> {
    status_mb("VmHWM:")
}

/// `VmRSS` des eigenen Prozesses in MB (nur Linux).
pub fn rss_now_mb() -> Option<f64> {
    status_mb("VmRSS:")
}

/// Setzt `VmHWM` auf den aktuellen `VmRSS` zurueck (`/proc/self/clear_refs`
/// = 5, Linux >= 4.0); `false` wenn nicht moeglich. `LUMEN_DIAG=loupe`
/// misst die Spitze so erst ab dem Oeffnen der Lupe (der Referenz-Import
/// davor gehoert nicht zum Lupen-Budget).
pub fn reset_hwm() -> bool {
    std::fs::write("/proc/self/clear_refs", "5").is_ok()
}

fn status_mb(key: &str) -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb: f64 = s
        .lines()
        .find(|l| l.starts_with(key))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some(kb / 1024.0)
}

/// Schreibt `lumen-diag.json` (lesbar formatiert).
pub fn write_json(path: &std::path::Path, j: &DiagJson) -> std::io::Result<()> {
    let mut text = serde_json::to_string_pretty(j).map_err(std::io::Error::other)?;
    text.push('\n');
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gut() -> DiagJson {
        DiagJson {
            timestamps: true,
            core_p95_ms: Some(5.0),
            drag_p95_ms: Some(2.0),
            ui_cpu_p95_ms: Some(1.0),
            preview_ms: Some(100),
            editable_ms: Some(900),
            edit_p95_ms: Some(6.0),
            adapter: "AMD Radeon 680M".into(),
            device_type: "IntegratedGpu".into(),
            frames: 200,
        }
    }

    /// Ganzer Lauf ueber die App mit Renderer-Attrappe: Bild als Startpfad,
    /// 200 Frames, `lumen-diag.json`, dann normales Beenden.
    #[test]
    fn diag_json_felder() {
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        use egui::{ViewportCommand, ViewportId};
        use egui_kittest::Harness;

        use crate::app::{AppDeps, LumenApp};
        use crate::clock::FakeClock;
        use crate::render::{FakeRenderer, FrameTimings};

        let d = std::env::temp_dir().join(format!("lumen-diag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let foto = d.join("a.jpg");
        image::RgbImage::from_fn(120, 80, |x, y| image::Rgb([x as u8, y as u8, 60]))
            .save_with_format(&foto, image::ImageFormat::Jpeg)
            .unwrap();
        let aus = d.join(FILE_NAME);
        let (a2, f2) = (aus.clone(), foto.clone());
        let griff: Arc<std::sync::Mutex<Option<crate::render::FakeHandle>>> = Arc::default();
        let g2 = Arc::clone(&griff);
        let mut h = Harness::builder()
            .with_size(egui::vec2(1200.0, 800.0))
            .build_eframe(move |cc| {
                let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
                handle.set_timings(FrameTimings {
                    timestamps: true,
                    core_p95_ms: Some(4.5),
                    drag_p95_ms: Some(2.5),
                });
                *g2.lock().unwrap() = Some(handle);
                let mut deps = AppDeps::test(r, Arc::new(FakeClock::new(5)));
                deps.start.paths = vec![f2];
                deps.diag = Some(DiagMode { out: a2 });
                LumenApp::new(cc, deps)
            });
        let bis = Instant::now() + Duration::from_secs(60);
        let mut zu = false;
        let mut edit_zeiten = false;
        while !zu {
            // Ab `FRAME_EDIT` (Masken im Zustand) andere GPU-Zeiten: so zeigt
            // der Test, dass `edit_p95_ms` nur aus der zweiten Phase stammt.
            if !edit_zeiten && !h.state().state().masks.is_empty() {
                edit_zeiten = true;
                griff
                    .lock()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .set_timings(FrameTimings {
                        timestamps: true,
                        core_p95_ms: Some(6.5),
                        drag_p95_ms: Some(9.0),
                    });
            }
            h.step();
            zu = h.output().viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::Close);
            assert!(Instant::now() < bis, "Diagnose endete nicht");
            std::thread::sleep(Duration::from_millis(2));
        }
        let text = std::fs::read_to_string(&aus).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        for k in [
            "timestamps",
            "core_p95_ms",
            "drag_p95_ms",
            "ui_cpu_p95_ms",
            "preview_ms",
            "editable_ms",
            "edit_p95_ms",
            "adapter",
            "device_type",
            "frames",
        ] {
            assert!(v.get(k).is_some(), "{k} fehlt: {text}");
        }
        let j: DiagJson = serde_json::from_str(&text).unwrap();
        assert!(edit_zeiten, "FRAME_EDIT nie angewandt");
        assert_eq!(j.frames, FRAMES + EDIT_FRAMES);
        assert!(j.timestamps);
        // N3-Set gemessen vor dem Wechsel, `FRAME_EDIT` danach.
        assert_eq!(j.core_p95_ms, Some(4.5));
        assert_eq!(j.drag_p95_ms, Some(2.5));
        assert_eq!(j.edit_p95_ms, Some(6.5));
        assert!(j.preview_ms.is_some() && j.editable_ms.is_some(), "{text}");
        assert!(j.ui_cpu_p95_ms.is_some_and(|v| v >= 0.0));
        assert_eq!(j.adapter, "Fake");
        // 300 Mess-Frames ueber den normalen Render-Weg, 50 davon Drag (nur
        // im N3-Set), die Messfenster einmal beim Wechsel geleert.
        let handle = griff.lock().unwrap();
        let handle = handle.as_ref().unwrap();
        let calls = handle.calls();
        let drag = calls
            .iter()
            .filter(|c| c.target == crate::render::Target::Drag)
            .count();
        assert_eq!(drag, DRAG_FRAMES as usize);
        assert!(
            calls.len() >= (FRAMES + EDIT_FRAMES) as usize,
            "{}",
            calls.len()
        );
        assert_eq!(handle.timing_resets(), 1);
        // Die letzten Renders tragen `FRAME_EDIT` (Linse, 2 Masken).
        let soll = frame_edit_parts().unwrap();
        let letzter = calls
            .iter()
            .rev()
            .find(|c| c.target == crate::render::Target::Full)
            .unwrap();
        assert_eq!(letzter.params.geometry, soll.0);
        assert_eq!(letzter.params.masks.len(), 2);
        let st = h.state().state();
        let a = &st.adjustments;
        assert!(a.tone_curve.is_some() && a.hsl.is_some() && a.vibrance == 0.3);
        assert_eq!(st.masks.len(), 2);
        assert_eq!(
            st.masks
                .iter()
                .map(|m| (m.shape, m.local_adj))
                .collect::<Vec<_>>(),
            soll.1
                .iter()
                .map(|m| (m.shape, m.local_adj))
                .collect::<Vec<_>>()
        );
        // Die Diagnose schreibt nie eine Begleitdatei.
        assert!(!lumen_sidecar::beside_path(&foto).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn lupe_sitzung_auf_anderem_bild_und_schlechterer_fall() {
        let ids: Vec<i64> = (1..=20).collect();
        assert_eq!(loupe_session_images(&ids), Some((11, 1)));
        assert_eq!(loupe_session_images(&[7_i64, 8]), Some((8, 7)));
        assert_eq!(loupe_session_images::<i64>(&[3]), None);
        assert_eq!(loupe_cpu_worst(Some(800.0), Some(900.0)), Some(900.0));
        assert_eq!(loupe_cpu_worst(Some(910.0), Some(900.0)), Some(910.0));
        assert_eq!(loupe_cpu_worst(None, Some(900.0)), Some(900.0));
        assert_eq!(loupe_cpu_worst(None, None), None);
        let mut p = LoupeProbe::default();
        assert_eq!(p.cpu_peak(), None);
        p.cpu(500.0);
        p.cpu(400.0);
        assert_eq!(p.cpu_peak(), Some(500.0));
    }

    #[test]
    fn loupe_modus_parsen() {
        let l = LoupeDiag::from_values(Some("loupe"), Some("/daten/loupe"))
            .unwrap()
            .unwrap();
        assert_eq!(l.dir, PathBuf::from("/daten/loupe"));
        assert_eq!(l.out, PathBuf::from(FILE_NAME));
        assert_eq!(
            LoupeDiag::from_values(Some("library"), Some("/x")),
            Ok(None)
        );
        assert_eq!(LoupeDiag::from_values(None, Some("/x")), Ok(None));
        let e = LoupeDiag::from_values(Some("loupe"), Some(" ")).unwrap_err();
        assert!(e.contains(ENV_DIAG_DIR), "{e}");
        // `library` mit Phase bleibt unberuehrt vom Lupen-Modus.
        assert_eq!(LibraryDiag::from_values(Some("loupe"), None), Ok(None));
        assert_eq!(DiagMode::from_value(Some("loupe")), None);
    }

    /// N7 Task 16: Ablauf mit festen Zeiten -> alle Felder in
    /// `lumen-diag.json` (p95 naechster Rang, Speicher als Delta zum
    /// Lupen-Start, Zaehler der Lupe).
    #[test]
    fn loupe_diag_schreibt_felder() {
        let mut p = LoupeProbe::default();
        p.gpu_base(100.0);
        // 1. Blaettern: Sofortbild nach 20 ms, live nach 100 ms.
        p.page(0.0, LoupeTakt::Slow, 0);
        p.frame(10.0, Some(1), false, false);
        p.frame(20.0, Some(1), true, false);
        p.gpu(250.0, false);
        p.frame(100.0, Some(1), true, true);
        p.frame(116.0, Some(1), true, true);
        // 2. Blaettern: vorbereitet, sofort live.
        p.page(2_000.0, LoupeTakt::Slow, 0);
        p.frame(2_016.0, Some(1), true, true);
        // 3. Blaettern im 200-ms-Takt: live kommt nicht mehr (zensiert mit
        // 200 ms = Zeit bis zum naechsten Blaettern).
        p.page(4_000.0, LoupeTakt::Fast, 0);
        p.frame(4_010.0, Some(1), true, false);
        p.page(4_200.0, LoupeTakt::Fast, 0);
        p.frame(4_216.0, Some(1), true, true);
        p.gpu(240.0, false);
        p.end(4_400.0);
        // Zwei Zooms: der erste ist `zoom_first_ms`.
        p.zoom(5_000.0);
        p.zoom_frame(5_100.0, false);
        p.zoom_frame(5_300.0, true);
        p.gpu(600.0, true);
        p.zoom(6_000.0);
        p.zoom_frame(6_150.0, true);
        p.zoom_frame(6_166.0, true);
        p.pan(1.5, [1.0, 0.25, 0.25]);
        p.pan(2.5, [2.0, 0.25, 0.25]);
        p.cpu(500.0);
        p.cpu(700.0);
        let mut sharp = SharpnessDiag::default();
        sharp.push(1, 80.0);
        sharp.push(2, 120.0);
        let counters = LoupeCounters {
            prefetch_disabled_oom: 1,
            shown_oom: 0,
            session_full_provided: 2,
            session_full_restored: 0,
            heap_trims: 0,
        };
        let mut j = p.finish(&sharp, counters);
        j.images = 20;
        let nah = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-6);
        let ms = |v: &[PageSample]| v.iter().map(|s| s.ms).collect::<Vec<_>>();
        assert_eq!(ms(&p.cache), vec![20.0, 16.0, 10.0, 16.0], "{p:?}");
        assert_eq!(ms(&p.live), vec![100.0, 16.0, 200.0, 16.0], "{p:?}");
        assert_eq!(p.live.iter().filter(|s| s.censored).count(), 1);
        assert!(nah(j.loupe_cache_ms_p95, 20.0), "{j:?}");
        assert!(nah(j.loupe_live_ms_p95, 200.0), "{j:?}");
        assert!(nah(j.loupe_live_ms_p95_slow, 100.0), "{j:?}");
        assert!(nah(j.loupe_live_ms_p95_fast, 200.0), "{j:?}");
        assert!(nah(j.zoom_first_ms, 300.0), "{j:?}");
        assert!(nah(j.zoom_tile_ms_p95, 150.0), "{j:?}");
        assert!(nah(j.sharpness_ms_p95, 120.0), "{j:?}");
        assert!(nah(j.ui_cpu_p95_ms, 2.5), "{j:?}");
        assert!(nah(j.ui_cpu_parts_p95_ms[0], 2.0), "{j:?}");
        assert!(nah(j.ui_cpu_parts_p95_ms[2], 0.25), "{j:?}");
        assert!(nah(j.gpu_peak_mb, 150.0), "{j:?}");
        assert!(nah(j.gpu_zoom_delta_mb, 500.0), "{j:?}");
        assert!(nah(j.gpu_base_mb, 100.0), "{j:?}");
        assert!(nah(j.cpu_peak_mb, 700.0), "{j:?}");
        assert_eq!(j.prefetch_disabled_oom, 1);
        assert_eq!(j.session_full_provided, 2);
        assert_eq!(
            (
                j.samples_cache,
                j.samples_live,
                j.live_missed,
                j.cache_missed,
                j.samples_zoom
            ),
            (4, 3, 1, 0, 2)
        );
        assert!(j.missing_samples().is_empty(), "{j:?}");
        assert_eq!((j.samples_sharpness, j.pan_frames), (2, 2));
        let d = std::env::temp_dir().join(format!("lumen-loupe-diag-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let datei = d.join(FILE_NAME);
        write_loupe_json(&datei, &j).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&datei).unwrap()).unwrap();
        for k in [
            "loupe_cache_ms_p95",
            "loupe_live_ms_p95",
            "loupe_live_ms_p95_slow",
            "loupe_live_ms_p95_fast",
            "loupe_cache_ms_p95_slow",
            "loupe_cache_ms_p95_fast",
            "zoom_tile_ms_p95",
            "zoom_first_ms",
            "sharpness_ms_p95",
            "ui_cpu_p95_ms",
            "gpu_peak_mb",
            "gpu_zoom_delta_mb",
            "cpu_peak_mb",
            "prefetch_disabled_oom",
        ] {
            assert!(v.get(k).is_some_and(|x| !x.is_null()), "{k} fehlt: {v}");
        }
        assert_eq!(v["prefetch_disabled_oom"], 1);
        let zurueck: LoupeDiagJson = serde_json::from_value(v).unwrap();
        assert_eq!(zurueck, j);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Abschluss-Review R1 tooling: ein Bild, das erst nach dem Takt live
    /// wird (Warten auf `Full` vor dem Zoom), zaehlt mit seiner echten Zeit;
    /// ein vor dem naechsten Blaettern nie gezeigtes bzw. nie live gewordenes
    /// Bild zaehlt zensiert (Zeit bis zum Weiterblaettern, Untergrenze) und
    /// verfaellt nicht; 2-s- und 200-ms-Takt getrennt.
    #[test]
    fn loupe_zensiert_verpasste_und_trennt_takte() {
        let mut p = LoupeProbe::default();
        // 2-s-Takt: live erst nach 2 100 ms (waehrend des Wartens auf Full).
        p.page(0.0, LoupeTakt::Slow, 0);
        p.frame(30.0, Some(1), true, false);
        p.frame(2_100.0, Some(1), true, true);
        // 2-s-Takt: nie live vor dem naechsten Blaettern -> zensiert 2 000.
        p.page(3_000.0, LoupeTakt::Slow, 0);
        p.frame(3_020.0, Some(1), true, false);
        // 200-ms-Takt: zeigt nichts vor dem naechsten Blaettern.
        p.page(5_000.0, LoupeTakt::Fast, 0);
        p.frame(5_100.0, Some(1), false, false);
        // Vorbereitet.
        p.page(5_200.0, LoupeTakt::Fast, 0);
        p.frame(5_216.0, Some(1), true, true);
        // Am Ende noch offen.
        p.page(5_400.0, LoupeTakt::Fast, 0);
        p.frame(5_420.0, Some(1), true, false);
        p.end(5_600.0);
        // Nach `end` zaehlt kein Frame mehr.
        p.frame(5_700.0, Some(1), true, true);
        let j = p.finish(&SharpnessDiag::default(), LoupeCounters::default());
        let nah = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-6);
        assert!(nah(j.loupe_live_ms_p95, 2_100.0), "{j:?}");
        assert!(nah(j.loupe_live_ms_p95_slow, 2_100.0), "{j:?}");
        assert!(nah(j.loupe_live_ms_p95_fast, 200.0), "{j:?}");
        assert!(nah(j.loupe_cache_ms_p95, 200.0), "{j:?}");
        assert!(nah(j.loupe_cache_ms_p95_slow, 30.0), "{j:?}");
        assert!(nah(j.loupe_cache_ms_p95_fast, 200.0), "{j:?}");
        // Gemessen (nicht zensiert) bzw. zensiert.
        assert_eq!((j.samples_live, j.live_missed), (2, 3), "{j:?}");
        assert_eq!((j.samples_cache, j.cache_missed), (4, 1), "{j:?}");
    }

    /// Fehlt eine Probe, ist der Bericht unvollstaendig (`run` endet dann
    /// mit Exit != 0).
    #[test]
    fn loupe_fehlende_proben() {
        let voll = LoupeDiagJson {
            samples_cache: 3,
            samples_live: 2,
            samples_zoom: 5,
            samples_sharpness: 4,
            pan_frames: 100,
            ..LoupeDiagJson::default()
        };
        assert!(voll.missing_samples().is_empty());
        let j = LoupeDiagJson {
            samples_live: 0,
            pan_frames: 0,
            ..voll.clone()
        };
        assert_eq!(j.missing_samples(), vec!["samples_live", "pan_frames"]);
        assert_eq!(
            LoupeDiagJson::default().missing_samples(),
            vec![
                "samples_cache",
                "samples_live",
                "samples_zoom",
                "samples_sharpness",
                "pan_frames"
            ]
        );
        // Abschluss-Review R2 tooling: keine Schaerfemessung bzw. nur ein
        // Zoom (`zoom_tile_ms_p95` nutzt die Zooms ab dem zweiten) fehlen.
        let ohne_schaerfe = LoupeDiagJson {
            samples_sharpness: 0,
            ..voll.clone()
        };
        assert_eq!(ohne_schaerfe.missing_samples(), vec!["samples_sharpness"]);
        let ein_zoom = LoupeDiagJson {
            samples_zoom: 1,
            ..voll.clone()
        };
        assert_eq!(ein_zoom.missing_samples(), vec!["samples_zoom"]);
    }

    /// Abschluss-Review R2 tooling: Frames, in denen die Lupe noch das Bild
    /// von vor dem Blaettern zeigt (Listenende, Befehl noch nicht
    /// verarbeitet), zaehlen nicht als Messwert; bleibt es dabei, zaehlt die
    /// Probe zensiert. Der Ablauf bricht dann ab (`loupe_page_moved`).
    #[test]
    fn loupe_blaettern_ohne_bildwechsel_zaehlt_nicht() {
        let mut p = LoupeProbe::default();
        p.page(0.0, LoupeTakt::Slow, 1);
        p.frame(16.0, Some(2), true, true);
        // Listenende: die Lupe bleibt auf Bild 2 (schon entwickelt).
        p.page(2_000.0, LoupeTakt::Fast, 2);
        p.frame(2_016.0, Some(2), true, true);
        p.frame(2_032.0, Some(2), true, true);
        p.end(2_200.0);
        let j = p.finish(&SharpnessDiag::default(), LoupeCounters::default());
        assert_eq!((j.samples_cache, j.samples_live), (1, 1), "{j:?}");
        assert_eq!((j.cache_missed, j.live_missed), (1, 1), "{j:?}");
        // Wechselt das Bild erst einen Frame spaeter, zaehlt die echte Zeit.
        let mut q = LoupeProbe::default();
        q.page(0.0, LoupeTakt::Fast, 1);
        q.frame(16.0, Some(1), true, true);
        q.frame(32.0, Some(2), true, false);
        let j = q.finish(&SharpnessDiag::default(), LoupeCounters::default());
        assert_eq!(j.loupe_cache_ms_p95_fast, Some(32.0), "{j:?}");
        assert_eq!(loupe_page_moved(16.0, 1, Some(2)), Ok(()));
        let e = loupe_page_moved(16.0, 2, Some(2)).unwrap_err();
        assert!(e.contains("Bildwechsel"), "{e}");
        assert!(loupe_page_moved(16.0, 2, None).is_err());
    }

    /// Abschluss-Review R2 tooling: der Ablauf blaettert vom ersten Bild
    /// 2 x `LOUPE_PAGES` vorwaerts ohne Umlauf, also braucht er mindestens
    /// so viele Bilder plus das Startbild; `loupe-corpus.sh` legt genau so
    /// viele an.
    #[test]
    fn loupe_korpus_reicht_fuer_alle_schritte() {
        let min = LOUPE_MIN_FILES;
        assert!(min > 2 * LOUPE_PAGES, "{min}");
        let skript = include_str!("../../../scripts/loupe-corpus.sh");
        let count: usize = skript
            .lines()
            .find_map(|z| z.strip_prefix("COUNT="))
            .and_then(|v| v.trim().parse().ok())
            .expect("COUNT= in loupe-corpus.sh");
        assert_eq!(count, LOUPE_MIN_FILES);
    }

    #[test]
    fn library_modus_parsen() {
        let l = LibraryDiag::from_values(Some("library"), Some("grid"))
            .unwrap()
            .unwrap();
        assert_eq!(l.phase, LibraryPhase::Grid);
        assert_eq!(l.out, PathBuf::from(FILE_NAME));
        // `frames` bleibt der Editor-Modus, `library` schaltet ihn nicht ein.
        assert_eq!(
            LibraryDiag::from_values(Some("frames"), Some("grid")),
            Ok(None)
        );
        assert_eq!(LibraryDiag::from_values(None, Some("grid")), Ok(None));
        assert_eq!(DiagMode::from_value(Some("library")), None);
        // Ohne Phase ist der Aufruf falsch (Exit statt still nichts messen).
        let e = LibraryDiag::from_values(Some(" library "), None).unwrap_err();
        assert!(e.contains(ENV_DIAG_PHASE), "{e}");
    }

    #[test]
    fn library_phase_parsen() {
        for (text, phase) in [
            ("open5k", LibraryPhase::Open5k),
            ("open10k", LibraryPhase::Open10k),
            ("grid", LibraryPhase::Grid),
            ("cold", LibraryPhase::Cold),
            ("empty", LibraryPhase::Empty),
        ] {
            assert_eq!(LibraryPhase::parse(text), Ok(phase));
            assert_eq!(phase.name(), text);
        }
        let e = LibraryPhase::parse("warm").unwrap_err();
        for name in ["open5k", "open10k", "grid", "cold", "empty", "warm"] {
            assert!(e.contains(name), "{e}");
        }
    }

    #[test]
    fn library_json_felder() {
        let j = LibraryDiagJson {
            phase: "grid".into(),
            catalog_open_ms: Some(120.0),
            app_start_ms: Some(640.0),
            grid_frame_p95_ms: Some(1.5),
            grid_frame_max_ms: Some(4.0),
            thumb_visible_p95_ms: None,
            thumb_cached_p95_ms: Some(18.0),
            rss_mb: Some(512.0),
            images: 10_000,
            frames: 1_600,
            samples_visible: 0,
            samples_cached: 9_800,
            prefetched_visible: 120,
            jumps: 12,
            samples_cached_jumps: 400,
            g3b_error: None,
            g3_error: None,
            adapter: "Intel(R) UHD Graphics 630 (CFL GT2)".into(),
            device_type: "IntegratedGpu".into(),
            software: false,
        };
        let v = serde_json::to_value(&j).unwrap();
        for k in [
            "phase",
            "catalog_open_ms",
            "app_start_ms",
            "grid_frame_p95_ms",
            "grid_frame_max_ms",
            "thumb_visible_p95_ms",
            "thumb_cached_p95_ms",
            "rss_mb",
            "images",
            "frames",
            "samples_visible",
            "samples_cached",
            "prefetched_visible",
            "jumps",
            "samples_cached_jumps",
            "g3b_error",
            "g3_error",
            "adapter",
            "device_type",
            "software",
        ] {
            assert!(v.get(k).is_some(), "{k} fehlt: {v}");
        }
        assert!(v["thumb_visible_p95_ms"].is_null());
        let zurueck: LibraryDiagJson = serde_json::from_value(v).unwrap();
        assert_eq!(zurueck, j);
        // Probe (G3): Kachel ab erstem Sichtbarwerden ohne Textur bis zum
        // ersten Frame mit Textur, jede Kachel einmal. Schon beim
        // Sichtbarwerden fertige Kacheln (Vorlauf) sind keine Messung (kein
        // 0-ms-Wert), sie werden getrennt gezaehlt (Review Task 21).
        let mut p = TileProbe::default();
        p.frame(0, &[(1, false), (2, true)]);
        p.frame(30, &[(1, false), (2, true), (3, false)]);
        p.frame(70, &[(1, true), (3, true)]);
        assert_eq!(p.samples_ms(), vec![70.0, 40.0]);
        assert_eq!(p.prefetched(), 1);
        let mut q = TileProbe::default();
        q.skip(&[(5, true), (6, false)]);
        q.frame(0, &[(5, true), (6, false)]);
        q.frame(20, &[(5, true), (6, true)]);
        assert_eq!(q.samples_ms(), vec![20.0]);
        assert_eq!(q.prefetched(), 0);
        assert!(p.all_textured(&[(1, true), (3, true)]));
        assert!(!p.all_textured(&[]));
    }

    /// EB-3: eine Kachel, die bis zum Timeout kein Vorschaubild bekommt,
    /// zaehlt zensiert (Wartezeit bis zum Timeout) und als haengend; vorher
    /// gab es fuer sie keinen Messwert (falsch gruen).
    #[test]
    fn tile_probe_zaehlt_haengende_kacheln() {
        let mut p = TileProbe::default();
        p.frame(0, &[(1, false), (2, false)]);
        p.frame(100, &[(1, true), (2, false)]);
        assert_eq!(p.timeout(15_000), 1);
        assert_eq!(p.samples_ms(), vec![100.0, 15_000.0]);
        assert_eq!(p.hung(), 1);
        // Spaeter fertig: kein zweiter Messwert.
        p.frame(16_000, &[(2, true)]);
        assert_eq!(p.samples_ms().len(), 2);
        assert_eq!(p.timeout(20_000), 0);
    }

    /// G3b (Manuel 2026-12-09, 2A): nur Anforderungen sichtbarer Kacheln
    /// zaehlen, vom ersten Frame, in dem die Kachel sichtbar ist und wartet
    /// (angefordert oder ohne Textur), bis zum ersten Frame mit Textur.
    /// Vorlauf-Anforderungen, die fertig sind, bevor die Kachel sichtbar
    /// wird, zaehlen nicht (auch nicht als 0 ms, nur in `prefetched()`);
    /// eine Vorlauf-Anforderung, deren Kachel noch wartend sichtbar wird,
    /// zaehlt ab dem Sichtbarwerden; vor dem Start laufende zaehlen nicht;
    /// nach Raeumung erneut angeforderte sichtbare zaehlen erneut.
    #[test]
    fn anforderungs_probe_nur_sichtbare() {
        let mut p = RequestProbe::default();
        // Start: 1 schon mit Textur, 2 schon unterwegs.
        p.start(&[2], &[1]);
        // Frame 0: 3 (sichtbar) und 4 (Vorlauf, nie sichtbar) angefordert.
        p.frame(0, &[2, 3, 4], &[1], &[1, 2, 3]);
        // Frame 17: 2 fertig (vor dem Start angefordert: keine Messung).
        p.frame(17, &[3, 4], &[1, 2], &[1, 2, 3]);
        // Frame 33: 3 fertig; 5 fertig, ohne je wartend sichtbar gewesen
        // zu sein (Vorlauf): kein Messwert.
        p.frame(33, &[4], &[1, 2, 3, 5], &[1, 2, 3, 5]);
        // Frame 50: 4 fertig, nie sichtbar: zaehlt nicht; 1 geraeumt.
        p.frame(50, &[], &[2, 3, 4, 5], &[2, 3, 5]);
        // Frame 67: 1 sichtbar neu angefordert, 6 als Vorlauf.
        p.frame(67, &[1, 6], &[2, 3, 4, 5], &[1, 2]);
        // Frame 84: 1 fertig; 6 wird wartend sichtbar; 7 sichtbar ohne
        // Textur, noch nicht angefordert.
        p.frame(84, &[6], &[1, 2, 3, 4, 5], &[1, 2, 6, 7]);
        // Frame 101: 6 fertig; 7 jetzt angefordert.
        p.frame(101, &[7], &[1, 2, 3, 4, 5, 6], &[6, 7]);
        // Frame 118: 7 fertig.
        p.frame(118, &[], &[1, 2, 3, 4, 5, 6, 7], &[7]);
        assert_eq!(p.samples_ms(), vec![33.0, 17.0, 17.0, 34.0]);
        assert_eq!(p.prefetched(), 1);
    }

    /// G3b (Manuel 2026-12-10, B): ohne einen einzigen Messwert trotz
    /// Spruengen ist G3b ein Fehler des Benches, kein Gruen; mit Werten
    /// das p95 (naechster Rang).
    #[test]
    fn g3b_ohne_messwerte_ist_fehler() {
        let e = g3b_ergebnis(&[], 12).unwrap_err();
        assert!(e.contains("0 Messwerte"), "{e}");
        assert!(e.contains("12 Spruenge"), "{e}");
        assert_eq!(g3b_ergebnis(&[17.0, 40.0, 18.0], 12), Ok(40.0));
        // Nicht-endliche Werte allein sind ebenfalls keine Messung.
        assert!(g3b_ergebnis(&[f64::NAN], 12).is_err());
    }

    #[test]
    fn modus_aus_umgebung() {
        assert_eq!(
            DiagMode::from_value(Some("frames")),
            Some(DiagMode {
                out: PathBuf::from(FILE_NAME)
            })
        );
        assert_eq!(DiagMode::from_value(Some("1")), None);
        assert_eq!(DiagMode::from_value(None), None);
    }

    #[test]
    fn frame_set_wie_bench() {
        let a = frame_adjustments().unwrap();
        assert!(a.tone_curve.is_some() && a.hsl.is_some());
        assert_eq!(a.vibrance, 0.3);
        let mut r = DiagRun::new(DiagMode::from_value(Some("frames")).unwrap());
        let mut schritte = Vec::new();
        while let Some(s) = r.next_frame().unwrap() {
            schritte.push(s);
        }
        assert_eq!(schritte.len(), (FRAMES + EDIT_FRAMES) as usize);
        assert!(schritte[0].apply_set && !schritte[1].apply_set);
        assert_eq!(
            schritte.iter().filter(|s| s.drag).count(),
            DRAG_FRAMES as usize
        );
        // Drag nur am Ende des N3-Sets; `FRAME_EDIT` genau einmal, danach
        // nur volle Frames.
        assert!(
            schritte[..FRAMES as usize - DRAG_FRAMES as usize]
                .iter()
                .all(|s| !s.drag)
        );
        let edit: Vec<usize> = schritte
            .iter()
            .enumerate()
            .filter(|(_, s)| s.apply_edit)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(edit, [FRAMES as usize]);
        assert!(schritte[FRAMES as usize..].iter().all(|s| !s.drag));
        assert!(schritte.windows(2).all(|w| w[0].exposure != w[1].exposure));
    }

    /// `FRAME_EDIT` wie `lumen-bench`: Linse aus dem Profil, 1 Verlauf + 1
    /// Radial, kein Zuschnitt.
    #[test]
    fn frame_edit_wie_bench() {
        let (g, m) = frame_edit_parts().unwrap();
        let soll = lumen_gpu::frame_sets::frame_edit(lumen_gpu::DevelopParams::from_adjustments(
            &frame_adjustments().unwrap(),
        ));
        assert_eq!(g, soll.geometry);
        assert_eq!(m, soll.masks);
        assert_eq!(m.len(), 2);
        assert!(g.lens.distortion != 0.0);
    }

    /// Gate `edit_p95` (Manuel E2 = A): < 8,8 ms; fehlt der Wert, Befund.
    #[test]
    fn diag_check_edit() {
        let mut j = gut();
        j.edit_p95_ms = Some(8.79);
        assert!(check(&j).is_empty(), "{:?}", check(&j));
        j.edit_p95_ms = Some(8.8);
        let f = check(&j);
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(
            f[0].contains("edit_p95_ms") && f[0].contains("8.8"),
            "{f:?}"
        );
        j.edit_p95_ms = None;
        let f = check(&j);
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(f[0].contains("edit_p95_ms fehlt"), "{f:?}");
        // `core_p95` bleibt bei 8 ms.
        let mut j = gut();
        j.core_p95_ms = Some(8.5);
        assert_eq!(check(&j).len(), 1);
    }

    #[test]
    fn interaktives_fenster_120_frames() {
        let mut w = InteractiveWindow::default();
        assert_eq!(w.p95(), 0.0);
        for i in 1..=200 {
            w.push(f64::from(i));
        }
        w.push(f64::NAN);
        assert_eq!(w.len(), INTERACTIVE_FRAMES);
        // Fenster 81..=200, Rang ceil(120*0,95) = 114 -> 194.
        assert!((w.p95() - 194.0).abs() < 1e-6, "{}", w.p95());
    }

    #[test]
    fn p95_naechster_rang() {
        let v: Vec<Duration> = (1..=100).map(Duration::from_millis).collect();
        assert_eq!(p95_ms(&v), Some(95.0));
        assert_eq!(p95_ms(&[]), None);
        assert_eq!(p95_ms(&[Duration::from_millis(3)]), Some(3.0));
    }

    #[test]
    fn diag_pruefung() {
        assert!(check(&gut()).is_empty(), "{:?}", check(&gut()));
        let mut j = gut();
        j.preview_ms = Some(151);
        let f = check(&j);
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(f[0].contains("150"), "{f:?}");
        let mut j = gut();
        j.editable_ms = Some(1_251);
        j.ui_cpu_p95_ms = Some(2.5);
        j.core_p95_ms = Some(8.0);
        let f = check(&j);
        assert_eq!(f.len(), 3, "{f:?}");
        assert!(f.iter().any(|t| t.contains("1250")), "{f:?}");
        let mut j = gut();
        j.core_p95_ms = None;
        assert_eq!(check(&j).len(), 1);
    }
}

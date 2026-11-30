//! Sitzung je Bild (Spec „Ablauf je Bild“), Banner (Spec „Banner und
//! Anzeigen“), Fehlertexte (Spec „Fehlerbehandlung“) und der Zeitgeber fuer
//! den Proxy-Neuaufbau (Review Focus 1).

use std::path::PathBuf;

use lumen_core::editor::EditorState;
use lumen_core::lens::LensCorrection;
use lumen_core::transform::CropRect;
use lumen_gpu::{PendingStage, pending_stages};
use lumen_raw::{RawError, RawMeta, proxy_long_edge};
use lumen_sidecar::{Fingerprint, Loaded};

use crate::clock::Millis;
use crate::strings;

/// Stufe des offenen Bildes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Kein Bild (Leerzustand).
    Empty,
    /// Geoeffnet, noch keine Stufe da.
    Opening,
    /// Eingebettete Vorschau sichtbar, nicht bearbeitbar.
    Preview,
    /// Proxy und Begleitdatei sind da: bearbeitbar.
    Editable,
    /// Nikon HE/HE★: Vorschau, nichts bearbeitbar, kein Schreiben.
    He,
    /// Fehler; eine schon gezeigte Vorschau bleibt.
    Failed,
}

/// Woher ein Oeffnen kam (bestimmt den Text bei fehlender Datei).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenOrigin {
    /// Kommandozeile beim Start.
    Start,
    /// Dialog, Drag & Drop, `open()`.
    User,
    /// Blaettern im Ordner.
    Nav,
}

/// Zustand des offenen Bildes.
#[derive(Debug)]
pub struct Session {
    pub generation: u64,
    pub path: PathBuf,
    pub origin: OpenOrigin,
    pub stage: Stage,
    pub file_size: Option<u64>,
    pub fingerprint: Option<Fingerprint>,
    /// Worker und `lumen-hash` sind zu Ende (`LoaderEvent::Finished`).
    pub finished: bool,
    /// Ergebnis der Suche nach der Begleitdatei, sobald `lumen-io` fertig ist.
    pub sidecar: Option<Loaded>,
    pub meta: Option<RawMeta>,
    /// `Editable` vom Decoder gesehen.
    pub decoded: bool,
    /// Proxy dieser Generation ist im Renderer.
    pub proxy_installed: bool,
    /// Vorschau dieser Generation ist im Renderer.
    pub preview_installed: bool,
    /// Vollbild fuer den Neuaufbau ist da.
    pub full_available: bool,
    /// Lange Kante, mit der der aktuelle Proxy bestellt wurde.
    pub proxy_edge: u32,
}

impl Session {
    pub fn new(generation: u64, path: PathBuf, origin: OpenOrigin, proxy_edge: u32) -> Session {
        Session {
            generation,
            path,
            origin,
            stage: Stage::Opening,
            file_size: None,
            fingerprint: None,
            finished: false,
            sidecar: None,
            meta: None,
            decoded: false,
            proxy_installed: false,
            preview_installed: false,
            full_available: false,
            proxy_edge,
        }
    }

    /// Dateiname (verlustbehaftet bei Nicht-UTF-8).
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    /// Bearbeitbar werden darf es, sobald Proxy hochgeladen und
    /// Begleitdatei gelesen sind (auf den Fingerabdruck wird nicht gewartet).
    pub fn ready_for_editing(&self) -> bool {
        matches!(self.stage, Stage::Opening | Stage::Preview)
            && self.decoded
            && self.proxy_installed
            && self.sidecar.is_some()
    }
}

/// Art eines Banners; hoechstens eins je Art.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    Error,
    Decoding,
    CameraInfo,
    He,
    PendingStages,
    Sidecar,
    Restart,
    Software,
    DialogMissing,
}

impl BannerKind {
    /// Gehoert zum Bild und verschwindet beim Bildwechsel.
    pub fn per_image(self) -> bool {
        !matches!(self, BannerKind::Restart | BannerKind::Software)
    }
}

/// Knopf in einem Banner; laeuft ueber den Befehlsbus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerAction {
    pub label: &'static str,
    pub command: &'static str,
    pub test_id: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub kind: BannerKind,
    pub text: String,
    pub actions: Vec<BannerAction>,
    pub closable: bool,
}

impl Banner {
    pub fn new(kind: BannerKind, text: impl Into<String>, closable: bool) -> Banner {
        Banner {
            kind,
            text: text.into(),
            actions: Vec::new(),
            closable,
        }
    }

    pub fn error(text: impl Into<String>) -> Banner {
        Banner::new(BannerKind::Error, text, true)
    }
}

/// Befehle der Banner-Knoepfe der Begleitdatei (laufen ueber den
/// Befehlsbus, `CommandBus::builtin`).
pub mod banner_cmd {
    /// „Trotzdem anwenden“ (anderes Bild).
    pub const SIDECAR_APPLY_ANYWAY: &str = "builtin.sidecar.apply_anyway";
    /// „Trotzdem behalten“ (fremder Fingerabdruck nach eigener Aenderung).
    pub const SIDECAR_KEEP_ANYWAY: &str = "builtin.sidecar.keep_anyway";
    /// „Verwerfen“ (ebenda).
    pub const SIDECAR_DISCARD: &str = "builtin.sidecar.discard";
    /// „Fremde Version übernehmen“ (Konflikt, eigener Stand gewann).
    pub const SIDECAR_TAKE_FOREIGN: &str = "builtin.sidecar.take_foreign";
    /// Alle, in Reihenfolge der Registrierung.
    pub const ALL: [&str; 4] = [
        SIDECAR_APPLY_ANYWAY,
        SIDECAR_KEEP_ANYWAY,
        SIDECAR_DISCARD,
        SIDECAR_TAKE_FOREIGN,
    ];
}

/// Text mit angehaengten technischen Details.
fn mit_details(basis: &str, details: Option<String>) -> String {
    match details {
        Some(d) if !d.is_empty() => format!(
            "{basis}{}{d}{}",
            strings::DETAILS_PREFIX,
            strings::DETAILS_SUFFIX
        ),
        _ => basis.to_owned(),
    }
}

/// Deutscher Text eines Decode-Fehlers (Spec „Fehlerbehandlung“): eigener
/// Text je Variante aus `strings`, Details angehaengt und nicht uebersetzt;
/// HE wortgleich `HE_UNSUPPORTED_MESSAGE`; `Cancelled` zeigt nichts.
pub fn raw_error_text(e: &RawError) -> Option<String> {
    let (basis, details) = match e {
        RawError::Cancelled => return None,
        RawError::Io(err) => (strings::ERR_IO, Some(err.to_string())),
        RawError::Unsupported { detail } => (strings::ERR_UNSUPPORTED, Some(detail.clone())),
        RawError::Corrupt { code, detail } => {
            let d = if *code < 0 {
                detail.clone()
            } else {
                format!("LibRaw {code}: {detail}")
            };
            (strings::ERR_CORRUPT, Some(d))
        }
        RawError::OutOfMemory => (strings::ERR_OUT_OF_MEMORY, None),
        RawError::TooLarge { width, height } => {
            (strings::ERR_TOO_LARGE, Some(format!("{width}x{height}")))
        }
        RawError::UnsupportedCompression(c) if c.is_high_efficiency() => {
            return Some(strings::HE_NOTICE.to_owned());
        }
        RawError::UnsupportedCompression(c) => (strings::ERR_COMPRESSION, Some(format!("{c:?}"))),
    };
    Some(mit_details(basis, details))
}

fn stage_name(s: PendingStage) -> &'static str {
    match s {
        PendingStage::HighlightRecovery => strings::PENDING_HIGHLIGHT_RECOVERY,
        PendingStage::Sharpening => strings::PENDING_SHARPENING,
        PendingStage::LocalContrast => strings::PENDING_LOCAL_CONTRAST,
        PendingStage::NoiseReduction => strings::PENDING_NOISE_REDUCTION,
    }
}

/// Namen der Funktionen, die ein geladener Stand nutzt, die N3 nicht
/// anzeigt: ausstehende Shader-Stufen, Masken, Zuschnitt/Begradigung,
/// Objektivkorrektur.
pub fn pending_features(s: &EditorState) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = pending_stages(&s.adjustments)
        .into_iter()
        .map(stage_name)
        .collect();
    if !s.masks.is_empty() {
        out.push(strings::PENDING_MASKS);
    }
    if s.crop_rect != CropRect::default() || s.straighten_angle != 0.0 {
        out.push(strings::PENDING_CROP);
    }
    if s.lens_correction != LensCorrection::default() || s.lens_profile_id.is_some() {
        out.push(strings::PENDING_LENS);
    }
    out
}

/// Banner „Ausstehende Stufen“, `None` wenn nichts aussteht.
pub fn pending_banner(s: &EditorState) -> Option<Banner> {
    let f = pending_features(s);
    if f.is_empty() {
        return None;
    }
    Some(Banner::new(
        BannerKind::PendingStages,
        format!(
            "{}{}{}",
            strings::PENDING_STAGES_PREFIX,
            f.join(strings::LIST_SEPARATOR),
            strings::PENDING_STAGES_SUFFIX
        ),
        true,
    ))
}

/// Proxy-Neuaufbau noetig: gebraucht groesser als vorhanden oder kleiner als
/// 75 % davon (Speicher sparen nach Verkleinern).
pub fn proxy_rebuild_needed(current: u32, needed: u32) -> bool {
    needed > current || f64::from(needed) < 0.75 * f64::from(current)
}

/// Wartezeit nach der letzten Groessenaenderung.
pub const REBUILD_DELAY_MS: Millis = 300;

/// Zeitgeber fuer den Neuaufbau: 300 ms nach der letzten Groessenaenderung,
/// sofort bei DPR-Wechsel; Groessen mit 0 in einer Achse (minimiert)
/// zaehlen nicht (Review Focus 1).
#[derive(Clone, Debug, Default)]
pub struct RebuildTimer {
    size: Option<[u32; 2]>,
    dpr: Option<f32>,
    changed_at: Option<Millis>,
    immediate: bool,
}

impl RebuildTimer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aktuelle Viewport-Groesse in logischen Pixeln und Skalierung.
    pub fn on_size(&mut self, now: Millis, size: [u32; 2], dpr: f32) {
        if size[0] == 0 || size[1] == 0 || !dpr.is_finite() || dpr <= 0.0 {
            return;
        }
        if self.dpr.is_some_and(|d| d != dpr) {
            self.immediate = true;
        }
        if self.size != Some(size) {
            self.changed_at = Some(now);
        }
        self.size = Some(size);
        self.dpr = Some(dpr);
    }

    /// Faellig: lange Kante des gebrauchten Proxys.
    pub fn due(&mut self, now: Millis) -> Option<u32> {
        let faellig = self.immediate
            || self
                .changed_at
                .is_some_and(|t| now >= t.saturating_add(REBUILD_DELAY_MS));
        if !faellig {
            return None;
        }
        self.immediate = false;
        self.changed_at = None;
        let (size, dpr) = (self.size?, self.dpr?);
        Some(proxy_long_edge(size[0].max(size[1]), dpr))
    }

    /// Zeitpunkt, zu dem `due` etwas liefert (fuer `request_repaint_after`).
    pub fn next_deadline(&self) -> Option<Millis> {
        if self.immediate {
            return Some(0);
        }
        self.changed_at.map(|t| t.saturating_add(REBUILD_DELAY_MS))
    }
}

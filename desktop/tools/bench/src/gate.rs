//! Leistungs-Gate (Ruling 12): Grenzen je Profil und Pruefung eines
//! Messergebnisses. Reine Funktionen, ohne GPU und ohne Datei.

use std::fmt;

use lumen_gpu::AdapterSummary;

/// Profil des Gates: `Reference` = CachyTop (Radeon 680M, Spec-Werte),
/// `Testbox` = UHD 630 (tb-ci, etwa 2x langsamer erlaubt).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateProfile {
    Reference,
    Testbox,
}

/// Grenzen in Millisekunden; ein Messwert muss strikt darunter liegen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateLimits {
    pub preview_ms: f64,
    pub editable_ms: f64,
    /// Warnziel fuer „bearbeitbar“ (F8, Spec N3): eigenes Feld je Profil,
    /// nicht mehr Grenze/2. Verfehlt ist nur eine Warnung.
    pub editable_target_ms: f64,
    pub full_ms: f64,
    pub core_p95_ms: f64,
    /// `FRAME_EDIT` auf dem vollen Proxy (Manuel 1b, E2 = A): 8 ms + 10 %
    /// = 8,8 ms.
    pub edit_p95_ms: f64,
    /// `heavy` auf dem vollen Proxy (Manuel 2b): 8 ms + 20 % = 9,6 ms.
    pub heavy_p95_ms: f64,
    /// `heavy` auf dem Drag-Proxy (Manuel 2b): hart 8 ms.
    pub heavy_drag_p95_ms: f64,
    /// Frame-Set `detail` auf dem vollen Proxy, Caches warm (N5 Manuel 2):
    /// hart 9,6 ms.
    pub detail_p95_ms: f64,
    /// `detail` auf dem Entrauschen-Ziehbild, Zug am Luminanz-Regler
    /// (Vorpass + Detail-Cache + Develop je Frame; Spike Task 1d × 1,25).
    pub denoise_drag_ms: f64,
    /// Dasselbe auf dem vollen Proxy (einmal beim Loslassen).
    pub denoise_proxy_ms: f64,
    /// N8: Export eines Bildes, Vorgabe Voll (Decode voll bis Datei
    /// geschrieben). reference hart, testbox nur Bericht
    /// (`export_report_only`).
    pub export_ms: f64,
    /// `export_ms` nur berichten (`BERICHT export_ms …`, nie Exit 1): testbox.
    pub export_report_only: bool,
    /// N8: Frame-Set von `core_p95`, waehrend ein Stapel exportiert wird;
    /// hart auf beiden Profilen.
    pub export_bg_core_p95_ms: f64,
    /// N7 Task 16 (Grenzen aus Task 1, Ruling 11): Vorab-Entwickeln eines
    /// Nachbarn (Proxy-Upload + Develop `FRAME_EDIT`, Ausgabe Proxy-Groesse).
    pub prefetch_render_ms: f64,
    /// Zoom-Kachel 3840x2160 (Schnitt + Upload + Render + `measure_tile`).
    pub zoom_tile_ms: f64,
    /// Dasselbe mit Entrauschen (Frame-Set `detail`, Kachel <= 6 MP).
    pub zoom_tile_denoise_ms: f64,
    /// CPU-Zeit `lumen_gpu::sharpness::measure` auf dem vollen Z6III.
    pub sharpness_ms: f64,
    /// GPU-Zeit eines warmen Overlay-Passes (Kanten) auf Proxy-Groesse.
    pub sharpness_overlay_ms: f64,
    /// `--allow-software`: Software-Adapter oder Geraet ohne Zeitstempel
    /// ueberspringt `core_p95` (nur WARP in der Windows-VM). Ohne Freigabe
    /// ist ein fehlendes `core_p95` ein Fehler (Final-Review N2). Gilt fuer
    /// alle sieben Frame-Gates gleich.
    pub allow_software: bool,
}

impl GateProfile {
    /// Ruling 12: Reference = Spec-Werte, Testbox = etwa 2x (UHD 630);
    /// `core_p95` ist auf jeder unterstuetzten GPU hart 8 ms. F8 (N3):
    /// Reference „bearbeitbar“ 1250 ms mit Warnziel 500 ms, testbox 2000/1000.
    /// N4 (Manuel 1b/2b, E2 = A): `edit_p95` 8,8, `heavy_p95` 9,6,
    /// `heavy_drag_p95` 8 auf beiden Profilen. N5 (Manuel 2, Spike Task 1d):
    /// `detail_p95` 9,6, `denoise_drag_ms` 16, `denoise_proxy_ms` 114 auf
    /// beiden Profilen. N8: `export_ms` < 3 000 hart auf reference, auf
    /// testbox Bericht; `export_bg_core_p95` < 8 hart auf beiden.
    pub fn limits(self) -> GateLimits {
        match self {
            GateProfile::Reference => GateLimits {
                preview_ms: 150.0,
                editable_ms: 1250.0,
                editable_target_ms: 500.0,
                full_ms: 1500.0,
                core_p95_ms: 8.0,
                edit_p95_ms: 8.8,
                heavy_p95_ms: 9.6,
                heavy_drag_p95_ms: 8.0,
                detail_p95_ms: 9.6,
                denoise_drag_ms: 16.0,
                denoise_proxy_ms: 114.0,
                export_ms: 3000.0,
                export_report_only: false,
                export_bg_core_p95_ms: 8.0,
                prefetch_render_ms: 40.0,
                zoom_tile_ms: 150.0,
                zoom_tile_denoise_ms: 350.0,
                sharpness_ms: 95.0,
                sharpness_overlay_ms: 0.8,
                allow_software: false,
            },
            GateProfile::Testbox => GateLimits {
                preview_ms: 300.0,
                editable_ms: 2000.0,
                editable_target_ms: 1000.0,
                full_ms: 3000.0,
                core_p95_ms: 8.0,
                edit_p95_ms: 8.8,
                heavy_p95_ms: 9.6,
                heavy_drag_p95_ms: 8.0,
                detail_p95_ms: 9.6,
                denoise_drag_ms: 16.0,
                denoise_proxy_ms: 114.0,
                export_ms: 3000.0,
                export_report_only: true,
                export_bg_core_p95_ms: 8.0,
                prefetch_render_ms: 40.0,
                zoom_tile_ms: 250.0,
                zoom_tile_denoise_ms: 700.0,
                sharpness_ms: 150.0,
                sharpness_overlay_ms: 1.7,
                allow_software: false,
            },
        }
    }

    /// Name wie auf der Kommandozeile.
    pub fn name(self) -> &'static str {
        match self {
            GateProfile::Reference => "reference",
            GateProfile::Testbox => "testbox",
        }
    }

    /// `--gate <profil>`; Fehlertext nennt beide erlaubten Profile.
    pub fn parse(s: &str) -> Result<GateProfile, String> {
        match s {
            "reference" => Ok(GateProfile::Reference),
            "testbox" => Ok(GateProfile::Testbox),
            _ => Err(format!(
                "unbekanntes Gate-Profil „{s}“ (erlaubt: reference, testbox)"
            )),
        }
    }
}

impl fmt::Display for GateProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Mediane einer Messung (ab vor dem Oeffnen der Datei) und `core_p95`.
/// `None` = Stufe nicht gemessen (Fehler, fehlende Datei, keine Vorschau).
#[derive(Debug, Clone, PartialEq)]
pub struct BenchResult {
    pub preview_ms: Option<f64>,
    pub editable_ms: Option<f64>,
    pub full_ms: Option<f64>,
    pub core_p95_ms: Option<f64>,
    /// Geraet hat `TIMESTAMP_QUERY` (sonst gibt es kein `core_p95`); kommt
    /// vom Geraet (`device_timestamps`), nicht aus der Frame-Messung.
    pub timestamps: bool,
    /// Grund, wenn die Frame-Messung (`bench_frame`) gescheitert ist.
    pub frame_error: Option<String>,
    /// GPU-Zeit p95 auf dem Drag-Proxy (eigenes Messfenster). Nur Diagnose,
    /// zaehlt nie gegen das Gate (Spec N3).
    pub drag_p95_ms: Option<f64>,
    /// GPU-Zeit p95 von `FRAME_EDIT` auf dem Proxy (Gate `edit_p95`).
    pub edit_p95_ms: Option<f64>,
    /// GPU-Zeit p95 von `heavy` auf dem Proxy (Gate `heavy_p95`).
    pub heavy_p95_ms: Option<f64>,
    /// GPU-Zeit p95 von `heavy` auf dem Drag-Proxy (Gate `heavy_drag_p95`).
    pub heavy_drag_p95_ms: Option<f64>,
    /// p95 von `FRAME_EDIT` mit Maskenzug auf dem Proxy (Masken-Pass in
    /// jedem Frame, erster voller Frame nach einem Zug). Nur Diagnose.
    pub edit_maskpass_p95_ms: Option<f64>,
    /// Dasselbe fuer `heavy`. Nur Diagnose.
    pub heavy_maskpass_p95_ms: Option<f64>,
    /// GPU-Zeit p95 von `detail` auf dem Proxy (Gate `detail_p95`).
    pub detail_p95_ms: Option<f64>,
    /// GPU-Zeit p95 von `detail` auf dem Entrauschen-Ziehbild mit Zug am
    /// Luminanz-Regler (Gate `denoise_drag_ms`).
    pub denoise_drag_ms: Option<f64>,
    /// Dasselbe auf dem vollen Proxy (Gate `denoise_proxy_ms`).
    pub denoise_proxy_ms: Option<f64>,
    /// p50 nur des Entrauschen-Vorpasses auf dem Proxy. Nur Diagnose.
    pub denoise_pass_proxy_ms: Option<f64>,
    /// Dasselbe auf dem Entrauschen-Ziehbild. Nur Diagnose.
    pub denoise_pass_drag_ms: Option<f64>,
    /// N8: Median Export Vorgabe Voll (Gate `export_ms`).
    pub export_ms: Option<f64>,
    /// N8: Median Export Vorgabe Web. Nur Bericht im JSON.
    pub export_web_ms: Option<f64>,
    /// N8: `core_p95` unter Export-Last (Gate `export_bg_core_p95`).
    pub export_bg_core_p95_ms: Option<f64>,
    /// Grund, wenn die Export-Serie (Voll/Web) gescheitert ist; dann fehlen
    /// beide Export-Gates.
    pub export_error: Option<String>,
    /// Grund, wenn nur die Last-Messung `export_bg_core_p95` gescheitert ist.
    pub export_bg_error: Option<String>,
    /// N7 Task 16: Lupen-Messung (Messweg Task 1).
    pub loupe: LoupeResult,
    /// Adapter, auf dem `core_p95` gemessen wurde.
    pub adapter: AdapterSummary,
}

/// N7 Task 16: Werte der Lupen-Serie (je Wert das schlechteste p95 ueber
/// die Laeufe, Messweg wie der Spike Task 1). `None` = nicht gemessen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoupeResult {
    pub prefetch_render_ms: Option<f64>,
    /// Nur Bericht: Vorab-Entwickeln mit Entrauschen (Frame-Set `detail`).
    pub prefetch_render_denoise_ms: Option<f64>,
    pub zoom_tile_ms: Option<f64>,
    pub zoom_tile_denoise_ms: Option<f64>,
    pub sharpness_ms: Option<f64>,
    /// Nur Bericht: `measure_tile` des Kachelfensters allein.
    pub sharpness_tile_ms: Option<f64>,
    /// Gate-Wert = Kanten (der schlechtere Fall, Task 1).
    pub sharpness_overlay_ms: Option<f64>,
    /// Beide Anzeigearten (Bericht im JSON).
    pub sharpness_overlay_edges_ms: Option<f64>,
    pub sharpness_overlay_heat_ms: Option<f64>,
    /// Grund, wenn die Lupen-Messung gescheitert ist (Decode oder CPU-Teil;
    /// dann fehlen alle fuenf).
    pub error: Option<String>,
    /// Grund, wenn nur der GPU-Teil gescheitert ist (z. B. keine Zeitstempel
    /// in Encodern); dann fehlen die vier GPU-Gates, `sharpness_ms` (CPU)
    /// zaehlt weiter (Abschluss-Review R1 tooling).
    pub gpu_error: Option<String>,
}

/// Die fuenf Lupen-Gates in Ausgabe-Reihenfolge.
pub const LOUPE_GATES: [&str; 5] = [
    "prefetch_render_ms",
    "zoom_tile_ms",
    "zoom_tile_denoise_ms",
    "sharpness_ms",
    "sharpness_overlay_ms",
];

/// `true`, wenn das Geraet mit `TIMESTAMP_QUERY` angelegt wurde.
pub fn device_timestamps(features: wgpu::Features) -> bool {
    features.contains(wgpu::Features::TIMESTAMP_QUERY)
}

/// Ergebnis des Gates, je Eintrag eine deutsche Zeile; `failures` leer = bestanden.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GateReport {
    pub failures: Vec<String>,
    pub warnings: Vec<String>,
    pub skips: Vec<String>,
    /// Reine Berichtszeilen (`BERICHT …`), nie Exit 1 (G6 auf testbox).
    pub reports: Vec<String>,
}

/// Prueft eine Stufe gegen ihre Grenze (strikt kleiner); `None` ist ein Fehler.
fn stufe(failures: &mut Vec<String>, name: &str, wert: Option<f64>, grenze: f64) {
    match wert {
        Some(ms) if ms < grenze => {}
        Some(ms) => failures.push(format!("FEHLER {name} {ms:.2} ms ≥ Grenze {grenze:.1} ms")),
        None => failures.push(format!(
            "FEHLER {name} fehlt (keine Messung, Grenze {grenze:.1} ms)"
        )),
    }
}

/// Grund, warum `core_p95` nicht messbar ist (Software-Adapter, keine
/// Zeitstempel), sonst `None`.
fn core_unmessbar(result: &BenchResult) -> Option<&'static str> {
    if result.adapter.software || result.adapter.device_type == wgpu::DeviceType::Cpu {
        Some("Software-Adapter")
    } else if !result.timestamps {
        Some("keine Zeitstempel")
    } else {
        None
    }
}

/// Die sieben Frame-Gates in Ausgabe-Reihenfolge: Name, Messwert, Grenze.
fn frame_gates(result: &BenchResult, limits: &GateLimits) -> [(&'static str, Option<f64>, f64); 7] {
    [
        ("core_p95", result.core_p95_ms, limits.core_p95_ms),
        ("edit_p95", result.edit_p95_ms, limits.edit_p95_ms),
        ("heavy_p95", result.heavy_p95_ms, limits.heavy_p95_ms),
        (
            "heavy_drag_p95",
            result.heavy_drag_p95_ms,
            limits.heavy_drag_p95_ms,
        ),
        ("detail_p95", result.detail_p95_ms, limits.detail_p95_ms),
        (
            "denoise_drag_ms",
            result.denoise_drag_ms,
            limits.denoise_drag_ms,
        ),
        (
            "denoise_proxy_ms",
            result.denoise_proxy_ms,
            limits.denoise_proxy_ms,
        ),
    ]
}

/// Frame-Gates zaehlen nur auf Hardware mit Zeitstempeln (Plugin-Spec: WARP
/// und lavapipe nur fuer Funktion). SKIP nur mit `allow_software`, dann je
/// Gate eine Zeile.
fn frame_skips(result: &BenchResult, limits: &GateLimits) -> Option<Vec<String>> {
    core_unmessbar(result)
        .filter(|_| limits.allow_software)
        .map(|grund| {
            frame_gates(result, limits)
                .iter()
                .map(|(name, _, _)| format!("SKIP {name} ({grund})"))
                .collect()
        })
}

/// Frame-Gates pruefen (gleiche Regeln fuer alle sieben): unmessbar ohne
/// Freigabe, gescheiterte Frame-Messung oder verfehlte Grenze sind Fehler.
fn frame_pruefen(failures: &mut Vec<String>, result: &BenchResult, limits: &GateLimits) {
    let unmessbar = core_unmessbar(result);
    for (name, wert, grenze) in frame_gates(result, limits) {
        match (unmessbar, &result.frame_error) {
            (Some(grund), _) => failures.push(format!(
                "FEHLER {name} fehlt ({grund}, --allow-software nicht gesetzt)"
            )),
            (None, Some(e)) => failures.push(format!("FEHLER {name} fehlt (Frame-Messung: {e})")),
            (None, None) => stufe(failures, name, wert, grenze),
        }
    }
}

/// Prueft `result` gegen `limits`: je verfehltem Ziel eine Zeile in
/// `failures`, „bearbeitbar“ ueber dem Warnziel (`editable_target_ms`) in
/// `warnings`. `drag_p95_ms`, `*_maskpass_p95_ms` und `denoise_pass_*`
/// werden nicht geprueft; die Frame-Gates `core_p95`, `edit_p95`,
/// `heavy_p95`, `heavy_drag_p95`, `detail_p95`, `denoise_drag_ms`,
/// `denoise_proxy_ms` schon.
pub fn check_gate(result: &BenchResult, limits: &GateLimits) -> GateReport {
    let mut r = GateReport::default();
    stufe(
        &mut r.failures,
        "Vorschau",
        result.preview_ms,
        limits.preview_ms,
    );
    stufe(
        &mut r.failures,
        "bearbeitbar",
        result.editable_ms,
        limits.editable_ms,
    );
    stufe(&mut r.failures, "voll", result.full_ms, limits.full_ms);
    let ziel = limits.editable_target_ms;
    if let Some(ms) = result.editable_ms
        && ms >= ziel
        && ms < limits.editable_ms
    {
        r.warnings.push(format!(
            "WARNUNG bearbeitbar {ms:.1} ms > Ziel {ziel:.0} ms"
        ));
    }
    match frame_skips(result, limits) {
        Some(skips) => r.skips.extend(skips),
        None => frame_pruefen(&mut r.failures, result, limits),
    }
    r
}

/// `true`, wenn das Gate rot ist und nur Decode-Ziele verfehlt sind (dann
/// lohnt die Wiederholung mit 5 frischen Laeufen, Ruling 12: tb-run laesst
/// bis zu 4 Plaetze parallel laufen). Ein verfehltes Frame-Gate (alle
/// sieben aus `frame_gates`) wird nicht wiederholt.
pub fn only_decode_failed(report: &GateReport, result: &BenchResult, limits: &GateLimits) -> bool {
    if report.failures.is_empty() {
        return false;
    }
    let mut frame = Vec::new();
    if frame_skips(result, limits).is_none() {
        frame_pruefen(&mut frame, result, limits);
    }
    frame.is_empty()
}

/// `true`, wenn mindestens ein Frame-Gate verfehlt ist (Messwert ueber der
/// Grenze, fehlender Wert oder gescheiterte Frame-Messung); SKIP mit
/// `--allow-software` zaehlt nicht. Ausloeser der Wiederholung
/// `--retry-red-frames` (Manuel 2026-12-09, 4C).
pub fn frame_gate_failed(report: &GateReport, result: &BenchResult, limits: &GateLimits) -> bool {
    if report.failures.is_empty() || frame_skips(result, limits).is_some() {
        return false;
    }
    let mut frame = Vec::new();
    frame_pruefen(&mut frame, result, limits);
    !frame.is_empty()
}

/// Wiederholungsregel fuer die Frame-Gates im Einzellauf (`ci.sh`, Manuel
/// 2026-12-09, 4C, wie die Serienregel): je Frame-Gate zaehlt der Wert des
/// ersten Laufs, wenn er gruen war, sonst der der Wiederholung. Ein
/// Frame-Gate ist damit nur rot, wenn es in beiden Laeufen rot ist.
/// Decode-Werte, Diagnosewerte und Adapter bleiben vom ersten Lauf. Eine
/// gescheiterte Frame-Messung der Wiederholung laesst den ersten Lauf
/// stehen (rot bleibt rot); eine gescheiterte des ersten Laufs ersetzt die
/// Wiederholung ganz.
pub fn merge_frame_retry(
    first: &BenchResult,
    retry: &BenchResult,
    limits: &GateLimits,
) -> BenchResult {
    if retry.frame_error.is_some() {
        return first.clone();
    }
    if first.frame_error.is_some() {
        return BenchResult {
            preview_ms: first.preview_ms,
            editable_ms: first.editable_ms,
            full_ms: first.full_ms,
            ..retry.clone()
        };
    }
    let gruen = |wert: Option<f64>, grenze: f64| wert.is_some_and(|v| v < grenze);
    let waehle = |a: Option<f64>, b: Option<f64>, grenze: f64| {
        if gruen(a, grenze) { a } else { b }
    };
    let l = limits;
    BenchResult {
        core_p95_ms: waehle(first.core_p95_ms, retry.core_p95_ms, l.core_p95_ms),
        edit_p95_ms: waehle(first.edit_p95_ms, retry.edit_p95_ms, l.edit_p95_ms),
        heavy_p95_ms: waehle(first.heavy_p95_ms, retry.heavy_p95_ms, l.heavy_p95_ms),
        heavy_drag_p95_ms: waehle(
            first.heavy_drag_p95_ms,
            retry.heavy_drag_p95_ms,
            l.heavy_drag_p95_ms,
        ),
        detail_p95_ms: waehle(first.detail_p95_ms, retry.detail_p95_ms, l.detail_p95_ms),
        denoise_drag_ms: waehle(
            first.denoise_drag_ms,
            retry.denoise_drag_ms,
            l.denoise_drag_ms,
        ),
        denoise_proxy_ms: waehle(
            first.denoise_proxy_ms,
            retry.denoise_proxy_ms,
            l.denoise_proxy_ms,
        ),
        ..first.clone()
    }
}

/// N8-Export-Gates (eigener Bericht, `run_gate` haengt ihn an den von
/// `check_gate`; die Wiederholungen fuer Decode- und Frame-Gates betreffen
/// ihn nicht). Gleiche SKIP/FEHLER-Regeln wie `core_p95`: Software-Adapter
/// oder keine Zeitstempel = SKIP nur mit `allow_software`, sonst Fehler;
/// gescheiterte Messung oder fehlender Wert = Fehler. `export_ms`: reference
/// hart, testbox `BERICHT` (fehlender Wert bleibt Fehler);
/// `export_bg_core_p95` hart auf beiden. `export_web_ms` ist nur Bericht im
/// JSON.
pub fn check_export(result: &BenchResult, limits: &GateLimits) -> GateReport {
    let mut r = GateReport::default();
    let gates = [
        ("export_ms", result.export_ms, limits.export_ms),
        (
            "export_bg_core_p95",
            result.export_bg_core_p95_ms,
            limits.export_bg_core_p95_ms,
        ),
    ];
    if let Some(grund) = core_unmessbar(result) {
        for (name, _, _) in gates {
            if limits.allow_software {
                r.skips.push(format!("SKIP {name} ({grund})"));
            } else {
                r.failures.push(format!(
                    "FEHLER {name} fehlt ({grund}, --allow-software nicht gesetzt)"
                ));
            }
        }
        return r;
    }
    if let Some(e) = &result.export_error {
        for (name, _, _) in gates {
            r.failures
                .push(format!("FEHLER {name} fehlt (Export-Messung: {e})"));
        }
        return r;
    }
    match (limits.export_report_only, result.export_ms) {
        (true, Some(ms)) => r.reports.push(format!(
            "BERICHT export_ms {ms:.0} ms (Grenze reference {:.0} ms, hier nur Bericht)",
            limits.export_ms
        )),
        _ => stufe(
            &mut r.failures,
            "export_ms",
            result.export_ms,
            limits.export_ms,
        ),
    }
    match &result.export_bg_error {
        Some(e) => r.failures.push(format!(
            "FEHLER export_bg_core_p95 fehlt (Last-Messung: {e})"
        )),
        None => stufe(
            &mut r.failures,
            "export_bg_core_p95",
            result.export_bg_core_p95_ms,
            limits.export_bg_core_p95_ms,
        ),
    }
    r
}

/// `true`, wenn `export_bg_core_p95` verfehlt ist (Wert ab der Grenze,
/// fehlender Wert oder gescheiterte Last-Messung). Ausloeser der
/// Wiederholung unter `--retry-red-frames` (Fixrunde Task 10: GPU-Frame-Gate
/// unter 4C). Nicht bei gescheiterter Serie Voll/Web (die Last-Messung lief
/// dann nicht) und nicht, wenn `core_p95` hier nicht messbar ist
/// (Software-Adapter, keine Zeitstempel: SKIP bzw. Fehler unabhaengig vom
/// Messwert).
pub fn export_bg_failed(result: &BenchResult, limits: &GateLimits) -> bool {
    if core_unmessbar(result).is_some() || result.export_error.is_some() {
        return false;
    }
    result.export_bg_error.is_some()
        || !result
            .export_bg_core_p95_ms
            .is_some_and(|v| v < limits.export_bg_core_p95_ms)
}

/// 4C fuer `export_bg_core_p95` (wie `merge_frame_retry`): der erste Wert
/// zaehlt, wenn er gruen war, sonst der der Wiederholung (`retry_p95`). Eine
/// gescheiterte Wiederholung (`retry_error`) laesst den ersten Lauf stehen;
/// eine gescheiterte Last-Messung des ersten Laufs ersetzt die
/// Wiederholung. Alle anderen Werte bleiben vom ersten Lauf.
pub fn merge_export_bg_retry(
    first: &BenchResult,
    retry_p95: Option<f64>,
    retry_error: Option<String>,
    limits: &GateLimits,
) -> BenchResult {
    let gruen = first.export_bg_error.is_none()
        && first
            .export_bg_core_p95_ms
            .is_some_and(|v| v < limits.export_bg_core_p95_ms);
    if gruen || retry_error.is_some() {
        return first.clone();
    }
    BenchResult {
        export_bg_core_p95_ms: retry_p95,
        export_bg_error: None,
        ..first.clone()
    }
}

/// N7 Task 16: Lupen-Gates (beide Profile hart). Die vier GPU-Gates
/// (`prefetch_render_ms`, `zoom_tile*`, `sharpness_overlay_ms`) folgen der
/// `core_p95`-Regel: unmessbar (Software-Adapter, keine Zeitstempel) = SKIP
/// nur mit `--allow-software`, sonst Fehler; gescheiterter GPU-Teil
/// (`gpu_error`) = Fehler je GPU-Gate. `sharpness_ms` ist reine CPU-Zeit
/// und wird immer geprueft (Abschluss-Review R1 tooling); eine gescheiterte
/// Messung (`error`, Decode/CPU) ist Fehler je Gate, soweit es nicht schon
/// als unmessbar gilt. `prefetch_render_denoise_ms` und `sharpness_tile_ms`
/// nur Bericht.
pub fn check_loupe(result: &BenchResult, limits: &GateLimits) -> GateReport {
    let mut r = GateReport::default();
    let lp = &result.loupe;
    // (Name, Wert, Grenze, GPU-Gate)
    let gates = [
        (
            LOUPE_GATES[0],
            lp.prefetch_render_ms,
            limits.prefetch_render_ms,
            true,
        ),
        (LOUPE_GATES[1], lp.zoom_tile_ms, limits.zoom_tile_ms, true),
        (
            LOUPE_GATES[2],
            lp.zoom_tile_denoise_ms,
            limits.zoom_tile_denoise_ms,
            true,
        ),
        (LOUPE_GATES[3], lp.sharpness_ms, limits.sharpness_ms, false),
        (
            LOUPE_GATES[4],
            lp.sharpness_overlay_ms,
            limits.sharpness_overlay_ms,
            true,
        ),
    ];
    let unmessbar = core_unmessbar(result);
    for (name, wert, grenze, gpu) in gates {
        if gpu && let Some(grund) = unmessbar {
            if limits.allow_software {
                r.skips.push(format!("SKIP {name} ({grund})"));
            } else {
                r.failures.push(format!(
                    "FEHLER {name} fehlt ({grund}, --allow-software nicht gesetzt)"
                ));
            }
        } else if let Some(e) = &lp.error {
            r.failures
                .push(format!("FEHLER {name} fehlt (Lupen-Messung: {e})"));
        } else if gpu && let Some(e) = &lp.gpu_error {
            r.failures
                .push(format!("FEHLER {name} fehlt (Lupen-GPU-Messung: {e})"));
        } else {
            stufe(&mut r.failures, name, wert, grenze);
        }
    }
    let gpu_berichte = unmessbar.is_none() && lp.gpu_error.is_none();
    for (name, wert, gpu) in [
        (
            "prefetch_render_denoise_ms",
            lp.prefetch_render_denoise_ms,
            true,
        ),
        ("sharpness_tile_ms", lp.sharpness_tile_ms, false),
    ] {
        if let Some(ms) = wert
            && (!gpu || gpu_berichte)
        {
            r.reports
                .push(format!("BERICHT {name} {ms:.2} ms (nur Bericht)"));
        }
    }
    r
}

/// `true`, wenn das GPU-Frame-Gate `sharpness_overlay_ms` verfehlt ist
/// (Wert ab der Grenze oder fehlend). Ausloeser der Wiederholung unter
/// `--retry-red-frames` (4C, wie `export_bg_failed`); die vier CPU- bzw.
/// Kachel-Gates werden nie wiederholt. Nicht bei gescheiterter Messung und
/// nicht, wenn Zeitstempel fehlen bzw. der Adapter Software ist.
pub fn loupe_overlay_failed(result: &BenchResult, limits: &GateLimits) -> bool {
    if core_unmessbar(result).is_some()
        || result.loupe.error.is_some()
        || result.loupe.gpu_error.is_some()
    {
        return false;
    }
    !result
        .loupe
        .sharpness_overlay_ms
        .is_some_and(|v| v < limits.sharpness_overlay_ms)
}

/// 4C fuer `sharpness_overlay_ms` (wie `merge_export_bg_retry`): der erste
/// Wert zaehlt, wenn er gruen war, sonst der der Wiederholung; eine
/// gescheiterte Wiederholung laesst den ersten Lauf stehen. Gate-Wert und
/// Kanten-Wert (`sharpness_overlay_edges_ms`) wechseln gemeinsam.
pub fn merge_loupe_overlay_retry(
    first: &BenchResult,
    retry: Option<f64>,
    retry_error: Option<String>,
    limits: &GateLimits,
) -> BenchResult {
    let gruen = first
        .loupe
        .sharpness_overlay_ms
        .is_some_and(|v| v < limits.sharpness_overlay_ms);
    if gruen || retry_error.is_some() {
        return first.clone();
    }
    let mut out = first.clone();
    out.loupe.sharpness_overlay_ms = retry;
    out.loupe.sharpness_overlay_edges_ms = retry;
    out
}

impl GateReport {
    /// Haengt alle Zeilen von `other` an.
    pub fn extend(&mut self, other: GateReport) {
        self.failures.extend(other.failures);
        self.warnings.extend(other.warnings);
        self.skips.extend(other.skips);
        self.reports.extend(other.reports);
    }
}

// ------------------------------------------------------------ Katalog (N6)

/// Grenzen von `lumen-bench catalog` (Spec N6 „Leistung“, Global
/// Constraints des Plans; nie lockern). G6 ist eine Untergrenze (MB/s bzw.
/// Prozent der Vergleichskopie, Messwert ≥ Grenze), alle anderen strikt
/// darunter. G6/G9 nach Manuel 2026-12-07 (G6 = A, G9 = C); G6 auf testbox
/// nur Bericht (Manuel 2026-12-08, G6 Runde 4 = A).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CatalogLimits {
    /// G1, hart.
    pub catalog_open_ms: f64,
    /// G1b, Warnung.
    pub catalog_open_10k_ms: f64,
    /// G1c, Warnung.
    pub app_start_ms: f64,
    /// G2, hart.
    pub grid_frame_p95_ms: f64,
    /// G2b, Warnung.
    pub grid_frame_max_ms: f64,
    /// G3, hart (GPU: Software-Adapter → SKIP mit Freigabe).
    pub thumb_visible_p95_ms: f64,
    /// G3b, hart (GPU).
    pub thumb_cached_p95_ms: f64,
    /// G4, hart.
    pub import_placeholders_ms: f64,
    /// G5, hart; `--quick` (1 000 Bilder) ein Fuenftel.
    pub import_thumbs_s: f64,
    /// G6 absolut, hart, Untergrenze; `None` = kein absolutes Gate
    /// (testbox, Manuel 2026-12-07: nur die Vergleichskopie zaehlt).
    pub card_copy_mb_s: Option<f64>,
    /// G6 relativ, Untergrenze: Lumen in Prozent der Vergleichskopie
    /// (dieselbe Karte je Datei dauerhaft mit SHA-256 auf dieselbe Platte im
    /// selben Lauf). Hart, ausser `card_copy_report_only`.
    pub card_copy_pct_of_baseline: f64,
    /// G6 nur berichten (`BERICHT G6 …`, nie Exit 1): testbox, Manuel
    /// 2026-12-08 (Runde 4 = A) — die DRAM-lose testbox-SSD (SLC-Cache bricht
    /// nach ~2 GB ein) bestimmt das Verhaeltnis, nicht Lumen. reference hart.
    pub card_copy_report_only: bool,
    /// G7, hart.
    pub query_p95_ms: f64,
    /// G8, hart.
    pub meta_batch_ms: f64,
    /// G9, hart (GPU-Zeitstempel): Frame-Set von `core_p95` unter Last.
    pub bg_core_p95: f64,
    /// G9e, hart (GPU-Zeitstempel): `FRAME_EDIT` unter Last.
    pub bg_edit_p95: f64,
    /// G9b, hart (GPU).
    pub bg_frame_latency_p95: f64,
    /// G10, Warnung: Zuwachs `rss_mb − rss_empty_mb`.
    pub rss_delta_mb: f64,
    /// `--allow-software`: G3/G3b/G9/G9b auf Software-Adaptern (bzw. G9 ohne
    /// Zeitstempel) als gezaehlter SKIP, sonst Fehler (wie `core_p95`).
    pub allow_software: bool,
}

/// Bilder im vollen G5-Lauf und mit `--quick`.
pub const IMPORT_THUMBS_FULL: u32 = 5_000;
pub const IMPORT_THUMBS_QUICK: u32 = 1_000;

impl GateProfile {
    /// Katalog-Grenzen je Profil; `quick` skaliert nur G5 (1 000 statt
    /// 5 000 Bilder), alle anderen Grenzen bleiben.
    pub fn catalog_limits(self, quick: bool) -> CatalogLimits {
        let mut l = match self {
            GateProfile::Testbox => CatalogLimits {
                catalog_open_ms: 500.0,
                catalog_open_10k_ms: 800.0,
                app_start_ms: 1500.0,
                grid_frame_p95_ms: 8.0,
                grid_frame_max_ms: 16.0,
                thumb_visible_p95_ms: 400.0,
                thumb_cached_p95_ms: 50.0,
                import_placeholders_ms: 2000.0,
                import_thumbs_s: 360.0,
                card_copy_mb_s: None,
                card_copy_pct_of_baseline: 90.0,
                card_copy_report_only: true,
                query_p95_ms: 10.0,
                meta_batch_ms: 50.0,
                bg_core_p95: 8.0,
                bg_edit_p95: 8.8,
                bg_frame_latency_p95: 12.0,
                rss_delta_mb: 400.0,
                allow_software: false,
            },
            GateProfile::Reference => CatalogLimits {
                catalog_open_ms: 200.0,
                catalog_open_10k_ms: 300.0,
                app_start_ms: 800.0,
                grid_frame_p95_ms: 4.0,
                grid_frame_max_ms: 10.0,
                thumb_visible_p95_ms: 150.0,
                thumb_cached_p95_ms: 33.0,
                import_placeholders_ms: 1000.0,
                import_thumbs_s: 180.0,
                card_copy_mb_s: Some(600.0),
                card_copy_pct_of_baseline: 90.0,
                card_copy_report_only: false,
                query_p95_ms: 5.0,
                meta_batch_ms: 25.0,
                bg_core_p95: 8.0,
                bg_edit_p95: 8.8,
                bg_frame_latency_p95: 10.0,
                rss_delta_mb: 400.0,
                allow_software: false,
            },
        };
        if quick {
            l.import_thumbs_s *= f64::from(IMPORT_THUMBS_QUICK) / f64::from(IMPORT_THUMBS_FULL);
        }
        l
    }
}

/// Messwerte von `lumen-bench catalog`; `None` = nicht gemessen (Fehler).
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogResult {
    pub catalog_open_ms: Option<f64>,
    pub catalog_open_10k_ms: Option<f64>,
    pub app_start_ms: Option<f64>,
    pub grid_frame_p95_ms: Option<f64>,
    pub grid_frame_max_ms: Option<f64>,
    pub thumb_visible_p95_ms: Option<f64>,
    pub thumb_cached_p95_ms: Option<f64>,
    pub import_placeholders_ms: Option<f64>,
    pub import_thumbs_s: Option<f64>,
    pub card_copy_mb_s: Option<f64>,
    /// Lumen in Prozent der Vergleichskopie desselben Laufs.
    pub card_copy_pct_of_baseline: Option<f64>,
    /// Vergleichskopie (Mittel davor/danach) in MB/s, fuer den G6-Bericht.
    pub card_copy_baseline_mb_s: Option<f64>,
    pub query_p95_ms: Option<f64>,
    pub meta_batch_ms: Option<f64>,
    pub bg_core_p95: Option<f64>,
    pub bg_edit_p95: Option<f64>,
    pub bg_frame_latency_p95: Option<f64>,
    /// RSS der App mit 10 000-Bilder-Bibliothek nach 200 Frames.
    pub rss_mb: Option<f64>,
    /// RSS der leeren App nach 200 Frames.
    pub rss_empty_mb: Option<f64>,
    /// Geraet mit `TIMESTAMP_QUERY` (sonst kein `bg_core_p95`/`bg_edit_p95`).
    pub timestamps: bool,
    pub adapter: AdapterSummary,
}

impl CatalogResult {
    /// G10: Zuwachs gegenueber der leeren App.
    pub fn rss_delta_mb(&self) -> Option<f64> {
        Some(self.rss_mb? - self.rss_empty_mb?)
    }
}

/// Ein Gate-Eintrag fuer `catalog-bench.json` (`value`, `limit`, `hard`, `ok`).
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    pub name: &'static str,
    pub value: Option<f64>,
    pub limit: f64,
    pub hard: bool,
    /// Untergrenze (G6): ok bei `value >= limit`.
    pub at_least: bool,
    /// Nur Bericht (G6 auf testbox): `ok` zeigt den Vergleich, aber weder
    /// Fehler noch Warnung.
    pub report_only: bool,
    pub ok: bool,
    /// Gezaehlter SKIP (Software-Adapter mit Freigabe).
    pub skipped: bool,
    /// Grund, warum der Wert auf diesem Geraet nicht messbar ist.
    pub unmeasurable: Option<&'static str>,
}

/// Grund, warum ein GPU-Wert nicht messbar ist: Software-Adapter (G3, G3b,
/// G9, G9e, G9b) bzw. Geraet ohne Zeitstempel (nur G9, G9e).
fn katalog_unmessbar(r: &CatalogResult, zeitstempel: bool) -> Option<&'static str> {
    if r.adapter.software || r.adapter.device_type == wgpu::DeviceType::Cpu {
        Some("Software-Adapter")
    } else if zeitstempel && !r.timestamps {
        Some("keine Zeitstempel")
    } else {
        None
    }
}

/// (Name, Wert, Grenze, hart, Untergrenze, GPU, Zeitstempel).
type RohEintrag = (&'static str, Option<f64>, f64, bool, bool, bool, bool);

/// Alle Eintraege in Ausgabe-Reihenfolge (G1 … G10): 16 auf testbox, 17
/// mit absolutem G6 (reference).
pub fn catalog_entries(r: &CatalogResult, l: &CatalogLimits) -> Vec<CatalogEntry> {
    let g6_absolut: Option<RohEintrag> = l.card_copy_mb_s.map(|g| {
        (
            "card_copy_mb_s",
            r.card_copy_mb_s,
            g,
            true,
            true,
            false,
            false,
        )
    });
    let mut roh: Vec<RohEintrag> = vec![
        (
            "catalog_open_ms",
            r.catalog_open_ms,
            l.catalog_open_ms,
            true,
            false,
            false,
            false,
        ),
        (
            "catalog_open_10k_ms",
            r.catalog_open_10k_ms,
            l.catalog_open_10k_ms,
            false,
            false,
            false,
            false,
        ),
        (
            "app_start_ms",
            r.app_start_ms,
            l.app_start_ms,
            false,
            false,
            false,
            false,
        ),
        (
            "grid_frame_p95_ms",
            r.grid_frame_p95_ms,
            l.grid_frame_p95_ms,
            true,
            false,
            false,
            false,
        ),
        (
            "grid_frame_max_ms",
            r.grid_frame_max_ms,
            l.grid_frame_max_ms,
            false,
            false,
            false,
            false,
        ),
        (
            "thumb_visible_p95_ms",
            r.thumb_visible_p95_ms,
            l.thumb_visible_p95_ms,
            true,
            false,
            true,
            false,
        ),
        (
            "thumb_cached_p95_ms",
            r.thumb_cached_p95_ms,
            l.thumb_cached_p95_ms,
            true,
            false,
            true,
            false,
        ),
        (
            "import_placeholders_ms",
            r.import_placeholders_ms,
            l.import_placeholders_ms,
            true,
            false,
            false,
            false,
        ),
        (
            "import_thumbs_s",
            r.import_thumbs_s,
            l.import_thumbs_s,
            true,
            false,
            false,
            false,
        ),
        (
            "card_copy_pct_of_baseline",
            r.card_copy_pct_of_baseline,
            l.card_copy_pct_of_baseline,
            !l.card_copy_report_only,
            true,
            false,
            false,
        ),
        (
            "query_p95_ms",
            r.query_p95_ms,
            l.query_p95_ms,
            true,
            false,
            false,
            false,
        ),
        (
            "meta_batch_ms",
            r.meta_batch_ms,
            l.meta_batch_ms,
            true,
            false,
            false,
            false,
        ),
        (
            "bg_core_p95",
            r.bg_core_p95,
            l.bg_core_p95,
            true,
            false,
            true,
            true,
        ),
        (
            "bg_edit_p95",
            r.bg_edit_p95,
            l.bg_edit_p95,
            true,
            false,
            true,
            true,
        ),
        (
            "bg_frame_latency_p95",
            r.bg_frame_latency_p95,
            l.bg_frame_latency_p95,
            true,
            false,
            true,
            false,
        ),
        (
            "rss_delta_mb",
            r.rss_delta_mb(),
            l.rss_delta_mb,
            false,
            false,
            false,
            false,
        ),
    ];
    // G6 absolut (falls vorhanden) direkt vor G6 relativ.
    let g6 = roh
        .iter()
        .position(|e| e.0 == "card_copy_pct_of_baseline")
        .unwrap_or(roh.len());
    if let Some(e) = g6_absolut {
        roh.insert(g6, e);
    }
    roh.into_iter()
        .map(|(name, value, limit, hard, at_least, gpu, zeitstempel)| {
            let unmeasurable = if gpu {
                katalog_unmessbar(r, zeitstempel)
            } else {
                None
            };
            let skipped = unmeasurable.is_some() && l.allow_software;
            let ok = unmeasurable.is_none()
                && value.is_some_and(|v| if at_least { v >= limit } else { v < limit });
            let report_only = name == "card_copy_pct_of_baseline" && l.card_copy_report_only;
            CatalogEntry {
                name,
                value,
                limit,
                hard,
                at_least,
                report_only,
                ok,
                skipped,
                unmeasurable,
            }
        })
        .collect()
}

/// Prueft die Katalog-Messung: fehlender Wert = Fehler (auch bei
/// Warn-Gates), verfehltes hartes Gate = Fehler, verfehltes Warn-Gate =
/// Warnung; unmessbare GPU-Werte wie `core_p95` (SKIP nur mit Freigabe).
/// Ein Nur-Bericht-Eintrag (G6 auf testbox) mit Wert ergibt genau eine
/// `BERICHT`-Zeile; ohne Wert bleibt er ein Fehler (die Messung muss laufen).
pub fn check_catalog(r: &CatalogResult, l: &CatalogLimits) -> GateReport {
    let mut rep = GateReport::default();
    for e in catalog_entries(r, l) {
        let einheit = match e.name {
            "import_thumbs_s" => "s",
            "card_copy_mb_s" => "MB/s",
            "card_copy_pct_of_baseline" => "%",
            "rss_delta_mb" => "MB",
            _ => "ms",
        };
        let vergleich = if e.at_least { "<" } else { "≥" };
        match (e.unmeasurable, e.value) {
            (Some(grund), _) if e.skipped => rep.skips.push(format!("SKIP {} ({grund})", e.name)),
            (Some(grund), _) => rep.failures.push(format!(
                "FEHLER {} fehlt ({grund}, --allow-software nicht gesetzt)",
                e.name
            )),
            (None, None) => rep.failures.push(format!(
                "FEHLER {} fehlt (keine Messung, Grenze {:.1} {einheit})",
                e.name, e.limit
            )),
            (None, Some(v)) if e.report_only => rep.reports.push(format!(
                "BERICHT G6 card_copy_mb_s {} MB/s, Vergleichskopie {} MB/s, \
                 Verhaeltnis {v:.2} % (Grenze {:.1} % nur Bericht)",
                zahl(r.card_copy_mb_s),
                zahl(r.card_copy_baseline_mb_s),
                e.limit
            )),
            (None, Some(_)) if e.ok => {}
            (None, Some(v)) if e.hard => rep.failures.push(format!(
                "FEHLER {} {v:.2} {einheit} {vergleich} Grenze {:.1} {einheit}",
                e.name, e.limit
            )),
            (None, Some(v)) => rep.warnings.push(format!(
                "WARNUNG {} {v:.0} {einheit} {vergleich} Grenze {:.1} {einheit}",
                e.name, e.limit
            )),
        }
    }
    rep
}

/// Zwei Nachkommastellen, fehlender Wert als `fehlt`.
fn zahl(v: Option<f64>) -> String {
    v.map_or_else(|| "fehlt".to_string(), |v| format!("{v:.2}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ergebnis(preview: f64, editable: f64, full: f64, core: f64) -> BenchResult {
        BenchResult {
            preview_ms: Some(preview),
            editable_ms: Some(editable),
            full_ms: Some(full),
            core_p95_ms: Some(core),
            timestamps: true,
            frame_error: None,
            drag_p95_ms: None,
            edit_p95_ms: Some(5.0),
            heavy_p95_ms: Some(6.0),
            heavy_drag_p95_ms: Some(4.0),
            edit_maskpass_p95_ms: None,
            heavy_maskpass_p95_ms: None,
            detail_p95_ms: Some(7.0),
            denoise_drag_ms: Some(12.0),
            denoise_proxy_ms: Some(90.0),
            denoise_pass_proxy_ms: None,
            denoise_pass_drag_ms: None,
            export_ms: Some(2000.0),
            export_web_ms: Some(900.0),
            export_bg_core_p95_ms: Some(6.0),
            export_error: None,
            export_bg_error: None,
            loupe: LoupeResult {
                prefetch_render_ms: Some(30.0),
                prefetch_render_denoise_ms: Some(150.0),
                zoom_tile_ms: Some(140.0),
                zoom_tile_denoise_ms: Some(300.0),
                sharpness_ms: Some(80.0),
                sharpness_tile_ms: Some(40.0),
                sharpness_overlay_ms: Some(0.5),
                sharpness_overlay_edges_ms: Some(0.5),
                sharpness_overlay_heat_ms: Some(0.4),
                error: None,
                gpu_error: None,
            },
            adapter: AdapterSummary {
                name: "AMD Radeon 680M (RADV REMBRANDT)".to_string(),
                device_type: wgpu::DeviceType::IntegratedGpu,
                backend: wgpu::Backend::Vulkan,
                software: false,
            },
        }
    }

    #[test]
    fn gate_meldet_jedes_verfehlte_ziel() {
        let r = check_gate(
            &ergebnis(160.0, 900.0, 1400.0, 7.0),
            &GateProfile::Reference.limits(),
        );
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert!(r.failures[0].contains("Vorschau"), "{}", r.failures[0]);
        assert!(r.failures[0].contains("150"), "{}", r.failures[0]);
        // Jede Stufe einzeln verfehlt -> je eine Zeile.
        let alle = check_gate(
            &ergebnis(150.0, 1250.0, 1500.0, 8.0),
            &GateProfile::Reference.limits(),
        );
        assert_eq!(alle.failures.len(), 4, "{:?}", alle.failures);
        for (zeile, wort) in
            alle.failures
                .iter()
                .zip(["Vorschau", "bearbeitbar", "voll", "core_p95"])
        {
            assert!(zeile.contains(wort), "{zeile}");
        }
    }

    /// Manuel 2026-12-09 (4C): ein rotes Frame-Gate im Einzellauf wird
    /// einmal wiederholt und zaehlt nur rot, wenn auch die Wiederholung rot
    /// ist; gruene Gates des ersten Laufs bleiben gruen.
    #[test]
    fn frame_gate_wiederholung_rot_nur_wenn_beide_rot() {
        let l = GateProfile::Testbox.limits();
        let mut erst = ergebnis(200.0, 1700.0, 1700.0, 7.3);
        erst.edit_p95_ms = Some(8.88);
        erst.heavy_p95_ms = Some(9.61);
        erst.detail_p95_ms = Some(9.63);
        assert!(frame_gate_failed(&check_gate(&erst, &l), &erst, &l));
        let mut wdh = ergebnis(210.0, 1800.0, 1800.0, 8.4);
        wdh.edit_p95_ms = Some(8.5);
        wdh.heavy_p95_ms = Some(9.7);
        wdh.detail_p95_ms = Some(9.2);
        let m = merge_frame_retry(&erst, &wdh, &l);
        // core_p95 war gruen: bleibt beim ersten Wert, auch wenn die
        // Wiederholung rot waere.
        assert_eq!(m.core_p95_ms, Some(7.3));
        assert_eq!(m.edit_p95_ms, Some(8.5));
        assert_eq!(m.heavy_p95_ms, Some(9.7));
        assert_eq!(m.detail_p95_ms, Some(9.2));
        // Decode-Werte bleiben vom ersten Lauf.
        assert_eq!(m.editable_ms, Some(1700.0));
        let r = check_gate(&m, &l);
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert!(
            r.failures[0].starts_with("FEHLER heavy_p95 9.70"),
            "{:?}",
            r.failures
        );
    }

    /// Nur Frame-Gates loesen die Wiederholung aus; reine Decode-Fehler,
    /// gruene Laeufe und SKIP (Software mit Freigabe) nicht. Eine
    /// gescheiterte Frame-Messung zaehlt als rot.
    #[test]
    fn frame_gate_rot_erkannt() {
        let l = GateProfile::Testbox.limits();
        let gruen = ergebnis(200.0, 1500.0, 1600.0, 7.0);
        assert!(!frame_gate_failed(&check_gate(&gruen, &l), &gruen, &l));
        let decode = ergebnis(400.0, 1500.0, 1600.0, 7.0);
        assert!(!frame_gate_failed(&check_gate(&decode, &l), &decode, &l));
        let mut fehler = ergebnis(200.0, 1500.0, 1600.0, 7.0);
        fehler.frame_error = Some("weg".into());
        assert!(frame_gate_failed(&check_gate(&fehler, &l), &fehler, &l));
        let sw = GateLimits {
            allow_software: true,
            ..l
        };
        let mut cpu = ergebnis(200.0, 1500.0, 1600.0, 40.0);
        cpu.adapter.software = true;
        assert!(!frame_gate_failed(&check_gate(&cpu, &sw), &cpu, &sw));
    }

    #[test]
    fn gate_gruen_ohne_meldung() {
        let r = check_gate(
            &ergebnis(100.0, 400.0, 1200.0, 5.0),
            &GateProfile::Reference.limits(),
        );
        assert_eq!(r, GateReport::default());
    }

    #[test]
    fn bearbeitbar_ueber_ziel_nur_warnung() {
        let r = check_gate(
            &ergebnis(100.0, 700.0, 1200.0, 5.0),
            &GateProfile::Reference.limits(),
        );
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
        assert!(r.warnings[0].contains("500"), "{}", r.warnings[0]);
        assert!(
            r.warnings[0].starts_with("WARNUNG bearbeitbar"),
            "{}",
            r.warnings[0]
        );
    }

    #[test]
    fn software_adapter_ohne_freigabe_ist_fehler() {
        // Final-Review N2: ohne --allow-software darf das harte core_p95-Ziel
        // nie still gruen werden (lavapipe-Rueckfall, GL ohne Zeitstempel).
        for profil in [GateProfile::Testbox, GateProfile::Reference] {
            let l = profil.limits();
            assert!(!l.allow_software);
            let mut cpu = ergebnis(100.0, 400.0, 1200.0, 40.0);
            cpu.adapter.device_type = wgpu::DeviceType::Cpu;
            let r = check_gate(&cpu, &l);
            assert!(r.skips.is_empty(), "{:?}", r.skips);
            assert_eq!(
                r.failures,
                FRAME_GATES
                    .map(|g| format!(
                        "FEHLER {g} fehlt (Software-Adapter, --allow-software nicht gesetzt)"
                    ))
                    .to_vec()
            );
            assert!(!only_decode_failed(&r, &cpu, &l));
            let mut ohne = ergebnis(100.0, 400.0, 1200.0, 0.0);
            ohne.core_p95_ms = None;
            ohne.timestamps = false;
            let r = check_gate(&ohne, &l);
            assert!(r.skips.is_empty(), "{:?}", r.skips);
            assert_eq!(
                r.failures,
                FRAME_GATES
                    .map(|g| format!(
                        "FEHLER {g} fehlt (keine Zeitstempel, --allow-software nicht gesetzt)"
                    ))
                    .to_vec()
            );
        }
    }

    #[test]
    fn software_adapter_ueberspringt_core() {
        let mut e = ergebnis(100.0, 400.0, 1200.0, 40.0);
        e.adapter.device_type = wgpu::DeviceType::Cpu;
        let frei = GateLimits {
            allow_software: true,
            ..GateProfile::Reference.limits()
        };
        let r = check_gate(&e, &frei);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(r.skips, skips("Software-Adapter"));
        // Software am Namen erkannt (Ruling 22), Typ meldet eine GPU.
        let mut name = ergebnis(100.0, 400.0, 1200.0, 40.0);
        name.adapter.software = true;
        let r = check_gate(&name, &frei);
        assert_eq!(r.skips, skips("Software-Adapter"));
        // Hardware ohne Zeitstempel: ebenfalls SKIP, mit eigenem Grund.
        let mut ohne = ergebnis(100.0, 400.0, 1200.0, 0.0);
        ohne.core_p95_ms = None;
        ohne.timestamps = false;
        let r = check_gate(&ohne, &frei);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(r.skips, skips("keine Zeitstempel"));
    }

    #[test]
    fn fehlende_messung_ist_fehler() {
        let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
        e.preview_ms = None;
        e.full_ms = None;
        let r = check_gate(&e, &GateProfile::Testbox.limits());
        assert_eq!(r.failures.len(), 2, "{:?}", r.failures);
        assert!(r.failures[0].contains("Vorschau") && r.failures[0].contains("fehlt"));
        assert!(r.failures[1].contains("voll") && r.failures[1].contains("fehlt"));
        // Zeitstempel da, aber kein core_p95 (weniger als 30 Werte) -> Fehler.
        let mut kein_core = ergebnis(100.0, 400.0, 1200.0, 5.0);
        kein_core.core_p95_ms = None;
        let r = check_gate(&kein_core, &GateProfile::Testbox.limits());
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert!(r.failures[0].contains("core_p95"), "{}", r.failures[0]);
        assert!(!only_decode_failed(
            &r,
            &kein_core,
            &GateProfile::Testbox.limits()
        ));
    }

    #[test]
    fn fehlgeschlagene_frame_messung_ist_fehler() {
        // Hardware mit Zeitstempeln, aber bench_frame scheitert: kein SKIP,
        // genau ein core_p95-Fehler mit dem Grund, keine Wiederholung.
        let l = GateProfile::Testbox.limits();
        let mut e = ergebnis(182.0, 1650.0, 1620.0, 0.0);
        e.core_p95_ms = None;
        e.frame_error = Some("Frame-Set ungueltig".to_string());
        let r = check_gate(&e, &l);
        assert!(r.skips.is_empty(), "{:?}", r.skips);
        assert_eq!(
            r.failures,
            FRAME_GATES
                .map(|g| format!("FEHLER {g} fehlt (Frame-Messung: Frame-Set ungueltig)"))
                .to_vec()
        );
        assert!(!only_decode_failed(&r, &e, &l));
        // Software-Adapter mit Freigabe bleibt SKIP, auch wenn die
        // Frame-Messung scheitert.
        e.adapter.device_type = wgpu::DeviceType::Cpu;
        let l = GateLimits {
            allow_software: true,
            ..l
        };
        let r = check_gate(&e, &l);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(r.skips, skips("Software-Adapter"));
    }

    /// Gates der Frame-Messung in Ausgabe-Reihenfolge.
    const FRAME_GATES: [&str; 7] = [
        "core_p95",
        "edit_p95",
        "heavy_p95",
        "heavy_drag_p95",
        "detail_p95",
        "denoise_drag_ms",
        "denoise_proxy_ms",
    ];

    fn skips(grund: &str) -> Vec<String> {
        FRAME_GATES.map(|g| format!("SKIP {g} ({grund})")).to_vec()
    }

    /// N8: `export_ms` auf reference hart < 3 000 ms; fehlt die Messung
    /// oder ist sie gescheitert, ist das ein Fehler; Software-Adapter wie
    /// `core_p95` (SKIP nur mit Freigabe).
    #[test]
    fn export_reference_hart() {
        let l = GateProfile::Reference.limits();
        let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
        e.export_ms = Some(2999.0);
        assert_eq!(check_export(&e, &l), GateReport::default());
        e.export_ms = Some(3000.0);
        let r = check_export(&e, &l);
        assert_eq!(
            r.failures,
            vec!["FEHLER export_ms 3000.00 ms ≥ Grenze 3000.0 ms".to_string()]
        );
        assert!(r.reports.is_empty(), "{:?}", r.reports);
        e.export_ms = None;
        let r = check_export(&e, &l);
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert!(
            r.failures[0].starts_with("FEHLER export_ms fehlt"),
            "{:?}",
            r.failures
        );
        e.export_error = Some("Decode kaputt".into());
        let r = check_export(&e, &l);
        assert_eq!(
            r.failures,
            vec![
                "FEHLER export_ms fehlt (Export-Messung: Decode kaputt)".to_string(),
                "FEHLER export_bg_core_p95 fehlt (Export-Messung: Decode kaputt)".to_string(),
            ]
        );
        // Software-Adapter: ohne Freigabe Fehler, mit Freigabe SKIP.
        let mut sw = ergebnis(100.0, 400.0, 1200.0, 40.0);
        sw.adapter.software = true;
        sw.export_ms = None;
        sw.export_bg_core_p95_ms = None;
        let r = check_export(&sw, &l);
        assert_eq!(
            r.failures,
            vec![
                "FEHLER export_ms fehlt (Software-Adapter, --allow-software nicht gesetzt)"
                    .to_string(),
                "FEHLER export_bg_core_p95 fehlt (Software-Adapter, --allow-software nicht gesetzt)"
                    .to_string(),
            ]
        );
        let frei = GateLimits {
            allow_software: true,
            ..l
        };
        let r = check_export(&sw, &frei);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(
            r.skips,
            vec![
                "SKIP export_ms (Software-Adapter)".to_string(),
                "SKIP export_bg_core_p95 (Software-Adapter)".to_string(),
            ]
        );
        // Der Bericht von check_gate bleibt unberuehrt (eigene Pruefung).
        let mut rot = ergebnis(100.0, 400.0, 1200.0, 5.0);
        rot.export_ms = Some(5000.0);
        assert_eq!(check_gate(&rot, &l), GateReport::default());
    }

    /// N8: auf testbox ist `export_ms` nur Bericht (nie Exit 1), ein
    /// fehlender Wert bleibt Fehler.
    #[test]
    fn export_testbox_bericht() {
        let l = GateProfile::Testbox.limits();
        let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
        e.export_ms = Some(4321.4);
        let r = check_export(&e, &l);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(
            r.reports,
            vec![
                "BERICHT export_ms 4321 ms (Grenze reference 3000 ms, hier nur Bericht)"
                    .to_string()
            ]
        );
        e.export_ms = None;
        let r = check_export(&e, &l);
        assert!(r.reports.is_empty(), "{:?}", r.reports);
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert!(
            r.failures[0].starts_with("FEHLER export_ms fehlt"),
            "{:?}",
            r.failures
        );
        // export_web_ms ist nie ein Gate.
        let mut w = ergebnis(100.0, 400.0, 1200.0, 5.0);
        w.export_web_ms = Some(99_999.0);
        assert!(check_export(&w, &l).failures.is_empty());
        // Zusammenfuehren mit check_gate.
        let mut g = check_gate(&w, &l);
        g.extend(check_export(&w, &l));
        assert!(g.failures.is_empty(), "{:?}", g.failures);
        assert_eq!(g.reports.len(), 1, "{:?}", g.reports);
    }

    /// N8: `export_bg_core_p95` < 8 ms hart auf beiden Profilen.
    #[test]
    fn export_bg_hart_beide() {
        for profil in [GateProfile::Testbox, GateProfile::Reference] {
            let l = profil.limits();
            let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
            e.export_bg_core_p95_ms = Some(7.99);
            assert!(check_export(&e, &l).failures.is_empty(), "{profil}");
            e.export_bg_core_p95_ms = Some(8.0);
            let r = check_export(&e, &l);
            assert_eq!(
                r.failures,
                vec!["FEHLER export_bg_core_p95 8.00 ms ≥ Grenze 8.0 ms".to_string()],
                "{profil}"
            );
            e.export_bg_core_p95_ms = None;
            let r = check_export(&e, &l);
            assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
            assert!(r.failures[0].starts_with("FEHLER export_bg_core_p95 fehlt"));
            // Keine Zeitstempel: wie core_p95.
            let mut ohne = ergebnis(100.0, 400.0, 1200.0, 0.0);
            ohne.timestamps = false;
            let r = check_export(&ohne, &l);
            assert!(
                r.failures
                    .iter()
                    .all(|z| z.contains("keine Zeitstempel, --allow-software nicht gesetzt")),
                "{:?}",
                r.failures
            );
            assert_eq!(r.failures.len(), 2, "{:?}", r.failures);
        }
    }

    /// Fixrunde Task 10 (Ruling: `export_bg_core_p95` ist ein GPU-Frame-Gate
    /// unter 4C): rot oder fehlend loest unter `--retry-red-frames` genau
    /// eine Wiederholung der Last-Messung aus; je Gate zaehlt der erste Wert,
    /// wenn er gruen war, sonst der der Wiederholung. Rot nur, wenn beide rot.
    #[test]
    fn export_bg_wiederholung_rot_nur_wenn_beide_rot() {
        let l = GateProfile::Testbox.limits();
        let mut erst = ergebnis(200.0, 1700.0, 1700.0, 7.3);
        assert!(!export_bg_failed(&erst, &l), "gruen");
        erst.export_bg_core_p95_ms = Some(8.05);
        assert!(export_bg_failed(&erst, &l));
        // Wiederholung gruen: zaehlt, Serie Voll/Web bleibt vom ersten Lauf.
        let m = merge_export_bg_retry(&erst, Some(7.8), None, &l);
        assert_eq!(m.export_bg_core_p95_ms, Some(7.8));
        assert_eq!(m.export_ms, erst.export_ms);
        assert!(check_export(&m, &l).failures.is_empty());
        // Wiederholung auch rot: rot (Wert der Wiederholung).
        let m = merge_export_bg_retry(&erst, Some(8.2), None, &l);
        let r = check_export(&m, &l);
        assert_eq!(
            r.failures,
            vec!["FEHLER export_bg_core_p95 8.20 ms ≥ Grenze 8.0 ms".to_string()]
        );
        // Gescheiterte Wiederholung laesst den ersten Lauf stehen.
        let m = merge_export_bg_retry(&erst, None, Some("weg".into()), &l);
        assert_eq!(m.export_bg_core_p95_ms, Some(8.05));
        assert_eq!(m.export_bg_error, None);
        // Gruener erster Lauf bleibt, auch wenn die Wiederholung rot waere.
        let mut gruen = erst.clone();
        gruen.export_bg_core_p95_ms = Some(7.9);
        let m = merge_export_bg_retry(&gruen, Some(9.0), None, &l);
        assert_eq!(m.export_bg_core_p95_ms, Some(7.9));
        // Gescheiterte Last-Messung des ersten Laufs: rot, die Wiederholung
        // ersetzt sie; nur export_bg_core_p95 ist betroffen.
        let mut kaputt = erst.clone();
        kaputt.export_bg_core_p95_ms = None;
        kaputt.export_bg_error = Some("nur 150 gemessene Frames".into());
        let r = check_export(&kaputt, &l);
        assert_eq!(
            r.failures,
            vec![
                "FEHLER export_bg_core_p95 fehlt (Last-Messung: nur 150 gemessene Frames)"
                    .to_string()
            ]
        );
        assert_eq!(
            r.reports.len(),
            1,
            "export_ms bleibt Bericht: {:?}",
            r.reports
        );
        assert!(export_bg_failed(&kaputt, &l));
        let m = merge_export_bg_retry(&kaputt, Some(7.7), None, &l);
        assert_eq!(m.export_bg_core_p95_ms, Some(7.7));
        assert_eq!(m.export_bg_error, None);
        assert!(check_export(&m, &l).failures.is_empty());
        // Keine Wiederholung: Serie gescheitert, Software-Adapter (mit und
        // ohne Freigabe), keine Zeitstempel.
        let mut serie = erst.clone();
        serie.export_error = Some("Decode kaputt".into());
        assert!(!export_bg_failed(&serie, &l));
        let mut sw = erst.clone();
        sw.adapter.software = true;
        assert!(!export_bg_failed(&sw, &l));
        let mut ohne = erst.clone();
        ohne.timestamps = false;
        assert!(!export_bg_failed(&ohne, &l));
    }

    #[test]
    fn heavy_mit_toleranz() {
        let l = GateProfile::Testbox.limits();
        let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
        e.heavy_p95_ms = Some(9.5);
        assert!(check_gate(&e, &l).failures.is_empty());
        e.heavy_p95_ms = Some(9.6);
        let r = check_gate(&e, &l);
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert!(r.failures[0].contains("heavy_p95"), "{}", r.failures[0]);
        assert!(r.failures[0].contains("9.6"), "{}", r.failures[0]);
        assert!(!only_decode_failed(&r, &e, &l));
    }

    #[test]
    fn edit_gate_hart() {
        for profil in [GateProfile::Testbox, GateProfile::Reference] {
            let l = profil.limits();
            let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
            // Manuel E2 = A: 8 ms + 10 % = 8,8 ms auf beiden Profilen.
            e.edit_p95_ms = Some(8.79);
            assert!(check_gate(&e, &l).failures.is_empty());
            e.edit_p95_ms = Some(8.8);
            let r = check_gate(&e, &l);
            assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
            assert!(r.failures[0].contains("edit_p95"), "{}", r.failures[0]);
            assert!(r.failures[0].contains("8.8 ms"), "{}", r.failures[0]);
            assert!(!only_decode_failed(&r, &e, &l));
        }
    }

    #[test]
    fn heavy_drag_gate_hart() {
        for profil in [GateProfile::Testbox, GateProfile::Reference] {
            let l = profil.limits();
            let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
            e.heavy_drag_p95_ms = Some(7.99);
            assert!(check_gate(&e, &l).failures.is_empty());
            e.heavy_drag_p95_ms = Some(8.0);
            let r = check_gate(&e, &l);
            assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
            assert!(
                r.failures[0].contains("heavy_drag_p95"),
                "{}",
                r.failures[0]
            );
            assert!(r.failures[0].contains("8.0 ms"), "{}", r.failures[0]);
        }
    }

    #[test]
    fn neue_gates_fehlen_ist_fehler() {
        // Hardware mit Zeitstempeln, aber keine Messung der neuen Sets
        // (vor Task 2): je Gate eine FEHLER-Zeile, keine Wiederholung.
        let l = GateProfile::Testbox.limits();
        let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
        e.edit_p95_ms = None;
        e.heavy_p95_ms = None;
        e.heavy_drag_p95_ms = None;
        // N5: detail_p95, denoise_drag_ms, denoise_proxy_ms ebenso.
        e.detail_p95_ms = None;
        e.denoise_drag_ms = None;
        e.denoise_proxy_ms = None;
        let r = check_gate(&e, &l);
        assert!(r.skips.is_empty(), "{:?}", r.skips);
        assert_eq!(r.failures.len(), 6, "{:?}", r.failures);
        for (zeile, gate) in r.failures.iter().zip(&FRAME_GATES[1..]) {
            assert!(
                zeile.starts_with(&format!("FEHLER {gate} fehlt")),
                "{zeile}"
            );
        }
        assert!(!only_decode_failed(&r, &e, &l));
    }

    #[test]
    fn neue_gates_software_skip() {
        let mut e = ergebnis(100.0, 400.0, 1200.0, 40.0);
        e.adapter.device_type = wgpu::DeviceType::Cpu;
        e.edit_p95_ms = Some(40.0);
        e.heavy_p95_ms = None;
        e.heavy_drag_p95_ms = Some(40.0);
        e.detail_p95_ms = Some(40.0);
        e.denoise_drag_ms = None;
        e.denoise_proxy_ms = Some(400.0);
        let frei = GateLimits {
            allow_software: true,
            ..GateProfile::Testbox.limits()
        };
        let r = check_gate(&e, &frei);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        let neu: Vec<_> = r
            .skips
            .iter()
            .filter(|z| !z.contains("core_p95"))
            .cloned()
            .collect();
        assert_eq!(neu, skips("Software-Adapter")[1..].to_vec());
    }

    #[test]
    fn detail_gate_hart() {
        for profil in [GateProfile::Testbox, GateProfile::Reference] {
            let l = profil.limits();
            let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
            // Manuel 2: detail_p95 < 9,6 ms auf beiden Profilen.
            e.detail_p95_ms = Some(9.59);
            assert!(check_gate(&e, &l).failures.is_empty());
            e.detail_p95_ms = Some(9.6);
            let r = check_gate(&e, &l);
            assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
            assert!(r.failures[0].contains("detail_p95"), "{}", r.failures[0]);
            assert!(r.failures[0].contains("9.6 ms"), "{}", r.failures[0]);
            assert!(!only_decode_failed(&r, &e, &l));
        }
    }

    #[test]
    fn denoise_gates_hart() {
        for profil in [GateProfile::Testbox, GateProfile::Reference] {
            let l = profil.limits();
            for (name, grenze) in [
                ("denoise_drag_ms", l.denoise_drag_ms),
                ("denoise_proxy_ms", l.denoise_proxy_ms),
            ] {
                let setze = |e: &mut BenchResult, v: f64| match name {
                    "denoise_drag_ms" => e.denoise_drag_ms = Some(v),
                    _ => e.denoise_proxy_ms = Some(v),
                };
                let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
                setze(&mut e, grenze - 0.01);
                assert!(check_gate(&e, &l).failures.is_empty(), "{name}");
                setze(&mut e, grenze);
                let r = check_gate(&e, &l);
                assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
                assert!(
                    r.failures[0].starts_with(&format!("FEHLER {name} ")),
                    "{}",
                    r.failures[0]
                );
                assert!(
                    r.failures[0].contains(&format!("{grenze:.1} ms")),
                    "{}",
                    r.failures[0]
                );
                assert!(!only_decode_failed(&r, &e, &l));
            }
        }
    }

    #[test]
    fn diagnose_nicht_im_gate() {
        let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
        e.denoise_pass_proxy_ms = Some(500.0);
        e.denoise_pass_drag_ms = Some(500.0);
        let r = check_gate(&e, &GateProfile::Testbox.limits());
        assert_eq!(r, GateReport::default());
    }

    #[test]
    fn grenze_mit_nachkomma() {
        let mut f = Vec::new();
        stufe(&mut f, "heavy_p95", Some(9.7), 9.6);
        stufe(&mut f, "heavy_p95", None, 9.6);
        assert_eq!(f.len(), 2, "{f:?}");
        assert!(f.iter().all(|z| z.contains("9.6 ms")), "{f:?}");
        assert!(!f.iter().any(|z| z.contains("10 ms")), "{f:?}");
        // edit_p95 seit E2 = A: 8,8 ms, nicht „9 ms“.
        let l = GateProfile::Testbox.limits();
        let mut e = Vec::new();
        stufe(&mut e, "edit_p95", Some(9.0), l.edit_p95_ms);
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("8.8 ms"), "{e:?}");
    }

    #[test]
    fn zeitstempel_kommen_vom_geraet() {
        assert!(device_timestamps(wgpu::Features::TIMESTAMP_QUERY));
        assert!(!device_timestamps(wgpu::Features::empty()));
    }

    #[test]
    fn wiederholung_nur_bei_decode_fehlern() {
        let l = GateProfile::Testbox.limits();
        let decode = ergebnis(400.0, 400.0, 1200.0, 5.0);
        assert!(only_decode_failed(&check_gate(&decode, &l), &decode, &l));
        let core = ergebnis(400.0, 400.0, 1200.0, 9.0);
        assert!(!only_decode_failed(&check_gate(&core, &l), &core, &l));
        let gruen = ergebnis(100.0, 400.0, 1200.0, 5.0);
        assert!(!only_decode_failed(&check_gate(&gruen, &l), &gruen, &l));
    }

    #[test]
    fn ziel_bearbeitbar_eigenes_feld() {
        // F8: Warnziel je Profil, nicht mehr Grenze/2 (Reference waere 625).
        let l = GateProfile::Reference.limits();
        let r = check_gate(&ergebnis(100.0, 700.0, 1200.0, 5.0), &l);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
        assert!(r.warnings[0].contains("500"), "{}", r.warnings[0]);
        let r = check_gate(&ergebnis(100.0, 1200.0, 1200.0, 5.0), &l);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        let r = check_gate(&ergebnis(100.0, 1300.0, 1200.0, 5.0), &l);
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert!(r.failures[0].contains("1250"), "{}", r.failures[0]);
        // testbox: Ziel 1000 bei Grenze 2000.
        let r = check_gate(
            &ergebnis(100.0, 1200.0, 1200.0, 5.0),
            &GateProfile::Testbox.limits(),
        );
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
        assert!(r.warnings[0].contains("1000"), "{}", r.warnings[0]);
    }

    /// N7 Task 16: die fuenf Lupen-Gates auf beiden Profilen (Grenzen aus
    /// Task 1 nach Manuels Entscheidung 2026-12-15), strikt darunter; rot
    /// ab der Grenze; fehlender Wert oder gescheiterte Messung = Fehler;
    /// Software-Adapter wie `core_p95` (SKIP nur mit `--allow-software`);
    /// `prefetch_render_denoise_ms` und `sharpness_tile_ms` nur Bericht.
    #[test]
    fn neue_gates_beide_profile() {
        let grenzen = [
            (GateProfile::Testbox, [40.0, 250.0, 700.0, 150.0, 1.7]),
            (GateProfile::Reference, [40.0, 150.0, 350.0, 95.0, 0.8]),
        ];
        let namen = LOUPE_GATES;
        for (profil, g) in grenzen {
            let l = profil.limits();
            assert_eq!(
                [
                    l.prefetch_render_ms,
                    l.zoom_tile_ms,
                    l.zoom_tile_denoise_ms,
                    l.sharpness_ms,
                    l.sharpness_overlay_ms,
                ],
                g,
                "{profil}"
            );
            let setzen = |e: &mut BenchResult, i: usize, v: Option<f64>| match i {
                0 => e.loupe.prefetch_render_ms = v,
                1 => e.loupe.zoom_tile_ms = v,
                2 => e.loupe.zoom_tile_denoise_ms = v,
                3 => e.loupe.sharpness_ms = v,
                _ => e.loupe.sharpness_overlay_ms = v,
            };
            // Knapp darunter: gruen, zwei Berichtszeilen.
            let mut e = ergebnis(100.0, 400.0, 1200.0, 5.0);
            for (i, grenze) in g.iter().enumerate() {
                setzen(&mut e, i, Some(grenze - 0.01));
            }
            let r = check_loupe(&e, &l);
            assert!(r.failures.is_empty(), "{profil}: {:?}", r.failures);
            assert!(r.skips.is_empty(), "{:?}", r.skips);
            assert_eq!(r.reports.len(), 2, "{:?}", r.reports);
            assert!(
                r.reports[0].starts_with("BERICHT prefetch_render_denoise_ms 150.00 ms"),
                "{:?}",
                r.reports
            );
            assert!(
                r.reports[1].starts_with("BERICHT sharpness_tile_ms 40.00 ms"),
                "{:?}",
                r.reports
            );
            // Je Gate einzeln an der Grenze: genau eine FEHLER-Zeile.
            for (i, grenze) in g.iter().enumerate() {
                let mut rot = e.clone();
                setzen(&mut rot, i, Some(*grenze));
                let r = check_loupe(&rot, &l);
                assert_eq!(
                    r.failures.len(),
                    1,
                    "{profil} {}: {:?}",
                    namen[i],
                    r.failures
                );
                assert!(
                    r.failures[0].starts_with(&format!("FEHLER {} ", namen[i])),
                    "{:?}",
                    r.failures
                );
                // Fehlender Wert ist ein Fehler.
                setzen(&mut rot, i, None);
                let r = check_loupe(&rot, &l);
                assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
                assert!(
                    r.failures[0].starts_with(&format!("FEHLER {} fehlt", namen[i])),
                    "{:?}",
                    r.failures
                );
            }
            // Gescheiterte Messung: alle fuenf fehlen.
            let mut kaputt = e.clone();
            kaputt.loupe.error = Some("Decode kaputt".into());
            let r = check_loupe(&kaputt, &l);
            assert_eq!(
                r.failures,
                namen
                    .iter()
                    .map(|n| format!("FEHLER {n} fehlt (Lupen-Messung: Decode kaputt)"))
                    .collect::<Vec<_>>()
            );
            // Software-Adapter: die vier GPU-Gates ohne Freigabe Fehler, mit
            // Freigabe SKIP; das CPU-Gate `sharpness_ms` zaehlt immer.
            let gpu_namen = [namen[0], namen[1], namen[2], namen[4]];
            let mut sw = e.clone();
            sw.adapter.device_type = wgpu::DeviceType::Cpu;
            sw.loupe.sharpness_overlay_ms = Some(40.0);
            let r = check_loupe(&sw, &l);
            assert_eq!(
                r.failures,
                gpu_namen
                    .iter()
                    .map(|n| format!(
                        "FEHLER {n} fehlt (Software-Adapter, --allow-software nicht gesetzt)"
                    ))
                    .collect::<Vec<_>>()
            );
            assert!(r.skips.is_empty());
            let frei = GateLimits {
                allow_software: true,
                ..l
            };
            let r = check_loupe(&sw, &frei);
            assert!(r.failures.is_empty(), "{:?}", r.failures);
            assert_eq!(
                r.skips,
                gpu_namen
                    .iter()
                    .map(|n| format!("SKIP {n} (Software-Adapter)"))
                    .collect::<Vec<_>>()
            );
            assert!(
                r.reports
                    .iter()
                    .any(|z| z.starts_with("BERICHT sharpness_tile_ms 40.00 ms")),
                "{:?}",
                r.reports
            );
            // Keine Zeitstempel: dasselbe.
            let mut ohne = e.clone();
            ohne.timestamps = false;
            assert_eq!(check_loupe(&ohne, &l).failures.len(), 4);
            assert_eq!(check_loupe(&ohne, &frei).skips.len(), 4);
            // Nur `sharpness_overlay_ms` ist ein GPU-Frame-Gate
            // (`--retry-red-frames`), die anderen vier nicht.
            let mut ov = e.clone();
            ov.loupe.sharpness_overlay_ms = Some(g[4]);
            assert!(loupe_overlay_failed(&ov, &l));
            let mut zt = e.clone();
            zt.loupe.zoom_tile_ms = Some(g[1]);
            assert!(!loupe_overlay_failed(&zt, &l));
            assert!(!loupe_overlay_failed(&e, &l));
            // 4C: gruener Erstwert bleibt, sonst zaehlt die Wiederholung.
            let m = merge_loupe_overlay_retry(&ov, Some(g[4] - 0.1), None, &l);
            assert_eq!(m.loupe.sharpness_overlay_ms, Some(g[4] - 0.1));
            assert!(check_loupe(&m, &l).failures.is_empty());
            let m = merge_loupe_overlay_retry(&ov, None, Some("weg".into()), &l);
            assert_eq!(m, ov, "gescheiterte Wiederholung laesst den Erstlauf");
            let m = merge_loupe_overlay_retry(&e, Some(99.0), None, &l);
            assert_eq!(m, e, "gruener Erstwert bleibt");
        }
    }

    /// Abschluss-Review R1 tooling: `sharpness_ms` ist reine CPU-Zeit und
    /// folgt nicht der `core_p95`-Regel; Software-Adapter (WARP) und
    /// fehlende Zeitstempel in Encodern betreffen nur die vier GPU-Gates.
    #[test]
    fn lupen_cpu_gate_unabhaengig_von_adapter_und_stempel() {
        let l = GateProfile::Testbox.limits();
        let frei = GateLimits {
            allow_software: true,
            ..l
        };
        let gpu_namen = [
            LOUPE_GATES[0],
            LOUPE_GATES[1],
            LOUPE_GATES[2],
            LOUPE_GATES[4],
        ];
        let e = ergebnis(100.0, 400.0, 1200.0, 5.0);
        // WARP mit Freigabe: GPU-Gates SKIP, `sharpness_ms` geprueft.
        let mut sw = e.clone();
        sw.adapter.software = true;
        sw.loupe = LoupeResult {
            sharpness_ms: Some(l.sharpness_ms),
            sharpness_tile_ms: Some(60.0),
            ..LoupeResult::default()
        };
        let r = check_loupe(&sw, &frei);
        assert_eq!(
            r.failures,
            vec![format!(
                "FEHLER sharpness_ms {:.2} ms ≥ Grenze {:.1} ms",
                l.sharpness_ms, l.sharpness_ms
            )]
        );
        assert_eq!(r.skips.len(), 4, "{:?}", r.skips);
        sw.loupe.sharpness_ms = Some(l.sharpness_ms - 1.0);
        let r = check_loupe(&sw, &frei);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(
            r.reports
                .iter()
                .any(|z| z.starts_with("BERICHT sharpness_tile_ms 60.00 ms")),
            "{:?}",
            r.reports
        );
        // WARP ohne CPU-Messung: `sharpness_ms` fehlt = Fehler, auch mit
        // Freigabe (die Freigabe gilt nur fuer GPU-Gates).
        sw.loupe.sharpness_ms = None;
        let r = check_loupe(&sw, &frei);
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert!(r.failures[0].starts_with("FEHLER sharpness_ms fehlt"));
        // Hardware ohne Zeitstempel in Encodern: nur die GPU-Gates rot,
        // Grund GPU-Messung; `sharpness_ms` gruen.
        let mut st = e.clone();
        st.loupe = LoupeResult {
            sharpness_ms: Some(80.0),
            sharpness_tile_ms: Some(40.0),
            gpu_error: Some("keine Zeitstempel in Encodern".into()),
            ..LoupeResult::default()
        };
        let r = check_loupe(&st, &l);
        assert_eq!(
            r.failures,
            gpu_namen
                .iter()
                .map(|n| format!(
                    "FEHLER {n} fehlt (Lupen-GPU-Messung: keine Zeitstempel in Encodern)"
                ))
                .collect::<Vec<_>>()
        );
        assert!(!loupe_overlay_failed(&st, &l), "keine 4C-Wiederholung");
        // Gescheiterter Decode auf WARP mit Freigabe: GPU-Gates SKIP,
        // `sharpness_ms` Fehler mit Grund.
        let mut kaputt = sw.clone();
        kaputt.loupe = LoupeResult {
            error: Some("Decode kaputt".into()),
            ..LoupeResult::default()
        };
        let r = check_loupe(&kaputt, &frei);
        assert_eq!(
            r.failures,
            vec!["FEHLER sharpness_ms fehlt (Lupen-Messung: Decode kaputt)".to_string()]
        );
        assert_eq!(r.skips.len(), 4, "{:?}", r.skips);
    }

    #[test]
    fn profile_werte() {
        assert_eq!(
            GateProfile::Reference.limits(),
            GateLimits {
                preview_ms: 150.0,
                editable_ms: 1250.0,
                editable_target_ms: 500.0,
                full_ms: 1500.0,
                core_p95_ms: 8.0,
                edit_p95_ms: 8.8,
                heavy_p95_ms: 9.6,
                heavy_drag_p95_ms: 8.0,
                detail_p95_ms: 9.6,
                denoise_drag_ms: 16.0,
                denoise_proxy_ms: 114.0,
                export_ms: 3000.0,
                export_report_only: false,
                export_bg_core_p95_ms: 8.0,
                prefetch_render_ms: 40.0,
                zoom_tile_ms: 150.0,
                zoom_tile_denoise_ms: 350.0,
                sharpness_ms: 95.0,
                sharpness_overlay_ms: 0.8,
                allow_software: false,
            }
        );
        assert_eq!(
            GateProfile::Testbox.limits(),
            GateLimits {
                preview_ms: 300.0,
                editable_ms: 2000.0,
                editable_target_ms: 1000.0,
                full_ms: 3000.0,
                core_p95_ms: 8.0,
                edit_p95_ms: 8.8,
                heavy_p95_ms: 9.6,
                heavy_drag_p95_ms: 8.0,
                detail_p95_ms: 9.6,
                denoise_drag_ms: 16.0,
                denoise_proxy_ms: 114.0,
                export_ms: 3000.0,
                export_report_only: true,
                export_bg_core_p95_ms: 8.0,
                prefetch_render_ms: 40.0,
                zoom_tile_ms: 250.0,
                zoom_tile_denoise_ms: 700.0,
                sharpness_ms: 150.0,
                sharpness_overlay_ms: 1.7,
                allow_software: false,
            }
        );
    }

    #[test]
    fn profil_namen() {
        assert_eq!(GateProfile::parse("reference"), Ok(GateProfile::Reference));
        assert_eq!(GateProfile::parse("testbox"), Ok(GateProfile::Testbox));
        let e = GateProfile::parse("foo").unwrap_err();
        assert!(
            e.contains("reference") && e.contains("testbox") && e.contains("foo"),
            "{e}"
        );
        assert_eq!(GateProfile::Testbox.to_string(), "testbox");
    }
}

#[cfg(test)]
mod catalog_tests {
    use super::*;

    /// Alle Werte gruen fuer beide Profile (unter den Reference-Grenzen).
    fn gruen() -> CatalogResult {
        CatalogResult {
            catalog_open_ms: Some(150.0),
            catalog_open_10k_ms: Some(250.0),
            app_start_ms: Some(700.0),
            grid_frame_p95_ms: Some(2.0),
            grid_frame_max_ms: Some(6.0),
            thumb_visible_p95_ms: Some(120.0),
            thumb_cached_p95_ms: Some(20.0),
            import_placeholders_ms: Some(400.0),
            import_thumbs_s: Some(30.0),
            card_copy_mb_s: Some(700.0),
            card_copy_pct_of_baseline: Some(95.0),
            card_copy_baseline_mb_s: Some(736.84),
            query_p95_ms: Some(4.0),
            meta_batch_ms: Some(10.0),
            bg_core_p95: Some(7.0),
            bg_edit_p95: Some(8.0),
            bg_frame_latency_p95: Some(9.0),
            rss_mb: Some(500.0),
            rss_empty_mb: Some(300.0),
            timestamps: true,
            adapter: AdapterSummary {
                name: "Intel(R) UHD Graphics 630 (CFL GT2)".to_string(),
                device_type: wgpu::DeviceType::IntegratedGpu,
                backend: wgpu::Backend::Vulkan,
                software: false,
            },
        }
    }

    #[test]
    fn catalog_profile_werte() {
        let t = GateProfile::Testbox.catalog_limits(false);
        assert_eq!(
            (
                t.catalog_open_ms,
                t.catalog_open_10k_ms,
                t.app_start_ms,
                t.grid_frame_p95_ms,
                t.grid_frame_max_ms,
                t.thumb_visible_p95_ms,
                t.thumb_cached_p95_ms,
            ),
            (500.0, 800.0, 1500.0, 8.0, 16.0, 400.0, 50.0)
        );
        assert_eq!(
            (
                t.import_placeholders_ms,
                t.import_thumbs_s,
                t.card_copy_pct_of_baseline,
                t.query_p95_ms,
                t.meta_batch_ms,
                t.bg_core_p95,
                t.bg_edit_p95,
                t.bg_frame_latency_p95,
                t.rss_delta_mb,
            ),
            (2000.0, 360.0, 90.0, 10.0, 50.0, 8.0, 8.8, 12.0, 400.0)
        );
        // G6 auf testbox nur relativ (Manuel 2026-12-07, G6 = A) und nur
        // Bericht (Manuel 2026-12-08, Runde 4 = A); reference hart.
        assert_eq!(t.card_copy_mb_s, None);
        assert!(t.card_copy_report_only);
        assert!(!t.allow_software);
        let r = GateProfile::Reference.catalog_limits(false);
        assert_eq!(
            (
                r.catalog_open_ms,
                r.catalog_open_10k_ms,
                r.app_start_ms,
                r.grid_frame_p95_ms,
                r.grid_frame_max_ms,
                r.thumb_visible_p95_ms,
                r.thumb_cached_p95_ms,
            ),
            (200.0, 300.0, 800.0, 4.0, 10.0, 150.0, 33.0)
        );
        assert_eq!(
            (
                r.import_placeholders_ms,
                r.import_thumbs_s,
                r.card_copy_mb_s,
                r.card_copy_pct_of_baseline,
                r.query_p95_ms,
                r.meta_batch_ms,
                r.bg_core_p95,
                r.bg_edit_p95,
                r.bg_frame_latency_p95,
                r.rss_delta_mb,
            ),
            (
                1000.0,
                180.0,
                Some(600.0),
                90.0,
                5.0,
                25.0,
                8.0,
                8.8,
                10.0,
                400.0
            )
        );
        assert!(!r.card_copy_report_only);
        // Gruene Werte: kein Befund (testbox nur die G6-Berichtszeile), 16
        // (testbox) bzw. 17 (reference, mit absolutem G6) Eintraege fuer
        // catalog-bench.json.
        for (p, n, berichte) in [
            (GateProfile::Testbox, 16, 1),
            (GateProfile::Reference, 17, 0),
        ] {
            let l = p.catalog_limits(false);
            let rep = check_catalog(&gruen(), &l);
            assert!(
                rep.failures.is_empty() && rep.warnings.is_empty() && rep.skips.is_empty(),
                "{rep:?}"
            );
            assert_eq!(rep.reports.len(), berichte, "{:?}", rep.reports);
            let e = catalog_entries(&gruen(), &l);
            assert_eq!(e.len(), n, "{e:?}");
            assert!(e.iter().all(|e| e.ok && !e.skipped), "{e:?}");
        }
        let namen: Vec<&str> = catalog_entries(&gruen(), &r)
            .iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            namen,
            [
                "catalog_open_ms",
                "catalog_open_10k_ms",
                "app_start_ms",
                "grid_frame_p95_ms",
                "grid_frame_max_ms",
                "thumb_visible_p95_ms",
                "thumb_cached_p95_ms",
                "import_placeholders_ms",
                "import_thumbs_s",
                "card_copy_mb_s",
                "card_copy_pct_of_baseline",
                "query_p95_ms",
                "meta_batch_ms",
                "bg_core_p95",
                "bg_edit_p95",
                "bg_frame_latency_p95",
                "rss_delta_mb",
            ]
        );
    }

    #[test]
    fn hart_vs_warnung() {
        let l = GateProfile::Testbox.catalog_limits(false);
        let mut r = gruen();
        r.catalog_open_10k_ms = Some(900.0);
        r.app_start_ms = Some(1600.0);
        r.grid_frame_max_ms = Some(20.0);
        r.rss_mb = Some(800.0);
        let rep = check_catalog(&r, &l);
        assert!(rep.failures.is_empty(), "{:?}", rep.failures);
        assert_eq!(rep.warnings.len(), 4, "{:?}", rep.warnings);
        for (w, name) in rep.warnings.iter().zip([
            "catalog_open_10k_ms",
            "app_start_ms",
            "grid_frame_max_ms",
            "rss_delta_mb",
        ]) {
            assert!(w.starts_with("WARNUNG ") && w.contains(name), "{w}");
        }
        let weich: Vec<&str> = catalog_entries(&r, &l)
            .iter()
            .filter(|e| !e.hard && !e.report_only)
            .map(|e| e.name)
            .collect();
        assert_eq!(
            weich,
            [
                "catalog_open_10k_ms",
                "app_start_ms",
                "grid_frame_max_ms",
                "rss_delta_mb"
            ]
        );
        // Jedes harte Gate einzeln verfehlt -> genau ein Fehler (G6 auf
        // testbox nur Bericht, siehe g6_testbox_nur_bericht).
        type Setzen = fn(&mut CatalogResult);
        let hart: [(&str, Setzen); 11] = [
            ("catalog_open_ms", |r| r.catalog_open_ms = Some(500.0)),
            ("grid_frame_p95_ms", |r| r.grid_frame_p95_ms = Some(8.0)),
            ("thumb_visible_p95_ms", |r| {
                r.thumb_visible_p95_ms = Some(400.0)
            }),
            ("thumb_cached_p95_ms", |r| {
                r.thumb_cached_p95_ms = Some(50.0)
            }),
            ("import_placeholders_ms", |r| {
                r.import_placeholders_ms = Some(2000.0)
            }),
            ("import_thumbs_s", |r| r.import_thumbs_s = Some(360.0)),
            ("query_p95_ms", |r| r.query_p95_ms = Some(10.0)),
            ("meta_batch_ms", |r| r.meta_batch_ms = Some(50.0)),
            ("bg_core_p95", |r| r.bg_core_p95 = Some(8.0)),
            ("bg_edit_p95", |r| r.bg_edit_p95 = Some(8.8)),
            ("bg_frame_latency_p95", |r| {
                r.bg_frame_latency_p95 = Some(12.0)
            }),
        ];
        for (name, setze) in hart {
            let mut r = gruen();
            setze(&mut r);
            let rep = check_catalog(&r, &l);
            assert_eq!(rep.failures.len(), 1, "{name}: {:?}", rep.failures);
            assert!(
                rep.failures[0].starts_with("FEHLER ") && rep.failures[0].contains(name),
                "{}",
                rep.failures[0]
            );
        }
        // G6 ist eine Untergrenze: genau 90 % sind gruen (reference hart).
        let rf = GateProfile::Reference.catalog_limits(false);
        let mut r = gruen();
        r.card_copy_pct_of_baseline = Some(90.0);
        assert!(check_catalog(&r, &rf).failures.is_empty());
    }

    #[test]
    fn g6_testbox_nur_bericht() {
        // Manuel 2026-12-08 (G6 Runde 4 = A): auf testbox misst das
        // Verhaeltnis den SSD-Zustand (DRAM-lose SSD, SLC-Cache), nicht
        // Lumen -> nur Bericht mit Wert, Vergleichswert und Verhaeltnis,
        // nie Fehler oder Warnung, auch weit unter 90 %.
        let t = GateProfile::Testbox.catalog_limits(false);
        let mut r = gruen();
        r.card_copy_mb_s = Some(120.86);
        r.card_copy_baseline_mb_s = Some(174.85);
        r.card_copy_pct_of_baseline = Some(69.12);
        let rep = check_catalog(&r, &t);
        assert!(
            rep.failures.is_empty() && rep.warnings.is_empty() && rep.skips.is_empty(),
            "{rep:?}"
        );
        assert_eq!(
            rep.reports,
            [
                "BERICHT G6 card_copy_mb_s 120.86 MB/s, Vergleichskopie 174.85 MB/s, \
                 Verhaeltnis 69.12 % (Grenze 90.0 % nur Bericht)"
            ]
        );
        let e = catalog_entries(&r, &t);
        let g6 = e
            .iter()
            .find(|e| e.name == "card_copy_pct_of_baseline")
            .unwrap();
        assert!(g6.report_only && !g6.hard && !g6.ok, "{g6:?}");
        assert!(e.iter().all(|e| e.name != "card_copy_mb_s"));
        assert_eq!(e.iter().filter(|e| e.report_only).count(), 1);
        // Gruener Anteil: ebenfalls nur die Berichtszeile.
        let rep = check_catalog(&gruen(), &t);
        assert_eq!(
            rep.reports,
            [
                "BERICHT G6 card_copy_mb_s 700.00 MB/s, Vergleichskopie 736.84 MB/s, \
                 Verhaeltnis 95.00 % (Grenze 90.0 % nur Bericht)"
            ]
        );
        // Ohne Messung kein Bericht, sondern Fehler: die Messung selbst
        // (Kamera-Import + Vergleichskopien) muss laufen.
        let mut r = gruen();
        r.card_copy_pct_of_baseline = None;
        let rep = check_catalog(&r, &t);
        assert_eq!(rep.failures.len(), 1, "{:?}", rep.failures);
        assert!(rep.failures[0].contains("card_copy_pct_of_baseline fehlt"));
        assert!(rep.reports.is_empty(), "{:?}", rep.reports);
    }

    #[test]
    fn g6_reference_hart() {
        // reference: absolute Grenze 600 MB/s UND 90 %-Regel, beide hart,
        // keine Berichtszeile (Manuel 2026-12-07/08).
        let rf = GateProfile::Reference.catalog_limits(false);
        let mut r = gruen();
        r.card_copy_mb_s = Some(599.9);
        let rep = check_catalog(&r, &rf);
        assert_eq!(
            rep.failures,
            ["FEHLER card_copy_mb_s 599.90 MB/s < Grenze 600.0 MB/s"]
        );
        assert!(rep.reports.is_empty(), "{:?}", rep.reports);
        r.card_copy_mb_s = Some(650.0);
        r.card_copy_pct_of_baseline = Some(89.9);
        let rep = check_catalog(&r, &rf);
        assert_eq!(
            rep.failures,
            ["FEHLER card_copy_pct_of_baseline 89.90 % < Grenze 90.0 %"]
        );
        assert!(
            catalog_entries(&r, &rf)
                .iter()
                .filter(|e| e.name.starts_with("card_copy"))
                .all(|e| e.hard && !e.report_only)
        );
        r.card_copy_pct_of_baseline = None;
        let rep = check_catalog(&r, &rf);
        assert!(rep.failures[0].contains("card_copy_pct_of_baseline fehlt"));
    }

    #[test]
    fn g9_zwei_saetze_unter_last() {
        // G9 = Frame-Set von core_p95 unter Last (< 8), G9e = FRAME_EDIT unter
        // Last (< 8,8), beide hart (Manuel 2026-12-07, G9 = C).
        for p in [GateProfile::Testbox, GateProfile::Reference] {
            let l = p.catalog_limits(false);
            let mut r = gruen();
            r.bg_core_p95 = Some(7.99);
            r.bg_edit_p95 = Some(8.79);
            let rep = check_catalog(&r, &l);
            assert!(
                rep.failures.is_empty() && rep.warnings.is_empty() && rep.skips.is_empty(),
                "{p}: {rep:?}"
            );
            r.bg_edit_p95 = Some(8.8);
            let rep = check_catalog(&r, &l);
            assert_eq!(
                rep.failures,
                ["FEHLER bg_edit_p95 8.80 ms ≥ Grenze 8.8 ms"],
                "{p}"
            );
            r.bg_edit_p95 = None;
            let rep = check_catalog(&r, &l);
            assert!(rep.failures[0].contains("bg_edit_p95 fehlt"), "{p}");
        }
    }

    #[test]
    fn quick_skaliert_nur_g5() {
        for p in [GateProfile::Testbox, GateProfile::Reference] {
            let voll = p.catalog_limits(false);
            let quick = p.catalog_limits(true);
            assert_eq!(quick.import_thumbs_s, voll.import_thumbs_s / 5.0);
            assert_eq!(
                CatalogLimits {
                    import_thumbs_s: voll.import_thumbs_s,
                    ..quick
                },
                voll
            );
        }
        assert_eq!(
            GateProfile::Testbox.catalog_limits(true).import_thumbs_s,
            72.0
        );
    }

    #[test]
    fn fehlender_wert_ist_fehler() {
        let l = GateProfile::Testbox.catalog_limits(false);
        let mut r = gruen();
        r.query_p95_ms = None;
        r.import_thumbs_s = None;
        let rep = check_catalog(&r, &l);
        assert_eq!(rep.failures.len(), 2, "{:?}", rep.failures);
        assert!(
            rep.failures[0].contains("import_thumbs_s") && rep.failures[0].contains("fehlt"),
            "{:?}",
            rep.failures
        );
        assert!(
            rep.failures[1].contains("query_p95_ms"),
            "{:?}",
            rep.failures
        );
        let e = catalog_entries(&r, &l);
        let q = e.iter().find(|e| e.name == "query_p95_ms").unwrap();
        assert!(!q.ok && q.value.is_none());
    }

    #[test]
    fn software_adapter_g9_skip() {
        let mut r = gruen();
        r.adapter.name = "llvmpipe (LLVM 21.1.8, 256 bits)".to_string();
        r.adapter.device_type = wgpu::DeviceType::Cpu;
        r.adapter.software = true;
        r.thumb_visible_p95_ms = None;
        r.thumb_cached_p95_ms = None;
        r.bg_core_p95 = None;
        r.bg_edit_p95 = None;
        r.bg_frame_latency_p95 = None;
        // Ohne Freigabe: Fehler wie bei core_p95.
        let l = GateProfile::Testbox.catalog_limits(false);
        let rep = check_catalog(&r, &l);
        assert!(rep.skips.is_empty(), "{:?}", rep.skips);
        assert_eq!(rep.failures.len(), 5, "{:?}", rep.failures);
        for f in &rep.failures {
            assert!(
                f.contains("Software-Adapter, --allow-software nicht gesetzt"),
                "{f}"
            );
        }
        // Mit Freigabe: fuenf gezaehlte SKIPs, keine Fehler.
        let frei = CatalogLimits {
            allow_software: true,
            ..l
        };
        let rep = check_catalog(&r, &frei);
        assert!(rep.failures.is_empty(), "{:?}", rep.failures);
        assert_eq!(
            rep.skips,
            [
                "SKIP thumb_visible_p95_ms (Software-Adapter)",
                "SKIP thumb_cached_p95_ms (Software-Adapter)",
                "SKIP bg_core_p95 (Software-Adapter)",
                "SKIP bg_edit_p95 (Software-Adapter)",
                "SKIP bg_frame_latency_p95 (Software-Adapter)",
            ]
        );
        let e = catalog_entries(&r, &frei);
        assert_eq!(e.iter().filter(|e| e.skipped).count(), 5);
        // Hardware ohne Zeitstempel: nur bg_core_p95 und bg_edit_p95 sind
        // unmessbar.
        let mut ohne = gruen();
        ohne.timestamps = false;
        ohne.bg_core_p95 = None;
        ohne.bg_edit_p95 = None;
        let rep = check_catalog(&ohne, &frei);
        assert_eq!(
            rep.skips,
            [
                "SKIP bg_core_p95 (keine Zeitstempel)",
                "SKIP bg_edit_p95 (keine Zeitstempel)"
            ]
        );
        assert!(rep.failures.is_empty(), "{:?}", rep.failures);
    }

    #[test]
    fn g1b_feld_pflicht() {
        let l = GateProfile::Testbox.catalog_limits(false);
        let mut r = gruen();
        r.catalog_open_10k_ms = None;
        let rep = check_catalog(&r, &l);
        assert_eq!(rep.failures.len(), 1, "{:?}", rep.failures);
        assert!(
            rep.failures[0].contains("catalog_open_10k_ms fehlt"),
            "{}",
            rep.failures[0]
        );
        r.catalog_open_10k_ms = Some(5000.0);
        let rep = check_catalog(&r, &l);
        assert!(rep.failures.is_empty(), "{:?}", rep.failures);
        assert_eq!(rep.warnings.len(), 1, "{:?}", rep.warnings);
        assert!(rep.warnings[0].contains("catalog_open_10k_ms"));
    }

    #[test]
    fn g10_ist_zuwachs() {
        let l = GateProfile::Testbox.catalog_limits(false);
        let mut r = gruen();
        r.rss_empty_mb = Some(380.0);
        r.rss_mb = Some(770.0);
        assert_eq!(r.rss_delta_mb(), Some(390.0));
        let rep = check_catalog(&r, &l);
        assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
        let e = catalog_entries(&r, &l);
        let g10 = e.iter().find(|e| e.name == "rss_delta_mb").unwrap();
        assert_eq!(
            (g10.value, g10.limit, g10.hard),
            (Some(390.0), 400.0, false)
        );
        r.rss_mb = Some(781.0);
        let rep = check_catalog(&r, &l);
        assert_eq!(rep.warnings.len(), 1, "{:?}", rep.warnings);
        assert!(
            rep.warnings[0].contains("rss_delta_mb 401"),
            "{:?}",
            rep.warnings
        );
        r.rss_empty_mb = None;
        assert_eq!(r.rss_delta_mb(), None);
        let rep = check_catalog(&r, &l);
        assert_eq!(rep.failures.len(), 1, "{:?}", rep.failures);
        assert!(rep.failures[0].contains("rss_delta_mb fehlt"));
    }
}

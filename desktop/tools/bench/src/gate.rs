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
    /// beiden Profilen.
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
    /// Adapter, auf dem `core_p95` gemessen wurde.
    pub adapter: AdapterSummary,
}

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
        e.frame_error = Some("pending_stages nicht leer".to_string());
        let r = check_gate(&e, &l);
        assert!(r.skips.is_empty(), "{:?}", r.skips);
        assert_eq!(
            r.failures,
            FRAME_GATES
                .map(|g| format!("FEHLER {g} fehlt (Frame-Messung: pending_stages nicht leer)"))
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

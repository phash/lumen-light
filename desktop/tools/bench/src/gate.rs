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
    /// `--allow-software`: Software-Adapter oder Geraet ohne Zeitstempel
    /// ueberspringt `core_p95` (nur WARP in der Windows-VM). Ohne Freigabe
    /// ist ein fehlendes `core_p95` ein Fehler (Final-Review N2).
    pub allow_software: bool,
}

impl GateProfile {
    /// Ruling 12: Reference = Spec-Werte, Testbox = etwa 2x (UHD 630);
    /// `core_p95` ist auf jeder unterstuetzten GPU hart 8 ms. F8 (N3):
    /// Reference „bearbeitbar“ 1250 ms mit Warnziel 500 ms, testbox 2000/1000.
    pub fn limits(self) -> GateLimits {
        match self {
            GateProfile::Reference => GateLimits {
                preview_ms: 150.0,
                editable_ms: 1250.0,
                editable_target_ms: 500.0,
                full_ms: 1500.0,
                core_p95_ms: 8.0,
                allow_software: false,
            },
            GateProfile::Testbox => GateLimits {
                preview_ms: 300.0,
                editable_ms: 2000.0,
                editable_target_ms: 1000.0,
                full_ms: 3000.0,
                core_p95_ms: 8.0,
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
        Some(ms) => failures.push(format!("FEHLER {name} {ms:.1} ms ≥ Grenze {grenze:.0} ms")),
        None => failures.push(format!(
            "FEHLER {name} fehlt (keine Messung, Grenze {grenze:.0} ms)"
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

/// `core_p95` zaehlt nur auf Hardware mit Zeitstempeln (Plugin-Spec: WARP
/// und lavapipe nur fuer Funktion). SKIP nur mit `allow_software`.
fn core_skip(result: &BenchResult, limits: &GateLimits) -> Option<String> {
    core_unmessbar(result)
        .filter(|_| limits.allow_software)
        .map(|grund| format!("SKIP core_p95 ({grund})"))
}

/// `core_p95` pruefen: unmessbar ohne Freigabe, gescheiterte Frame-Messung
/// oder verfehlte Grenze sind Fehler.
fn core_pruefen(failures: &mut Vec<String>, result: &BenchResult, limits: &GateLimits) {
    match core_unmessbar(result) {
        Some(grund) => failures.push(format!(
            "FEHLER core_p95 fehlt ({grund}, --allow-software nicht gesetzt)"
        )),
        None => core_stufe(failures, result, limits),
    }
}

/// Prueft `result` gegen `limits`: je verfehltem Ziel eine Zeile in
/// `failures`, „bearbeitbar“ ueber dem Warnziel (`editable_target_ms`) in
/// `warnings`. `drag_p95_ms` wird nicht geprueft.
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
    match core_skip(result, limits) {
        Some(skip) => r.skips.push(skip),
        None => core_pruefen(&mut r.failures, result, limits),
    }
    r
}

/// `core_p95` auf Hardware mit Zeitstempeln: eine gescheiterte
/// Frame-Messung ist ein Fehler mit ihrem Grund, kein SKIP.
fn core_stufe(failures: &mut Vec<String>, result: &BenchResult, limits: &GateLimits) {
    match &result.frame_error {
        Some(e) => failures.push(format!("FEHLER core_p95 fehlt (Frame-Messung: {e})")),
        None => stufe(failures, "core_p95", result.core_p95_ms, limits.core_p95_ms),
    }
}

/// `true`, wenn das Gate rot ist und nur Decode-Ziele verfehlt sind (dann
/// lohnt die Wiederholung mit 5 frischen Laeufen, Ruling 12: tb-run laesst
/// bis zu 4 Plaetze parallel laufen). Ein verfehltes `core_p95` wird nicht
/// wiederholt.
pub fn only_decode_failed(report: &GateReport, result: &BenchResult, limits: &GateLimits) -> bool {
    if report.failures.is_empty() {
        return false;
    }
    let mut core = Vec::new();
    if core_skip(result, limits).is_none() {
        core_pruefen(&mut core, result, limits);
    }
    core.is_empty()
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
                vec![
                    "FEHLER core_p95 fehlt (Software-Adapter, --allow-software nicht gesetzt)"
                        .to_string()
                ]
            );
            assert!(!only_decode_failed(&r, &cpu, &l));
            let mut ohne = ergebnis(100.0, 400.0, 1200.0, 0.0);
            ohne.core_p95_ms = None;
            ohne.timestamps = false;
            let r = check_gate(&ohne, &l);
            assert!(r.skips.is_empty(), "{:?}", r.skips);
            assert_eq!(
                r.failures,
                vec![
                    "FEHLER core_p95 fehlt (keine Zeitstempel, --allow-software nicht gesetzt)"
                        .to_string()
                ]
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
        assert_eq!(
            r.skips,
            vec!["SKIP core_p95 (Software-Adapter)".to_string()]
        );
        // Software am Namen erkannt (Ruling 22), Typ meldet eine GPU.
        let mut name = ergebnis(100.0, 400.0, 1200.0, 40.0);
        name.adapter.software = true;
        let r = check_gate(&name, &frei);
        assert_eq!(
            r.skips,
            vec!["SKIP core_p95 (Software-Adapter)".to_string()]
        );
        // Hardware ohne Zeitstempel: ebenfalls SKIP, mit eigenem Grund.
        let mut ohne = ergebnis(100.0, 400.0, 1200.0, 0.0);
        ohne.core_p95_ms = None;
        ohne.timestamps = false;
        let r = check_gate(&ohne, &frei);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert_eq!(
            r.skips,
            vec!["SKIP core_p95 (keine Zeitstempel)".to_string()]
        );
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
        assert_eq!(r.failures.len(), 1, "{:?}", r.failures);
        assert_eq!(
            r.failures[0],
            "FEHLER core_p95 fehlt (Frame-Messung: pending_stages nicht leer)"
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
        assert_eq!(
            r.skips,
            vec!["SKIP core_p95 (Software-Adapter)".to_string()]
        );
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

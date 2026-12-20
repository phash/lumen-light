//! Bench-Binary: Decode-Stufen ueber `open_staged` und GPU-Zeit des
//! Develop-Passes auf dem Proxy der Datei; optional als Leistungs-Gate.
//!
//! Aufruf: `lumen-bench [--runs N] [--out bench.json] [--gate reference|testbox]
//! [--allow-software] [--preview-only] <dateien...>`
//!
//! `lumen-bench catalog --gate reference|testbox [--quick] [--runs N]` misst
//! die Katalog-Gates G1–G10 (N6, `catalog.rs`).
//!
//! `lumen-bench catalog-batch --gate reference|testbox [--runs N]` misst
//! `batch_apply_1000_ms` (N7 Task 16, `catalog_batch.rs`).
//!
//! `lumen-bench sharpness-calib ORDNER [--labels DATEI] [--out DATEI]` und
//! `lumen-bench sharp-batch DATEI [--runs n] [--out DATEI]`: Kalibrierung und
//! Bericht des Schaerfe-Checks (N11 Task 8, `sharp_calib.rs`).
//!
//! N7 Task 16: `--gate` misst zusaetzlich die Lupen-Gates
//! (`prefetch_render_ms`, `zoom_tile_ms`, `zoom_tile_denoise_ms`,
//! `sharpness_ms`, `sharpness_overlay_ms`, `loupe.rs`); unter
//! `--retry-red-frames` wird nur `sharpness_overlay_ms` (GPU-Frame-Gate)
//! wiederholt.
//!
//! `--allow-software` laesst die Frame-Gates (`core_p95`, `edit_p95`,
//! `heavy_p95`, `heavy_drag_p95`, N5 `detail_p95`, `denoise_drag_ms`,
//! `denoise_proxy_ms`) auf Software-Adaptern (WARP, lavapipe) oder ohne
//! Zeitstempel als SKIP durch; ohne den Schalter ist das ein Fehler.
//!
//! `--gate <profil>` (Ruling 12) braucht genau eine Datei und endet mit
//! Exit 1, wenn ein Ziel verfehlt ist. Sind nur Decode-Ziele verfehlt, wird
//! einmal mit `--runs` frischen Laeufen wiederholt.
//!
//! `--retry-red-frames` (nur mit `--gate`, `ci.sh`; Manuel 2026-12-09, 4C):
//! ist ein Frame-Gate rot, wird die Frame-Messung einmal wiederholt; ein
//! Frame-Gate zaehlt nur rot, wenn es auch in der Wiederholung rot ist.
//!
//! `--preview-only` misst nur Stufe 1 (Ruling 16): Quelle oeffnen und die
//! eingebettete Vorschau waehlen (`embedded_preview(_, 2560 | 1600 | groesste)`),
//! dann `decode_preview_rgba8`, je Median aus 10 Laeufen.

mod catalog;
mod catalog_batch;
mod export;
mod gate;
mod loupe;
mod measure;
mod sharp_calib;

use std::process::ExitCode;
use std::sync::Arc;

use gate::{
    BenchResult, GateLimits, GateProfile, GateReport, check_export, check_gate, check_loupe,
    device_timestamps, export_bg_failed, frame_gate_failed, loupe_overlay_failed,
    merge_export_bg_retry, merge_frame_retry, merge_loupe_overlay_retry, only_decode_failed,
};
use lumen_gpu::Gpu;
use lumen_raw::DecoderRegistry;
use measure::{FileMeasure, FrameMeasure, bench_frame, bench_preview, guarded, measure_file};
use serde_json::{Value, json};

const USAGE: &str = "Aufruf: lumen-bench [--runs N] [--out bench.json] [--gate reference|testbox [--retry-red-frames]] [--allow-software] [--preview-only] <dateien...>";

/// Host-Felder aus `/proc` (Linux) bzw. der Umgebung (Windows:
/// `COMPUTERNAME`, `PROCESSOR_IDENTIFIER`).
fn host_fields(
    proc_hostname: &str,
    cpuinfo: &str,
    env: impl Fn(&str) -> Option<String>,
) -> (String, String) {
    let nicht_leer = |s: String| (!s.is_empty()).then_some(s);
    let hostname = nicht_leer(proc_hostname.trim().to_string())
        .or_else(|| env("COMPUTERNAME"))
        .or_else(|| env("HOSTNAME"))
        .unwrap_or_default();
    let cpu = cpuinfo
        .lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
        .and_then(nicht_leer)
        .or_else(|| env("PROCESSOR_IDENTIFIER"))
        .unwrap_or_default();
    (hostname, cpu)
}

fn host_json() -> Value {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let (hostname, cpu) = host_fields(
        &read("/proc/sys/kernel/hostname"),
        &read("/proc/cpuinfo"),
        |k| std::env::var(k).ok().filter(|v| !v.is_empty()),
    );
    json!({
        "hostname": hostname,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cpu": cpu,
    })
}

struct Args {
    runs: usize,
    out: Option<String>,
    preview_only: bool,
    gate: Option<GateProfile>,
    allow_software: bool,
    retry_red_frames: bool,
    files: Vec<String>,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args {
        runs: 5,
        out: None,
        preview_only: false,
        gate: None,
        allow_software: false,
        retry_red_frames: false,
        files: Vec::new(),
    };
    let mut it = args;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--runs" => {
                a.runs = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("--runs braucht eine Zahl > 0")?;
            }
            "--out" => a.out = Some(it.next().ok_or("--out braucht einen Pfad")?),
            "--gate" => {
                let p = it
                    .next()
                    .ok_or("--gate braucht ein Profil (reference, testbox)")?;
                a.gate = Some(GateProfile::parse(&p)?);
            }
            "--preview-only" => a.preview_only = true,
            "--allow-software" => a.allow_software = true,
            "--retry-red-frames" => a.retry_red_frames = true,
            s if s.starts_with("--") => return Err(format!("unbekannte Option {s}")),
            _ => a.files.push(arg),
        }
    }
    if a.gate.is_some() && (a.files.len() != 1 || a.preview_only) {
        return Err("--gate braucht genau eine Datei und kein --preview-only".to_string());
    }
    if a.retry_red_frames && a.gate.is_none() {
        return Err("--retry-red-frames gibt es nur mit --gate".to_string());
    }
    Ok(a)
}

/// Messergebnis fuer das Gate aus Datei- und Frame-Messung. `timestamps`
/// kommt vom Geraet: eine gescheiterte Frame-Messung darf `core_p95` nicht
/// in ein SKIP verwandeln.
fn bench_result(
    file: &FileMeasure,
    frame: &Result<FrameMeasure, String>,
    gpu: &Gpu,
) -> BenchResult {
    BenchResult {
        preview_ms: file.preview_ms,
        editable_ms: file.editable_ms,
        full_ms: file.full_ms,
        core_p95_ms: frame.as_ref().ok().and_then(|f| f.core_p95_ms),
        timestamps: device_timestamps(gpu.device.features()),
        frame_error: frame.as_ref().err().cloned(),
        drag_p95_ms: frame.as_ref().ok().and_then(|f| f.drag_p95_ms),
        edit_p95_ms: frame.as_ref().ok().and_then(|f| f.edit_p95_ms),
        heavy_p95_ms: frame.as_ref().ok().and_then(|f| f.heavy_p95_ms),
        heavy_drag_p95_ms: frame.as_ref().ok().and_then(|f| f.heavy_drag_p95_ms),
        edit_maskpass_p95_ms: frame.as_ref().ok().and_then(|f| f.edit_maskpass_p95_ms),
        heavy_maskpass_p95_ms: frame.as_ref().ok().and_then(|f| f.heavy_maskpass_p95_ms),
        detail_p95_ms: frame.as_ref().ok().and_then(|f| f.detail_p95_ms),
        denoise_drag_ms: frame.as_ref().ok().and_then(|f| f.denoise_drag_ms),
        denoise_proxy_ms: frame.as_ref().ok().and_then(|f| f.denoise_proxy_ms),
        denoise_pass_proxy_ms: frame.as_ref().ok().and_then(|f| f.denoise_pass_proxy_ms),
        denoise_pass_drag_ms: frame.as_ref().ok().and_then(|f| f.denoise_pass_drag_ms),
        export_ms: None,
        export_web_ms: None,
        export_bg_core_p95_ms: None,
        export_error: None,
        export_bg_error: None,
        loupe: Default::default(),
        adapter: gpu.adapter_summary(),
    }
}

/// Datei messen, dann die Frame-Messung auf ihrem eigenen Proxy.
fn measure_with_frame(
    path: &str,
    runs: usize,
    gpu: Option<&Gpu>,
    registry: &Arc<DecoderRegistry>,
) -> (FileMeasure, Result<FrameMeasure, String>, Value) {
    eprintln!("[bench] {path}");
    let file = measure_file(path, runs, gpu, registry);
    let frame = match (gpu, &file.proxy) {
        (Some(gpu), Some(proxy)) => guarded(|| bench_frame(gpu, proxy)),
        (None, _) => Err("kein GPU-Adapter".to_string()),
        (_, None) => Err("kein Proxy fuer die Frame-Messung".to_string()),
    };
    let frame_json = match &frame {
        Ok(f) => f.json.clone(),
        Err(e) => json!({ "error": e }),
    };
    (file, frame, frame_json)
}

fn report_json(r: &GateReport) -> Value {
    json!({ "failures": r.failures, "warnings": r.warnings, "skips": r.skips, "reports": r.reports })
}

fn print_report(profile: GateProfile, r: &GateReport) {
    for l in r
        .failures
        .iter()
        .chain(&r.warnings)
        .chain(&r.skips)
        .chain(&r.reports)
    {
        eprintln!("[gate {profile}] {l}");
    }
    if r.failures.is_empty() {
        eprintln!("[gate {profile}] bestanden");
    }
}

/// `--gate`: messen, pruefen, bei reinen Decode-Fehlern einmal wiederholen.
fn run_gate(args: &Args, profile: GateProfile) -> ExitCode {
    let path = &args.files[0];
    let limits = GateLimits {
        allow_software: args.allow_software,
        ..profile.limits()
    };
    let gpu = match Gpu::headless() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("[gate {profile}] FEHLER kein GPU-Gerät: {e}");
            return ExitCode::FAILURE;
        }
    };
    let i = &gpu.adapter_info;
    eprintln!(
        "[gate {profile}] Adapter {} ({:?}, {:?})",
        i.name, i.backend, i.device_type
    );
    let registry = Arc::new(DecoderRegistry::with_builtin());
    let (mut file, frame, mut frame_json) =
        measure_with_frame(path, args.runs, Some(&gpu), &registry);
    let mut result = bench_result(&file, &frame, &gpu);
    let mut report = check_gate(&result, &limits);
    let mut frame_first = None;
    if args.retry_red_frames && frame_gate_failed(&report, &result, &limits) {
        print_report(profile, &report);
        eprintln!(
            "[gate {profile}] Frame-Gate rot, Wiederholung der Frame-Messung (zählt nur rot, wenn auch die Wiederholung rot ist)"
        );
        let retry = match &file.proxy {
            Some(proxy) => guarded(|| bench_frame(&gpu, proxy)),
            None => Err("kein Proxy fuer die Frame-Messung".to_string()),
        };
        let wdh = bench_result(&file, &retry, &gpu);
        let merged = merge_frame_retry(&result, &wdh, &limits);
        frame_first = Some(json!({
            "frame": frame_json.clone(),
            "report": report_json(&report),
            "retry_report": report_json(&check_gate(&wdh, &limits)),
        }));
        if let Ok(f) = &retry {
            frame_json = f.json.clone();
        }
        result = merged;
        report = check_gate(&result, &limits);
    }
    let mut first = None;
    if only_decode_failed(&report, &result, &limits) {
        print_report(profile, &report);
        eprintln!(
            "[gate {profile}] nur Decode-Ziele verfehlt, Wiederholung mit {} frischen Läufen",
            args.runs
        );
        first = Some((file.json.clone(), report_json(&report)));
        file = measure_file(path, args.runs, Some(&gpu), &registry);
        // Frame-Werte bleiben (ggf. nach `--retry-red-frames`).
        result = BenchResult {
            preview_ms: file.preview_ms,
            editable_ms: file.editable_ms,
            full_ms: file.full_ms,
            ..result
        };
        report = check_gate(&result, &limits);
    }
    // N8: Export-Gates (eigene Messung nach Datei und Frames). Die Serie
    // Voll/Web wird nie wiederholt; `export_bg_core_p95` ist ein GPU-Frame-
    // Gate und faellt unter `--retry-red-frames` (Fixrunde Task 10, 4C):
    // nur die Last-Messung laeuft einmal neu.
    eprintln!("[gate {profile}] Export-Messung");
    let mut ex = export::measure_export(&gpu, path, file.proxy.as_ref(), &registry, args.runs);
    result = BenchResult {
        export_ms: ex.export_ms,
        export_web_ms: ex.export_web_ms,
        export_bg_core_p95_ms: ex.export_bg_core_p95_ms,
        export_error: ex.error.clone(),
        export_bg_error: ex.bg_error.clone(),
        ..result
    };
    let mut export_report = check_export(&result, &limits);
    let mut export_bg_first = None;
    if args.retry_red_frames && export_bg_failed(&result, &limits) {
        print_report(profile, &export_report);
        eprintln!(
            "[gate {profile}] export_bg_core_p95 rot, Wiederholung der Last-Messung (zählt nur rot, wenn auch die Wiederholung rot ist)"
        );
        let bg = export::measure_export_bg(&gpu, path, file.proxy.as_ref(), &registry);
        let merged = merge_export_bg_retry(&result, bg.p95, bg.error.clone(), &limits);
        export_bg_first = Some(json!({
            "export_bg_core_p95": result.export_bg_core_p95_ms.map(measure::round2),
            "error": result.export_bg_error,
            "report": report_json(&export_report),
            "retry_export_bg_core_p95": bg.p95.map(measure::round2),
            "retry_error": bg.error,
            "retry_bg": bg.json,
        }));
        if let Value::Object(o) = &mut ex.json {
            o.insert(
                "export_bg_core_p95".into(),
                json!(merged.export_bg_core_p95_ms.map(measure::round2)),
            );
        }
        result = merged;
        export_report = check_export(&result, &limits);
    }
    report.extend(export_report);
    // N7 Task 16: Lupen-Gates. Nur `sharpness_overlay_ms` ist ein GPU-Frame-
    // Gate und faellt unter `--retry-red-frames` (4C); die anderen vier
    // werden nie wiederholt (Serienregel nur ueber `bench5.sh`).
    eprintln!("[gate {profile}] Lupen-Messung");
    let (mut lp, lp_inputs) = loupe::measure_loupe(&gpu, path, &registry, args.runs);
    result = BenchResult {
        loupe: lp.result.clone(),
        ..result
    };
    let mut loupe_report = check_loupe(&result, &limits);
    let mut overlay_first = None;
    if args.retry_red_frames && loupe_overlay_failed(&result, &limits) {
        print_report(profile, &loupe_report);
        eprintln!(
            "[gate {profile}] sharpness_overlay_ms rot, Wiederholung der Overlay-Messung (zählt nur rot, wenn auch die Wiederholung rot ist)"
        );
        let (wert, fehler, wj) = match &lp_inputs {
            Some(i) => match guarded(|| loupe::overlay_series(&gpu, i, args.runs)) {
                Ok((k, _, j)) => (Some(k), None, j),
                Err(e) => (None, Some(e.clone()), json!({ "error": e })),
            },
            None => (None, Some("keine Eingaben".to_string()), Value::Null),
        };
        let merged = merge_loupe_overlay_retry(&result, wert, fehler.clone(), &limits);
        overlay_first = Some(json!({
            "sharpness_overlay_ms": result.loupe.sharpness_overlay_ms.map(measure::round2),
            "report": report_json(&loupe_report),
            "retry_sharpness_overlay_ms": wert.map(measure::round2),
            "retry_error": fehler,
            "retry": wj,
        }));
        // Zaehlt die Wiederholung (Erstwert rot, Wiederholung nicht
        // gescheitert), zieht der Block `loupe` mit (wie `export` oben).
        if fehler.is_none() {
            loupe::overlay_retry_in_json(&mut lp.json, &wj);
        }
        result = merged;
        lp.result = result.loupe.clone();
        loupe_report = check_loupe(&result, &limits);
    }
    drop(lp_inputs);
    report.extend(loupe_report);
    print_report(profile, &report);
    let l = limits;
    let mut gate = json!({
        "profile": profile.name(),
        "limits": {
            "preview_ms": l.preview_ms,
            "editable_ms": l.editable_ms,
            "editable_target_ms": l.editable_target_ms,
            "full_ms": l.full_ms,
            "core_p95_ms": l.core_p95_ms,
            "edit_p95_ms": l.edit_p95_ms,
            "heavy_p95_ms": l.heavy_p95_ms,
            "heavy_drag_p95_ms": l.heavy_drag_p95_ms,
            "detail_p95_ms": l.detail_p95_ms,
            "denoise_drag_ms": l.denoise_drag_ms,
            "denoise_proxy_ms": l.denoise_proxy_ms,
            "export_ms": l.export_ms,
            "export_report_only": l.export_report_only,
            "export_bg_core_p95": l.export_bg_core_p95_ms,
            "prefetch_render_ms": l.prefetch_render_ms,
            "zoom_tile_ms": l.zoom_tile_ms,
            "zoom_tile_denoise_ms": l.zoom_tile_denoise_ms,
            "sharpness_ms": l.sharpness_ms,
            "sharpness_overlay_ms": l.sharpness_overlay_ms,
        },
        "passed": report.failures.is_empty(),
        "retried": first.is_some(),
        "frame_retried": frame_first.is_some(),
        "export_bg_retried": export_bg_first.is_some(),
        "loupe_overlay_retried": overlay_first.is_some(),
    });
    if let (Some(o), Value::Object(r)) = (gate.as_object_mut(), report_json(&report)) {
        o.extend(r);
    }
    if let Some((file_json, rep)) = first {
        gate["first_attempt"] = json!({ "file": file_json, "report": rep });
    }
    if let Some(f) = frame_first {
        gate["frame_first_attempt"] = f;
    }
    // Erstversuch der Last-Messung unter `frame_first_attempt.export_bg`
    // (auch wenn die Frame-Gates selbst gruen waren).
    if let Some(b) = export_bg_first {
        if !gate["frame_first_attempt"].is_object() {
            gate["frame_first_attempt"] = json!({});
        }
        gate["frame_first_attempt"]["export_bg"] = b;
    }
    if let Some(o) = overlay_first {
        if !gate["frame_first_attempt"].is_object() {
            gate["frame_first_attempt"] = json!({});
        }
        gate["frame_first_attempt"]["sharpness_overlay"] = o;
    }
    let out = json!({
        "host": host_json(),
        "adapter": measure::adapter_json(&gpu),
        "runs": args.runs,
        "preview_ms": result.preview_ms.map(measure::round2),
        "editable_ms": result.editable_ms.map(measure::round2),
        "full_ms": result.full_ms.map(measure::round2),
        "core_p95_ms": result.core_p95_ms.map(measure::round2),
        "drag_p95_ms": result.drag_p95_ms.map(measure::round2),
        "edit_p95_ms": result.edit_p95_ms.map(measure::round2),
        "heavy_p95_ms": result.heavy_p95_ms.map(measure::round2),
        "heavy_drag_p95_ms": result.heavy_drag_p95_ms.map(measure::round2),
        "edit_maskpass_p95_ms": result.edit_maskpass_p95_ms.map(measure::round2),
        "heavy_maskpass_p95_ms": result.heavy_maskpass_p95_ms.map(measure::round2),
        "detail_p95_ms": result.detail_p95_ms.map(measure::round2),
        "denoise_drag_ms": result.denoise_drag_ms.map(measure::round2),
        "denoise_proxy_ms": result.denoise_proxy_ms.map(measure::round2),
        "denoise_pass_proxy_ms": result.denoise_pass_proxy_ms.map(measure::round2),
        "denoise_pass_drag_ms": result.denoise_pass_drag_ms.map(measure::round2),
        "noise_estimate_proxy_ms": file.json.get("noise_estimate_proxy_ms").cloned().unwrap_or(Value::Null),
        "drag_edge": frame_json.get("drag_edge").cloned().unwrap_or(Value::Null),
        "export_ms": result.export_ms.map(measure::round2),
        "export_web_ms": result.export_web_ms.map(measure::round2),
        "export_bg_core_p95": result.export_bg_core_p95_ms.map(measure::round2),
        "export": ex.json,
        "prefetch_render_ms": result.loupe.prefetch_render_ms.map(measure::round2),
        "prefetch_render_denoise_ms": result.loupe.prefetch_render_denoise_ms.map(measure::round2),
        "zoom_tile_ms": result.loupe.zoom_tile_ms.map(measure::round2),
        "zoom_tile_denoise_ms": result.loupe.zoom_tile_denoise_ms.map(measure::round2),
        "sharpness_ms": result.loupe.sharpness_ms.map(measure::round2),
        "sharpness_tile_ms": result.loupe.sharpness_tile_ms.map(measure::round2),
        "sharpness_overlay_ms": result.loupe.sharpness_overlay_ms.map(measure::round2),
        "sharpness_overlay_edges_ms": result.loupe.sharpness_overlay_edges_ms.map(measure::round2),
        "sharpness_overlay_heat_ms": result.loupe.sharpness_overlay_heat_ms.map(measure::round2),
        "loupe": lp.json,
        "files": [file.json],
        "frame": frame_json,
        "gate": gate,
    });
    let written = write_out(args, &out);
    if report.failures.is_empty() {
        written
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    // Gleiche Allokator-Konfiguration wie die App (N7 Task 16, Ruling B).
    if !lumen_raw::alloc::configure() {
        eprintln!("lumen-bench: {}", lumen_raw::alloc::CONFIGURE_FAILED);
    }
    let mut roh = std::env::args().skip(1).peekable();
    if roh.peek().map(String::as_str) == Some("catalog-batch") {
        roh.next();
        return match catalog_batch::parse_args(roh) {
            Ok(a) => catalog_batch::run(&a, host_json()),
            Err(e) => {
                eprintln!("Fehler: {e}\n{}", catalog_batch::USAGE);
                ExitCode::from(2)
            }
        };
    }
    if roh.peek().map(String::as_str) == Some("loupe-overlay") {
        // Diagnose (N7 Task 16, Optimierungsrunde): nur die Overlay-Serien
        // (Kanten, Heatmap) auf einer Datei, kein Gate.
        roh.next();
        let Some(path) = roh.next() else {
            eprintln!("Aufruf: lumen-bench loupe-overlay DATEI [RUNS]");
            return ExitCode::from(2);
        };
        let runs = roh.next().and_then(|v| v.parse().ok()).unwrap_or(5);
        return loupe::overlay_diag(&path, runs);
    }
    if roh.peek().map(String::as_str) == Some("upload-trace") {
        // Diagnose (N7 Task 16, Fix-Runde 3): Phasen des Proxy-Uploads.
        roh.next();
        let Some(path) = roh.next() else {
            eprintln!("Aufruf: lumen-bench upload-trace DATEI [N]");
            return ExitCode::from(2);
        };
        let n = roh.next().and_then(|v| v.parse().ok()).unwrap_or(400);
        return loupe::upload_trace(&path, n);
    }
    if roh.peek().map(String::as_str) == Some("loupe-mem") {
        // Diagnose (N7 Task 16, Optimierungsrunde): CPU-Speicher je Quelle.
        roh.next();
        let Some(path) = roh.next() else {
            eprintln!("Aufruf: lumen-bench loupe-mem DATEI");
            return ExitCode::from(2);
        };
        return loupe::mem_diag(&path);
    }
    if roh.peek().map(String::as_str) == Some("sharpness-calib") {
        roh.next();
        return match sharp_calib::parse_calib_args(roh) {
            Ok(a) => sharp_calib::run_calib(&a, host_json()),
            Err(e) => {
                eprintln!("Fehler: {e}\n{}", sharp_calib::CALIB_USAGE);
                ExitCode::from(2)
            }
        };
    }
    if roh.peek().map(String::as_str) == Some("sharp-batch") {
        roh.next();
        return match sharp_calib::parse_batch_args(roh) {
            Ok(a) => sharp_calib::run_batch(&a, host_json()),
            Err(e) => {
                eprintln!("Fehler: {e}\n{}", sharp_calib::BATCH_USAGE);
                ExitCode::from(2)
            }
        };
    }
    if roh.peek().map(String::as_str) == Some("catalog") {
        roh.next();
        return match catalog::parse_catalog_args(roh) {
            Ok(a) => catalog::run_catalog(&a, host_json()),
            Err(e) => {
                eprintln!("Fehler: {e}\n{}", catalog::USAGE);
                ExitCode::from(2)
            }
        };
    }
    let args = match parse_args(roh) {
        Ok(a) if !a.files.is_empty() => a,
        Ok(_) => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
        Err(e) => {
            eprintln!("Fehler: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Some(profile) = args.gate {
        return run_gate(&args, profile);
    }
    if args.preview_only {
        let files: Vec<Value> = args
            .files
            .iter()
            .map(|p| {
                eprintln!("[bench] Vorschau {p}");
                bench_preview(p)
            })
            .collect();
        let out = json!({ "host": host_json(), "preview_only": true, "files": files });
        return write_out(&args, &out);
    }
    let gpu = Gpu::headless();
    if let Err(e) = &gpu {
        eprintln!("[bench] kein GPU-Gerät ({e}): ohne Proxy-Upload und Frame-Messung");
    }
    let gpu = gpu.ok();
    let registry = Arc::new(DecoderRegistry::with_builtin());
    let mut files = Vec::new();
    for path in &args.files {
        let (mut file, _, frame_json) =
            measure_with_frame(path, args.runs, gpu.as_ref(), &registry);
        file.json["frame"] = frame_json;
        files.push(file.json);
    }
    let out = json!({
        "host": host_json(),
        "adapter": gpu.as_ref().map_or(Value::Null, measure::adapter_json),
        "runs": args.runs,
        "files": files,
    });
    write_out(&args, &out)
}

/// Schreibt das Ergebnis nach `--out` oder auf stdout.
fn write_out(args: &Args, out: &Value) -> ExitCode {
    let text = serde_json::to_string_pretty(out).unwrap_or_default();
    match &args.out {
        Some(p) => {
            if let Err(e) = std::fs::write(p, &text) {
                eprintln!("Schreiben nach {p} fehlgeschlagen: {e}");
                return ExitCode::FAILURE;
            }
        }
        None => println!("{text}"),
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argumente_werden_geparst() {
        let a = parse_args(
            ["--runs", "3", "--out", "x.json", "a", "b"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(
            (a.runs, a.out.as_deref(), a.files.len()),
            (3, Some("x.json"), 2)
        );
        assert!(!a.preview_only);
        let p = parse_args(["--preview-only", "a"].into_iter().map(String::from)).unwrap();
        assert!(p.preview_only);
        assert!(parse_args(["--runs", "0"].into_iter().map(String::from)).is_err());
        assert!(parse_args(["--wat"].into_iter().map(String::from)).is_err());
    }

    #[test]
    fn cli_gate_flag() {
        let a = parse_args(
            ["--gate", "testbox", "--runs", "5", "x.nef"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(a.gate, Some(gate::GateProfile::Testbox));
        let r = parse_args(
            ["--gate", "reference", "x.nef"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(r.gate, Some(gate::GateProfile::Reference));
        let e = parse_args(["--gate", "foo", "x.nef"].into_iter().map(String::from))
            .err()
            .unwrap();
        assert!(e.contains("reference") && e.contains("testbox"), "{e}");
        assert!(parse_args(["--gate"].into_iter().map(String::from)).is_err());
        let ohne = parse_args(["x.nef"].into_iter().map(String::from)).unwrap();
        assert_eq!(ohne.gate, None);
    }

    /// `--retry-red-frames` (nur `ci.sh`, Manuel 2026-12-09 4C) gibt es nur
    /// mit `--gate`.
    #[test]
    fn cli_retry_red_frames() {
        let a = parse_args(
            ["--gate", "testbox", "--retry-red-frames", "x.nef"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert!(a.retry_red_frames);
        let ohne =
            parse_args(["--gate", "testbox", "x.nef"].into_iter().map(String::from)).unwrap();
        assert!(!ohne.retry_red_frames);
        assert!(
            parse_args(
                ["--retry-red-frames", "x.nef"]
                    .into_iter()
                    .map(String::from)
            )
            .is_err()
        );
    }

    #[test]
    fn gate_braucht_genau_eine_datei() {
        let zwei = parse_args(
            ["--gate", "testbox", "a", "b"]
                .into_iter()
                .map(String::from),
        );
        assert!(zwei.err().unwrap().contains("genau eine Datei"));
        let vorschau = parse_args(
            ["--gate", "testbox", "--preview-only", "a"]
                .into_iter()
                .map(String::from),
        );
        assert!(vorschau.is_err());
    }

    #[test]
    fn host_unter_linux_und_windows() {
        let linux = host_fields(
            "testbox\n",
            "processor : 0\nmodel name\t: Intel(R) Core(TM) i5-9400\n",
            |_| None,
        );
        assert_eq!(
            linux,
            (
                "testbox".to_string(),
                "Intel(R) Core(TM) i5-9400".to_string()
            )
        );
        let win = host_fields("", "", |k| match k {
            "COMPUTERNAME" => Some("WIN-VM".to_string()),
            "PROCESSOR_IDENTIFIER" => Some("Intel64 Family 6".to_string()),
            _ => None,
        });
        assert_eq!(win, ("WIN-VM".to_string(), "Intel64 Family 6".to_string()));
    }
}

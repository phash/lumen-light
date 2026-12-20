//! Geraete-Setup (Spec „GPU-Anbindung“, „Fehlerbehandlung“).
//!
//! eframe legt das wgpu-Geraet an: nur Vulkan bzw. DX12 (GL wird nie
//! gewaehlt), volle Adapter-Limits (sonst 8192-px-Grenze), die optionalen
//! Features (Timer, `FLOAT32_FILTERABLE`) soweit vorhanden, Present-Modus `HIGH_THROUGHPUT`, kein Dithering.

use std::sync::{Arc, Mutex, PoisonError};

use lumen_gpu::OPTIONAL_FEATURES;

use crate::{MIN_WINDOW_SIZE, START_WINDOW_SIZE, strings};

/// Fehler der App-Erzeugung, wenn eframe keinen wgpu-Zustand liefert
/// (technisches Detail, wird an `NO_GPU` angehaengt).
pub const NO_RENDER_STATE: &str = "eframe ohne wgpu_render_state";

/// Backends der App: Vulkan (Linux) und DX12 (Windows), nie GL.
pub const BACKENDS: wgpu::Backends = wgpu::Backends::VULKAN.union(wgpu::Backends::DX12);

/// Geraetebeschreibung fuer einen Adapter: optionale Features (Timer,
/// `FLOAT32_FILTERABLE` fuer den Detail-Cache), soweit er sie hat, und
/// seine vollen Limits.
pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor {
        label: Some("lumen"),
        required_features: adapter.features() & OPTIONAL_FEATURES,
        required_limits: adapter.limits(),
        ..Default::default()
    }
}

/// Fenster-Icon: die eingebettete 256er-PNG (`packaging/icons`), als RGBA8.
pub fn window_icon() -> egui::IconData {
    const PNG_256: &[u8] = include_bytes!("../../../packaging/icons/lumen-256.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(PNG_256))
        .read_info()
        .expect("eingebettetes Icon ist ein PNG");
    let mut buf = vec![0u8; reader.output_buffer_size().expect("Icon-Puffergroesse")];
    let info = reader.next_frame(&mut buf).expect("Icon dekodierbar");
    buf.truncate(info.buffer_size());
    assert_eq!(
        info.color_type,
        png::ColorType::Rgba,
        "Icon muss RGBA8 sein"
    );
    egui::IconData {
        rgba: buf,
        width: info.width,
        height: info.height,
    }
}

/// Fenster- und Geraeteoptionen fuer `eframe::run_native`.
pub fn native_options() -> eframe::NativeOptions {
    let viewport = egui::ViewportBuilder::default()
        .with_title(strings::APP_NAME)
        .with_app_id("lumen")
        .with_icon(Arc::new(window_icon()))
        .with_inner_size(START_WINDOW_SIZE)
        .with_min_inner_size(MIN_WINDOW_SIZE);
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = BACKENDS;
    setup.device_descriptor = Arc::new(device_descriptor);
    eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        dithering: false,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            surface: egui_wgpu::SurfaceConfig::HIGH_THROUGHPUT,
            wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Setzt den Handler fuer unbehandelte wgpu-Fehler: der erste Fehler landet
/// als Text im gemeinsamen Zustand (die App prueft ihn in jedem `logic()`),
/// es wird nie gepanikt. Ersetzt den Standard-Handler von wgpu (der panikt).
pub fn install_error_hook(device: &wgpu::Device) -> Arc<Mutex<Option<String>>> {
    let slot = Arc::new(Mutex::new(None));
    let ziel = Arc::clone(&slot);
    device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
        record_uncaptured(&ziel, &e);
    }));
    slot
}

/// Ein unbehandelter Fehler: `OutOfMemory` ist kein Geraeteverlust (das
/// Geraet wird mit `lumen-thumb-gpu` und `lumen-export` geteilt, ein
/// gescheiterter Hintergrundauftrag darf die App nicht neu starten; die
/// Vordergrund-Pfade fangen ihr OOM selbst in Fehlerbereichen), nur stderr.
/// Alles andere gilt weiter als Verlust (Review r1 APPEDITOR-13).
pub fn record_uncaptured(slot: &Mutex<Option<String>>, e: &wgpu::Error) {
    if matches!(e, wgpu::Error::OutOfMemory { .. }) {
        eprintln!("{}{e}", strings::GPU_UNCAPTURED_OOM_PREFIX);
        return;
    }
    let mut s = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if s.is_none() {
        *s = Some(e.to_string());
    }
}

/// stderr-Text und Exit-Code, wenn `run_native` keinen Adapter bzw. kein
/// Geraet bekommt (rein, `main.rs` gibt aus und zeigt den Dialog).
pub fn no_adapter_exit(err: &str) -> (String, i32) {
    (
        format!(
            "{}{}{err}{}",
            strings::NO_GPU,
            strings::DETAILS_PREFIX,
            strings::DETAILS_SUFFIX
        ),
        1,
    )
}

/// stderr-Zeile bei einem Software-Rasterer (`AdapterSummary::software`,
/// Spec „Software- oder GL-Adapter“), sonst `None`.
pub fn software_stderr(a: &lumen_gpu::AdapterSummary) -> Option<String> {
    a.software
        .then(|| format!("{}{}", strings::SOFTWARE_ADAPTER_PREFIX, a.name))
}

/// Ob ein Fehler von `run_native` „keine passende Grafikkarte“ bedeutet.
pub fn is_no_adapter(e: &eframe::Error) -> bool {
    matches!(
        e,
        eframe::Error::Wgpu(
            egui_wgpu::WgpuError::RequestAdapterError(_)
                | egui_wgpu::WgpuError::RequestDeviceError(_)
                | egui_wgpu::WgpuError::CustomNativeAdapterSelectionError(_)
                | egui_wgpu::WgpuError::NoSurfaceFormatsAvailable
        )
    ) || matches!(e, eframe::Error::AppCreation(inner) if inner.to_string() == NO_RENDER_STATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ohne_adapter_text_und_code() {
        let (text, code) = no_adapter_exit("x");
        assert!(text.starts_with(strings::NO_GPU), "{text}");
        assert!(text.ends_with(" (Details: x)"), "{text}");
        assert_eq!(code, 1);
    }

    #[test]
    fn optionen_wie_spec() {
        let o = native_options();
        assert!(matches!(o.renderer, eframe::Renderer::Wgpu));
        assert!(!o.dithering);
        assert_eq!(
            o.wgpu_options.surface.desired_maximum_frame_latency,
            egui_wgpu::SurfaceConfig::HIGH_THROUGHPUT.desired_maximum_frame_latency
        );
        let egui_wgpu::WgpuSetup::CreateNew(setup) = &o.wgpu_options.wgpu_setup else {
            panic!("CreateNew erwartet");
        };
        assert_eq!(setup.instance_descriptor.backends, BACKENDS);
        assert!(!BACKENDS.contains(wgpu::Backends::GL));
        assert_eq!(o.viewport.min_inner_size, Some(egui::vec2(960.0, 600.0)));
    }

    #[test]
    fn software_adapter_zeile() {
        let mut a = lumen_gpu::AdapterSummary {
            name: "llvmpipe".into(),
            device_type: wgpu::DeviceType::Cpu,
            backend: wgpu::Backend::Vulkan,
            software: true,
        };
        assert_eq!(
            software_stderr(&a),
            Some(format!("{}llvmpipe", strings::SOFTWARE_ADAPTER_PREFIX))
        );
        a.software = false;
        assert_eq!(software_stderr(&a), None);
    }

    /// APPEDITOR-13: OOM eines Hintergrundauftrags ohne Fehlerbereich gilt
    /// nicht als Geraeteverlust, ein Validierungsfehler weiter schon.
    #[test]
    fn oom_im_hintergrund_kein_neustart() {
        let slot = Mutex::new(None);
        let oom = wgpu::Error::OutOfMemory {
            source: Box::new(std::io::Error::other("oom")),
        };
        record_uncaptured(&slot, &oom);
        assert_eq!(*slot.lock().unwrap(), None);
        let v = wgpu::Error::Validation {
            source: Box::new(std::io::Error::other("v")),
            description: "kaputt".into(),
        };
        record_uncaptured(&slot, &v);
        assert!(slot.lock().unwrap().is_some());
    }

    #[test]
    fn fehler_ohne_adapter_erkannt() {
        let e = eframe::Error::Wgpu(egui_wgpu::WgpuError::NoSurfaceFormatsAvailable);
        assert!(is_no_adapter(&e));
        let e = eframe::Error::AppCreation(NO_RENDER_STATE.into());
        assert!(is_no_adapter(&e));
        let e = eframe::Error::AppCreation("anderes".into());
        assert!(!is_no_adapter(&e));
    }
}

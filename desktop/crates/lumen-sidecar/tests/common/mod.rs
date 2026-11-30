//! Beispieldatei aus der Spec („Format (Version 1)“).
#![allow(dead_code)]

use std::path::PathBuf;

use lumen_core::adjustments::{Adjustments, ProcessVersion, ToneCurve, ToneCurvePoint};
use lumen_core::edit_state::ImageEditState;
use lumen_core::lens::LensCorrection;
use lumen_core::transform::CropRect;
use lumen_sidecar::{Fingerprint, ImageRef, SidecarFile};

/// Repo-Wurzel fuer Laufzeit-Pfade: `LUMEN_REPO_ROOT`, sonst relativ zum
/// Crate (wie lumen-core `tests/common::repo_root`). Die Windows-VM kennt den
/// testbox-Pfad aus `CARGO_MANIFEST_DIR` nicht.
pub fn repo_root() -> PathBuf {
    match std::env::var_os("LUMEN_REPO_ROOT") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
    }
}

pub fn beispiel_fingerabdruck() -> Fingerprint {
    let mut b = [0u8; 32];
    b[0] = 0x9f;
    b[1] = 0x2c;
    for (i, v) in b.iter_mut().enumerate().skip(2) {
        *v = (i as u8).wrapping_mul(37);
    }
    Fingerprint(b)
}

pub fn beispiel_stand() -> ImageEditState {
    let mut a = Adjustments::new_image();
    a.exposure = 0.35;
    a.contrast = 0.1;
    a.highlights = -0.2;
    a.shadows = 0.15;
    a.temperature = 0.05;
    a.vibrance = 0.2;
    a.process_version = Some(ProcessVersion::V2);
    a.tone_curve = Some(ToneCurve {
        points: vec![
            ToneCurvePoint { x: 0.0, y: 0.0 },
            ToneCurvePoint { x: 0.5, y: 0.56 },
            ToneCurvePoint { x: 1.0, y: 1.0 },
        ],
    });
    ImageEditState {
        adjustments: a,
        masks: vec![],
        crop: Some(CropRect::default()),
        straighten_angle: 0.0,
        lens_correction: Some(LensCorrection::default()),
        lens_profile_id: None,
        manual_lens_override: false,
    }
}

pub fn beispiel() -> SidecarFile {
    SidecarFile {
        writer: "Lumen 0.1.0".to_owned(),
        saved_at: "2026-11-30T14:03:12.345Z".to_owned(),
        image: ImageRef {
            file_name: "DSC_0001.NEF".to_owned(),
            path: None,
            size: 30_411_264,
            fingerprint: beispiel_fingerabdruck(),
        },
        edit_state: beispiel_stand(),
    }
}

/// Beispieldatei als JSON-Wert, zum gezielten Verbiegen in Tests.
pub fn beispiel_json() -> serde_json::Value {
    serde_json::from_slice(&lumen_sidecar::to_bytes(&beispiel())).unwrap()
}

pub fn bytes(v: &serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(v).unwrap()
}

/// Temp-Ordner unter `std::env::temp_dir()` mit PID und Testname. Wird beim
/// Anlegen geleert und beim Drop entfernt (Rechte vorher zurueckgesetzt, damit
/// `chmod 0555`/`0000` aus Rechte-Tests das Aufraeumen nicht blockiert).
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("lumen-sidecar-{}-{name}", std::process::id()));
        if p.exists() {
            freigeben(&p);
            std::fs::remove_dir_all(&p).unwrap();
        }
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }

    pub fn join(&self, s: impl AsRef<std::path::Path>) -> PathBuf {
        self.0.join(s)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        freigeben(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Setzt rekursiv Ordner auf 0755 und Dateien auf 0644 (nur Unix).
fn freigeben(p: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(meta) = std::fs::symlink_metadata(p) else {
            return;
        };
        if meta.is_dir() {
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755));
            if let Ok(rd) = std::fs::read_dir(p) {
                for e in rd.flatten() {
                    freigeben(&e.path());
                }
            }
        } else if meta.is_file() {
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o644));
        }
    }
    #[cfg(not(unix))]
    let _ = p;
}

/// Bestand eines Ordners (nicht rekursiv): Name -> Inhalt.
pub fn inventory(dir: &std::path::Path) -> std::collections::BTreeMap<std::ffi::OsString, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let bytes = if e.file_type().unwrap().is_file() {
                std::fs::read(e.path()).unwrap()
            } else {
                Vec::new()
            };
            (e.file_name(), bytes)
        })
        .collect()
}

/// Laeuft der Test als root? Dann greifen Dateirechte nicht (SKIP).
#[cfg(unix)]
pub fn ist_root() -> bool {
    // SAFETY: geteuid hat keine Vorbedingungen.
    unsafe { libc::geteuid() == 0 }
}

#[cfg(unix)]
pub fn chmod(p: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Beispiel-Begleitdatei mit eigenem `savedAt` und Belichtung.
pub fn datei(saved_at: &str, exposure: f64, path: Option<String>) -> SidecarFile {
    let mut f = beispiel();
    f.saved_at = saved_at.to_owned();
    f.edit_state.adjustments.exposure = exposure;
    f.image.path = path;
    f
}

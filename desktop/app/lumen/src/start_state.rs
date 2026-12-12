//! Startzustand eines Bildes: eine Regel fuer Editor und Export (Spec E13).
//! Katalog-Zeile > passende Begleitdatei > Standard (Linsenautomatik bei RAW).
//! Reine Funktionen ohne I/O; Banner und Seiteneffekte bleiben beim Aufrufer.

use lumen_catalog::events::StoredSidecar;
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::EditorState;
use lumen_core::lens_profile::auto_lens;
use lumen_raw::{RawMeta, SourceFormat};
use lumen_sidecar::{DiskState, Loaded};

/// Hinweis aus der Startzustand-Entscheidung (Editor: Banner, Export: Notiz).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartHint {
    None,
    /// Begleitdatei aus einer neueren Lumen-Version (nie anwenden).
    SidecarNewer,
    /// Begleitdatei kaputt.
    SidecarBroken,
    /// Begleitdatei nicht lesbar (Abweichung zum Plan: eigener Fall, der
    /// Editor zeigt dafuer einen eigenen Text).
    SidecarUnreadable,
    /// Begleitdatei weicht vom Katalogstand ab (Katalog gewinnt, Datei
    /// bleibt uebernehmbar).
    SidecarForeign,
    /// Begleitdatei gehoert zu einem anderen Bild (andere Groesse).
    SidecarOtherImage,
}

/// Standard-Stand: `EditorState::new()` plus bei RAW mit Profil-Treffer die
/// Profil-Automatik (`lensCorrection`, `lensProfileId`,
/// `manualLensOverride = false`; Web `Editor.tsx:806-816`).
pub fn default_state_for(format: Option<SourceFormat>, meta: Option<&RawMeta>) -> ImageEditState {
    let mut st = EditorState::new().to_edit_state();
    if !matches!(format, Some(SourceFormat::Raw(_))) {
        return st;
    }
    let Some(m) = meta else {
        return st;
    };
    if let Some((korrektur, id)) =
        auto_lens(Some(&m.make), Some(&m.model), m.focal_len.map(f64::from))
    {
        st.lens_correction = Some(korrektur);
        st.lens_profile_id = Some(id.to_owned());
        st.manual_lens_override = false;
    }
    st
}

/// Begleitdatei fremd geaendert gegenueber der im Katalog gemerkten
/// Signatur (Laenge + SHA-256 wie `OwnWrites`); keine gemerkte Signatur
/// zaehlt als fremd. Ein Stand gleich dem des Katalogs ist kein Konflikt.
fn sidecar_foreign_to_catalog(
    disk: &DiskState,
    file_state: &ImageEditState,
    catalog_state: &ImageEditState,
    stored: Option<&StoredSidecar>,
) -> bool {
    let gleich = stored.is_some_and(|g| g.len == disk.len && g.sha256 == disk.sha256);
    !gleich && file_state != catalog_state
}

/// Startzustand: Katalog-Zeile, sonst passende Begleitdatei (gleiche
/// Dateigroesse), sonst `standard`. Der Hinweis nennt die Faelle, in denen
/// der Editor ein Banner zeigt. `catalog_sig` ist die im Katalog gemerkte
/// Signatur der Begleitdatei (Abweichung zum Plan: `StoredSidecar` statt
/// `DiskState`, das ist der vorhandene Typ).
pub fn start_state(
    catalog: Option<&ImageEditState>,
    catalog_sig: Option<&StoredSidecar>,
    sidecar: Option<&Loaded>,
    file_size: Option<u64>,
    standard: ImageEditState,
) -> (ImageEditState, StartHint) {
    let mut start = standard;
    let mut hint = StartHint::None;
    match sidecar {
        Some(Loaded::Ok { file, disk, .. }) if Some(file.image.size) == file_size => {
            start = file.edit_state.clone();
            if let Some(k) = catalog
                && sidecar_foreign_to_catalog(disk, &file.edit_state, k, catalog_sig)
            {
                hint = StartHint::SidecarForeign;
            }
        }
        Some(Loaded::Ok { .. }) => hint = StartHint::SidecarOtherImage,
        Some(Loaded::Newer { .. }) => hint = StartHint::SidecarNewer,
        Some(Loaded::Corrupt { .. }) => hint = StartHint::SidecarBroken,
        Some(Loaded::Unreadable { .. }) => hint = StartHint::SidecarUnreadable,
        Some(Loaded::Missing) | None => {}
    }
    if let Some(k) = catalog {
        start = k.clone();
    }
    (start, hint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_raw::RawFormat;
    use lumen_sidecar::{Fingerprint, ImageRef, Location, SidecarFile};

    fn zustand(wert: f64) -> ImageEditState {
        let mut s = EditorState::new().to_edit_state();
        s.adjustments.exposure = wert;
        s
    }

    fn disk(b: u8) -> DiskState {
        DiskState {
            len: 10,
            mtime: None,
            sha256: [b; 32],
        }
    }

    fn datei(wert: f64, size: u64, b: u8) -> Loaded {
        Loaded::Ok {
            file: SidecarFile {
                writer: "test".into(),
                saved_at: "2026-12-12T00:00:00.000Z".into(),
                image: ImageRef {
                    file_name: "a.NEF".into(),
                    path: None,
                    size,
                    fingerprint: Fingerprint([0; 32]),
                },
                edit_state: zustand(wert),
            },
            at: Location::Beside,
            disk: disk(b),
        }
    }

    fn sig(b: u8) -> StoredSidecar {
        StoredSidecar {
            saved_at: None,
            len: 10,
            mtime_ns: None,
            sha256: [b; 32],
        }
    }

    #[test]
    fn katalog_gewinnt() {
        let k = zustand(1.0);
        let l = datei(2.0, 100, 1);
        let (st, h) = start_state(Some(&k), Some(&sig(1)), Some(&l), Some(100), zustand(0.0));
        assert_eq!(st, k);
        assert_eq!(h, StartHint::None);
    }

    #[test]
    fn begleitdatei_ohne_katalog() {
        let l = datei(2.0, 100, 1);
        let (st, h) = start_state(None, None, Some(&l), Some(100), zustand(0.0));
        assert_eq!(st, zustand(2.0));
        assert_eq!(h, StartHint::None);
    }

    #[test]
    fn fremde_groesse_standard_mit_hinweis() {
        let l = datei(2.0, 100, 1);
        let (st, h) = start_state(None, None, Some(&l), Some(999), zustand(0.0));
        assert_eq!(st, zustand(0.0));
        assert_eq!(h, StartHint::SidecarOtherImage);
    }

    #[test]
    fn neuere_begleitdatei_katalogstand_mit_hinweis() {
        let k = zustand(1.0);
        let l = datei(2.0, 100, 7);
        let (st, h) = start_state(Some(&k), Some(&sig(1)), Some(&l), Some(100), zustand(0.0));
        assert_eq!(st, k, "Katalog gewinnt");
        assert_eq!(h, StartHint::SidecarForeign);
    }

    #[test]
    fn begleitdatei_neuer_defekt_unlesbar_nur_hinweis() {
        let k = zustand(1.0);
        let faelle = [
            (
                Loaded::Newer {
                    at: Location::Beside,
                    disk: disk(1),
                },
                StartHint::SidecarNewer,
            ),
            (
                Loaded::Corrupt {
                    at: Location::Beside,
                    disk: disk(1),
                    reason: "kaputt".into(),
                },
                StartHint::SidecarBroken,
            ),
            (
                Loaded::Unreadable {
                    at: Location::Beside,
                    error: std::io::Error::other("weg"),
                },
                StartHint::SidecarUnreadable,
            ),
        ];
        for (l, erwartet) in &faelle {
            // Mit Katalog: Katalogstand, Hinweis.
            let (st, h) = start_state(Some(&k), None, Some(l), Some(100), zustand(0.0));
            assert_eq!(st, k);
            assert_eq!(h, *erwartet);
            // Ohne Katalog: Standard, Hinweis.
            let (st, h) = start_state(None, None, Some(l), Some(100), zustand(0.0));
            assert_eq!(st, zustand(0.0));
            assert_eq!(h, *erwartet);
        }
    }

    #[test]
    fn raw_ohne_alles_mit_linsenautomatik() {
        let m = RawMeta {
            make: "Nikon".into(),
            model: "NIKON D7100".into(),
            focal_len: Some(18.0),
            ..RawMeta::default()
        };
        let st = default_state_for(Some(SourceFormat::Raw(RawFormat::Nef)), Some(&m));
        let id = st.lens_profile_id.expect("Profil gesetzt");
        assert!(id.starts_with("nikon-d7100"), "{id}");
        assert!(!st.manual_lens_override);
        let (s2, h) = start_state(
            None,
            None,
            None,
            Some(1),
            default_state_for(Some(SourceFormat::Raw(RawFormat::Nef)), Some(&m)),
        );
        assert!(s2.lens_profile_id.is_some());
        assert_eq!(h, StartHint::None);
    }

    #[test]
    fn jpeg_ohne_alles_ohne_linsenautomatik() {
        let m = RawMeta {
            make: "Nikon".into(),
            model: "NIKON D7100".into(),
            focal_len: Some(18.0),
            ..RawMeta::default()
        };
        let st = default_state_for(Some(SourceFormat::Jpeg), Some(&m));
        assert_eq!(st.lens_profile_id, None);
        assert_eq!(st, EditorState::new().to_edit_state());
    }
}

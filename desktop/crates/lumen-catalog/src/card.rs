//! Kartenerkennung (Spec N6 „Kartenerkennung“, „Kamera-Import → Erkennung“).
//! Karte = Volume mit `DCIM/` in der Wurzel; Linux nur unter
//! `/run/media/$USER/` und `/media/$USER/`, Windows jedes Laufwerk ausser
//! Systemlaufwerk, Netz, CD und ohne Wurzel (`volumes::windows`).
//! `LUMEN_CARD_ROOTS` (Pfadliste, Trenner wie `PATH`) ersetzt die Erkennung.
//! Der Kamera-Import selbst kommt mit Task 17.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::volumes::VolumeInfo;

/// Testhaken: Pfadliste, die die Erkennung ersetzt.
pub const CARD_ROOTS_ENV: &str = "LUMEN_CARD_ROOTS";

/// Karte = Volume-Identitaet (bei `LUMEN_CARD_ROOTS`: `path:<wurzel>`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CardId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardInfo {
    pub id: CardId,
    /// Volume-Label, sonst letzter Teil des Einhaengepunkts.
    pub label: String,
    pub root: PathBuf,
}

/// `DCIM/` in der Wurzel.
pub fn is_card_root(root: &Path) -> bool {
    root.join("DCIM").is_dir()
}

/// Linux: Einhaengepunkt direkt unter `/run/media/<user>/` oder
/// `/media/<user>/`; ohne bekannten Benutzer jede Benutzerebene.
pub fn linux_card_mount(mount: &Path, user: Option<&str>) -> bool {
    ["/run/media", "/media"].iter().any(|base| {
        let Ok(rest) = mount.strip_prefix(base) else {
            return false;
        };
        let teile: Vec<_> = rest.components().collect();
        teile.len() == 2 && user.is_none_or(|u| teile[0].as_os_str() == u)
    })
}

fn label_of(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Inhalt von `LUMEN_CARD_ROOTS`; leer oder nicht gesetzt → `None`.
pub fn card_roots_override(var: Option<OsString>) -> Option<Vec<PathBuf>> {
    let var = var.filter(|v| !v.is_empty())?;
    let roots: Vec<PathBuf> = std::env::split_paths(&var)
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    (!roots.is_empty()).then_some(roots)
}

/// Karten aus einer Pfadliste: jeder vorhandene Ordner ist eine Karte.
pub fn cards_from_roots(roots: &[PathBuf]) -> Vec<CardInfo> {
    roots
        .iter()
        .filter(|r| r.is_dir())
        .map(|r| CardInfo {
            id: CardId(format!("path:{}", r.display())),
            label: label_of(r),
            root: r.clone(),
        })
        .collect()
}

/// Karten unter Volumes: jedes mit `is_card`, eine je Identitaet.
pub fn cards_from_volumes(vols: &[VolumeInfo]) -> Vec<CardInfo> {
    crate::volumes::dedupe_identities(vols)
        .into_iter()
        .filter(|v| v.is_card)
        .map(|v| CardInfo {
            id: CardId(v.identity.clone()),
            label: v
                .label
                .clone()
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| label_of(&v.mount_path)),
            root: v.mount_path,
        })
        .collect()
}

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

/// `DCIM/` in der Wurzel; ein symbolischer Link `DCIM` zaehlt nicht (er
/// koennte auf einen beliebigen Ordner zeigen, CATALOGA-11).
pub fn is_card_root(root: &Path) -> bool {
    std::fs::symlink_metadata(root.join("DCIM")).is_ok_and(|m| m.is_dir())
}

/// Fehlertext: das Ziel liegt auf einer Speicherkarte (A47).
pub const TARGET_ON_CARD_TEXT: &str =
    "Das Ziel liegt auf einer Speicherkarte. Lumen schreibt nie auf eine Karte.";

/// Ziel des Kamera-Imports bzw. der Fotos-Wurzel abgelehnt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TargetError {
    /// Pfad liegt (kanonisch) auf einer erkannten Karte, einer Wurzel aus
    /// `LUMEN_CARD_ROOTS` bzw. einem Volume mit `DCIM/` (A47). Es wurde
    /// nichts angelegt.
    #[error("{}", TARGET_ON_CARD_TEXT)]
    OnCard,
}

/// Wurzeln, unter denen Lumen nie schreibt: die Pfadliste aus
/// `LUMEN_CARD_ROOTS` (auch nicht eingehaengte Eintraege), erkannte Karten
/// und jedes Volume mit `DCIM/` in der Wurzel (`is_card`, auch Wechsel-
/// datentraeger, die die Plattform-Erkennung nicht als Karte meldet).
pub fn guard_roots(
    override_roots: Option<&[PathBuf]>,
    cards: &[CardInfo],
    vols: &[VolumeInfo],
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = override_roots.unwrap_or_default().to_vec();
    out.extend(cards.iter().map(|c| c.root.clone()));
    out.extend(
        vols.iter()
            .filter(|v| v.is_card)
            .map(|v| v.mount_path.clone()),
    );
    out
}

/// Liegt `path` (kanonisch aufgeloest, auch wenn er noch nicht existiert)
/// unter einer der Wurzeln? Verglichen wird kanonisch und roh, unter
/// Windows ohne Gross/Klein und ohne `\\?\`-Praefix.
pub fn on_card(path: &Path, roots: &[PathBuf]) -> bool {
    let p = resolve_lenient(path);
    roots.iter().any(|r| {
        let rc = resolve_lenient(r);
        under(&p, &rc) || under(&p, r) || under(path, r)
    })
}

fn under(p: &Path, root: &Path) -> bool {
    if root.as_os_str().is_empty() {
        return false;
    }
    if cfg!(windows) {
        let norm = |x: &Path| {
            let s = x.to_string_lossy().to_lowercase();
            PathBuf::from(s.strip_prefix(r"\\?\").map_or(s.clone(), str::to_owned))
        };
        norm(p).starts_with(norm(root))
    } else {
        p.starts_with(root)
    }
}

/// Pfad, wie das Betriebssystem ihn beim Anlegen aufloesen wuerde:
/// vorhandene Teile kanonisch (Links aufgeloest), fehlende Teile
/// woertlich; `..` hinter einem fehlenden Teil nimmt diesen wieder weg
/// (`create_dir_all` legt ihn erst an), `..` im vorhandenen Teil geht zum
/// Elternordner des kanonischen Pfads. Relative Pfade gelten ab dem
/// aktuellen Verzeichnis.
pub(crate) fn resolve_lenient(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut cur = PathBuf::new();
    // Zahl der woertlichen (noch fehlenden) Teile am Ende von `cur`.
    let mut virt = 0usize;
    if p.is_relative()
        && let Ok(d) = std::env::current_dir()
    {
        cur = std::fs::canonicalize(&d).unwrap_or(d);
    }
    for c in p.components() {
        match c {
            // `C:` allein waere das aktuelle Verzeichnis des Laufwerks:
            // erst mit dem Wurzel-Trenner kanonisieren.
            Component::Prefix(_) => {
                cur = PathBuf::from(c.as_os_str());
                virt = 0;
            }
            Component::RootDir => {
                cur.push(c.as_os_str());
                if let Ok(k) = std::fs::canonicalize(&cur) {
                    cur = k;
                }
                virt = 0;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                // Ohne woertliche Teile ist `cur` kanonisch: Elternordner
                // per `pop` ist richtig (Links schon aufgeloest).
                cur.pop();
                virt = virt.saturating_sub(1);
            }
            Component::Normal(n) => {
                cur.push(n);
                if virt == 0
                    && let Ok(k) = std::fs::canonicalize(&cur)
                {
                    cur = k;
                } else {
                    virt += 1;
                }
            }
        }
    }
    cur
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

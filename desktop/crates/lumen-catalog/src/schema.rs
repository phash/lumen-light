//! Abbildung der Katalog-Spalten (Schema `001_init.sql`) auf Rust-Typen und
//! die volle Bildzeile `ImageRow`, wie sie `query::fetch_rows` liefert.

use std::path::PathBuf;

use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMeta};
use lumen_core::library::sharpness::SharpnessState;

use crate::ids::{FolderId, ImageId, VolumeId};

macro_rules! sql_zustand {
    ($(#[$doc:meta] $name:ident { $($var:ident => $sql:literal,)* })*) => {
        $(
            #[$doc]
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
            pub enum $name {
                #[default]
                $($var,)*
            }

            impl $name {
                /// Wert der Spalte (CHECK-Liste im Schema).
                pub fn as_sql(self) -> &'static str {
                    match self {
                        $($name::$var => $sql,)*
                    }
                }

                /// Unbekannter Wert → `None`.
                pub fn from_sql(s: &str) -> Option<Self> {
                    match s {
                        $($sql => Some($name::$var),)*
                        _ => None,
                    }
                }
            }
        )*
    };
}

sql_zustand! {
    /// `images.meta_state`: Metadaten (EXIF) gelesen? Erster Wert = Default.
    MetaState {
        Pending => "pending",
        Done => "done",
        Failed => "failed",
    }
    /// `images.hash_state`: Inhalts-Hash berechnet?
    HashState {
        Pending => "pending",
        Done => "done",
        Failed => "failed",
    }
    /// `images.sidecar_state`: Zustand der `.lumen`-Begleitdatei.
    SidecarState {
        None => "none",
        Ok => "ok",
        Newer => "newer",
        Corrupt => "corrupt",
        Unreadable => "unreadable",
        Mismatch => "mismatch",
    }
}

/// `images.color_label` (Wire-Name aus `lumen_core::library::meta`), `None` = NULL.
pub fn label_sql(label: Option<ColorLabel>) -> Option<&'static str> {
    label.map(ColorLabel::wire_name)
}

/// Gegenrichtung zu `label_sql`: `Some(None)` = NULL, `None` = unbekannter Text.
pub fn label_from_sql(s: Option<&str>) -> Option<Option<ColorLabel>> {
    match s {
        None => Some(None),
        Some(s) => ColorLabel::ALL
            .into_iter()
            .find(|l| l.wire_name() == s)
            .map(Some),
    }
}

/// `images.flag` (Wire-Name).
pub fn flag_sql(flag: ImageFlag) -> &'static str {
    flag.wire_name()
}

/// Gegenrichtung zu `flag_sql`.
pub fn flag_from_sql(s: &str) -> Option<ImageFlag> {
    [ImageFlag::None, ImageFlag::Pick, ImageFlag::Reject]
        .into_iter()
        .find(|f| f.wire_name() == s)
}

/// Eine Bildzeile mit Ort, EXIF, Meta und Zustaenden.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageRow {
    pub id: ImageId,
    pub folder_id: FolderId,
    pub volume_id: VolumeId,
    /// Absolut: `volumes.last_mount_path` + `folders.rel_path` + `file_name`;
    /// auch offline gefuellt (letzter bekannter Ort).
    pub path: PathBuf,
    pub file_name: String,
    pub size: u64,
    pub mtime_ns: i64,
    pub format: Option<String>,
    pub compression: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub captured_at: Option<i64>,
    pub sort_time: i64,
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub focal_len: Option<f32>,
    pub iso: Option<u32>,
    pub f_number: Option<f32>,
    pub exposure_time: Option<String>,
    pub meta: ImageMeta,
    pub missing: bool,
    /// Volume gerade nicht eingehaengt (≠ `missing`).
    pub offline: bool,
    pub meta_state: MetaState,
    pub hash_state: HashState,
    pub sidecar_state: SidecarState,
    /// `edits.edit_hash`, `None` ohne Bearbeitungszeile.
    pub edit_hash: Option<[u8; 32]>,
    pub imported_at: i64,
    /// N11: Zustand des gespeicherten Schaerfe-Urteils (`sharpness_state`).
    pub sharpness: SharpnessState,
}

/// N11: Bild ohne gueltiges Schaerfe-Urteil, das der Schaerfe-Check messen
/// soll (`Catalog::sharpness_candidates`). Traegt alles, was der Mess-Thread
/// fuer Messung und `SharpnessRecord` braucht (die App nutzt den Typ direkt,
/// Preflight F19): Pfad zum Lesen, `size`/`mtime_ns`/`content_sha256` zur
/// Messzeit, `offline`/`missing` zum Ueberspringen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharpCandidate {
    pub id: ImageId,
    /// Absolut wie `ImageRow::path` (auch offline: letzter bekannter Ort).
    pub path: PathBuf,
    pub size: u64,
    pub mtime_ns: i64,
    pub content_sha256: Option<[u8; 32]>,
    /// Volume gerade nicht eingehaengt.
    pub offline: bool,
    pub missing: bool,
}

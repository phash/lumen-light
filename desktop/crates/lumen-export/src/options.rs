//! Export-Optionen und die drei festen Vorgaben.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Jpeg { quality: u8 },
    Png,
    Tiff { deflate: bool },
}

impl Format {
    pub fn extension(&self) -> &'static str {
        match self {
            Format::Jpeg { .. } => "jpg",
            Format::Png => "png",
            Format::Tiff { .. } => "tif",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Original,
    LongEdge(u32),
}

impl Size {
    pub const MIN_LONG_EDGE: u32 = 256;
    pub const MAX_LONG_EDGE: u32 = 16384;

    /// Lange Kante, auf 256..=16384 geklemmt.
    pub fn long_edge(n: u32) -> Size {
        Size::LongEdge(n.clamp(Self::MIN_LONG_EDGE, Self::MAX_LONG_EDGE))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaMode {
    CameraLens,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    BesideOriginal,
    Folder(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOptions {
    pub format: Format,
    pub size: Size,
    pub meta: MetaMode,
    pub target: Target,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Web,
    Full,
    Tiff16,
}

impl Preset {
    pub fn options(self, target: Target) -> ExportOptions {
        let (format, size) = match self {
            Preset::Web => (Format::Jpeg { quality: 85 }, Size::LongEdge(2048)),
            Preset::Full => (Format::Jpeg { quality: 92 }, Size::Original),
            Preset::Tiff16 => (Format::Tiff { deflate: true }, Size::Original),
        };
        ExportOptions {
            format,
            size,
            meta: MetaMode::CameraLens,
            target,
        }
    }

    /// Vorgabe, deren Werte (ohne Ziel) die Optionen genau treffen.
    pub fn matching(o: &ExportOptions) -> Option<Preset> {
        [Preset::Web, Preset::Full, Preset::Tiff16]
            .into_iter()
            .find(|p| {
                let q = p.options(o.target.clone());
                q.format == o.format && q.size == o.size && q.meta == o.meta
            })
    }
}

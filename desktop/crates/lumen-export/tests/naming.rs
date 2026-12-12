use lumen_export::*;
use std::path::{Path, PathBuf};

#[test]
fn stamm_ohne_letzte_endung() {
    assert_eq!(stem_of(Path::new("/f/DSC_0001.NEF")), "DSC_0001");
    assert_eq!(stem_of(Path::new("/f/a.b.tif")), "a.b");
    assert_eq!(stem_of(Path::new("/f/.x")), ".x");
}

#[test]
fn ziel_neben_original() {
    assert_eq!(
        target_dir(Path::new("/f/a.NEF"), &Target::BesideOriginal),
        PathBuf::from("/f/Export")
    );
    assert_eq!(
        target_dir(Path::new("/f/a.NEF"), &Target::Folder("/x".into())),
        PathBuf::from("/x")
    );
}

#[test]
fn vorgaben_werte() {
    let w = Preset::Web.options(Target::BesideOriginal);
    assert_eq!(w.format, Format::Jpeg { quality: 85 });
    assert_eq!(w.size, Size::LongEdge(2048));
    assert_eq!(w.meta, MetaMode::CameraLens);
    let f = Preset::Full.options(Target::BesideOriginal);
    assert_eq!(f.format, Format::Jpeg { quality: 92 });
    assert_eq!(f.size, Size::Original);
    let t = Preset::Tiff16.options(Target::BesideOriginal);
    assert_eq!(t.format, Format::Tiff { deflate: true });
    assert_eq!(t.size, Size::Original);
    assert_eq!(t.format.extension(), "tif");
    assert_eq!(Format::Png.extension(), "png");
    assert_eq!(f.format.extension(), "jpg");
}

#[test]
fn vorgabe_erkannt_und_geaendert() {
    let mut o = Preset::Web.options(Target::Folder("/x".into()));
    assert_eq!(Preset::matching(&o), Some(Preset::Web));
    o.format = Format::Jpeg { quality: 84 };
    assert_eq!(Preset::matching(&o), None);
}

#[test]
fn lange_kante_geklemmt() {
    assert_eq!(Size::long_edge(100), Size::LongEdge(256));
    assert_eq!(Size::long_edge(20000), Size::LongEdge(16384));
    assert_eq!(Size::long_edge(2048), Size::LongEdge(2048));
}

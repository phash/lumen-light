//! `MetadataRegistry`: eingebaute Leser (LibRaw, EXIF) mit Schluesseln ohne
//! Praefix, fremde Leser nur mit `x.`-Schluesseln (Regel der Plugin-Manifeste).

#[path = "common/jpeg_patch.rs"]
mod jpeg_patch;
#[path = "common/tiff_builder.rs"]
mod tiff_builder;

use std::sync::Arc;

use image::{ImageBuffer, Rgb};
use lumen_raw::meta_registry::{
    BUILTIN_KEYS, MetaKey, MetaValue, MetadataReader, MetadataRegistry,
};
use lumen_raw::{RawError, RawSource, TaskCx, testutil};
use tiff_builder::{Ifd, Wert, tiff};

fn wert<'a>(v: &'a [(MetaKey, MetaValue)], k: &str) -> Option<&'a MetaValue> {
    v.iter().find(|(key, _)| key.0 == k).map(|(_, w)| w)
}

fn exif_jpeg() -> Vec<u8> {
    let exif_ifd = Ifd::neu(vec![
        (0x8827, Wert::Short(400)),
        (0x9003, Wert::Ascii("2024:07:15 13:45:30".to_owned())),
    ]);
    let exif = tiff(
        true,
        &Ifd::neu(vec![
            (0x010F, Wert::Ascii("Lumen".to_owned())),
            (0x0110, Wert::Ascii("Testkamera".to_owned())),
            (0x8769, Wert::Ifd(exif_ifd)),
        ]),
    );
    let bild: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(24, 12, Rgb([9, 8, 7]));
    jpeg_patch::mit_exif(&jpeg_patch::rgb_jpeg(bild), &exif)
}

#[test]
fn eingebaute_schluessel() {
    let reg = MetadataRegistry::with_builtin();
    let src = RawSource::from_bytes("a.jpg", exif_jpeg());
    let v = reg.read_all(&src, &TaskCx::default());
    assert_eq!(wert(&v, "make"), Some(&MetaValue::Text("Lumen".to_owned())));
    assert_eq!(
        wert(&v, "model"),
        Some(&MetaValue::Text("Testkamera".to_owned()))
    );
    assert_eq!(wert(&v, "iso"), Some(&MetaValue::Int(400)));
    assert_eq!(
        wert(&v, "captured_at"),
        Some(&MetaValue::Time(1_721_051_130))
    );
    assert_eq!(wert(&v, "width"), Some(&MetaValue::Int(24)));
    assert_eq!(wert(&v, "height"), Some(&MetaValue::Int(12)));
    assert_eq!(wert(&v, "orientation"), Some(&MetaValue::Int(1)));
    // Nur bekannte Schluessel, jeder hoechstens einmal.
    for (k, _) in &v {
        assert!(BUILTIN_KEYS.contains(&k.0.as_str()), "{}", k.0);
        assert_eq!(v.iter().filter(|(x, _)| x == k).count(), 1, "{}", k.0);
    }
    // Leere Felder fehlen statt leerer Text.
    assert_eq!(wert(&v, "lens"), None);

    if let Some(path) = testutil::fixture("Nikon_D7100.NEF") {
        let src = RawSource::open(&path).expect("open");
        let v = reg.read_all(&src, &TaskCx::default());
        assert_eq!(wert(&v, "make"), Some(&MetaValue::Text("Nikon".to_owned())));
        assert_eq!(wert(&v, "iso"), Some(&MetaValue::Int(200)));
        assert_eq!(wert(&v, "f_number"), Some(&MetaValue::Real(8.0)));
        assert_eq!(
            wert(&v, "exposure_time"),
            Some(&MetaValue::Text("1/500".to_owned()))
        );
        assert!(
            matches!(wert(&v, "compression"), Some(MetaValue::Text(t)) if t == "lossless" || t == "lossy")
        );
        assert!(matches!(wert(&v, "focal_len"), Some(MetaValue::Real(f)) if *f > 0.0));
        assert!(matches!(wert(&v, "width"), Some(MetaValue::Int(w)) if *w > 5000));
    } else {
        assert!(!testutil::require_fixtures(), "Nikon_D7100.NEF fehlt");
    }
}

/// Fremder Leser mit festen Antworten.
struct Fremd(Vec<(MetaKey, MetaValue)>);

impl MetadataReader for Fremd {
    fn id(&self) -> &str {
        "fremd"
    }

    fn read_meta(
        &self,
        _src: &RawSource,
        _cx: &TaskCx,
    ) -> Result<Vec<(MetaKey, MetaValue)>, RawError> {
        Ok(self.0.clone())
    }
}

fn k(s: &str) -> MetaKey {
    MetaKey(s.to_owned())
}

#[test]
fn fremder_schluessel_ohne_praefix_verworfen() {
    let mut reg = MetadataRegistry::with_builtin();
    reg.register(Arc::new(Fremd(vec![
        (k("make"), MetaValue::Text("Gefaelscht".to_owned())),
        (k("rating"), MetaValue::Int(5)),
        (k("x"), MetaValue::Int(1)),
        (k("x."), MetaValue::Int(2)),
        (k("X.gross"), MetaValue::Int(3)),
    ])));
    let src = RawSource::from_bytes("a.jpg", exif_jpeg());
    let v = reg.read_all(&src, &TaskCx::default());
    assert_eq!(wert(&v, "make"), Some(&MetaValue::Text("Lumen".to_owned())));
    for weg in ["rating", "x", "x.", "X.gross"] {
        assert_eq!(wert(&v, weg), None, "{weg}");
    }
    // Ein fehlerhafter fremder Leser stoert die eingebauten nicht.
    struct Kaputt;
    impl MetadataReader for Kaputt {
        fn id(&self) -> &str {
            "kaputt"
        }
        fn read_meta(
            &self,
            _src: &RawSource,
            _cx: &TaskCx,
        ) -> Result<Vec<(MetaKey, MetaValue)>, RawError> {
            Err(RawError::Unsupported {
                detail: "nie".to_owned(),
            })
        }
    }
    reg.register(Arc::new(Kaputt));
    let v = reg.read_all(&src, &TaskCx::default());
    assert_eq!(
        wert(&v, "model"),
        Some(&MetaValue::Text("Testkamera".to_owned()))
    );
}

#[test]
fn plugin_schluessel_mit_x() {
    let mut reg = MetadataRegistry::with_builtin();
    reg.register(Arc::new(Fremd(vec![
        (k("x.sterne"), MetaValue::Int(4)),
        (k("x.ort"), MetaValue::Text("Ulm".to_owned())),
        (k("x.ort"), MetaValue::Text("doppelt".to_owned())),
        (k("x.hoehe"), MetaValue::Real(512.5)),
        (k("x.zeit"), MetaValue::Time(7)),
    ])));
    let src = RawSource::from_bytes("a.jpg", exif_jpeg());
    let v = reg.read_all(&src, &TaskCx::default());
    assert_eq!(wert(&v, "x.sterne"), Some(&MetaValue::Int(4)));
    assert_eq!(wert(&v, "x.ort"), Some(&MetaValue::Text("Ulm".to_owned())));
    assert_eq!(v.iter().filter(|(key, _)| key.0 == "x.ort").count(), 1);
    assert_eq!(wert(&v, "x.hoehe"), Some(&MetaValue::Real(512.5)));
    assert_eq!(wert(&v, "x.zeit"), Some(&MetaValue::Time(7)));
    assert_eq!(wert(&v, "make"), Some(&MetaValue::Text("Lumen".to_owned())));
}

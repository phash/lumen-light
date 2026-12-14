use exif::{In, Reader, Tag, Value};
use lumen_export::{ExportMeta, SRGB_ICC, exif_bytes};

fn meta() -> ExportMeta {
    ExportMeta {
        make: "NIKON CORPORATION".into(),
        model: "NIKON Z 6_3".into(),
        lens: Some("NIKKOR Z 50mm f/1.8 S".into()),
        // 2026-05-01 12:34:56
        captured_at: Some(1_777_638_896),
        exposure_time: Some("1/250".into()),
        f_number: Some(2.8),
        iso: Some(6400),
        focal_len: Some(50.0),
    }
}

fn lesen(m: &ExportMeta) -> exif::Exif {
    Reader::new()
        .read_raw(exif_bytes(m, "Lumen 0.1.0"))
        .unwrap()
}

fn text(e: &exif::Exif, t: Tag) -> String {
    match &e.get_field(t, In::PRIMARY).unwrap().value {
        Value::Ascii(v) => String::from_utf8(v[0].clone()).unwrap(),
        v => panic!("kein Text: {v:?}"),
    }
}

fn rational(e: &exif::Exif, t: Tag) -> (u32, u32) {
    match &e.get_field(t, In::PRIMARY).unwrap().value {
        Value::Rational(v) => (v[0].num, v[0].denom),
        v => panic!("kein Rational: {v:?}"),
    }
}

#[test]
fn kamera_objektiv_roundtrip() {
    let e = lesen(&meta());
    assert_eq!(text(&e, Tag::Make), "NIKON CORPORATION");
    assert_eq!(text(&e, Tag::Model), "NIKON Z 6_3");
    assert_eq!(text(&e, Tag::LensModel), "NIKKOR Z 50mm f/1.8 S");
    assert_eq!(text(&e, Tag::DateTimeOriginal), "2026:05:01 12:34:56");
    assert_eq!(text(&e, Tag::Software), "Lumen 0.1.0");
    assert_eq!(rational(&e, Tag::ExposureTime), (1, 250));
    assert_eq!(rational(&e, Tag::FNumber), (28, 10));
    assert_eq!(rational(&e, Tag::FocalLength), (50, 1));
    let iso = e
        .get_field(Tag::PhotographicSensitivity, In::PRIMARY)
        .unwrap();
    assert_eq!(iso.value.get_uint(0), Some(6400));
    let o = e.get_field(Tag::Orientation, In::PRIMARY).unwrap();
    assert_eq!(o.value.get_uint(0), Some(1));
    let c = e.get_field(Tag::ColorSpace, In::PRIMARY).unwrap();
    assert_eq!(c.value.get_uint(0), Some(1));
}

#[test]
fn belichtungszeit_dezimal_und_ganz() {
    let mut m = meta();
    m.exposure_time = Some("2.5".into());
    let (n, d) = rational(&lesen(&m), Tag::ExposureTime);
    assert_eq!(u64::from(n) * 2, u64::from(d) * 5);
    m.exposure_time = Some("30".into());
    let (n, d) = rational(&lesen(&m), Tag::ExposureTime);
    assert_eq!(n / d, 30);
    assert_eq!(n % d, 0);
}

#[test]
fn fehlende_felder_fehlen() {
    let m = ExportMeta {
        make: "X".into(),
        model: "Y".into(),
        lens: None,
        captured_at: None,
        exposure_time: None,
        f_number: None,
        iso: None,
        focal_len: None,
    };
    let e = lesen(&m);
    for t in [
        Tag::LensModel,
        Tag::PhotographicSensitivity,
        Tag::DateTimeOriginal,
        Tag::ExposureTime,
        Tag::FNumber,
        Tag::FocalLength,
    ] {
        assert!(e.get_field(t, In::PRIMARY).is_none(), "{t} vorhanden");
    }
    assert_eq!(text(&e, Tag::Make), "X");
}

#[test]
fn nie_gps_oder_seriennummer() {
    let e = lesen(&meta());
    for f in e.fields() {
        assert_ne!(f.tag, Tag::GPSVersionID);
        assert_ne!(f.tag, Tag::BodySerialNumber);
        assert_ne!(f.tag, Tag::MakerNote);
        assert_ne!(f.tag, Tag::CameraOwnerName);
        assert_ne!(f.tag, Tag::LensSerialNumber);
    }
    let raw = exif_bytes(&meta(), "Lumen 0.1.0");
    assert_eq!(&raw[..4], b"II*\0");
}

#[test]
fn icc_ist_srgb() {
    assert_eq!(&SRGB_ICC[36..40], b"acsp");
    assert_eq!(&SRGB_ICC[16..20], b"RGB ");
    assert_eq!(&SRGB_ICC[20..24], b"XYZ ");
    assert!(SRGB_ICC.len() < 4096);
}

fn mit_zeit(t: i64) -> exif::Exif {
    let mut m = meta();
    m.captured_at = Some(t);
    lesen(&m)
}

#[test]
fn belichtung_exotisch_ohne_panik() {
    for s in [
        "",
        "garbage",
        "1/0",
        "-1",
        ".5",
        "1e-3",
        "4294.999999",
        "4294967.999",
        "99999999999",
    ] {
        let mut m = meta();
        m.exposure_time = Some(s.into());
        let _ = lesen(&m);
    }
    let mut m = meta();
    m.exposure_time = Some("1/8000".into());
    assert_eq!(rational(&lesen(&m), Tag::ExposureTime), (1, 8000));
    m.exposure_time = Some("0.3".into());
    assert_eq!(rational(&lesen(&m), Tag::ExposureTime), (3, 10));
}

#[test]
fn zeit_grenzen() {
    let e = mit_zeit(-86_400);
    assert_eq!(text(&e, Tag::DateTimeOriginal), "1969:12:31 00:00:00");
    let e = mit_zeit(951_782_400);
    assert_eq!(text(&e, Tag::DateTimeOriginal), "2000:02:29 00:00:00");
    for t in [i64::MAX, i64::MIN, 400_000_000_000_000] {
        assert!(
            mit_zeit(t)
                .get_field(Tag::DateTimeOriginal, In::PRIMARY)
                .is_none()
        );
    }
}

#[test]
fn blende_brennweite_hundertstel() {
    let mut m = meta();
    m.f_number = Some(1.85);
    m.focal_len = Some(24.5);
    let e = lesen(&m);
    assert_eq!(rational(&e, Tag::FNumber), (185, 100));
    assert_eq!(rational(&e, Tag::FocalLength), (245, 10));
}

#[test]
fn icc_groesse_stimmt() {
    let n = u32::from_be_bytes(SRGB_ICC[0..4].try_into().unwrap());
    assert_eq!(n as usize, SRGB_ICC.len());
}

/// EB-5: leere Make/Model fehlen in IFD0.
#[test]
fn leere_kamera_fehlt() {
    let m = ExportMeta {
        make: String::new(),
        model: String::new(),
        ..meta()
    };
    let e = lesen(&m);
    assert!(e.get_field(Tag::Make, In::PRIMARY).is_none());
    assert!(e.get_field(Tag::Model, In::PRIMARY).is_none());
    assert_eq!(text(&e, Tag::Software), "Lumen 0.1.0");
}

/// EB-6: ISO ueber 65 535 als ISOSpeed (LONG) mit SensitivityType 3.
#[test]
fn iso_ueber_short() {
    let m = ExportMeta {
        iso: Some(102_400),
        ..meta()
    };
    let e = lesen(&m);
    let iso = e.get_field(Tag::ISOSpeed, In::PRIMARY).expect("ISOSpeed");
    assert_eq!(iso.value.get_uint(0), Some(102_400));
    let st = e.get_field(Tag::SensitivityType, In::PRIMARY).unwrap();
    assert_eq!(st.value.get_uint(0), Some(3));
    let ps = e
        .get_field(Tag::PhotographicSensitivity, In::PRIMARY)
        .unwrap();
    assert_eq!(ps.value.get_uint(0), Some(65_535));
    // Bis 65 535 keine Zusatzfelder.
    let e = lesen(&meta());
    assert!(e.get_field(Tag::ISOSpeed, In::PRIMARY).is_none());
}

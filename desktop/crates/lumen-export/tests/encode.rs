use std::borrow::Cow;
use std::io::Cursor;

use image::ImageDecoder;
use image::codecs::jpeg::JpegDecoder;
use image::codecs::png::PngDecoder;
use lumen_export::{ExportMeta, Format, SRGB_ICC, Size, encode, resize_to};
use lumen_raw::Rgb16Image;

fn meta() -> ExportMeta {
    ExportMeta {
        make: "NIKON CORPORATION".into(),
        model: "NIKON Z 6_3".into(),
        lens: Some("NIKKOR Z 50mm f/1.8 S".into()),
        captured_at: Some(1_777_638_896),
        exposure_time: Some("1/250".into()),
        f_number: Some(2.8),
        iso: Some(6400),
        focal_len: Some(50.0),
    }
}

fn flach(w: u32, h: u32, v: u16) -> Rgb16Image {
    Rgb16Image {
        width: w,
        height: h,
        data: vec![v; (w * h * 3) as usize],
    }
}

/// Deterministisches Rauschen (xorshift).
fn rauschen(w: u32, h: u32) -> Rgb16Image {
    let mut s = 0x2545_F491_4F6C_DD1Du64;
    let data = (0..w * h * 3)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 24) as u16
        })
        .collect();
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

#[test]
fn nie_hochskalieren() {
    let img = flach(1000, 600, 1234);
    let r = resize_to(&img, Size::LongEdge(2048));
    assert!(matches!(r, Cow::Borrowed(_)));
    assert_eq!((r.width, r.height), (1000, 600));
    let r = resize_to(&img, Size::Original);
    assert!(matches!(r, Cow::Borrowed(_)));
}

#[test]
fn lange_kante_exakt() {
    let src = flach(6048, 4032, 40000);
    let r = resize_to(&src, Size::LongEdge(2048));
    assert_eq!((r.width, r.height), (2048, 1365));
    assert_eq!(r.data.len(), 2048 * 1365 * 3);
    let src = flach(4032, 6048, 40000);
    let r = resize_to(&src, Size::LongEdge(2048));
    assert_eq!((r.width, r.height), (1365, 2048));
    // Flaeche bleibt flach (Lanczos darf Konstante nicht veraendern).
    assert!(r.data.iter().all(|&v| v == 40000));
}

#[test]
fn lange_kante_knapp_unter_doppelt_nur_lanczos() {
    let src = flach(3000, 2000, 5000);
    let r = resize_to(&src, Size::LongEdge(2048));
    assert_eq!((r.width, r.height), (2048, 1365));
}

#[test]
fn jpeg_dekodierbar_mit_icc_und_exif() {
    let img = rauschen(64, 48);
    let bytes = encode(&img, Format::Jpeg { quality: 90 }, Some(&meta())).unwrap();
    let mut d = JpegDecoder::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(d.dimensions(), (64, 48));
    assert_eq!(d.icc_profile().unwrap().unwrap(), SRGB_ICC);
    let exif = d.exif_metadata().unwrap().unwrap();
    let e = exif::Reader::new().read_raw(exif).unwrap();
    let make = e.get_field(exif::Tag::Make, exif::In::PRIMARY).unwrap();
    assert!(
        make.display_value()
            .to_string()
            .contains("NIKON CORPORATION")
    );
    let sw = e.get_field(exif::Tag::Software, exif::In::PRIMARY).unwrap();
    assert!(sw.display_value().to_string().contains("Lumen "));
}

#[test]
fn jpeg_qualitaet_wirkt() {
    let img = rauschen(128, 128);
    let lo = encode(&img, Format::Jpeg { quality: 50 }, None).unwrap();
    let hi = encode(&img, Format::Jpeg { quality: 92 }, None).unwrap();
    assert!(lo.len() < hi.len(), "{} !< {}", lo.len(), hi.len());
}

#[test]
fn jpeg_acht_bit_rundung() {
    // 65535 -> 255, 0 -> 0, 32896 (=128*257) -> 128.
    let img = Rgb16Image {
        width: 8,
        height: 8,
        data: vec![65535; 8 * 8 * 3],
    };
    let bytes = encode(&img, Format::Png, None).unwrap();
    let d = image::load_from_memory(&bytes).unwrap().to_rgb8();
    assert!(d.pixels().all(|p| p.0 == [255, 255, 255]));
    let img = flach(8, 8, 32896);
    let d = image::load_from_memory(&encode(&img, Format::Png, None).unwrap())
        .unwrap()
        .to_rgb8();
    assert!(d.pixels().all(|p| p.0 == [128, 128, 128]));
}

#[test]
fn png_hat_iccp_und_exif() {
    let img = rauschen(32, 32);
    let bytes = encode(&img, Format::Png, Some(&meta())).unwrap();
    let mut d = PngDecoder::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(d.icc_profile().unwrap().unwrap(), SRGB_ICC);
    let exif = d.exif_metadata().unwrap().unwrap();
    let e = exif::Reader::new().read_raw(exif).unwrap();
    assert!(e.get_field(exif::Tag::Make, exif::In::PRIMARY).is_some());
}

fn rampe() -> Rgb16Image {
    let w = 1024u32;
    let h = 64u32;
    let mut data = Vec::new();
    for _ in 0..h {
        for x in 0..w {
            let v = (u64::from(x) * 65535 / u64::from(w - 1)) as u16;
            data.extend_from_slice(&[v, v, v]);
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

#[test]
fn tiff16_echte_16_bit() {
    let bytes = encode(&rampe(), Format::Tiff { deflate: true }, Some(&meta())).unwrap();
    let mut dec = tiff::decoder::Decoder::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(dec.dimensions().unwrap(), (1024, 64));
    assert_eq!(
        dec.get_tag_u32_vec(tiff::tags::Tag::BitsPerSample).unwrap(),
        vec![16, 16, 16]
    );
    let icc = dec.get_tag_u8_vec(tiff::tags::Tag::IccProfile).unwrap();
    assert_eq!(icc, SRGB_ICC);
    assert_eq!(
        dec.get_tag_ascii_string(tiff::tags::Tag::Make).unwrap(),
        "NIKON CORPORATION"
    );
    assert_eq!(
        dec.get_tag_ascii_string(tiff::tags::Tag::Model).unwrap(),
        "NIKON Z 6_3"
    );
    assert!(
        dec.get_tag_ascii_string(tiff::tags::Tag::Software)
            .unwrap()
            .starts_with("Lumen ")
    );
    assert_eq!(
        dec.get_tag_ascii_string(tiff::tags::Tag::DateTime).unwrap(),
        "2026:05:01 12:34:56"
    );
    let tiff::decoder::DecodingResult::U16(px) = dec.read_image().unwrap() else {
        panic!("kein u16");
    };
    let mut distinct: Vec<u16> = px.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert!(distinct.len() > 256, "{}", distinct.len());
    let (mn, mx) = (distinct[0], *distinct.last().unwrap());
    assert!(mx - mn > 60000);
    assert_eq!(px, rampe().data);
}

#[test]
fn tiff_deflate_kleiner() {
    let img = rampe();
    let d = encode(&img, Format::Tiff { deflate: true }, None).unwrap();
    let u = encode(&img, Format::Tiff { deflate: false }, None).unwrap();
    assert!(d.len() < u.len());
}

#[test]
fn ohne_meta_kein_exif() {
    let img = rauschen(32, 32);
    let bytes = encode(&img, Format::Jpeg { quality: 85 }, None).unwrap();
    let mut d = JpegDecoder::new(Cursor::new(&bytes)).unwrap();
    assert!(d.exif_metadata().unwrap().is_none());
    assert_eq!(d.icc_profile().unwrap().unwrap(), SRGB_ICC);
    let bytes = encode(&img, Format::Png, None).unwrap();
    let mut d = PngDecoder::new(Cursor::new(&bytes)).unwrap();
    assert!(d.exif_metadata().unwrap().is_none());
    assert_eq!(d.icc_profile().unwrap().unwrap(), SRGB_ICC);
    // TIFF: ICC da, keine Make/Model.
    let bytes = encode(&img, Format::Tiff { deflate: true }, None).unwrap();
    let mut dec = tiff::decoder::Decoder::new(Cursor::new(&bytes)).unwrap();
    assert!(dec.get_tag_u8_vec(tiff::tags::Tag::IccProfile).is_ok());
    assert!(dec.get_tag_ascii_string(tiff::tags::Tag::Make).is_err());
}

#[test]
#[ignore = "Messung, nur release auf testbox"]
fn messung_encode_24mp() {
    use std::time::Instant;
    let (w, h) = (6048u32, 4032u32);
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            for c in 0..3u32 {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                let g = (u64::from(x + y + c * 100) * 65535 / u64::from(w + h)) as i64;
                let n = ((s >> 40) & 0x7FF) as i64 - 1024;
                data.push((g + n).clamp(0, 65535) as u16);
            }
        }
    }
    let img = Rgb16Image {
        width: w,
        height: h,
        data,
    };
    let t = Instant::now();
    let small = resize_to(&img, Size::LongEdge(2048));
    println!(
        "MESSUNG resize 6048x4032 -> 2048: {} ms",
        t.elapsed().as_millis()
    );
    assert_eq!(small.width, 2048);
    let t = Instant::now();
    let j = encode(&img, Format::Jpeg { quality: 92 }, Some(&meta())).unwrap();
    println!(
        "MESSUNG jpeg92 24MP: {} ms, {} KiB",
        t.elapsed().as_millis(),
        j.len() / 1024
    );
    let t = Instant::now();
    let j = encode(&small, Format::Jpeg { quality: 85 }, Some(&meta())).unwrap();
    println!(
        "MESSUNG jpeg85 2048: {} ms, {} KiB",
        t.elapsed().as_millis(),
        j.len() / 1024
    );
    let t = Instant::now();
    let b = encode(&img, Format::Tiff { deflate: true }, Some(&meta())).unwrap();
    println!(
        "MESSUNG tiff16 deflate 24MP: {} ms, {} MiB",
        t.elapsed().as_millis(),
        b.len() / 1024 / 1024
    );
}

/// EB-1: ueberlange EXIF-Texte (TIFF-Quelle ohne Laengengrenze) sprengen das
/// APP1-Segment nicht: der Export gelingt, das JPEG dekodiert, das EXIF
/// parst, die ueberlangen Texte fehlen.
#[test]
fn exif_ueberlange_texte_bleiben_im_segment() {
    let img = rauschen(32, 24);
    let m = ExportMeta {
        make: "A".repeat(70_000),
        model: "B".repeat(70_000),
        lens: Some("C".repeat(70_000)),
        ..meta()
    };
    let bytes = encode(&img, Format::Jpeg { quality: 85 }, Some(&m)).unwrap();
    let mut d = JpegDecoder::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(d.dimensions(), (32, 24));
    let roh = d.exif_metadata().unwrap().expect("EXIF da");
    assert!(roh.len() <= lumen_export::exif::MAX_APP1_EXIF + 6);
    let e = exif::Reader::new().read_raw(roh).unwrap();
    for t in [exif::Tag::Make, exif::Tag::Model, exif::Tag::LensModel] {
        if let Some(f) = e.get_field(t, exif::In::PRIMARY) {
            assert!(f.value.display_as(t).to_string().len() <= 255, "{t}");
        }
    }
    let mut pixel = vec![0u8; d.total_bytes() as usize];
    d.read_image(&mut pixel).unwrap();
    // Kurze Texte bleiben, nur der zu lange faellt weg.
    let m2 = ExportMeta {
        lens: Some("C".repeat(70_000)),
        ..meta()
    };
    let roh = lumen_export::exif_bytes(&m2, "Lumen 0.1.0");
    assert!(roh.len() <= lumen_export::exif::MAX_APP1_EXIF);
    let e = exif::Reader::new().read_raw(roh).unwrap();
    assert!(
        e.get_field(exif::Tag::LensModel, exif::In::PRIMARY)
            .is_none()
    );
    assert!(e.get_field(exif::Tag::Make, exif::In::PRIMARY).is_some());
}

/// EB-5 (TIFF): leere Make/Model fehlen.
#[test]
fn tiff_leere_kamera_fehlt() {
    let img = rauschen(16, 16);
    let m = ExportMeta {
        make: String::new(),
        model: String::new(),
        ..meta()
    };
    let bytes = encode(&img, Format::Tiff { deflate: true }, Some(&m)).unwrap();
    let mut dec = tiff::decoder::Decoder::new(Cursor::new(&bytes)).unwrap();
    assert!(dec.get_tag_ascii_string(tiff::tags::Tag::Make).is_err());
    assert!(dec.get_tag_ascii_string(tiff::tags::Tag::Model).is_err());
    assert!(dec.get_tag_ascii_string(tiff::tags::Tag::Software).is_ok());
}

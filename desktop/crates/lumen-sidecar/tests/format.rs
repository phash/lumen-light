//! Begleitdatei-Format v1: Bytes, Schluesselreihenfolge, Fingerabdruck,
//! Zeitstempel.

mod common;

use std::time::{Duration, UNIX_EPOCH};

use lumen_sidecar::{
    Fingerprint, Parsed, SIDECAR_VERSION, parse, parse_rfc3339_millis, rfc3339_utc_millis, to_bytes,
};

#[test]
fn beispieldatei() {
    let bytes = to_bytes(&common::beispiel());
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.ends_with("}\n"), "abschliessender Zeilenumbruch");
    assert!(!text.contains('\r'), "nur LF");
    assert!(text.starts_with("{\n  \"lumenSidecar\": 1,\n"), "{text}");
    insta::assert_snapshot!(text);
}

#[test]
fn version_ist_eins() {
    assert_eq!(SIDECAR_VERSION, 1);
}

#[test]
fn schluessel_reihenfolge() {
    let text = String::from_utf8(to_bytes(&common::beispiel())).unwrap();
    let pos = |k: &str| {
        text.find(&format!("\"{k}\""))
            .unwrap_or_else(|| panic!("{k} fehlt"))
    };
    let order = [
        "lumenSidecar",
        "writer",
        "savedAt",
        "image",
        "fileName",
        "size",
        "fingerprint",
        "editState",
    ];
    for w in order.windows(2) {
        assert!(pos(w[0]) < pos(w[1]), "{} vor {}", w[0], w[1]);
    }
}

#[test]
fn rundreise_bytes_stabil() {
    let f = common::beispiel();
    let bytes = to_bytes(&f);
    let Parsed::Ok(f2) = parse(&bytes) else {
        panic!("Beispiel nicht lesbar: {:?}", parse(&bytes));
    };
    assert_eq!(f2, f);
    assert_eq!(to_bytes(&f2), bytes);

    let mut mit_pfad = f.clone();
    mit_pfad.image.path = Some("/media/karte/DCIM/DSC_0001.NEF".to_owned());
    let bytes = to_bytes(&mit_pfad);
    assert_eq!(parse(&bytes), Parsed::Ok(mit_pfad.clone()));
    assert_eq!(to_bytes(&mit_pfad), bytes);
}

#[test]
fn pfad_nur_im_ausweichfall() {
    let f = common::beispiel();
    let text = String::from_utf8(to_bytes(&f)).unwrap();
    assert!(!text.contains("\"path\""), "{text}");

    let mut g = f;
    g.image.path = Some("/media/karte/DSC_0001.NEF".to_owned());
    let text = String::from_utf8(to_bytes(&g)).unwrap();
    let v: serde_json::Value = serde_json::from_slice(text.as_bytes()).unwrap();
    assert_eq!(v["image"]["path"], "/media/karte/DSC_0001.NEF");
    // Reihenfolge im Text (`Value` sortiert Schluessel).
    let pos = |k: &str| text.find(&format!("\"{k}\"")).unwrap();
    assert!(pos("fileName") < pos("path"));
    assert!(pos("path") < pos("size"));
    assert!(pos("size") < pos("fingerprint"));
}

#[test]
fn fingerabdruck_format() {
    let fp = common::beispiel_fingerabdruck();
    let wire = fp.to_string();
    assert_eq!(wire.len(), 7 + 64);
    assert!(wire.starts_with("sha256:9f2c"));
    assert_eq!(wire.parse::<Fingerprint>().unwrap(), fp);

    let mit = |s: &str| {
        let mut v = common::beispiel_json();
        v["image"]["fingerprint"] = serde_json::Value::String(s.to_owned());
        parse(&common::bytes(&v))
    };
    assert!(matches!(mit(&wire), Parsed::Ok(_)));
    let hex = &wire[7..];
    for falsch in [
        format!("sha256:{}", hex.to_uppercase()),
        format!("sha256:{}", &hex[..63]),
        format!("sha256:{hex}0"),
        hex.to_owned(),
        format!("SHA256:{hex}"),
        format!("sha1:{hex}"),
        format!("sha256:{}g", &hex[..63]),
    ] {
        assert!(falsch.parse::<Fingerprint>().is_err(), "{falsch}");
        assert!(matches!(mit(&falsch), Parsed::Corrupt(_)), "{falsch}");
    }
}

fn ms(n: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_millis(n)
}

#[test]
fn zeitstempel_rfc3339() {
    let t = ms(1_764_511_392_345);
    assert_eq!(rfc3339_utc_millis(t), "2025-11-30T14:03:12.345Z");
    assert_eq!(parse_rfc3339_millis("2025-11-30T14:03:12.345Z"), Some(t));

    assert_eq!(rfc3339_utc_millis(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    // Schalttag 2000 (durch 400 teilbar) und 2100 (kein Schaltjahr).
    let schalttag = ms(951_782_400_000);
    assert_eq!(rfc3339_utc_millis(schalttag), "2000-02-29T00:00:00.000Z");
    let maerz_2100 = ms(4_107_542_400_000);
    assert_eq!(rfc3339_utc_millis(maerz_2100), "2100-03-01T00:00:00.000Z");
    assert_eq!(
        rfc3339_utc_millis(ms(4_107_542_400_000 - 1)),
        "2100-02-28T23:59:59.999Z"
    );
    for t in [schalttag, maerz_2100, ms(1), ms(4_107_542_399_999)] {
        assert_eq!(parse_rfc3339_millis(&rfc3339_utc_millis(t)), Some(t));
    }
    // Nur Millisekunden: Nanos werden abgeschnitten, nicht gerundet.
    assert_eq!(
        rfc3339_utc_millis(UNIX_EPOCH + Duration::from_nanos(1_999_999)),
        "1970-01-01T00:00:00.001Z"
    );
    for falsch in [
        "",
        "2025-11-30",
        "2025-11-30T14:03:12.345",
        "2025-11-30 14:03:12.345Z",
        "2025-02-29T00:00:00.000Z",
        "2100-02-29T00:00:00.000Z",
        "2025-13-01T00:00:00.000Z",
        "2025-11-30T24:00:00.000Z",
        "2025-11-30T14:60:00.000Z",
        "2025-11-30T14:03:12.Z",
        "2025-11-30T14:03:12.345+01:00",
    ] {
        assert_eq!(parse_rfc3339_millis(falsch), None, "{falsch}");
    }
}

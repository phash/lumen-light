//! XMP lesen/schreiben (Plan N6 Task 19, Spec „XMP (Bewertung und Label)“,
//! A17, A20, A45, A62). Fixtures im Stil von Lightroom (Attributform),
//! Bridge (Elementform), darktable (`.NEF.xmp`), Capture One (`xap:`);
//! echte Dateien liefert Manuel bei der Abnahme (Builder-Ruling 6).

use lumen_catalog::xmp::{
    LabelLang, XmpError, XmpLabel, read_xmp, write_xmp, xmp_newer, xmp_owner,
};
use lumen_core::library::meta::{ColorLabel, ImageFlag};

const LIGHTROOM: &[u8] = include_bytes!("fixtures/xmp/lightroom_attr.xmp");
const BRIDGE: &[u8] = include_bytes!("fixtures/xmp/bridge_element.xmp");
const DARKTABLE: &[u8] = include_bytes!("fixtures/xmp/darktable.NEF.xmp");
const CAPTURE_ONE: &[u8] = include_bytes!("fixtures/xmp/captureone.xmp");
const MEHRERE: &[u8] = include_bytes!("fixtures/xmp/mehrere_xmpmeta.xmp");
const KEIN_XML: &[u8] = include_bytes!("fixtures/xmp/kein_xml.xmp");
const MINUS_EINS: &[u8] = include_bytes!("fixtures/xmp/minus_eins.xmp");
const DEUTSCH: &[u8] = include_bytes!("fixtures/xmp/deutsch.xmp");

fn mit_label(text: &str) -> Vec<u8> {
    format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
         xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description \
         rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
         xmp:Label=\"{text}\"/></rdf:RDF></x:xmpmeta>"
    )
    .into_bytes()
}

fn s(b: &[u8]) -> &str {
    std::str::from_utf8(b).unwrap()
}

/// Bereich der Eingabe zwischen erster und letzter Abweichung (Eingabe-
/// Koordinaten): davor Praefix, danach Suffix beider Dateien.
fn geaenderter_bereich<'a>(alt: &'a [u8], neu: &[u8]) -> &'a str {
    let vorne = alt.iter().zip(neu).take_while(|(a, b)| a == b).count();
    let hinten = alt
        .iter()
        .rev()
        .zip(neu.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(alt.len() - vorne)
        .min(neu.len() - vorne);
    assert_eq!(&alt[..vorne], &neu[..vorne]);
    assert_eq!(&alt[alt.len() - hinten..], &neu[neu.len() - hinten..]);
    s(&alt[vorne..alt.len() - hinten])
}

/// Teilbaum `<tag ...>...</tag>` der Eingabe kommt byte-gleich in `neu` vor.
fn teilbaum_gleich(alt: &[u8], neu: &[u8], tag: &str) {
    let a = s(alt);
    let start = a.find(&format!("<{tag}")).expect(tag);
    let ende_tag = format!("</{tag}>");
    let ende = a[start..].find(&ende_tag).expect(tag) + start + ende_tag.len();
    assert!(
        s(neu).contains(&a[start..ende]),
        "Teilbaum {tag} veraendert"
    );
}

#[test]
fn lesen_alle_labelschreibweisen() {
    let faelle: [(&str, Option<ColorLabel>, LabelLang); 15] = [
        ("Red", Some(ColorLabel::Red), LabelLang::En),
        ("rot", Some(ColorLabel::Red), LabelLang::De),
        (" YELLOW ", Some(ColorLabel::Yellow), LabelLang::En),
        ("Gelb", Some(ColorLabel::Yellow), LabelLang::De),
        ("Green", Some(ColorLabel::Green), LabelLang::En),
        ("Grün", Some(ColorLabel::Green), LabelLang::De),
        ("GRÜN", Some(ColorLabel::Green), LabelLang::De),
        ("Gruen", Some(ColorLabel::Green), LabelLang::De),
        ("blue", Some(ColorLabel::Blue), LabelLang::En),
        ("Blau", Some(ColorLabel::Blue), LabelLang::De),
        ("Purple", Some(ColorLabel::Purple), LabelLang::En),
        ("Lila", Some(ColorLabel::Purple), LabelLang::De),
        ("violett", Some(ColorLabel::Purple), LabelLang::De),
        ("Gr&#252;n", Some(ColorLabel::Green), LabelLang::De),
        ("", None, LabelLang::De),
    ];
    for (text, color, lang) in faelle {
        let m = read_xmp(&mit_label(text)).unwrap();
        assert_eq!(m.label, Some(XmpLabel { color, lang }), "{text:?}");
        assert_eq!(m.rating, None);
    }
    // Unbekannt → ignoriert.
    assert_eq!(read_xmp(&mit_label("Approved")).unwrap().label, None);
}

#[test]
fn lesen_minus_eins_reject() {
    let m = read_xmp(MINUS_EINS).unwrap();
    assert_eq!(m.rating, Some(-1));
    assert_eq!(m.label, None);
}

#[test]
fn lesen_attribut_und_element() {
    let lr = read_xmp(LIGHTROOM).unwrap();
    assert_eq!(lr.rating, Some(2));
    assert_eq!(
        lr.label,
        Some(XmpLabel {
            color: Some(ColorLabel::Red),
            lang: LabelLang::En
        })
    );
    let br = read_xmp(BRIDGE).unwrap();
    assert_eq!(br.rating, Some(4));
    assert_eq!(br.label.and_then(|l| l.color), Some(ColorLabel::Blue));
    let dt = read_xmp(DARKTABLE).unwrap();
    assert_eq!(dt.rating, Some(1));
    assert_eq!(dt.label, None);
    let c1 = read_xmp(CAPTURE_ONE).unwrap();
    assert_eq!(c1.rating, Some(5));
    assert_eq!(c1.label.and_then(|l| l.color), Some(ColorLabel::Purple));
    let de = read_xmp(DEUTSCH).unwrap();
    assert_eq!(de.rating, Some(3));
    assert_eq!(
        de.label,
        Some(XmpLabel {
            color: Some(ColorLabel::Green),
            lang: LabelLang::De
        })
    );
}

#[test]
fn schreiben_nur_rating_label_rest_bytegleich() {
    // Attributform (Lightroom): nur die beiden Werte aendern sich.
    let neu = write_xmp(
        Some(LIGHTROOM),
        4,
        ImageFlag::None,
        Some(ColorLabel::Yellow),
        LabelLang::De,
    )
    .unwrap();
    let bereich = geaenderter_bereich(LIGHTROOM, &neu);
    assert!(
        !bereich.contains("crs:") && !bereich.contains("dc:"),
        "{bereich}"
    );
    assert!(
        !bereich.contains("tiff:") && !bereich.contains("ModifyDate"),
        "{bereich}"
    );
    for t in ["crs:ToneCurvePV2012", "dc:subject"] {
        teilbaum_gleich(LIGHTROOM, &neu, t);
    }
    let m = read_xmp(&neu).unwrap();
    assert_eq!(m.rating, Some(4));
    assert_eq!(m.label.and_then(|l| l.color), Some(ColorLabel::Yellow));
    // Schreibweise der Datei (englisch) bleibt.
    assert!(s(&neu).contains("xmp:Label=\"Yellow\""));
    assert_eq!(neu.len(), LIGHTROOM.len() + "Yellow".len() - "Red".len());

    // Elementform (Bridge): nur die Elementinhalte.
    let neu = write_xmp(
        Some(BRIDGE),
        1,
        ImageFlag::Pick,
        Some(ColorLabel::Red),
        LabelLang::De,
    )
    .unwrap();
    let bereich = geaenderter_bereich(BRIDGE, &neu);
    assert!(
        !bereich.contains("CreatorTool") && !bereich.contains("dc:"),
        "{bereich}"
    );
    teilbaum_gleich(BRIDGE, &neu, "dc:title");
    assert!(s(&neu).contains("<xmp:Rating>1</xmp:Rating>"));
    assert!(s(&neu).contains("<xmp:Label>Red</xmp:Label>"));

    // Ohne XMP-Namensraum: Deklaration nur im Starttag des ersten
    // rdf:Description; der Rest (auch darktable:-Teilbaeume) bleibt.
    let ohne_ns = DARKTABLE_OHNE_XMP.as_bytes();
    let neu = write_xmp(
        Some(ohne_ns),
        3,
        ImageFlag::None,
        Some(ColorLabel::Blue),
        LabelLang::De,
    )
    .unwrap();
    let start_tag_ende = DARKTABLE_OHNE_XMP
        .find("darktable:history_end=\"2\">")
        .unwrap()
        + "darktable:history_end=\"2\"".len();
    let bereich = geaenderter_bereich(ohne_ns, &neu);
    assert!(bereich.is_empty(), "nur eingefuegt: {bereich:?}");
    let vorne = ohne_ns.iter().zip(&neu).take_while(|(a, b)| a == b).count();
    assert_eq!(vorne, start_tag_ende, "Einfuegung am Ende des Starttags");
    assert_eq!(s(&neu).matches("xmlns:xmp=").count(), 1);
    teilbaum_gleich(ohne_ns, &neu, "darktable:history");
    let m = read_xmp(&neu).unwrap();
    assert_eq!(m.rating, Some(3));
    assert_eq!(
        m.label,
        Some(XmpLabel {
            color: Some(ColorLabel::Blue),
            lang: LabelLang::De
        })
    );

    // Unveraenderte Werte: Datei byte-gleich.
    let gleich = write_xmp(
        Some(LIGHTROOM),
        2,
        ImageFlag::None,
        Some(ColorLabel::Red),
        LabelLang::De,
    )
    .unwrap();
    assert_eq!(gleich, LIGHTROOM);
}

/// darktable-artige Datei ohne `xmlns:xmp` (Rating/Label werden ergaenzt).
const DARKTABLE_OHNE_XMP: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:darktable="http://darktable.sf.net/"
   darktable:xmp_version="5"
   darktable:history_end="2">
   <darktable:history>
    <rdf:Seq>
     <rdf:li darktable:operation="exposure" darktable:params="00000000"/>
    </rdf:Seq>
   </darktable:history>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

#[test]
fn schreiben_minimal_wenn_fehlt() {
    let neu = write_xmp(
        None,
        3,
        ImageFlag::None,
        Some(ColorLabel::Red),
        LabelLang::De,
    )
    .unwrap();
    let t = s(&neu);
    assert!(t.starts_with("<?xpacket begin="), "{t}");
    assert!(t.contains("<x:xmpmeta") && t.contains("<rdf:RDF") && t.contains("xmlns:xmp="));
    assert_eq!(t.matches("<rdf:Description").count(), 1);
    let m = read_xmp(&neu).unwrap();
    assert_eq!(m.rating, Some(3));
    assert_eq!(
        m.label,
        Some(XmpLabel {
            color: Some(ColorLabel::Red),
            lang: LabelLang::De
        })
    );
    // Ohne Label kein Label-Attribut.
    let ohne = write_xmp(None, 0, ImageFlag::Reject, None, LabelLang::En).unwrap();
    assert!(!s(&ohne).contains("Label"));
    assert_eq!(read_xmp(&ohne).unwrap().rating, Some(0));
}

#[test]
fn minus_eins_bleibt_bei_reject_null_sterne() {
    let neu = write_xmp(Some(MINUS_EINS), 0, ImageFlag::Reject, None, LabelLang::De).unwrap();
    assert_eq!(neu, MINUS_EINS);
    // Label kommt dazu, das −1 bleibt.
    let neu = write_xmp(
        Some(MINUS_EINS),
        0,
        ImageFlag::Reject,
        Some(ColorLabel::Green),
        LabelLang::De,
    )
    .unwrap();
    let m = read_xmp(&neu).unwrap();
    assert_eq!(m.rating, Some(-1));
    assert_eq!(m.label.and_then(|l| l.color), Some(ColorLabel::Green));
    // Abgelehnt ohne vorhandenes −1: nie −1 schreiben.
    let neu = write_xmp(Some(LIGHTROOM), 0, ImageFlag::Reject, None, LabelLang::De).unwrap();
    assert_eq!(read_xmp(&neu).unwrap().rating, Some(0));
}

#[test]
fn sterne_ueberschreiben_minus_eins_wenn_nicht_mehr_reject() {
    let neu = write_xmp(Some(MINUS_EINS), 0, ImageFlag::None, None, LabelLang::De).unwrap();
    assert_eq!(read_xmp(&neu).unwrap().rating, Some(0));
    let neu = write_xmp(Some(MINUS_EINS), 2, ImageFlag::Reject, None, LabelLang::De).unwrap();
    assert_eq!(read_xmp(&neu).unwrap().rating, Some(2));
    let neu = write_xmp(Some(MINUS_EINS), 4, ImageFlag::Pick, None, LabelLang::De).unwrap();
    assert_eq!(read_xmp(&neu).unwrap().rating, Some(4));
}

#[test]
fn label_sprache_folgt_datei() {
    // Deutsche Datei bleibt deutsch, auch mit Einstellung „en“.
    let neu = write_xmp(
        Some(DEUTSCH),
        3,
        ImageFlag::None,
        Some(ColorLabel::Red),
        LabelLang::En,
    )
    .unwrap();
    assert!(s(&neu).contains("xmp:Label=\"Rot\""), "{}", s(&neu));
    let gruen = write_xmp(
        Some(DEUTSCH),
        3,
        ImageFlag::None,
        Some(ColorLabel::Green),
        LabelLang::En,
    )
    .unwrap();
    assert_eq!(gruen, DEUTSCH, "Grün bleibt Grün");
    // Englische Datei bleibt englisch, auch mit Einstellung „de“.
    let neu = write_xmp(
        Some(LIGHTROOM),
        2,
        ImageFlag::None,
        Some(ColorLabel::Green),
        LabelLang::De,
    )
    .unwrap();
    assert!(s(&neu).contains("xmp:Label=\"Green\""));
    // Ohne Label in der Datei: Einstellung.
    for (lang, text) in [(LabelLang::De, "Grün"), (LabelLang::En, "Green")] {
        let neu = write_xmp(
            Some(MINUS_EINS),
            1,
            ImageFlag::None,
            Some(ColorLabel::Green),
            lang,
        )
        .unwrap();
        assert!(
            s(&neu).contains(&format!("xmp:Label=\"{text}\"")),
            "{}",
            s(&neu)
        );
    }
}

#[test]
fn label_none_entfernt() {
    let neu = write_xmp(Some(LIGHTROOM), 2, ImageFlag::None, None, LabelLang::De).unwrap();
    assert!(!s(&neu).contains("xmp:Label"));
    assert_eq!(read_xmp(&neu).unwrap().label, None);
    assert_eq!(
        s(&neu),
        s(LIGHTROOM).replacen("\n   xmp:Label=\"Red\"", "", 1)
    );

    let neu = write_xmp(Some(BRIDGE), 4, ImageFlag::None, None, LabelLang::De).unwrap();
    assert!(!s(&neu).contains("xmp:Label"));
    assert_eq!(read_xmp(&neu).unwrap().rating, Some(4));
    teilbaum_gleich(BRIDGE, &neu, "dc:title");

    // Unbekannter Labeltext (nie gelesen) bleibt stehen.
    let fremd = mit_label("Approved");
    let neu = write_xmp(Some(&fremd), 2, ImageFlag::None, None, LabelLang::De).unwrap();
    assert!(s(&neu).contains("xmp:Label=\"Approved\""));
}

/// Eigenschaft ohne einfachen Textwert: `xmp:Rating` als CDATA.
const RATING_CDATA: &[u8] = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/">
  <xmp:Rating><![CDATA[3]]></xmp:Rating>
 </rdf:Description>
</rdf:RDF></x:xmpmeta>"#;

/// `xmp:Label` als `rdf:Alt` (Sprachalternativen).
const LABEL_ALT: &[u8] = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/">
  <xmp:Label><rdf:Alt><rdf:li xml:lang="x-default">Red</rdf:li></rdf:Alt></xmp:Label>
 </rdf:Description>
</rdf:RDF></x:xmpmeta>"#;

/// `xmp:Label` mit `rdf:parseType`.
const LABEL_PARSETYPE: &[u8] = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/">
  <xmp:Label rdf:parseType="Literal">Red</xmp:Label>
 </rdf:Description>
</rdf:RDF></x:xmpmeta>"#;

/// Leeres `xmp:Rating` mit `rdf:parseType="Resource"`.
const RATING_PARSETYPE_LEER: &[u8] = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/">
  <xmp:Rating rdf:parseType="Resource"/>
 </rdf:Description>
</rdf:RDF></x:xmpmeta>"#;

/// `xmp:Rating` doppelt am selben Description (Attribut und Element).
const DOPPELT: &[u8] = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="2">
  <xmp:Rating>4</xmp:Rating>
 </rdf:Description>
</rdf:RDF></x:xmpmeta>"#;

/// Aeltere Adobe-/exiftool-Form: ein `rdf:Description` je Namensraum,
/// `xmp:Rating` erst am zweiten (Attributform).
const ZWEITE_DESC_ATTR: &[u8] = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:format>image/x-nikon-nef</dc:format>
 </rdf:Description>
 <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="4"/>
</rdf:RDF></x:xmpmeta>"#;

/// Wie oben, `xmp:Label` am zweiten Description als Element.
const ZWEITE_DESC_ELEM: &[u8] = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="1"/>
 <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/">
  <xmp:Label>Blue</xmp:Label>
 </rdf:Description>
</rdf:RDF></x:xmpmeta>"#;

#[test]
fn unerwartet_nie_schreiben() {
    let ohne_desc = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"></rdf:RDF></x:xmpmeta>"#;
    let kaputt = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF><rdf:Description></rdf:RDF>"#;
    for (name, b) in [
        ("kein_xml", KEIN_XML),
        ("mehrere_xmpmeta", MEHRERE),
        ("ohne_description", &ohne_desc[..]),
        ("kaputt", &kaputt[..]),
        ("leer", &b""[..]),
        ("rating_cdata", RATING_CDATA),
        ("label_alt", LABEL_ALT),
        ("label_parsetype", LABEL_PARSETYPE),
        ("rating_parsetype_leer", RATING_PARSETYPE_LEER),
        ("doppelt_attr_element", DOPPELT),
        ("zweite_description_attr", ZWEITE_DESC_ATTR),
        ("zweite_description_element", ZWEITE_DESC_ELEM),
    ] {
        let w = write_xmp(
            Some(b),
            3,
            ImageFlag::None,
            Some(ColorLabel::Red),
            LabelLang::De,
        );
        assert!(matches!(w, Err(XmpError::Unexpected(_))), "{name}: {w:?}");
        assert!(read_xmp(b).is_err(), "{name}");
    }
}

#[test]
fn eigentuemer_raw_jpeg() {
    let n = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    // RAW + JPEG: die <base>.xmp gehoert dem RAW.
    let dir = n(&[
        "DSC_0001.NEF",
        "DSC_0001.JPG",
        "DSC_0001.xmp",
        "DSC_0002.NEF",
    ]);
    assert_eq!(xmp_owner(&dir, "DSC_0001").as_deref(), Some("DSC_0001.NEF"));
    // Ohne RAW: dem einzigen anderen Bild.
    let dir = n(&["DSC_0001.JPG", "DSC_0001.xmp", "DSC_0001.JPG.xmp"]);
    assert_eq!(xmp_owner(&dir, "DSC_0001").as_deref(), Some("DSC_0001.JPG"));
    // Mehrere Nicht-RAWs: niemandem.
    let dir = n(&["DSC_0001.JPG", "DSC_0001.tif", "DSC_0001.xmp"]);
    assert_eq!(xmp_owner(&dir, "DSC_0001"), None);
    // Gar kein Bild dieses Basisnamens.
    assert_eq!(xmp_owner(&n(&["DSC_0002.NEF"]), "DSC_0001"), None);
    // Zeitvergleich (A62): 2 s Toleranz.
    assert!(!xmp_newer(10_000, Some(8_000)));
    assert!(xmp_newer(10_001, Some(8_000)));
    assert!(xmp_newer(0, None));
}

/// CATB-11: eine DTD mit eigenen Entities wird nie ausgewertet (kein
/// Billion-Laughs); Schreiben laesst den DOCTYPE bytegleich stehen.
#[test]
fn doctype_entities_nicht_expandiert() {
    let doctype = "<!DOCTYPE x [<!ENTITY a \"Rot\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;\">]>";
    let xml = format!(
        "{doctype}<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
         xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description \
         rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
         xmp:Label=\"&b;\"/></rdf:RDF></x:xmpmeta>"
    );
    let m = read_xmp(xml.as_bytes()).unwrap();
    assert_eq!(m.label, None);
    let out = write_xmp(
        Some(xml.as_bytes()),
        0,
        ImageFlag::None,
        Some(ColorLabel::Red),
        LabelLang::De,
    )
    .unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.starts_with(doctype), "{out}");
    assert!(out.contains("xmp:Label=\"Rot\""), "{out}");
    assert!(!out.contains("RotRot"), "{out}");
}

/// CATB-11: Elementform mit dem XMP-Namensraum als Standard-Namensraum
/// (`<Rating>` ohne Praefix) wird gelesen und beim Schreiben ersetzt, nicht
/// doppelt angelegt.
#[test]
fn standard_namensraum_elementform() {
    let xml = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
               xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description \
               rdf:about=\"\"><Rating xmlns=\"http://ns.adobe.com/xap/1.0/\">2</Rating>\
               </rdf:Description></rdf:RDF></x:xmpmeta>";
    let m = read_xmp(xml.as_bytes()).unwrap();
    assert_eq!(m.rating, Some(2));
    let out = write_xmp(
        Some(xml.as_bytes()),
        4,
        ImageFlag::None,
        None,
        LabelLang::De,
    )
    .unwrap();
    let neu = read_xmp(&out).unwrap();
    assert_eq!(neu.rating, Some(4));
    let out = String::from_utf8(out).unwrap();
    assert_eq!(out.matches("Rating").count(), 2, "{out}");
    assert!(!out.contains("xmp:Rating"), "{out}");
}

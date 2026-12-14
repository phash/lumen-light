//! XMP fuer Bewertung und Label (Spec N6 „XMP (Bewertung und Label)“, O1 = b,
//! A17, A20, A45, A62).
//!
//! - `read_xmp`: `xmp:Rating` und `xmp:Label` am ersten `rdf:Description`
//!   (Attribut- oder Elementform).
//! - `write_xmp`: fehlt die Datei, ein minimales Paket; sonst bleiben alle
//!   Bytes ausserhalb der geaenderten Attribut-/Elementbereiche unveraendert
//!   (die Struktur kommt aus dem `quick-xml`-Ereignisstrom, ersetzt wird
//!   direkt in den Originalbytes). Nur `xmp:Rating`/`xmp:Label`, nur am ersten
//!   `rdf:Description`, eine fehlende Namensraum-Deklaration nur in dessen
//!   Starttag. Kein XML, kein `rdf:Description`, mehrere `x:xmpmeta` →
//!   `XmpError::Unexpected` (nie schreiben, A20).
//! - `xmp_owner`: welches Bild `<base>.xmp` gehoert (A45).
//! - `xmp_newer`: „letzte Aenderung gewinnt“ mit 2 s Toleranz (A62).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lumen_core::formats::{RAW_EXT_COUNT, SUPPORTED_EXT};
use lumen_core::library::meta::{ColorLabel, ImageFlag};
use quick_xml::Reader;
use quick_xml::events::Event;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::ids::ImageId;
use crate::own_writes::OwnWrites;

/// Namensraum XMP Basic (`xmp:`, aeltere Dateien `xap:`).
pub const NS_XMP: &str = "http://ns.adobe.com/xap/1.0/";
/// Namensraum RDF.
pub const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
/// Namensraum `x:xmpmeta`.
pub const NS_META: &str = "adobe:ns:meta/";
/// Toleranz des Zeitvergleichs (2-s-Aufloesung und Ortszeit von FAT/exFAT).
pub const XMP_TOLERANCE_MS: i64 = 2_000;

/// Sprache, in der neue `xmp:Label`-Werte geschrieben werden (A62,
/// Standard Deutsch wie Lightroom/Bridge in deutscher Oberflaeche).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LabelLang {
    #[default]
    De,
    En,
}

impl LabelLang {
    /// Wert in `settings.toml`.
    pub fn wire_name(self) -> &'static str {
        match self {
            LabelLang::De => "de",
            LabelLang::En => "en",
        }
    }

    /// Gegenrichtung; unbekannt → `None`.
    pub fn from_wire(s: &str) -> Option<LabelLang> {
        match s {
            "de" => Some(LabelLang::De),
            "en" => Some(LabelLang::En),
            _ => None,
        }
    }

    /// Labeltext in dieser Sprache (deutsch wie das deutsche
    /// Lightroom-Standardset).
    pub fn label_text(self, c: ColorLabel) -> &'static str {
        match (self, c) {
            (LabelLang::De, ColorLabel::Red) => "Rot",
            (LabelLang::De, ColorLabel::Yellow) => "Gelb",
            (LabelLang::De, ColorLabel::Green) => "Grün",
            (LabelLang::De, ColorLabel::Blue) => "Blau",
            (LabelLang::De, ColorLabel::Purple) => "Lila",
            (LabelLang::En, ColorLabel::Red) => "Red",
            (LabelLang::En, ColorLabel::Yellow) => "Yellow",
            (LabelLang::En, ColorLabel::Green) => "Green",
            (LabelLang::En, ColorLabel::Blue) => "Blue",
            (LabelLang::En, ColorLabel::Purple) => "Purple",
        }
    }
}

/// Ein gelesenes `xmp:Label`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XmpLabel {
    /// `None` = leeres Label (kein Farblabel).
    pub color: Option<ColorLabel>,
    /// Schreibweise der Datei; beim leeren Label ohne Bedeutung (`De`).
    pub lang: LabelLang,
}

/// Bewertung und Label einer XMP-Datei.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XmpMeta {
    /// −1..5 (−1 = abgelehnt); andere Werte fehlen.
    pub rating: Option<i8>,
    /// Erkanntes oder leeres Label; unbekannter Text fehlt.
    pub label: Option<XmpLabel>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum XmpError {
    /// Kein XML, kein `rdf:Description`, mehrere `x:xmpmeta`: nie schreiben.
    #[error("unerwartete XMP-Struktur: {0}")]
    Unexpected(String),
}

fn unexpected(s: impl Into<String>) -> XmpError {
    XmpError::Unexpected(s.into())
}

/// Labeltext → Farbe und Schreibweise (ohne Gross/Klein, getrimmt).
/// Leer → `Some((None, De))`, unbekannt → `None`.
fn parse_label(text: &str) -> Option<(Option<ColorLabel>, LabelLang)> {
    let t = text.trim().to_lowercase();
    let r = match t.as_str() {
        "" => (None, LabelLang::De),
        "red" => (Some(ColorLabel::Red), LabelLang::En),
        "rot" => (Some(ColorLabel::Red), LabelLang::De),
        "yellow" => (Some(ColorLabel::Yellow), LabelLang::En),
        "gelb" => (Some(ColorLabel::Yellow), LabelLang::De),
        "green" => (Some(ColorLabel::Green), LabelLang::En),
        "grün" | "gruen" => (Some(ColorLabel::Green), LabelLang::De),
        "blue" => (Some(ColorLabel::Blue), LabelLang::En),
        "blau" => (Some(ColorLabel::Blue), LabelLang::De),
        "purple" => (Some(ColorLabel::Purple), LabelLang::En),
        "lila" | "violett" => (Some(ColorLabel::Purple), LabelLang::De),
        _ => return None,
    };
    Some(r)
}

/// `xmp:Rating` → −1..5 (ganzzahlig, auch „3.0“); sonst `None`.
fn parse_rating(text: &str) -> Option<i8> {
    let t = text.trim();
    let v = match t.parse::<i64>() {
        Ok(v) => v,
        Err(_) => {
            let f = t.parse::<f64>().ok()?;
            if !f.is_finite() || f.fract() != 0.0 {
                return None;
            }
            // Ganzzahlig und klein (Bereich unten geprueft).
            if f.abs() > 100.0 {
                return None;
            }
            #[allow(clippy::cast_possible_truncation)]
            {
                f as i64
            }
        }
    };
    (-1..=5)
        .contains(&v)
        .then(|| i8::try_from(v).ok())
        .flatten()
}

/// XML-Entities aufloesen (vordefinierte und Zeichenreferenzen).
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let ent = &tail[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=end]),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Ein Attribut im Starttag (absolute Byte-Positionen).
#[derive(Clone, Debug)]
struct Attr {
    /// Beginn des Leerraums vor dem Namen.
    ws_start: usize,
    name_start: usize,
    name: String,
    /// Wert ohne Anfuehrungszeichen.
    value_start: usize,
    value_end: usize,
    /// Ende inkl. schliessendem Anfuehrungszeichen.
    end: usize,
}

/// Attribute eines Starttags `<name a="b" ...>` bzw. `.../>`; `tag` =
/// Originalbytes des Tags ab `<`, `base` = dessen absolute Position.
fn scan_attrs(tag: &[u8], base: usize) -> Result<Vec<Attr>, XmpError> {
    let n = tag.len();
    let mut i = 1;
    while i < n && !tag[i].is_ascii_whitespace() && tag[i] != b'>' && tag[i] != b'/' {
        i += 1;
    }
    let mut out = Vec::new();
    loop {
        let ws_start = i;
        while i < n && tag[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n || tag[i] == b'>' || tag[i] == b'/' {
            return Ok(out);
        }
        let name_start = i;
        while i < n && tag[i] != b'=' && !tag[i].is_ascii_whitespace() {
            i += 1;
        }
        let name = std::str::from_utf8(&tag[name_start..i])
            .map_err(|_| unexpected("Attributname"))?
            .to_owned();
        while i < n && tag[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n || tag[i] != b'=' {
            return Err(unexpected("Attribut ohne Wert"));
        }
        i += 1;
        while i < n && tag[i].is_ascii_whitespace() {
            i += 1;
        }
        let Some(&q) = tag.get(i) else {
            return Err(unexpected("Attribut ohne Wert"));
        };
        if q != b'"' && q != b'\'' {
            return Err(unexpected("Attributwert ohne Anfuehrungszeichen"));
        }
        let value_start = i + 1;
        let Some(len) = tag[value_start..].iter().position(|&b| b == q) else {
            return Err(unexpected("Attributwert offen"));
        };
        let value_end = value_start + len;
        i = value_end + 1;
        out.push(Attr {
            ws_start: base + ws_start,
            name_start: base + name_start,
            name,
            value_start: base + value_start,
            value_end: base + value_end,
            end: base + i,
        });
    }
}

/// Eigenschaft `xmp:Rating` bzw. `xmp:Label` am ersten `rdf:Description`.
#[derive(Clone, Debug)]
enum Prop {
    Attr {
        ws_start: usize,
        value_start: usize,
        value_end: usize,
        end: usize,
        text: String,
    },
    Elem {
        /// Beginn des reinen Leerraums vor dem Element (sonst = `start`).
        ws_start: usize,
        start: usize,
        /// Inhalt zwischen Start- und Endtag (bei `<x/>` leer an `end`).
        text_start: usize,
        text_end: usize,
        end: usize,
        /// `<xmp:Label/>`: kein Inhaltsbereich.
        empty: bool,
        text: String,
    },
}

impl Prop {
    fn text(&self) -> &str {
        match self {
            Prop::Attr { text, .. } | Prop::Elem { text, .. } => text,
        }
    }

    fn removal(&self) -> (usize, usize) {
        match self {
            Prop::Attr { ws_start, end, .. } | Prop::Elem { ws_start, end, .. } => {
                (*ws_start, *end)
            }
        }
    }
}

/// Ergebnis der Strukturpruefung.
#[derive(Debug)]
struct Scan {
    /// Ende des Starttags des ersten `rdf:Description` (nach `>`).
    desc_end: usize,
    desc_empty: bool,
    /// Attribute des Starttags.
    desc_attrs: Vec<Attr>,
    /// Praefix fuer den XMP-Namensraum im Gueltigkeitsbereich des
    /// `rdf:Description` (inkl. seiner eigenen Deklarationen).
    xmp_prefix: Option<String>,
    /// Praefixe, die dort gebunden sind (fuer ein freies neues Praefix).
    bound: Vec<String>,
    /// Nach dem letzten Kind-Element (vor dem Endtag) und der Leerraum vor
    /// dem letzten Kind (Einrueckung).
    last_child_end: Option<usize>,
    last_child_ws: String,
    /// Ein Kind-Element im XMP-Namensraum (Elementform der Datei).
    xmp_child: bool,
    rating: Option<Prop>,
    label: Option<Prop>,
}

/// Namensraum-Rahmen eines Elements.
type Frame = HashMap<String, String>;

fn resolve<'a>(stack: &'a [Frame], prefix: &str) -> Option<&'a str> {
    stack
        .iter()
        .rev()
        .find_map(|f| f.get(prefix))
        .map(String::as_str)
}

fn split_name(name: &str) -> (&str, &str) {
    name.split_once(':').unwrap_or(("", name))
}

/// Ereignisstrom durchgehen, Struktur pruefen, Positionen merken.
fn scan(bytes: &[u8]) -> Result<Scan, XmpError> {
    let text = std::str::from_utf8(bytes).map_err(|_| unexpected("kein UTF-8"))?;
    let mut reader = Reader::from_str(text);
    {
        let c = reader.config_mut();
        c.trim_text(false);
        c.check_end_names = true;
        c.expand_empty_elements = false;
    }
    let mut stack: Vec<Frame> = Vec::new();
    let mut xmpmeta = 0usize;
    let mut saw_element = false;
    let mut desc: Option<Scan> = None;
    // Tiefe des ersten `rdf:Description` (Stapelhoehe nach seinem Start).
    let mut desc_depth: Option<usize> = None;
    let mut desc_done = false;
    // Tiefe des ersten `rdf:Description` (bleibt nach seinem Ende stehen)
    // und Tiefe eines gerade offenen spaeteren Geschwister-Description.
    let mut first_depth: Option<usize> = None;
    let mut later_depth: Option<usize> = None;
    // Offenes Kind-Element des Description (Name, Beginn, Inhaltsbeginn,
    // Leerraum davor).
    let mut open_child: Option<(String, usize, usize, usize)> = None;
    // Beginn des reinen Leerraums seit dem letzten Kind/Starttag.
    let mut ws_run_start: Option<usize> = None;
    loop {
        let before = usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX);
        let ev = reader
            .read_event()
            .map_err(|e| unexpected(format!("kein XML: {e}")))?;
        let after = usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX);
        match ev {
            Event::Eof => break,
            Event::Start(_) | Event::Empty(_) => {
                let is_empty = matches!(ev, Event::Empty(_));
                saw_element = true;
                let tag = &bytes[before..after];
                let attrs = scan_attrs(tag, before)?;
                let mut frame = Frame::new();
                for a in &attrs {
                    let v = unescape(&text[a.value_start..a.value_end]);
                    if let Some(p) = a.name.strip_prefix("xmlns:") {
                        frame.insert(p.to_owned(), v);
                    } else if a.name == "xmlns" {
                        frame.insert(String::new(), v);
                    }
                }
                stack.push(frame);
                let name = match &ev {
                    Event::Start(e) | Event::Empty(e) => e.name().into_inner().to_owned(),
                    _ => String::new(),
                };
                let (pfx, local) = split_name(&name);
                let ns = resolve(&stack, pfx).unwrap_or("");
                if ns == NS_META && local == "xmpmeta" {
                    xmpmeta += 1;
                    if xmpmeta > 1 {
                        return Err(unexpected("mehrere x:xmpmeta"));
                    }
                }
                let depth = stack.len();
                // Erstes Description schon geschlossen (vor den Zweigen
                // unten auswerten: ein leeres erstes setzt `desc_done` hier).
                let first_closed = desc_done;
                if desc.is_none() && !desc_done && ns == NS_RDF && local == "Description" {
                    let mut bound = Vec::new();
                    let mut xmp_prefix = None;
                    for f in stack.iter().rev() {
                        for (p, u) in f {
                            if !bound.contains(p) {
                                bound.push(p.clone());
                                if u == NS_XMP && !p.is_empty() && xmp_prefix.is_none() {
                                    // Innerster Rahmen gewinnt (rev).
                                    if resolve(&stack, p) == Some(NS_XMP) {
                                        xmp_prefix = Some(p.clone());
                                    }
                                }
                            }
                        }
                    }
                    let mut s = Scan {
                        desc_end: after,
                        desc_empty: is_empty,
                        desc_attrs: attrs.clone(),
                        xmp_prefix,
                        bound,
                        last_child_end: None,
                        last_child_ws: String::new(),
                        xmp_child: false,
                        rating: None,
                        label: None,
                    };
                    for a in &attrs {
                        let (ap, al) = split_name(&a.name);
                        if ap.is_empty() || ap == "xmlns" {
                            continue;
                        }
                        if resolve(&stack, ap) != Some(NS_XMP) {
                            continue;
                        }
                        let prop = Prop::Attr {
                            ws_start: a.ws_start,
                            value_start: a.value_start,
                            value_end: a.value_end,
                            end: a.end,
                            text: unescape(&text[a.value_start..a.value_end]),
                        };
                        match al {
                            "Rating" if s.rating.is_none() => s.rating = Some(prop),
                            "Label" if s.label.is_none() => s.label = Some(prop),
                            // Zweites Praefix fuer denselben Namensraum.
                            "Rating" | "Label" => {
                                return Err(unexpected(format!("xmp:{al} doppelt")));
                            }
                            _ => {}
                        }
                    }
                    desc = Some(s);
                    first_depth = Some(depth);
                    if is_empty {
                        desc_done = true;
                    } else {
                        desc_depth = Some(depth);
                        ws_run_start = Some(after);
                    }
                } else if let (Some(dd), Some(s)) = (desc_depth, desc.as_mut())
                    && !desc_done
                    && depth == dd + 1
                {
                    // Kind-Element des ersten Description.
                    let ws_start = ws_run_start.unwrap_or(before);
                    if ns == NS_XMP {
                        s.xmp_child = true;
                        if is_prop(local) {
                            check_prop_elem(local, &attrs, s)?;
                        }
                    }
                    if is_empty {
                        record_child(
                            s, ns, local, ws_start, before, after, after, after, true, "",
                        );
                        s.last_child_end = Some(after);
                        s.last_child_ws = text[ws_start..before].to_owned();
                        ws_run_start = Some(after);
                    } else {
                        open_child = Some((name.clone(), before, after, ws_start));
                    }
                } else {
                    ws_run_start = None;
                }
                // Spaetere Geschwister-Descriptions (aeltere Adobe-/exiftool-
                // Form, ein Description je Namensraum): traegt eines
                // `xmp:Rating`/`xmp:Label`, stuende nach dem Schreiben ein
                // zweiter Wert in der Datei (A20).
                if first_closed
                    && Some(depth) == first_depth
                    && ns == NS_RDF
                    && local == "Description"
                {
                    for a in &attrs {
                        let (ap, al) = split_name(&a.name);
                        if !ap.is_empty()
                            && ap != "xmlns"
                            && is_prop(al)
                            && resolve(&stack, ap) == Some(NS_XMP)
                        {
                            return Err(unexpected(format!(
                                "xmp:{al} an spaeterem rdf:Description"
                            )));
                        }
                    }
                    if !is_empty {
                        later_depth = Some(depth);
                    }
                } else if later_depth.is_some_and(|d| depth == d + 1)
                    && ns == NS_XMP
                    && is_prop(local)
                {
                    return Err(unexpected(format!(
                        "xmp:{local} an spaeterem rdf:Description"
                    )));
                }
                if is_empty {
                    stack.pop();
                }
            }
            Event::End(_) => {
                let depth = stack.len();
                if later_depth == Some(depth) {
                    later_depth = None;
                }
                if let (Some(dd), Some(s)) = (desc_depth, desc.as_mut())
                    && !desc_done
                {
                    if depth == dd + 1
                        && let Some((name, start, content_start, ws_start)) = open_child.take()
                    {
                        let (pfx, local) = split_name(&name);
                        let ns = resolve(&stack, pfx).unwrap_or("").to_owned();
                        let raw = &text[content_start..before];
                        let content = if raw.contains('<') {
                            // Verschachtelt (z. B. rdf:Alt) bzw. CDATA: kein
                            // einfacher Wert. Bei `xmp:Rating`/`xmp:Label`
                            // fuegte das Schreiben sonst einen zweiten Wert
                            // hinzu (A20).
                            if ns == NS_XMP && is_prop(local) {
                                return Err(unexpected(format!(
                                    "xmp:{local} ohne einfachen Textwert"
                                )));
                            }
                            None
                        } else {
                            Some(unescape(raw))
                        };
                        if let Some(c) = content {
                            record_child(
                                s,
                                &ns,
                                local,
                                ws_start,
                                start,
                                content_start,
                                before,
                                after,
                                false,
                                &c,
                            );
                        }
                        s.last_child_end = Some(after);
                        s.last_child_ws = text[ws_start..start].to_owned();
                        ws_run_start = Some(after);
                    } else if depth == dd {
                        desc_done = true;
                        desc_depth = None;
                    }
                }
                stack.pop();
            }
            Event::Text(_) => {
                let ws = text[before..after].bytes().all(|b| b.is_ascii_whitespace());
                if !ws && open_child.is_none() {
                    ws_run_start = None;
                }
            }
            _ => {
                if open_child.is_none() {
                    ws_run_start = None;
                }
            }
        }
    }
    if !saw_element {
        return Err(unexpected("kein XML"));
    }
    if !stack.is_empty() {
        return Err(unexpected("Element nicht geschlossen"));
    }
    desc.ok_or_else(|| unexpected("kein rdf:Description"))
}

/// `Rating` bzw. `Label` (die beiden Eigenschaften, die Lumen schreibt).
fn is_prop(local: &str) -> bool {
    matches!(local, "Rating" | "Label")
}

/// Kind-Element `xmp:Rating`/`xmp:Label` am ersten Description pruefen:
/// nur einfacher Textwert (Attribute ausser Namensraum-Deklarationen und
/// `xml:lang`, z. B. `rdf:parseType`/`rdf:resource`, sind unerwartet) und
/// nicht doppelt.
fn check_prop_elem(local: &str, attrs: &[Attr], s: &Scan) -> Result<(), XmpError> {
    for a in attrs {
        if a.name == "xmlns" || a.name.starts_with("xmlns:") || a.name == "xml:lang" {
            continue;
        }
        return Err(unexpected(format!("xmp:{local} mit Attribut {}", a.name)));
    }
    let dup = match local {
        "Rating" => s.rating.is_some(),
        _ => s.label.is_some(),
    };
    if dup {
        return Err(unexpected(format!("xmp:{local} doppelt")));
    }
    Ok(())
}

/// Kind-Element `xmp:Rating`/`xmp:Label` merken (nur das erste).
#[allow(clippy::too_many_arguments)]
fn record_child(
    s: &mut Scan,
    ns: &str,
    local: &str,
    ws_start: usize,
    start: usize,
    text_start: usize,
    text_end: usize,
    end: usize,
    empty: bool,
    content: &str,
) {
    if ns != NS_XMP {
        return;
    }
    let prop = Prop::Elem {
        ws_start,
        start,
        text_start,
        text_end,
        end,
        empty,
        text: content.to_owned(),
    };
    match local {
        "Rating" if s.rating.is_none() => s.rating = Some(prop),
        "Label" if s.label.is_none() => s.label = Some(prop),
        _ => {}
    }
}

/// Bewertung und Label am ersten `rdf:Description`.
pub fn read_xmp(bytes: &[u8]) -> Result<XmpMeta, XmpError> {
    let s = scan(bytes)?;
    Ok(XmpMeta {
        rating: s.rating.as_ref().and_then(|p| parse_rating(p.text())),
        label: s
            .label
            .as_ref()
            .and_then(|p| parse_label(p.text()))
            .map(|(color, lang)| XmpLabel { color, lang }),
    })
}

/// Minimales Paket (Datei fehlt).
fn minimal(rating: u8, label: Option<&str>) -> Vec<u8> {
    let mut s = String::new();
    s.push_str("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    s.push_str("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n");
    s.push_str(" <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    s.push_str("  <rdf:Description rdf:about=\"\"\n");
    s.push_str("    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n");
    s.push_str(&format!("   xmp:Rating=\"{rating}\""));
    if let Some(l) = label {
        s.push_str(&format!("\n   xmp:Label=\"{l}\""));
    }
    s.push_str("/>\n");
    s.push_str(" </rdf:RDF>\n");
    s.push_str("</x:xmpmeta>\n");
    s.push_str("<?xpacket end=\"w\"?>\n");
    s.into_bytes()
}

/// Neuer Inhalt mit `xmp:Rating`/`xmp:Label` (Spec „Schreiben“, A62).
/// `existing` = vorhandene Datei; `rating` = Sterne 0..5; bei `reject`
/// nie −1, ein vorhandenes −1 bleibt bei abgelehnt mit 0 Sternen. Label in
/// der Schreibweise der Datei, sonst `default_lang`; `None` entfernt ein
/// erkanntes bzw. leeres Label (unbekannter Text bleibt).
pub fn write_xmp(
    existing: Option<&[u8]>,
    rating: u8,
    flag: ImageFlag,
    label: Option<ColorLabel>,
    default_lang: LabelLang,
) -> Result<Vec<u8>, XmpError> {
    let rating = rating.min(5);
    let Some(bytes) = existing else {
        return Ok(minimal(rating, label.map(|c| default_lang.label_text(c))));
    };
    let s = scan(bytes)?;
    let text = std::str::from_utf8(bytes).map_err(|_| unexpected("kein UTF-8"))?;
    // (Beginn, Ende, Ersatz); nicht ueberlappend.
    let mut edits: Vec<(usize, usize, String)> = Vec::new();

    // Rating.
    let keep_minus = s
        .rating
        .as_ref()
        .is_some_and(|p| parse_rating(p.text()) == Some(-1))
        && flag == ImageFlag::Reject
        && rating == 0;
    let rating_text = rating.to_string();
    let mut add_rating = false;
    if !keep_minus {
        match &s.rating {
            Some(Prop::Attr {
                value_start,
                value_end,
                text: t,
                ..
            }) => {
                if *t != rating_text {
                    edits.push((*value_start, *value_end, rating_text.clone()));
                }
            }
            Some(Prop::Elem {
                start,
                text_start,
                text_end,
                end,
                empty,
                text: t,
                ..
            }) => {
                if *empty {
                    let tag = &text[*start..*end];
                    let name = tag[1..]
                        .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                        .next()
                        .unwrap_or("");
                    edits.push((*start, *end, format!("<{name}>{rating_text}</{name}>")));
                } else if t.trim() != rating_text {
                    edits.push((*text_start, *text_end, rating_text.clone()));
                }
            }
            None => add_rating = true,
        }
    }

    // Label.
    let file_label = s.label.as_ref().map(|p| parse_label(p.text()));
    let mut add_label: Option<String> = None;
    match label {
        Some(c) => {
            let lang = match file_label {
                Some(Some((Some(_), l))) => l,
                _ => default_lang,
            };
            let want = lang.label_text(c);
            match &s.label {
                Some(Prop::Attr {
                    value_start,
                    value_end,
                    text: t,
                    ..
                }) => {
                    if t != want {
                        edits.push((*value_start, *value_end, want.to_owned()));
                    }
                }
                Some(Prop::Elem {
                    start,
                    text_start,
                    text_end,
                    end,
                    empty,
                    text: t,
                    ..
                }) => {
                    if *empty {
                        let tag = &text[*start..*end];
                        let name = tag[1..]
                            .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                            .next()
                            .unwrap_or("");
                        edits.push((*start, *end, format!("<{name}>{want}</{name}>")));
                    } else if t != want {
                        edits.push((*text_start, *text_end, want.to_owned()));
                    }
                }
                None => add_label = Some(want.to_owned()),
            }
        }
        None => {
            // Nur erkannte bzw. leere Labels entfernen; fremder Text
            // (z. B. Bridge „Approved“) bleibt.
            if let (Some(p), Some(Some(_))) = (&s.label, file_label) {
                let (a, b) = p.removal();
                edits.push((a, b, String::new()));
            }
        }
    }

    if add_rating || add_label.is_some() {
        let (prefix, decl) = match &s.xmp_prefix {
            Some(p) => (p.clone(), None),
            None => {
                let mut p = "xmp".to_owned();
                let mut n = 1;
                while s.bound.contains(&p) {
                    p = format!("xmp{n}");
                    n += 1;
                }
                let d = format!("xmlns:{p}=\"{NS_XMP}\"");
                (p, Some(d))
            }
        };
        let element_form = matches!(s.rating, Some(Prop::Elem { .. }))
            || matches!(s.label, Some(Prop::Elem { .. }))
            || (s.xmp_child
                && !matches!(s.rating, Some(Prop::Attr { .. }))
                && !matches!(s.label, Some(Prop::Attr { .. })));
        let sep = attr_separator(text, &s);
        // Ende der Attribute im Starttag (vor `>` bzw. `/>`).
        let tag_close = if s.desc_empty {
            s.desc_end - 2
        } else {
            s.desc_end - 1
        };
        let attr_insert = s.desc_attrs.last().map_or(tag_close, |a| a.end);
        let mut attr_text = String::new();
        if let Some(d) = &decl {
            attr_text.push_str(&sep);
            attr_text.push_str(d);
        }
        if element_form && !s.desc_empty {
            let mut elems = String::new();
            let ws = if s.last_child_ws.is_empty() {
                "\n".to_owned()
            } else {
                s.last_child_ws.clone()
            };
            if add_rating {
                elems.push_str(&format!(
                    "{ws}<{prefix}:Rating>{rating_text}</{prefix}:Rating>"
                ));
            }
            if let Some(l) = &add_label {
                elems.push_str(&format!("{ws}<{prefix}:Label>{l}</{prefix}:Label>"));
            }
            let at = s.last_child_end.unwrap_or(s.desc_end);
            edits.push((at, at, elems));
        } else {
            if add_rating {
                attr_text.push_str(&format!("{sep}{prefix}:Rating=\"{rating_text}\""));
            }
            if let Some(l) = &add_label {
                attr_text.push_str(&format!("{sep}{prefix}:Label=\"{l}\""));
            }
        }
        if !attr_text.is_empty() {
            edits.push((attr_insert, attr_insert, attr_text));
        }
    }

    edits.sort_by_key(|e| std::cmp::Reverse((e.0, e.1)));
    let mut out = bytes.to_vec();
    for (a, b, r) in edits {
        out.splice(a..b, r.into_bytes());
    }
    Ok(out)
}

/// Trenner fuer neue Attribute: Leerraum vor dem letzten Attribut (Lightroom:
/// Zeilenumbruch + Einrueckung), sonst ein Leerzeichen.
fn attr_separator(text: &str, s: &Scan) -> String {
    s.desc_attrs
        .last()
        .map(|a| {
            let ws = &text[a.ws_start..a.name_start];
            if ws.bytes().all(|b| b.is_ascii_whitespace()) && !ws.is_empty() {
                ws.to_owned()
            } else {
                " ".to_owned()
            }
        })
        .unwrap_or_else(|| " ".to_owned())
}

/// Endung (klein) und Stamm eines Dateinamens.
fn stem_ext(name: &str) -> Option<(&str, String)> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| (stem, ext.to_ascii_lowercase()))
}

/// Wem gehoert `<base>.xmp` (A45)? Dem einzigen RAW dieses Basisnamens;
/// ohne RAW dem einzigen anderen Bild; sonst (mehrere) niemandem. Liefert
/// den Dateinamen des Eigentuemers.
pub fn xmp_owner(names_in_dir: &[String], base: &str) -> Option<String> {
    let mut raws = Vec::new();
    let mut others = Vec::new();
    for n in names_in_dir {
        let Some((stem, ext)) = stem_ext(n) else {
            continue;
        };
        if stem != base {
            continue;
        }
        match SUPPORTED_EXT.iter().position(|e| *e == ext) {
            Some(i) if i < RAW_EXT_COUNT => raws.push(n),
            Some(_) => others.push(n),
            None => {}
        }
    }
    match (raws.as_slice(), others.as_slice()) {
        ([r], _) => Some((*r).clone()),
        ([], [o]) => Some((*o).clone()),
        _ => None,
    }
}

/// Basisname eines Bildes (`DSC_0001.NEF` → `DSC_0001`).
pub fn base_name(file_name: &str) -> Option<&str> {
    stem_ext(file_name).map(|(s, _)| s)
}

/// XMP-Werte uebernehmen (A62): Datei-mtime (UTC, ms) spaeter als die letzte
/// Lumen-Aenderung + 2 s. Ohne Lumen-Aenderung gilt die Datei.
pub fn xmp_newer(file_mtime_utc_ms: i64, meta_changed_at: Option<i64>) -> bool {
    meta_changed_at.is_none_or(|m| file_mtime_utc_ms > m.saturating_add(XMP_TOLERANCE_MS))
}

// ------------------------------------------------------------ Laufzeit

/// Entprellung des Schreibens: je Bild 2 s nach der letzten Meta-Aenderung.
pub const XMP_DEBOUNCE_MS: i64 = 2_000;
/// Groesste XMP-Datei, die gelesen wird (groesser = nicht lesbar).
const XMP_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// So oft wird ein Schreiben nach einem voruebergehenden Fehler wiederholt.
pub(crate) const XMP_MAX_ATTEMPTS: i64 = 5;

/// Zaehler (Testhaken `Catalog::__xmp_stats`; Spec: „nur Zaehler“).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XmpStats {
    /// Geschriebene (bzw. schon passende) `<base>.xmp`.
    pub written: u64,
    /// Ordner nicht beschreibbar (kein Ausweichordner).
    pub unwritable: u64,
    /// Nicht lesbar, kein XML, kein `rdf:Description`, mehrere `x:xmpmeta`
    /// (nie geschrieben bzw. nie angewandt, A20).
    pub unexpected: u64,
    /// Bild ist nicht Eigentuemer der `<base>.xmp` (JPEG eines RAW+JPEG-
    /// Paars, mehrere Nicht-RAWs, A45): nichts geschrieben.
    pub not_owner: u64,
    /// Fremd geaenderte XMP-Dateien, die der Abgleich gelesen hat.
    pub foreign: u64,
    /// Vom Abgleich gelesene XMP-Dateien (unveraenderte werden nur per
    /// `stat` geprueft, CATB-1).
    pub files_read: u64,
}

/// Gelesene XMP-Datei eines Bildes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct XmpRead {
    /// Dateiname (`DSC_0001.xmp` bzw. `DSC_0001.NEF.xmp`) fuer `xmp_name`.
    pub name: String,
    pub mtime_ns: i64,
    /// mtime in ms UTC (Zeitvergleich A62).
    pub mtime_ms: i64,
    /// `None` = nicht lesbar bzw. unerwartete Struktur (nie anwenden).
    pub meta: Option<XmpMeta>,
}

/// Namen eines Verzeichnisses (UTF-8; andere fallen weg).
pub(crate) fn dir_names(dir: &Path) -> std::io::Result<Vec<String>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)?.flatten() {
        if let Some(n) = e.file_name().to_str() {
            out.push(n.to_owned());
        }
    }
    Ok(out)
}

/// Vorhandene `<stem>.xmp` im Ordner, Endung ohne Gross/Klein (`.xmp`,
/// `.XMP`, `.Xmp`; Photo Mechanic, von FAT kopiert, CATB-3). `Ok(None)` =
/// keine, `Err(())` = mehrere Schreibweisen (Gross/Klein-Dateisystem): nie
/// lesen oder schreiben.
pub(crate) fn find_xmp(names: &[String], stem: &str) -> Result<Option<String>, ()> {
    let mut found: Option<&String> = None;
    for n in names {
        let Some((s, ext)) = n.rsplit_once('.') else {
            continue;
        };
        if s == stem && ext.eq_ignore_ascii_case("xmp") {
            if found.is_some() {
                return Err(());
            }
            found = Some(n);
        }
    }
    Ok(found.cloned())
}

/// XMP-Datei eines Fotos (A45): `<base>.xmp` (Endung ohne Gross/Klein),
/// wenn das Foto ihr Eigentuemer ist, sonst `<name>.xmp`. `names` liefert
/// den Inhalt des Ordners. Mehrere Schreibweisen derselben Datei: keine.
pub(crate) fn locate(
    photo: &Path,
    names: &mut dyn FnMut(&Path) -> Option<Arc<Vec<String>>>,
) -> Option<PathBuf> {
    let dir = photo.parent()?;
    let name = photo.file_name()?.to_str()?;
    if let Some(base) = base_name(name)
        && let Some(list) = names(dir)
        && xmp_owner(&list, base).as_deref() == Some(name)
    {
        match find_xmp(&list, base) {
            Err(()) => return None,
            Ok(Some(f)) => {
                let p = dir.join(f);
                if p.is_file() {
                    return Some(p);
                }
            }
            Ok(None) => {
                // Liste aelter als die Datei (zwischengespeichert im Import).
                let b = dir.join(format!("{base}.xmp"));
                if b.is_file() {
                    return Some(b);
                }
            }
        }
    }
    let n = dir.join(format!("{name}.xmp"));
    n.is_file().then_some(n)
}

/// Liest eine XMP-Datei (Groesse, mtime, Inhalt). `None` = weg. Ein Symlink
/// wird zum Lesen verfolgt (CATB-5 r2: als Link abgelegte XMP-Dateien galten
/// frueher als gelesen und angewandt); das Ziel muss eine regulaere Datei
/// sein, ein FIFO haengt nicht (`lumen_sidecar::read_regular_follow`), sonst
/// bleibt `meta` leer (unerwartet, nie angewandt). Ersetzt wird ein Link nie
/// (`run_write`). mtime = die des Ziels (wie `check`).
pub(crate) fn read_file(path: &Path) -> Option<(XmpRead, Vec<u8>)> {
    let name = path.file_name()?.to_str()?.to_owned();
    let (bytes, mtime_ns) = match lumen_sidecar::read_regular_follow(path, XMP_MAX_BYTES)? {
        Ok((b, m)) => (Some(b), crate::walk::mtime_ns(&m)),
        Err(_) => (
            None,
            std::fs::symlink_metadata(path)
                .ok()
                .map_or(0, |m| crate::walk::mtime_ns(&m)),
        ),
    };
    let mtime_ms = mtime_ns.div_euclid(1_000_000);
    let meta = bytes.as_deref().and_then(|b| read_xmp(b).ok());
    Some((
        XmpRead {
            name,
            mtime_ns,
            mtime_ms,
            meta,
        },
        bytes.unwrap_or_default(),
    ))
}

/// Import (Phase 2): Name und mtime merken; Werte nur fuer Felder, die im
/// Katalog noch den Standardwert haben. `true` = Meta geaendert.
///
/// Die Standardwert-Regel gilt nur fuer Bilder, die Lumen nie bewertet hat
/// (`meta_changed_at IS NULL`). Laeuft Phase 2 fuer ein schon geaendertes
/// Bild erneut (A28: Inhalt geaendert, Bewertung/Label/Markierung bleiben),
/// gilt „letzte Aenderung gewinnt“ wie beim Abgleich (`apply_sync`), sonst
/// holte eine alte XMP bewusst entfernte Werte zurueck.
pub(crate) fn apply_import(conn: &Connection, id: ImageId, x: &XmpRead) -> rusqlite::Result<bool> {
    let mc: Option<Option<i64>> = conn
        .prepare_cached("SELECT meta_changed_at FROM images WHERE id = ?1")?
        .query_row([id.0], |r| r.get(0))
        .optional()?;
    if matches!(mc, Some(Some(_))) {
        return apply_sync(conn, id, x);
    }
    conn.prepare_cached("UPDATE images SET xmp_name = ?2, xmp_mtime_ns = ?3 WHERE id = ?1")?
        .execute(params![id.0, x.name, x.mtime_ns])?;
    let Some(m) = x.meta else {
        return Ok(false);
    };
    let mut changed = false;
    match m.rating {
        Some(-1) => {
            changed |= conn
                .prepare_cached(
                    "UPDATE images SET flag = 'reject' WHERE id = ?1 AND flag = 'none'",
                )?
                .execute([id.0])?
                > 0;
        }
        Some(r) if r > 0 => {
            changed |= conn
                .prepare_cached("UPDATE images SET rating = ?2 WHERE id = ?1 AND rating = 0")?
                .execute(params![id.0, i64::from(r)])?
                > 0;
        }
        _ => {}
    }
    if let Some(XmpLabel { color: Some(c), .. }) = m.label {
        changed |= conn
            .prepare_cached(
                "UPDATE images SET color_label = ?2 WHERE id = ?1 AND color_label IS NULL",
            )?
            .execute(params![id.0, c.wire_name()])?
            > 0;
    }
    Ok(changed)
}

/// Abgleich (fremd geaenderte Datei): Werte gelten, wenn die Datei spaeter
/// als die letzte Lumen-Aenderung + 2 s ist (`xmp_newer`). Name und mtime
/// werden immer gemerkt. `true` = Meta geaendert. `meta_changed_at` bleibt
/// (eine uebernommene XMP ist keine Lumen-Aenderung und loest kein
/// Zurueckschreiben aus).
pub(crate) fn apply_sync(conn: &Connection, id: ImageId, x: &XmpRead) -> rusqlite::Result<bool> {
    let mc: Option<Option<i64>> = conn
        .prepare_cached("SELECT meta_changed_at FROM images WHERE id = ?1")?
        .query_row([id.0], |r| r.get(0))
        .optional()?;
    let Some(mc) = mc else {
        return Ok(false);
    };
    conn.prepare_cached("UPDATE images SET xmp_name = ?2, xmp_mtime_ns = ?3 WHERE id = ?1")?
        .execute(params![id.0, x.name, x.mtime_ns])?;
    let Some(m) = x.meta else {
        return Ok(false);
    };
    if !xmp_newer(x.mtime_ms, mc) {
        return Ok(false);
    }
    let mut changed = false;
    match m.rating {
        Some(-1) => {
            changed |= conn
                .prepare_cached(
                    "UPDATE images SET flag = 'reject', rating = 0
                     WHERE id = ?1 AND (flag <> 'reject' OR rating <> 0)",
                )?
                .execute([id.0])?
                > 0;
        }
        Some(r) => {
            changed |= conn
                .prepare_cached("UPDATE images SET rating = ?2 WHERE id = ?1 AND rating <> ?2")?
                .execute(params![id.0, i64::from(r)])?
                > 0;
        }
        None => {}
    }
    if let Some(l) = m.label {
        let v = l.color.map(ColorLabel::wire_name);
        changed |= conn
            .prepare_cached(
                "UPDATE images SET color_label = ?2 WHERE id = ?1 AND color_label IS NOT ?2",
            )?
            .execute(params![id.0, v])?
            > 0;
    }
    Ok(changed)
}

/// Ein Schreibauftrag fuer den Pool (aus `pending_writes('xmp')`).
#[derive(Clone, Debug)]
pub(crate) struct XmpTask {
    pub id: ImageId,
    /// `created_at` des Eintrags beim Einreihen: nur dieser Stand wird nach
    /// dem Schreiben geloescht (eine neuere Aenderung bleibt stehen).
    pub created_at: i64,
    pub photo: PathBuf,
    pub rating: u8,
    pub flag: ImageFlag,
    pub label: Option<ColorLabel>,
    pub lang: LabelLang,
}

/// Ergebnis eines Schreibauftrags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum XmpOutcome {
    /// Geschrieben bzw. schon passend: Name und mtime merken.
    Written { name: String, mtime_ns: i64 },
    /// Nicht Eigentuemer (A45).
    NotOwner,
    /// Nicht lesbar oder unerwartete Struktur (A20).
    Unexpected,
    /// Ordner nicht beschreibbar.
    Unwritable,
    /// Voruebergehend gescheitert (Ordner weg, E/A-Fehler): spaeter erneut.
    Retry,
    /// Einstellung inzwischen aus (A74).
    Cancelled,
}

/// Schreibt `<base>.xmp` neben das Foto (Pool-Thread): Eigentuemer pruefen,
/// vorhandene Datei lesen, `write_xmp`, atomar ueber
/// `lumen_sidecar::write_atomic`, eigenes Schreiben vorher anmelden (A61).
pub(crate) fn run_write(task: &XmpTask, own: &OwnWrites, enabled: &AtomicBool) -> XmpOutcome {
    run_write_with(task, own, enabled, &|_| {})
}

/// Wie `run_write`; `between` laeuft direkt vor der Konfliktpruefung vor dem
/// Umbenennen (Testnaht).
pub(crate) fn run_write_with(
    task: &XmpTask,
    own: &OwnWrites,
    enabled: &AtomicBool,
    between: &dyn Fn(&Path),
) -> XmpOutcome {
    let (Some(dir), Some(name)) = (
        task.photo.parent(),
        task.photo.file_name().and_then(|n| n.to_str()),
    ) else {
        return XmpOutcome::NotOwner;
    };
    let Some(base) = base_name(name) else {
        return XmpOutcome::NotOwner;
    };
    let names = match dir_names(dir) {
        Ok(n) => n,
        Err(_) => return XmpOutcome::Retry,
    };
    if xmp_owner(&names, base).as_deref() != Some(name) {
        return XmpOutcome::NotOwner;
    }
    // Vorhandene Schreibweise wiederverwenden (`A.XMP`), nie eine zweite
    // Datei daneben anlegen (CATB-3).
    let file_name = match find_xmp(&names, base) {
        Err(()) => return XmpOutcome::Unexpected,
        Ok(Some(f)) => f,
        Ok(None) => format!("{base}.xmp"),
    };
    let target = dir.join(&file_name);
    // Symlink, FIFO, zu gross, nicht lesbar: nie ersetzen (CATB-5/6).
    let (existing, perms) = match lumen_sidecar::read_regular(&target, XMP_MAX_BYTES) {
        None => (None, None),
        Some(Ok((b, m))) => (Some(b), Some(m.permissions())),
        Some(Err(_)) => return XmpOutcome::Unexpected,
    };
    let Ok(bytes) = write_xmp(
        existing.as_deref(),
        task.rating,
        task.flag,
        task.label,
        task.lang,
    ) else {
        return XmpOutcome::Unexpected;
    };
    let stat = |p: &Path| std::fs::metadata(p).map(|m| crate::walk::mtime_ns(&m)).ok();
    if existing.as_deref() == Some(bytes.as_slice()) {
        return match stat(&target) {
            Some(mtime_ns) => XmpOutcome::Written {
                name: file_name,
                mtime_ns,
            },
            None => XmpOutcome::Retry,
        };
    }
    if !enabled.load(Ordering::SeqCst) {
        return XmpOutcome::Cancelled;
    }
    let sha: [u8; 32] = Sha256::digest(&bytes).into();
    let len = bytes.len() as u64;
    let conflict = std::cell::Cell::new(false);
    let r = lumen_sidecar::write_atomic(&target, &bytes, |tmp| {
        between(&target);
        // Fremde Aenderung seit dem Lesen (Lightroom, Sync-Dienst): nicht
        // ueberschreiben, spaeter neu lesen und neu mischen (CATB-4).
        let now = match lumen_sidecar::read_regular(&target, XMP_MAX_BYTES) {
            None => None,
            Some(Ok((b, _))) => Some(b),
            Some(Err(e)) => {
                conflict.set(true);
                return Err(e);
            }
        };
        if now != existing {
            conflict.set(true);
            return Err(std::io::Error::other("XMP inzwischen fremd geaendert"));
        }
        // Rechte der alten Datei behalten (geteilte Ordner, CATB-6), nur
        // nach Moeglichkeit: lehnt das Dateisystem `chmod` ab (sshfs ohne
        // SETSTAT, vfat), wird trotzdem geschrieben, sonst wuerde jede
        // Bewertung als „nicht beschreibbar“ verworfen (CATB-6 r2).
        if let Some(p) = &perms {
            let _ = copy_permissions(tmp, p);
        }
        own.announce(target.clone(), len, sha, crate::writer::now_ms());
        Ok(())
    });
    match r {
        Ok(()) => match stat(&target) {
            Some(mtime_ns) => XmpOutcome::Written {
                name: file_name,
                mtime_ns,
            },
            None => XmpOutcome::Retry,
        },
        Err(_) if conflict.get() => XmpOutcome::Retry,
        Err(e) if lumen_sidecar::is_readonly_error(&e) => XmpOutcome::Unwritable,
        Err(_) => XmpOutcome::Retry,
    }
}

/// Rechte auf die Temp-Datei uebertragen. Testnaht: `FAIL_PERMS` laesst den
/// Aufruf mit `PermissionDenied` scheitern.
fn copy_permissions(tmp: &Path, p: &std::fs::Permissions) -> std::io::Result<()> {
    #[cfg(test)]
    if tests::FAIL_PERMS.with(std::cell::Cell::get) {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    std::fs::set_permissions(tmp, p.clone())
}

/// Ein Ziel des XMP-Abgleichs (vom Writer: eingehaengt, nicht fehlend).
#[derive(Clone, Debug)]
pub(crate) struct XmpTarget {
    pub id: ImageId,
    pub photo: PathBuf,
    /// Gemerkte Datei (`xmp_name`, `xmp_mtime_ns`).
    pub known: Option<(String, i64)>,
}

/// Abgleich auf `lumen-sidecar`: geaenderte XMP-Dateien lesen; Lumens
/// eigenes Schreiben (angemeldet) und unveraenderte Dateien fallen weg.
pub(crate) fn check(
    targets: Vec<XmpTarget>,
    own: &OwnWrites,
    stats: &Mutex<XmpStats>,
) -> Vec<(ImageId, XmpRead)> {
    let mut lists: HashMap<PathBuf, Option<Arc<Vec<String>>>> = HashMap::new();
    let mut names = |dir: &Path| {
        lists
            .entry(dir.to_path_buf())
            .or_insert_with(|| dir_names(dir).ok().map(Arc::new))
            .clone()
    };
    let now = crate::writer::now_ms();
    let mut out = Vec::new();
    for t in targets {
        let Some(path) = locate(&t.photo, &mut names) else {
            continue;
        };
        // Erst Name + mtime: unveraenderte Dateien nie lesen und hashen
        // (CATB-1, jeder Abgleich schickt alle XMP eines Ordners).
        // mtime des Link-Ziels wie in `read_file` (sonst wuerde ein
        // verlinktes XMP bei jedem Abgleich neu gelesen).
        let (Some(fname), Ok(m)) = (
            path.file_name().and_then(|n| n.to_str()),
            std::fs::metadata(&path),
        ) else {
            continue;
        };
        if t.known
            .as_ref()
            .is_some_and(|(n, mt)| n == fname && *mt == crate::walk::mtime_ns(&m))
        {
            continue;
        }
        let Some((read, bytes)) = read_file(&path) else {
            continue;
        };
        stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .files_read += 1;
        if t.known.as_ref() == Some(&(read.name.clone(), read.mtime_ns)) {
            continue;
        }
        let sha: [u8; 32] = Sha256::digest(&bytes).into();
        if own.is_own(&path, bytes.len() as u64, sha, now) {
            continue;
        }
        {
            let mut s = stats
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            s.foreign += 1;
            if read.meta.is_none() {
                s.unexpected += 1;
            }
        }
        out.push((t.id, read));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// `copy_permissions` scheitert (CATB-6 r2).
        pub(super) static FAIL_PERMS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[test]
    fn wire_rundreise() {
        for l in [LabelLang::De, LabelLang::En] {
            assert_eq!(LabelLang::from_wire(l.wire_name()), Some(l));
        }
        assert_eq!(LabelLang::from_wire("fr"), None);
        assert_eq!(LabelLang::default(), LabelLang::De);
    }

    #[test]
    fn entities_aufgeloest() {
        assert_eq!(unescape("Gr&#252;n &amp; &#x42;"), "Grün & B");
        assert_eq!(unescape("a&unbekannt;b"), "a&unbekannt;b");
    }

    #[test]
    fn rating_werte() {
        assert_eq!(parse_rating(" 3 "), Some(3));
        assert_eq!(parse_rating("-1"), Some(-1));
        assert_eq!(parse_rating("2.0"), Some(2));
        assert_eq!(parse_rating("2.5"), None);
        assert_eq!(parse_rating("6"), None);
        assert_eq!(parse_rating("x"), None);
    }

    #[test]
    fn neuer_vergleich_mit_toleranz() {
        assert!(xmp_newer(5_000, None));
        assert!(!xmp_newer(3_000, Some(1_000)));
        assert!(xmp_newer(3_001, Some(1_000)));
    }
}

#[cfg(test)]
mod review_tests {
    use super::tests::FAIL_PERMS;
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("lumen-xmp-u-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn xmp(rating: i8, crs: &str) -> Vec<u8> {
        format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
             xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description \
             rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" \
             xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\" \
             xmp:Rating=\"{rating}\" crs:Exposure2012=\"{crs}\"/></rdf:RDF></x:xmpmeta>"
        )
        .into_bytes()
    }

    fn task(photo: PathBuf) -> XmpTask {
        XmpTask {
            id: ImageId(1),
            created_at: 0,
            photo,
            rating: 4,
            flag: ImageFlag::None,
            label: None,
            lang: LabelLang::De,
        }
    }

    /// CATB-4: aendert ein anderes Programm die Datei zwischen Lesen und
    /// Umbenennen, bleibt dessen Stand erhalten; Ergebnis `Retry`.
    #[test]
    fn fremde_aenderung_vor_rename_bleibt() {
        let d = Dir::new("konflikt");
        let photo = d.0.join("A.NEF");
        std::fs::write(&photo, b"raw").unwrap();
        let ziel = d.0.join("A.xmp");
        std::fs::write(&ziel, xmp(1, "+0.50")).unwrap();
        let fremd = xmp(2, "+1.25");
        let f2 = fremd.clone();
        let out = run_write_with(
            &task(photo),
            &OwnWrites::new(),
            &AtomicBool::new(true),
            &|p| std::fs::write(p, &f2).unwrap(),
        );
        assert_eq!(out, XmpOutcome::Retry);
        assert_eq!(std::fs::read(&ziel).unwrap(), fremd);
    }

    /// Gegenprobe: ohne fremde Aenderung wird geschrieben.
    #[test]
    fn ohne_fremde_aenderung_geschrieben() {
        let d = Dir::new("ohne-konflikt");
        let photo = d.0.join("A.NEF");
        std::fs::write(&photo, b"raw").unwrap();
        let ziel = d.0.join("A.xmp");
        std::fs::write(&ziel, xmp(1, "+0.50")).unwrap();
        let out = run_write(&task(photo), &OwnWrites::new(), &AtomicBool::new(true));
        assert!(matches!(out, XmpOutcome::Written { .. }), "{out:?}");
        let b = std::fs::read(&ziel).unwrap();
        assert_eq!(read_xmp(&b).unwrap().rating, Some(4));
        assert!(String::from_utf8(b).unwrap().contains("+0.50"));
    }

    /// CATB-6: ein Symlink wird nie durch eine Datei ersetzt.
    #[cfg(unix)]
    #[test]
    fn xmp_symlink_wird_nicht_ersetzt() {
        let d = Dir::new("symlink");
        let photo = d.0.join("A.NEF");
        std::fs::write(&photo, b"raw").unwrap();
        std::fs::create_dir_all(d.0.join("xmp")).unwrap();
        std::fs::write(d.0.join("xmp/A.xmp"), xmp(1, "0")).unwrap();
        let ziel = d.0.join("A.xmp");
        std::os::unix::fs::symlink(d.0.join("xmp/A.xmp"), &ziel).unwrap();
        let out = run_write(&task(photo), &OwnWrites::new(), &AtomicBool::new(true));
        assert_eq!(out, XmpOutcome::Unexpected);
        assert!(
            std::fs::symlink_metadata(&ziel)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(d.0.join("xmp/A.xmp")).unwrap(), xmp(1, "0"));
    }

    /// CATB-6: Rechte der alten Datei bleiben.
    #[cfg(unix)]
    #[test]
    fn xmp_rechte_bleiben() {
        use std::os::unix::fs::PermissionsExt;
        let d = Dir::new("rechte");
        let photo = d.0.join("A.NEF");
        std::fs::write(&photo, b"raw").unwrap();
        let ziel = d.0.join("A.xmp");
        std::fs::write(&ziel, xmp(1, "0")).unwrap();
        std::fs::set_permissions(&ziel, std::fs::Permissions::from_mode(0o600)).unwrap();
        let out = run_write(&task(photo), &OwnWrites::new(), &AtomicBool::new(true));
        assert!(matches!(out, XmpOutcome::Written { .. }), "{out:?}");
        let mode = std::fs::metadata(&ziel).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    /// CATB-6 r2: lehnt das Dateisystem das Uebertragen der Rechte ab, wird
    /// trotzdem geschrieben (nicht „nicht beschreibbar“).
    #[test]
    fn rechte_nicht_uebertragbar_trotzdem_geschrieben() {
        let d = Dir::new("rechte-fehlschlag");
        let photo = d.0.join("A.NEF");
        std::fs::write(&photo, b"raw").unwrap();
        let ziel = d.0.join("A.xmp");
        std::fs::write(&ziel, xmp(1, "+0.50")).unwrap();
        FAIL_PERMS.with(|f| f.set(true));
        let out = run_write(&task(photo), &OwnWrites::new(), &AtomicBool::new(true));
        FAIL_PERMS.with(|f| f.set(false));
        assert!(matches!(out, XmpOutcome::Written { .. }), "{out:?}");
        let b = std::fs::read(&ziel).unwrap();
        assert_eq!(read_xmp(&b).unwrap().rating, Some(4));
    }

    /// CATB-5: ein Symlink wird beim Lesen verfolgt (r2: verlinkte XMP-
    /// Dateien werden wieder gelesen), ein FIFO haengt nicht und gilt als
    /// unerwartet (nie angewandt); ein Link auf einen FIFO ebenso.
    #[cfg(unix)]
    #[test]
    fn xmp_lesen_folgt_link_und_haengt_nicht() {
        use std::os::unix::ffi::OsStrExt;
        let d = Dir::new("lesen");
        std::fs::write(d.0.join("echt.xmp"), xmp(3, "0")).unwrap();
        let link = d.0.join("A.xmp");
        std::os::unix::fs::symlink(d.0.join("echt.xmp"), &link).unwrap();
        let (r, _) = read_file(&link).unwrap();
        assert_eq!(r.meta.and_then(|m| m.rating), Some(3));
        let fifo = d.0.join("B.xmp");
        let c = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: gueltiger C-String.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o644) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        let f = fifo.clone();
        std::thread::spawn(move || {
            let _ = tx.send(read_file(&f).map(|(r, _)| r.meta));
        });
        let r = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("FIFO haengt");
        assert_eq!(r, Some(None));
        // Link auf den FIFO: verfolgt, haengt trotzdem nicht.
        let fifo_link = d.0.join("C.xmp");
        std::os::unix::fs::symlink(&fifo, &fifo_link).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(read_file(&fifo_link).map(|(r, _)| r.meta));
        });
        let r = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("Link auf FIFO haengt");
        assert_eq!(r, Some(None));
    }

    /// CATB-3: Schreibweisen der Endung.
    #[test]
    fn xmp_endung_ohne_gross_klein() {
        let n = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            find_xmp(&n(&["A.NEF", "A.XMP"]), "A"),
            Ok(Some("A.XMP".to_owned()))
        );
        assert_eq!(
            find_xmp(&n(&["A.NEF", "A.Xmp"]), "A"),
            Ok(Some("A.Xmp".to_owned()))
        );
        assert_eq!(find_xmp(&n(&["A.NEF"]), "A"), Ok(None));
        assert_eq!(find_xmp(&n(&["A.xmp", "A.XMP"]), "A"), Err(()));
        assert_eq!(find_xmp(&n(&["a.xmp"]), "A"), Ok(None));
    }
}

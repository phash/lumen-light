//! Bearbeitungs-Profile als YAML (`frontend/src/editor/profileYaml.ts`,
//! yaml@2.9.1). Gleiches Dateiformat wie die Web-Oberflaeche: `lumenProfile: 1`,
//! `name`, `adjustments`, `masks`, `geometry`.
//!
//! Lesen in drei Schritten (Builder-Ruling 8): erst YAML in einen neutralen
//! Baum (`Node`, YAML 1.2 Core wie yaml@2), dann die sieben TS-Pruefungen in
//! TS-Reihenfolge mit den TS-Texten, dann typisiert lesen und `Validate`
//! (Pydantic-Grenzen, Builder-Ruling 9). Der letzte Schritt ist strenger als
//! TS, das alles Weitere dem Backend ueberliess: falsche Typen, unbekannte
//! Felder und Werte ausserhalb der Grenzen werden mit deutschem Text
//! abgelehnt, nie mit Panik.

use std::fmt;

use serde::de::{
    self, DeserializeSeed, Deserializer, Expected, IntoDeserializer, MapAccess, SeqAccess,
    Unexpected, Visitor,
};
use serde::{Deserialize, Serialize};
use serde_saphyr::Spanned;
use thiserror::Error;

use crate::adjustments::Adjustments;
use crate::edit_state::PresetGeometry;
use crate::js;
use crate::mask_serializer::{PresetMask, validate_masks};
use crate::validate::{Validate, ValidationError};

/// Format-Version der Datei (`lumenProfile`).
pub const PROFILE_VERSION: u32 = 1;

/// Inhalt einer Profil-Datei. `geometry: None` wird als `null` geschrieben.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileFile {
    pub name: String,
    pub adjustments: Adjustments,
    #[serde(default)]
    pub masks: Vec<PresetMask>,
    #[serde(default)]
    pub geometry: Option<PresetGeometry>,
}

/// Fehler beim Lesen. Die ersten sieben Texte sind byte-gleich mit TS.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ProfileYamlError {
    #[error("Ungültige YAML-Datei.")]
    InvalidYaml,
    #[error("Profil-Datei ist leer oder kein Objekt.")]
    NotAnObject,
    #[error("Nicht unterstützte Profil-Version (erwartet 1).")]
    UnsupportedVersion,
    #[error("Profil-Datei hat keinen gültigen Namen.")]
    InvalidName,
    #[error("Profil-Datei hat keine Anpassungen.")]
    MissingAdjustments,
    #[error("Profil-Datei hat eine ungültige Prozessversion (1 oder 2 erwartet).")]
    InvalidProcessVersion,
    #[error("Profil-Datei hat ungültige Masken (Liste erwartet).")]
    MasksNotAList,
    #[error("Profil-Datei hat ungültige Anpassungen: {0}")]
    InvalidAdjustments(ValidationError),
    #[error("Profil-Datei hat ungültige Masken: {0}")]
    InvalidMasks(ValidationError),
    #[error("Profil-Datei hat eine ungültige Geometrie: {0}")]
    InvalidGeometry(ValidationError),
}

// ----- Schreiben -----

/// Dateiform: `lumenProfile` zuerst, `geometry` immer (null wenn leer).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileDoc<'a> {
    lumen_profile: u32,
    name: &'a str,
    adjustments: &'a Adjustments,
    masks: &'a [PresetMask],
    geometry: Option<&'a PresetGeometry>,
}

/// `serializeProfileYaml`: gleiche Schluessel und Reihenfolge wie TS;
/// `lumenProfile` und `processVersion` als Ganzzahlen. Die Formatierung im
/// Detail ist die von serde-saphyr; Vertrag ist, dass yaml@2 dieselben Werte
/// zurueckliest (Gegenprobe im Exporter).
pub fn serialize_profile_yaml(p: &ProfileFile) -> String {
    let doc = ProfileDoc {
        lumen_profile: PROFILE_VERSION,
        name: &p.name,
        adjustments: &p.adjustments,
        masks: &p.masks,
        geometry: p.geometry.as_ref(),
    };
    // Lange Texte nicht als Block-Skalar (`>`), sondern einzeilig: Falten
    // ist fuer yaml@2 und Rust gleich lesbar, aber fehleranfaelliger.
    let opts = serde_saphyr::ser_options! {
        prefer_block_scalars: false,
    };
    // Kann nicht scheitern: nur Strukturen, Texte, Zahlen, bool und Listen.
    serde_saphyr::to_string_with_options(&doc, opts).expect("Profil-YAML serialisierbar")
}

// ----- Lesen: neutraler Baum -----

/// YAML-Wert nach YAML-1.2-Core-Aufloesung, so wie yaml@2 ihn als JS-Wert
/// liefert. Zahlen behalten ihre Art (Ganzzahl oder Kommazahl), damit die
/// typisierte Stufe `processVersion: 1.0` ablehnen kann.
#[derive(Debug, Clone, PartialEq)]
enum Node {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    // Nur waehrend des Aufbaus: Ganzzahl 0 an Byte-Offset/-Laenge.
    ZeroAt(u64, u64),
    Str(String),
    Seq(Vec<Node>),
    Map(Vec<(String, Node)>),
}

impl Node {
    /// JS-Zahlwert (`typeof x === "number"`).
    fn js_number(&self) -> Option<f64> {
        match *self {
            Node::Int(i) => Some(i as f64),
            Node::UInt(u) => Some(u as f64),
            Node::Float(f) => Some(f),
            Node::ZeroAt(..) => Some(0.0),
            _ => None,
        }
    }

    /// `obj[key]` mit JS-Zuweisungssemantik (der letzte gleiche Schluessel gilt).
    fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(entries) => entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// Fehler beim Aufbau des Baums; wird zu `InvalidYaml`.
#[derive(Debug)]
struct TreeError;

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ungueltiger YAML-Baum")
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(NodeVisitor)
    }
}

struct NodeVisitor;

impl<'de> Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("einen YAML-Wert")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Node, E> {
        Ok(Node::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Node, E> {
        Ok(Node::Int(v))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Node, E> {
        Ok(Node::UInt(v))
    }
    // Ausserhalb von 64 bit rechnet JS mit der naechsten Kommazahl.
    fn visit_i128<E>(self, v: i128) -> Result<Node, E> {
        Ok(i64::try_from(v).map_or(Node::Float(v as f64), Node::Int))
    }
    fn visit_u128<E>(self, v: u128) -> Result<Node, E> {
        Ok(u64::try_from(v).map_or(Node::Float(v as f64), Node::UInt))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Node, E> {
        Ok(Node::Float(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<Node, E> {
        Ok(Node::Str(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Node, E> {
        Ok(Node::Str(v))
    }
    fn visit_unit<E>(self) -> Result<Node, E> {
        Ok(Node::Null)
    }
    fn visit_none<E>(self) -> Result<Node, E> {
        Ok(Node::Null)
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Node, D::Error> {
        Node::deserialize(d)
    }
    fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<Node, D::Error> {
        Node::deserialize(d)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element::<Spanned<Node>>()? {
            items.push(mark_zero(item));
        }
        Ok(Node::Seq(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let mut entries = Vec::new();
        while let Some(key) = map.next_key::<Node>()? {
            let key = key_string(key).ok_or_else(|| de::Error::custom(TreeError))?;
            entries.push((key, mark_zero(map.next_value::<Spanned<Node>>()?)));
        }
        Ok(Node::Map(entries))
    }
}

/// Ganzzahl 0 mit Fundstelle: `-0` ist in YAML 1.2 Core eine Ganzzahl, JS
/// (yaml@2, `parseInt`) liest daraus aber -0. Ob ein Minus davor stand, klaert
/// `resolve_zeros` am Quelltext.
fn mark_zero(s: Spanned<Node>) -> Node {
    match s.value {
        Node::Int(0) | Node::UInt(0) => {
            let span = s.defined.span();
            match (span.byte_offset(), span.byte_len()) {
                (Some(off), Some(len)) => Node::ZeroAt(off, len),
                _ => Node::Int(0),
            }
        }
        other => other,
    }
}

/// Ersetzt `ZeroAt` durch -0.0 (Quelltext `-0`, `-00`, ...) oder 0.
fn resolve_zeros(node: &mut Node, text: &str) {
    match node {
        Node::ZeroAt(off, len) => {
            let src = usize::try_from(*off)
                .ok()
                .zip(usize::try_from(*len).ok())
                .and_then(|(o, l)| text.get(o..o.checked_add(l)?));
            let negative = src.is_some_and(|t| {
                t.strip_prefix('-')
                    .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b == b'0'))
            });
            *node = if negative {
                Node::Float(-0.0)
            } else {
                Node::Int(0)
            };
        }
        Node::Seq(items) => items.iter_mut().for_each(|n| resolve_zeros(n, text)),
        Node::Map(entries) => entries.iter_mut().for_each(|(_, n)| resolve_zeros(n, text)),
        _ => {}
    }
}

/// Schluessel als JS-Objekt-Schluessel (`String(key)`, null -> ""). Listen
/// und Objekte als Schluessel lehnt Rust ab (yaml@2 wuerde sie als Text
/// einsetzen); in Profil-Dateien kommen sie nicht vor.
fn key_string(key: Node) -> Option<String> {
    match key {
        Node::Str(s) => Some(s),
        Node::Null => Some(String::new()),
        Node::Bool(b) => Some(b.to_string()),
        Node::Int(i) => Some(i.to_string()),
        Node::UInt(u) => Some(u.to_string()),
        Node::Float(f) => Some(js::fmt_number(f)),
        Node::ZeroAt(..) => Some("0".to_owned()),
        Node::Seq(_) | Node::Map(_) => None,
    }
}

/// Parser-Optionen passend zu yaml@2 `parse()` (YAML 1.2 Core).
fn yaml_options() -> serde_saphyr::Options {
    serde_saphyr::options! {
        // yes/no/on/off bleiben Text.
        strict_booleans: true,
        // YAML 1.2 kennt keine Merge-Schluessel: `<<` ist ein normaler Schluessel.
        merge_keys: serde_saphyr::options::MergeKeyPolicy::AsOrdinary,
        duplicate_keys: serde_saphyr::options::DuplicateKeyPolicy::Error,
        // .nan/.inf als Zahl durchreichen; `Validate` meldet sie mit Feldpfad.
        non_finite_float_policy: serde_saphyr::options::NonFiniteFloatPolicy::PassThrough,
        // Alias-Bomben: yaml@2 bricht ab 100 Alias-Aufloesungen ab
        // (maxAliasCount); hier begrenzt die Zahl wiederholter Ereignisse.
        alias_limits: alias_limits(),
        with_snippet: false,
        budget: serde_saphyr::budget! {
            // Profil-Dateien sind hoechstens 6 Ebenen tief
            // (masks/[i]/mask/center/u); flach halten schont den Stack.
            max_depth: MAX_DEPTH,
        },
    }
}

fn alias_limits() -> serde_saphyr::options::AliasLimits {
    let mut l = serde_saphyr::options::AliasLimits::default();
    l.max_total_replayed_events = ALIAS_REPLAY_LIMIT;
    l
}

/// Groesste erlaubte Verschachtelung im YAML-Baum.
const MAX_DEPTH: usize = 16;

/// Obergrenze fuer durch Aliase wiederholte YAML-Ereignisse.
const ALIAS_REPLAY_LIMIT: usize = 10_000;

fn parse_tree(text: &str) -> Result<Node, ProfileYamlError> {
    // Leeres Dokument (auch nur Kommentare) ist in yaml@2 `null`.
    serde_saphyr::from_str_with_options::<Option<Node>>(text, yaml_options())
        .map(|n| {
            let mut n = n.unwrap_or(Node::Null);
            resolve_zeros(&mut n, text);
            n
        })
        .map_err(|_| ProfileYamlError::InvalidYaml)
}

// ----- Lesen: TS-Pruefungen -----

/// Leerraum im Sinne von JS `String.prototype.trim` (WhiteSpace und
/// LineTerminator). Anders als Rust `char::is_whitespace`: U+FEFF zaehlt,
/// U+0085 nicht.
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// Hoechstlaenge des Namens in Zeichen (Codepunkte). Grobe Schutzgrenze
/// gegen Riesen-Namen (Budget von serde-saphyr erlaubt 64 MiB); Pydantic
/// `PresetIn.name` begrenzt auf 80, der TS-Vektor `name_lang` (107 Zeichen)
/// muss aber lesbar bleiben (Review r1 CORE-3, Entscheidung offen).
pub const MAX_NAME_CHARS: usize = 1024;

/// Bidi-Steuerzeichen, Nullbreiten-Zeichen und private Nutzung (Review r2
/// CORE-4, Auswahl aus `lumen-plugin-manifest::text::is_invisible`): ein
/// Name damit erscheint gespiegelt oder unsichtbar. ZWNJ/ZWJ (U+200C/D)
/// und Variantenwahl (U+FE00..FE0F) bleiben erlaubt: Schriften und Emoji
/// brauchen sie.
fn name_zeichen_verboten(c: char) -> bool {
    matches!(c as u32,
        0x061C | 0x200B | 0x200E | 0x200F | 0x202A..=0x202E | 0x2060..=0x2064
        | 0x2066..=0x2069 | 0xFEFF | 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD)
}

/// Zeichen ohne eigene Glyphe, die erlaubt sind, aber allein keinen
/// sichtbaren Namen ergeben.
fn name_zeichen_unsichtbar(c: char) -> bool {
    is_js_space(c) || matches!(c as u32, 0x200C | 0x200D | 0xFE00..=0xFE0F)
}

/// Name hoechstens `MAX_NAME_CHARS` Zeichen, ohne C0-Steuerzeichen und DEL
/// (Zeilenumbruch, Tab, BEL ...). Strenger als TS (Review r1 CORE-3): TS
/// ueberliess das dem Backend. C1 (z. B. U+0085) bleibt wie im Vektor
/// `name_nel` erlaubt. Review r2 CORE-4 (Abweichung von TS): auch ohne
/// Bidi-/Nullbreiten-/Private-Use-Zeichen und mit mindestens einem
/// sichtbaren Zeichen.
fn name_erlaubt(s: &str) -> bool {
    s.chars().count() <= MAX_NAME_CHARS
        && !s
            .chars()
            .any(|c| c < ' ' || c == '\u{7f}' || name_zeichen_verboten(c))
        && !s.chars().all(name_zeichen_unsichtbar)
}

/// `parseProfileYaml`: TS-Pruefungen in TS-Reihenfolge, dann typisiert und
/// validiert (Anpassungen, Masken, Geometrie). Der Name wird nicht getrimmt.
pub fn parse_profile_yaml(text: &str) -> Result<ProfileFile, ProfileYamlError> {
    let root = parse_tree(text)?;
    // typeof raw !== "object" || raw === null: Listen gelten als Objekt und
    // scheitern erst an der Version.
    if !matches!(root, Node::Map(_) | Node::Seq(_)) {
        return Err(ProfileYamlError::NotAnObject);
    }
    if root.get("lumenProfile").and_then(Node::js_number) != Some(f64::from(PROFILE_VERSION)) {
        return Err(ProfileYamlError::UnsupportedVersion);
    }
    let name = match root.get("name") {
        Some(Node::Str(s)) if !s.chars().all(is_js_space) && name_erlaubt(s) => s.clone(),
        _ => return Err(ProfileYamlError::InvalidName),
    };
    let adjustments = match root.get("adjustments") {
        Some(a @ Node::Map(_)) => a,
        _ => return Err(ProfileYamlError::MissingAdjustments),
    };
    match adjustments.get("processVersion") {
        None | Some(Node::Null) => {}
        Some(v) if matches!(v.js_number(), Some(x) if x == 1.0 || x == 2.0) => {}
        Some(_) => return Err(ProfileYamlError::InvalidProcessVersion),
    }
    let masks = match root.get("masks") {
        None | Some(Node::Null) => None,
        Some(m @ Node::Seq(_)) => Some(m),
        Some(_) => return Err(ProfileYamlError::MasksNotAList),
    };
    let geometry = match root.get("geometry") {
        None | Some(Node::Null) => None,
        Some(g) => Some(g),
    };

    let adjustments: Adjustments =
        typed(adjustments, "", "adjustments").map_err(ProfileYamlError::InvalidAdjustments)?;
    adjustments
        .validate()
        .map_err(ProfileYamlError::InvalidAdjustments)?;
    let masks: Vec<PresetMask> = match masks {
        Some(m) => typed(m, "masks", "masks").map_err(ProfileYamlError::InvalidMasks)?,
        None => Vec::new(),
    };
    validate_masks(&masks).map_err(ProfileYamlError::InvalidMasks)?;
    let geometry: Option<PresetGeometry> = match geometry {
        Some(g) => {
            let g: PresetGeometry =
                typed(g, "", "geometry").map_err(ProfileYamlError::InvalidGeometry)?;
            g.validate().map_err(ProfileYamlError::InvalidGeometry)?;
            Some(g)
        }
        None => None,
    };
    Ok(ProfileFile {
        name,
        adjustments,
        masks,
        geometry,
    })
}

// ----- Lesen: typisiert aus dem Baum, mit deutschen Fehlern -----

/// Liest `T` aus `node`. Feldpfade: `prefix` davor (z. B. `masks`), ohne
/// Pfad der Abschnittsname `section`.
fn typed<'de, T: Deserialize<'de>>(
    node: &Node,
    prefix: &str,
    section: &str,
) -> Result<T, ValidationError> {
    T::deserialize(NodeDe(node)).map_err(|e| {
        let mut field = prefix.to_owned();
        for seg in e.path.iter().rev() {
            match seg {
                Seg::Key(k) if field.is_empty() => field.push_str(k),
                Seg::Key(k) => {
                    field.push('.');
                    field.push_str(k);
                }
                Seg::Index(i) => field.push_str(&format!("[{i}]")),
            }
        }
        if field.is_empty() {
            field = section.to_owned();
        }
        ValidationError::Format {
            field,
            message: e.message,
        }
    })
}

#[derive(Debug)]
enum Seg {
    Key(String),
    Index(usize),
}

/// Fehler der typisierten Stufe. `path` von innen nach aussen: jede Ebene
/// haengt beim Hochreichen ihren Schluessel bzw. Index an.
#[derive(Debug)]
struct DeErr {
    path: Vec<Seg>,
    message: String,
}

impl DeErr {
    fn new(message: String) -> Self {
        Self {
            path: Vec::new(),
            message,
        }
    }

    fn at_field(field: &str, message: &str) -> Self {
        Self {
            path: vec![Seg::Key(field.to_owned())],
            message: message.to_owned(),
        }
    }

    fn within(mut self, seg: Seg) -> Self {
        self.path.push(seg);
        self
    }
}

impl fmt::Display for DeErr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DeErr {}

/// Gefundener Wert auf Deutsch (fuer "falscher Typ").
fn describe(u: &Unexpected<'_>) -> String {
    match *u {
        Unexpected::Bool(b) => format!("Wahrheitswert {b}"),
        Unexpected::Unsigned(n) => format!("Zahl {n}"),
        Unexpected::Signed(n) => format!("Zahl {n}"),
        Unexpected::Float(x) => format!("Kommazahl {x:?}"),
        Unexpected::Char(c) => format!("Text „{c}“"),
        Unexpected::Str(s) => format!("Text „{s}“"),
        Unexpected::Unit | Unexpected::Option => "leerer Wert".to_owned(),
        Unexpected::Seq => "Liste".to_owned(),
        Unexpected::Map => "Objekt".to_owned(),
        _ => "unerwarteter Wert".to_owned(),
    }
}

impl de::Error for DeErr {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::new(msg.to_string())
    }

    fn invalid_type(unexp: Unexpected<'_>, _exp: &dyn Expected) -> Self {
        Self::new(format!("Wert hat den falschen Typ ({}).", describe(&unexp)))
    }

    fn invalid_value(unexp: Unexpected<'_>, _exp: &dyn Expected) -> Self {
        Self::new(format!("Wert ist ungültig ({}).", describe(&unexp)))
    }

    fn invalid_length(len: usize, _exp: &dyn Expected) -> Self {
        Self::new(format!("Falsche Anzahl Einträge ({len})."))
    }

    fn unknown_variant(variant: &str, expected: &'static [&'static str]) -> Self {
        Self::new(format!(
            "Wert „{variant}“ ist nicht erlaubt (erlaubt: {}).",
            expected.join(", ")
        ))
    }

    fn unknown_field(field: &str, _expected: &'static [&'static str]) -> Self {
        Self::at_field(field, "Feld ist unbekannt.")
    }

    fn missing_field(field: &'static str) -> Self {
        Self::at_field(field, "Pflichtfeld fehlt.")
    }

    fn duplicate_field(field: &'static str) -> Self {
        Self::at_field(field, "Feld kommt doppelt vor.")
    }
}

/// serde-Deserializer ueber einem `Node`.
struct NodeDe<'a>(&'a Node);

impl<'de> Deserializer<'de> for NodeDe<'_> {
    type Error = DeErr;

    fn deserialize_any<V: Visitor<'de>>(self, v: V) -> Result<V::Value, DeErr> {
        match self.0 {
            Node::Null => v.visit_unit(),
            Node::Bool(b) => v.visit_bool(*b),
            Node::Int(i) => v.visit_i64(*i),
            Node::UInt(u) => v.visit_u64(*u),
            Node::Float(f) => v.visit_f64(*f),
            Node::ZeroAt(..) => v.visit_u64(0),
            Node::Str(s) => v.visit_str(s),
            Node::Seq(items) => v.visit_seq(SeqDe {
                items: items.iter(),
                index: 0,
            }),
            Node::Map(entries) => v.visit_map(MapDe {
                entries: entries.iter(),
                value: None,
            }),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, v: V) -> Result<V::Value, DeErr> {
        match self.0 {
            Node::Null => v.visit_none(),
            _ => v.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        v: V,
    ) -> Result<V::Value, DeErr> {
        v.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        v: V,
    ) -> Result<V::Value, DeErr> {
        match self.0 {
            Node::Str(s) => v.visit_enum(s.as_str().into_deserializer()),
            _ => self.deserialize_any(v),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
        identifier ignored_any
    }
}

struct SeqDe<'a> {
    items: std::slice::Iter<'a, Node>,
    index: usize,
}

impl<'de> SeqAccess<'de> for SeqDe<'_> {
    type Error = DeErr;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, DeErr> {
        let Some(item) = self.items.next() else {
            return Ok(None);
        };
        let i = self.index;
        self.index += 1;
        seed.deserialize(NodeDe(item))
            .map(Some)
            .map_err(|e| e.within(Seg::Index(i)))
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.items.len())
    }
}

struct MapDe<'a> {
    entries: std::slice::Iter<'a, (String, Node)>,
    value: Option<&'a (String, Node)>,
}

impl<'de> MapAccess<'de> for MapDe<'_> {
    type Error = DeErr;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, DeErr> {
        let Some(entry) = self.entries.next() else {
            return Ok(None);
        };
        self.value = Some(entry);
        seed.deserialize(entry.0.as_str().into_deserializer())
            .map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, DeErr> {
        let Some((key, value)) = self.value.take() else {
            return Err(DeErr::new("Wert ohne Schlüssel.".to_owned()));
        };
        seed.deserialize(NodeDe(value))
            .map_err(|e| e.within(Seg::Key(key.clone())))
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.entries.len())
    }
}

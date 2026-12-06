//! Natuerliche Sortierung von Dateinamen (N3-Blaettern, Spec N6 A9/A49) und
//! der daraus abgeleitete Sortierschluessel `name_key` der Katalog-Spalte
//! `images.name_key`: `natural_key(a).cmp(&natural_key(b))` ist genau
//! `natural_cmp(a, b)`, darum sortiert SQLite per `ORDER BY name_key` (binaer)
//! wie das Blaettern.

use std::cmp::Ordering;

/// Ein Stueck eines Namens: Ziffernfolge oder ein einzelnes Zeichen.
enum Stueck<'a> {
    Zahl(&'a str),
    Zeichen(char),
}

fn stuecke(s: &str) -> impl Iterator<Item = Stueck<'_>> {
    let mut rest = s;
    std::iter::from_fn(move || {
        let c = rest.chars().next()?;
        if c.is_ascii_digit() {
            let n = rest
                .find(|ch: char| !ch.is_ascii_digit())
                .unwrap_or(rest.len());
            let (zahl, r) = rest.split_at(n);
            rest = r;
            Some(Stueck::Zahl(zahl))
        } else {
            rest = &rest[c.len_utf8()..];
            Some(Stueck::Zeichen(c))
        }
    })
}

/// Ziffernfolgen numerisch: ohne fuehrende Nullen erst nach Laenge, dann
/// lexikografisch (beliebig lange Zahlen ohne Ueberlauf).
fn zahl_cmp(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn zeichen_cmp(a: char, b: char) -> Ordering {
    a.to_lowercase().cmp(b.to_lowercase())
}

/// Natuerliche Sortierung: Gross/Klein egal, Ziffernfolgen numerisch
/// (`DSC_2` vor `DSC_10`), Gleichstand nach den Bytes des Namens.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = stuecke(a);
    let mut ib = stuecke(b);
    loop {
        let o = match (ia.next(), ib.next()) {
            (None, None) => break,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(Stueck::Zahl(x)), Some(Stueck::Zahl(y))) => zahl_cmp(x, y),
            (Some(Stueck::Zahl(_)), Some(Stueck::Zeichen(_))) => Ordering::Less,
            (Some(Stueck::Zeichen(_)), Some(Stueck::Zahl(_))) => Ordering::Greater,
            (Some(Stueck::Zeichen(x)), Some(Stueck::Zeichen(y))) => zeichen_cmp(x, y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    a.as_bytes().cmp(b.as_bytes())
}

/// Markierung einer Ziffernfolge im Schluessel.
const ZAHL: u8 = 0x01;
/// Markierung eines Zeichens im Schluessel.
const ZEICHEN: u8 = 0x02;
/// Maske fuer Bytes 0x01..=0x03 innerhalb eines Zeichens.
const MASKE: u8 = 0x03;
/// Ende der Stuecke; danach folgen die Originalbytes (Gleichstand).
const ENDE: u8 = 0x00;

/// Sortierschluessel mit derselben Ordnung wie `natural_cmp` (Bytevergleich).
///
/// Je Stueck: Zahl = `0x01`, `u32` big-endian Laenge der Ziffern ohne
/// fuehrende Nullen, die Ziffern; Zeichen = `0x02`, dann die UTF-8-Bytes von
/// `c.to_lowercase()`, Bytes `0x01`/`0x02`/`0x03` als `0x03 0x00`/`0x03 0x01`/
/// `0x03 0x02`. Nach dem letzten Stueck `0x00`, dann die UTF-8-Bytes des
/// Originalnamens.
pub fn natural_key(s: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(2 * s.len() + 1);
    let mut buf = [0u8; 4];
    for st in stuecke(s) {
        match st {
            Stueck::Zahl(z) => {
                let z = z.trim_start_matches('0');
                key.push(ZAHL);
                // Laenge > u32::MAX ist bei Dateinamen ausgeschlossen.
                key.extend_from_slice(&u32::try_from(z.len()).unwrap_or(u32::MAX).to_be_bytes());
                key.extend_from_slice(z.as_bytes());
            }
            Stueck::Zeichen(c) => {
                key.push(ZEICHEN);
                for l in c.to_lowercase() {
                    for &b in l.encode_utf8(&mut buf).as_bytes() {
                        if (ZAHL..=MASKE).contains(&b) {
                            key.push(MASKE);
                            key.push(b - 1);
                        } else {
                            key.push(b);
                        }
                    }
                }
            }
        }
    }
    key.push(ENDE);
    key.extend_from_slice(s.as_bytes());
    key
}

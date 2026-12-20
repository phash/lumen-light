//! `releases.json` (N10): gleiche Regeln wie `parseReleases` in `frontend/src/download/releases.ts`
//! (der TS-Parser ist die Vorlage, Vektoren unter `schemas/fixtures/releases/`).
//!
//! Die Pruefung laeuft feldgenau ueber `serde_json::Value`: ein einziger Verstoss macht die ganze
//! Datei ungueltig, Eintraege mit unbekannter Plattform werden uebersprungen (muessen aber
//! wohlgeformt sein), mindestens eine bekannte Plattform ist Pflicht.

use semver::Version;
use serde_json::Value;

/// Groesste akzeptierte Dateigroesse von `releases.json`.
pub const RELEASES_LIMIT: u64 = 64 * 1024;

/// Groesste ganze Zahl, die JavaScript exakt darstellt (`Number.MAX_SAFE_INTEGER`).
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// Bekannte Plattformen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Windows,
}

/// Ein Installer-Eintrag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseFile {
    pub platform: Platform,
    pub kind: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// Geprueftes Ergebnis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Releases {
    pub version: Version,
    pub date: String,
    pub files: Vec<ReleaseFile>,
}

/// Ist `candidate` neuer als `own`? Eine Vorabversion zaehlt nur, wenn auch `own` eine ist.
pub fn is_newer(candidate: &Version, own: &Version) -> bool {
    if !candidate.pre.is_empty() && own.pre.is_empty() {
        return false;
    }
    candidate > own
}

/// Prueft die Bytes von `releases.json`. `None` bei jedem Verstoss (auch ueber [`RELEASES_LIMIT`]).
pub fn parse_releases(bytes: &[u8]) -> Option<Releases> {
    if bytes.len() as u64 > RELEASES_LIMIT {
        return None;
    }
    let json: Value = serde_json::from_slice(bytes).ok()?;
    let obj = json.as_object()?;
    let version_text = obj.get("version")?.as_str()?;
    if !version_re(version_text) {
        return None;
    }
    let version = Version::parse(version_text).ok()?;
    let date = obj.get("date")?.as_str()?;
    if !valid_date(date) {
        return None;
    }
    let mut files = Vec::new();
    for f in obj.get("files")?.as_array()? {
        if let Some(file) = parse_file(f, version_text)? {
            files.push(file);
        }
    }
    if files.is_empty() {
        return None;
    }
    Some(Releases {
        version,
        date: date.to_owned(),
        files,
    })
}

/// `Some(Some(f))` = bekannt, `Some(None)` = wohlgeformt, aber unbekannte Plattform, `None` = ungueltig.
fn parse_file(v: &Value, version: &str) -> Option<Option<ReleaseFile>> {
    let o = v.as_object()?;
    let platform = o.get("platform")?.as_str()?;
    let kind = o.get("kind")?.as_str()?;
    let name = o.get("name")?.as_str()?;
    let size = o.get("size")?;
    let sha256 = o.get("sha256")?.as_str()?;
    if !kind_re(kind) || !name_re(name) || name.contains("..") {
        return None;
    }
    if !has_version_segment(name, version) {
        return None;
    }
    let size = safe_size(size)?;
    if !sha_re(sha256) {
        return None;
    }
    let platform = match platform {
        "linux" => Platform::Linux,
        "windows" => Platform::Windows,
        _ => return Some(None),
    };
    Some(Some(ReleaseFile {
        platform,
        kind: kind.to_owned(),
        name: name.to_owned(),
        size,
        sha256: sha256.to_owned(),
    }))
}

/// Wie `Number.isSafeInteger(size) && size >= 0` (auch `1e3` und `-0` zaehlen als Zahl).
fn safe_size(v: &Value) -> Option<u64> {
    let n = v.as_number()?;
    if let Some(u) = n.as_u64() {
        return (u <= MAX_SAFE_INTEGER).then_some(u);
    }
    if n.as_i64().is_some() {
        return None; // negativ
    }
    let f = n.as_f64()?;
    if f.fract() != 0.0 || f < 0.0 || f > MAX_SAFE_INTEGER as f64 {
        return None;
    }
    Some(f as u64)
}

/// `^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$`
fn version_re(s: &str) -> bool {
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (s, None),
    };
    let mut parts = core.split('.');
    for _ in 0..3 {
        match parts.next() {
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {}
            _ => return false,
        }
    }
    if parts.next().is_some() {
        return false;
    }
    pre.is_none_or(|p| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    })
}

/// `^\d{4}-\d{2}-\d{2}$` und ein echtes Kalenderdatum.
fn valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    if !b
        .iter()
        .enumerate()
        .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return false;
    }
    let num = |r: std::ops::Range<usize>| s[r].parse::<u32>().ok();
    let (Some(y), Some(m), Some(d)) = (num(0..4), num(5..7), num(8..10)) else {
        return false;
    };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&d)
}

/// `^[a-z0-9-]{1,32}$`
fn kind_re(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `^[A-Za-z0-9][A-Za-z0-9._+-]{0,199}$`
fn name_re(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=200).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'))
}

/// `^[0-9a-f]{64}$`
fn sha_re(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Version als eigenes Segment: davor Start, `-` oder `_`; danach Ende, `-`, `_` oder `.<Buchstabe>`.
fn has_version_segment(name: &str, version: &str) -> bool {
    let n = name.as_bytes();
    let v = version.as_bytes();
    if v.len() > n.len() {
        return false;
    }
    (0..=n.len() - v.len()).any(|i| {
        if &n[i..i + v.len()] != v {
            return false;
        }
        let before = i == 0 || matches!(n[i - 1], b'-' | b'_');
        let j = i + v.len();
        let after = j == n.len()
            || matches!(n[j], b'-' | b'_')
            || (n[j] == b'.' && n.get(j + 1).is_some_and(u8::is_ascii_alphabetic));
        before && after
    })
}

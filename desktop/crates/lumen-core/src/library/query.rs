//! Referenz-Abfrage der Bibliothek (Spec N6 „Abfrage-Semantik (SQL, gleich
//! der Web-API)“): Filter und Sortierung wie `GET /images`
//! (`backend/app/routers/images.py`), rein und ohne SQL. Der Katalog
//! (`lumen-catalog::query`) fuehrt dieselbe Semantik als SQL aus; ein Test
//! vergleicht beide auf erzeugten Daten.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::filter::{ColorLabelFilter, FlagFilter, ImageSort, LibraryFilter};
use super::meta::{ColorLabel, ImageFlag, ImageMeta};
use super::sharpness::SharpnessState;

/// Die Felder einer Katalogzeile, die Filter und Sortierung lesen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryRow {
    pub id: i64,
    pub meta: ImageMeta,
    /// Aufnahmedatum, sonst mtime (A8).
    pub sort_time: i64,
    /// `natural_key(file_name)` (A49).
    pub name_key: Vec<u8>,
    /// N11: `sharpness_state` des gespeicherten Urteils.
    pub sharpness: SharpnessState,
}

fn label_passt(label: Option<ColorLabel>, f: ColorLabelFilter) -> bool {
    match (f, label) {
        (ColorLabelFilter::None, l) => l.is_none(),
        (_, None) => false,
        (ColorLabelFilter::Red, Some(l)) => l == ColorLabel::Red,
        (ColorLabelFilter::Yellow, Some(l)) => l == ColorLabel::Yellow,
        (ColorLabelFilter::Green, Some(l)) => l == ColorLabel::Green,
        (ColorLabelFilter::Blue, Some(l)) => l == ColorLabel::Blue,
        (ColorLabelFilter::Purple, Some(l)) => l == ColorLabel::Purple,
    }
}

/// Filter untereinander UND: `minRating` nur > 0 (`rating >= min`), Farben
/// ODER „ohne Label“, Markierung ≠ Alle exakt, Schaerfe ≠ Alle exakt
/// (`Unknown` passt nur zu Alle).
pub fn matches(r: &QueryRow, f: &LibraryFilter) -> bool {
    if f.min_rating > 0 && r.meta.rating < f.min_rating {
        return false;
    }
    if !f.color_labels.is_empty()
        && !f
            .color_labels
            .iter()
            .any(|&l| label_passt(r.meta.color_label, l))
    {
        return false;
    }
    if !f.sharpness.matches(r.sharpness) {
        return false;
    }
    match f.flag {
        FlagFilter::All => true,
        FlagFilter::Pick => r.meta.flag == ImageFlag::Pick,
        FlagFilter::None => r.meta.flag == ImageFlag::None,
        FlagFilter::Reject => r.meta.flag == ImageFlag::Reject,
    }
}

/// Sortierung laut Spec-Tabelle, immer `id` aufsteigend als letzter Tiebreak.
pub fn compare(a: &QueryRow, b: &QueryRow, sort: ImageSort) -> Ordering {
    let o = match sort {
        ImageSort::CreatedDesc => b.sort_time.cmp(&a.sort_time),
        ImageSort::CreatedAsc => a.sort_time.cmp(&b.sort_time),
        ImageSort::RatingDesc => b
            .meta
            .rating
            .cmp(&a.meta.rating)
            .then_with(|| b.sort_time.cmp(&a.sort_time)),
        ImageSort::NameAsc => a.name_key.cmp(&b.name_key),
    };
    o.then_with(|| a.id.cmp(&b.id))
}

/// Sticky-IDs, die in `fresh` fehlen, kommen hinter das naechste vorangehende
/// Element aus `previous`, das auch in `fresh` steht (ohne solches an den
/// Anfang); mehrere hinter demselben Anker in ihrer alten Reihenfolge.
/// Sticky-IDs in `fresh` bleiben, wo sie sind; Sticky-IDs, die weder in
/// `fresh` noch in `previous` stehen, haben keine Stelle und fallen weg.
pub fn merge_sticky(fresh: &[i64], previous: &[i64], sticky: &HashSet<i64>) -> Vec<i64> {
    if sticky.is_empty() {
        return fresh.to_vec();
    }
    let in_fresh: HashSet<i64> = fresh.iter().copied().collect();
    let mut am_anfang = Vec::new();
    let mut hinter: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut anker: Option<i64> = None;
    let mut gesehen = HashSet::new();
    for &id in previous {
        if in_fresh.contains(&id) {
            anker = Some(id);
        } else if sticky.contains(&id) && gesehen.insert(id) {
            match anker {
                Some(a) => hinter.entry(a).or_default().push(id),
                None => am_anfang.push(id),
            }
        }
    }
    let mut out = Vec::with_capacity(fresh.len() + gesehen.len());
    out.extend(am_anfang);
    for &id in fresh {
        out.push(id);
        if let Some(v) = hinter.remove(&id) {
            out.extend(v);
        }
    }
    out
}

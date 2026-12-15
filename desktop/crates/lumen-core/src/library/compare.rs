//! Vergleich (N7): das Bildpaar aus der Auswahl (`Library.tsx:327-331`).

use crate::library::selection::Selection;

/// Die ausgewaehlten Bilder in Anzeige-Reihenfolge (`result_ids`), nur bei
/// genau zwei; ausgewaehlte Bilder ausserhalb des Ergebnisses zaehlen nicht.
pub fn compare_pair(result_ids: &[i64], selected: &Selection) -> Option<(i64, i64)> {
    let mut it = result_ids.iter().filter(|&&id| selected.contains(id));
    let a = *it.next()?;
    let b = *it.next()?;
    if it.next().is_some() {
        return None;
    }
    Some((a, b))
}

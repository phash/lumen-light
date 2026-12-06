//! Scroll-Anker bei Neuabfrage (Spec N6 „Raster“, A60): kommt eine neue
//! ID-Liste (Import, Watcher, geaenderte Sortierzeit), bleibt das Ankerbild
//! an derselben Bildschirmposition. Reine Funktion, die App waehlt den Anker
//! (aktive Kachel, wenn sichtbar, sonst die erste sichtbare).

use std::collections::HashSet;

use lumen_catalog::ImageId;

/// Neue Scroll-Position fuer `new_ids`, damit `anchor` auf derselben
/// Bildschirmposition bleibt wie in `old_ids` bei `old_scroll`. `row_h` =
/// Zeilenabstand (Kachelhoehe plus Luecke), `cols` ≥ 1 (0 zaehlt wie 1).
/// Faellt der Anker heraus, gilt die naechste noch vorhandene Kachel der
/// alten Liste (erst dahinter, dann davor); ohne Anker in der alten Liste
/// oder ohne Ueberlebende bleibt `old_scroll`. Nie negativ.
pub fn anchor_offset(
    old_ids: &[ImageId],
    new_ids: &[ImageId],
    anchor: ImageId,
    cols: usize,
    row_h: f32,
    old_scroll: f32,
) -> f32 {
    let cols = cols.max(1);
    let Some(i_alt) = old_ids.iter().position(|i| *i == anchor) else {
        return old_scroll.max(0.0);
    };
    let neu: HashSet<ImageId> = new_ids.iter().copied().collect();
    // Naechste noch vorhandene Kachel der alten Liste (Anker selbst zuerst).
    let ersatz = old_ids[i_alt..]
        .iter()
        .chain(old_ids[..i_alt].iter().rev())
        .find(|i| neu.contains(i));
    let Some(ersatz) = ersatz else {
        return old_scroll.max(0.0);
    };
    let Some(i_neu) = new_ids.iter().position(|i| i == ersatz) else {
        return old_scroll.max(0.0);
    };
    let zeile = |i: usize| (i / cols) as f32 * row_h;
    // Bildschirmposition des Ankers bleibt gleich.
    let auf_schirm = zeile(i_alt) - old_scroll;
    let s = zeile(i_neu) - auf_schirm;
    if s.is_finite() { s.max(0.0) } else { 0.0 }
}

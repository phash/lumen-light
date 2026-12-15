//! N7 `library::compare`: Vergleichspaar = genau zwei ausgewaehlte Bilder in
//! Anzeige-Reihenfolge (`Library.tsx:327-331`).

use lumen_core::library::compare::compare_pair;
use lumen_core::library::selection::Selection;

#[test]
fn anzeige_statt_klick_reihenfolge() {
    let ids = [1, 2, 3, 4];
    let mut sel = Selection::default();
    sel.toggle(4);
    sel.toggle(2);
    assert_eq!(compare_pair(&ids, &sel), Some((2, 4)));
    // Andere Anzeige-Reihenfolge -> anderes Paar.
    assert_eq!(compare_pair(&[4, 3, 2, 1], &sel), Some((4, 2)));
}

#[test]
fn null_eins_drei_none() {
    let ids = [1, 2, 3, 4];
    let mut sel = Selection::default();
    assert_eq!(compare_pair(&ids, &sel), None);
    sel.toggle(1);
    assert_eq!(compare_pair(&ids, &sel), None);
    sel.toggle(2);
    sel.toggle(3);
    assert_eq!(compare_pair(&ids, &sel), None);
    // Ausgewaehlt, aber nicht mehr im Ergebnis: zaehlt nicht.
    let mut sel = Selection::default();
    sel.toggle(2);
    sel.toggle(9);
    assert_eq!(compare_pair(&ids, &sel), None);
}

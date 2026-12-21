//! Referenz-Abfrage der Bibliothek (Plan N6 Task 3, Spec „Abfrage-Semantik“):
//! Filter wie `GET /images` im Web, Sortierung mit `id` als letztem Tiebreak,
//! Sticky-IDs an ihrer alten Stelle.

use std::cmp::Ordering;
use std::collections::HashSet;

use lumen_core::library::filter::{ColorLabelFilter, FlagFilter, ImageSort, LibraryFilter};
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMeta};
use lumen_core::library::query::{QueryRow, compare, matches, merge_sticky};
use lumen_core::library::sharpness::{
    SHARPNESS_VERDICT_VERSION, SharpnessFilter, SharpnessRecord, SharpnessState, SharpnessVerdict,
    sharpness_state,
};
use lumen_core::util::natural::natural_key;

fn row(id: i64, rating: u8, label: Option<ColorLabel>, flag: ImageFlag) -> QueryRow {
    QueryRow {
        id,
        meta: ImageMeta {
            rating,
            color_label: label,
            flag,
        },
        sort_time: 0,
        name_key: natural_key(&format!("DSC_{id}.NEF")),
        sharpness: SharpnessState::Unchecked,
    }
}

fn filter(min_rating: u8, labels: &[ColorLabelFilter], flag: FlagFilter) -> LibraryFilter {
    LibraryFilter {
        min_rating,
        color_labels: labels.to_vec(),
        flag,
        sort: ImageSort::CreatedDesc,
        sharpness: SharpnessFilter::All,
    }
}

#[test]
fn min_rating_null_ist_kein_filter() {
    let f = filter(0, &[], FlagFilter::All);
    for r in 0..=5 {
        assert!(matches(&row(1, r, None, ImageFlag::None), &f));
    }
    let f = filter(3, &[], FlagFilter::All);
    assert!(!matches(&row(1, 2, None, ImageFlag::None), &f));
    assert!(matches(&row(1, 3, None, ImageFlag::None), &f));
    assert!(matches(&row(1, 5, None, ImageFlag::None), &f));
}

#[test]
fn label_rot_oder_ohne() {
    let f = filter(
        0,
        &[ColorLabelFilter::Red, ColorLabelFilter::None],
        FlagFilter::All,
    );
    assert!(matches(
        &row(1, 0, Some(ColorLabel::Red), ImageFlag::None),
        &f
    ));
    assert!(matches(&row(1, 0, None, ImageFlag::None), &f));
    assert!(!matches(
        &row(1, 0, Some(ColorLabel::Blue), ImageFlag::None),
        &f
    ));
    // Nur Farben: ohne Label faellt weg.
    let f = filter(0, &[ColorLabelFilter::Blue], FlagFilter::All);
    assert!(!matches(&row(1, 0, None, ImageFlag::None), &f));
    assert!(matches(
        &row(1, 0, Some(ColorLabel::Blue), ImageFlag::None),
        &f
    ));
    // Nur „ohne“.
    let f = filter(0, &[ColorLabelFilter::None], FlagFilter::All);
    assert!(matches(&row(1, 0, None, ImageFlag::None), &f));
    assert!(!matches(
        &row(1, 0, Some(ColorLabel::Purple), ImageFlag::None),
        &f
    ));
    // Filter untereinander UND.
    let f = filter(2, &[ColorLabelFilter::Red], FlagFilter::Pick);
    assert!(matches(
        &row(1, 2, Some(ColorLabel::Red), ImageFlag::Pick),
        &f
    ));
    assert!(!matches(
        &row(1, 1, Some(ColorLabel::Red), ImageFlag::Pick),
        &f
    ));
    assert!(!matches(
        &row(1, 2, Some(ColorLabel::Red), ImageFlag::None),
        &f
    ));
}

#[test]
fn flag_filter() {
    let fl = [ImageFlag::None, ImageFlag::Pick, ImageFlag::Reject];
    for img in fl {
        assert!(matches(
            &row(1, 0, None, img),
            &filter(0, &[], FlagFilter::All)
        ));
        assert_eq!(
            matches(&row(1, 0, None, img), &filter(0, &[], FlagFilter::Pick)),
            img == ImageFlag::Pick
        );
        assert_eq!(
            matches(&row(1, 0, None, img), &filter(0, &[], FlagFilter::None)),
            img == ImageFlag::None
        );
        assert_eq!(
            matches(&row(1, 0, None, img), &filter(0, &[], FlagFilter::Reject)),
            img == ImageFlag::Reject
        );
    }
}

fn sortiert(rows: &[QueryRow], sort: ImageSort) -> Vec<i64> {
    let mut v = rows.to_vec();
    v.sort_by(|a, b| compare(a, b, sort));
    v.iter().map(|r| r.id).collect()
}

#[test]
fn sortierungen_mit_tiebreak() {
    let mk = |id: i64, t: i64, rating: u8, name: &str| QueryRow {
        id,
        meta: ImageMeta {
            rating,
            ..ImageMeta::default()
        },
        sort_time: t,
        name_key: natural_key(name),
        sharpness: SharpnessState::Unchecked,
    };
    let rows = [
        mk(5, 100, 3, "b"),
        mk(2, 100, 3, "b"),
        mk(9, 200, 1, "DSC_10"),
        mk(1, 50, 3, "dsc_2"),
        mk(7, 200, 5, "a"),
    ];
    assert_eq!(sortiert(&rows, ImageSort::CreatedDesc), [7, 9, 2, 5, 1]);
    assert_eq!(sortiert(&rows, ImageSort::CreatedAsc), [1, 2, 5, 7, 9]);
    assert_eq!(sortiert(&rows, ImageSort::RatingDesc), [7, 2, 5, 1, 9]);
    assert_eq!(sortiert(&rows, ImageSort::NameAsc), [7, 2, 5, 1, 9]);
    // Voller Gleichstand: id aufsteigend in allen vier Sortierungen.
    let a = mk(3, 1, 1, "x");
    let b = mk(4, 1, 1, "x");
    for s in ImageSort::ALL {
        assert_eq!(compare(&a, &b, s), Ordering::Less, "{s:?}");
        assert_eq!(compare(&b, &a, s), Ordering::Greater, "{s:?}");
        assert_eq!(compare(&a, &a, s), Ordering::Equal, "{s:?}");
    }
}

fn set(ids: &[i64]) -> HashSet<i64> {
    ids.iter().copied().collect()
}

#[test]
fn sticky_bleibt_an_stelle() {
    assert_eq!(
        merge_sticky(&[1, 3, 4], &[1, 2, 3, 4], &set(&[2])),
        [1, 2, 3, 4]
    );
    // Am Anfang: kein vorangehendes gemeinsames Element.
    assert_eq!(merge_sticky(&[1, 3], &[2, 1, 3], &set(&[2])), [2, 1, 3]);
    // Am Ende.
    assert_eq!(merge_sticky(&[1, 3], &[1, 3, 2], &set(&[2])), [1, 3, 2]);
    // Mehrere hintereinander behalten ihre Reihenfolge.
    assert_eq!(
        merge_sticky(&[1, 4], &[1, 2, 3, 4, 5], &set(&[3, 2, 5])),
        [1, 2, 3, 4, 5]
    );
    // Sticky schon in fresh: bleibt, wo fresh es hat (keine Duplikate).
    assert_eq!(merge_sticky(&[3, 1, 2], &[1, 2, 3], &set(&[2])), [3, 1, 2]);
    // Anker hinter neuen Elementen von fresh.
    assert_eq!(
        merge_sticky(&[9, 1, 3], &[1, 2, 3], &set(&[2])),
        [9, 1, 2, 3]
    );
    // Sticky ohne alte Stelle und nicht in fresh: faellt weg.
    assert_eq!(merge_sticky(&[1, 3], &[1, 3], &set(&[8])), [1, 3]);
    // Ohne Sticky = fresh.
    assert_eq!(merge_sticky(&[4, 1], &[1, 2, 4], &set(&[])), [4, 1]);
}

fn mit_schaerfe(id: i64, s: SharpnessState) -> QueryRow {
    QueryRow {
        sharpness: s,
        ..row(id, 0, None, ImageFlag::None)
    }
}

#[test]
fn schaerfe_filter() {
    let rows = [
        mit_schaerfe(1, SharpnessState::Unchecked),
        mit_schaerfe(2, SharpnessState::Sharp),
        mit_schaerfe(3, SharpnessState::Unsharp),
        mit_schaerfe(4, SharpnessState::Unknown),
    ];
    let treffer = |sf: SharpnessFilter| -> Vec<i64> {
        let f = LibraryFilter {
            sharpness: sf,
            ..LibraryFilter::default()
        };
        rows.iter()
            .filter(|r| matches(r, &f))
            .map(|r| r.id)
            .collect()
    };
    assert_eq!(treffer(SharpnessFilter::All), vec![1, 2, 3, 4]);
    assert_eq!(treffer(SharpnessFilter::Sharp), vec![2]);
    // Nicht beurteilbar ist nie „unscharf“ (Aussortieren trifft es nie)
    // und nie „ungeprueft“ (es wurde gemessen).
    assert_eq!(treffer(SharpnessFilter::Unsharp), vec![3]);
    assert_eq!(treffer(SharpnessFilter::Unchecked), vec![1]);
    // UND mit den anderen Filtern.
    let f = LibraryFilter {
        min_rating: 1,
        sharpness: SharpnessFilter::Sharp,
        ..LibraryFilter::default()
    };
    assert!(!matches(&rows[1], &f));
}

fn urteil(verdict: SharpnessVerdict, sha256: Option<[u8; 32]>) -> SharpnessRecord {
    SharpnessRecord {
        verdict,
        version: SHARPNESS_VERDICT_VERSION,
        size: 1000,
        mtime_ns: 50,
        sha256,
    }
}

#[test]
fn schaerfe_zustand_gueltigkeit() {
    let h1 = Some([1u8; 32]);
    let h2 = Some([2u8; 32]);
    // Kein Urteil.
    assert_eq!(
        sharpness_state(None, 1000, 50, h1),
        SharpnessState::Unchecked
    );
    // Gueltig ohne Hash: Groesse + mtime gleich; die drei Urteile.
    for (v, s) in [
        (SharpnessVerdict::Sharp, SharpnessState::Sharp),
        (SharpnessVerdict::Unsharp, SharpnessState::Unsharp),
        (SharpnessVerdict::Unknown, SharpnessState::Unknown),
    ] {
        assert_eq!(sharpness_state(Some(&urteil(v, None)), 1000, 50, None), s);
    }
    let scharf = urteil(SharpnessVerdict::Sharp, None);
    // Andere Messversion: veraltet.
    let alt = SharpnessRecord {
        version: SHARPNESS_VERDICT_VERSION + 1,
        ..scharf
    };
    assert_eq!(
        sharpness_state(Some(&alt), 1000, 50, None),
        SharpnessState::Unchecked
    );
    // Ohne Hash: Groesse oder mtime anders = Datei geaendert.
    assert_eq!(
        sharpness_state(Some(&scharf), 1001, 50, None),
        SharpnessState::Unchecked
    );
    assert_eq!(
        sharpness_state(Some(&scharf), 1000, 51, None),
        SharpnessState::Unchecked
    );
    // Nur eine Seite hat einen Hash: Groesse + mtime zaehlen.
    assert_eq!(
        sharpness_state(Some(&scharf), 1000, 50, h1),
        SharpnessState::Sharp
    );
    let mit_hash = urteil(SharpnessVerdict::Sharp, h1);
    assert_eq!(
        sharpness_state(Some(&mit_hash), 1000, 50, None),
        SharpnessState::Sharp
    );
    assert_eq!(
        sharpness_state(Some(&mit_hash), 1000, 51, None),
        SharpnessState::Unchecked
    );
    // Beide Hashes: nur der Hash zaehlt. Gleich bei anderem mtime = gueltig.
    assert_eq!(
        sharpness_state(Some(&mit_hash), 999, 77, h1),
        SharpnessState::Sharp
    );
    // Hash verschieden, mtime gleich -> ungeprueft (Preflight F12).
    assert_eq!(
        sharpness_state(Some(&mit_hash), 1000, 50, h2),
        SharpnessState::Unchecked
    );
}

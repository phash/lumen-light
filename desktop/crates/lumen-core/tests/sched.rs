//! `CpuBudget` (Plan N6 Task 8, Spec „Mittel, die das tragen“, A68):
//! Hintergrund-Pool = max(1, min(4, physische Kerne - 2)), bei Interaktion 1;
//! Hash hoechstens 2, bei Interaktion 1.

use lumen_core::formats::{RAW_EXT_COUNT, SUPPORTED_EXT};
use lumen_core::sched::CpuBudget;

#[test]
fn budget_aus_kernzahlen() {
    for ((physical, logical), want) in [((6, 6), 4), ((4, 8), 2), ((2, 4), 1), ((1, 1), 1)] {
        let b = CpuBudget::new(physical, logical);
        assert_eq!(b.background_workers(), want, "({physical}, {logical})");
    }
    // Grosse Maschinen bleiben bei 4, null Kerne werden nicht zu 0.
    assert_eq!(CpuBudget::new(32, 64).background_workers(), 4);
    assert_eq!(CpuBudget::new(0, 0).background_workers(), 1);
    let b = CpuBudget::new(4, 8);
    assert_eq!((b.physical(), b.logical()), (4, 8));
}

#[test]
fn schrumpft_bei_interaktion() {
    let mut b = CpuBudget::new(8, 16);
    assert_eq!(b.background_workers(), 4);
    assert!(!b.interacting());
    b.set_interacting(true);
    assert!(b.interacting());
    assert_eq!(b.background_workers(), 1);
    assert_eq!(b.hash_workers(), 1);
    b.set_interacting(false);
    assert_eq!(b.background_workers(), 4);
}

#[test]
fn hash_hoechstens_2() {
    assert_eq!(CpuBudget::new(8, 16).hash_workers(), 2);
    assert_eq!(CpuBudget::new(4, 4).hash_workers(), 2);
    assert_eq!(CpuBudget::new(3, 6).hash_workers(), 1);
    assert_eq!(CpuBudget::new(1, 1).hash_workers(), 1);
}

#[test]
fn endungen_wie_n3() {
    // Inhalt und Reihenfolge wie bisher in app/lumen/src/folder.rs (RAW zuerst).
    assert_eq!(
        SUPPORTED_EXT,
        [
            "nef", "nrw", "cr2", "cr3", "arw", "raf", "dng", "orf", "rw2", "pef", "srw", "jpg",
            "jpeg", "png", "tif", "tiff",
        ]
    );
    assert_eq!(RAW_EXT_COUNT, 11);
}

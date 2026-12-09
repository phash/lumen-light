//! N6 Task 20: GPU-Scheduler fuer Hintergrund-Submits (A18) mit Fake-Uhr,
//! ohne GPU.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use lumen_gpu::sched::{
    Admit, GpuScheduler, MAX_BG_SUBMIT_MS, PAUSE_AFTER_INTERACTION_MS, SchedClock,
};

#[derive(Default)]
struct FakeUhr(AtomicU64);

impl FakeUhr {
    fn setze(&self, ms: u64) {
        self.0.store(ms, Ordering::SeqCst);
    }
}

impl SchedClock for FakeUhr {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn neu() -> (Arc<FakeUhr>, Arc<GpuScheduler>) {
    let uhr = Arc::new(FakeUhr::default());
    uhr.setze(10_000);
    let s = GpuScheduler::new(uhr.clone());
    (uhr, s)
}

fn nahe(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn budget_formel() {
    let (_u, s) = neu();
    for (p95, soll) in [
        (0.0, 4.0),
        (12.0, 2.7),
        (15.0, 0.0),
        (20.0, 0.0),
        (10.7, 4.0),
    ] {
        s.set_interactive_p95(p95);
        let ist = s.budget_ms();
        assert!(nahe(ist, soll), "p95 {p95}: Budget {ist}, erwartet {soll}");
    }
    // Ohne Budget wartet auch ein kleiner Submit.
    s.set_interactive_p95(15.0);
    assert!(matches!(s.admit(0.5), Admit::Wait(_)));
    s.set_interactive_p95(12.0);
    assert_eq!(s.admit(2.6), Admit::Go);
    assert!(matches!(s.admit(2.8), Admit::Wait(_)));
    s.set_interactive_p95(f64::NAN);
    assert!(nahe(s.budget_ms(), MAX_BG_SUBMIT_MS));
}

#[test]
fn pause_250ms_nach_interaktion() {
    let (uhr, s) = neu();
    assert_eq!(s.admit(1.0), Admit::Go);
    s.on_interaction();
    assert_eq!(s.admit(1.0), Admit::Wait(PAUSE_AFTER_INTERACTION_MS));
    uhr.setze(10_100);
    assert_eq!(s.admit(1.0), Admit::Wait(150));
    uhr.setze(10_249);
    assert_eq!(s.admit(1.0), Admit::Wait(1));
    uhr.setze(10_250);
    assert_eq!(s.admit(1.0), Admit::Go);
    // Eine neue Interaktion verlaengert die Pause.
    s.on_interaction();
    uhr.setze(10_300);
    assert_eq!(s.admit(1.0), Admit::Wait(200));
    // Ohne Pause (Bench G9) laeuft es sofort.
    s.set_pause_enabled(false);
    assert_eq!(s.admit(1.0), Admit::Go);
}

#[test]
fn einer_in_arbeit() {
    let (_u, s) = neu();
    assert!(!s.in_flight());
    assert_eq!(s.__acquire(1.0), Admit::Go);
    assert!(s.in_flight());
    assert!(matches!(s.admit(1.0), Admit::Wait(_)));
    assert!(matches!(s.__acquire(1.0), Admit::Wait(_)));
    s.__release();
    assert!(!s.in_flight());
    assert_eq!(s.__acquire(1.0), Admit::Go);
    s.__release();
}

#[test]
fn zu_gross_toobig() {
    let (_u, s) = neu();
    assert_eq!(s.admit(MAX_BG_SUBMIT_MS), Admit::Go);
    assert_eq!(s.admit(MAX_BG_SUBMIT_MS + 0.01), Admit::TooBig);
    assert_eq!(s.admit(f64::NAN), Admit::TooBig);
    assert_eq!(s.admit(f64::INFINITY), Admit::TooBig);
    // TooBig auch waehrend einer Pause: der Aufrufer muss verkleinern.
    s.on_interaction();
    assert_eq!(s.admit(9.0), Admit::TooBig);
}

#[test]
fn vordergrund_decode_pausiert() {
    let (uhr, s) = neu();
    s.set_foreground_decode(true);
    assert!(s.foreground_decode());
    assert!(matches!(s.admit(0.1), Admit::Wait(_)));
    assert!(matches!(s.__acquire(0.1), Admit::Wait(_)));
    uhr.setze(1_000_000);
    assert!(
        matches!(s.admit(0.1), Admit::Wait(_)),
        "Zeit allein hebt die Pause nicht auf"
    );
    // Auch ein Hintergrund-Decode wartet (Abbruch per stop).
    assert!(!s.wait_decode_allowed(&|| true));
    s.set_foreground_decode(false);
    assert_eq!(s.admit(0.1), Admit::Go);
    assert!(s.wait_decode_allowed(&|| false));
}

/// Manuel 2026-12-09 (5A): „Last“ = Editor-Frames (`interactive_p95` > 0),
/// Interaktion in den letzten `PAUSE_AFTER_INTERACTION_MS` (auch bei
/// abgeschalteter Pause) oder Vordergrund-Decode. Nur ohne Last gemessene
/// Paesse fliessen in die Vorhersage, und nur ohne Last wird ein
/// zurueckgestellter Auftrag erneut versucht.
#[test]
fn last_aus_editor_interaktion_und_decode() {
    let (u, s) = neu();
    assert!(!s.loaded());
    s.set_interactive_p95(5.0);
    assert!(s.loaded());
    s.set_interactive_p95(0.0);
    assert!(!s.loaded());
    s.set_pause_enabled(false);
    s.on_interaction();
    assert!(s.loaded(), "Interaktion ist Last, auch ohne Pause");
    u.setze(10_000 + PAUSE_AFTER_INTERACTION_MS - 1);
    assert!(s.loaded());
    u.setze(10_000 + PAUSE_AFTER_INTERACTION_MS);
    assert!(!s.loaded());
    s.set_foreground_decode(true);
    assert!(s.loaded());
    s.set_foreground_decode(false);
    assert!(!s.loaded());
}

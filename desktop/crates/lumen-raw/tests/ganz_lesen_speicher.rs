//! Review r2 RAW-3: `read_all` haelt hoechstens etwa eine Dateigroesse im
//! Speicher (kein Verdoppeln der Kapazitaet am Dateiende, keine zweite
//! Kopie in den `Arc`). Eigenes Testbinary mit zaehlendem Allokator und
//! genau einem Test.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Zaehler;

static AKTUELL: AtomicUsize = AtomicUsize::new(0);
static SPITZE: AtomicUsize = AtomicUsize::new(0);

fn mehr(n: usize) {
    let jetzt = AKTUELL.fetch_add(n, Ordering::SeqCst) + n;
    SPITZE.fetch_max(jetzt, Ordering::SeqCst);
}

// SAFETY: reicht alles an `System` weiter und zaehlt nur.
unsafe impl GlobalAlloc for Zaehler {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        mehr(l.size());
        // SAFETY: gleiche Vertraege wie der Aufrufer.
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        mehr(l.size());
        // SAFETY: gleiche Vertraege wie der Aufrufer.
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        AKTUELL.fetch_sub(l.size(), Ordering::SeqCst);
        // SAFETY: gleiche Vertraege wie der Aufrufer.
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, neu: usize) -> *mut u8 {
        if neu > l.size() {
            mehr(neu - l.size());
        } else {
            AKTUELL.fetch_sub(l.size() - neu, Ordering::SeqCst);
        }
        // SAFETY: gleiche Vertraege wie der Aufrufer.
        unsafe { System.realloc(p, l, neu) }
    }
}

#[global_allocator]
static ALLOKATOR: Zaehler = Zaehler;

#[test]
fn read_all_spitze_hoechstens_eine_dateigroesse() {
    use lumen_raw::RawSource;
    let groesse = 64usize << 20;
    let path = std::env::temp_dir().join(format!("lumen-ganz-lesen-{}.nef", std::process::id()));
    std::fs::write(&path, vec![0x5Au8; groesse]).expect("schreiben");
    for (art, src) in [
        ("open", RawSource::open(&path).expect("open")),
        ("open_read", RawSource::open_read(&path).expect("open_read")),
    ] {
        let basis = AKTUELL.load(Ordering::SeqCst);
        SPITZE.store(basis, Ordering::SeqCst);
        let kopie = src.read_all().expect("lesen");
        assert_eq!(kopie.len(), groesse);
        assert!(kopie.iter().all(|b| *b == 0x5A), "{art}: Inhalt");
        let spitze = SPITZE.load(Ordering::SeqCst) - basis;
        eprintln!("{art}: Spitze {} MiB", spitze >> 20);
        assert!(
            spitze < groesse + groesse / 8,
            "{art}: Spitze {} MiB fuer {} MiB",
            spitze >> 20,
            groesse >> 20
        );
    }
    std::fs::remove_file(&path).expect("Temp-Datei loeschen");
}

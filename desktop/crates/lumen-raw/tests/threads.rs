//! OpenMP-Schalter und Thread-Grenze pro Decode (Ruling 10).

use std::sync::{Arc, Barrier};

/// `true`, wenn der Test wegen der Umgebung nichts ueber die Standard-Threadzahl sagen kann.
fn standard_unbekannt() -> bool {
    if option_env!("LUMEN_OPENMP") == Some("0") {
        eprintln!("SKIP: mit LUMEN_OPENMP=0 gebaut");
        return true;
    }
    if std::env::var_os("OMP_NUM_THREADS").is_some() {
        eprintln!("SKIP: OMP_NUM_THREADS ist gesetzt");
        return true;
    }
    false
}

#[test]
fn openmp_standardmaessig_an() {
    if standard_unbekannt() {
        return;
    }
    let n = lumen_raw::decode_threads();
    eprintln!("decode_threads = {n}");
    assert!(
        n > 1,
        "OpenMP muss standardmaessig mehrere Threads liefern, bekommen {n}"
    );
}

#[test]
fn openmp_schalter_wirkt() {
    // Zur Laufzeit lesen: der Wert ist eine Konstante, der Test prueft den Bau.
    let openmp = std::hint::black_box(libraw_sys::OPENMP);
    if option_env!("LUMEN_OPENMP") == Some("0") {
        assert!(!openmp, "LUMEN_OPENMP=0 muss OpenMP abschalten");
        assert_eq!(lumen_raw::decode_threads(), 1);
    } else {
        assert!(openmp, "OpenMP muss ohne LUMEN_OPENMP=0 an sein");
    }
}

#[test]
fn thread_grenze_gilt_nur_im_aufrufer() {
    if standard_unbekannt() {
        return;
    }
    let voll = lumen_raw::decode_threads();
    assert!(voll > 2, "Test braucht mehr als 2 Threads, bekommen {voll}");

    // Beide Threads sind gleichzeitig im Inneren: der eine mit Grenze, der andere ohne.
    let innen = Arc::new(Barrier::new(2));
    let gemessen = Arc::new(Barrier::new(2));
    let (i1, g1) = (Arc::clone(&innen), Arc::clone(&gemessen));
    let begrenzt = std::thread::spawn(move || {
        let im = lumen_raw::__with_thread_cap(Some(2), || {
            i1.wait();
            let n = lumen_raw::decode_threads();
            g1.wait();
            n
        });
        (im, lumen_raw::decode_threads())
    });
    let (i2, g2) = (Arc::clone(&innen), Arc::clone(&gemessen));
    let frei = std::thread::spawn(move || {
        i2.wait();
        let n = lumen_raw::decode_threads();
        g2.wait();
        n
    });

    let (im, danach) = begrenzt.join().expect("Thread mit Grenze");
    let nebenan = frei.join().expect("Thread ohne Grenze");
    assert_eq!(im, 2, "Grenze gilt im Aufrufer");
    assert_eq!(nebenan, voll, "zweiter Thread sieht die volle Zahl");
    assert_eq!(danach, voll, "nach der Closure wieder die volle Zahl");
}

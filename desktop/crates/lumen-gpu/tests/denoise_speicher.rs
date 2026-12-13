//! Review r1 GPU-3: `estimate_noise` puffert nicht das ganze Bild als
//! YCbCr-f32. Eigenes Testbinary mit zaehlendem Allokator und genau einem
//! Test (die Spitze gilt prozessweit).

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use lumen_gpu::estimate_noise;
use lumen_raw::Rgb16Image;

struct Zaehler;

static AKTUELL: AtomicUsize = AtomicUsize::new(0);
static SPITZE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Zaehler {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let n = AKTUELL.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            SPITZE.fetch_max(n, Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        AKTUELL.fetch_sub(l.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOKATOR: Zaehler = Zaehler;

/// Deterministisches Rauschbild (xorshift) mit Helligkeitsverlauf.
fn bild(w: u32, h: u32) -> Rgb16Image {
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let mut data = Vec::with_capacity(w as usize * h as usize * 3);
    for y in 0..h {
        for x in 0..w {
            let basis = 4000 + (x * 50_000 / w + y * 8_000 / h);
            for _ in 0..3 {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                let n = (s >> 54) as u32; // 0..1023
                data.push((basis + n).min(65_535) as u16);
            }
        }
    }
    Rgb16Image {
        width: w,
        height: h,
        data,
    }
}

/// Modell-Bits des Bildes 3000x2000 mit Schrittweite 2, aufgenommen mit
/// dem Stand vor dem Ringpuffer (Ergebnis muss bitgleich bleiben).
const ERWARTET: Option<[[u32; 8]; 3]> = Some([
    [
        973836869, 979633130, 986065699, 991116111, 994487164, 997967316, 999936436, 1001537703,
    ],
    [
        971624102, 977256618, 983985249, 989325146, 992402008, 995358138, 998313483, 999651909,
    ],
    [
        972356599, 978040971, 984649647, 990086700, 993105043, 996236055, 998819606, 1000219314,
    ],
]);

/// Vergleicht das Modell mit den unter Linux aufgenommenen Bits. Linux
/// (glibc-`powf` in der Linearisierungs-LUT): bitgleich. Andere Plattformen
/// (Review r2 GPU-5: MSVC-`powf` darf um 1 ulp abweichen, das verschiebt
/// einzelne LUT-Werte und damit Blockwahl/Klassen minimal): relativ 1e-3.
fn modell_pruefen(sigma: &[[f32; 8]; 3], erwartet: &[[u32; 8]; 3]) {
    let bits = sigma.map(|ch| ch.map(f32::to_bits));
    if cfg!(target_os = "linux") {
        assert_eq!(&bits, erwartet, "Modell nicht bitgleich");
        return;
    }
    for (ch, (ist, soll)) in sigma.iter().zip(erwartet).enumerate() {
        for (k, (i, s)) in ist.iter().zip(soll).enumerate() {
            let s = f32::from_bits(*s);
            let rel = ((i - s) / s).abs();
            assert!(
                rel <= 1e-3,
                "Kanal {ch} Klasse {k}: {i} statt {s} (rel {rel})"
            );
        }
    }
}

#[test]
fn estimate_noise_speicher_begrenzt() {
    let img = bild(3000, 2000);
    let vorher = AKTUELL.load(Ordering::Relaxed);
    SPITZE.store(vorher, Ordering::Relaxed);
    let m = estimate_noise(&img, 2);
    let zuwachs = SPITZE.load(Ordering::Relaxed) - vorher;
    let bits = m.sigma.map(|ch| ch.map(f32::to_bits));
    eprintln!("Modell-Bits: {bits:?}");
    eprintln!("Spitze waehrend estimate_noise: {} KiB", zuwachs / 1024);
    if let Some(e) = ERWARTET {
        modell_pruefen(&m.sigma, &e);
    }
    // Ganzes Bild als f32-YCbCr waeren 3000*2000*12 B = 68,7 MiB.
    assert!(zuwachs < 8 << 20, "Spitze {} KiB", zuwachs / 1024);
}

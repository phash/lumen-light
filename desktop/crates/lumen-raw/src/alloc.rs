//! Speicherverhalten des glibc-malloc (N7 Task 16, Fix-Runde 2, Ruling B).
//!
//! App und `lumen-bench` nutzen dieselbe Konfiguration: `configure()` als
//! erstes in `main` (vor allen Threads), `trim()` an den Freigabestellen
//! (Ende jedes vollen Decodes in `DecoderRegistry::decode`, in der App
//! zusaetzlich Lupe bzw. Vergleich zu).
//!
//! glibc passt mmap- und Trim-Schwelle sonst dynamisch an: nach dem Freigeben
//! eines per mmap geholten Blocks steigt die mmap-Schwelle bis 32 MiB, freie
//! Bloecke bis dahin bleiben in den Arenen der ~30 Threads resident.
//! Gewaehlt: feste mmap-Schwelle 16 MiB (dadurch auch feste Trim-Schwelle,
//! Standard 128 KiB) plus `trim()` an den Freigabestellen. Gemessen
//! (`LUMEN_DIAG=loupe`, testbox ruhig, ruhende Editor-Sitzung nach Ruling A,
//! CPU-Spitze anderes/gleiches Bild): nur `trim()` 924/1 037 und
//! 928/1 081 MB; mmap 16 + Trim 16 MiB 788/819 MB (BENCH5 rot, `sharpness_ms`
//! bis 233 ms); mmap 16 MiB 744/744 MB; mmap 32 MiB 791 MB (BENCH5
//! `sharpness_ms` 173/154 ms rot); `M_ARENA_MAX` 2 803, 4 927 MB. Alle Werte
//! im Bericht Task 16 „Fix-Runde 2“.

use std::sync::atomic::{AtomicU64, Ordering};

static TRIMS: AtomicU64 = AtomicU64::new(0);

/// Meldung, wenn `mallopt` die Schwelle ablehnt.
pub const CONFIGURE_FAILED: &str =
    "mallopt lehnte die feste mmap-Schwelle ab, CPU-Spitze kann steigen";

/// Feste mmap-Schwelle in Byte (schaltet die dynamische Anpassung ab).
pub const MMAP_THRESHOLD: i32 = 16 << 20;

/// Feste mmap-Schwelle setzen (nur Linux/glibc, sonst nichts). Vor allen
/// Threads aufrufen. `false`, wenn `mallopt` ablehnt. Setzt `GLIBC_TUNABLES`
/// schon malloc-Parameter, gelten diese (Messungen ohne Neubau).
pub fn configure() -> bool {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        if std::env::var("GLIBC_TUNABLES").is_ok_and(|t| t.contains("glibc.malloc.")) {
            return true;
        }
        // SAFETY: `mallopt` aendert nur Parameter des Allokators und ist
        // jederzeit aufrufbar; Wert im gueltigen Bereich (<= HEAP_MAX).
        unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD) == 1 }
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        true
    }
}

/// Freien Speicher aller Arenen an das System zurueckgeben (nur Linux/glibc,
/// sonst nichts ausser dem Zaehler).
pub fn trim() {
    TRIMS.fetch_add(1, Ordering::Relaxed);
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `malloc_trim` gibt nur freie Seiten zurueck und ist von jedem
    // Thread aus aufrufbar (sperrt jede Arena selbst).
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Wie oft `trim` lief (Tests: Aufrufweg).
pub fn trims() -> u64 {
    TRIMS.load(Ordering::Relaxed)
}

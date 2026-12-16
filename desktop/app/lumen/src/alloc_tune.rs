//! Speicherverhalten des glibc-malloc (N7 Task 16, Lupen-Budget).
//!
//! glibc hebt die mmap-Schwelle dynamisch an (bis 32 MiB), sobald ein per
//! mmap geholter Block frei wird. Danach landen die vielen 1-32-MiB-Puffer
//! der Lupe (CPU-Proxys ~26 MB, Dateikopien 25-60 MB, Kachel-Ausschnitte,
//! Vorschaubilder) in den Arenen der ~30 Threads und bleiben nach `free`
//! resident: `LUMEN_DIAG=loupe` mass so eine CPU-Spitze von 1 298-1 425 MB
//! und 837 MB Rest nach dem Schliessen. Mit fester Schwelle 1 MiB
//! (`GLIBC_TUNABLES=glibc.malloc.mmap_threshold=1048576`) 868 MB Spitze und
//! 260 MB Rest. Eine feste Schwelle per `mallopt` schaltet die dynamische
//! Anpassung ab; Bloecke ab 1 MiB gehen per mmap und beim Freigeben sofort
//! an das System zurueck.

/// mmap-Schwelle in Byte.
pub const MMAP_THRESHOLD: i32 = 1 << 20;

/// Setzt die feste mmap-Schwelle (nur Linux/glibc, sonst nichts). Muss vor
/// dem Start weiterer Threads laufen. `false` wenn `mallopt` ablehnt.
pub fn tune() -> bool {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: `mallopt` aendert nur Parameter des Allokators und ist
        // jederzeit aufrufbar; Wert im gueltigen Bereich (<= HEAP_MAX).
        unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD) == 1 }
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        true
    }
}

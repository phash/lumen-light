//! Speicherverhalten des glibc-malloc (N7 Task 16, Lupen-Budget).
//!
//! glibc passt mmap- und Trim-Schwelle dynamisch an: wird ein per mmap
//! geholter Block frei, steigt die mmap-Schwelle (bis 32 MiB) und die
//! Trim-Schwelle auf das Doppelte. Danach bleiben freie Bloecke bis zu dieser
//! Groesse in den Arenen der ~30 Threads resident (Arenenkopf wird erst ab
//! 64 MiB frei zurueckgegeben). `LUMEN_DIAG=loupe` mass so 1 043-1 183 MB
//! CPU-Spitze (nach `free_image`/`upload_window`); `malloc_trim` nach jedem
//! Decode bzw. Auftrag half nur bis 883-908 MB, `M_ARENA_MAX` 2 bis 834 MB
//! bei Zoom p95 102 ms.
//!
//! Feste Schwellen per `mallopt` schalten die Anpassung ab: Bloecke ab der
//! mmap-Schwelle gehen per mmap und beim Freigeben sofort zurueck, freier
//! Arenenkopf ab der Trim-Schwelle ebenso. Optimierungsrunde Task 16
//! (testbox, ruhig, `LUMEN_DIAG=loupe`): nur mmap-Schwelle 1-8 MiB 722-736 MB
//! bei Zoom p95 117-122 ms, 16 MiB 732-737 MB bei 100-104 ms (Trim-Schwelle
//! bliebe 128 KiB: Arenenkopf wird nach jedem Auftrag zurueckgegeben und neu
//! angefasst); mmap und Trim je 16 MiB 766-774 MB bei 87-88 ms (ohne
//! `mallopt` 86-104 ms); Trim 64 MiB 1 130-1 159 MB.

/// Meldung, wenn `mallopt` eine Schwelle ablehnt (Review Task 16, Minor 3).
pub const TUNE_FAILED: &str =
    "mallopt lehnte die feste mmap-/Trim-Schwelle ab, CPU-Spitze kann steigen";

/// mmap-Schwelle in Byte.
pub const MMAP_THRESHOLD: i32 = 16 << 20;

/// Trim-Schwelle in Byte.
pub const TRIM_THRESHOLD: i32 = 16 << 20;

/// Setzt feste mmap- und Trim-Schwelle (nur Linux/glibc, sonst nichts). Muss
/// vor dem Start weiterer Threads laufen. `false` wenn `mallopt` ablehnt.
/// Setzt `GLIBC_TUNABLES` schon malloc-Parameter, gelten diese (Messungen
/// mit anderen Schwellen ohne Neubau).
pub fn tune() -> bool {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        if std::env::var("GLIBC_TUNABLES").is_ok_and(|t| t.contains("glibc.malloc.")) {
            return true;
        }
        // SAFETY: `mallopt` aendert nur Parameter des Allokators und ist
        // jederzeit aufrufbar; Wert im gueltigen Bereich (<= HEAP_MAX).
        unsafe {
            libc::mallopt(libc::M_MMAP_THRESHOLD, MMAP_THRESHOLD) == 1
                && libc::mallopt(libc::M_TRIM_THRESHOLD, TRIM_THRESHOLD) == 1
        }
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        true
    }
}

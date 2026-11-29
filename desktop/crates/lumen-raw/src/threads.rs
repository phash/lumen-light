//! Threadzahl des Decodes (OpenMP in LibRaw, Ruling 10).

/// Threads, die ein Decode auf dem aufrufenden Thread nutzen wuerde
/// (OpenMP `omp_get_max_threads`). Ohne OpenMP `1`.
pub fn decode_threads() -> u32 {
    libraw_sys::max_threads()
}

/// Fuehrt `f` mit hoechstens `cap` OpenMP-Threads aus und stellt danach den
/// alten Wert wieder her, auch bei Panic. Die Grenze gilt nur fuer parallele
/// Regionen, die der aufrufende Thread startet; andere Threads sehen sie nicht.
/// `None` laesst alles, wie es ist. Eine Grenze ueber dem aktuellen Wert
/// erhoeht nichts (keine Ueberbelegung).
pub(crate) fn with_thread_cap<T>(cap: Option<u32>, f: impl FnOnce() -> T) -> T {
    let Some(cap) = cap else {
        return f();
    };
    let alt = decode_threads();
    libraw_sys::set_num_threads(cap.clamp(1, alt));
    let _zurueck = Restore(alt);
    f()
}

/// Setzt die Threadzahl in `Drop` zurueck.
struct Restore(u32);

impl Drop for Restore {
    fn drop(&mut self) {
        libraw_sys::set_num_threads(self.0);
    }
}

/// Nur fuer Tests: [`with_thread_cap`] von aussen erreichbar.
#[doc(hidden)]
pub fn __with_thread_cap<T>(cap: Option<u32>, f: impl FnOnce() -> T) -> T {
    with_thread_cap(cap, f)
}

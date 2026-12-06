//! Niedrige Prioritaet fuer Hintergrund-Threads des Katalogs (`lumen-volumes`
//! und alle spaeteren: Jobs, Hash, Watcher, Kamera-Kopie). Fehler werden
//! ignoriert: der Thread laeuft dann mit normaler Prioritaet weiter.

/// Linux: Nice-Wert 10 fuer den aktuellen Thread (`setpriority` auf die
/// Thread-ID); Windows: `THREAD_PRIORITY_BELOW_NORMAL`; sonst nichts.
pub fn lower_current_thread() {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: reine Systemaufrufe ohne Zeiger.
        unsafe {
            let tid = libc::gettid();
            let _ = libc::setpriority(
                libc::PRIO_PROCESS,
                libc::id_t::try_from(tid).unwrap_or(0),
                10,
            );
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        // SAFETY: Pseudo-Handle des eigenen Threads.
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    fn nice() -> i32 {
        // SAFETY: reine Systemaufrufe ohne Zeiger.
        unsafe {
            libc::getpriority(
                libc::PRIO_PROCESS,
                libc::id_t::try_from(libc::gettid()).unwrap_or(0),
            )
        }
    }

    #[test]
    fn prioritaet_gesenkt() {
        #[cfg(target_os = "linux")]
        let vorher = nice();
        std::thread::spawn(|| {
            super::lower_current_thread();
            #[cfg(target_os = "linux")]
            assert!(nice() >= 10, "nice {}", nice());
        })
        .join()
        .unwrap();
        // Nur der eigene Thread: der Testthread bleibt unberuehrt.
        #[cfg(target_os = "linux")]
        assert_eq!(nice(), vorher);
    }
}

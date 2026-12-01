//! Weckruf fuer Tests: zaehlt die `notify`-Aufrufe von `open_staged` und
//! weckt den wartenden Test-Thread. `bis_ende` wartet nur auf den Weckruf
//! (kein Schlafen und Nachsehen): ein verlorener Weckruf laesst den Test
//! scheitern.

#![allow(dead_code)]

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use lumen_raw::{Notify, StageEvent, StagePoll, StagedOpen};

#[derive(Clone, Default)]
pub struct Wecker(Arc<(Mutex<usize>, Condvar)>);

impl Wecker {
    /// Callback fuer `OpenOptions::notify`.
    pub fn notify(&self) -> Notify {
        let w = self.clone();
        Arc::new(move || {
            let (m, c) = &*w.0;
            *m.lock().unwrap_or_else(|p| p.into_inner()) += 1;
            c.notify_all();
        })
    }

    /// Bisherige Anzahl der Weckrufe.
    pub fn anzahl(&self) -> usize {
        *self.0.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Wartet, bis die Anzahl ueber `stand` liegt; `false` bei Zeitablauf.
    fn warten_ueber(&self, stand: usize, bis: Instant) -> bool {
        let (m, c) = &*self.0;
        let mut n = m.lock().unwrap_or_else(|p| p.into_inner());
        while *n <= stand {
            let rest = bis.saturating_duration_since(Instant::now());
            if rest.is_zero() {
                return false;
            }
            n = c.wait_timeout(n, rest).unwrap_or_else(|p| p.into_inner()).0;
        }
        true
    }
}

/// Alle Ereignisse ueber `poll()` bis `Finished`; `f` sieht jedes Ereignis
/// sofort (z. B. fuer `cancel()`).
pub fn bis_ende_mit(
    open: &StagedOpen,
    w: &Wecker,
    max: Duration,
    mut f: impl FnMut(&StageEvent),
) -> Vec<StageEvent> {
    let ende = Instant::now() + max;
    let mut v = Vec::new();
    loop {
        let stand = w.anzahl();
        match open.poll() {
            StagePoll::Event(e) => {
                f(&e);
                v.push(e);
            }
            StagePoll::Finished => return v,
            StagePoll::Pending => assert!(
                w.warten_ueber(stand, ende),
                "kein Weckruf nach Pending (bisher {:?})",
                v.iter().map(art).collect::<Vec<_>>()
            ),
        }
    }
}

/// Wie `bis_ende_mit`, ohne Beobachter.
pub fn bis_ende(open: &StagedOpen, w: &Wecker, max: Duration) -> Vec<StageEvent> {
    bis_ende_mit(open, w, max, |_| {})
}

pub fn art(e: &StageEvent) -> &'static str {
    match e {
        StageEvent::Preview { .. } => "Preview",
        StageEvent::Editable { .. } => "Editable",
        StageEvent::Full { .. } => "Full",
        StageEvent::Failed(_) => "Failed",
        StageEvent::FileSize(_) => "FileSize",
        StageEvent::Fingerprint(_) => "Fingerprint",
    }
}

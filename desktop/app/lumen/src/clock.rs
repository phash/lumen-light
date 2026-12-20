//! Uhr der App: monotone Millisekunden, in Tests austauschbar (`FakeClock`).
//!
//! Entprellen (Einstellungen, Autosave) und das `interaction`-Ereignis lesen
//! die Zeit nur hierueber, nie direkt aus `Instant`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// Millisekunden seit einem beliebigen, festen Startpunkt.
pub type Millis = u64;

pub trait Clock: Send + Sync {
    fn now(&self) -> Millis;

    /// Wanduhr: Sekunden seit Epoch (UTC). Fuer Zeitstempel in Dateien,
    /// nie zum Entprellen.
    fn utc_s(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    }
}

/// Wanduhr-Nullpunkt der `FakeClock` (Sekunden seit Epoch).
pub const FAKE_UTC_BASE: i64 = 1_800_000_000;

/// Monotone Systemuhr, Nullpunkt beim Anlegen.
#[derive(Debug)]
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        SystemClock {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Millis {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// Testuhr: steht, bis `advance` sie weiterstellt.
#[derive(Debug, Default)]
pub struct FakeClock {
    now: AtomicU64,
}

impl FakeClock {
    pub fn new(start: Millis) -> Self {
        FakeClock {
            now: AtomicU64::new(start),
        }
    }

    pub fn advance(&self, ms: Millis) {
        self.now.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Millis {
        self.now.load(Ordering::SeqCst)
    }

    fn utc_s(&self) -> i64 {
        FAKE_UTC_BASE + i64::try_from(self.now() / 1000).unwrap_or(i64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn testuhr_steht_bis_weiter() {
        let c = FakeClock::new(5);
        assert_eq!(c.now(), 5);
        c.advance(995);
        assert_eq!(c.now(), 1_000);
    }

    #[test]
    fn testuhr_wanduhr_folgt_now() {
        let c = FakeClock::new(2_500);
        assert_eq!(c.utc_s(), FAKE_UTC_BASE + 2);
        c.advance(500);
        assert_eq!(c.utc_s(), FAKE_UTC_BASE + 3);
    }

    #[test]
    fn systemuhr_wanduhr_plausibel() {
        assert!(SystemClock::new().utc_s() > FAKE_UTC_BASE - 100_000_000);
    }

    #[test]
    fn systemuhr_monoton() {
        let c = SystemClock::new();
        let a = c.now();
        assert!(c.now() >= a);
    }
}

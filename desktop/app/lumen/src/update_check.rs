//! Update-Hinweis (N10 Task 5): reine Faelligkeits- und Ergebnislogik.
//!
//! Der Abruf selbst laeuft ueber `NetPort` in `logic()` (`app.rs`). Hier
//! steht nur, wann ein Abruf faellig ist und was eine Antwort bedeutet.

use lumen_net::__semver::Version;
use lumen_net::{NetError, Releases, is_newer};

use crate::clock::Millis;
use crate::settings::UpdateSettings;

/// Fruehestens so lange nach dem Start (ms).
pub const START_DELAY_MS: Millis = 10_000;
/// Hoechstens einmal je 24 h (s).
pub const INTERVAL_S: i64 = 86_400;

/// Wer den Abruf ausgeloest hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Beim Start nach Opt-in: Fehler und „aktuell“ bleiben still.
    Auto,
    /// Menue „Nach Updates suchen“: jede Antwort wird gemeldet.
    Manual,
}

/// Was die App aus einer Antwort macht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateOutcome {
    Available(Version),
    UpToDate,
    Failed(String),
    Silent,
}

/// Zustand des Update-Hinweises (ohne Einstellungen).
#[derive(Debug)]
pub struct UpdateCheck {
    /// Unterwegs: Auftragsnummer und Ausloeser.
    pending: Option<(u64, Trigger)>,
    /// Zeitpunkt des App-Starts (Uhr der App).
    started_ms: Millis,
}

impl UpdateCheck {
    pub fn new(started_ms: Millis) -> UpdateCheck {
        UpdateCheck {
            pending: None,
            started_ms,
        }
    }

    /// Ist ein automatischer Abruf faellig? Nur mit Opt-in, nicht vor 10 s
    /// nach dem Start und nicht vor Ablauf von 24 h seit dem letzten Abruf;
    /// ein Zeitstempel weiter als 24 h in der Zukunft (Uhr zurueck) zaehlt
    /// als abgelaufen.
    pub fn due(&self, s: &UpdateSettings, now_ms: Millis, utc_s: i64) -> bool {
        s.check == Some(true)
            && now_ms.saturating_sub(self.started_ms) >= START_DELAY_MS
            && match s.last_check_at {
                None => true,
                Some(last) => utc_s - last >= INTERVAL_S || last - utc_s > INTERVAL_S,
            }
    }

    /// Wann wird `due` fruehestens wahr (ms ab jetzt)? `None` = nie ohne
    /// Einstellungsaenderung (kein Opt-in oder Abruf unterwegs).
    pub fn next_due_in(&self, s: &UpdateSettings, now_ms: Millis, utc_s: i64) -> Option<Millis> {
        if s.check != Some(true) || self.pending.is_some() {
            return None;
        }
        let start = (self.started_ms + START_DELAY_MS).saturating_sub(now_ms);
        let intervall = match s.last_check_at {
            Some(last) if utc_s - last < INTERVAL_S && last - utc_s <= INTERVAL_S => {
                u64::try_from(INTERVAL_S - (utc_s - last)).unwrap_or(0) * 1_000
            }
            _ => 0,
        };
        Some(start.max(intervall))
    }

    /// Unterwegs?
    pub fn pending(&self) -> Option<(u64, Trigger)> {
        self.pending
    }

    /// Ein Abruf wurde gesendet. Ein Abruf unterwegs wird bei `Manual`
    /// zum manuellen (die Antwort soll gezeigt werden).
    pub fn begin(&mut self, id: u64, trigger: Trigger) {
        let trigger = match (self.pending, trigger) {
            (Some((_, Trigger::Manual)), _) => Trigger::Manual,
            (_, t) => t,
        };
        self.pending = Some((id, trigger));
    }

    /// Nimmt den Ausloeser, wenn die Antwort zu dem Abruf gehoert.
    pub fn take(&mut self, id: u64) -> Option<Trigger> {
        match self.pending {
            Some((p, t)) if p == id => {
                self.pending = None;
                Some(t)
            }
            _ => None,
        }
    }

    /// Bewertet eine Antwort. Automatisch bleiben Fehler, „aktuell“ und die
    /// ausgeblendete Version still; manuell wird alles gemeldet.
    pub fn on_result(
        &mut self,
        trigger: Trigger,
        result: &Result<Releases, NetError>,
        own: &Version,
        s: &UpdateSettings,
    ) -> UpdateOutcome {
        let auto = trigger == Trigger::Auto;
        match result {
            Err(e) if auto => {
                let _ = e;
                UpdateOutcome::Silent
            }
            Err(e) => UpdateOutcome::Failed(e.to_string()),
            Ok(r) if is_newer(&r.version, own) => {
                if auto && s.dismissed.as_deref() == Some(r.version.to_string().as_str()) {
                    UpdateOutcome::Silent
                } else {
                    UpdateOutcome::Available(r.version.clone())
                }
            }
            Ok(_) if auto => UpdateOutcome::Silent,
            Ok(_) => UpdateOutcome::UpToDate,
        }
    }
}

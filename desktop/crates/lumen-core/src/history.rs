//! Undo/Redo-Verlauf mit Entprellung (Port von `frontend/src/editor/history.ts`
//! samt der Verlaufslogik in `store.ts`: pushPast, undo, redo, Burst verwerfen).
//!
//! Ein Slider-Drag erzeugt viele Aenderungen; ohne Zusammenfassen waere jede ein
//! Eintrag. `capture_before` merkt sich den Zustand VOR der ersten Aenderung
//! eines Bursts und schiebt ihn nach `DEBOUNCE_MS` Ruhe als einen Eintrag nach
//! `past`. Statt `setTimeout` gibt es eine Frist plus `tick(now)`: die App ruft
//! `tick` pro Frame (und vor jeder Eingabe), `next_deadline` sagt, wann ein
//! Neuzeichnen faellig ist. Die Uhr ist ein `Millis`-Wert, damit Tests und
//! Referenzvektoren deterministisch bleiben.
//!
//! Eigenheiten des Originals bleiben erhalten (Builder-Ruling 10):
//! - kein Hoechstwarten: jeder Aufruf schiebt die Frist auf jetzt + 250 ms;
//! - `future` hat keine Kappe;
//! - `redo` haengt ohne `MAX_HISTORY`-Kappe an `past` an.
//!
//! Ohne `tick` committet nichts von selbst: ein `capture_before` nach
//! abgelaufener Frist zaehlt noch zum alten Burst. `undo`/`redo` flushen immer
//! zuerst, wie im Store.

use std::collections::VecDeque;

/// Hoechstzahl der Eintraege in `past` nach einem Push.
pub const MAX_HISTORY: usize = 50;
/// Ruhezeit, nach der ein Burst committet wird.
pub const DEBOUNCE_MS: u64 = 250;

/// Zeitpunkt in Millisekunden (beliebiger, monotoner Nullpunkt).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Millis(pub u64);

#[derive(Clone, Debug)]
struct Pending<S> {
    before: S,
    deadline: Millis,
}

/// Verlauf ueber beliebige Zustands-Snapshots `S` (im Editor die bearbeitenden
/// Felder: Adjustments, Masken, Zuschnitt, Begradigung, Objektiv).
#[derive(Clone, Debug)]
pub struct History<S: Clone> {
    past: VecDeque<S>,
    future: VecDeque<S>,
    pending: Option<Pending<S>>,
}

impl<S: Clone> Default for History<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Clone> History<S> {
    pub fn new() -> Self {
        Self {
            past: VecDeque::new(),
            future: VecDeque::new(),
            pending: None,
        }
    }

    /// VOR einer Mutation aufrufen. Der erste Zustand eines Bursts gewinnt;
    /// jeder Aufruf setzt die Frist neu auf `now + DEBOUNCE_MS`.
    pub fn capture_before(&mut self, before: &S, now: Millis) {
        let deadline = Millis(now.0.saturating_add(DEBOUNCE_MS));
        match &mut self.pending {
            Some(p) => p.deadline = deadline,
            None => {
                self.pending = Some(Pending {
                    before: before.clone(),
                    deadline,
                });
            }
        }
    }

    /// Committet den laufenden Burst, wenn `now >= Frist`. `true` = committet.
    pub fn tick(&mut self, now: Millis) -> bool {
        match &self.pending {
            Some(p) if now >= p.deadline => {
                self.flush();
                true
            }
            _ => false,
        }
    }

    /// Frist des laufenden Bursts (fuer `request_repaint_after`).
    pub fn next_deadline(&self) -> Option<Millis> {
        self.pending.as_ref().map(|p| p.deadline)
    }

    /// Committet den laufenden Burst sofort; ohne Burst ein No-Op.
    pub fn flush(&mut self) {
        if let Some(p) = self.pending.take() {
            self.push_past(p.before);
        }
    }

    /// Verwirft den laufenden Burst ohne Commit (Store `_cancelPendingHistory`).
    pub fn cancel_pending(&mut self) {
        self.pending = None;
    }

    /// Burst verwerfen und `past`/`future` leeren (neues Bild, geladener Stand).
    pub fn clear(&mut self) {
        self.pending = None;
        self.past.clear();
        self.future.clear();
    }

    /// Flusht zuerst, dann: letzter Eintrag aus `past` als Ziel, `current`
    /// vorne in `future`. `None`, wenn `past` leer ist.
    pub fn undo(&mut self, current: S) -> Option<S> {
        self.flush();
        let target = self.past.pop_back()?;
        self.future.push_front(current);
        Some(target)
    }

    /// Flusht zuerst (ein laufender Burst leert dabei `future`, redo ist dann
    /// ein No-Op), dann: erster Eintrag aus `future` als Ziel, `current` hinten
    /// an `past` (ohne Kappe, wie im Store). `None`, wenn `future` leer ist.
    pub fn redo(&mut self, current: S) -> Option<S> {
        self.flush();
        let target = self.future.pop_front()?;
        self.past.push_back(current);
        Some(target)
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn past_len(&self) -> usize {
        self.past.len()
    }

    pub fn future_len(&self) -> usize {
        self.future.len()
    }

    // Store pushPast: past = [...past.slice(-(MAX_HISTORY - 1)), snap], future = [].
    fn push_past(&mut self, s: S) {
        while self.past.len() >= MAX_HISTORY {
            self.past.pop_front();
        }
        self.past.push_back(s);
        self.future.clear();
    }
}

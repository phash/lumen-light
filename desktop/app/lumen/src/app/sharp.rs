//! N11 Task 10: „Bibliothek → Schärfe prüfen“ (Spec „Schärfe prüfen“).
//! Kandidaten der aktuellen Ansicht vom Katalog (ohne gueltiges Urteil),
//! Rueckfrage mit Anzahl und Dauer, Lauf auf `lumen-sharp-batch`
//! ([`SharpBatchPort`]), jedes Urteil sofort per `set_sharpness`, Pause
//! unter Lupe/Vergleich/Export, Thread-Deckel aus dem CPU-Budget (bei
//! Interaktion 1), Jobleiste und Abschluss-Hinweis. Alle Port-Aufrufe laufen
//! aus `logic()`; `ui()` zeichnet nur und merkt Antworten.

use lumen_catalog::SharpCandidate;

use super::LumenApp;
use crate::library::job_bar::{SharpDone, SharpLine};
use crate::render::Renderer;
use crate::sharp_batch::{SharpBatchPort, SharpEvent};
use crate::strings;
use crate::ui::sharp_dialog::SharpConfirmAction;

/// Offene Rueckfrage.
pub(super) struct SharpConfirm {
    /// Zu messen (online, vorhanden).
    pub(super) items: Vec<SharpCandidate>,
    /// Offline/fehlend: zaehlen sofort als nicht messbar.
    pub(super) pre_failed: u64,
    /// Fokus auf „Starten“ legen.
    pub(super) focus: bool,
}

/// Laufender Lauf (aus Sicht der App).
#[derive(Clone, Copy, Debug)]
pub(super) struct SharpRun {
    /// (bearbeitet, gesamt) laut letztem `Progress` des Threads.
    pub(super) done: u64,
    pub(super) total: u64,
    pub(super) pre_failed: u64,
}

/// Zustand der Schaerfe-Pruefung.
#[derive(Default)]
pub(super) struct SharpUi {
    /// Thread `lumen-sharp-batch`; `None` = keine Pruefung (Tests,
    /// Selbsttest, Diagnose).
    pub(super) port: Option<Box<dyn SharpBatchPort>>,
    /// Offene Kandidaten-Anfrage: (Kennung, Zahl der IDs).
    pub(super) request: Option<(u64, usize)>,
    pub(super) confirm: Option<SharpConfirm>,
    /// In `ui()` gemerkte Antwort der Rueckfrage.
    pub(super) action: Option<SharpConfirmAction>,
    pub(super) run: Option<SharpRun>,
    pub(super) done: Option<SharpDone>,
    /// Zuletzt gesendete Pause bzw. Thread-Deckel (nur Aenderungen senden).
    sent_paused: Option<bool>,
    sent_threads: Option<usize>,
}

impl SharpUi {
    pub(super) fn new(port: Option<Box<dyn SharpBatchPort>>) -> SharpUi {
        SharpUi {
            port,
            ..SharpUi::default()
        }
    }
}

impl<R: Renderer> LumenApp<R> {
    /// Laeuft eine Schaerfe-Pruefung (Thread oder noch nicht gemeldetes
    /// Ende)? Zaehlt fuer Verschieben und Beenden wie ein Export.
    pub fn sharp_running(&self) -> bool {
        self.sharp.run.is_some() || self.sharp.port.as_ref().is_some_and(|p| p.running())
    }

    /// `builtin.library.sharpness_check` moeglich (ohne Ebenen-Regel, die
    /// prueft der Befehlsbus).
    pub(super) fn sharpness_check_allowed(&self) -> bool {
        self.sharp.port.is_some()
            && self.catalog.is_some()
            && self.library.is_open()
            && !self.library.ids().is_empty()
            && self.sharp.request.is_none()
            && self.sharp.confirm.is_none()
            && !self.sharp_running()
    }

    /// Befehl: Kandidaten der aktuellen Ansicht beim Katalog anfragen.
    pub(super) fn start_sharp_check(&mut self) {
        if !self.sharpness_check_allowed() {
            return;
        }
        let ids = self.library.ids().to_vec();
        let n = ids.len();
        let req = self.library.next_req();
        if let Some(port) = self.catalog.as_deref() {
            port.sharpness_candidates(ids, req);
            self.sharp.request = Some((req, n));
        }
    }

    /// Antwort auf `sharpness_candidates`. Ein Lesefehler kommt als `Error`
    /// plus leere Antwort (`valid` 0): Fehlschlag, nicht „alle geprueft“.
    pub(super) fn on_sharp_candidates(
        &mut self,
        req: u64,
        items: Vec<SharpCandidate>,
        valid: usize,
    ) {
        let Some((offen, n)) = self.sharp.request else {
            return;
        };
        if offen != req {
            return;
        }
        self.sharp.request = None;
        if items.is_empty() {
            let text = if valid == 0 && n > 0 {
                strings::SHARP_FAILED
            } else {
                strings::SHARP_ALL_VALID
            };
            self.library.announce(text.to_owned());
            return;
        }
        let (messbar, weg): (Vec<SharpCandidate>, Vec<SharpCandidate>) =
            items.into_iter().partition(|c| !c.offline && !c.missing);
        let pre_failed = weg.len() as u64;
        if messbar.is_empty() {
            // Nichts erreichbar: gleich der Abschluss-Hinweis.
            self.sharp.done = Some(SharpDone {
                done: 0,
                failed: pre_failed,
                total: pre_failed,
                cancelled: false,
            });
            return;
        }
        self.sharp.confirm = Some(SharpConfirm {
            items: messbar,
            pre_failed,
            focus: true,
        });
    }

    /// Je `logic()`: Antwort der Rueckfrage, Pause und Thread-Deckel (nur bei
    /// Aenderung), Ereignisse des Threads.
    pub(super) fn tick_sharp(&mut self) {
        if let Some(a) = self.sharp.action.take() {
            let c = self.sharp.confirm.take();
            // Ohne Katalog (z. B. waehrend des Verschiebens) gingen alle
            // Messungen verloren: dann nicht starten (Final-Review cross-1).
            if let (SharpConfirmAction::Start, Some(c)) = (a, c)
                && self.catalog.is_some()
                && self.move_run.is_none()
                && let Some(port) = self.sharp.port.as_deref()
                && !port.running()
            {
                let total = c.items.len() as u64;
                port.start(c.items);
                self.sharp.done = None;
                self.sharp.run = Some(SharpRun {
                    done: 0,
                    total,
                    pre_failed: c.pre_failed,
                });
            }
        }
        let Some(port) = self.sharp.port.as_deref() else {
            return;
        };
        // Lupe/Vergleich und Export halten selbst volle Decodes (Spec).
        let pause = self.loupe.is_some()
            || self.compare.is_some()
            || self.export.as_ref().is_some_and(|e| e.running());
        if self.sharp.sent_paused != Some(pause) {
            port.set_paused(pause);
            self.sharp.sent_paused = Some(pause);
        }
        // `background_workers()` ist bei Interaktion schon 1.
        let n = self.cpu.background_workers();
        if self.sharp.sent_threads != Some(n) {
            port.set_max_threads(n);
            self.sharp.sent_threads = Some(n);
        }
        let mut fertig = false;
        for e in port.poll() {
            match e {
                SharpEvent::Measured { id, rec } => {
                    if let Some(c) = self.catalog.as_deref() {
                        c.set_sharpness(id, rec);
                    }
                }
                SharpEvent::Failed { .. } => {}
                SharpEvent::Progress { done, total } => {
                    if let Some(r) = self.sharp.run.as_mut() {
                        r.done = done;
                        r.total = total;
                    }
                }
                SharpEvent::Finished {
                    done,
                    failed,
                    total,
                    cancelled,
                } => {
                    let pre = self.sharp.run.take().map_or(0, |r| r.pre_failed);
                    self.sharp.done = Some(SharpDone {
                        done,
                        failed: failed + pre,
                        total: total + pre,
                        cancelled,
                    });
                    fertig = true;
                }
            }
        }
        if fertig {
            self.resolve_quit_question();
        }
    }

    /// Zeile der Jobleiste.
    pub(super) fn sharp_line(&self) -> Option<SharpLine> {
        let r = self.sharp.run?;
        Some(SharpLine {
            done: r.done,
            total: r.total,
            paused: self.sharp.sent_paused == Some(true),
        })
    }

    /// Abschluss-Hinweis (bis „Schließen“ oder zum naechsten Lauf).
    pub(super) fn sharp_done(&self) -> Option<SharpDone> {
        self.sharp.done
    }

    /// Jobleiste: „Abbrechen“ bzw. Abschluss schliessen.
    pub(super) fn on_sharp_bar(&mut self, cancel: bool, close_done: bool) {
        if cancel {
            self.cancel_sharp();
        }
        if close_done {
            self.sharp.done = None;
        }
    }

    pub(super) fn cancel_sharp(&mut self) {
        if let Some(p) = self.sharp.port.as_deref() {
            p.cancel();
        }
    }

    /// (bearbeitet, gesamt) fuer die Beenden-Rueckfrage.
    pub fn sharp_quit_progress(&self) -> Option<(u64, u64)> {
        if !self.sharp_running() {
            return None;
        }
        Some(self.sharp.run.map_or((0, 0), |r| (r.done, r.total)))
    }

    /// Testhaken: `AppEvent::Interaction` wie eine Eingabe im Editor.
    #[doc(hidden)]
    pub fn __interaction(&mut self) {
        let now = self.clock.now();
        self.events.emit(crate::events::AppEvent::Interaction(now));
    }
}

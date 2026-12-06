//! CPU-Budget der Hintergrundarbeit (Spec N6 „Mittel, die das tragen“, A68).
//! Rein: die Kernzahlen ermittelt die App (`available_parallelism` plus
//! Topologie bzw. `GetLogicalProcessorInformationEx`) und reicht sie hinein.

/// Wie viele Hintergrund- und Hash-Threads arbeiten duerfen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuBudget {
    physical: usize,
    logical: usize,
    interacting: bool,
}

impl CpuBudget {
    /// Physische und logische Kerne; ohne Interaktion.
    pub fn new(physical: usize, logical: usize) -> CpuBudget {
        CpuBudget {
            physical,
            logical,
            interacting: false,
        }
    }

    pub fn physical(&self) -> usize {
        self.physical
    }

    pub fn logical(&self) -> usize {
        self.logical
    }

    pub fn interacting(&self) -> bool {
        self.interacting
    }

    /// Nutzer bedient gerade die App (`AppEvent::Interaction`): Pools
    /// schrumpfen auf 1.
    pub fn set_interacting(&mut self, on: bool) {
        self.interacting = on;
    }

    /// Hintergrund-Pool: max(1, min(4, physisch - 2)), bei Interaktion 1.
    pub fn background_workers(&self) -> usize {
        if self.interacting {
            return 1;
        }
        self.physical.saturating_sub(2).clamp(1, 4)
    }

    /// Hash-Job: min(2, Hintergrund-Pool), bei Interaktion 1.
    pub fn hash_workers(&self) -> usize {
        if self.interacting {
            return 1;
        }
        self.background_workers().min(2)
    }
}

//! Zeilen-Cache der Bibliothek (Builder-Ruling 8): LRU mit 2 000 Zeilen,
//! einzige Quelle fuer Kachel-/Zeilendaten in `ui()` (`peek`, ohne
//! Befoerderung). Optimistische Meta-Aenderungen wie Web `metaSync.ts:75-161`:
//! je (Bild, Feld) zaehlt nur die juengste Eingabe; eine Bestaetigung
//! uebernimmt nur Felder ohne neuere Eingabe, ein Fehler setzt nur die
//! Felder des gescheiterten Patches zurueck, eine frische Seite ueberschreibt
//! keine ausstehenden Werte.

use std::collections::HashMap;

use lumen_catalog::ImageId;
use lumen_catalog::schema::ImageRow;
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMeta, ImageMetaPatch};

/// Hoechstzahl gehaltener Zeilen.
pub const ROW_CACHE_CAP: usize = 2_000;

/// Juengste ausstehende Eingabe je Feld: (Sequenz, Wert).
#[derive(Clone, Copy, Debug, Default)]
struct Pending {
    rating: Option<(u64, u8)>,
    color_label: Option<(u64, Option<ColorLabel>)>,
    flag: Option<(u64, ImageFlag)>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.rating.is_none() && self.color_label.is_none() && self.flag.is_none()
    }

    /// Ausstehende Werte ueber `m` legen.
    fn overlay(&self, m: &mut ImageMeta) {
        if let Some((_, v)) = self.rating {
            m.rating = v;
        }
        if let Some((_, v)) = self.color_label {
            m.color_label = v;
        }
        if let Some((_, v)) = self.flag {
            m.flag = v;
        }
    }
}

struct Slot {
    /// Angezeigte Zeile (bestaetigter Stand plus ausstehende Werte).
    row: ImageRow,
    /// Letzter vom Katalog bestaetigter Meta-Stand.
    confirmed: ImageMeta,
    used: u64,
}

/// Ein abgeschickter Meta-Patch.
struct Request {
    ids: Vec<ImageId>,
    patch: ImageMetaPatch,
}

#[derive(Default)]
pub struct RowCache {
    rows: HashMap<ImageId, Slot>,
    pending: HashMap<ImageId, Pending>,
    requests: HashMap<u64, Request>,
    tick: u64,
}

impl RowCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Zeile ohne LRU-Befoerderung (einziger Zugriff aus `ui()`).
    pub fn peek(&self, id: ImageId) -> Option<&ImageRow> {
        self.rows.get(&id).map(|s| &s.row)
    }

    /// Die zuletzt gezeichneten Zeilen befoerdern (aus `logic()`).
    pub fn touch(&mut self, ids: &[ImageId]) {
        for id in ids {
            self.tick += 1;
            if let Some(s) = self.rows.get_mut(id) {
                s.used = self.tick;
            }
        }
    }

    /// Erste Seite bzw. Nachladen: wie `reconcile_page`.
    pub fn insert_page(&mut self, rows: Vec<ImageRow>) {
        self.reconcile_page(rows);
    }

    /// Frische Seite: Meta aus der Seite gilt als bestaetigt, ausstehende
    /// Werte bleiben obenauf.
    pub fn reconcile_page(&mut self, rows: Vec<ImageRow>) {
        for mut row in rows {
            self.tick += 1;
            let confirmed = row.meta;
            if let Some(p) = self.pending.get(&row.id) {
                p.overlay(&mut row.meta);
            }
            self.rows.insert(
                row.id,
                Slot {
                    row,
                    confirmed,
                    used: self.tick,
                },
            );
        }
        self.evict();
    }

    fn evict(&mut self) {
        let zu_viel = self.rows.len().saturating_sub(ROW_CACHE_CAP);
        if zu_viel == 0 {
            return;
        }
        let mut alt: Vec<(u64, ImageId)> = self.rows.iter().map(|(id, s)| (s.used, *id)).collect();
        alt.select_nth_unstable(zu_viel - 1);
        for (_, id) in alt.into_iter().take(zu_viel) {
            self.rows.remove(&id);
        }
    }

    /// Eingabe optimistisch anzeigen; `seq` = Auftragsnummer (`req` von
    /// `set_meta`), steigend.
    pub fn apply_optimistic(&mut self, ids: &[ImageId], patch: ImageMetaPatch, seq: u64) {
        for id in ids {
            let p = self.pending.entry(*id).or_default();
            if let Some(v) = patch.rating {
                p.rating = Some((seq, v));
            }
            if let Some(v) = patch.color_label {
                p.color_label = Some((seq, v));
            }
            if let Some(v) = patch.flag {
                p.flag = Some((seq, v));
            }
            if let Some(s) = self.rows.get_mut(id) {
                s.row.meta.apply(&patch);
            }
        }
        self.requests.insert(
            seq,
            Request {
                ids: ids.to_vec(),
                patch,
            },
        );
    }

    /// Erfolg (`MetaDone` Ok): der Katalog hat den Patch; Felder ohne
    /// neuere Eingabe gelten als bestaetigt.
    pub fn confirm(&mut self, req: u64) -> Vec<ImageId> {
        let Some(r) = self.requests.remove(&req) else {
            return Vec::new();
        };
        for id in &r.ids {
            if let Some(s) = self.rows.get_mut(id) {
                s.confirmed.apply(&r.patch);
            }
            self.settle(*id, req);
        }
        r.ids
    }

    /// Fehler (`MetaDone` Err): nur die Felder dieses Patches, fuer die
    /// keine neuere Eingabe aussteht, gehen auf den bestaetigten Stand.
    /// Liefert die IDs des Patches (Graustufen-Abgleich der Texturen).
    pub fn rollback(&mut self, req: u64) -> Vec<ImageId> {
        let Some(r) = self.requests.remove(&req) else {
            return Vec::new();
        };
        for id in &r.ids {
            self.settle(*id, req);
        }
        r.ids
    }

    /// Ausstehende Felder mit Sequenz `req` loesen und die Anzeige aus
    /// bestaetigtem Stand plus restlichen ausstehenden Werten neu bilden.
    fn settle(&mut self, id: ImageId, req: u64) {
        if let Some(p) = self.pending.get_mut(&id) {
            if p.rating.is_some_and(|(s, _)| s == req) {
                p.rating = None;
            }
            if p.color_label.is_some_and(|(s, _)| s == req) {
                p.color_label = None;
            }
            if p.flag.is_some_and(|(s, _)| s == req) {
                p.flag = None;
            }
        }
        let rest = self.pending.get(&id).copied().unwrap_or_default();
        if rest.is_empty() {
            self.pending.remove(&id);
        }
        if let Some(s) = self.rows.get_mut(&id) {
            let mut m = s.confirmed;
            rest.overlay(&mut m);
            s.row.meta = m;
        }
    }

    /// Bild nicht mehr im Katalog.
    pub fn remove(&mut self, ids: &[ImageId]) {
        for id in ids {
            self.rows.remove(id);
            self.pending.remove(id);
        }
    }

    /// Steht fuer das Bild eine Eingabe aus?
    pub fn has_pending(&self, id: ImageId) -> bool {
        self.pending.contains_key(&id)
    }
}

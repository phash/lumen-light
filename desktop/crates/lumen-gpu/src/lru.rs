//! LRU-Cache mit zwei Plaetzen fuer gecachte Vorpaesse (N5 Task 3).
//!
//! Aus `MaskEffectCache` (N4 Task 10) verallgemeinert: Masken-Wirkung,
//! Detail-Cache und seit Task 6 das Entrauschen halten je hoechstens
//! `LRU_ENTRIES` Eintraege (voller Proxy und ein Ziehbild) und verdraengen
//! den am laengsten ungenutzten. Der Schluessel kennt seine Zielgroesse
//! (`CacheKey::size`), damit eine verdraengte Textur gleicher Groesse
//! wiederverwendet werden kann und Tests den juengsten Eintrag einer Groesse
//! finden (`newest_of_size`).

/// Plaetze je Cache: voller Proxy und ein Ziehbild.
pub(crate) const LRU_ENTRIES: usize = 2;

/// Schluessel eines Cache-Eintrags.
pub(crate) trait CacheKey: PartialEq + Clone {
    /// Groesse `[w, h]` der gecachten Textur.
    fn size(&self) -> [u32; 2];
}

/// Ergebnis von `Lru::lookup`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lookup {
    /// Eintrag `i` passt (als zuletzt benutzt markiert).
    Hit(usize),
    /// Kein Eintrag passt; `i` ist der freie oder am laengsten ungenutzte
    /// Platz, den `store` belegen soll.
    Miss(usize),
}

struct Slot<K, V> {
    key: K,
    value: V,
    last_use: u64,
}

/// LRU-Cache ueber `LRU_ENTRIES` Plaetze. `V` ist im `Developer` die
/// Textur samt Sicht; die Tests nehmen Zahlen.
pub(crate) struct Lru<K: CacheKey, V> {
    slots: [Option<Slot<K, V>>; LRU_ENTRIES],
    clock: u64,
}

impl<K: CacheKey, V> Default for Lru<K, V> {
    fn default() -> Self {
        Lru {
            slots: std::array::from_fn(|_| None),
            clock: 0,
        }
    }
}

impl<K: CacheKey, V> Lru<K, V> {
    pub(crate) fn lookup(&mut self, key: &K) -> Lookup {
        self.clock += 1;
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| &s.key == key))
        {
            if let Some(s) = self.slots[i].as_mut() {
                s.last_use = self.clock;
            }
            return Lookup::Hit(i);
        }
        let frei = self.slots.iter().position(Option::is_none);
        let i = frei.unwrap_or_else(|| {
            (0..LRU_ENTRIES)
                .min_by_key(|&i| self.slots[i].as_ref().map_or(0, |s| s.last_use))
                .unwrap_or(0)
        });
        Lookup::Miss(i)
    }

    /// Belegt Platz `i` (nach `Lookup::Miss(i)`); liefert den alten Inhalt
    /// zurueck (zum Wiederverwenden einer Textur gleicher Groesse).
    pub(crate) fn store(&mut self, i: usize, key: K, value: V) -> Option<(K, V)> {
        let alt = self.slots[i].take().map(|s| (s.key, s.value));
        self.slots[i] = Some(Slot {
            key,
            value,
            last_use: self.clock,
        });
        alt
    }

    /// Nimmt den Inhalt von Platz `i` heraus.
    pub(crate) fn take(&mut self, i: usize) -> Option<(K, V)> {
        self.slots[i].take().map(|s| (s.key, s.value))
    }

    /// Schluessel von Platz `i` (ohne ihn als benutzt zu markieren).
    pub(crate) fn key(&self, i: usize) -> Option<&K> {
        self.slots[i].as_ref().map(|s| &s.key)
    }

    pub(crate) fn value(&self, i: usize) -> Option<&V> {
        self.slots[i].as_ref().map(|s| &s.value)
    }

    /// Zuletzt benutzter Eintrag der Groesse `size`.
    pub(crate) fn newest_of_size(&self, size: [u32; 2]) -> Option<&V> {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.key.size() == size)
            .max_by_key(|s| s.last_use)
            .map(|s| &s.value)
    }

    /// Entfernt alle Eintraege, deren Schluessel `weg` erfuellt; die
    /// uebrigen behalten Platz und Alter. Liefert die Zahl entfernter.
    pub(crate) fn remove_where(&mut self, weg: impl Fn(&K) -> bool) -> usize {
        let mut n = 0;
        for slot in &mut self.slots {
            if slot.as_ref().is_some_and(|s| weg(&s.key)) {
                *slot = None;
                n += 1;
            }
        }
        n
    }

    /// Belegte Plaetze.
    pub(crate) fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    /// Leert den Cache (Geraeteverlust, Neuanlage der Ziele).
    pub(crate) fn clear(&mut self) {
        self.slots = std::array::from_fn(|_| None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Testschluessel: Groesse `[n, n / 2]`.
    impl CacheKey for u32 {
        fn size(&self) -> [u32; 2] {
            [*self, *self / 2]
        }
    }

    #[test]
    fn lru_zwei_eintraege() {
        assert_eq!(LRU_ENTRIES, 2);
        let (a, b, c) = (100u32, 200u32, 300u32);
        let mut cache: Lru<u32, u32> = Lru::default();
        let hole = |cache: &mut Lru<u32, u32>, key: &u32, wert: u32| match cache.lookup(key) {
            Lookup::Hit(_) => true,
            Lookup::Miss(i) => {
                cache.store(i, *key, wert);
                false
            }
        };
        assert!(!hole(&mut cache, &a, 1), "A: Fehlschlag");
        assert!(!hole(&mut cache, &b, 2), "B: Fehlschlag");
        assert!(hole(&mut cache, &a, 3), "A: Treffer");
        assert_eq!(cache.len(), 2);
        assert!(!hole(&mut cache, &c, 4), "C: Fehlschlag, verdraengt B");
        assert_eq!(cache.len(), 2);
        assert!(hole(&mut cache, &a, 5), "A bleibt");
        assert!(hole(&mut cache, &c, 6), "C ist da");
        assert!(!hole(&mut cache, &b, 7), "B: Fehlschlag (verdraengt)");
        // Treffer liefert den gespeicherten Wert.
        let Lookup::Hit(i) = cache.lookup(&b) else {
            panic!("B erwartet");
        };
        assert_eq!(cache.value(i), Some(&7));
        // Juengster Eintrag je Groesse, unbekannte Groesse leer.
        assert_eq!(cache.newest_of_size([200, 100]), Some(&7));
        assert_eq!(cache.newest_of_size([100, 50]), None, "A verdraengt");
        cache.clear();
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn lru_remove_where_nur_passende() {
        let mut cache: Lru<u32, u32> = Lru::default();
        for (key, wert) in [(100u32, 1u32), (200, 2)] {
            let Lookup::Miss(i) = cache.lookup(&key) else {
                panic!("leer erwartet");
            };
            cache.store(i, key, wert);
        }
        assert_eq!(cache.remove_where(|k| *k == 300), 0, "unbekannt");
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.remove_where(|k| *k == 100), 1);
        assert_eq!(cache.len(), 1);
        assert!(matches!(cache.lookup(&200), Lookup::Hit(_)), "200 bleibt");
        assert!(matches!(cache.lookup(&100), Lookup::Miss(_)), "100 weg");
    }

    #[test]
    fn lru_clear_leert_alle_plaetze() {
        let mut cache: Lru<u32, u32> = Lru::default();
        for (key, wert) in [(100u32, 1u32), (200, 2)] {
            let Lookup::Miss(i) = cache.lookup(&key) else {
                panic!("leer erwartet");
            };
            cache.store(i, key, wert);
        }
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.key(0), Some(&100));
        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.key(0), None);
        assert_eq!(cache.newest_of_size([100, 50]), None);
        assert!(
            matches!(cache.lookup(&100), Lookup::Miss(_)),
            "nach clear kein Treffer"
        );
    }
}

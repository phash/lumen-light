//! Tastenbelegung mit Konfliktschicht (Spec „Plugin-Nahtstellen“,
//! Plugin-Spec „Tastenkürzel“): Taste -> Befehls-ID.
//!
//! - Eingebaute Belegungen kommen allein aus `lumen_core::editor::keys::BINDINGS`
//!   (Builder-Ruling 15), nur Druck-Zeilen; Loslassen (`\`) und die
//!   Sperrlogik bleiben in `editor_key_action`.
//! - Vorgeschlagene (Plugin-)Belegungen sind aus, bis der Nutzer sie annimmt.
//!   Eingebaute und reservierte Tasten (`RESERVED`) gewinnen immer; solche
//!   Vorschlaege stehen in `conflicts()` und lassen sich nicht annehmen.

use lumen_core::editor::keys::{BINDINGS, Chord, RESERVED, Trigger, shortcut_table};

/// Ein Konflikt eines Vorschlags mit einer eingebauten oder reservierten Taste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub chord: Chord,
    pub proposed: String,
    pub source: String,
    /// Eingebaute Befehls-ID oder der Text aus `RESERVED` („N7 Presets“).
    pub reason: String,
}

#[derive(Clone, Debug)]
struct Proposal {
    chord: Chord,
    command: String,
    source: String,
    accepted: bool,
}

#[derive(Clone, Debug)]
pub struct Keymap {
    builtin: Vec<(Chord, &'static str)>,
    proposals: Vec<Proposal>,
}

impl Keymap {
    /// Eingebaute Belegung aus `BINDINGS` (Druck-Zeilen in Tabellenreihenfolge).
    pub fn builtin() -> Keymap {
        Keymap {
            builtin: BINDINGS
                .iter()
                .filter(|b| b.trigger != Trigger::Release)
                .map(|b| (b.chord, b.command))
                .collect(),
            proposals: Vec::new(),
        }
    }

    /// Belegungsvorschlag (z. B. aus einem Plugin-Manifest), standardmaessig aus.
    pub fn propose(&mut self, chord: Chord, command: String, source: String) {
        self.proposals.push(Proposal {
            chord,
            command,
            source,
            accepted: false,
        });
    }

    /// Nimmt einen Vorschlag an (Nutzerentscheidung). `false`, wenn es ihn
    /// nicht gibt oder er mit einer eingebauten/reservierten Taste kollidiert.
    pub fn accept(&mut self, chord: &Chord, command: &str) -> bool {
        if self.blocked_by(chord).is_some() {
            return false;
        }
        match self
            .proposals
            .iter_mut()
            .find(|p| p.chord == *chord && p.command == command)
        {
            Some(p) => {
                p.accepted = true;
                true
            }
            None => false,
        }
    }

    fn builtin_for(&self, chord: &Chord) -> Option<&'static str> {
        self.builtin
            .iter()
            .find(|(c, _)| c.matches(chord.key, chord.mods))
            .map(|(_, id)| *id)
    }

    fn reserved_for(chord: &Chord) -> Option<&'static str> {
        RESERVED
            .iter()
            .find(|(c, _)| c.matches(chord.key, chord.mods))
            .map(|(_, grund)| *grund)
    }

    /// Grund, warum ein Vorschlag fuer `chord` nicht gelten kann.
    fn blocked_by(&self, chord: &Chord) -> Option<&'static str> {
        Self::reserved_for(chord).or_else(|| self.builtin_for(chord))
    }

    /// Alle Vorschlaege, die eine eingebaute oder reservierte Taste treffen.
    pub fn conflicts(&self) -> Vec<Conflict> {
        self.proposals
            .iter()
            .filter_map(|p| {
                self.blocked_by(&p.chord).map(|reason| Conflict {
                    chord: p.chord,
                    proposed: p.command.clone(),
                    source: p.source.clone(),
                    reason: reason.to_string(),
                })
            })
            .collect()
    }

    /// Befehl fuer eine Taste: eingebaut gewinnt, reserviert ergibt `None`,
    /// sonst ein angenommener Vorschlag.
    pub fn resolve(&self, chord: &Chord) -> Option<&str> {
        if Self::reserved_for(chord).is_some() {
            return None;
        }
        if let Some(id) = self.builtin_for(chord) {
            return Some(id);
        }
        self.proposals
            .iter()
            .find(|p| p.accepted && p.chord == *chord)
            .map(|p| p.command.as_str())
    }

    /// Kuerzel-Beschriftung eines Befehls fuer Menues („Strg+Umschalt+Z oder
    /// Strg+Y“), aus derselben Tabelle wie der Hilfe-Dialog.
    pub fn label(&self, command: &str) -> Option<String> {
        shortcut_table()
            .into_iter()
            .find(|r| r.command == command)
            .map(|r| r.keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::editor::keys::{EdKey, Mods, cmd};

    fn alle_mods() -> Vec<Mods> {
        let mut v = Vec::new();
        for ctrl in [false, true] {
            for shift in [false, true] {
                for alt in [false, true] {
                    v.push(Mods { ctrl, shift, alt });
                }
            }
        }
        v
    }

    #[test]
    fn eingebaut_aus_bindungen() {
        let km = Keymap::builtin();
        let drueck: Vec<_> = BINDINGS
            .iter()
            .filter(|b| b.trigger != Trigger::Release)
            .collect();
        for b in &drueck {
            assert_eq!(km.resolve(&b.chord), Some(b.command), "{:?}", b.chord);
        }
        // Nichts sonst: jede Taste mit jeder Modifikator-Kombination loest
        // genau die erste passende Druck-Bindung auf, oder nichts.
        for &key in EdKey::ALL {
            for mods in alle_mods() {
                let chord = Chord { key, mods };
                let erwartet = drueck
                    .iter()
                    .find(|b| b.chord.matches(key, mods))
                    .map(|b| b.command);
                assert_eq!(km.resolve(&chord), erwartet, "{chord:?}");
            }
        }
        assert!(km.conflicts().is_empty());
    }

    #[test]
    fn konflikt_wird_gelistet_eingebaut_gewinnt() {
        let mut km = Keymap::builtin();
        km.propose(Chord::ctrl(EdKey::Z), "plugin.x.foo".into(), "x".into());
        let k = km.conflicts();
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].chord, Chord::ctrl(EdKey::Z));
        assert_eq!(k[0].proposed, "plugin.x.foo");
        assert_eq!(k[0].source, "x");
        assert_eq!(k[0].reason, cmd::EDIT_UNDO);
        assert_eq!(km.resolve(&Chord::ctrl(EdKey::Z)), Some(cmd::EDIT_UNDO));
        // Annehmen hilft einem Konflikt nicht.
        assert!(!km.accept(&Chord::ctrl(EdKey::Z), "plugin.x.foo"));
        assert_eq!(km.resolve(&Chord::ctrl(EdKey::Z)), Some(cmd::EDIT_UNDO));
    }

    #[test]
    fn vorschlag_standardmaessig_aus() {
        let mut km = Keymap::builtin();
        let frei = Chord::ctrl_shift(EdKey::O);
        km.propose(frei, "plugin.x.foo".into(), "x".into());
        assert!(km.conflicts().is_empty());
        assert_eq!(km.resolve(&frei), None);
        // Erst nach Annahme durch den Nutzer (Einstellungen, spaeter) aktiv.
        assert!(km.accept(&frei, "plugin.x.foo"));
        assert_eq!(km.resolve(&frei), Some("plugin.x.foo"));
    }

    #[test]
    fn reservierte_tasten_bekannt() {
        for (chord, grund) in [
            (Chord::plain(EdKey::P), "N7 Presets"),
            (Chord::ctrl(EdKey::E), "N8 Export"),
        ] {
            let mut km = Keymap::builtin();
            assert_eq!(km.resolve(&chord), None);
            km.propose(chord, "plugin.x.foo".into(), "x".into());
            let k = km.conflicts();
            assert_eq!(k.len(), 1, "{chord:?}");
            assert_eq!(k[0].reason, grund);
            assert!(!km.accept(&chord, "plugin.x.foo"));
            assert_eq!(km.resolve(&chord), None);
        }
        // N4: R ist echte Belegung statt Reservierung.
        let r = Chord::plain(EdKey::R);
        let mut km = Keymap::builtin();
        assert_eq!(km.resolve(&r), Some(cmd::GEOMETRY_CROP_TOGGLE));
        km.propose(r, "plugin.x.foo".into(), "x".into());
        let k = km.conflicts();
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].reason, cmd::GEOMETRY_CROP_TOGGLE);
        assert_eq!(km.resolve(&r), Some(cmd::GEOMETRY_CROP_TOGGLE));
    }

    #[test]
    fn kuerzel_beschriftung() {
        let km = Keymap::builtin();
        assert_eq!(km.label(cmd::EDIT_UNDO).as_deref(), Some("Strg+Z"));
        assert_eq!(
            km.label(cmd::EDIT_REDO).as_deref(),
            Some("Strg+Umschalt+Z oder Strg+Y")
        );
        assert_eq!(km.label(cmd::VIEW_BYPASS_OFF), None);
        assert_eq!(km.label(cmd::FILE_QUIT), None);
    }
}

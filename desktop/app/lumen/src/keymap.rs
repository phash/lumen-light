//! Tastenbelegung mit Konfliktschicht (Spec „Plugin-Nahtstellen“,
//! Plugin-Spec „Tastenkürzel“): Taste -> Befehls-ID.
//!
//! - Eingebaute Belegungen kommen allein aus `lumen_core::editor::keys::BINDINGS`
//!   (Builder-Ruling 15), nur Druck-Zeilen; Loslassen (`\`) und die
//!   Sperrlogik bleiben in `key_action`.
//! - N6: Belegungen und Reservierungen gelten je `Scope` (Editor,
//!   Bibliothek, beide); `resolve` fragt eine Ansicht. Ein Vorschlag hat
//!   keinen Scope und kollidiert darum mit jeder Ansicht.
//! - N7: eine Bindung gilt in einer `ScopeSet` (auch Lupe, Vergleich);
//!   `resolve` fragt eine Flaeche (`Binding::applies_in`), Tasten mit
//!   `shift_any` treffen auch mit Umschalt (`Binding::matches`).
//! - Vorgeschlagene (Plugin-)Belegungen sind aus, bis der Nutzer sie annimmt.
//!   Eingebaute und reservierte Tasten (`RESERVED`) gewinnen immer; solche
//!   Vorschlaege stehen in `conflicts()` und lassen sich nicht annehmen.

use lumen_core::editor::keys::{BINDINGS, Binding, Chord, RESERVED, Scope, ScopeSet, Trigger};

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
    builtin: Vec<&'static Binding>,
    proposals: Vec<Proposal>,
}

impl Keymap {
    /// Eingebaute Belegung aus `BINDINGS` (Druck-Zeilen in Tabellenreihenfolge).
    pub fn builtin() -> Keymap {
        Keymap {
            builtin: BINDINGS
                .iter()
                .filter(|b| b.trigger != Trigger::Release)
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

    fn builtin_for(&self, view: Option<Scope>, chord: &Chord) -> Option<&'static str> {
        self.builtin
            .iter()
            .find(|b| view.is_none_or(|v| b.applies_in(v)) && b.matches(chord.key, chord.mods))
            .map(|b| b.command)
    }

    fn reserved_for(view: Option<Scope>, chord: &Chord) -> Option<&'static str> {
        RESERVED
            .iter()
            .find(|(s, c, _)| {
                view.is_none_or(|v| ScopeSet::active_in(v).contains(ScopeSet::of(*s)))
                    && c.matches(chord.key, chord.mods)
            })
            .map(|(_, _, grund)| *grund)
    }

    /// Grund, warum ein Vorschlag fuer `chord` nicht gelten kann (in
    /// irgendeiner Ansicht).
    fn blocked_by(&self, chord: &Chord) -> Option<&'static str> {
        Self::reserved_for(None, chord).or_else(|| self.builtin_for(None, chord))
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

    /// Befehl fuer eine Taste in der Ansicht `view`: eingebaut gewinnt,
    /// reserviert ergibt `None`, sonst ein angenommener Vorschlag.
    pub fn resolve(&self, view: Scope, chord: &Chord) -> Option<&str> {
        if Self::reserved_for(Some(view), chord).is_some() {
            return None;
        }
        if let Some(id) = self.builtin_for(Some(view), chord) {
            return Some(id);
        }
        self.proposals
            .iter()
            .find(|p| p.accepted && p.chord == *chord)
            .map(|p| p.command.as_str())
    }

    /// Kuerzel-Beschriftung eines Befehls fuer Menues („Strg+Umschalt+Z oder
    /// Strg+Y“), aus denselben Druck-Zeilen wie der Hilfe-Dialog, ueber alle
    /// Ansichten (ohne Familien-Faltung, gleiche Taste nur einmal).
    pub fn label(&self, command: &str) -> Option<String> {
        let mut labels: Vec<String> = Vec::new();
        for b in self.builtin.iter().filter(|b| b.command == command) {
            let l = b.chord.label_de();
            if !labels.contains(&l) {
                labels.push(l);
            }
        }
        (!labels.is_empty()).then(|| labels.join(" oder "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::editor::keys::{EdKey, Mods, cmd};

    const ANSICHTEN: [Scope; 2] = [Scope::Editor, Scope::Library];
    /// N7: auch Lupe und Vergleich.
    const FLAECHEN: [Scope; 4] = [Scope::Editor, Scope::Library, Scope::Loupe, Scope::Compare];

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
        for view in FLAECHEN {
            let drueck: Vec<_> = BINDINGS
                .iter()
                .filter(|b| b.trigger != Trigger::Release && b.applies_in(view))
                .collect();
            for b in &drueck {
                assert_eq!(
                    km.resolve(view, &b.chord),
                    Some(b.command),
                    "{view:?} {:?}",
                    b.chord
                );
            }
            // Nichts sonst: jede Taste mit jeder Modifikator-Kombination loest
            // genau die erste passende Druck-Bindung der Ansicht auf, oder nichts.
            for &key in EdKey::ALL {
                for mods in alle_mods() {
                    let chord = Chord { key, mods };
                    let erwartet = drueck
                        .iter()
                        .find(|b| b.matches(key, mods))
                        .map(|b| b.command);
                    assert_eq!(km.resolve(view, &chord), erwartet, "{view:?} {chord:?}");
                }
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
        assert_eq!(
            km.resolve(Scope::Editor, &Chord::ctrl(EdKey::Z)),
            Some(cmd::EDIT_UNDO)
        );
        // Annehmen hilft einem Konflikt nicht.
        assert!(!km.accept(&Chord::ctrl(EdKey::Z), "plugin.x.foo"));
        assert_eq!(
            km.resolve(Scope::Editor, &Chord::ctrl(EdKey::Z)),
            Some(cmd::EDIT_UNDO)
        );
        // Ein Vorschlag kollidiert auch mit einer Taste nur einer Ansicht.
        let mut km = Keymap::builtin();
        km.propose(Chord::ctrl(EdKey::A), "plugin.x.foo".into(), "x".into());
        assert_eq!(km.conflicts().len(), 1);
        assert_eq!(km.conflicts()[0].reason, cmd::LIBRARY_SELECT_ALL);
        assert!(!km.accept(&Chord::ctrl(EdKey::A), "plugin.x.foo"));
        assert_eq!(km.resolve(Scope::Editor, &Chord::ctrl(EdKey::A)), None);
    }

    #[test]
    fn vorschlag_standardmaessig_aus() {
        let mut km = Keymap::builtin();
        let frei = Chord::ctrl_shift(EdKey::O);
        km.propose(frei, "plugin.x.foo".into(), "x".into());
        assert!(km.conflicts().is_empty());
        assert_eq!(km.resolve(Scope::Editor, &frei), None);
        // Erst nach Annahme durch den Nutzer (Einstellungen, spaeter) aktiv.
        assert!(km.accept(&frei, "plugin.x.foo"));
        for view in ANSICHTEN {
            assert_eq!(km.resolve(view, &frei), Some("plugin.x.foo"));
        }
    }

    #[test]
    fn reservierte_tasten_bekannt() {
        // N7 Task 12: P im Editor ist echte Belegung (Preset-Dialog), ein
        // Plugin bekommt die Taste nicht.
        let chord = Chord::plain(EdKey::P);
        let mut km = Keymap::builtin();
        assert_eq!(km.resolve(Scope::Editor, &chord), Some(cmd::PRESETS_OPEN));
        km.propose(chord, "plugin.x.foo".into(), "x".into());
        let k = km.conflicts();
        assert_eq!(k.len(), 1, "{chord:?}");
        assert_eq!(k[0].reason, cmd::PRESETS_OPEN);
        assert!(!km.accept(&chord, "plugin.x.foo"));
        assert_eq!(km.resolve(Scope::Editor, &chord), Some(cmd::PRESETS_OPEN));
        // In der Bibliothek „Ausgewählt“.
        // N8: Strg+E ist nicht mehr reserviert, sondern Export in beiden
        // Ansichten; ein Plugin bekommt die Taste nicht.
        let mut km = Keymap::builtin();
        assert_eq!(
            km.resolve(Scope::Library, &Chord::plain(EdKey::P)),
            Some(cmd::LIBRARY_FLAG_PICK)
        );
        let e = Chord::ctrl(EdKey::E);
        for view in ANSICHTEN {
            assert_eq!(km.resolve(view, &e), Some(cmd::FILE_EXPORT));
        }
        km.propose(e, "plugin.x.foo".into(), "x".into());
        let k = km.conflicts();
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].reason, cmd::FILE_EXPORT);
        assert!(!km.accept(&e, "plugin.x.foo"));
        // N4: R ist echte Belegung statt Reservierung.
        let r = Chord::plain(EdKey::R);
        let mut km = Keymap::builtin();
        assert_eq!(
            km.resolve(Scope::Editor, &r),
            Some(cmd::GEOMETRY_CROP_TOGGLE)
        );
        assert_eq!(km.resolve(Scope::Library, &r), None);
        km.propose(r, "plugin.x.foo".into(), "x".into());
        let k = km.conflicts();
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].reason, cmd::GEOMETRY_CROP_TOGGLE);
        assert_eq!(
            km.resolve(Scope::Editor, &r),
            Some(cmd::GEOMETRY_CROP_TOGGLE)
        );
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
        // N6: Esc steht in beiden Ansichten, die Beschriftung nur einmal;
        // Bibliotheks-Befehle einzeln (keine Familien-Faltung).
        assert_eq!(km.label(cmd::ESCAPE).as_deref(), Some("Esc"));
        assert_eq!(km.label(cmd::LIBRARY_RATE_3).as_deref(), Some("3"));
        // N7: Enter oeffnet die Lupe, E den Editor.
        assert_eq!(km.label(cmd::LIBRARY_OPEN_EDITOR).as_deref(), Some("E"));
        assert_eq!(km.label(cmd::LIBRARY_LOUPE_OPEN).as_deref(), Some("Enter"));
        assert_eq!(km.label(cmd::LOUPE_SHARPNESS_CYCLE).as_deref(), Some("S"));
        assert_eq!(km.label(cmd::LOUPE_ZOOM_TOGGLE).as_deref(), Some("Z"));
        assert_eq!(km.label(cmd::VIEW_LIBRARY).as_deref(), Some("G"));
    }

    #[test]
    fn umschalt_buchstabe_kollidiert() {
        // N7: Umschalt+P trifft dieselbe Bibliotheks-Bindung wie P.
        let mut km = Keymap::builtin();
        let gross = Chord::shift(EdKey::P);
        assert_eq!(
            km.resolve(Scope::Library, &gross),
            Some(cmd::LIBRARY_FLAG_PICK)
        );
        // Im Editor ebenso P (Preset-Dialog, Web schreibt klein, Review R1).
        assert_eq!(km.resolve(Scope::Editor, &gross), Some(cmd::PRESETS_OPEN));
        km.propose(gross, "plugin.x.foo".into(), "x".into());
        assert_eq!(km.conflicts().len(), 1);
        assert_eq!(
            km.resolve(Scope::Loupe, &Chord::plain(EdKey::S)),
            Some(cmd::LOUPE_SHARPNESS_CYCLE)
        );
        assert_eq!(
            km.resolve(Scope::Compare, &Chord::plain(EdKey::Z)),
            None,
            "Z nur in der Lupe"
        );
    }
}

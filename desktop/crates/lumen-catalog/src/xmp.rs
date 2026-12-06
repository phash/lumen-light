//! XMP fuer Bewertung und Label (Spec N6 „XMP (Bewertung und Label)“, O1 = b).
//! Task 12 legt nur die Sprache der Labelnamen fest (Einstellung
//! `import.xmp_label_names`); Lesen und Schreiben fuellt Task 19.

/// Sprache, in der neue `xmp:Label`-Werte geschrieben werden (A62,
/// Standard Deutsch wie Lightroom/Bridge in deutscher Oberflaeche).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LabelLang {
    #[default]
    De,
    En,
}

impl LabelLang {
    /// Wert in `settings.toml`.
    pub fn wire_name(self) -> &'static str {
        match self {
            LabelLang::De => "de",
            LabelLang::En => "en",
        }
    }

    /// Gegenrichtung; unbekannt → `None`.
    pub fn from_wire(s: &str) -> Option<LabelLang> {
        match s {
            "de" => Some(LabelLang::De),
            "en" => Some(LabelLang::En),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_rundreise() {
        for l in [LabelLang::De, LabelLang::En] {
            assert_eq!(LabelLang::from_wire(l.wire_name()), Some(l));
        }
        assert_eq!(LabelLang::from_wire("fr"), None);
        assert_eq!(LabelLang::default(), LabelLang::De);
    }
}

//! Deklarative Panels (Plugin-Spec "Panels mit Reglern"): der Host zeichnet,
//! Plugins und die eingebauten Sektionen liefern nur diese Daten.
//! Gespiegelt in WIT `interface ui-types` (`record node`, `variant widget`);
//! `tests/ui.rs` prueft die Variantennamen gegen die WIT-Datei.

use std::fmt;

use crate::LocalizedStr;

pub type ParamId = String;
pub type CommandId = String;
pub type PanelId = String;

/// Hoechstens so viele Knoten je Panel.
pub const MAX_NODES: usize = 64;
/// Hoechstens so viele Zeichen je Beschriftung und Sprache.
pub const MAX_LABEL_CHARS: usize = 64;

/// Ort eines Panels. Wire-Form wie im Manifest (`location = "editor.right"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelLocation {
    EditorRight,
}

impl PanelLocation {
    pub fn as_str(self) -> &'static str {
        match self {
            PanelLocation::EditorRight => "editor.right",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "editor.right" => Some(PanelLocation::EditorRight),
            _ => None,
        }
    }
}

/// WIT `enum choice-style`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChoiceStyle {
    Combo,
    Segmented,
}

impl ChoiceStyle {
    /// WIT-Name des Falls.
    pub fn as_str(self) -> &'static str {
        match self {
            ChoiceStyle::Combo => "combo",
            ChoiceStyle::Segmented => "segmented",
        }
    }
}

/// sRGB-Farbe mit 8 bit je Kanal; Wire-Form `#rrggbb` (WIT `swatch: option<string>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub [u8; 3]);

impl Rgb {
    /// Liest genau `#` plus 6 Hex-Ziffern (Gross- oder Kleinbuchstaben).
    pub fn parse(s: &str) -> Option<Self> {
        let hex = s.strip_prefix('#')?.as_bytes();
        if hex.len() != 6 || !hex.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let byte = |i: usize| {
            // nach der Pruefung oben immer gueltig
            let hi = (hex[i] as char).to_digit(16).unwrap_or(0);
            let lo = (hex[i + 1] as char).to_digit(16).unwrap_or(0);
            (hi * 16 + lo) as u8
        };
        Some(Rgb([byte(0), byte(2), byte(4)]))
    }
}

impl fmt::Display for Rgb {
    /// Schreibt `#rrggbb` in Kleinbuchstaben.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.0;
        write!(f, "#{r:02x}{g:02x}{b:02x}")
    }
}

/// WIT `variant widget`. Reihenfolge und Namen wie in der WIT-Datei.
#[derive(Debug, Clone, PartialEq)]
pub enum Widget {
    /// `swatch`: Farbpunkt neben der Beschriftung (HSL-Kanaele).
    Slider {
        param: ParamId,
        log: bool,
        swatch: Option<Rgb>,
    },
    Stepper {
        param: ParamId,
    },
    Checkbox {
        param: ParamId,
    },
    Choice {
        param: ParamId,
        style: ChoiceStyle,
    },
    Color {
        param: ParamId,
    },
    /// Gleicher Editor wie die Tonkurve.
    Curve {
        param: ParamId,
    },
    Button {
        label: LocalizedStr,
        command: CommandId,
    },
    /// Klartext, nie Markup.
    Label {
        text: LocalizedStr,
    },
    Separator,
    Section {
        title: LocalizedStr,
        collapsible: bool,
        collapsed: bool,
    },
}

impl Widget {
    /// WIT-Name des Falls (kebab-case).
    pub fn kind(&self) -> &'static str {
        match self {
            Widget::Slider { .. } => "slider",
            Widget::Stepper { .. } => "stepper",
            Widget::Checkbox { .. } => "checkbox",
            Widget::Choice { .. } => "choice",
            Widget::Color { .. } => "color",
            Widget::Curve { .. } => "curve",
            Widget::Button { .. } => "button",
            Widget::Label { .. } => "label",
            Widget::Separator => "separator",
            Widget::Section { .. } => "section",
        }
    }

    /// Sichtbarer Text des Widgets, falls es einen traegt.
    pub fn label(&self) -> Option<&LocalizedStr> {
        match self {
            Widget::Button { label, .. } => Some(label),
            Widget::Label { text } => Some(text),
            Widget::Section { title, .. } => Some(title),
            _ => None,
        }
    }
}

/// Knoten im flachen Index-Baum; `parent` zeigt auf einen frueheren `Section`-Knoten.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub parent: Option<u32>,
    pub widget: Widget,
    pub visible: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PanelDesc {
    pub id: PanelId,
    pub title: LocalizedStr,
    pub location: PanelLocation,
    pub after: Option<PanelId>,
    pub nodes: Vec<Node>,
}

/// Verstoss gegen die Panel-Grenzen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelError {
    TooManyNodes {
        count: usize,
    },
    /// `node: None` = Panel-Titel; `lang` = `"en"` oder `"de"`.
    LabelTooLong {
        node: Option<usize>,
        lang: &'static str,
        chars: usize,
    },
    ParentNotBefore {
        node: usize,
        parent: u32,
    },
    ParentNotSection {
        node: usize,
        parent: u32,
    },
}

impl fmt::Display for PanelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PanelError::TooManyNodes { count } => write!(
                f,
                "Panel hat {count} Knoten, erlaubt sind höchstens {MAX_NODES}"
            ),
            PanelError::LabelTooLong { node, lang, chars } => {
                match node {
                    Some(i) => write!(f, "Beschriftung ({lang}) in Knoten {i}")?,
                    None => write!(f, "Panel-Titel ({lang})")?,
                }
                write!(
                    f,
                    " hat {chars} Zeichen, erlaubt sind höchstens {MAX_LABEL_CHARS}"
                )
            }
            PanelError::ParentNotBefore { node, parent } => write!(
                f,
                "Knoten {node} verweist auf Elternknoten {parent}, der nicht vor ihm steht"
            ),
            PanelError::ParentNotSection { node, parent } => write!(
                f,
                "Knoten {node} verweist auf Elternknoten {parent}, der kein Abschnitt ist"
            ),
        }
    }
}

impl std::error::Error for PanelError {}

fn check_label(l: &LocalizedStr, node: Option<usize>) -> Result<(), PanelError> {
    let langs = [("en", Some(l.en.as_str())), ("de", l.de.as_deref())];
    for (lang, text) in langs {
        let chars = text.map_or(0, |t| t.chars().count());
        if chars > MAX_LABEL_CHARS {
            return Err(PanelError::LabelTooLong { node, lang, chars });
        }
    }
    Ok(())
}

impl PanelDesc {
    /// Prueft die Grenzen der Plugin-Spec: hoechstens [`MAX_NODES`] Knoten,
    /// jede Beschriftung (Panel-Titel, Knopf, Label, Abschnitt) je Sprache
    /// hoechstens [`MAX_LABEL_CHARS`] Zeichen, Eltern stehen vorher und sind
    /// Abschnitte. Meldet den ersten Verstoss.
    pub fn check(&self) -> Result<(), PanelError> {
        if self.nodes.len() > MAX_NODES {
            return Err(PanelError::TooManyNodes {
                count: self.nodes.len(),
            });
        }
        check_label(&self.title, None)?;
        for (i, n) in self.nodes.iter().enumerate() {
            if let Some(l) = n.widget.label() {
                check_label(l, Some(i))?;
            }
            if let Some(p) = n.parent {
                let parent = usize::try_from(p)
                    .ok()
                    .filter(|&pi| pi < i)
                    .map(|pi| &self.nodes[pi])
                    .ok_or(PanelError::ParentNotBefore { node: i, parent: p })?;
                if !matches!(parent.widget, Widget::Section { .. }) {
                    return Err(PanelError::ParentNotSection { node: i, parent: p });
                }
            }
        }
        Ok(())
    }
}

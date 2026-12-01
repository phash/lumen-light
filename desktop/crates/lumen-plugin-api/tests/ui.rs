use std::path::PathBuf;

use lumen_plugin_api::ui::{
    ChoiceStyle, MAX_LABEL_CHARS, MAX_NODES, Node, PanelDesc, PanelError, PanelLocation, Rgb,
    Widget,
};
use lumen_plugin_api::{LocalizedStr, WIT_DIR_0_1};
use wit_parser::{Resolve, TypeDefKind};

fn resolve() -> Resolve {
    let mut r = Resolve::default();
    r.push_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(WIT_DIR_0_1))
        .expect("WIT parst");
    r
}

fn wit_type<'a>(r: &'a Resolve, name: &str) -> &'a TypeDefKind {
    let mut hits = r
        .types
        .iter()
        .filter(|(_, t)| t.name.as_deref() == Some(name))
        .filter(|(_, t)| {
            // nur das Interface ui-types, nicht gleichnamige Typen anderswo
            matches!(t.owner, wit_parser::TypeOwner::Interface(i)
                if r.interfaces[i].name.as_deref() == Some("ui-types"))
        });
    let (_, t) = hits.next().unwrap_or_else(|| panic!("Typ {name} fehlt"));
    assert!(hits.next().is_none(), "Typ {name} doppelt");
    &t.kind
}

/// Jede Variante genau einmal; ein neuer Rust-Fall bricht hier den Build.
fn alle_widgets() -> Vec<Widget> {
    let l = LocalizedStr {
        en: "x".into(),
        de: None,
    };
    let v = vec![
        Widget::Slider {
            param: "p".into(),
            log: false,
            swatch: None,
        },
        Widget::Stepper { param: "p".into() },
        Widget::Checkbox { param: "p".into() },
        Widget::Choice {
            param: "p".into(),
            style: ChoiceStyle::Combo,
        },
        Widget::Color { param: "p".into() },
        Widget::Curve { param: "p".into() },
        Widget::Button {
            label: l.clone(),
            command: "c".into(),
        },
        Widget::Label { text: l.clone() },
        Widget::Separator,
        Widget::Section {
            title: l,
            collapsible: true,
            collapsed: false,
        },
    ];
    for w in &v {
        match w {
            Widget::Slider { .. }
            | Widget::Stepper { .. }
            | Widget::Checkbox { .. }
            | Widget::Choice { .. }
            | Widget::Color { .. }
            | Widget::Curve { .. }
            | Widget::Button { .. }
            | Widget::Label { .. }
            | Widget::Separator
            | Widget::Section { .. } => {}
        }
    }
    v
}

#[test]
fn widget_varianten_wie_wit() {
    let r = resolve();
    let TypeDefKind::Variant(v) = wit_type(&r, "widget") else {
        panic!("widget ist keine Variante");
    };
    let wit: Vec<&str> = v.cases.iter().map(|c| c.name.as_str()).collect();
    let rust: Vec<&str> = alle_widgets().iter().map(Widget::kind).collect();
    assert_eq!(rust, wit);

    let TypeDefKind::Record(s) = wit_type(&r, "slider-w") else {
        panic!("slider-w ist kein Record");
    };
    let felder: Vec<&str> = s.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(felder, ["param", "log", "swatch"]);

    let TypeDefKind::Enum(e) = wit_type(&r, "choice-style") else {
        panic!("choice-style ist kein Enum");
    };
    let wit: Vec<&str> = e.cases.iter().map(|c| c.name.as_str()).collect();
    let rust: Vec<&str> = [ChoiceStyle::Combo, ChoiceStyle::Segmented]
        .iter()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(rust, wit);
}

#[test]
fn swatch_format() {
    let c = Rgb::parse("#dc2626").expect("gueltig");
    assert_eq!(c, Rgb([0xdc, 0x26, 0x26]));
    assert_eq!(c.to_string(), "#dc2626");
    assert_eq!(Rgb::parse("#DC2626"), Some(c));
    for bad in [
        "dc2626", "#DC262", "#dc26266", "#gc2626", "", "#", "#+c2626", "#dc262ü",
    ] {
        assert_eq!(Rgb::parse(bad), None, "{bad:?}");
    }
    assert_eq!(Rgb([0, 10, 255]).to_string(), "#000aff");
}

#[test]
fn ort_wire() {
    assert_eq!(PanelLocation::EditorRight.as_str(), "editor.right");
    assert_eq!(
        PanelLocation::parse("editor.right"),
        Some(PanelLocation::EditorRight)
    );
    assert_eq!(PanelLocation::parse("editor.left"), None);
}

fn txt(en: usize, de: Option<usize>) -> LocalizedStr {
    LocalizedStr {
        en: "ä".repeat(en),
        de: de.map(|n| "ß".repeat(n)),
    }
}

fn panel(nodes: Vec<Node>) -> PanelDesc {
    PanelDesc {
        id: "builtin.light".into(),
        title: txt(5, Some(5)),
        location: PanelLocation::EditorRight,
        after: None,
        nodes,
    }
}

fn node(parent: Option<u32>, widget: Widget) -> Node {
    Node {
        parent,
        widget,
        visible: true,
        enabled: true,
    }
}

fn slider() -> Widget {
    Widget::Slider {
        param: "exposure".into(),
        log: false,
        swatch: None,
    }
}

fn section(t: LocalizedStr) -> Widget {
    Widget::Section {
        title: t,
        collapsible: true,
        collapsed: false,
    }
}

#[test]
fn panel_grenzen() {
    assert_eq!(MAX_NODES, 64);
    assert_eq!(MAX_LABEL_CHARS, 64);

    // 64 Knoten gehen, 65 nicht
    let mut nodes = vec![node(None, section(txt(3, None)))];
    nodes.extend((1..64).map(|_| node(Some(0), slider())));
    assert_eq!(panel(nodes.clone()).check(), Ok(()));
    nodes.push(node(Some(0), slider()));
    assert_eq!(
        panel(nodes).check(),
        Err(PanelError::TooManyNodes { count: 65 })
    );

    // Zeichen je Sprache, nicht Bytes und nicht Summe
    let label = |l| panel(vec![node(None, Widget::Label { text: l })]);
    assert_eq!(label(txt(64, Some(64))).check(), Ok(()));
    assert_eq!(
        label(txt(65, None)).check(),
        Err(PanelError::LabelTooLong {
            node: Some(0),
            lang: "en",
            chars: 65
        })
    );
    assert_eq!(
        label(txt(1, Some(65))).check(),
        Err(PanelError::LabelTooLong {
            node: Some(0),
            lang: "de",
            chars: 65
        })
    );
    // Knopf, Abschnitt und Panel-Titel zaehlen auch
    let knopf = panel(vec![node(
        None,
        Widget::Button {
            label: txt(65, None),
            command: "builtin.edit.auto_tone".into(),
        },
    )]);
    assert!(matches!(
        knopf.check(),
        Err(PanelError::LabelTooLong { node: Some(0), .. })
    ));
    assert!(matches!(
        panel(vec![node(None, section(txt(1, Some(65))))]).check(),
        Err(PanelError::LabelTooLong {
            node: Some(0),
            lang: "de",
            ..
        })
    ));
    let mut titel = panel(vec![]);
    titel.title = txt(65, None);
    assert_eq!(
        titel.check(),
        Err(PanelError::LabelTooLong {
            node: None,
            lang: "en",
            chars: 65
        })
    );

    // Eltern: nur rueckwaerts, nur Abschnitte
    let vorwaerts = panel(vec![
        node(Some(1), slider()),
        node(None, section(txt(1, None))),
    ]);
    assert_eq!(
        vorwaerts.check(),
        Err(PanelError::ParentNotBefore { node: 0, parent: 1 })
    );
    let selbst = panel(vec![node(Some(0), section(txt(1, None)))]);
    assert_eq!(
        selbst.check(),
        Err(PanelError::ParentNotBefore { node: 0, parent: 0 })
    );
    let kein_abschnitt = panel(vec![node(None, slider()), node(Some(0), slider())]);
    assert_eq!(
        kein_abschnitt.check(),
        Err(PanelError::ParentNotSection { node: 1, parent: 0 })
    );
    let verschachtelt = panel(vec![
        node(None, section(txt(1, None))),
        node(Some(0), section(txt(1, None))),
        node(Some(1), slider()),
        node(Some(0), Widget::Separator),
    ]);
    assert_eq!(verschachtelt.check(), Ok(()));
}

#[test]
fn fehlertext_deutsch() {
    let e = PanelError::TooManyNodes { count: 65 };
    assert_eq!(
        e.to_string(),
        "Panel hat 65 Knoten, erlaubt sind höchstens 64"
    );
    let e = PanelError::LabelTooLong {
        node: Some(3),
        lang: "de",
        chars: 70,
    };
    assert_eq!(
        e.to_string(),
        "Beschriftung (de) in Knoten 3 hat 70 Zeichen, erlaubt sind höchstens 64"
    );
}

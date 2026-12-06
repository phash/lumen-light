//! Meta-Steuerung der Bibliothek (Plan N6 Task 13, Spec „Meta-Steuerung“):
//! Sterne, Farblabel und Markierung wie Web `MetaControls.tsx`, als eigene
//! Widgets mit `FOCUSABLE` nur bei `focusable = true` (A64).

mod common;

use common::{by_test_id, query_by_test_id};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Popup};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::input::{AppFlags, context_from};
use lumen::library::meta_controls::{PickerState, color_label_picker, flag_buttons, star_rating};
use lumen::ui::ids;
use lumen_core::editor::keys::{EdKey, KeyEvent, Mods, Scope, cmd, key_action};
use lumen_core::library::meta::{ColorLabel, ImageFlag};

const P: &str = "tile-7";

/// Zustand des Testfensters: Eingabewerte, Ausgaben des letzten Klicks.
#[derive(Default)]
struct Fenster {
    rating: Option<u8>,
    label: Option<Option<ColorLabel>>,
    flag: Option<ImageFlag>,
    show_clear: bool,
    show_none: bool,
    focusable: bool,
    picker: PickerState,
    out_rating: Vec<u8>,
    out_label: Vec<Option<ColorLabel>>,
    out_flag: Vec<ImageFlag>,
}

impl Fenster {
    fn neu() -> Self {
        Self {
            focusable: true,
            ..Default::default()
        }
    }
}

/// Testfenster: Knopf davor, die drei Widgets, Knopf danach (Tab-Grenzen).
fn harness(f: Fenster) -> Harness<'static, Fenster> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(480.0, 320.0))
        .with_context_setup(lumen::setup_context)
        .build_ui_state(
            |ui, s: &mut Fenster| {
                ui.add_space(120.0);
                let vor = ui.button("vor");
                lumen::ui::a11y::set_test_id(ui.ctx(), vor.id, "vor");
                if let Some(r) = star_rating(ui, P, s.rating, s.show_clear, s.focusable) {
                    s.out_rating.push(r);
                    s.rating = Some(r);
                }
                if let Some(l) = color_label_picker(ui, P, s.label, s.focusable, &mut s.picker) {
                    s.out_label.push(l);
                    s.label = Some(l);
                }
                if let Some(fl) = flag_buttons(ui, P, s.flag, s.show_none, s.focusable) {
                    s.out_flag.push(fl);
                    s.flag = Some(fl);
                }
                let nach = ui.button("nach");
                lumen::ui::a11y::set_test_id(ui.ctx(), nach.id, "nach");
            },
            f,
        );
    h.run();
    h
}

fn gedrueckt(h: &Harness<'_, Fenster>, id: &str) -> bool {
    by_test_id(h, id).accesskit_node().toggled() == Some(Toggled::True)
}

fn fokus_id(h: &Harness<'_, Fenster>) -> Option<String> {
    h.query(by().predicate(|n| n.is_focused()))
        .and_then(|n| n.accesskit_node().author_id().map(str::to_owned))
}

#[test]
fn sterne_toggle_regel() {
    let mut h = harness(Fenster {
        rating: Some(3),
        ..Fenster::neu()
    });
    for n in 1..=5u8 {
        assert_eq!(
            gedrueckt(&h, &ids::meta_star(P, n)),
            n == 3,
            "nur der aktuelle Stern ist gedrueckt"
        );
    }
    // Klick auf den aktuellen Stern -> 0.
    by_test_id(&h, &ids::meta_star(P, 3)).click();
    h.run();
    assert_eq!(h.state().out_rating, vec![0]);
    // Klick auf einen anderen Stern setzt ihn.
    by_test_id(&h, &ids::meta_star(P, 4)).click();
    h.run();
    assert_eq!(h.state().out_rating, vec![0, 4]);
    assert!(gedrueckt(&h, &ids::meta_star(P, 4)));
    // Ohne show_clear kein Null-Knopf.
    assert!(query_by_test_id(&h, &ids::meta_star(P, 0)).is_none());
}

#[test]
fn sterne_gemischt_klick_setzt() {
    let mut h = harness(Fenster {
        rating: None,
        ..Fenster::neu()
    });
    for n in 1..=5u8 {
        assert!(
            !gedrueckt(&h, &ids::meta_star(P, n)),
            "gemischt: nichts gedrueckt"
        );
    }
    by_test_id(&h, &ids::meta_star(P, 2)).click();
    h.run();
    assert_eq!(h.state().out_rating, vec![2], "gemischt: Klick setzt immer");
}

#[test]
fn sterne_null_knopf() {
    let mut h = harness(Fenster {
        rating: Some(5),
        show_clear: true,
        ..Fenster::neu()
    });
    let null_id = ids::meta_star(P, 0);
    let null = by_test_id(&h, &null_id);
    assert_eq!(
        null.accesskit_node().label().as_deref(),
        Some("Keine Sterne")
    );
    null.click();
    h.run();
    assert_eq!(h.state().out_rating, vec![0]);
}

#[test]
fn label_menue_fokus_zurueck() {
    let mut h = harness(Fenster {
        label: Some(None),
        ..Fenster::neu()
    });
    let ausloeser = ids::meta_label(P);
    assert!(query_by_test_id(&h, &ids::meta_label_menu(P)).is_none());
    assert_eq!(
        by_test_id(&h, &ausloeser)
            .accesskit_node()
            .data()
            .is_expanded(),
        Some(false)
    );
    by_test_id(&h, &ausloeser).click();
    h.run();
    assert!(query_by_test_id(&h, &ids::meta_label_menu(P)).is_some());
    assert_eq!(
        by_test_id(&h, &ausloeser)
            .accesskit_node()
            .data()
            .is_expanded(),
        Some(true)
    );
    // „Keins“ ist bei Some(None) gedrueckt, keine Farbe.
    assert!(gedrueckt(&h, &ids::meta_label_option(P, None)));
    assert!(!gedrueckt(
        &h,
        &ids::meta_label_option(P, Some(ColorLabel::Red))
    ));
    by_test_id(&h, &ids::meta_label_option(P, Some(ColorLabel::Green))).click();
    h.run();
    assert_eq!(h.state().out_label, vec![Some(ColorLabel::Green)]);
    assert!(
        query_by_test_id(&h, &ids::meta_label_menu(P)).is_none(),
        "Wahl schliesst"
    );
    assert!(
        by_test_id(&h, &ausloeser).is_focused(),
        "Fokus am Ausloeser"
    );
    assert_eq!(
        by_test_id(&h, &ausloeser)
            .accesskit_node()
            .label()
            .as_deref(),
        Some("Farblabel: Grün")
    );
    // „Keins“ waehlt das Loeschen.
    by_test_id(&h, &ausloeser).click();
    h.run();
    by_test_id(&h, &ids::meta_label_option(P, None)).click();
    h.run();
    assert_eq!(h.state().out_label, vec![Some(ColorLabel::Green), None]);
}

#[test]
fn label_esc_schliesst_und_verbraucht() {
    let mut h = harness(Fenster::neu());
    by_test_id(&h, &ids::meta_label(P)).click();
    h.run();
    assert!(Popup::is_any_open(&h.ctx));
    // Gemischt: weder eine Farbe noch „Keins“ gedrueckt.
    assert!(!gedrueckt(&h, &ids::meta_label_option(P, None)));
    h.key_press(Key::Escape);
    h.run();
    assert!(query_by_test_id(&h, &ids::meta_label_menu(P)).is_none());
    assert!(!Popup::is_any_open(&h.ctx));
    assert!(
        by_test_id(&h, &ids::meta_label(P)).is_focused(),
        "Fokus zurueck"
    );
    assert!(h.state().out_label.is_empty(), "Esc waehlt nichts");
    // Verbraucht: ein zweiter Ausloeser derselben Taste im selben Frame sieht sie nicht.
    let mut h2 = Harness::builder()
        .with_context_setup(lumen::setup_context)
        .build_ui_state(
            |ui, s: &mut (PickerState, bool)| {
                let _ = color_label_picker(ui, P, Some(None), true, &mut s.0);
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    s.1 = true;
                }
            },
            (PickerState::default(), false),
        );
    h2.run();
    by_test_id(&h2, &ids::meta_label(P)).click();
    h2.run();
    h2.key_press(Key::Escape);
    h2.run();
    assert!(!h2.state().0.open);
    assert!(!h2.state().1, "Esc ist verbraucht");
}

#[test]
fn label_klick_aussen_schliesst() {
    let mut h = harness(Fenster::neu());
    by_test_id(&h, &ids::meta_label(P)).click();
    h.run();
    assert!(query_by_test_id(&h, &ids::meta_label_menu(P)).is_some());
    by_test_id(&h, "nach").click();
    h.run();
    assert!(query_by_test_id(&h, &ids::meta_label_menu(P)).is_none());
    assert!(!h.state().picker.open);
    assert!(h.state().out_label.is_empty());
}

#[test]
fn label_offen_sperrt_einzeltasten() {
    let mut h = harness(Fenster::neu());
    let drei = KeyEvent {
        key: EdKey::Num3,
        pressed: true,
        repeat: false,
        mods: Mods::default(),
    };
    let kontext = |h: &Harness<'_, Fenster>| {
        let mut kc = context_from(
            &h.ctx,
            &AppFlags {
                single_keys_enabled: true,
                ..Default::default()
            },
        );
        kc.view = Scope::Library;
        kc.tile_focused = true;
        kc
    };
    assert_eq!(key_action(&drei, &kontext(&h)), Some(cmd::LIBRARY_RATE_3));
    by_test_id(&h, &ids::meta_label(P)).click();
    h.run();
    let kc = kontext(&h);
    assert!(kc.popup_open, "offenes Menue setzt popup_open");
    assert_eq!(key_action(&drei, &kc), None, "Einzeltaste gesperrt");
    by_test_id(&h, &ids::meta_label_option(P, Some(ColorLabel::Red))).click();
    h.run();
    assert!(!kontext(&h).popup_open);
    assert_eq!(key_action(&drei, &kontext(&h)), Some(cmd::LIBRARY_RATE_3));
}

#[test]
fn flag_toggle() {
    let mut h = harness(Fenster {
        flag: Some(ImageFlag::Pick),
        ..Fenster::neu()
    });
    assert!(gedrueckt(&h, &ids::meta_pick(P)));
    assert!(!gedrueckt(&h, &ids::meta_reject(P)));
    by_test_id(&h, &ids::meta_pick(P)).click();
    h.run();
    assert_eq!(
        h.state().out_flag,
        vec![ImageFlag::None],
        "aktive erneut -> none"
    );
    by_test_id(&h, &ids::meta_reject(P)).click();
    h.run();
    assert_eq!(h.state().out_flag, vec![ImageFlag::None, ImageFlag::Reject]);
    assert!(gedrueckt(&h, &ids::meta_reject(P)));
    // Gemischt: nichts gedrueckt, Klick setzt.
    let mut g = harness(Fenster::neu());
    assert!(!gedrueckt(&g, &ids::meta_pick(P)));
    assert!(!gedrueckt(&g, &ids::meta_reject(P)));
    by_test_id(&g, &ids::meta_pick(P)).click();
    g.run();
    assert_eq!(g.state().out_flag, vec![ImageFlag::Pick]);
    assert!(query_by_test_id(&g, &ids::meta_unflag(P)).is_none());
}

#[test]
fn unflag_knopf() {
    let mut h = harness(Fenster {
        flag: Some(ImageFlag::Reject),
        show_none: true,
        ..Fenster::neu()
    });
    let k_id = ids::meta_unflag(P);
    let k = by_test_id(&h, &k_id);
    assert_eq!(
        k.accesskit_node().label().as_deref(),
        Some("Markierung entfernen")
    );
    k.click();
    h.run();
    assert_eq!(h.state().out_flag, vec![ImageFlag::None]);
}

/// Tab-Durchlauf vom Knopf „vor“ bis „nach“: welche Test-IDs bekommen Fokus?
fn tab_durchlauf(focusable: bool, show: bool) -> Vec<String> {
    let mut h = harness(Fenster {
        focusable,
        show_clear: show,
        show_none: show,
        ..Fenster::neu()
    });
    by_test_id(&h, "vor").focus();
    h.run();
    let mut besucht = Vec::new();
    for _ in 0..20 {
        h.key_press(Key::Tab);
        h.run();
        match fokus_id(&h) {
            Some(id) if id == "nach" => break,
            Some(id) => besucht.push(id),
            None => besucht.push("<kein>".to_owned()),
        }
    }
    besucht
}

#[test]
fn nicht_fokussierbar_nicht_in_tab_reihenfolge() {
    let mit = tab_durchlauf(true, true);
    let erwartet: Vec<String> = (1..=5u8)
        .map(|n| ids::meta_star(P, n))
        .chain([
            ids::meta_star(P, 0),
            ids::meta_label(P),
            ids::meta_pick(P),
            ids::meta_reject(P),
            ids::meta_unflag(P),
        ])
        .collect();
    assert_eq!(mit, erwartet, "focusable = true: alle in Reihenfolge");
    let ohne = tab_durchlauf(false, true);
    assert!(ohne.is_empty(), "focusable = false: keins, war {ohne:?}");
    // Klick wirkt trotzdem (Sense::CLICK).
    let mut h = harness(Fenster {
        focusable: false,
        ..Fenster::neu()
    });
    by_test_id(&h, &ids::meta_star(P, 2)).click();
    h.run();
    assert_eq!(h.state().out_rating, vec![2]);
    assert!(!by_test_id(&h, &ids::meta_star(P, 2)).is_focused());
}

#[test]
fn namen_wie_web() {
    let mut h = harness(Fenster {
        rating: Some(1),
        label: Some(Some(ColorLabel::Purple)),
        flag: Some(ImageFlag::None),
        show_clear: true,
        show_none: true,
        ..Fenster::neu()
    });
    let erwartet = [
        (ids::meta_star(P, 1), "1 Stern"),
        (ids::meta_star(P, 2), "2 Sterne"),
        (ids::meta_star(P, 5), "5 Sterne"),
        (ids::meta_star(P, 0), "Keine Sterne"),
        (ids::meta_label(P), "Farblabel: Lila"),
        (ids::meta_pick(P), "Ausgewählt"),
        (ids::meta_reject(P), "Abgelehnt"),
        (ids::meta_unflag(P), "Markierung entfernen"),
    ];
    for (id, name) in &erwartet {
        let n = by_test_id(&h, id);
        assert_eq!(n.accesskit_node().label().as_deref(), Some(*name), "{id}");
        assert_eq!(n.accesskit_node().role(), Role::Button, "{id}");
    }
    // Test-IDs exakt wie Web (`${testId}-star-${n}` usw.).
    assert_eq!(ids::meta_star(P, 3), "tile-7-star-3");
    assert_eq!(ids::meta_label(P), "tile-7-label");
    assert_eq!(ids::meta_label_menu(P), "tile-7-label-menu");
    assert_eq!(
        ids::meta_label_option(P, Some(ColorLabel::Yellow)),
        "tile-7-label-yellow"
    );
    assert_eq!(ids::meta_label_option(P, None), "tile-7-label-none");
    assert_eq!(ids::meta_pick(P), "tile-7-pick");
    assert_eq!(ids::meta_reject(P), "tile-7-reject");
    assert_eq!(ids::meta_unflag(P), "tile-7-unflag");
    // Gruppen „Bewertung“ und „Markierung“.
    for g in ["Bewertung", "Markierung"] {
        assert!(
            h.query(by().role(Role::Group).label(g)).is_some(),
            "Gruppe {g}"
        );
    }
    // Ohne Label: „Farblabel: keins“; Menue mit Gruppe und Farbnamen.
    h.state_mut().label = Some(None);
    h.run();
    assert_eq!(
        by_test_id(&h, &ids::meta_label(P))
            .accesskit_node()
            .label()
            .as_deref(),
        Some("Farblabel: keins")
    );
    by_test_id(&h, &ids::meta_label(P)).click();
    h.run();
    let menue_id = ids::meta_label_menu(P);
    let menue = by_test_id(&h, &menue_id);
    assert_eq!(
        menue.accesskit_node().label().as_deref(),
        Some("Farblabel wählen")
    );
    assert_eq!(menue.accesskit_node().role(), Role::Group);
    for (l, name) in ColorLabel::ALL
        .iter()
        .zip(["Rot", "Gelb", "Grün", "Blau", "Lila"])
    {
        let n_id = ids::meta_label_option(P, Some(*l));
        let n = by_test_id(&h, &n_id);
        assert_eq!(n.accesskit_node().label().as_deref(), Some(name));
    }
    assert_eq!(
        by_test_id(&h, &ids::meta_label_option(P, None))
            .accesskit_node()
            .label()
            .as_deref(),
        Some("Keins")
    );
}

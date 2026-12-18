//! Preset-Dialog im Editor (Plan N7 Task 12, Spec „Presets im Editor
//! (Dialog)“): Taste `P`, Knopf `editor-presets`, Liste aus dem Katalog,
//! Anwenden-Panel mit Schritt-Checkboxen, Speichern, Ueberschreiben, Loeschen.
//! `FakeCatalog` mit den 20 Default-Presets und einem eigenen (`id 21`, zwei
//! Masken); echte JPEGs, `FakeRenderer`.

mod common;

use common::fake_catalog::Call;
use common::library::{L, echte_bibliothek};
use common::{TempDir, by_test_id};
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::strings;
use lumen::ui::ids;
use lumen_catalog::{
    CatalogEvent, PresetBodyState, PresetDbError, PresetId, PresetOrigin, PresetRow,
};
use lumen_core::adjustments::{Adjustments, ProcessVersion};
use lumen_core::editor::EditorState;
use lumen_core::editor::keys::cmd;
use lumen_core::history::Millis;
use lumen_core::mask::MaskKind;
use lumen_core::presets::{PresetBody, default_presets};
use lumen_core::profile_groups::{GroupKey, groups};
use lumen_core::util::natural::natural_cmp;

// ----- Aufbau -----

/// Body des eigenen Presets 21: Belichtung 0,7, ein Verlauf, eine
/// Radialmaske.
fn eigener_body() -> PresetBody {
    let mut s = EditorState::new();
    s.add_mask(MaskKind::Linear, Millis(1));
    s.add_mask(MaskKind::Radial, Millis(2));
    let mut adjustments = Adjustments::new_image();
    adjustments.exposure = 0.7;
    PresetBody {
        adjustments,
        masks: s.to_edit_state().masks,
        geometry: None,
    }
}

fn zeile_preset(
    id: i64,
    name: &str,
    origin: PresetOrigin,
    key: Option<&str>,
    body: PresetBodyState,
) -> PresetRow {
    PresetRow {
        id: PresetId(id),
        name: name.to_owned(),
        origin,
        builtin_key: key.map(str::to_owned),
        body,
        created_at: 0,
        updated_at: 0,
        remote: None,
    }
}

/// 20 Defaults (IDs 1..=20, „Neutral“ mit einer Maske) + eigenes Preset 21,
/// sortiert wie der Katalog (natuerlich nach Name, dann ID).
fn presets() -> Vec<PresetRow> {
    let mut v: Vec<PresetRow> = default_presets()
        .presets
        .iter()
        .enumerate()
        .map(|(i, d)| {
            zeile_preset(
                i as i64 + 1,
                &d.name,
                PresetOrigin::Default,
                Some(&d.key),
                PresetBodyState::Ok(d.body.clone()),
            )
        })
        .collect();
    assert_eq!(v.len(), 20);
    assert_eq!(v[0].name, "Neutral");
    if let PresetBodyState::Ok(b) = &mut v[0].body {
        b.masks = eigener_body().masks[..1].to_vec();
    }
    v.push(zeile_preset(
        21,
        "Mein Look",
        PresetOrigin::Own,
        None,
        PresetBodyState::Ok(eigener_body()),
    ));
    v.sort_by(|a, b| natural_cmp(&a.name, &b.name).then(a.id.0.cmp(&b.id.0)));
    v
}

struct T {
    l: L,
    _dir: TempDir,
}

/// Bibliothek mit `n` echten JPEGs, Bild 1 im Editor bearbeitbar.
fn editor(name: &str, n: i64) -> T {
    let dir = TempDir::new(name);
    let mut l = echte_bibliothek(&dir, n, |_| {});
    l.oeffne_editor(1);
    T { l, _dir: dir }
}

impl T {
    fn oeffne(&mut self, id: i64) {
        self.l.oeffne_editor(id);
    }

    /// Letzte `list_presets`-Anfrage.
    fn listen_req(&self) -> Option<u64> {
        self.l.fake.calls().iter().rev().find_map(|c| match c {
            Call::ListPresets(r) => Some(*r),
            _ => None,
        })
    }

    fn antworte_liste(&mut self, presets: Vec<PresetRow>) {
        self.l.antworte_presets(presets);
    }

    /// Dialog per `P` oeffnen und die Liste beantworten.
    fn dialog(&mut self) {
        self.l.taste(Key::P, Modifiers::NONE);
        assert!(self.l.a().preset_dialog_open(), "Dialog offen");
        self.antworte_liste(presets());
        assert!(self.l.gibt(ids::PRESET_LIST));
    }

    /// Text tippen (Taste + Text-Ereignis, wie ein echtes Fenster).
    fn tippe(&mut self, s: &str) {
        for ch in s.chars() {
            let key = Key::from_name(&ch.to_uppercase().to_string());
            self.l.schritt(|i| {
                if let Some(key) = key {
                    i.events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    });
                }
                i.events.push(Event::Text(ch.to_string()));
            });
            if let Some(key) = key {
                self.l.schritt(|i| {
                    i.events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed: false,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    })
                });
            }
        }
        self.l.laufen(1);
    }

    fn namensfeld(&mut self, s: &str) {
        self.l.klick_id(ids::PRESET_SAVE_NAME);
        assert_eq!(self.l.fokus_id().as_deref(), Some(ids::PRESET_SAVE_NAME));
        self.tippe(s);
    }

    fn feld(&self) -> String {
        self.l.wert(ids::PRESET_SAVE_NAME)
    }

    fn fokus_im_dialog(&self) -> bool {
        by_test_id(&self.l.h, ids::PRESET_DIALOG)
            .query(by().predicate(|n| n.is_focused()))
            .is_some()
    }

    fn geladen(&self, id: i64) -> bool {
        by_test_id(&self.l.h, &ids::preset_item(PresetId(id)))
            .accesskit_node()
            .is_selected()
            == Some(true)
    }

    fn belichtung(&self) -> f64 {
        self.l.a().state().adjustments.exposure
    }
}

// ----- Oeffnen und Schliessen -----

#[test]
fn p_oeffnet_und_schliesst() {
    let mut t = editor("t12-p", 2);
    assert!(t.l.gibt(ids::EDITOR_PRESETS), "Knopf sichtbar mit Bild");
    assert!(t.l.a().command_env().has_presets);
    t.l.taste(Key::P, Modifiers::NONE);
    assert!(t.l.a().preset_dialog_open());
    assert!(t.l.gibt(ids::PRESET_DIALOG));
    assert_eq!(t.l.text(ids::PRESET_DIALOG_TITLE), "Presets");
    t.l.taste(Key::P, Modifiers::NONE);
    assert!(!t.l.a().preset_dialog_open(), "erneutes P schliesst");
    assert!(!t.l.gibt(ids::PRESET_DIALOG));
    // Knopf und Menue fuehren denselben Befehl aus.
    t.l.klick_id(ids::EDITOR_PRESETS);
    assert!(t.l.a().preset_dialog_open());
    t.l.klick_id(ids::PRESET_CLOSE);
    assert!(!t.l.a().preset_dialog_open());
    assert!(t.l.app().dispatch(cmd::PRESETS_OPEN).is_some());
    t.l.laufen(1);
    assert!(t.l.a().preset_dialog_open());
    // Ohne Bild im Editor: Befehl aus, Knopf versteckt.
    t.l.klick_id(ids::PRESET_CLOSE);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(2);
    let env = t.l.a().command_env();
    assert!(!env.has_presets, "Bibliothek: kein Preset-Dialog");
    assert!(!t.l.a().commands.is_enabled(cmd::PRESETS_OPEN, &env));
    assert!(t.l.app().dispatch(cmd::PRESETS_OPEN).is_none());
    t.l.taste(Key::P, Modifiers::NONE);
    assert!(!t.l.a().preset_dialog_open());
    assert!(!t.l.gibt(ids::EDITOR_PRESETS));
}

/// Abschluss-Review R2 app-data 2 (Spec „Dialoge“): Schliessen gibt den
/// Fokus an den Ausloeser zurueck: nach dem Knopf `editor-presets` an ihn
/// (Esc, „Schließen“, Anwenden, `P`), nach der Taste `P` an den Viewport.
#[test]
fn schliessen_fokus_zurueck_auf_ausloeser() {
    let mut t = editor("r2-preset-fokus", 1);
    let knopf_offen = |t: &mut T| {
        t.l.klick_id(ids::EDITOR_PRESETS);
        assert!(t.l.a().preset_dialog_open());
        t.antworte_liste(presets());
        t.l.laufen(2);
    };
    let fokus = |t: &mut T, ziel: &str, was: &str| {
        assert!(!t.l.a().preset_dialog_open(), "{was}: zu");
        t.l.laufen(3);
        assert_eq!(t.l.fokus_id().as_deref(), Some(ziel), "{was}");
    };
    knopf_offen(&mut t);
    t.l.taste(Key::Escape, Modifiers::NONE);
    fokus(&mut t, ids::EDITOR_PRESETS, "Esc");
    knopf_offen(&mut t);
    t.l.klick_id(ids::PRESET_CLOSE);
    fokus(&mut t, ids::EDITOR_PRESETS, "Schließen");
    knopf_offen(&mut t);
    t.l.klick_id(&ids::preset_apply(PresetId(21)));
    t.l.klick_id(ids::APPLY_CONFIRM);
    fokus(&mut t, ids::EDITOR_PRESETS, "Anwenden");
    knopf_offen(&mut t);
    t.l.taste(Key::P, Modifiers::NONE);
    fokus(&mut t, ids::EDITOR_PRESETS, "P");
    // Taste P: zurueck auf den Viewport.
    t.dialog();
    t.l.laufen(2);
    t.l.taste(Key::Escape, Modifiers::NONE);
    fokus(&mut t, ids::EDITOR_CANVAS, "Taste P, Esc");
}

#[test]
fn alle_ids() {
    let mut t = editor("t12-ids", 1);
    t.dialog();
    for id in [
        ids::PRESET_DIALOG,
        ids::PRESET_DIALOG_TITLE,
        ids::PRESET_CLOSE,
        ids::PRESET_LIST,
        ids::PRESET_IMPORT_INPUT,
        ids::PRESET_SAVE_NAME,
        ids::PRESET_SAVE_CONFIRM,
    ] {
        assert!(t.l.gibt(id), "{id}");
    }
    for p in presets() {
        for id in [
            ids::preset_item(p.id),
            ids::preset_apply(p.id),
            ids::preset_export(p.id),
            ids::preset_delete(p.id),
        ] {
            assert!(t.l.gibt(&id), "{id}");
        }
    }
    assert_eq!(t.l.zaehle("preset-item-"), 21);
    assert!(!t.l.gibt(ids::PRESET_UPDATE), "ohne geladenes Preset");
    t.l.klick_id(&ids::preset_apply(PresetId(21)));
    for id in [
        ids::APPLY_STEP_PANEL,
        ids::APPLY_CANCEL,
        ids::APPLY_CONFIRM,
        ids::STEP_CHECKBOXES,
    ] {
        assert!(t.l.gibt(id), "{id}");
    }
    for g in groups() {
        assert!(t.l.gibt(&ids::step(g.key)), "{:?}", g.key);
    }
    assert_eq!(t.l.zaehle("step-"), 9, "8 Gruppen + step-checkboxes");
    t.l.klick_id(ids::APPLY_CANCEL);
    t.l.klick_id(&ids::preset_delete(PresetId(21)));
    assert!(t.l.gibt(&ids::preset_delete_confirm(PresetId(21))));
    assert!(t.l.gibt(&ids::preset_delete_cancel(PresetId(21))));
    t.l.klick_id(&ids::preset_delete_cancel(PresetId(21)));
    // Mit geladenem Preset: Ueberschreiben.
    t.l.klick_id(&ids::preset_apply(PresetId(21)));
    t.l.klick_id(ids::APPLY_CONFIRM);
    t.l.taste(Key::P, Modifiers::NONE);
    t.antworte_liste(presets());
    assert!(t.l.gibt(ids::PRESET_UPDATE));
}

#[test]
fn laden_dann_liste() {
    let mut t = editor("t12-laden", 1);
    t.l.taste(Key::P, Modifiers::NONE);
    assert!(t.listen_req().is_some(), "Liste angefragt");
    assert!(t.l.gibt(ids::PRESET_LOADING));
    assert_eq!(t.l.text(ids::PRESET_LOADING), "Lädt …");
    assert!(!t.l.gibt(ids::PRESET_LIST));
    t.antworte_liste(presets());
    assert!(!t.l.gibt(ids::PRESET_LOADING));
    let reihenfolge: Vec<String> = by_test_id(&t.l.h, ids::PRESET_LIST)
        .query_all(by().predicate(|n| n.author_id().is_some_and(|a| a.starts_with("preset-item-"))))
        .map(|n| n.accesskit_node().author_id().unwrap().to_owned())
        .collect();
    let erwartet: Vec<String> = presets().iter().map(|p| ids::preset_item(p.id)).collect();
    assert_eq!(reihenfolge, erwartet, "natuerliche Reihenfolge");
    assert!(
        t.l.texte_in(&ids::preset_item(PresetId(21)))
            .iter()
            .any(|s| s == "2 Masken")
    );
    assert!(
        t.l.texte_in(&ids::preset_item(PresetId(1)))
            .iter()
            .any(|s| s == "1 Maske")
    );
    assert!(
        !t.l.texte_in(&ids::preset_item(PresetId(2)))
            .iter()
            .any(|s| s.contains("Maske"))
    );
    // Leer: Hinweis.
    t.l.klick_id(ids::PRESET_CLOSE);
    t.l.taste(Key::P, Modifiers::NONE);
    t.antworte_liste(Vec::new());
    assert!(t.l.hat_text("Keine Presets gespeichert."));
}

#[test]
fn dialog_fokus_start_und_tab_bleibt_drin() {
    let mut t = editor("t12-fokus", 1);
    t.dialog();
    t.l.laufen(2);
    assert_eq!(t.l.fokus_id().as_deref(), Some(ids::PRESET_CLOSE));
    for i in 0..30 {
        t.l.taste(Key::Tab, Modifiers::NONE);
        assert!(t.fokus_im_dialog(), "Tab {i}: {:?}", t.l.fokus_id());
    }
}

#[test]
fn katalog_gesperrt_text() {
    let mut t = editor("t12-busy", 1);
    t.l.taste(Key::P, Modifiers::NONE);
    let req = t.listen_req().unwrap();
    t.l.fake.push(CatalogEvent::PresetFailed {
        req,
        err: PresetDbError::Busy,
    });
    t.l.laufen(2);
    assert_eq!(
        t.l.text(ids::PRESET_ERROR),
        "Katalog ist gerade nicht beschreibbar – bitte erneut versuchen."
    );
    assert!(t.l.a().preset_dialog_open(), "Dialog bleibt offen");
    assert!(!t.l.gibt(ids::PRESET_LOADING));
}

// ----- Anwenden -----

fn haken(t: &T, k: GroupKey) -> bool {
    by_test_id(&t.l.h, &ids::step(k))
        .accesskit_node()
        .toggled()
        .is_some_and(|x| x == egui::accesskit::Toggled::True)
}

#[test]
fn anwenden_panel_defaults_bei_jedem_oeffnen() {
    let mut t = editor("t12-defaults", 1);
    t.dialog();
    for runde in 0..2 {
        t.l.klick_id(&ids::preset_apply(PresetId(21)));
        assert_eq!(
            t.l.text(ids::APPLY_STEP_TITLE),
            "„Mein Look“ anwenden",
            "Runde {runde}"
        );
        for g in groups() {
            let bildspezifisch = matches!(g.key, GroupKey::Crop | GroupKey::Lens);
            assert_eq!(
                haken(&t, g.key),
                !bildspezifisch,
                "{:?} Runde {runde}",
                g.key
            );
            // Name der Checkbox selbst (Text steckt im Knoten, keine Kinder).
            let text = t.l.text(&ids::step(g.key));
            assert_eq!(
                text.contains("(bildspezifisch)"),
                bildspezifisch,
                "{:?}: {text:?}",
                g.key
            );
        }
        // Aendern, dann abbrechen: beim naechsten Oeffnen wieder Standard.
        t.l.klick_id(&ids::step(GroupKey::Tone));
        t.l.klick_id(&ids::step(GroupKey::Crop));
        assert!(!haken(&t, GroupKey::Tone));
        assert!(haken(&t, GroupKey::Crop));
        t.l.klick_id(ids::APPLY_CANCEL);
        assert!(!t.l.gibt(ids::APPLY_STEP_PANEL));
    }
}

#[test]
fn bestaetigen_aus_ohne_gruppe() {
    let mut t = editor("t12-ohne", 1);
    t.dialog();
    t.l.klick_id(&ids::preset_apply(PresetId(21)));
    for g in groups().iter().filter(|g| g.default_enabled) {
        t.l.klick_id(&ids::step(g.key));
    }
    assert!(
        by_test_id(&t.l.h, ids::APPLY_CONFIRM)
            .accesskit_node()
            .is_disabled()
    );
    let vorher = t.belichtung();
    t.l.klick_id(ids::APPLY_CONFIRM);
    assert!(t.l.gibt(ids::APPLY_STEP_PANEL), "nichts passiert");
    assert_eq!(t.belichtung(), vorher);
    t.l.klick_id(&ids::step(GroupKey::Tone));
    assert!(
        !by_test_id(&t.l.h, ids::APPLY_CONFIRM)
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn esc_schliesst_nur_panel() {
    let mut t = editor("t12-esc", 1);
    t.dialog();
    t.l.klick_id(&ids::preset_apply(PresetId(21)));
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.l.gibt(ids::APPLY_STEP_PANEL), "Panel zu");
    assert!(t.l.a().preset_dialog_open(), "Dialog bleibt");
    t.l.klick_id(&ids::preset_delete(PresetId(21)));
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(
        !t.l.gibt(&ids::preset_delete_confirm(PresetId(21))),
        "Bestaetigung zu"
    );
    assert!(t.l.a().preset_dialog_open(), "Dialog bleibt");
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.l.a().preset_dialog_open(), "dann der Dialog");
}

#[test]
fn anwenden_ein_undo_schritt_und_loaded() {
    let mut t = editor("t12-undo", 1);
    assert_eq!(t.belichtung(), 0.0);
    t.dialog();
    t.l.klick_id(&ids::preset_apply(PresetId(21)));
    t.l.klick_id(ids::APPLY_CONFIRM);
    assert!(!t.l.a().preset_dialog_open(), "Dialog zu");
    assert_eq!(t.belichtung(), 0.7);
    assert_eq!(t.l.a().state().masks.len(), 2, "Masken-Gruppe an");
    assert_eq!(t.l.a().loaded_preset_id(), Some(PresetId(21)));
    assert_eq!(t.l.a().announcement(), "Preset „Mein Look“ angewendet");
    t.l.taste(Key::P, Modifiers::NONE);
    t.antworte_liste(presets());
    assert!(t.geladen(21));
    assert!(!t.geladen(1));
    t.l.klick_id(ids::PRESET_CLOSE);
    t.l.app().dispatch(cmd::EDIT_UNDO);
    t.l.laufen(1);
    assert_eq!(t.belichtung(), 0.0, "ein Undo-Schritt");
    assert!(t.l.a().state().masks.is_empty());
}

// ----- Speichern -----

fn erstellt(t: &T) -> Vec<(String, PresetBody)> {
    t.l.fake.created_presets()
}

#[test]
fn speichern_body_mit_expliziter_pv() {
    let mut t = editor("t12-speichern", 1);
    t.l.app()
        .set_adjustment(lumen_core::adjustments::AdjustmentKey::Exposure, 0.4);
    t.l.laufen(1);
    t.dialog();
    t.namensfeld("Neu");
    assert_eq!(t.feld(), "Neu");
    t.l.klick_id(ids::PRESET_SAVE_CONFIRM);
    let e = erstellt(&t);
    assert_eq!(e.len(), 1);
    let (name, body) = &e[0];
    assert_eq!(name, "Neu");
    assert_eq!(body.adjustments.exposure, 0.4);
    assert_eq!(
        body.adjustments.process_version,
        Some(ProcessVersion::V2),
        "PV explizit"
    );
    let g = body.geometry.as_ref().expect("Geometrie");
    let s = t.l.a().state().to_edit_state();
    assert_eq!(g.crop, s.crop);
    assert_eq!(g.lens_correction, s.lens_correction);
    assert_eq!(g.straighten_angle, s.straighten_angle);
    assert_eq!(
        t.l.fake
            .count(|c| matches!(c, Call::CreatePreset(n, PresetOrigin::Own, _) if n == "Neu")),
        1
    );
    // Erfolg: Feld leer, Liste neu, neues Preset geladen.
    let req =
        t.l.fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::CreatePreset(_, _, r) => Some(*r),
                _ => None,
            })
            .unwrap();
    let listen_vorher = t.l.fake.count(|c| matches!(c, Call::ListPresets(_)));
    t.l.fake.push(CatalogEvent::PresetCreated {
        req,
        preset: zeile_preset(
            22,
            "Neu",
            PresetOrigin::Own,
            None,
            PresetBodyState::Ok(body.clone()),
        ),
    });
    t.l.laufen(2);
    assert_eq!(t.feld(), "");
    assert_eq!(t.l.a().loaded_preset_id(), Some(PresetId(22)));
    assert!(t.l.fake.count(|c| matches!(c, Call::ListPresets(_))) > listen_vorher);
}

#[test]
fn speichern_leer_und_vergeben_fehlertexte() {
    let mut t = editor("t12-fehler", 1);
    t.dialog();
    assert!(
        by_test_id(&t.l.h, ids::PRESET_SAVE_CONFIRM)
            .accesskit_node()
            .is_disabled(),
        "Speichern aus ohne Namen"
    );
    // Enter im leeren Feld: Fehlertext.
    t.namensfeld("  ");
    t.l.taste(Key::Enter, Modifiers::NONE);
    assert_eq!(t.l.text(ids::PRESET_ERROR), "Name darf nicht leer sein.");
    assert!(erstellt(&t).is_empty());
    // Nur U+FEFF gilt wie im Web (`name.trim()`) als leer (Review R1).
    t.namensfeld("\u{feff}");
    assert!(t.feld().ends_with('\u{feff}'), "{:?}", t.feld());
    assert!(
        by_test_id(&t.l.h, ids::PRESET_SAVE_CONFIRM)
            .accesskit_node()
            .is_disabled(),
        "Speichern aus bei U+FEFF"
    );
    t.l.taste(Key::Enter, Modifiers::NONE);
    assert_eq!(t.l.text(ids::PRESET_ERROR), "Name darf nicht leer sein.");
    assert!(erstellt(&t).is_empty());
    // Vergeben.
    t.namensfeld("Portrait");
    t.l.taste(Key::Enter, Modifiers::NONE);
    assert_eq!(erstellt(&t).len(), 1, "Enter speichert");
    let req =
        t.l.fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::CreatePreset(_, _, r) => Some(*r),
                _ => None,
            })
            .unwrap();
    t.l.fake.push(CatalogEvent::PresetFailed {
        req,
        err: PresetDbError::NameTaken,
    });
    t.l.laufen(2);
    assert_eq!(
        t.l.text(ids::PRESET_ERROR),
        "Ein Preset mit diesem Namen existiert bereits."
    );
    assert!(t.l.a().preset_dialog_open());
}

#[test]
fn einzeltasten_im_namensfeld_gesperrt() {
    let mut t = editor("t12-tasten", 1);
    t.dialog();
    let vorher = t.l.a().dispatch_log().len();
    t.namensfeld("3P");
    assert_eq!(t.feld(), "3P", "nur Text");
    assert!(
        t.l.a().dispatch_log()[vorher..].is_empty(),
        "{:?}",
        &t.l.a().dispatch_log()[vorher..]
    );
    assert!(t.l.a().preset_dialog_open(), "P schliesst nicht");
}

#[test]
fn ueberschreiben_nur_mit_loaded() {
    let mut t = editor("t12-ueber", 1);
    t.dialog();
    assert!(!t.l.gibt(ids::PRESET_UPDATE));
    t.l.klick_id(&ids::preset_apply(PresetId(21)));
    t.l.klick_id(ids::APPLY_CONFIRM);
    t.l.app()
        .set_adjustment(lumen_core::adjustments::AdjustmentKey::Exposure, 1.25);
    t.l.laufen(1);
    t.l.taste(Key::P, Modifiers::NONE);
    t.antworte_liste(presets());
    assert_eq!(t.l.text(ids::PRESET_UPDATE), "„Mein Look“ überschreiben");
    t.l.klick_id(ids::PRESET_UPDATE);
    let ersetzt = t.l.fake.replaced_presets();
    assert_eq!(ersetzt.len(), 1);
    assert_eq!(ersetzt[0].0, PresetId(21));
    assert_eq!(ersetzt[0].1.adjustments.exposure, 1.25);
    assert!(ersetzt[0].1.adjustments.process_version.is_some());
    assert!(erstellt(&t).is_empty(), "Name bleibt, kein neues Preset");
}

// ----- Loeschen -----

#[test]
fn loeschen_zweistufig_fokus_titel() {
    let mut t = editor("t12-loeschen", 1);
    t.dialog();
    t.l.klick_id(&ids::preset_delete(PresetId(21)));
    assert!(t.l.hat_text("Endgültig löschen?"));
    assert_eq!(
        t.l.text(&ids::preset_delete_confirm(PresetId(21))),
        "„Mein Look“ endgültig löschen"
    );
    t.l.laufen(1);
    assert_eq!(
        t.l.fokus_id(),
        Some(ids::preset_delete_confirm(PresetId(21))),
        "Bestaetigung hat den Fokus"
    );
    assert_eq!(t.l.fake.count(|c| matches!(c, Call::DeletePreset(..))), 0);
    t.l.klick_id(&ids::preset_delete_confirm(PresetId(21)));
    let req =
        t.l.fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::DeletePreset(PresetId(21), r) => Some(*r),
                _ => None,
            })
            .expect("geloescht");
    t.l.fake.push(CatalogEvent::PresetDeleted {
        req,
        id: PresetId(21),
    });
    t.l.laufen(2);
    assert!(!t.l.gibt(&ids::preset_item(PresetId(21))), "Zeile weg");
    t.l.laufen(1);
    assert_eq!(t.l.fokus_id().as_deref(), Some(ids::PRESET_DIALOG_TITLE));
}

#[test]
fn beschaedigte_zeile_nur_loeschen_export() {
    let mut t = editor("t12-kaputt", 1);
    t.l.taste(Key::P, Modifiers::NONE);
    let mut v = presets();
    v.push(zeile_preset(
        30,
        "Kaputt",
        PresetOrigin::Own,
        None,
        PresetBodyState::Damaged("{".into()),
    ));
    v.push(zeile_preset(
        31,
        "Zukunft",
        PresetOrigin::Own,
        None,
        PresetBodyState::Newer("{}".into()),
    ));
    t.antworte_liste(v);
    for (id, text) in [
        (
            30,
            "Preset beschädigt – nur Löschen und YAML-Export möglich",
        ),
        (31, "Preset stammt aus einer neueren Lumen-Version"),
    ] {
        let p = PresetId(id);
        assert!(
            t.l.texte_in(&ids::preset_item(p)).iter().any(|s| s == text),
            "{id}"
        );
        assert!(
            by_test_id(&t.l.h, &ids::preset_apply(p))
                .accesskit_node()
                .is_disabled()
        );
        // YAML-Export der Rohdaten bleibt moeglich (Task 13).
        assert!(
            !by_test_id(&t.l.h, &ids::preset_export(p))
                .accesskit_node()
                .is_disabled()
        );
        assert!(
            !by_test_id(&t.l.h, &ids::preset_delete(p))
                .accesskit_node()
                .is_disabled()
        );
    }
    t.l.klick_id(&ids::preset_apply(PresetId(30)));
    assert!(!t.l.gibt(ids::APPLY_STEP_PANEL));
}

#[test]
fn loaded_reset_bei_bildwechsel() {
    let mut t = editor("t12-wechsel", 2);
    t.dialog();
    t.l.klick_id(&ids::preset_apply(PresetId(21)));
    t.l.klick_id(ids::APPLY_CONFIRM);
    assert_eq!(t.l.a().loaded_preset_id(), Some(PresetId(21)));
    t.oeffne(2);
    assert_eq!(t.l.a().loaded_preset_id(), None);
    t.l.taste(Key::P, Modifiers::NONE);
    t.antworte_liste(presets());
    assert!(!t.geladen(21));
    assert!(!t.l.gibt(ids::PRESET_UPDATE));
}

#[test]
fn hilfe_editor_zeile_p() {
    let mut t = editor("t12-hilfe", 1);
    t.l.app().dispatch(cmd::HELP_SHORTCUTS);
    t.l.laufen(2);
    assert!(t.l.hat_text("Preset-Dialog ein/aus"));
    assert!(t.l.hat_text(strings::CMD_PRESETS_OPEN));
    let zeile = lumen_core::editor::keys::shortcut_table(lumen_core::editor::keys::Scope::Editor)
        .into_iter()
        .find(|z| z.command == cmd::PRESETS_OPEN)
        .expect("Zeile P");
    assert_eq!(zeile.keys, "P");
    assert_eq!(zeile.condition, "Preset-Dialog ein/aus");
}

// ----- Fix-Runde 1: nicht bearbeitbares Bild, YAML aus, Hoehe, Antworten -----

/// Decoder, der eine Vorschau liefert und den Decode bis zum Abbruch
/// anhaelt (Bild bleibt in `Stage::Preview`).
struct HalteDecoder;

const HALTE_KENNUNG: &[u8] = b"LUMENT12HALT";

impl lumen_raw::Decoder for HalteDecoder {
    fn id(&self) -> &str {
        "lumen-t12-halt"
    }

    fn probe(&self, head: &[u8], _ext: &str) -> lumen_raw::Claim {
        if head.len() > 4 + HALTE_KENNUNG.len()
            && &head[4..4 + HALTE_KENNUNG.len()] == HALTE_KENNUNG
        {
            lumen_raw::Claim::Primary
        } else {
            lumen_raw::Claim::No
        }
    }

    fn embedded_preview(
        &self,
        _src: &lumen_raw::RawSource,
        _min: u32,
    ) -> Result<Option<Vec<u8>>, lumen_raw::RawError> {
        let img =
            image::RgbImage::from_fn(32, 24, |x, y| image::Rgb([x as u8 * 8, y as u8 * 8, 90]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        Ok(Some(out.into_inner()))
    }

    fn decode(
        &self,
        _src: &lumen_raw::RawSource,
        _mode: lumen_raw::DecodeMode,
        cx: &lumen_raw::TaskCx,
        _out: &mut dyn lumen_raw::ImageSink,
    ) -> Result<lumen_raw::RawMeta, lumen_raw::RawError> {
        while !cx.is_cancelled() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Err(lumen_raw::RawError::Cancelled)
    }
}

/// Editor mit Bild 1 als angehaltenem RAW (nur Vorschau).
fn editor_vorschau(name: &str) -> T {
    let dir = TempDir::new(name);
    let mut z = common::library::zeile(1);
    z.path = dir.join("halt.NEF");
    let mut b = b"II*\0".to_vec();
    b.extend_from_slice(HALTE_KENNUNG);
    b.resize(256, 0);
    std::fs::write(&z.path, b).unwrap();
    let mut l = common::library::bibliothek_ids(
        vec![lumen_catalog::ImageId(1)],
        common::library::Aufbau {
            zeilen: [(1, z)].into_iter().collect(),
            deps: Box::new(|d| {
                let mut r = lumen_raw::DecoderRegistry::with_builtin();
                r.register(std::sync::Arc::new(HalteDecoder), 10);
                d.registry = std::sync::Arc::new(r);
            }),
            ..Default::default()
        },
    );
    l.oeffne_editor_bis(1, lumen::session::Stage::Preview);
    T { l, _dir: dir }
}

fn aus(t: &T, id: &str) -> bool {
    by_test_id(&t.l.h, id).accesskit_node().is_disabled()
}

#[test]
fn vorschau_anwenden_und_speichern_aus() {
    let mut t = editor_vorschau("t12-vorschau");
    let vorher = t.l.a().state().to_edit_state();
    t.dialog();
    assert_eq!(t.l.a().stage(), lumen::session::Stage::Preview);
    assert!(t.l.hat_text(strings::PRESET_NOT_EDITABLE), "Hinweis");
    assert!(aus(&t, &ids::preset_apply(PresetId(21))));
    // Liste und Loeschen bleiben.
    assert!(!aus(&t, &ids::preset_delete(PresetId(21))));
    t.l.klick_id(&ids::preset_apply(PresetId(21)));
    assert!(!t.l.gibt(ids::APPLY_STEP_PANEL), "kein Anwenden-Panel");
    t.namensfeld("Neu");
    assert!(aus(&t, ids::PRESET_SAVE_CONFIRM));
    t.l.klick_id(ids::PRESET_SAVE_CONFIRM);
    t.l.taste(Key::Enter, Modifiers::NONE);
    assert_eq!(t.l.fake.count(|c| matches!(c, Call::CreatePreset(..))), 0);
    assert!(erstellt(&t).is_empty(), "kein Preset");
    assert_eq!(t.l.a().state().to_edit_state(), vorher, "kein Edit");
    assert_eq!(t.l.a().loaded_preset_id(), None);
    // Ohne geladenes Preset gibt es kein Ueberschreiben; der Knopf waere
    // ebenso aus (gleiche Bedingung).
    assert!(!t.l.gibt(ids::PRESET_UPDATE));
}

#[test]
fn yaml_knoepfe_an() {
    let mut t = editor("t12-yaml", 1);
    t.dialog();
    // Task 13: Export und Import an (Ablauf in `preset_yaml.rs`).
    assert!(!aus(&t, &ids::preset_export(PresetId(21))));
    assert!(!aus(&t, ids::PRESET_IMPORT_INPUT));
    assert!(
        !aus(&t, &ids::preset_apply(PresetId(21))),
        "bearbeitbar: an"
    );
    assert!(!t.l.hat_text(strings::PRESET_NOT_EDITABLE));
}

#[test]
fn liste_schrumpft_auf_inhalt_und_steht() {
    let mut t = editor("t12-hoehe", 1);
    t.l.taste(Key::P, Modifiers::NONE);
    let zwei: Vec<PresetRow> = presets().into_iter().take(2).collect();
    t.antworte_liste(zwei);
    let klein = by_test_id(&t.l.h, ids::PRESET_DIALOG).rect();
    t.l.laufen(1);
    assert_eq!(
        by_test_id(&t.l.h, ids::PRESET_DIALOG).rect(),
        klein,
        "steht"
    );
    t.l.klick_id(ids::PRESET_CLOSE);
    t.dialog();
    let gross = by_test_id(&t.l.h, ids::PRESET_DIALOG).rect();
    assert!(
        klein.height() + 100.0 < gross.height(),
        "{klein:?} {gross:?}"
    );
    assert!(
        gross.height() <= 760.0 - 300.0 + 200.0,
        "gedeckelt: {gross:?}"
    );
    t.l.laufen(1);
    assert_eq!(
        by_test_id(&t.l.h, ids::PRESET_DIALOG).rect(),
        gross,
        "steht"
    );
}

#[test]
fn neu_laden_haelt_hoehe() {
    let mut t = editor("t12-hoehe-neu", 1);
    t.l.taste(Key::P, Modifiers::NONE);
    let zwei: Vec<PresetRow> = presets().into_iter().take(2).collect();
    t.antworte_liste(zwei.clone());
    let vorher = by_test_id(&t.l.h, ids::PRESET_DIALOG).rect();
    t.namensfeld("Neu");
    t.l.klick_id(ids::PRESET_SAVE_CONFIRM);
    let req = letzter_create(&t);
    let neu = zeile_preset(
        22,
        "Neu",
        PresetOrigin::Own,
        None,
        PresetBodyState::Ok(eigener_body()),
    );
    t.l.fake.push(CatalogEvent::PresetCreated {
        req,
        preset: neu.clone(),
    });
    t.l.laufen(2);
    // Liste neu angefragt; bis zur Antwort steht der Dialog (3 Zeilen).
    let waehrend = by_test_id(&t.l.h, ids::PRESET_DIALOG).rect();
    assert!(waehrend.height() > vorher.height());
    t.l.laufen(1);
    assert_eq!(by_test_id(&t.l.h, ids::PRESET_DIALOG).rect(), waehrend);
    let mut drei = zwei;
    drei.push(neu);
    t.antworte_liste(drei);
    assert_eq!(by_test_id(&t.l.h, ids::PRESET_DIALOG).rect(), waehrend);
}

#[test]
fn listenfehler_ohne_leer_hinweis() {
    let mut t = editor("t12-listfehler", 1);
    t.l.taste(Key::P, Modifiers::NONE);
    let req = t.listen_req().unwrap();
    t.l.fake.push(CatalogEvent::PresetFailed {
        req,
        err: PresetDbError::Busy,
    });
    t.l.laufen(2);
    assert_eq!(t.l.text(ids::PRESET_ERROR), PresetDbError::Busy.text());
    assert!(!t.l.hat_text(strings::PRESET_EMPTY));
}

fn letzter_create(t: &T) -> u64 {
    t.l.fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::CreatePreset(_, _, r) => Some(*r),
            _ => None,
        })
        .unwrap()
}

#[test]
fn antwort_nach_schliessen_geht_nicht_verloren() {
    // Fehler: Banner statt stillem Verwerfen.
    let mut t = editor("t12-zu-fehler", 1);
    t.dialog();
    t.namensfeld("Neu");
    t.l.klick_id(ids::PRESET_SAVE_CONFIRM);
    let req = letzter_create(&t);
    t.l.klick_id(ids::PRESET_CLOSE);
    assert!(!t.l.a().preset_dialog_open());
    t.l.fake.push(CatalogEvent::PresetFailed {
        req,
        err: PresetDbError::NameTaken,
    });
    t.l.laufen(2);
    assert!(
        t.l.a()
            .banners()
            .iter()
            .any(|b| b.kind == lumen::session::BannerKind::Error
                && b.text == PresetDbError::NameTaken.text()),
        "{:?}",
        t.l.a().banners()
    );
    // Erfolg: das neue Preset gilt als geladen.
    let mut t = editor("t12-zu-ok", 1);
    t.dialog();
    t.namensfeld("Neu");
    t.l.klick_id(ids::PRESET_SAVE_CONFIRM);
    let req = letzter_create(&t);
    t.l.klick_id(ids::PRESET_CLOSE);
    t.l.fake.push(CatalogEvent::PresetCreated {
        req,
        preset: zeile_preset(
            22,
            "Neu",
            PresetOrigin::Own,
            None,
            PresetBodyState::Ok(eigener_body()),
        ),
    });
    t.l.laufen(2);
    assert_eq!(t.l.a().loaded_preset_id(), Some(PresetId(22)));
}

#[test]
fn preset_ohne_pv_laesst_bild_pv() {
    // Web: Preset-PV null laesst die PV des Bildes unangetastet.
    let mut t = editor("t12-pv", 1);
    t.l.app().set_process_version(ProcessVersion::V1);
    t.l.laufen(1);
    t.dialog();
    // Erste (sichtbare) Zeile der Liste.
    let erste = presets().into_iter().next().unwrap();
    let PresetBodyState::Ok(b) = &erste.body else {
        unreachable!()
    };
    assert_eq!(
        b.adjustments.process_version, None,
        "Default-Preset ohne PV"
    );
    t.l.klick_id(&ids::preset_apply(erste.id));
    t.l.klick_id(ids::APPLY_CONFIRM);
    assert_eq!(t.l.a().loaded_preset_id(), Some(erste.id));
    assert_eq!(
        t.l.a().state().adjustments.process_version,
        Some(ProcessVersion::V1)
    );
}

// ----- Fix-Runde 2: Zuordnung der Antworten, Doppel-Speichern, Warteschlange -----

fn neu_22() -> PresetRow {
    zeile_preset(
        22,
        "Neu",
        PresetOrigin::Own,
        None,
        PresetBodyState::Ok(eigener_body()),
    )
}

#[test]
fn speicher_antwort_nach_bildwechsel_laedt_nichts() {
    let mut t = editor("t12-speicher-wechsel", 2);
    t.dialog();
    t.namensfeld("Neu");
    t.l.klick_id(ids::PRESET_SAVE_CONFIRM);
    let req = letzter_create(&t);
    t.oeffne(2);
    t.l.fake.push(CatalogEvent::PresetCreated {
        req,
        preset: neu_22(),
    });
    t.l.laufen(2);
    assert_eq!(
        t.l.a().loaded_preset_id(),
        None,
        "neues Bild: nichts geladen"
    );
    if !t.l.a().preset_dialog_open() {
        t.l.taste(Key::P, Modifiers::NONE);
    }
    let mut v = presets();
    v.push(neu_22());
    t.antworte_liste(v);
    assert!(t.l.gibt(&ids::preset_item(PresetId(22))), "Preset angelegt");
    assert!(!t.l.gibt(ids::PRESET_UPDATE), "kein Ueberschreiben");
}

/// Ein Frame mit Enter im Namensfeld und Klick auf „Speichern“.
fn enter_und_klick(t: &mut T) {
    let p = by_test_id(&t.l.h, ids::PRESET_SAVE_CONFIRM).rect().center();
    t.l.schritt(|i| i.events.push(Event::PointerMoved(p)));
    t.l.schritt(|i| {
        i.events.push(Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        for gedrueckt in [true, false] {
            i.events.push(Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: gedrueckt,
                modifiers: Modifiers::NONE,
            });
        }
    });
    t.l.laufen(2);
}

#[test]
fn enter_und_klick_ein_preset() {
    let mut t = editor("t12-doppelt", 1);
    t.dialog();
    t.namensfeld("Neu");
    enter_und_klick(&mut t);
    assert_eq!(
        t.l.fake.count(|c| matches!(c, Call::CreatePreset(..))),
        1,
        "genau ein Auftrag"
    );
    let req = letzter_create(&t);
    t.l.fake.push(CatalogEvent::PresetCreated {
        req,
        preset: neu_22(),
    });
    t.l.laufen(2);
    assert_eq!(t.l.a().loaded_preset_id(), Some(PresetId(22)));
}

/// Klick auf `id` bis zum Loslassen; die Aktion ist eingereiht, aber
/// `logic()` lief noch nicht.
fn klick_ohne_logic(t: &mut T, id: &str) {
    let p = by_test_id(&t.l.h, id).rect().center();
    t.l.schritt(|i| i.events.push(Event::PointerMoved(p)));
    for gedrueckt in [true, false] {
        t.l.schritt(|i| {
            i.events.push(Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: gedrueckt,
                modifiers: Modifiers::NONE,
            })
        });
    }
}

#[test]
fn eingereihte_aktion_verfaellt_bei_bildwechsel_und_schliessen() {
    for schliessen in [false, true] {
        let mut t = editor("t12-queue", 2);
        t.dialog();
        // Erste (sichtbare) Zeile.
        let erste = presets()[0].id;
        t.l.klick_id(&ids::preset_delete(erste));
        klick_ohne_logic(&mut t, &ids::preset_delete_confirm(erste));
        if schliessen {
            t.l.app().dispatch(cmd::PRESETS_OPEN);
            assert!(!t.l.a().preset_dialog_open());
        } else {
            t.l.app().open_catalog_image(lumen_catalog::ImageId(2));
        }
        t.l.laufen(2);
        assert_eq!(
            t.l.fake.count(|c| matches!(c, Call::DeletePreset(..))),
            0,
            "schliessen={schliessen}"
        );
    }
}

#[test]
fn fehler_aus_altem_dialog_faerbt_neuen_nicht() {
    let mut t = editor("t12-alt", 1);
    t.dialog();
    t.namensfeld("Neu");
    t.l.klick_id(ids::PRESET_SAVE_CONFIRM);
    let req = letzter_create(&t);
    t.l.klick_id(ids::PRESET_CLOSE);
    t.dialog();
    t.l.fake.push(CatalogEvent::PresetFailed {
        req,
        err: PresetDbError::NameTaken,
    });
    t.l.laufen(2);
    assert!(!t.l.gibt(ids::PRESET_ERROR), "neuer Dialog ohne Fehler");
    assert!(
        t.l.a()
            .banners()
            .iter()
            .any(|b| b.kind == lumen::session::BannerKind::Error
                && b.text == PresetDbError::NameTaken.text())
    );
}

#[test]
fn lange_liste_scrollt_letzte_zeile_erreichbar() {
    let mut t = editor("t12-scroll", 1);
    t.dialog();
    let letzte = presets().last().unwrap().id;
    let fuss = by_test_id(&t.l.h, ids::PRESET_IMPORT_INPUT).rect().top();
    let vorher = by_test_id(&t.l.h, &ids::preset_apply(letzte)).rect();
    assert!(vorher.center().y > fuss, "letzte Zeile zunaechst verdeckt");
    by_test_id(&t.l.h, &ids::preset_apply(letzte)).scroll_to_me();
    t.l.laufen(3);
    let nachher = by_test_id(&t.l.h, &ids::preset_apply(letzte)).rect();
    assert!(nachher.bottom() <= fuss, "{nachher:?} vor {fuss}");
    t.l.klick_id(&ids::preset_apply(letzte));
    assert!(t.l.gibt(ids::APPLY_STEP_PANEL));
}

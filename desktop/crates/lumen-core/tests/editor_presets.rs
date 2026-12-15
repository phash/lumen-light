//! `EditorState::apply_profile_groups` gegen die Referenzvektoren aus
//! `frontend/scripts/vectors/editor_presets.ts` (echter Zustand-Store,
//! `applyProfileGroups`, `store.ts:550-580`): Klemmen von Crop/Winkel/Linse,
//! PV-Normalisierung, Maskenauswahl weg, genau ein Undo-Schritt.
mod common;

use common::{Fixture, cases, json_eq};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::EditorState;
use lumen_core::history::Millis;
use lumen_core::profile_groups::{GroupKey, GroupSet};
use serde_json::{Value, json};

/// Spec "Vektoren gegen TS": hoechstens 40 KB fuer diese Fixture.
const MAX_FIXTURE_BYTES: usize = 40_000;

const FIXTURE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/editor_presets.json"
));

fn fx() -> Fixture {
    common::parse("editor_presets", FIXTURE)
}

fn wire(v: &Value) -> ImageEditState {
    serde_json::from_value(v.clone()).expect("Wire-Stand")
}

fn stand(st: &EditorState) -> Value {
    serde_json::to_value(st.to_edit_state()).expect("Stand")
}

fn auswahl(st: &EditorState) -> Value {
    st.selected_mask()
        .and_then(|m| st.masks.iter().position(|x| x.id == m.id))
        .map_or(Value::Null, |i| json!(i))
}

/// Spielt einen Fall wie der Exporter: t=0 laden/waehlen, t=100 anwenden,
/// t=400 Ausgabe, t=500 Undo.
fn spiele(input: &Value) -> Value {
    let mut st = EditorState::new();
    if !input["start"].is_null() {
        st.apply_edit_state(wire(&input["start"]));
    }
    if let Some(i) = input["select"].as_u64() {
        let id = st.masks[usize::try_from(i).expect("Index")].id.clone();
        st.select_mask(Some(&id));
    }
    let groups: GroupSet = input["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .map(|g| GroupKey::from_wire(g.as_str().expect("Gruppe")).expect("bekannte Gruppe"))
        .collect();
    let profile = wire(&input["profile"]);
    st.tick(Millis(100));
    st.apply_profile_groups(&profile, &groups, Millis(100));
    st.tick(Millis(400));
    let nach = stand(&st);
    let sel = auswahl(&st);
    let (past, future) = (st.past_len(), st.future_len());
    st.tick(Millis(500));
    st.undo(Millis(500));
    json!({
        "nach": nach,
        "auswahl": sel,
        "past": past,
        "future": future,
        "zurueck": stand(&st),
        "pastZurueck": st.past_len(),
        "futureZurueck": st.future_len(),
    })
}

#[test]
fn fixture_klein() {
    assert!(
        FIXTURE.len() <= MAX_FIXTURE_BYTES,
        "editor_presets.json ist {} Bytes",
        FIXTURE.len()
    );
}

#[test]
fn apply_profile_groups_wie_ts() {
    let f = fx();
    let faelle = cases(&f, "applyProfileGroups");
    assert_eq!(faelle.len(), 16, "Anzahl Faelle");
    for c in faelle {
        let got = spiele(&c.input);
        assert!(
            json_eq(&got, &c.output),
            "{}: erwartet {}, bekommen {}",
            c.name,
            c.output,
            got
        );
    }
}

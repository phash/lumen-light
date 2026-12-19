//! Batch-Apply aus der Bibliothek (Plan N7 Task 14, Spec „Batch-Apply“):
//! Dialog `batch-apply-modal`, Toast mit Rueckgaengig, Menue „Bearbeiten →
//! Preset-Anwendung rückgängig“ (Ruling 18), Editor-Sitzung gegenueber dem
//! Katalog (Neuladen nach Batch, `EditConflict`, ueberholter eigener Stand).
//! `FakeCatalog` + `FakeRenderer`; Editor-Tests mit echten JPEGs.

mod common;

use std::collections::HashMap;

use common::fake_catalog::Call;
use common::library::{
    Aufbau, L, bibliothek, bibliothek_ids, echte_bibliothek, thumb_cache, zeile,
};
use common::{TempDir, by_test_id};
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::{Queryable, by};
use lumen::strings;
use lumen::ui::batch_apply::{PROGRESS_AFTER_MS, TOAST_MS};
use lumen::ui::{Menu, ids};
use lumen::view::View as MainView;
use lumen_catalog::{
    BatchDbError, BatchOutcome, BatchUndoInfo, CatalogEvent, ImageId, PresetBodyState, PresetId,
    PresetOrigin, PresetRow, ThumbKind, UndoError,
};
use lumen_core::adjustments::{AdjustmentKey, Adjustments};
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::keys::cmd;
use lumen_core::presets::PresetBody;
use lumen_core::profile_groups::{default_enabled_groups, groups};
use serde_json::json;

// ----- Helfer -----

fn body() -> PresetBody {
    let mut adjustments = Adjustments::new_image();
    adjustments.exposure = 0.7;
    PresetBody {
        adjustments,
        masks: Vec::new(),
        geometry: None,
    }
}

fn preset(id: i64, name: &str, body_state: PresetBodyState) -> PresetRow {
    PresetRow {
        id: PresetId(id),
        name: name.to_owned(),
        origin: PresetOrigin::Own,
        builtin_key: None,
        body: body_state,
        created_at: 0,
        updated_at: 0,
        remote: None,
    }
}

fn ok(id: i64, name: &str) -> PresetRow {
    preset(id, name, PresetBodyState::Ok(body()))
}

fn stand(e: f64) -> ImageEditState {
    let mut adj = serde_json::to_value(Adjustments::new_image()).unwrap();
    adj["exposure"] = json!(e);
    serde_json::from_value(json!({ "adjustments": adj })).unwrap()
}

/// Kacheln `ids` per Strg-Klick auswaehlen.
fn waehle_bilder(l: &mut L, bilder: &[i64]) {
    for id in bilder {
        l.klick_kachel(*id, Modifiers::COMMAND);
    }
    assert_eq!(l.a().library().selection().len(), bilder.len());
}

/// Dialog per Knopf oeffnen und die Liste beantworten.
fn dialog(l: &mut L, presets: Vec<PresetRow>) {
    l.klick_id(ids::BATCH_APPLY_OPEN);
    l.laufen(1);
    assert!(l.gibt(ids::BATCH_APPLY_MODAL), "Dialog offen");
    l.antworte_presets(presets);
}

/// Auswahl, Dialog, Preset „Look“ gewaehlt.
fn bereit(l: &mut L, bilder: &[i64]) {
    waehle_bilder(l, bilder);
    dialog(l, vec![ok(5, "Look")]);
    l.waehle(ids::BATCH_PRESET_SELECT, "Look");
    l.laufen(1);
    assert!(!l.aus(ids::BATCH_APPLY_CONFIRM), "Anwenden an");
}

fn apply_calls(l: &L) -> Vec<(Vec<ImageId>, PresetId, u64)> {
    l.fake
        .calls()
        .iter()
        .filter_map(|c| match c {
            Call::ApplyBatch(ids, p, _, r) => Some((ids.clone(), *p, *r)),
            _ => None,
        })
        .collect()
}

fn letzter_apply_req(l: &L) -> u64 {
    apply_calls(l).last().expect("kein apply_batch").2
}

fn status_calls(l: &L) -> usize {
    l.fake.count(|c| matches!(c, Call::BatchUndoStatus(_)))
}

fn undo_calls(l: &L) -> Vec<u64> {
    l.fake
        .calls()
        .iter()
        .filter_map(|c| match c {
            Call::UndoBatch(r) => Some(*r),
            _ => None,
        })
        .collect()
}

/// Letzte Statusabfrage beantworten.
fn antworte_status(l: &mut L, info: Option<BatchUndoInfo>) {
    let req = l
        .fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::BatchUndoStatus(r) => Some(*r),
            _ => None,
        })
        .expect("keine Statusabfrage");
    l.fake.push(CatalogEvent::BatchUndoStatus { req, info });
    l.laufen(1);
}

fn info(n: usize) -> BatchUndoInfo {
    BatchUndoInfo {
        preset_name: "Look".into(),
        image_count: n,
    }
}

/// Erfolg melden wie der Writer: `BatchApplied`, dann `ImagesChanged`.
fn erfolg(l: &mut L, bilder: &[i64]) {
    let req = letzter_apply_req(l);
    let revisions = bilder.iter().map(|&i| (ImageId(i), 1)).collect();
    l.fake.push(CatalogEvent::BatchApplied {
        req,
        outcome: BatchOutcome {
            applied: bilder.len(),
            revisions,
        },
    });
    l.fake.push(CatalogEvent::ImagesChanged(
        bilder.iter().map(|&i| ImageId(i)).collect(),
    ));
    l.laufen(2);
}

fn undo_eintrag(l: &L) -> lumen::ui::MenuEntry {
    l.a()
        .menu_model()
        .entries(Menu::Edit)
        .iter()
        .find(|e| e.id == cmd::PRESETS_BATCH_UNDO)
        .expect("Menueeintrag")
        .clone()
}

fn apply_eintrag(l: &L) -> lumen::ui::MenuEntry {
    l.a()
        .menu_model()
        .entries(Menu::Library)
        .iter()
        .find(|e| e.id == cmd::PRESETS_BATCH_APPLY)
        .expect("Menueeintrag")
        .clone()
}

fn fokus_im_dialog(l: &L) -> bool {
    by_test_id(&l.h, ids::BATCH_APPLY_MODAL)
        .query(by().predicate(|n| n.is_focused()))
        .is_some()
}

fn belichtung(l: &L) -> f64 {
    l.a().state().adjustments.exposure
}

fn revision_offen(l: &L) -> i64 {
    l.a().session().map_or(-1, |s| s.edit_revision)
}

fn lade_aufrufe(l: &L, id: i64) -> usize {
    l.fake
        .count(|c| matches!(c, Call::LoadEdit(i, _) if *i == ImageId(id)))
}

/// Letztes `load_edit(id)` beantworten.
fn antworte_edit(l: &mut L, id: i64, state: Option<ImageEditState>, revision: i64) {
    let req = l
        .fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::LoadEdit(i, r) if *i == ImageId(id) => Some(*r),
            _ => None,
        })
        .expect("kein load_edit");
    l.fake.push(CatalogEvent::Edit {
        req,
        id: ImageId(id),
        state: state.map(Box::new),
        revision,
        sidecar: None,
    });
    l.laufen(1);
}

fn upserts(l: &L) -> Vec<(Option<i64>, u64)> {
    l.fake
        .calls()
        .iter()
        .filter_map(|c| match c {
            Call::UpsertEdit(_, e, r) => Some((*e, *r)),
            _ => None,
        })
        .collect()
}

/// Belichtung setzen und den Autosave faellig machen, bis `upsert_edit`
/// Nummer `n` raus ist.
fn speichern(l: &mut L, e: f64, n: usize) {
    l.app().set_adjustment(AdjustmentKey::Exposure, e);
    l.laufen(1);
    l.uhr.advance(1_300);
    l.warte(&format!("upsert {n}"), |l| upserts(l).len() >= n);
    l.laufen(1);
}

fn zur_bibliothek(l: &mut L) {
    l.app().dispatch(cmd::VIEW_LIBRARY);
    l.laufen(2);
    assert_eq!(l.a().view(), MainView::Library);
}

fn zum_editor(l: &mut L) {
    l.app().dispatch(cmd::VIEW_EDITOR);
    l.laufen(2);
    assert_eq!(l.a().view(), MainView::Editor);
}

// ----- Knopf und Dialog -----

#[test]
fn knopf_aus_ohne_auswahl() {
    let mut l = bibliothek(3);
    assert!(l.gibt(ids::BATCH_APPLY_OPEN), "Knopf da");
    assert!(l.aus(ids::BATCH_APPLY_OPEN), "aus ohne Auswahl");
    assert_eq!(l.text(ids::BATCH_APPLY_OPEN), "Preset anwenden (0)");
    assert!(!l.a().command_env().batch_apply);
    assert!(!apply_eintrag(&l).enabled, "Menue aus");
    waehle_bilder(&mut l, &[1, 3]);
    assert!(!l.aus(ids::BATCH_APPLY_OPEN));
    assert_eq!(l.text(ids::BATCH_APPLY_OPEN), "Preset anwenden (2)");
    assert!(apply_eintrag(&l).enabled, "Menue an");
    assert_eq!(apply_eintrag(&l).title, "Preset auf Auswahl anwenden …");
}

/// Abschluss-Review R2 app-data 2 (Spec „Dialoge“): Schliessen gibt den
/// Fokus an den Ausloeser zurueck: `batch-apply-open` nach Esc bzw.
/// „Abbrechen“; nach „Anwenden“ ist er aus (Auswahl leer), dann die aktive
/// Kachel; aus dem Menue ebenso die aktive Kachel.
#[test]
fn schliessen_fokus_zurueck_auf_ausloeser() {
    let mut l = bibliothek(3);
    bereit(&mut l, &[1, 2]);
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.gibt(ids::BATCH_APPLY_MODAL));
    l.laufen(3);
    assert_eq!(l.fokus_id().as_deref(), Some(ids::BATCH_APPLY_OPEN), "Esc");
    dialog(&mut l, vec![ok(5, "Look")]);
    l.laufen(1);
    l.klick_id(ids::BATCH_CANCEL);
    assert!(!l.gibt(ids::BATCH_APPLY_MODAL));
    l.laufen(3);
    assert_eq!(
        l.fokus_id().as_deref(),
        Some(ids::BATCH_APPLY_OPEN),
        "Abbrechen"
    );
    // Aus dem Menue: aktive Kachel.
    l.app().dispatch(cmd::PRESETS_BATCH_APPLY);
    l.laufen(1);
    l.antworte_presets(vec![ok(5, "Look")]);
    assert!(l.gibt(ids::BATCH_APPLY_MODAL));
    l.taste(Key::Escape, Modifiers::NONE);
    l.laufen(3);
    let aktiv = l.a().library().active().expect("aktive Kachel");
    assert_eq!(
        l.fokus_id().as_deref(),
        Some(ids::image_tile(aktiv).as_str()),
        "Menue"
    );
    // Anwenden: Knopf aus, aktive Kachel.
    dialog(&mut l, vec![ok(5, "Look")]);
    l.waehle(ids::BATCH_PRESET_SELECT, "Look");
    l.laufen(1);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[1, 2]);
    l.laufen(3);
    assert_eq!(
        l.fokus_id().as_deref(),
        Some(ids::image_tile(aktiv).as_str()),
        "Anwenden"
    );
}

#[test]
fn beschaedigte_presets_nicht_waehlbar() {
    let mut l = bibliothek(3);
    waehle_bilder(&mut l, &[1]);
    dialog(
        &mut l,
        vec![
            ok(1, "Alpha"),
            preset(2, "Beta", PresetBodyState::Damaged("x".into())),
            preset(3, "Gamma", PresetBodyState::Newer("y".into())),
        ],
    );
    assert_eq!(l.feld_text(ids::BATCH_PRESET_SELECT), "Preset wählen …");
    l.klick_id(ids::BATCH_PRESET_SELECT);
    l.laufen(1);
    assert!(l.hat_text("Alpha"));
    assert!(!l.hat_text("Beta"), "beschaedigt nicht waehlbar");
    assert!(!l.hat_text("Gamma"), "neuere Version nicht waehlbar");
}

#[test]
fn preset_unterwegs_geloescht_text() {
    let mut l = bibliothek(3);
    bereit(&mut l, &[1, 2]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    let req = letzter_apply_req(&l);
    l.fake.push(CatalogEvent::BatchFailed {
        req,
        err: BatchDbError::PresetUnavailable,
    });
    l.laufen(2);
    assert!(l.gibt(ids::BATCH_APPLY_MODAL), "Dialog bleibt offen");
    assert_eq!(
        l.text(ids::BATCH_ERROR),
        "Das Preset gibt es nicht mehr oder es ist beschädigt."
    );
}

#[test]
fn dialog_fokus_start_und_tab_bleibt_drin() {
    let mut l = bibliothek(3);
    waehle_bilder(&mut l, &[2]);
    dialog(&mut l, vec![ok(5, "Look")]);
    l.laufen(1);
    assert_eq!(
        l.fokus_id().as_deref(),
        Some(ids::BATCH_PRESET_SELECT),
        "Startfokus"
    );
    for i in 0..20 {
        l.taste(Key::Tab, Modifiers::NONE);
        assert!(fokus_im_dialog(&l), "Tab {i} verlaesst den Dialog");
    }
    // Esc schliesst.
    l.taste(Key::Escape, Modifiers::NONE);
    assert!(!l.gibt(ids::BATCH_APPLY_MODAL));
}

#[test]
fn undo_status_nach_ereignissen() {
    let mut l = bibliothek(4);
    // `Opened` beim Aufbau: Abfrage erst nach 100 ms Entprellung.
    assert_eq!(status_calls(&l), 0);
    l.spaeter(100);
    assert_eq!(status_calls(&l), 1, "nach Opened");
    let schritte: Vec<CatalogEvent> = vec![
        CatalogEvent::ImagesChanged(vec![ImageId(1)]),
        CatalogEvent::ImagesRemoved(vec![ImageId(4)]),
        CatalogEvent::BatchApplied {
            req: 999,
            outcome: BatchOutcome {
                applied: 1,
                revisions: vec![(ImageId(2), 1)],
            },
        },
        CatalogEvent::BatchUndone { req: 998, n: 1 },
    ];
    for (i, e) in schritte.into_iter().enumerate() {
        let name = format!("{e:?}");
        l.fake.push(e);
        l.laufen(1);
        assert_eq!(status_calls(&l), i + 1, "vor der Frist: {name}");
        l.spaeter(100);
        assert_eq!(status_calls(&l), i + 2, "nach {name}");
    }
    // Zwei Ereignisse binnen 100 ms: eine Abfrage.
    l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(1)]));
    l.laufen(1);
    l.spaeter(50);
    l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(2)]));
    l.laufen(1);
    l.spaeter(60);
    assert_eq!(status_calls(&l), 6);
    l.spaeter(200);
    assert_eq!(status_calls(&l), 6, "keine zweite Abfrage");
}

#[test]
fn titel_singular_plural() {
    let mut l = bibliothek(4);
    waehle_bilder(&mut l, &[2]);
    dialog(&mut l, vec![ok(5, "Look")]);
    assert!(l.hat_text("Preset auf 1 Bild anwenden"));
    l.klick_id(ids::BATCH_CANCEL);
    l.laufen(1);
    assert!(!l.gibt(ids::BATCH_APPLY_MODAL), "Abbrechen schliesst");
    // Auswahl bleibt nach Abbrechen ({2}); dazu 1 und 3.
    l.klick_kachel(1, Modifiers::COMMAND);
    l.klick_kachel(3, Modifiers::COMMAND);
    assert_eq!(l.a().library().selection().len(), 3);
    dialog(&mut l, vec![ok(5, "Look")]);
    assert!(l.hat_text("Preset auf 3 Bilder anwenden"));
}

#[test]
fn bestaetigen_aus_ohne_preset_gruppe_bilder_oder_laufend() {
    let mut l = bibliothek(4);
    waehle_bilder(&mut l, &[1, 2]);
    dialog(&mut l, vec![ok(5, "Look")]);
    assert!(l.aus(ids::BATCH_APPLY_CONFIRM), "ohne Preset");
    assert!(!l.gibt(ids::STEP_CHECKBOXES), "Schritte erst nach der Wahl");
    l.waehle(ids::BATCH_PRESET_SELECT, "Look");
    l.laufen(1);
    assert!(!l.aus(ids::BATCH_APPLY_CONFIRM));
    // Ohne Gruppe aus.
    for g in default_enabled_groups() {
        l.klick_id(&ids::step(g));
    }
    l.laufen(1);
    assert!(l.aus(ids::BATCH_APPLY_CONFIRM), "ohne Gruppe");
    let erste = groups()[0].key;
    l.klick_id(&ids::step(erste));
    l.laufen(1);
    assert!(!l.aus(ids::BATCH_APPLY_CONFIRM));
    // Laufend aus (auch Abbrechen).
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    assert_eq!(apply_calls(&l).len(), 1);
    assert!(l.aus(ids::BATCH_APPLY_CONFIRM), "laufend");
    assert!(
        l.aus(ids::BATCH_CANCEL),
        "kein Abbrechen waehrend des Laufs"
    );
    let (bilder, p, _) = apply_calls(&l)[0].clone();
    assert_eq!(bilder, vec![ImageId(1), ImageId(2)]);
    assert_eq!(p, PresetId(5));
    // Ohne Bilder aus (alle entfernt).
    let req = letzter_apply_req(&l);
    l.fake.push(CatalogEvent::BatchFailed {
        req,
        err: BatchDbError::Busy,
    });
    l.fake
        .push(CatalogEvent::ImagesRemoved(vec![ImageId(1), ImageId(2)]));
    l.laufen(2);
    assert!(l.gibt(ids::BATCH_APPLY_MODAL));
    assert!(l.aus(ids::BATCH_APPLY_CONFIRM), "ohne Bilder");
}

#[test]
fn erfolg_toast_ansage_auswahl_leer() {
    let mut l = bibliothek(4);
    bereit(&mut l, &[1, 3]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[1, 3]);
    assert!(!l.gibt(ids::BATCH_APPLY_MODAL), "Dialog zu");
    assert_eq!(l.text(ids::BATCH_TOAST), "2 von 2 angewendet");
    assert_eq!(l.ansage(), "2 von 2 angewendet");
    assert!(l.gibt(ids::BATCH_TOAST_UNDO));
    assert_eq!(l.text(ids::BATCH_TOAST_UNDO), "Rückgängig");
    assert_eq!(l.a().library().selection().len(), 0, "Auswahl leer");
}

#[test]
fn vorschauen_veraltet_markiert() {
    let d = TempDir::new("t14-stale");
    let alt = [9u8; 32];
    let mut z = HashMap::new();
    for id in [1, 2] {
        let mut r = zeile(id);
        r.edit_hash = Some(alt);
        z.insert(id, r);
    }
    let db = thumb_cache(
        &d,
        &[
            (1, ThumbKind::Developed, Some(alt)),
            (2, ThumbKind::Developed, Some(alt)),
        ],
    );
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    l.warte("Vorschau 1", |l| {
        l.a().library().textures.get(ImageId(1)).is_some()
    });
    assert!(!l.gibt(&ids::image_stale(ImageId(1))));
    bereit(&mut l, &[1]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    // Neuer Edit-Hash in der Zeile, wie nach dem Batch.
    l.zeilen.get_mut(&1).unwrap().edit_hash = Some([8; 32]);
    erfolg(&mut l, &[1]);
    l.warte("veraltet", |l| l.gibt(&ids::image_stale(ImageId(1))));
    assert!(!l.gibt(&ids::image_stale(ImageId(2))), "nur das Batch-Bild");
}

#[test]
fn fehler_dialog_bleibt_offen() {
    let mut l = bibliothek(3);
    bereit(&mut l, &[1]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    let req = letzter_apply_req(&l);
    let err = BatchDbError::Busy;
    l.fake.push(CatalogEvent::BatchFailed {
        req,
        err: err.clone(),
    });
    l.laufen(2);
    assert!(l.gibt(ids::BATCH_APPLY_MODAL));
    assert_eq!(l.text(ids::BATCH_ERROR), err.text());
    assert!(!l.aus(ids::BATCH_APPLY_CONFIRM), "erneut moeglich");
    assert!(!l.gibt(ids::BATCH_TOAST));
    assert_eq!(l.a().library().selection().len(), 1, "Auswahl bleibt");
}

#[test]
fn fortschritt_ab_300ms() {
    let mut l = bibliothek(3);
    bereit(&mut l, &[1, 2]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    assert!(!l.gibt(ids::BATCH_PROGRESS));
    l.spaeter(PROGRESS_AFTER_MS - 100);
    assert!(!l.gibt(ids::BATCH_PROGRESS), "vor 300 ms nichts");
    l.spaeter(100);
    assert!(l.gibt(ids::BATCH_PROGRESS), "ab 300 ms");
    // Antwort nach 400 ms.
    l.spaeter(100);
    erfolg(&mut l, &[1, 2]);
    assert!(!l.gibt(ids::BATCH_PROGRESS));
    assert!(!l.gibt(ids::BATCH_APPLY_MODAL));
}

#[test]
fn toast_nach_8s_weg_menue_bleibt() {
    let mut l = bibliothek(3);
    bereit(&mut l, &[1, 2]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[1, 2]);
    l.spaeter(100);
    antworte_status(&mut l, Some(info(2)));
    assert!(l.gibt(ids::BATCH_TOAST));
    l.spaeter(TOAST_MS - 300);
    assert!(l.gibt(ids::BATCH_TOAST), "vor 8 s sichtbar");
    l.spaeter(300);
    assert!(!l.gibt(ids::BATCH_TOAST), "nach 8 s weg");
    let e = undo_eintrag(&l);
    assert!(e.enabled, "Menue ohne Zeitgrenze");
    assert_eq!(e.title, "Preset-Anwendung rückgängig");
    assert_eq!(
        e.hover.as_deref(),
        Some("„Look“ auf 2 Bilder rückgängig machen")
    );
    l.spaeter(60_000);
    assert!(undo_eintrag(&l).enabled);
}

#[test]
fn toast_angehalten_bei_zeiger_oder_fokus() {
    let mut l = bibliothek(3);
    bereit(&mut l, &[1]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[1]);
    // Zeiger auf dem Toast: die Zeit steht.
    by_test_id(&l.h, ids::BATCH_TOAST).hover();
    l.laufen(1);
    l.spaeter(TOAST_MS * 2);
    assert!(l.gibt(ids::BATCH_TOAST), "angehalten unter dem Zeiger");
    // Zeiger weg: sie laeuft weiter.
    l.schritt(|i| i.events.push(Event::PointerGone));
    l.laufen(1);
    l.spaeter(TOAST_MS / 2);
    assert!(l.gibt(ids::BATCH_TOAST));
    // Fokus auf „Rückgängig“: steht wieder.
    by_test_id(&l.h, ids::BATCH_TOAST_UNDO).focus();
    l.laufen(1);
    assert_eq!(l.fokus_id().as_deref(), Some(ids::BATCH_TOAST_UNDO));
    l.spaeter(TOAST_MS * 2);
    assert!(l.gibt(ids::BATCH_TOAST), "angehalten bei Fokus");
}

#[test]
fn undo_per_toast_und_menue() {
    let mut l = bibliothek(3);
    bereit(&mut l, &[1, 2]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[1, 2]);
    l.spaeter(100);
    antworte_status(&mut l, Some(info(2)));
    l.klick_id(ids::BATCH_TOAST_UNDO);
    l.laufen(1);
    assert_eq!(undo_calls(&l).len(), 1, "per Toast");
    assert!(!undo_eintrag(&l).enabled, "aus waehrend des Laufs");
    let req = undo_calls(&l)[0];
    l.fake.push(CatalogEvent::BatchUndone { req, n: 2 });
    l.fake
        .push(CatalogEvent::ImagesChanged(vec![ImageId(1), ImageId(2)]));
    l.laufen(2);
    let text = "Preset-Anwendung rückgängig gemacht (2 Bilder)";
    assert_eq!(l.text(ids::BATCH_TOAST), text);
    assert_eq!(l.ansage(), text);
    assert!(!l.gibt(ids::BATCH_TOAST_UNDO), "kein zweites Rueckgaengig");
    // Danach (neuer Datensatz, Menue).
    l.spaeter(100);
    antworte_status(&mut l, Some(info(1)));
    assert_eq!(
        undo_eintrag(&l).hover.as_deref(),
        Some("„Look“ auf 1 Bild rückgängig machen")
    );
    l.app().dispatch(cmd::PRESETS_BATCH_UNDO);
    l.laufen(1);
    assert_eq!(undo_calls(&l).len(), 2, "per Menue");
    let req = undo_calls(&l)[1];
    l.fake.push(CatalogEvent::BatchUndone { req, n: 1 });
    l.laufen(1);
    assert_eq!(
        l.text(ids::BATCH_TOAST),
        "Preset-Anwendung rückgängig gemacht (1 Bild)"
    );
}

/// Abschluss-Review R2 app-data 5: „Rückgängig“ im Toast vor der ersten
/// Statusantwort wird vorgemerkt und laeuft mit der Antwort; ohne
/// gueltigen Datensatz kommt der Fehlertext statt nichts.
#[test]
fn toast_undo_vor_statusantwort_vorgemerkt() {
    let mut l = bibliothek(3);
    bereit(&mut l, &[1, 2]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[1, 2]);
    l.klick_id(ids::BATCH_TOAST_UNDO);
    l.laufen(1);
    assert!(undo_calls(&l).is_empty(), "noch kein Datensatz");
    l.spaeter(100);
    antworte_status(&mut l, Some(info(2)));
    assert_eq!(undo_calls(&l).len(), 1, "vorgemerkt, dann ausgefuehrt");
    // Zweiter Batch, Klick vor der Antwort, kein Datensatz: Fehlertext.
    let req = undo_calls(&l)[0];
    l.fake.push(CatalogEvent::BatchUndone { req, n: 2 });
    l.laufen(1);
    bereit(&mut l, &[3]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[3]);
    l.klick_id(ids::BATCH_TOAST_UNDO);
    l.laufen(1);
    l.spaeter(100);
    antworte_status(&mut l, None);
    assert_eq!(undo_calls(&l).len(), 1);
    assert_eq!(l.text(ids::BATCH_TOAST), UndoError::Stale.text());
}

/// Abschluss-Review R2 app-data 5: eine Statusantwort von vor dem Anwenden
/// (alter Datensatz) gilt nach `BatchApplied` nicht mehr.
#[test]
fn alte_statusantwort_nach_anwenden_verworfen() {
    let mut l = bibliothek(3);
    l.spaeter(100);
    let alt = status_calls(&l);
    assert_eq!(alt, 1);
    bereit(&mut l, &[1]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[1]);
    // Antwort auf die Abfrage von vor dem Anwenden.
    let req = l
        .fake
        .calls()
        .iter()
        .find_map(|c| match c {
            Call::BatchUndoStatus(r) => Some(*r),
            _ => None,
        })
        .unwrap();
    l.fake.push(CatalogEvent::BatchUndoStatus {
        req,
        info: Some(info(7)),
    });
    l.laufen(1);
    assert!(
        l.a().batch_undo_info().is_none(),
        "alter Datensatz verworfen"
    );
    l.spaeter(100);
    antworte_status(&mut l, Some(info(1)));
    assert_eq!(l.a().batch_undo_info().map(|u| u.image_count), Some(1));
}

/// Abschluss-Review R2 app-data 6: Rueckgaengig aus dem Editor-Menue zeigt
/// Ergebnis und Fehler als Toast auch im Editor (nicht nur als Ansage).
#[test]
fn undo_aus_dem_editor_zeigt_toast() {
    let d = TempDir::new("r2-undo-editor");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.spaeter(100);
    antworte_status(&mut l, Some(info(2)));
    l.oeffne_editor(2);
    assert_eq!(l.a().view(), MainView::Editor);
    l.app().dispatch(cmd::PRESETS_BATCH_UNDO);
    l.laufen(1);
    let req = *undo_calls(&l).last().unwrap();
    l.fake.push(CatalogEvent::BatchUndone { req, n: 2 });
    l.laufen(1);
    let text = "Preset-Anwendung rückgängig gemacht (2 Bilder)";
    assert_eq!(l.text(ids::BATCH_TOAST), text);
    assert_eq!(l.a().announcement(), text);
    // Fehler ebenso.
    l.spaeter(100);
    antworte_status(&mut l, Some(info(1)));
    l.app().dispatch(cmd::PRESETS_BATCH_UNDO);
    l.laufen(1);
    let req = *undo_calls(&l).last().unwrap();
    l.fake.push(CatalogEvent::BatchUndoFailed {
        req,
        err: UndoError::Busy,
    });
    l.laufen(1);
    assert_eq!(l.text(ids::BATCH_TOAST), UndoError::Busy.text());
}

#[test]
fn menue_aus_nach_editor_aenderung() {
    let d = TempDir::new("t14-menue-aus");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.spaeter(100);
    antworte_status(&mut l, Some(info(2)));
    assert!(undo_eintrag(&l).enabled);
    l.oeffne_editor(1);
    assert!(undo_eintrag(&l).enabled, "auch im Editor");
    speichern(&mut l, 0.4, 1);
    // Der Writer meldet die Aenderung; die Statusabfrage findet keinen
    // gueltigen Datensatz mehr.
    l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(1)]));
    l.laufen(1);
    let vorher = status_calls(&l);
    l.spaeter(100);
    assert_eq!(status_calls(&l), vorher + 1);
    antworte_status(&mut l, None);
    assert!(!undo_eintrag(&l).enabled, "aus ohne Datensatz");
    assert!(!l.a().command_env().batch_undo);
}

#[test]
fn undo_stale_fehlertext() {
    let mut l = bibliothek(3);
    l.spaeter(100);
    antworte_status(&mut l, Some(info(2)));
    l.app().dispatch(cmd::PRESETS_BATCH_UNDO);
    l.laufen(1);
    let req = *undo_calls(&l).last().unwrap();
    l.fake.push(CatalogEvent::BatchUndoFailed {
        req,
        err: UndoError::Stale,
    });
    l.laufen(1);
    let text = "Rückgängig nicht mehr möglich – mindestens ein Bild wurde inzwischen geändert.";
    assert_eq!(l.text(ids::BATCH_TOAST), text);
    assert_eq!(l.ansage(), text);
    // Die Statusabfrage danach schaltet den Eintrag aus.
    l.spaeter(100);
    antworte_status(&mut l, None);
    assert!(!undo_eintrag(&l).enabled);
}

#[test]
fn missing_bild_edit_geschrieben() {
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.missing = true;
    z.insert(2, r);
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2), ImageId(3)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    bereit(&mut l, &[1, 2]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    let (bilder, _, _) = apply_calls(&l)[0].clone();
    assert_eq!(bilder, vec![ImageId(1), ImageId(2)], "fehlendes Bild dabei");
    erfolg(&mut l, &[1, 2]);
    assert_eq!(l.text(ids::BATCH_TOAST), "2 von 2 angewendet");
}

// ----- Editor-Sitzung und Revision -----

/// Ruhende Sitzung, Batch in der Bibliothek: beim Zurueckwechseln laedt der
/// Editor den Katalogstand (hoehere Revision) mit einem Undo-Schritt; der
/// neu geladene Stand wird nicht gespeichert (Uebertrag 6).
#[test]
fn editor_laedt_nach_batch_neu() {
    let d = TempDir::new("t14-neuladen");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    let schritte = l.a().state().past_len();
    zur_bibliothek(&mut l);
    bereit(&mut l, &[1, 2]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[1, 2]);
    assert_eq!(lade_aufrufe(&l, 1), 1, "in der Bibliothek kein Neuladen");
    zum_editor(&mut l);
    assert_eq!(lade_aufrufe(&l, 1), 2, "beim Zurueckwechseln neu gefragt");
    antworte_edit(&mut l, 1, Some(stand(0.7)), 1);
    l.laufen(1);
    assert_eq!(belichtung(&l), 0.7);
    assert_eq!(revision_offen(&l), 1);
    assert_eq!(l.a().state().past_len(), schritte + 1, "ein Undo-Schritt");
    assert_eq!(l.a().announcement(), "Preset aus der Bibliothek");
    assert!(!l.gibt(ids::EDITOR_CONFLICT_NOTICE), "kein Konflikt");
    // Uebertrag 6: kein Autosave des neu geladenen Standes.
    let n = upserts(&l).len();
    l.uhr.advance(2_000);
    l.laufen(3);
    assert_eq!(upserts(&l).len(), n, "nichts gespeichert");
    // Strg+Z holt den Stand davor.
    l.taste(Key::Z, Modifiers::COMMAND);
    assert_eq!(belichtung(&l), 0.0);
    // Gleiche Revision (z. B. eigener Autosave): kein weiteres Neuladen.
    zur_bibliothek(&mut l);
    l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(1)]));
    l.laufen(1);
    zum_editor(&mut l);
    let k = lade_aufrufe(&l, 1);
    // Strg+Z wurde beim Wechsel gespeichert (Revision 2).
    let r = revision_offen(&l);
    assert_eq!(r, 2);
    antworte_edit(&mut l, 1, Some(stand(0.7)), r);
    l.laufen(1);
    assert_eq!(k, 3);
    assert_eq!(belichtung(&l), 0.0, "gleiche Revision laedt nicht");
}

/// Abschluss-Review R2 app-data 4: ruhende Sitzung, Batch in der
/// Bibliothek. Beim Zurueckwechseln schreibt der Editor den neu geladenen
/// Katalog-Stand als reinen Datei-Auftrag neben das Foto (gestempelt mit
/// der Revision, kein `upsert_edit`); vorher lag dort der Stand vor dem
/// Batch.
#[test]
fn neuladen_nach_batch_schreibt_begleitdatei() {
    let d = TempDir::new("r2-neuladen-datei");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    let foto = l.a().session().expect("Sitzung").path.clone();
    let neben = lumen_sidecar::beside_path(&foto);
    zur_bibliothek(&mut l);
    bereit(&mut l, &[1, 2]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    erfolg(&mut l, &[1, 2]);
    zum_editor(&mut l);
    let n = upserts(&l).len();
    antworte_edit(&mut l, 1, Some(stand(0.7)), 1);
    assert_eq!(belichtung(&l), 0.7);
    let pfad = neben.clone();
    l.warte("Batch-Stand in der Datei", move |_| {
        std::fs::read(&pfad)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v["editState"]["adjustments"]["exposure"].as_f64())
            == Some(0.7)
    });
    l.warte("gestempelt", |l| !l.fake.written_versions().is_empty());
    let hash = lumen_catalog::edit_hash::edit_hash(&l.a().state().to_edit_state());
    assert_eq!(
        l.fake.written_versions().last().copied(),
        Some((
            ImageId(1),
            lumen_catalog::EditVersion {
                revision: 1,
                edit_hash: hash
            }
        ))
    );
    l.uhr.advance(2_000);
    l.laufen(3);
    assert_eq!(upserts(&l).len(), n, "kein upsert_edit");
}

/// Rennen: der Autosave trifft auf `EditConflict`. Der Editor uebernimmt
/// den Katalogstand, Banner; Strg+Z stellt den eigenen Stand her, der danach
/// mit der neuen Revision gespeichert wird (Uebertrag 4).
#[test]
fn edit_conflict_katalog_gewinnt_eigener_stand_undo() {
    let d = TempDir::new("t14-konflikt");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    l.fake.set_auto_edit_answer(false);
    speichern(&mut l, 0.5, 1);
    let (_, req) = upserts(&l)[0];
    l.fake.push(CatalogEvent::EditConflict {
        req,
        id: ImageId(1),
        current_revision: 4,
    });
    l.laufen(1);
    assert_eq!(lade_aufrufe(&l, 1), 2, "Katalogstand angefragt");
    antworte_edit(&mut l, 1, Some(stand(-1.0)), 4);
    l.laufen(1);
    assert_eq!(belichtung(&l), -1.0, "Katalog gewinnt");
    assert_eq!(revision_offen(&l), 4);
    assert_eq!(
        l.text(ids::EDITOR_CONFLICT_NOTICE),
        "Bearbeitung wurde in der Bibliothek geändert – neu geladen (Rückgängig stellt deine Version wieder her)."
    );
    assert!(
        l.a().lost_own_state(ImageId(1)).is_none(),
        "angeboten, danach leer"
    );
    let n = upserts(&l).len();
    l.uhr.advance(2_000);
    l.laufen(3);
    assert_eq!(upserts(&l).len(), n, "Katalogstand nicht gespeichert");
    l.taste(Key::Z, Modifiers::COMMAND);
    assert_eq!(belichtung(&l), 0.5, "eigener Stand zurueck");
    // Speichert normal mit der neuen Revision.
    l.fake.set_auto_edit_answer(true);
    l.uhr.advance(1_300);
    l.warte("upsert nach Undo", |l| upserts(l).len() > n);
    let (erwartet, _) = *upserts(&l).last().unwrap();
    assert_eq!(erwartet, Some(4), "neue Revision");
    l.laufen(2);
    assert_eq!(revision_offen(&l), 5);
}

/// Review Focus 5: Aenderung im Editor, dann sofort in die Bibliothek und
/// Batch. Der Wechsel flusht (der Batch baut auf der Aenderung auf); beim
/// Zurueckwechseln laedt der Editor neu, Strg+Z gibt den Stand vor dem Batch.
#[test]
fn batch_nach_ungespeicherter_editor_aenderung() {
    let d = TempDir::new("t14-fokus5");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    l.laufen(1);
    assert!(upserts(&l).is_empty(), "noch nicht gespeichert");
    zur_bibliothek(&mut l);
    l.warte("geflusht", |l| !upserts(l).is_empty());
    l.laufen(2);
    let u = l.fake.upserted();
    assert_eq!(u.last().unwrap().state.adjustments.exposure, 0.5);
    assert_eq!(revision_offen(&l), 1, "EditStored angekommen");
    bereit(&mut l, &[1]);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    // Reihenfolge: der eigene Stand ging vor dem Batch raus.
    let calls = l.fake.calls();
    let pos_upsert = calls
        .iter()
        .position(|c| matches!(c, Call::UpsertEdit(..)))
        .unwrap();
    let pos_batch = calls
        .iter()
        .position(|c| matches!(c, Call::ApplyBatch(..)))
        .unwrap();
    assert!(pos_upsert < pos_batch);
    let req = letzter_apply_req(&l);
    l.fake.push(CatalogEvent::BatchApplied {
        req,
        outcome: BatchOutcome {
            applied: 1,
            revisions: vec![(ImageId(1), 2)],
        },
    });
    l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(1)]));
    l.laufen(2);
    zum_editor(&mut l);
    antworte_edit(&mut l, 1, Some(stand(1.2)), 2);
    l.laufen(1);
    assert_eq!(belichtung(&l), 1.2);
    assert!(!l.gibt(ids::EDITOR_CONFLICT_NOTICE));
    l.taste(Key::Z, Modifiers::COMMAND);
    assert_eq!(belichtung(&l), 0.5, "Stand vor dem Batch");
}

// ----- Uebertraege Task 11 -----

/// Uebertrag 1: Schreibfehler des Katalogs (`EditFailed`) zeigt ein Banner;
/// ein spaeter gespeicherter Stand nimmt es weg.
#[test]
fn edit_failed_zeigt_banner() {
    let d = TempDir::new("t14-editfailed");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    l.fake.set_fail_edits(true);
    speichern(&mut l, 0.3, 1);
    l.laufen(1);
    assert_eq!(
        l.text(ids::EDITOR_ERROR),
        strings::EDIT_CATALOG_WRITE_FAILED
    );
    l.fake.set_fail_edits(false);
    speichern(&mut l, 0.4, 2);
    l.laufen(2);
    assert!(!l.gibt(ids::EDITOR_ERROR), "nach Erfolg weg");
}

/// Abschluss-Review R2 app-data 7: ein Schreibfehler verdraengt einen
/// geltenden Fehler (hier: Panik des Decoders nach Bearbeitbar) nur, solange
/// er besteht; danach ist der Fehler wieder zu sehen.
#[test]
fn schreibfehler_erledigt_zeigt_verdraengten_fehler() {
    let d = TempDir::new("r2-verdraengt");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    l.app().__loader_panic_end();
    l.laufen(1);
    assert_eq!(l.text(ids::EDITOR_ERROR), strings::ERR_WORKER_PANIC);
    l.fake.set_fail_edits(true);
    speichern(&mut l, 0.3, 1);
    l.laufen(1);
    assert_eq!(
        l.text(ids::EDITOR_ERROR),
        strings::EDIT_CATALOG_WRITE_FAILED
    );
    l.fake.set_fail_edits(false);
    speichern(&mut l, 0.4, 2);
    l.laufen(2);
    assert_eq!(
        l.text(ids::EDITOR_ERROR),
        strings::ERR_WORKER_PANIC,
        "Decode-Fehler wieder sichtbar"
    );
}

/// Uebertrag 2: ein beim Oeffnen verworfener eigener Stand (Katalog gewann)
/// wird als Undo-Schritt vor den Katalogstand gelegt, mit Banner; danach
/// ist er nicht mehr gemerkt.
#[test]
fn verworfener_stand_als_undo_schritt_angeboten() {
    let d = TempDir::new("t14-angebot");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.fake.set_fail_edits(true);
    l.oeffne_editor(1);
    speichern(&mut l, 0.5, 1);
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    l.warte("Bild 2", |l| {
        l.a().session().and_then(|s| s.image_id) == Some(ImageId(2))
            && l.a().stage() == lumen::session::Stage::Editable
    });
    l.fake.set_fail_edits(false);
    // Zurueck: der Katalog hat inzwischen Revision 3 (Batch).
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(-1.0)), 3);
    l.warte("Bild 1", |l| {
        l.a().session().and_then(|s| s.image_id) == Some(ImageId(1))
            && l.a().stage() == lumen::session::Stage::Editable
    });
    l.laufen(1);
    assert_eq!(belichtung(&l), -1.0, "Katalog gewinnt");
    assert!(l.gibt(ids::EDITOR_CONFLICT_NOTICE), "Banner");
    assert!(l.a().lost_own_state(ImageId(1)).is_none(), "geleert");
    l.taste(Key::Z, Modifiers::COMMAND);
    assert_eq!(belichtung(&l), 0.5, "eigener Stand per Strg+Z");
}

/// Uebertrag 3: ein spaeter Konflikt eines schon geschlossenen Bildes legt
/// keinen ueberholten Stand mehr an (niemand boete ihn an).
#[test]
fn spaeter_konflikt_nach_schliessen_merkt_nichts() {
    let d = TempDir::new("t14-spaet");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    l.fake.set_auto_edit_answer(false);
    speichern(&mut l, 0.5, 1);
    let (_, req) = upserts(&l)[0];
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    l.laufen(1);
    l.fake.push(CatalogEvent::EditConflict {
        req,
        id: ImageId(1),
        current_revision: 7,
    });
    l.laufen(2);
    assert_eq!(l.a().edit_counters().conflicts, 1);
    assert!(l.a().lost_own_state(ImageId(1)).is_none(), "nichts gemerkt");
}

/// Uebertrag 4 + Geste: kommt das Neuladen waehrend einer Geste, wird es
/// nach deren Ende angewandt; danach gilt die neue Revision.
#[test]
fn neuladen_nach_geste_aktualisiert_revision() {
    let d = TempDir::new("t14-geste");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    l.fake.set_auto_edit_answer(false);
    speichern(&mut l, 0.5, 1);
    let (_, req) = upserts(&l)[0];
    l.fake.push(CatalogEvent::EditConflict {
        req,
        id: ImageId(1),
        current_revision: 2,
    });
    l.laufen(1);
    l.app().set_drag(true);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.6);
    // Antwort in genau einem Frame (die Oberflaeche beendet die Geste im
    // Test sofort, da kein Regler gezogen wird).
    let lade = l
        .fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::LoadEdit(i, r) if *i == ImageId(1) => Some(*r),
            _ => None,
        })
        .unwrap();
    l.fake.push(CatalogEvent::Edit {
        req: lade,
        id: ImageId(1),
        state: Some(Box::new(stand(-0.5))),
        revision: 2,
        sidecar: None,
    });
    l.step();
    assert_eq!(belichtung(&l), 0.6, "Geste bleibt");
    assert_eq!(
        l.a()
            .lost_own_state(ImageId(1))
            .map(|s| s.adjustments.exposure),
        Some(0.6),
        "bis dahin als ueberholt gemerkt"
    );
    l.app().set_drag(false);
    l.laufen(2);
    assert_eq!(belichtung(&l), -0.5, "nach der Geste neu geladen");
    assert_eq!(revision_offen(&l), 2);
    l.taste(Key::Z, Modifiers::COMMAND);
    assert_eq!(belichtung(&l), 0.6, "Geste im Verlauf");
}

// ----- Abschluss-Review Nachlauf app-data -----

/// Hinweis „Katalog-Schreibfehler“ der Bibliothek (Bild nicht offen).
fn schreibfehler_hinweis(l: &L) -> bool {
    l.a()
        .library_notice()
        .is_some_and(|b| b.kind == lumen::session::BannerKind::CatalogWrite)
}

/// Nachlauf app-data 2: Bild 1 scheitert im Katalog, nachdem schon Bild 2
/// offen ist (Hinweis in der Bibliothek). Ein erfolgreiches Speichern von
/// Bild 2 nimmt den Hinweis nicht weg, solange Bild 1 noch ungespeichert
/// liegt; erst dessen Neuversuch (Fokus zurueck) erledigt ihn.
#[test]
fn schreibfehler_hinweis_bleibt_bei_anderem_bild() {
    let d = TempDir::new("nl-schreibfehler");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    l.fake.set_auto_edit_answer(false);
    speichern(&mut l, 0.3, 1);
    let (_, req1) = upserts(&l)[0];
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    l.warte("Bild 2", |l| {
        l.a().session().and_then(|s| s.image_id) == Some(ImageId(2))
            && l.a().stage() == lumen::session::Stage::Editable
    });
    l.fake.push(CatalogEvent::EditFailed {
        req: req1,
        id: ImageId(1),
        msg: "Katalog belegt".into(),
    });
    l.laufen(1);
    assert!(schreibfehler_hinweis(&l), "Hinweis fuer Bild 1");
    l.fake.set_auto_edit_answer(true);
    let n = upserts(&l).len();
    speichern(&mut l, 0.4, n + 1);
    l.laufen(2);
    assert_eq!(revision_offen(&l), 1, "Bild 2 gespeichert");
    assert!(
        schreibfehler_hinweis(&l),
        "Bild 1 liegt noch ungespeichert, Hinweis bleibt"
    );
    l.schritt(|i| i.events.push(Event::WindowFocused(true)));
    l.laufen(2);
    let u = l.fake.upserted();
    assert_eq!(u.last().unwrap().id, ImageId(1), "Neuversuch Bild 1");
    assert!(!schreibfehler_hinweis(&l), "nach dem Neuversuch erledigt");
}

/// Abschluss-Review Nachlauf 2 app-data 4: der liegengebliebene Stand von
/// Bild 1 verfaellt ohne Speichern (Katalog beschaedigt, neu angelegt:
/// `forget_catalog_writes`). Danach liegt nichts mehr zum Neuversuch: der
/// Hinweis „Katalog-Schreibfehler“ verschwindet sofort, nicht erst mit dem
/// naechsten fremden Speichern.
#[test]
fn schreibfehler_hinweis_weg_wenn_stand_verfaellt() {
    let d = TempDir::new("nl2-schreibfehler-verfaellt");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    l.fake.set_auto_edit_answer(false);
    speichern(&mut l, 0.3, 1);
    let (_, req1) = upserts(&l)[0];
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    l.warte("Bild 2", |l| {
        l.a().session().and_then(|s| s.image_id) == Some(ImageId(2))
            && l.a().stage() == lumen::session::Stage::Editable
    });
    l.fake.push(CatalogEvent::EditFailed {
        req: req1,
        id: ImageId(1),
        msg: "Katalog belegt".into(),
    });
    l.laufen(1);
    assert!(schreibfehler_hinweis(&l), "Hinweis fuer Bild 1");
    let n = upserts(&l).len();
    l.fake.push(CatalogEvent::Corrupt);
    l.laufen(2);
    l.klick_id(ids::CATALOG_RECREATE);
    l.laufen(1);
    assert_eq!(l.fake.count(|c| *c == Call::Recreate), 1);
    assert!(
        !schreibfehler_hinweis(&l),
        "nichts liegt mehr ungespeichert, Hinweis weg"
    );
    l.schritt(|i| i.events.push(Event::WindowFocused(true)));
    l.laufen(2);
    assert_eq!(upserts(&l).len(), n, "verfallener Stand nicht gesendet");
}

/// Nachlauf app-data 3: der Fake antwortet wie der Writer (Revision
/// geprueft, `ImagesChanged` nach `EditStored`). Ein eigenes Speichern im
/// Editor loest das Neuladen aus („nichts Neues“): kein Konflikt-Banner,
/// kein Undo-Schritt, kein Konflikt, kein zweites Speichern.
#[test]
fn eigenes_speichern_ohne_konflikt_und_undo_schritt() {
    let d = TempDir::new("nl-echo");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    l.fake.set_echo_images_changed(true);
    l.fake.set_auto_load_answer(true);
    let lade = lade_aufrufe(&l, 1);
    speichern(&mut l, 0.5, 1);
    l.laufen(3);
    assert_eq!(revision_offen(&l), 1);
    assert_eq!(l.fake.revision(ImageId(1)), 1);
    assert!(
        lade_aufrufe(&l, 1) > lade,
        "Neuladen nach eigenem Speichern"
    );
    let schritte = l.a().state().past_len();
    l.uhr.advance(2_000);
    l.laufen(3);
    assert_eq!(l.a().state().past_len(), schritte, "kein Undo-Schritt");
    assert!(!l.gibt(ids::EDITOR_CONFLICT_NOTICE), "kein Banner");
    assert_eq!(l.a().edit_counters().conflicts, 0);
    assert_eq!(upserts(&l).len(), 1, "kein zweites Speichern");
    assert_eq!(belichtung(&l), 0.5);
    // Der Fake prueft die Revision wie `edits::upsert`.
    use lumen::catalog_bridge::CatalogPort;
    l.fake.clear_calls();
    l.fake.upsert_edit(ImageId(1), &stand(0.9), 1, None, 999);
    let antworten = l.fake.poll();
    assert!(
        antworten.iter().any(|e| matches!(
            e,
            CatalogEvent::EditConflict {
                req: 999,
                current_revision: 1,
                ..
            }
        )),
        "{antworten:?}"
    );
}

/// Nachlauf app-data 4: das Neuladen kommt mitten in einer Geste, die
/// danach weitergeht (0,3, dann 0,6). Nach dem Loslassen gilt der
/// Katalog-Stand; Strg+Z fuehrt auf den Endstand der Geste, nicht auf den
/// nie losgelassenen Zwischenwert.
#[test]
fn neuladen_waehrend_geste_kein_zwischenstand_im_verlauf() {
    let d = TempDir::new("nl-geste");
    let mut l = echte_bibliothek(&d, 2, |_| {});
    l.oeffne_editor(1);
    zur_bibliothek(&mut l);
    l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(1)]));
    l.laufen(1);
    zum_editor(&mut l);
    let lade = l
        .fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::LoadEdit(i, r) if *i == ImageId(1) => Some(*r),
            _ => None,
        })
        .unwrap();
    l.app().set_drag(true);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    l.fake.push(CatalogEvent::Edit {
        req: lade,
        id: ImageId(1),
        state: Some(Box::new(stand(-0.5))),
        revision: 1,
        sidecar: None,
    });
    l.step();
    assert_eq!(belichtung(&l), 0.3, "Geste bleibt");
    // Die Geste geht weiter (die Oberflaeche beendet sie im Test je Frame).
    l.app().set_drag(true);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.6);
    l.step();
    assert_eq!(belichtung(&l), 0.6);
    l.app().set_drag(false);
    l.laufen(2);
    assert_eq!(belichtung(&l), -0.5, "nach der Geste neu geladen");
    l.taste(Key::Z, Modifiers::COMMAND);
    assert_eq!(belichtung(&l), 0.6, "Endstand der Geste, kein Zwischenwert");
}

/// Nachlauf app-data 6: Writer beendet. „Anwenden“ nimmt der Katalog nicht
/// an: der Dialog laeuft nicht (Knoepfe bleiben bedienbar), Fehlertext im
/// Dialog; ebenso Rueckgaengig (Toast mit Fehlertext, Menue bleibt an).
#[test]
fn toter_writer_dialog_und_rueckgaengig_haengen_nicht() {
    let mut l = bibliothek(3);
    bereit(&mut l, &[1, 2]);
    l.fake.set_writer_gone(true);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    l.laufen(1);
    assert_eq!(apply_calls(&l).len(), 1, "versucht");
    let d = l.a().batch_dialog().expect("Dialog bleibt offen");
    assert!(d.running.is_none(), "laeuft nicht");
    assert_eq!(d.error.as_deref(), Some(BatchDbError::Busy.text().as_str()));
    assert!(!l.aus(ids::BATCH_CANCEL), "abbrechbar");
    // Writer wieder da: derselbe Dialog wendet an.
    l.fake.set_writer_gone(false);
    l.klick_id(ids::BATCH_APPLY_CONFIRM);
    l.laufen(1);
    assert_eq!(apply_calls(&l).len(), 2);
    erfolg(&mut l, &[1, 2]);
    // Rueckgaengig mit gueltigem Datensatz, Writer weg.
    l.spaeter(100);
    antworte_status(&mut l, Some(info(2)));
    l.fake.set_writer_gone(true);
    l.app().dispatch(cmd::PRESETS_BATCH_UNDO);
    l.laufen(1);
    assert_eq!(undo_calls(&l).len(), 1, "versucht");
    assert!(undo_eintrag(&l).enabled, "kein Lauf unterwegs");
    assert_eq!(l.text(ids::BATCH_TOAST), UndoError::Busy.text());
}

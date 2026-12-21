//! Editor ab 100 %: Abzeichen „Vorschau“ und „In der Lupe 1:1 prüfen“
//! (Plan N7 Task 15, Spec „Editor: Zoom ab 100 %“, Manuel O4 = a).
//! `FakeCatalog`, `FakeRenderer`, `FakeLoupeOpen`; die Editor-Bilder sind
//! echte JPEGs (Proxy kleiner als die Quelle nur beim grossen Bild).

mod common;

use std::collections::HashMap;

use common::TempDir;
use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek_ids, jpeg, zeile};
use egui::{Key, Modifiers};
use egui_kittest::kittest::NodeT;
use lumen::loupe::{FakeLoupeOpen, OpenedFrom};
use lumen::render::RenderSlot;
use lumen::session::Stage;
use lumen::strings;
use lumen::ui::{Menu, ids};
use lumen::view::View as MainView;
use lumen_catalog::EditRow;
use lumen_catalog::schema::ImageRow;
use lumen_catalog::{CatalogEvent, ImageId};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::editor::EditorState;
use lumen_core::editor::keys::cmd;
use lumen_core::editor::view::{self, visible_center_out_uv};
use lumen_core::transform::CropRect;

// ----- Helfer -----

/// Breite und Hoehe des grossen Testbildes (Proxy im 1420er Fenster ist
/// kleiner).
const GROSS: [u32; 2] = [2000, 1500];

struct T {
    l: L,
    #[allow(dead_code)]
    open: FakeLoupeOpen,
    _d: TempDir,
}

fn gross_jpeg(path: &std::path::Path) {
    let img = image::RgbImage::from_fn(GROSS[0], GROSS[1], |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

/// Bibliothek mit `n` echten JPEGs; Bild 1 gross (`gross`) oder 40 x 30.
fn aufbau(name: &str, n: i64, gross: bool) -> T {
    let d = TempDir::new(name);
    let zeilen: HashMap<i64, ImageRow> = (1..=n)
        .map(|id| {
            let mut r = zeile(id);
            r.path = d.join(format!("b{id}.jpg"));
            if id == 1 && gross {
                gross_jpeg(&r.path);
                r.width = Some(GROSS[0]);
                r.height = Some(GROSS[1]);
            } else {
                jpeg(&r.path);
                r.width = Some(40);
                r.height = Some(30);
            }
            (id, r)
        })
        .collect();
    let open = FakeLoupeOpen::default();
    let o2 = open.clone();
    let l = bibliothek_ids(
        (1..=n).map(ImageId).collect(),
        Aufbau {
            zeilen,
            deps: Box::new(move |d| d.loupe_open = Some(Box::new(o2))),
            ..Aufbau::default()
        },
    );
    T { l, open, _d: d }
}

impl T {
    fn full_scale(&self) -> f64 {
        self.l
            .a()
            .zoom_preview()
            .expect("Zoom-Anzeige mit Bild")
            .full_scale
    }

    /// Zoom setzen (reine Anzeige) und zwei Frames laufen lassen.
    fn zoom(&mut self, z: f64) {
        self.l.app().view_ui_mut().view.zoom = z;
        self.l.laufen(1);
    }

    /// Zoom so, dass `full_scale` mindestens `ziel` ist (kleinster solcher
    /// Zoom ab `ziel / full_scale(1)`).
    fn zoom_auf(&mut self, ziel: f64) {
        self.zoom(1.0);
        let fs1 = self.full_scale();
        let mut z = ziel / fs1;
        loop {
            self.zoom(z);
            if self.full_scale() >= ziel {
                return;
            }
            z = z.next_up();
        }
    }

    fn lupe_offen(&self) -> bool {
        self.l.a().loupe_is_open()
    }

    fn eintrag(&self) -> lumen::ui::MenuEntry {
        self.l
            .a()
            .menu_model()
            .entries(Menu::View)
            .iter()
            .find(|e| e.id == cmd::VIEW_LOUPE_1TO1)
            .expect("Menueeintrag „In der Lupe 1:1 prüfen“")
            .clone()
    }

    fn beschreibung(&self, id: &str) -> Option<String> {
        common::by_test_id(&self.l.h, id)
            .accesskit_node()
            .description()
    }
}

fn read_edit_nach(l: &L, ab: usize) -> Option<(ImageId, u64)> {
    l.fake.calls()[ab..].iter().find_map(|c| match c {
        Call::ReadEdit(id, r) => Some((*id, *r)),
        _ => None,
    })
}

// ----- Abzeichen -----

#[test]
fn abzeichen_ab_full_scale_1() {
    let mut t = aufbau("t15-abzeichen", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    let s = t.l.a().session().unwrap();
    let proxy = s.proxy.as_ref().unwrap();
    assert!(
        proxy.width < GROSS[0],
        "Proxy {} kleiner als die Quelle",
        proxy.width
    );
    t.zoom(1.0);
    let fs1 = t.full_scale();
    assert!(fs1 > 0.1 && fs1 < 1.0, "eingepasst unter 100 %: {fs1}");
    assert!(!t.l.gibt(ids::EDITOR_ZOOM_PREVIEW));
    assert!(!t.l.gibt(ids::EDITOR_LOUPE_1TO1));
    t.zoom(0.99 / fs1);
    assert!((t.full_scale() - 0.99).abs() < 1e-9);
    assert!(!t.l.a().zoom_preview().unwrap().badge);
    assert!(!t.l.gibt(ids::EDITOR_ZOOM_PREVIEW), "0,99: kein Abzeichen");
    assert!(!t.l.gibt(ids::EDITOR_LOUPE_1TO1), "0,99: kein Knopf");
    t.zoom_auf(1.0);
    assert!((t.full_scale() - 1.0).abs() < 1e-12, "{}", t.full_scale());
    assert!(t.l.a().zoom_preview().unwrap().badge);
    assert_eq!(t.l.text(ids::EDITOR_ZOOM_PREVIEW), strings::ZOOM_PREVIEW);
    assert_eq!(
        t.beschreibung(ids::EDITOR_ZOOM_PREVIEW).as_deref(),
        Some(strings::ZOOM_PREVIEW_TITLE)
    );
    assert!(t.l.gibt(ids::EDITOR_LOUPE_1TO1), "1,0: Knopf daneben");
    assert_eq!(t.l.text(ids::EDITOR_LOUPE_1TO1), strings::CMD_LOUPE_1TO1);
    assert!(!t.l.aus(ids::EDITOR_LOUPE_1TO1));
}

#[test]
fn kein_abzeichen_bei_kleinem_jpeg() {
    let mut t = aufbau("t15-klein", 2, false);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    let s = t.l.a().session().unwrap();
    let proxy = s.proxy.as_ref().unwrap();
    assert_eq!([proxy.width, proxy.height], [40, 30], "Proxy = Quelle");
    t.zoom_auf(1.0);
    assert!(t.full_scale() >= 1.0);
    assert!(!t.l.a().zoom_preview().unwrap().badge);
    assert!(!t.l.gibt(ids::EDITOR_ZOOM_PREVIEW), "echte Pixel");
    // Der Knopf steht ab 1,0 trotzdem (Spec: sichtbar ab `full_scale`).
    assert!(t.l.gibt(ids::EDITOR_LOUPE_1TO1));
    let pct = (t.l.a().view_ui().view.zoom * 100.0).round() as i64;
    assert_eq!(t.l.text(ids::EDITOR_RESET_VIEW), format!("{pct} %"));
}

#[test]
fn accesskit_name_mit_vorschau() {
    let mut t = aufbau("t15-a11y", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.zoom(1.0);
    let pct = |t: &T| (t.l.a().view_ui().view.zoom * 100.0).round() as i64;
    assert_eq!(
        t.l.text(ids::EDITOR_RESET_VIEW),
        format!("{} %", pct(&t)),
        "unter 100 % ohne Zusatz"
    );
    t.zoom_auf(1.5);
    assert_eq!(
        t.l.text(ids::EDITOR_RESET_VIEW),
        format!("{} %, Vorschau", pct(&t))
    );
}

// ----- In der Lupe 1:1 pruefen -----

#[test]
fn knopf_oeffnet_gezoomte_lupe_am_ausschnitt() {
    let mut t = aufbau("t15-knopf", 3, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.zoom_auf(2.0);
    t.l.app().view_ui_mut().view.pan = [180.0, -90.0];
    t.l.laufen(1);
    // Ungespeicherte Aenderung: der Knopf flusht sie vor dem Oeffnen.
    t.l.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.l.laufen(1);
    assert!(t.l.fake.upserted().is_empty(), "noch nicht gespeichert");
    let vp = view_rect(t.l.a().viewport_rect().expect("Viewport"));
    let bild = view_rect(t.l.a().image_rect().expect("Bildrechteck"));
    let [x, y] = visible_center_out_uv(vp, bild);
    assert!((x - 0.5).abs() > 0.01, "Ausschnitt nicht mittig: {x}");
    let vorher = t.l.fake.calls().len();
    t.l.klick_id(ids::EDITOR_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    let v = t.l.a().loupe().unwrap();
    assert_eq!(v.opened_from, OpenedFrom::Editor);
    assert_eq!(v.state.current, 1);
    let z = v.state.zoom.expect("sofort 1:1");
    assert!(
        (z.x - x).abs() < 1e-9 && (z.y - y).abs() < 1e-9,
        "Anker {z:?} statt {x}/{y}"
    );
    // Liste = Ergebnis der Bibliothek.
    assert_eq!(t.l.text(ids::LOUPE_POSITION), "1 / 3");
    // Autosave vor dem Lesen der Lupe geflusht.
    let calls = t.l.fake.calls();
    let upsert = calls[vorher..]
        .iter()
        .position(|c| matches!(c, Call::UpsertEdit(ImageId(1), ..)))
        .expect("geflusht");
    let lesen = calls[vorher..]
        .iter()
        .position(|c| matches!(c, Call::ReadEdit(ImageId(1), _)))
        .expect("Lupe liest den Stand");
    assert!(upsert < lesen, "erst flushen, dann oeffnen");
    assert_eq!(
        t.l.fake
            .upserted()
            .last()
            .unwrap()
            .state
            .adjustments
            .exposure,
        0.4
    );
    // Der Katalog antwortet noch mit dem alten Stand (Upsert unbestaetigt):
    // die Lupe zeigt trotzdem den Editor-Stand.
    let (id, req) = read_edit_nach(&t.l, vorher).unwrap();
    t.l.fake.push(CatalogEvent::EditRead { req, id, row: None });
    t.l.laufen(2);
    let stand = t.l.a().loupe().unwrap().img.edit_state().unwrap();
    assert_eq!(stand.adjustments.exposure, 0.4);
}

#[test]
fn nicht_in_der_liste_nur_dieses_bild() {
    let mut t = aufbau("t15-liste", 3, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    // Filter der Bibliothek ohne Bild 1.
    t.l.antworte_query(vec![ImageId(2), ImageId(3)]);
    t.l.laufen(2);
    assert_eq!(
        t.l.a().library().ids(),
        &[ImageId(2), ImageId(3)],
        "Bild 1 nicht im Ergebnis"
    );
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    assert_eq!(t.l.a().loupe().unwrap().state.current, 1);
    assert_eq!(t.l.text(ids::LOUPE_POSITION), "1 / 1");
    // Die Liste bleibt bei diesem Bild, auch nach einem weiteren Frame.
    t.l.laufen(3);
    assert!(t.lupe_offen());
    assert_eq!(t.l.text(ids::LOUPE_POSITION), "1 / 1");
    assert!(t.l.aus(ids::LOUPE_NEXT));
}

#[test]
fn esc_kehrt_in_editor_zurueck() {
    let mut t = aufbau("t15-esc", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.l.laufen(1);
    t.l.uhr.advance(300);
    t.l.laufen(1);
    let past = t.l.a().state().past_len();
    let future = t.l.a().state().future_len();
    assert!(past > 0);
    let installs_vorher = proxy_installs(&t);
    for schliessen in [Schliessen::Esc, Schliessen::Knopf] {
        t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
        t.l.laufen(2);
        assert!(t.lupe_offen());
        assert_eq!(t.l.a().view(), MainView::Editor);
        match schliessen {
            Schliessen::Esc => {
                t.l.taste(Key::Escape, Modifiers::NONE);
                assert!(t.lupe_offen(), "erstes Esc verlaesst nur den Zoom");
                t.l.taste(Key::Escape, Modifiers::NONE);
            }
            Schliessen::Knopf => t.l.klick_id(ids::LOUPE_CLOSE),
        }
        t.l.laufen(2);
        assert!(!t.lupe_offen(), "{schliessen:?} schliesst");
        assert_eq!(t.l.a().view(), MainView::Editor, "zurueck im Editor");
        assert_eq!(t.l.a().state().past_len(), past, "Undo-Historie gleich");
        assert_eq!(t.l.a().state().future_len(), future);
        assert_eq!(t.l.a().state().adjustments.exposure, 0.3);
        t.l.warte("Editor-GPU neu aufgebaut", |l| {
            l.a()
                .session()
                .is_some_and(|s| s.proxy_installed && s.stage == Stage::Editable)
        });
        fokus_auf_viewport(&mut t.l, &format!("{schliessen:?}"));
    }
    assert_eq!(t.l.render.editor_releases(), 2);
    assert_eq!(proxy_installs(&t), installs_vorher + 2);
    // Strg+Z wirkt wie vorher.
    t.l.taste(Key::Z, Modifiers::CTRL);
    t.l.laufen(1);
    assert_eq!(t.l.a().state().adjustments.exposure, 0.0);
}

/// N11 Task 7: Reiter Bibliothek bei einer Lupe aus dem Editor schliesst
/// die Lupe und landet auf dem Bild der Sitzung (auch nach Blaettern).
#[test]
fn reiter_bibliothek_aus_editor_lupe() {
    let mut t = aufbau("t7-reiter-bib", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.l.a().loupe().unwrap().state.current, 2);
    t.l.klick_id(ids::VIEW_LIBRARY);
    t.l.laufen(3);
    assert!(!t.lupe_offen(), "Lupe zu");
    assert_eq!(t.l.a().view(), MainView::Library);
    assert_eq!(t.l.a().library().active(), Some(ImageId(1)), "Sitzungsbild");
    assert_eq!(t.l.a().session().and_then(|s| s.image_id), Some(ImageId(1)));
}

#[derive(Debug, Clone, Copy)]
enum Schliessen {
    Esc,
    Knopf,
}

#[test]
fn lose_datei_befehl_aus() {
    let mut t = aufbau("t15-lose", 1, false);
    let p = t._d.join("lose.jpg");
    gross_jpeg(&p);
    t.l.app().open(p);
    t.l.warte("lose Datei bearbeitbar", |l| {
        l.a().stage() == Stage::Editable
    });
    t.l.laufen(2);
    assert_eq!(
        t.l.a().session().unwrap().image_id,
        None,
        "nicht im Katalog"
    );
    t.zoom_auf(1.0);
    assert!(t.l.gibt(ids::EDITOR_ZOOM_PREVIEW));
    assert!(t.l.gibt(ids::EDITOR_LOUPE_1TO1));
    assert!(t.l.aus(ids::EDITOR_LOUPE_1TO1));
    assert_eq!(
        t.beschreibung(ids::EDITOR_LOUPE_1TO1).as_deref(),
        Some(strings::LOUPE_1TO1_CATALOG_ONLY)
    );
    assert_eq!(
        strings::LOUPE_1TO1_CATALOG_ONLY,
        "Nur für Bilder im Katalog"
    );
    let e = t.eintrag();
    assert!(!e.enabled);
    assert_eq!(e.hover.as_deref(), Some("Nur für Bilder im Katalog"));
    assert_eq!(t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1), None);
    t.l.laufen(2);
    assert!(!t.lupe_offen());
}

#[test]
fn fehlendes_bild_aus() {
    let mut t = aufbau("t15-fehlt", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    assert!(t.eintrag().enabled, "Menue immer, mit Bild im Katalog");
    assert_eq!(t.eintrag().hover, None);
    let mut r = t.l.zeilen[&1].clone();
    r.missing = true;
    t.l.zeilen.insert(1, r);
    t.l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(1)]));
    t.l.laufen(3);
    t.zoom_auf(1.0);
    let e = t.eintrag();
    assert!(!e.enabled, "fehlt: aus wie `loupe-edit`");
    assert_eq!(e.hover.as_deref(), Some(strings::LOUPE_FILE_MISSING));
    assert!(t.l.aus(ids::EDITOR_LOUPE_1TO1));
    assert_eq!(
        t.beschreibung(ids::EDITOR_LOUPE_1TO1).as_deref(),
        Some(strings::LOUPE_FILE_MISSING)
    );
    assert_eq!(t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1), None);
    assert!(!t.lupe_offen());
}

#[test]
fn editor_frame_nicht_teurer() {
    let mut t = aufbau("t15-frame", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(3);
    let vorher = t.l.render.develop_calls(RenderSlot::Editor);
    assert!(vorher > 0);
    for _ in 0..8 {
        t.l.taste(Key::Plus, Modifiers::NONE);
    }
    t.l.laufen(3);
    assert!(t.full_scale() >= 1.0, "ueber 100 %: {}", t.full_scale());
    assert!(t.l.gibt(ids::EDITOR_ZOOM_PREVIEW));
    assert_eq!(
        t.l.render.develop_calls(RenderSlot::Editor),
        vorher,
        "Zoomen rendert nicht"
    );
}

#[test]
fn ohne_schwenk_anker_in_der_bildmitte() {
    // Gegenprobe zum Anker: ohne Schwenk ist die Mitte die Bildmitte.
    let mut t = aufbau("t15-mitte", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.zoom_auf(1.2);
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    let z = t.l.a().loupe().unwrap().state.zoom.unwrap();
    assert!(
        (z.x - 0.5).abs() < 1e-6 && (z.y - 0.5).abs() < 1e-6,
        "{z:?}"
    );
}

fn proxy_installs(t: &T) -> usize {
    t.l.render
        .installs()
        .iter()
        .filter(|k| **k == lumen::render::PreparedKind::Proxy)
        .count()
}

fn view_rect(r: egui::Rect) -> view::Rect {
    lumen::ui::viewport::to_core(r)
}

// ----- Fix-Runde 1 -----

/// Katalog-Edit mit Belichtung `ev`.
fn katalog_stand(ev: f64) -> lumen_core::edit_state::ImageEditState {
    let mut st = EditorState::new().to_edit_state();
    st.adjustments.exposure = ev;
    st
}

/// Der Viewport bekommt den Fokus, sobald er ohne Modal darueber gezeichnet
/// ist (der Neuaufbau der Editor-GPU laeuft auf einem eigenen Thread).
fn fokus_auf_viewport(l: &mut L, was: &str) {
    l.warte(&format!("{was}: Fokus auf dem Viewport"), |l| {
        l.fokus_id().as_deref() == Some(ids::EDITOR_CANVAS)
    });
}

/// Letzte `load_edit`-Anfrage fuer `id`.
fn letztes_load_edit(l: &L, id: i64) -> Option<u64> {
    l.fake.calls().iter().rev().find_map(|c| match c {
        Call::LoadEdit(i, r) if *i == ImageId(id) => Some(*r),
        _ => None,
    })
}

fn load_edits(l: &L, id: i64) -> usize {
    l.fake
        .count(|c| matches!(c, Call::LoadEdit(i, _) if *i == ImageId(id)))
}

/// Decoder, der eine Vorschau liefert und den Decode bis zum Abbruch
/// anhaelt (Bild bleibt in `Stage::Preview`), wie in `preset_dialog.rs`.
struct HalteDecoder;

const HALTE_KENNUNG: &[u8] = b"LUMENT15HALT";

impl lumen_raw::Decoder for HalteDecoder {
    fn id(&self) -> &str {
        "lumen-t15-halt"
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

/// Review Important 1: vor `Editable` hat der Editor noch den Standardstand;
/// die Lupe zeigt dann den Katalog-Stand (wie aus der Bibliothek).
#[test]
fn vorschau_zeigt_katalog_stand() {
    let d = TempDir::new("t15-vorschau");
    let mut z = zeile(1);
    z.path = d.join("halt.NEF");
    let mut b = b"II*\0".to_vec();
    b.extend_from_slice(HALTE_KENNUNG);
    b.resize(256, 0);
    std::fs::write(&z.path, b).unwrap();
    let open = FakeLoupeOpen::default();
    let o2 = open.clone();
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: [(1, z)].into_iter().collect(),
            deps: Box::new(move |d| {
                let mut r = lumen_raw::DecoderRegistry::with_builtin();
                r.register(std::sync::Arc::new(HalteDecoder), 10);
                d.registry = std::sync::Arc::new(r);
                d.loupe_open = Some(Box::new(o2));
            }),
            ..Aufbau::default()
        },
    );
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    let req = letztes_load_edit(&l, 1).expect("kein load_edit");
    l.fake.push(CatalogEvent::Edit {
        req,
        id: ImageId(1),
        state: Some(Box::new(katalog_stand(0.7))),
        revision: 3,
        sidecar: None,
    });
    l.laufen(1);
    l.warte("Bild 1 Vorschau", |l| l.a().stage() == Stage::Preview);
    assert_eq!(
        l.a().state().adjustments.exposure,
        0.0,
        "noch Standardstand"
    );
    let vorher = l.fake.calls().len();
    l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    l.laufen(2);
    assert!(l.a().loupe_is_open());
    let (id, req) = read_edit_nach(&l, vorher).expect("Lupe liest den Stand");
    l.fake.push(CatalogEvent::EditRead {
        req,
        id,
        row: Some(Box::new(EditRow {
            state: katalog_stand(0.7),
            revision: 3,
            edit_hash: [7; 32],
            provisional: false,
        })),
    });
    l.laufen(2);
    let stand = l.a().loupe().unwrap().img.edit_state().unwrap();
    assert_eq!(stand.adjustments.exposure, 0.7, "Katalog-Stand");
    assert!(
        !l.fake.calls()[vorher..]
            .iter()
            .any(|c| matches!(c, Call::UpsertEdit(..))),
        "vor Editable nichts gespeichert"
    );
    drop(open);
}

/// Review Important 2: „Bearbeiten“ am Bild der Editor-Sitzung kehrt zurueck
/// wie Schliessen (kein Neuoeffnen, kein Decode, Verlauf bleibt); an einem
/// anderen Bild oeffnet es dieses.
#[test]
fn bearbeiten_am_eigenen_bild_kehrt_zurueck() {
    let mut t = aufbau("t15-bearbeiten", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.l.laufen(1);
    t.l.uhr.advance(300);
    t.l.laufen(1);
    let past = t.l.a().state().past_len();
    assert!(past > 0);
    let laden = load_edits(&t.l, 1);
    let installs = proxy_installs(&t);
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    t.l.klick_id(ids::LOUPE_EDIT);
    t.l.laufen(2);
    assert!(!t.lupe_offen());
    assert_eq!(t.l.a().view(), MainView::Editor);
    assert_eq!(load_edits(&t.l, 1), laden, "nicht neu geoeffnet");
    assert_eq!(t.l.a().state().past_len(), past, "Verlauf bleibt");
    assert_eq!(t.l.a().state().adjustments.exposure, 0.3);
    t.l.warte("Editor-GPU neu aufgebaut", |l| {
        l.a()
            .session()
            .is_some_and(|s| s.proxy_installed && s.stage == Stage::Editable)
    });
    assert_eq!(
        proxy_installs(&t),
        installs + 1,
        "nur der Neuaufbau, kein Decode"
    );
    fokus_auf_viewport(&mut t.l, "Bearbeiten");
    // Anderes Bild (geblaettert): oeffnet dieses im Editor.
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.l.a().loupe().unwrap().state.current, 2);
    t.l.klick_id(ids::LOUPE_EDIT);
    t.l.laufen(2);
    assert!(!t.lupe_offen());
    assert!(load_edits(&t.l, 2) >= 1, "Bild 2 geoeffnet");
    assert_eq!(t.l.a().session().and_then(|s| s.image_id), Some(ImageId(2)));
}

/// Review Minor: leert sich die Liste der Bibliothek, schliesst die Lupe und
/// der Fokus geht auf den Viewport.
#[test]
fn leere_liste_fokus_auf_viewport() {
    let mut t = aufbau("t15-leer", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    t.l.antworte_query(vec![]);
    t.l.laufen(3);
    assert!(!t.lupe_offen(), "leere Liste schliesst");
    assert_eq!(t.l.a().view(), MainView::Editor);
    fokus_auf_viewport(&mut t.l, "leere Liste");
}

/// Review Minor: laedt der Editor bei offener Lupe neu (Konflikt), zeigt die
/// Lupe den neuen Stand.
#[test]
fn neuladen_des_editors_folgt_in_der_lupe() {
    let mut t = aufbau("t15-neuladen", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.l.laufen(1);
    t.l.fake.set_auto_edit_answer(false);
    let vorher = t.l.fake.calls().len();
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    let upsert = t.l.fake.calls()[vorher..]
        .iter()
        .find_map(|c| match c {
            Call::UpsertEdit(ImageId(1), _, r) => Some(*r),
            _ => None,
        })
        .expect("geflusht");
    let (id, req) = read_edit_nach(&t.l, vorher).unwrap();
    t.l.fake.push(CatalogEvent::EditRead { req, id, row: None });
    t.l.laufen(1);
    assert_eq!(
        t.l.a()
            .loupe()
            .unwrap()
            .img
            .edit_state()
            .unwrap()
            .adjustments
            .exposure,
        0.4
    );
    let laden = load_edits(&t.l, 1);
    t.l.fake.push(CatalogEvent::EditConflict {
        req: upsert,
        id: ImageId(1),
        current_revision: 4,
    });
    t.l.laufen(1);
    assert_eq!(load_edits(&t.l, 1), laden + 1, "Katalogstand angefragt");
    let req = letztes_load_edit(&t.l, 1).unwrap();
    t.l.fake.push(CatalogEvent::Edit {
        req,
        id: ImageId(1),
        state: Some(Box::new(katalog_stand(-1.0))),
        revision: 4,
        sidecar: None,
    });
    t.l.laufen(2);
    assert_eq!(
        t.l.a().state().adjustments.exposure,
        -1.0,
        "Editor neu geladen"
    );
    assert!(t.lupe_offen());
    assert_eq!(
        t.l.a()
            .loupe()
            .unwrap()
            .img
            .edit_state()
            .unwrap()
            .adjustments
            .exposure,
        -1.0,
        "Lupe folgt"
    );
}

/// Review Minor: im Crop-Modus zeigt der Viewport den Identitaets-Crop; der
/// Anker wird ueber das Crop-Rechteck in Ausgabe-UV umgerechnet.
#[test]
fn crop_modus_anker_in_ausgabe_uv() {
    let mut t = aufbau("t15-crop", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.app().set_crop_rect(CropRect {
        x0: 0.5,
        y0: 0.0,
        x1: 1.0,
        y1: 1.0,
    });
    t.l.laufen(1);
    t.l.app().dispatch(cmd::GEOMETRY_CROP_TOGGLE);
    t.l.laufen(2);
    assert!(t.l.a().view_ui().crop_mode);
    t.zoom_auf(1.2);
    let vp = view_rect(t.l.a().viewport_rect().unwrap());
    let bild = view_rect(t.l.a().image_rect().unwrap());
    let [ax, ay] = visible_center_out_uv(vp, bild);
    // Winkel 0: Crop in Anzeige-UV = Crop-Rechteck.
    let ex = ((ax - 0.5) / 0.5).clamp(0.0, 1.0);
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    let z = t.l.a().loupe().unwrap().state.zoom.expect("1:1");
    assert!(
        (z.x - ex).abs() < 1e-9,
        "x {} statt {ex} (Anzeige {ax})",
        z.x
    );
    assert!((z.y - ay).abs() < 1e-9, "y {} statt {ay}", z.y);
    assert!((z.x - ax).abs() > 0.01, "umgerechnet, nicht Anzeige-UV");
}

// ----- Fix-Runde 1 Task 16: Vollbild der Editor-Sitzung in der Lupe -----

/// Wartet, bis das Vollbild der Editor-Sitzung `id` da ist (ueber den
/// Export-Eintrag des offenen Bildes).
fn sitzung_mit_full(t: &mut T, id: i64) -> std::sync::Arc<lumen_raw::Rgb16Image> {
    t.l.oeffne_editor(id);
    t.l.warte("Full der Sitzung", |l| {
        l.a().session().is_some_and(|s| s.full_available)
    });
    t.l.a()
        .live_export_item()
        .and_then(|e| e.live)
        .map(|(_, full, _, _)| full)
        .expect("Vollbild der Sitzung")
}

/// Lupe aus der Bibliothek auf dem Bild der ruhenden Sitzung: das Vollbild
/// der Sitzung geht an `lumen-loupe-open` (kein zweiter Decode, kein zweites
/// `Full` im Speicher).
#[test]
fn lupe_auf_bild_der_sitzung_nutzt_deren_vollbild() {
    let mut t = aufbau("t16-bereit-gleich", 3, true);
    let full = sitzung_mit_full(&mut t, 1);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(2);
    t.l.app().open_loupe(ImageId(1), OpenedFrom::Key);
    t.l.laufen(2);
    let p = t.open.provided();
    assert_eq!(
        p.len(),
        1,
        "{:?}",
        p.iter().map(|x| x.0).collect::<Vec<_>>()
    );
    assert_eq!(p[0].0, 1);
    assert_eq!(p[0].1, t.l.a().session().unwrap().path);
    assert!(std::sync::Arc::ptr_eq(&p[0].2, &full), "dasselbe Vollbild");
    let (fenster, _) = t.open.requests().last().cloned().expect("Auftrag");
    assert_eq!(
        fenster[0].as_ref().map(|e| e.0),
        Some(1),
        "Bild 1 im Fenster"
    );
}

/// Auch aus dem Editor (`VIEW_LOUPE_1TO1`, Task 15) und als Nachbar im
/// Fenster; ein Fenster ohne das Bild der Sitzung stellt nichts bereit.
#[test]
fn vollbild_der_sitzung_aus_editor_und_als_nachbar() {
    let mut t = aufbau("t16-bereit-editor", 5, true);
    sitzung_mit_full(&mut t, 1);
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    assert_eq!(
        t.open.provided().iter().map(|x| x.0).collect::<Vec<_>>(),
        vec![1]
    );
    t.l.app().close_loupe(false);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(2);
    // Fenster {3, 4, 2}: Bild 1 nicht darin.
    t.l.app().open_loupe(ImageId(3), OpenedFrom::Key);
    t.l.laufen(2);
    assert_eq!(t.open.provided().len(), 1, "nichts neu bereitgestellt");
    // Zurueck auf 2: Fenster {2, 1, 3} enthaelt Bild 1 als Nachbarn.
    t.l.app().dispatch(cmd::LOUPE_PREV);
    t.l.laufen(2);
    let ids: Vec<i64> = t.open.provided().iter().map(|x| x.0).collect();
    assert_eq!(ids, vec![1, 1]);
}

// ----- Fix-Runde 2 Task 16, Ruling A: Sitzung gibt `Full` bei offener Lupe ab -----

/// Sitzung auf Bild 1 mit Aenderung (Verlauf), zurueck in die Bibliothek.
fn sitzung_mit_verlauf(t: &mut T) -> (std::sync::Arc<lumen_raw::Rgb16Image>, usize) {
    let full = sitzung_mit_full(t, 1);
    t.l.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    t.l.laufen(1);
    t.l.uhr.advance(2_000);
    t.l.laufen(2);
    let past = t.l.a().state().past_len();
    assert!(past > 0);
    // Die Begleitdatei schreibt `lumen-io` asynchron: erst nach der Meldung
    // ist der Stand vor der Lupe vollstaendig (auf WARP kam sie sonst erst
    // nach der Zaehlung, Task 17).
    t.l.warte("Begleitdatei der Sitzung geschrieben", |l| {
        l.fake.count(|c| *c == Call::SidecarWritten(ImageId(1))) >= 1
    });
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(2);
    (full, past)
}

fn upserts(l: &L) -> usize {
    l.fake
        .calls()
        .iter()
        .filter(|c| matches!(c, Call::UpsertEdit(..)))
        .count()
}

fn sidecars(t: &T) -> usize {
    std::fs::read_dir(t._d.join(""))
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .is_ok_and(|e| e.path().extension().is_some_and(|x| x == "lumen"))
        })
        .count()
}

/// Lupe auf einem anderen Bild: die Sitzung gibt `Full` ab (kein Export-
/// Eintrag mehr); zurueck im Editor dekodiert der Loader es neu, Verlauf und
/// Stand bleiben, nichts wird gespeichert.
#[test]
fn sitzung_gibt_full_ab_und_dekodiert_neu() {
    let mut t = aufbau("t16-full-ab", 5, true);
    let (alt, past) = sitzung_mit_verlauf(&mut t);
    let (vorher_upserts, vorher_sidecars) = (upserts(&t.l), sidecars(&t));
    t.l.app().open_loupe(ImageId(3), OpenedFrom::Key);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    assert!(!t.l.a().session().unwrap().full_available, "Full abgegeben");
    assert!(t.l.a().live_export_item().is_none());
    assert!(t.open.provided().is_empty(), "Bild 1 nicht im Fenster");
    assert_eq!(
        std::sync::Arc::strong_count(&alt),
        1,
        "nur noch der Test haelt das alte Full"
    );
    drop(alt);
    t.l.app().close_loupe(false);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::VIEW_EDITOR);
    t.l.laufen(2);
    t.l.warte("Full neu dekodiert", |l| {
        l.a().session().is_some_and(|s| s.full_available)
    });
    assert!(t.l.a().live_export_item().is_some());
    assert_eq!(t.l.a().loupe_counters().session_full_restored, 0);
    assert_eq!(t.l.a().state().past_len(), past, "Verlauf bleibt");
    assert_eq!(t.l.a().state().adjustments.exposure, 0.3);
    t.l.uhr.advance(2_000);
    t.l.laufen(3);
    assert_eq!(upserts(&t.l), vorher_upserts, "nichts gespeichert");
    assert_eq!(sidecars(&t), vorher_sidecars, "keine Begleitdatei");
}

/// Lupe auf dem Bild der Sitzung: `Full` geht an die Lupe (ein Vollbild im
/// Speicher); haelt die Lupe es beim Zurueckwechseln noch, bekommt die
/// Sitzung dasselbe `Arc` zurueck (kein Neu-Decode).
#[test]
fn uebergabe_an_lupe_und_zurueck_an_sitzung() {
    let mut t = aufbau("t16-full-zurueck", 3, true);
    let (alt, past) = sitzung_mit_verlauf(&mut t);
    t.l.app().open_loupe(ImageId(1), OpenedFrom::Key);
    t.l.laufen(2);
    assert!(!t.l.a().session().unwrap().full_available);
    let p = t.open.provided();
    assert_eq!(p.len(), 1);
    assert!(
        std::sync::Arc::ptr_eq(&p[0].2, &alt),
        "Uebergabe ohne Kopie"
    );
    // Die Attrappe haelt das `Arc` wie der Opener-Thread bzw. die Lupe.
    t.l.app().dispatch(cmd::VIEW_EDITOR);
    t.l.laufen(2);
    assert!(!t.lupe_offen());
    assert!(t.l.a().session().unwrap().full_available, "sofort zurueck");
    assert_eq!(t.l.a().loupe_counters().session_full_restored, 1);
    let zurueck =
        t.l.a()
            .live_export_item()
            .and_then(|e| e.live)
            .map(|(_, f, _, _)| f)
            .unwrap();
    assert!(std::sync::Arc::ptr_eq(&zurueck, &alt), "dasselbe Vollbild");
    assert_eq!(t.l.a().state().past_len(), past);
}

/// Ruling B: Lupe zu gibt freien Speicher zurueck (`malloc_trim` auf
/// eigenem Kurzlaeufer, Zaehler in der App).
#[test]
fn lupe_zu_gibt_speicher_zurueck() {
    let mut t = aufbau("t16-trim", 3, false);
    t.l.app().open_loupe(ImageId(2), OpenedFrom::Key);
    t.l.laufen(2);
    let vorher = t.l.a().loupe_counters().heap_trims;
    t.l.app().close_loupe(false);
    t.l.laufen(1);
    assert_eq!(t.l.a().loupe_counters().heap_trims, vorher + 1);
}

// ----- Abschluss-Review R1 app-loupe: Uebergabe des Sitzungs-`Full` -----

/// Finding 2: fehlt die Zeile des Editor-Bildes im RowCache, haelt die
/// Sitzung ihr `Full`, bis die Zeile da ist und es an die Lupe geht (kein
/// zweiter Decode).
#[test]
fn uebergabe_wartet_auf_die_zeile() {
    let mut t = aufbau("r1-uebergabe-zeile", 3, true);
    let full = sitzung_mit_full(&mut t, 1);
    let adresse = std::sync::Arc::as_ptr(&full);
    drop(full);
    t.l.app().__forget_row(ImageId(1));
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(3);
    assert!(t.lupe_offen());
    let p = t.open.provided();
    assert_eq!(
        p.iter().map(|x| x.0).collect::<Vec<_>>(),
        vec![1],
        "Vollbild der Sitzung bereitgestellt"
    );
    assert_eq!(
        std::sync::Arc::as_ptr(&p[0].2),
        adresse,
        "dasselbe Vollbild"
    );
}

/// Decoder, der eine Vorschau liefert und den Decode erst nach
/// `SCHLEUSE_OFFEN` mit einem kleinen Bild beendet.
struct SchleusenDecoder;

const SCHLEUSE_KENNUNG: &[u8] = b"LUMENR1SCHLEUSE";

static SCHLEUSE_OFFEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl lumen_raw::Decoder for SchleusenDecoder {
    fn id(&self) -> &str {
        "lumen-r1-schleuse"
    }

    fn probe(&self, head: &[u8], _ext: &str) -> lumen_raw::Claim {
        if head.len() > 4 + SCHLEUSE_KENNUNG.len()
            && &head[4..4 + SCHLEUSE_KENNUNG.len()] == SCHLEUSE_KENNUNG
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
        HalteDecoder.embedded_preview(_src, _min)
    }

    fn decode(
        &self,
        _src: &lumen_raw::RawSource,
        _mode: lumen_raw::DecodeMode,
        cx: &lumen_raw::TaskCx,
        out: &mut dyn lumen_raw::ImageSink,
    ) -> Result<lumen_raw::RawMeta, lumen_raw::RawError> {
        while !SCHLEUSE_OFFEN.load(std::sync::atomic::Ordering::Relaxed) {
            if cx.is_cancelled() {
                return Err(lumen_raw::RawError::Cancelled);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        out.alloc(64, 48, lumen_raw::PixelFormat::Rgb16)?
            .fill(20_000);
        Ok(lumen_raw::RawMeta::default())
    }
}

/// Finding 3: kommt das `Full` der Sitzung erst nach dem Oeffnen der Lupe,
/// bekommt die Lupe es (ihr eigener Decode endet), statt dass zwei volle
/// Decodes desselben Bildes parallel laufen.
#[test]
fn spaetes_full_der_sitzung_geht_an_die_lupe() {
    let d = TempDir::new("r1-full-spaet");
    let mut z = zeile(1);
    z.path = d.join("schleuse.NEF");
    let mut b = b"II*\0".to_vec();
    b.extend_from_slice(SCHLEUSE_KENNUNG);
    b.resize(256, 0);
    std::fs::write(&z.path, b).unwrap();
    let open = FakeLoupeOpen::default();
    let o2 = open.clone();
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: [(1, z)].into_iter().collect(),
            deps: Box::new(move |d| {
                let mut r = lumen_raw::DecoderRegistry::with_builtin();
                r.register(std::sync::Arc::new(SchleusenDecoder), 10);
                d.registry = std::sync::Arc::new(r);
                d.loupe_open = Some(Box::new(o2));
            }),
            ..Aufbau::default()
        },
    );
    l.oeffne_editor_bis(1, Stage::Preview);
    l.app().dispatch(cmd::VIEW_LIBRARY);
    l.laufen(2);
    l.app().open_loupe(ImageId(1), OpenedFrom::Key);
    l.laufen(2);
    assert!(l.a().loupe_is_open());
    assert!(open.provided().is_empty(), "noch kein Vollbild");
    assert!(
        open.requests()
            .iter()
            .any(|(w, _)| w[0].as_ref().is_some_and(|e| e.0 == 1)),
        "Lupe dekodiert selbst"
    );
    SCHLEUSE_OFFEN.store(true, std::sync::atomic::Ordering::Relaxed);
    l.warte("Vollbild der Sitzung an die Lupe", |_| {
        !open.provided().is_empty()
    });
    l.laufen(2);
    let p = open.provided();
    assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), vec![1]);
    assert_eq!((p[0].2.width, p[0].2.height), (64, 48));
    assert!(
        !l.a().session().unwrap().full_available,
        "Sitzung gab es ab"
    );
}

/// Finding 4: „Im Editor öffnen“ auf einem geblaetterten anderen Bild baut
/// die GPU-Mittel der alten Sitzung nicht erst wieder auf (kein Proxy-Upload,
/// kein `Full` zurueck); das neue Bild bekommt seinen Proxy ueber den Ladeweg.
#[test]
fn bearbeiten_anderes_bild_ohne_neuaufbau_der_alten_sitzung() {
    let mut t = aufbau("r1-anderes-bild", 3, true);
    sitzung_mit_full(&mut t, 1);
    let alt = t.l.a().session().unwrap().generation;
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.l.a().loupe().unwrap().state.current, 2);
    let editor_jobs = |l: &L| {
        l.render
            .proxy_outputs()
            .iter()
            .filter(|(g, o)| *g == alt && *o == lumen::render::ProxyOutputs::Editor)
            .count()
    };
    let vorher = editor_jobs(&t.l);
    t.l.klick_id(ids::LOUPE_EDIT);
    t.l.laufen(2);
    assert!(!t.lupe_offen());
    assert_eq!(t.l.a().session().and_then(|s| s.image_id), Some(ImageId(2)));
    t.l.warte("Proxy des neuen Bildes im Editor", |l| {
        l.a().session().is_some_and(|s| s.proxy_installed)
    });
    assert_eq!(
        editor_jobs(&t.l),
        vorher,
        "kein Neuaufbau der alten Sitzung"
    );
    assert_eq!(t.l.a().loupe_counters().session_full_restored, 0);
}

/// Finding 5: Fenstergroesse aendert sich bei offener Lupe (Neuaufbau wartet
/// auf `Full`); beim Zurueckwechseln stellt der zurueckgegebene `Full` den
/// Neuaufbau genau einmal.
#[test]
fn neuaufbau_nach_fenstergroesse_nur_einmal() {
    let mut t = aufbau("r1-neuaufbau-einmal", 3, true);
    sitzung_mit_full(&mut t, 1);
    let (g, kante_vorher) = {
        let s = t.l.a().session().unwrap();
        (s.generation, s.proxy_edge)
    };
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    assert_eq!(t.open.provided().len(), 1, "Full bei der Lupe");
    t.l.h.set_size(egui::vec2(700.0, 500.0));
    t.l.step();
    t.l.spaeter(400);
    t.l.warte("neue Proxy-Kante", |l| {
        l.a().session().unwrap().proxy_edge != kante_vorher
    });
    let editor_jobs = |l: &L| {
        l.render
            .proxy_outputs()
            .iter()
            .filter(|(x, o)| *x == g && *o == lumen::render::ProxyOutputs::Editor)
            .count()
    };
    let vorher = editor_jobs(&t.l);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(1);
    assert!(!t.lupe_offen());
    t.l.warte("Editor neu aufgebaut", |l| {
        l.a().session().is_some_and(|s| s.proxy_installed)
    });
    for _ in 0..20 {
        t.l.laufen(0);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(t.l.a().loupe_counters().session_full_restored, 1);
    assert_eq!(editor_jobs(&t.l), vorher + 1, "genau ein Neuaufbau");
}

/// Review R2 app-loupe, Finding 2: ein aus dem Katalog entferntes
/// Editor-Bild hat keine Lupe 1:1 mehr (die Zeile kommt nie wieder).
#[test]
fn entferntes_bild_aus() {
    let mut t = aufbau("r2-entfernt-aus", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    assert!(t.eintrag().enabled);
    t.l.fake.push(CatalogEvent::ImagesRemoved(vec![ImageId(1)]));
    t.l.laufen(3);
    assert_eq!(t.l.a().view(), MainView::Editor, "Editor bleibt offen");
    t.zoom_auf(1.0);
    let e = t.eintrag();
    assert!(!e.enabled, "entfernt: aus");
    assert_eq!(e.hover.as_deref(), Some(strings::LOUPE_1TO1_CATALOG_ONLY));
    assert!(t.l.aus(ids::EDITOR_LOUPE_1TO1));
    assert_eq!(t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1), None);
    t.l.laufen(2);
    assert!(!t.lupe_offen());
}

/// Review R2 app-loupe, Finding 2: wird das Bild einer eigenen Liste bei
/// offener Lupe entfernt, schliesst sie (zurueck in den Editor) statt leer
/// stehen zu bleiben.
#[test]
fn entferntes_bild_schliesst_eigene_liste() {
    let mut t = aufbau("r2-entfernt-liste", 3, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.antworte_query(vec![ImageId(2), ImageId(3)]);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    assert_eq!(t.l.text(ids::LOUPE_POSITION), "1 / 1");
    t.l.fake.push(CatalogEvent::ImagesRemoved(vec![ImageId(1)]));
    t.l.laufen(3);
    assert!(!t.lupe_offen(), "eigene Liste ohne Bild schliesst");
    assert_eq!(t.l.a().view(), MainView::Editor);
    fokus_auf_viewport(&mut t.l, "entfernt");
}

fn read_edit_von(l: &L, ab: usize, bild: i64) -> Option<u64> {
    l.fake.calls()[ab..].iter().find_map(|c| match c {
        Call::ReadEdit(ImageId(i), r) if *i == bild => Some(*r),
        _ => None,
    })
}

fn lupen_belichtung(l: &L) -> f64 {
    l.a()
        .loupe()
        .unwrap()
        .img
        .edit_state()
        .unwrap()
        .adjustments
        .exposure
}

/// Review R2 app-loupe, Finding 4: die Lupe aus der Bibliothek zeigt den
/// eigenen, vom Katalog noch nicht bestaetigten Stand (Upsert unterwegs);
/// nach `EditStored` liest sie den Katalog neu.
#[test]
fn lupe_aus_bibliothek_zeigt_unbestaetigten_stand() {
    let mut t = aufbau("r2-unbestaetigt", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.fake.set_auto_edit_answer(false);
    t.l.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    t.l.laufen(1);
    let vorher = t.l.fake.calls().len();
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(2);
    assert_eq!(t.l.a().view(), MainView::Library);
    let upsert = t.l.fake.calls()[vorher..]
        .iter()
        .find_map(|c| match c {
            Call::UpsertEdit(ImageId(1), _, r) => Some(*r),
            _ => None,
        })
        .expect("beim Verlassen geflusht");
    let ab = t.l.fake.calls().len();
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(2);
    assert!(t.lupe_offen());
    assert_eq!(t.l.a().loupe().unwrap().opened_from, OpenedFrom::Button);
    let req = read_edit_von(&t.l, ab, 1).expect("Lupe liest den Stand");
    // Katalog antwortet mit dem alten Stand (Upsert noch in der Schlange).
    t.l.fake.push(CatalogEvent::EditRead {
        req,
        id: ImageId(1),
        row: None,
    });
    t.l.laufen(2);
    assert_eq!(lupen_belichtung(&t.l), 0.4, "eigener Stand vor dem Katalog");
    // Bestaetigt: kein eigener Stand mehr, der Katalog wird neu gelesen.
    let ab = t.l.fake.calls().len();
    t.l.fake.push(CatalogEvent::EditStored {
        req: upsert,
        id: ImageId(1),
        revision: 1,
        edit_hash: [9; 32],
    });
    t.l.laufen(2);
    assert!(t.l.a().loupe().unwrap().img.own.is_none());
    let req = read_edit_von(&t.l, ab, 1).expect("nach EditStored neu gelesen");
    t.l.fake.push(CatalogEvent::EditRead {
        req,
        id: ImageId(1),
        row: Some(Box::new(EditRow {
            state: katalog_stand(0.4),
            revision: 1,
            edit_hash: [9; 32],
            provisional: false,
        })),
    });
    t.l.laufen(2);
    assert_eq!(lupen_belichtung(&t.l), 0.4, "Katalog-Stand");
}

/// Review R2 app-loupe, Finding 4: ein liegengebliebener Stand (Writer-
/// Fehler, `upsert_retry`) gilt in der Lupe vor dem alten Katalog-Stand.
#[test]
fn lupe_zeigt_liegengebliebenen_stand() {
    let mut t = aufbau("r2-liegengeblieben", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.fake.set_fail_edits(true);
    t.l.app().set_adjustment(AdjustmentKey::Exposure, -0.6);
    t.l.laufen(1);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(3);
    assert_eq!(t.l.a().view(), MainView::Library);
    let ab = t.l.fake.calls().len();
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(2);
    assert!(t.lupe_offen());
    let req = read_edit_von(&t.l, ab, 1).expect("Lupe liest den Stand");
    t.l.fake.push(CatalogEvent::EditRead {
        req,
        id: ImageId(1),
        row: None,
    });
    t.l.laufen(2);
    assert_eq!(lupen_belichtung(&t.l), -0.6, "liegengebliebener Stand");
}

/// Review R2 app-loupe, Finding 6: eine aufgeschobene Fokusanfrage auf den
/// Viewport (Lupe aus dem Editor geschlossen) verfaellt beim Verlassen des
/// Editors; beim naechsten Betreten springt der Fokus nicht auf den Viewport.
#[test]
fn aufgeschobener_viewport_fokus_verfaellt_beim_verlassen() {
    let mut t = aufbau("r2-fokus-verfaellt", 2, true);
    t.l.oeffne_editor(1);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::VIEW_LOUPE_1TO1);
    t.l.laufen(2);
    assert!(t.lupe_offen());
    // Schliessen und ohne Frame dazwischen in die Bibliothek.
    t.l.app().close_loupe(true);
    assert!(!t.lupe_offen());
    t.l.app().set_view(MainView::Library);
    t.l.laufen(3);
    assert_eq!(t.l.a().view(), MainView::Library);
    t.l.app().set_view(MainView::Editor);
    t.l.laufen(4);
    assert_eq!(t.l.a().view(), MainView::Editor);
    assert_ne!(
        t.l.fokus_id().as_deref(),
        Some(ids::EDITOR_CANVAS),
        "kein Sprung auf den Viewport"
    );
}

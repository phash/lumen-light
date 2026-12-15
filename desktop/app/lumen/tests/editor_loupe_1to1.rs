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
use lumen_catalog::schema::ImageRow;
use lumen_catalog::{CatalogEvent, ImageId};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::editor::keys::cmd;
use lumen_core::editor::view::{self, visible_center_out_uv};
use lumen_core::library::zoom::ZoomAnchor;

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
    }
    assert_eq!(t.l.render.editor_releases(), 2);
    assert_eq!(proxy_installs(&t), installs_vorher + 2);
    // Strg+Z wirkt wie vorher.
    t.l.taste(Key::Z, Modifiers::CTRL);
    t.l.laufen(1);
    assert_eq!(t.l.a().state().adjustments.exposure, 0.0);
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
fn anker_und_lupe_folgen_dem_zoom() {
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
    let _: ZoomAnchor = z;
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

//! Lupe: nativer 1:1-Zoom (Plan N7 Task 6, Spec „1:1-Zoom“, Manuel O2 = a,
//! Ruling 5/15). `FakeCatalog`, `FakeRenderer`, `FakeLoupeOpen`; die
//! Kachel-Auftraege und Kachel-Renders beobachtet `FakeHandle`.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::TempDir;
use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek_mit, thumb_cache, zeile};
use egui::{Event, Modifiers, Pos2, Rect, pos2, vec2};
use egui_kittest::kittest::NodeT;
use lumen::loupe::open::FakeOpenCall;
use lumen::loupe::zoom::{DRAG_THRESHOLD_PX, ZoomDrawn};
use lumen::loupe::{FakeLoupeOpen, LoupeOpenEvent, OpenedFrom};
use lumen::render::{ProxyOutputs, RenderSlot};
use lumen::ui::ids;
use lumen_catalog::{CatalogEvent, EditRow, ImageId, ThumbKind};
use lumen_core::editor::EditorState;
use lumen_core::editor::keys::cmd;
use lumen_core::editor::view_window::zoom_tile_plan;
use lumen_core::library::zoom::{CENTER_ANCHOR, ScrollBox, ZoomAnchor, scroll_for_anchor};
use lumen_gpu::{NoiseModel, RenderRef};
use lumen_raw::{RawMeta, Rgb16Image};

// ----- Helfer -----

struct T {
    l: L,
    open: FakeLoupeOpen,
}

fn lupe(n: i64) -> T {
    lupe_mit(n, Aufbau::default())
}

fn lupe_mit(n: i64, mut a: Aufbau) -> T {
    let open = FakeLoupeOpen::default();
    let o2 = open.clone();
    let alt = a.deps;
    a.deps = Box::new(move |d| {
        alt(d);
        d.loupe_open = Some(Box::new(o2));
    });
    T {
        l: bibliothek_mit(n, a),
        open,
    }
}

fn mit_zeilen(z: HashMap<i64, lumen_catalog::schema::ImageRow>) -> Aufbau {
    Aufbau {
        zeilen: z,
        ..Aufbau::default()
    }
}

/// Bild ohne Pixel: die Attrappe liest nie `data`, nur die Groesse.
fn leer(w: u32, h: u32) -> Arc<Rgb16Image> {
    Arc::new(Rgb16Image {
        width: w,
        height: h,
        data: Vec::new(),
    })
}

/// Letzte Generation eines Decode-Auftrags mit `id` (an beliebiger
/// Fensterstelle, auch als Nachbar).
fn generation(open: &FakeLoupeOpen, id: i64) -> u64 {
    open.requests()
        .into_iter()
        .rev()
        .find(|(w, _)| w.iter().flatten().any(|e| e.0 == id))
        .map(|(_, g)| g)
        .expect("Decode beauftragt")
}

fn modell() -> NoiseModel {
    NoiseModel {
        sigma: [[0.01; 8]; 3],
        ref_long_edge: 6000,
    }
}

fn bearbeitet(entrauschen: f64) -> EditRow {
    let mut state = EditorState::new().to_edit_state();
    state.adjustments.exposure = 0.5;
    state.adjustments.noise_reduction = entrauschen;
    EditRow {
        state,
        revision: 1,
        edit_hash: [7; 32],
        provisional: false,
    }
}

impl T {
    fn oeffne(&mut self, id: i64) {
        self.l.app().open_loupe(ImageId(id), OpenedFrom::Button);
        self.l.laufen(1);
    }

    fn aktuell(&self) -> Option<i64> {
        self.l.a().loupe().map(|v| v.state.current)
    }

    fn anker(&self) -> Option<ZoomAnchor> {
        self.l.a().loupe().and_then(|v| v.state.zoom)
    }

    fn edit(&mut self, id: i64, row: Option<EditRow>) {
        let req = self
            .l
            .fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::ReadEdit(i, r) if i.0 == id => Some(*r),
                _ => None,
            })
            .expect("read_edit gestellt");
        self.l.fake.push(CatalogEvent::EditRead {
            req,
            id: ImageId(id),
            row: row.map(Box::new),
        });
        self.l.laufen(1);
    }

    /// Proxy des Bildes; beim aktuellen Bild bis zum Live-Bild.
    fn proxy(&mut self, id: i64) {
        let generation = generation(&self.open, id);
        self.open.push(LoupeOpenEvent::Editable {
            id,
            generation,
            proxy: leer(300, 200),
            meta: RawMeta::default(),
        });
        self.l.warte("Proxy angekommen", |l| {
            l.a().loupe().is_some_and(|v| {
                v.image(id)
                    .is_some_and(|i| i.proxy.is_some() && (v.img.id != id || i.live))
            })
        });
    }

    fn full(&mut self, id: i64, w: u32, h: u32) {
        let generation = generation(&self.open, id);
        self.open.push(LoupeOpenEvent::Full {
            id,
            generation,
            full: leer(w, h),
        });
        self.l.warte("Full und sigma", |l| {
            l.a()
                .loupe()
                .and_then(|v| v.image(id))
                .is_some_and(|i| i.full.is_some() && i.noise_full)
        });
    }

    /// Lupe auf `id` mit Edit, Live-Bild und `Full` (`w` x `h`).
    fn bereit(&mut self, id: i64, w: u32, h: u32, edit: Option<EditRow>) {
        self.oeffne(id);
        self.edit(id, edit);
        self.proxy(id);
        self.full(id, w, h);
    }

    fn zoom_knopf(&mut self) {
        self.l.klick_id(ids::LOUPE_ZOOM_TOGGLE);
    }

    fn kachel_renders(&self) -> u64 {
        self.l.render.develop_calls(RenderSlot::Tile)
    }

    fn jobs(&self) -> Vec<RenderRef> {
        self.l.render.tile_jobs()
    }

    fn warte_kachel(&mut self, n: u64) {
        self.l.warte("Kachel gerendert", |l| {
            l.render.develop_calls(RenderSlot::Tile) >= n
        });
        self.l.laufen(1);
    }

    fn gezeichnet(&self) -> ZoomDrawn {
        self.l.a().__loupe_zoom_drawn().expect("Zoom gezeichnet")
    }

    fn viewport(&self) -> Rect {
        common::by_test_id(&self.l.h, ids::LOUPE_ZOOM_VIEWPORT).rect()
    }

    /// Ziehen mit der linken Taste von `a` um `d` in `n` Schritten.
    fn ziehe(&mut self, a: Pos2, d: egui::Vec2, n: usize) {
        self.l.schritt(|i| i.events.push(Event::PointerMoved(a)));
        self.l.schritt(|i| {
            i.events.push(Event::PointerButton {
                pos: a,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            })
        });
        for k in 1..=n {
            let p = a + d * (k as f32 / n as f32);
            self.l.schritt(|i| i.events.push(Event::PointerMoved(p)));
        }
        let b = a + d;
        self.l.schritt(|i| {
            i.events.push(Event::PointerButton {
                pos: b,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            })
        });
        self.l.laufen(1);
    }

    /// Bildpunkt (physische Pixel des Ausgabebildes) unter der Mitte der
    /// Flaeche.
    fn punkt_unter_mitte(&self) -> [f32; 2] {
        let d = self.gezeichnet();
        let m = d.viewport.center();
        [(m.x - d.image.min.x) * d.ppp, (m.y - d.image.min.y) * d.ppp]
    }

    /// Sichtbarer Bereich V wie die App ihn plant (Anker, Flaeche, Ausgabe).
    fn sichtbar(&self, out: [u32; 2], denoise: bool) -> lumen_core::editor::view_window::PxRect {
        let v = self.l.a().loupe().expect("Lupe offen");
        let a = v.state.zoom.expect("Zoom an");
        let view = v.zoom.view_px;
        let s = scroll_for_anchor(
            a,
            ScrollBox {
                scroll_width: f64::from(out[0]),
                scroll_height: f64::from(out[1]),
                client_width: f64::from(view[0]),
                client_height: f64::from(view[1]),
            },
        );
        zoom_tile_plan([s.0, s.1], view, out, denoise).visible
    }
}

fn enthaelt(r: [u32; 4], v: lumen_core::editor::view_window::PxRect) -> bool {
    v.x >= r[0] && v.y >= r[1] && v.x + v.w <= r[0] + r[2] && v.y + v.h <= r[1] + r[3]
}

fn ganzzahlig(x: f32) -> bool {
    (x - x.round()).abs() < 1e-3
}

// ----- Ein/aus, Anker, Ansage -----

#[test]
fn knopf_und_klick_anker() {
    let mut t = lupe(3);
    t.oeffne(2);
    t.edit(2, None);
    t.proxy(2);
    assert!(!t.l.gedrueckt(ids::LOUPE_ZOOM_TOGGLE));
    assert_eq!(t.l.text(ids::LOUPE_ZOOM_TOGGLE), "1:1");
    t.zoom_knopf();
    assert_eq!(t.anker(), Some(CENTER_ANCHOR));
    assert!(t.l.gedrueckt(ids::LOUPE_ZOOM_TOGGLE));
    t.zoom_knopf();
    assert_eq!(t.anker(), None);
    assert!(!t.l.gedrueckt(ids::LOUPE_ZOOM_TOGGLE));
    // Klick auf das eingepasste Bild: Anker am Klickpunkt.
    let r = common::by_test_id(&t.l.h, ids::LOUPE_IMAGE).rect();
    let p = pos2(r.min.x + r.width() * 0.25, r.min.y + r.height() * 0.75);
    t.l.klick_mit(p, Modifiers::NONE, false);
    let a = t.anker().expect("Zoom per Klick");
    assert!(
        (a.x - 0.25).abs() < 0.01 && (a.y - 0.75).abs() < 0.01,
        "{a:?}"
    );
    assert!(t.l.gedrueckt(ids::LOUPE_ZOOM_TOGGLE));
}

#[test]
fn zoom_ansage_nur_bei_wechsel() {
    let mut t = lupe(3);
    t.oeffne(2);
    t.edit(2, None);
    t.proxy(2);
    t.zoom_knopf();
    assert_eq!(t.l.ansage(), "Zoom 1:1");
    // Verschieben ist kein Wechsel: die Ansage bleibt wortgleich (ohne
    // angehaengtes geschuetztes Leerzeichen einer Wiederholung).
    let m = t.viewport().center();
    t.ziehe(m, vec2(-30.0, -20.0), 3);
    assert!(t.anker().is_some());
    assert_eq!(t.l.ansage(), "Zoom 1:1");
    t.zoom_knopf();
    assert_eq!(t.l.ansage(), "Eingepasst");
}

#[test]
fn klick_ohne_ziehen_zurueck() {
    let mut t = lupe(3);
    t.bereit(2, 6000, 4000, None);
    t.zoom_knopf();
    let m = t.viewport().center();
    // Unter der Schwelle (|dx| + |dy| < 4 px) ist es ein Klick.
    let klein = DRAG_THRESHOLD_PX - 1.5;
    t.ziehe(m, vec2(klein, 0.0), 1);
    assert_eq!(t.anker(), None, "Klick verlaesst den Zoom");
    assert!(!t.l.gedrueckt(ids::LOUPE_ZOOM_TOGGLE));
}

#[test]
fn zoom_testids_vollstaendig() {
    let mut t = lupe(3);
    t.oeffne(2);
    t.edit(2, None);
    t.proxy(2);
    t.zoom_knopf();
    for id in [
        ids::LOUPE_ZOOM_TOGGLE,
        ids::LOUPE_ZOOM_VIEWPORT,
        ids::LOUPE_ZOOM_IMAGE,
        ids::LOUPE_ZOOM_LOADING,
    ] {
        assert!(t.l.gibt(id), "{id}");
    }
    t.full(2, 6000, 4000);
    t.warte_kachel(1);
    assert!(t.l.gibt(ids::LOUPE_ZOOM_HINT));
}

// ----- Verschieben und Kachel -----

#[test]
fn ziehen_verschiebt_ohne_develop() {
    let mut t = lupe(3);
    t.bereit(2, 6000, 4000, None);
    t.zoom_knopf();
    t.warte_kachel(1);
    let jobs = t.jobs().len();
    let vorher = t.punkt_unter_mitte();
    let m = t.viewport().center();
    t.ziehe(m, vec2(40.0, 0.0), 4);
    t.l.laufen(2);
    let nachher = t.punkt_unter_mitte();
    assert!(
        (vorher[0] - nachher[0] - 40.0).abs() <= 1.0,
        "{vorher:?} -> {nachher:?}"
    );
    assert_eq!(t.kachel_renders(), 1, "innerhalb R kein Develop");
    assert_eq!(t.jobs().len(), jobs, "kein neuer Auftrag");
    assert!(t.anker() != Some(CENTER_ANCHOR));
}

#[test]
fn verlassen_von_r_neue_kachel_ohne_leerflaeche() {
    let mut t = lupe(3);
    t.bereit(2, 8000, 6000, None);
    t.zoom_knopf();
    t.warte_kachel(1);
    assert_eq!(t.l.text(ids::LOUPE_ZOOM_HINT), "1:1 – mit Bearbeitung");
    // Auftraege anhalten: der erste neue bleibt unterwegs.
    t.l.render.hold_tile(true);
    let m = t.viewport().center();
    t.ziehe(m, vec2(-700.0, 0.0), 6);
    t.l.laufen(2);
    assert_eq!(t.jobs().len(), 2, "V hat R verlassen");
    let d = t.gezeichnet();
    assert!(d.base, "unter der alten Kachel liegt das Proxy-Bild");
    assert!(d.image.contains_rect(d.viewport), "keine Leerflaeche");
    // Weiter ziehen, waehrend der Auftrag laeuft: kein zweiter Auftrag.
    t.ziehe(m, vec2(-700.0, 0.0), 6);
    t.l.laufen(2);
    assert_eq!(t.jobs().len(), 2, "hoechstens ein Auftrag unterwegs");
    t.l.render.hold_tile(false);
    t.l.warte("neuester Auftrag", |l| l.render.tile_jobs().len() >= 3);
    t.warte_kachel(2);
    t.l.laufen(2);
    // Der alte Auftrag deckt V nicht mehr: verworfen, nur der neueste zaehlt.
    assert_eq!(t.kachel_renders(), 2);
    let r = t.jobs().last().unwrap().out_tile;
    assert!(enthaelt(r, t.sichtbar([8000, 6000], false)));
    assert!(t.gezeichnet().tile.is_some());
}

/// Review Task 6, Minor 1: neuer `edit_hash` im Zoom blendet die alte Kachel
/// aus (Basisbild bleibt), bis die neue Kachel steht.
#[test]
fn edit_wechsel_verbirgt_alte_kachel() {
    let mut t = lupe(3);
    t.bereit(2, 6000, 4000, None);
    t.zoom_knopf();
    t.warte_kachel(1);
    assert!(t.gezeichnet().tile.is_some());
    t.l.zeilen.entry(2).or_insert_with(|| zeile(2)).edit_hash = Some([9; 32]);
    t.l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(2)]));
    t.l.laufen(3);
    let d = t.gezeichnet();
    assert!(d.base && d.tile.is_none(), "alte Kachel verborgen");
    assert_eq!(d.image.width() * d.ppp, 6000.0, "Groesse bleibt");
    assert!(!t.l.gibt(ids::LOUPE_ZOOM_HINT));
    // Neuer Stand da, neue Kachel noch unterwegs: alte bleibt verborgen.
    t.l.render.hold_tile(true);
    t.edit(2, Some(bearbeitet(0.0)));
    t.l.warte("neuer Auftrag", |l| l.render.tile_jobs().len() >= 2);
    t.l.laufen(2);
    assert!(
        t.gezeichnet().tile.is_none(),
        "alter Edit-Stand nicht sichtbar"
    );
    t.l.render.hold_tile(false);
    t.warte_kachel(2);
    assert!(t.gezeichnet().tile.is_some());
    assert_eq!(t.l.text(ids::LOUPE_ZOOM_HINT), "1:1 – mit Bearbeitung");
}

// ----- Original, Fehler, fehlende Datei -----

#[test]
fn original_wird_dekodiert_bis_full() {
    let mut t = lupe(3);
    t.oeffne(2);
    t.edit(2, None);
    t.proxy(2);
    t.zoom_knopf();
    assert_eq!(
        t.l.text(ids::LOUPE_ZOOM_LOADING),
        "Original wird dekodiert …"
    );
    assert!(t.jobs().is_empty());
    let d = t.gezeichnet();
    assert!(d.base && d.tile.is_none(), "hochskaliertes Proxy-Bild");
    t.full(2, 6000, 4000);
    t.warte_kachel(1);
    assert!(!t.l.gibt(ids::LOUPE_ZOOM_LOADING));
    assert_eq!(t.l.text(ids::LOUPE_ZOOM_HINT), "1:1 – mit Bearbeitung");
    let r = t.jobs()[0];
    assert_eq!(r.src_size, [6000, 4000]);
    assert_eq!(r.out_size, [6000, 4000]);
    assert!(enthaelt(r.out_tile, t.sichtbar([6000, 4000], false)));
}

/// Abschluss-Review R1 (app-loupe 8): mit `Full` und noch laufender Kachel
/// steht kein „Original wird dekodiert …“ (es liegt schon im Speicher).
#[test]
fn kein_dekodier_text_mit_full() {
    let mut t = lupe(3);
    t.bereit(2, 6000, 4000, None);
    t.l.render.hold_tile(true);
    t.zoom_knopf();
    t.l.warte("Kachel-Auftrag", |l| !l.render.tile_jobs().is_empty());
    t.l.laufen(2);
    assert!(t.gezeichnet().tile.is_none(), "Kachel noch unterwegs");
    assert!(!t.l.gibt(ids::LOUPE_ZOOM_LOADING));
    t.l.render.hold_tile(false);
    t.warte_kachel(1);
}

#[test]
fn decode_fehler_hinweis() {
    let dir = TempDir::new("zoom-fehler");
    let db = thumb_cache(&dir, &[(2, ThumbKind::Embedded, None)]);
    let mut t = lupe_mit(
        3,
        Aufbau {
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    t.oeffne(2);
    t.l.warte("Cache-Bild", |l| {
        l.a().loupe().is_some_and(|v| v.instant.is_some())
    });
    let generation = generation(&t.open, 2);
    t.open.push(LoupeOpenEvent::Failed {
        id: 2,
        generation,
        err: "kaputt".into(),
    });
    t.l.laufen(2);
    t.zoom_knopf();
    assert!(t.anker().is_some());
    assert_eq!(
        t.l.text(ids::LOUPE_ZOOM_HINT),
        "Original nicht verfügbar – 1:1 der Vorschau"
    );
    assert!(!t.l.gibt(ids::LOUPE_ZOOM_LOADING));
    assert!(t.jobs().is_empty());
    assert!(t.gezeichnet().base);
}

#[test]
fn fehlende_datei_hinweis() {
    let dir = TempDir::new("zoom-fehlt");
    let db = thumb_cache(
        &dir,
        &[
            (2, ThumbKind::Embedded, None),
            (3, ThumbKind::Embedded, None),
        ],
    );
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.missing = true;
    z.insert(2, r);
    let mut r = zeile(3);
    r.offline = true;
    r.volume_id = lumen_catalog::VolumeId(2);
    z.insert(3, r);
    let mut a = mit_zeilen(z);
    a.thumbs = Some(db);
    let mut t = lupe_mit(3, a);
    t.oeffne(2);
    t.l.warte("Cache-Bild", |l| {
        l.a().loupe().is_some_and(|v| v.instant.is_some())
    });
    t.zoom_knopf();
    assert!(t.anker().is_some());
    assert_eq!(
        t.l.text(ids::LOUPE_ZOOM_HINT),
        "Datei fehlt – 1:1 der Vorschau"
    );
    let ohne = |t: &T, id: i64| {
        t.open
            .requests()
            .iter()
            .all(|(w, _)| w.iter().flatten().all(|e| e.0 != id))
    };
    assert!(ohne(&t, 2), "kein Decode fuer die fehlende Datei");
    // Offline: Original nicht verfuegbar.
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(1);
    t.l.warte("Cache-Bild 3", |l| {
        l.a().loupe().is_some_and(|v| v.instant.is_some())
    });
    t.zoom_knopf();
    assert_eq!(
        t.l.text(ids::LOUPE_ZOOM_HINT),
        "Original nicht verfügbar – 1:1 der Vorschau"
    );
    assert!(ohne(&t, 3), "kein Decode fuer das Offline-Bild");
    assert!(t.jobs().is_empty());
}

#[test]
fn fehlendes_bild_zoom_vorschau() {
    let dir = TempDir::new("zoom-1600");
    let db = thumb_cache(&dir, &[(2, ThumbKind::Embedded, None)]);
    {
        let c = lumen_catalog::ThumbCache::open(&db, "u");
        let px = lumen_raw::ThumbPixels {
            w: 2000,
            h: 1500,
            rgba: vec![90; 2000 * 1500 * 4],
            from_embedded: true,
        };
        let (w, h, jpeg) = lumen_catalog::thumbs::encode_thumb(&px, 1600);
        let files = c.files_dir().to_owned();
        c.put_1600(
            ImageId(2),
            ThumbKind::Embedded,
            [1; 32],
            None,
            w,
            h,
            &jpeg,
            &files,
        )
        .unwrap();
    }
    let mut z = HashMap::new();
    for id in [2, 3] {
        let mut r = zeile(id);
        r.missing = true;
        r.width = Some(6000);
        r.height = Some(4500);
        z.insert(id, r);
    }
    let mut a = mit_zeilen(z);
    a.thumbs = Some(db);
    let mut t = lupe_mit(3, a);
    t.oeffne(2);
    t.l.warte("1600er", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.instant.as_ref())
            .is_some_and(|i| i.is_1600)
    });
    assert!(!t.l.aus(ids::LOUPE_ZOOM_TOGGLE));
    let eingepasst = common::by_test_id(&t.l.h, ids::LOUPE_IMAGE).rect();
    t.zoom_knopf();
    assert_eq!(
        t.l.text(ids::LOUPE_ZOOM_HINT),
        "Datei fehlt – 1:1 der Vorschau"
    );
    let d = t.gezeichnet();
    assert!(d.base && d.tile.is_none());
    assert!(
        d.image.width() > eingepasst.width() * 1.5,
        "hochskaliert: {:?} gegen {eingepasst:?}",
        d.image
    );
    assert!(
        t.open
            .requests()
            .iter()
            .all(|(w, _)| w[0].is_none() || w[0].as_ref().is_some_and(|e| e.0 != 2))
    );
    assert!(t.jobs().is_empty());
    // Bild 3: fehlt und hat kein Cache-Bild -> kein Zoom.
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(3);
    assert_eq!(t.aktuell(), Some(3));
    assert!(t.l.aus(ids::LOUPE_ZOOM_TOGGLE));
    let n = common::by_test_id(&t.l.h, ids::LOUPE_ZOOM_TOGGLE);
    assert_eq!(
        n.accesskit_node().description().as_deref(),
        Some("Keine Vorschau zum Zoomen")
    );
    t.l.app().dispatch(cmd::LOUPE_ZOOM_TOGGLE);
    t.l.laufen(1);
    assert_eq!(t.anker(), None);
}

/// Uebernommen aus Task 5: das Bild gab `Full` als „anderer“ Nachbar ab;
/// der Zoom dekodiert es neu und zeigt bis dahin das Proxy-Bild mit Hinweis.
#[test]
fn zoom_dekodiert_neu_ohne_full() {
    let mut t = lupe(5);
    t.oeffne(3);
    t.edit(3, None);
    t.proxy(3);
    // Bild 2 ist der andere Nachbar (Richtung vorwaerts): `Full` geht weg.
    t.edit(2, None);
    t.proxy(2);
    let g = generation(&t.open, 2);
    t.open.push(LoupeOpenEvent::Full {
        id: 2,
        generation: g,
        full: leer(6000, 4000),
    });
    t.l.warte("Full von 2 gesehen", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.image(2))
            .is_some_and(|i| i.full_seen && i.noise_full)
    });
    assert!(t.l.a().loupe().unwrap().image(2).unwrap().full.is_none());
    t.l.app().dispatch(cmd::LOUPE_PREV);
    t.l.warte("Bild 2 aktuell und live", |l| {
        l.a().loupe().is_some_and(|v| v.img.id == 2 && v.live)
    });
    let vorher = t.open.calls().len();
    t.zoom_knopf();
    t.l.laufen(1);
    let neu = &t.open.calls()[vorher..];
    assert!(
        neu.iter().any(|c| matches!(c, FakeOpenCall::Cancel(2))),
        "vergessen"
    );
    assert!(
        neu.iter()
            .any(|c| matches!(c, FakeOpenCall::Request { window, .. }
            if window[0].as_ref().is_some_and(|e| e.0 == 2))),
        "neu dekodiert, aktuelles Bild zuerst"
    );
    assert_eq!(
        t.l.text(ids::LOUPE_ZOOM_LOADING),
        "Original wird dekodiert …"
    );
    assert!(t.gezeichnet().base);
    assert!(t.jobs().is_empty());
    t.full(2, 6000, 4000);
    t.warte_kachel(1);
    assert_eq!(t.l.text(ids::LOUPE_ZOOM_HINT), "1:1 – mit Bearbeitung");
}

// ----- Groesse, Wischen, Pixelraster -----

#[test]
fn anker_bleibt_bei_groessenaenderung() {
    let mut t = lupe_mit(
        3,
        Aufbau {
            groesse: vec2(1600.0, 900.0),
            ..Aufbau::default()
        },
    );
    t.bereit(2, 6000, 4000, None);
    t.zoom_knopf();
    t.warte_kachel(1);
    let m = t.viewport().center();
    t.ziehe(m, vec2(-150.0, 60.0), 4);
    let a = t.anker().unwrap();
    let vorher = t.punkt_unter_mitte();
    t.l.h.set_size(vec2(1200.0, 900.0));
    t.l.laufen(3);
    assert_eq!(t.anker(), Some(a), "Anker bleibt");
    let nachher = t.punkt_unter_mitte();
    assert!(
        (vorher[0] - nachher[0]).abs() <= 1.0 && (vorher[1] - nachher[1]).abs() <= 1.0,
        "{vorher:?} -> {nachher:?}"
    );
}

#[test]
fn kein_wischen_im_zoom() {
    let mut t = lupe(3);
    t.bereit(2, 6000, 4000, None);
    t.zoom_knopf();
    let m = t.viewport().center();
    t.ziehe(m, vec2(-80.0, 0.0), 4);
    assert_eq!(t.aktuell(), Some(2), "kein Blaettern");
    assert!(t.anker().is_some_and(|a| a != CENTER_ANCHOR), "verschoben");
}

#[test]
fn pixelraster_bei_ppp() {
    for ppp in [1.0f32, 1.25, 1.5, 2.0] {
        let mut t = lupe_mit(
            3,
            Aufbau {
                ppp,
                ..Aufbau::default()
            },
        );
        t.bereit(2, 6000, 4000, None);
        t.zoom_knopf();
        t.warte_kachel(1);
        for runde in 0..2 {
            let d = t.gezeichnet();
            assert_eq!(d.ppp, ppp);
            let r = t.jobs().last().unwrap().out_tile;
            let k = d.tile.expect("Kachel gezeichnet");
            assert!(
                (k.width() - r[2] as f32 / ppp).abs() < 1e-3
                    && (k.height() - r[3] as f32 / ppp).abs() < 1e-3,
                "ppp {ppp}: {k:?} gegen {r:?}"
            );
            assert!(
                ganzzahlig(k.min.x * ppp) && ganzzahlig(k.min.y * ppp),
                "ppp {ppp} Runde {runde}: Ecke {:?}",
                k.min
            );
            assert!(ganzzahlig(d.image.min.x * ppp) && ganzzahlig(d.image.min.y * ppp));
            // Verschieben um krumme Punkte: Ecke bleibt auf dem Raster.
            let m = t.viewport().center();
            t.ziehe(m, vec2(-13.3, 7.7), 3);
        }
        assert_eq!(
            t.l.render.slot_filter(RenderSlot::Tile),
            wgpu::FilterMode::Nearest
        );
    }
}

#[test]
fn kleines_bild_zentriert_1zu1() {
    let mut t = lupe(3);
    t.bereit(2, 300, 200, None);
    t.zoom_knopf();
    t.warte_kachel(1);
    let d = t.gezeichnet();
    let k = d.tile.expect("Kachel");
    assert_eq!(t.jobs()[0].out_tile, [0, 0, 300, 200]);
    assert!((k.width() - 300.0).abs() < 1e-3 && (k.height() - 200.0).abs() < 1e-3);
    let c = d.viewport.center();
    assert!((k.center().x - c.x).abs() <= 1.0 && (k.center().y - c.y).abs() <= 1.0);
}

#[test]
fn blaettern_setzt_zoom_zurueck() {
    let mut t = lupe(3);
    t.bereit(2, 6000, 4000, None);
    t.zoom_knopf();
    t.warte_kachel(1);
    let drops = t.l.render.slot_drops().len();
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(3));
    assert_eq!(t.anker(), None);
    assert!(!t.l.gedrueckt(ids::LOUPE_ZOOM_TOGGLE));
    assert!(t.l.render.slot_drops()[drops..].contains(&RenderSlot::Tile));
    assert!(t.l.a().__loupe_zoom_drawn().is_none());
}

// ----- Grafikspeicher -----

#[test]
fn proxy_gpu_frei_im_zoom_und_neuaufbau() {
    let mut t = lupe(1);
    t.bereit(1, 6000, 4000, None);
    let n = t.l.render.develop_calls(RenderSlot::Loupe(0));
    let frei = t.l.render.slot_releases().len();
    t.zoom_knopf();
    assert!(t.l.render.slot_releases()[frei..].contains(&RenderSlot::Loupe(0)));
    t.warte_kachel(1);
    assert_eq!(
        t.l.render.develop_calls(RenderSlot::Loupe(0)),
        n,
        "kein Proxy-Develop im Zoom"
    );
    t.zoom_knopf();
    t.l.warte("Neuaufbau", |l| {
        l.render.develop_calls(RenderSlot::Loupe(0)) > n
    });
    t.l.laufen(2);
    assert_eq!(
        t.l.render.develop_calls(RenderSlot::Loupe(0)),
        n + 1,
        "genau ein Develop"
    );
    assert_eq!(t.l.render.slot_drops().last(), Some(&RenderSlot::Tile));
}

/// N7 Task 16 (Uebertrag Task 5 Minor 3): der erste Upload eines Platzes
/// bestellt dessen Ausgabe, der Neuaufbau nach dem Zoom nur die Quelle (die
/// Ausgabe des Platzes bleibt); vorher entstand dabei eine Ausgabe, die
/// beim Einsetzen sofort wegfiel.
#[test]
fn neuaufbau_nach_zoom_nur_quelle() {
    let mut t = lupe(1);
    t.bereit(1, 6000, 4000, None);
    // Upload-Generation des Fensterbildes (nicht die des Decode-Auftrags).
    let g =
        t.l.a()
            .loupe()
            .and_then(|v| v.image(1))
            .map(|i| i.generation)
            .expect("Bild im Fenster");
    let erst: Vec<ProxyOutputs> =
        t.l.render
            .proxy_outputs()
            .into_iter()
            .filter(|(n, _)| *n == g)
            .map(|(_, o)| o)
            .collect();
    assert!(
        matches!(erst.as_slice(), [ProxyOutputs::Slot(_)]),
        "erster Upload mit Ausgabe: {erst:?}"
    );
    t.zoom_knopf();
    t.warte_kachel(1);
    t.zoom_knopf();
    t.l.warte("Neuaufbau", |l| {
        l.render
            .proxy_outputs()
            .iter()
            .filter(|(n, _)| *n == g)
            .count()
            >= 2
    });
    let alle: Vec<ProxyOutputs> =
        t.l.render
            .proxy_outputs()
            .into_iter()
            .filter(|(n, _)| *n == g)
            .map(|(_, o)| o)
            .collect();
    assert!(
        matches!(
            alle.as_slice(),
            [ProxyOutputs::Slot(_), ProxyOutputs::SourceOnly]
        ),
        "Neuaufbau ohne neue Ausgabe: {alle:?}"
    );
}

/// Abschluss-Review R1 (app-loupe 16): der erste Upload eines Platzes
/// bestellt die Ausgabe gleich in der Groesse des Edit-Stands (Zuschnitt),
/// nicht in Quellgroesse.
#[test]
fn erster_upload_mit_zuschnitt_groesse() {
    let mut t = lupe(1);
    let mut row = bearbeitet(0.0);
    row.state.crop = Some(lumen_core::transform::CropRect {
        x0: 0.0,
        y0: 0.0,
        x1: 0.5,
        y1: 0.5,
    });
    t.bereit(1, 6000, 4000, Some(row));
    let g =
        t.l.a()
            .loupe()
            .and_then(|v| v.image(1))
            .map(|i| i.generation)
            .expect("Bild im Fenster");
    let erst: Vec<ProxyOutputs> =
        t.l.render
            .proxy_outputs()
            .into_iter()
            .filter(|(n, _)| *n == g)
            .map(|(_, o)| o)
            .collect();
    assert_eq!(erst, vec![ProxyOutputs::Slot(Some([150, 100]))]);
}

#[test]
fn oom_kachel_halb_dann_vorschau() {
    let mut t = lupe(1);
    t.bereit(1, 8000, 6000, None);
    t.l.render.script_target_oom();
    t.l.render.script_target_oom();
    t.zoom_knopf();
    t.l.warte("zweiter Auftrag", |l| l.render.tile_jobs().len() >= 2);
    t.l.warte("Rueckfall", |l| {
        common::query_by_test_id(&l.h, ids::LOUPE_ZOOM_HINT).is_some_and(|n| {
            n.accesskit_node()
                .label()
                .or_else(|| n.accesskit_node().value())
                .as_deref()
                == Some("Zu wenig Grafikspeicher für 1:1 – Vorschau vergrößert")
        })
    });
    t.l.laufen(2);
    let jobs = t.jobs();
    assert_eq!(jobs.len(), 2, "kein dritter Versuch");
    let v = t.sichtbar([8000, 6000], false);
    assert_ne!(jobs[0].out_tile, v.to_array(), "erster mit Erweiterung");
    assert_eq!(jobs[1].out_tile, v.to_array(), "zweiter ohne Erweiterung");
    assert_eq!(t.kachel_renders(), 0);
    // Die gescheiterte Quelle ist vor dem Rueckfall frei (nie zwei
    // Kachel-Quellen zugleich auf der GPU).
    assert!(
        t.l.render.slot_releases().contains(&RenderSlot::Tile),
        "Quelle nach OOM frei"
    );
    let d = t.gezeichnet();
    assert!(d.base && d.tile.is_none(), "hochskaliert");
}

#[test]
fn deckel_mit_entrauschen() {
    let mut t = lupe_mit(
        1,
        Aufbau {
            groesse: vec2(2600.0, 1900.0),
            ..Aufbau::default()
        },
    );
    t.l.render.set_noise(|_, _| modell());
    t.bereit(1, 8000, 6000, Some(bearbeitet(0.5)));
    t.zoom_knopf();
    t.warte_kachel(1);
    let r = t.jobs()[0];
    let flaeche = u64::from(r.out_tile[2]) * u64::from(r.out_tile[3]);
    assert!(flaeche <= 6_000_000, "{:?}", r.out_tile);
    let v = t.sichtbar([8000, 6000], true);
    assert!(enthaelt(r.out_tile, v));
    assert!(
        u64::from(v.w) * u64::from(v.h) < flaeche,
        "Erweiterung bleibt"
    );
    // Kachel-Render mit dem vollen Rauschmodell.
    let p =
        t.l.render
            .slot_calls()
            .into_iter()
            .rfind(|(s, _)| *s == RenderSlot::Tile)
            .unwrap()
            .1;
    assert_eq!(p.noise, Some(modell()));
}

#[test]
fn nachbarn_weiter_vorbereitet_im_zoom() {
    let mut t = lupe(5);
    t.oeffne(2);
    t.edit(2, None);
    t.proxy(2);
    t.zoom_knopf();
    assert!(t.anker().is_some());
    for id in [3, 1] {
        t.edit(id, None);
        t.proxy(id);
    }
    t.l.warte("Nachbarn entwickelt", |l| {
        l.a()
            .loupe()
            .is_some_and(|v| v.neighbors.iter().flatten().all(|n| n.live))
    });
    assert!(t.anker().is_some(), "Zoom bleibt");
}

#[test]
fn sigma_wartet_vor_kachel() {
    let mut t = lupe(1);
    t.l.render.set_noise(|_, _| modell());
    t.oeffne(1);
    t.edit(1, Some(bearbeitet(0.5)));
    t.proxy(1);
    t.l.render.hold_noise(true);
    let g = generation(&t.open, 1);
    t.open.push(LoupeOpenEvent::Full {
        id: 1,
        generation: g,
        full: leer(6000, 4000),
    });
    t.l.warte("Full da", |l| {
        l.a().loupe().is_some_and(|v| v.full.is_some())
    });
    t.zoom_knopf();
    t.l.laufen(3);
    assert!(t.jobs().is_empty(), "Kachel wartet auf sigma");
    assert_eq!(t.l.render.noise_jobs().len(), 1);
    t.l.render.hold_noise(false);
    t.warte_kachel(1);
    assert_eq!(t.jobs().len(), 1);
    assert!(t.l.render.slot_installs().contains(&RenderSlot::Tile));
}

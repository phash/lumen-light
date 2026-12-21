//! Lupe der Bibliothek (Plan N7 Task 4, Spec „Lupe“): Oeffnen, Sofortbild,
//! Live-Bild, Leiste, Ansagen, Fokus. `FakeCatalog`, `FakeRenderer` und
//! `FakeLoupeOpen`; Vorschaubilder aus einem echten `thumbs.sqlite`.

mod common;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use common::TempDir;
use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek_mit, thumb_cache, zeile};
use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::loupe::open::FakeOpenCall;
use lumen::loupe::{FakeLoupeOpen, InstantSource, LoupeOpenEvent, LoupeOpenPort, LoupeOpener};
use lumen::render::RenderSlot;
use lumen::session::Stage;
use lumen::ui::ids;
use lumen::view::View as MainView;
use lumen_catalog::schema::{ImageRow, SidecarState};
use lumen_catalog::{
    CatalogEvent, EditRow, ImageId, ThumbKind, VolumeId, VolumeKind, VolumeStatus,
};
use lumen_core::editor::EditorState;
use lumen_core::editor::keys::cmd;
use lumen_core::library::loupe::NavDir;
use lumen_raw::{DecoderRegistry, RawMeta, Rgb16Image};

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

impl T {
    fn offen(&self) -> bool {
        self.l.a().loupe_is_open()
    }

    fn aktuell(&self) -> Option<i64> {
        self.l.a().loupe().map(|v| v.state.current)
    }

    /// Antwort des Lesethreads auf das letzte `read_edit` des aktuellen
    /// Bildes (seit Task 5 fragen auch die Nachbarn).
    fn antworte_edit(&mut self, row: Option<EditRow>) {
        let aktuell = self.aktuell().expect("Lupe offen");
        let (id, req) = self
            .l
            .fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::ReadEdit(id, r) if id.0 == aktuell => Some((*id, *r)),
                _ => None,
            })
            .expect("read_edit gestellt");
        self.l.fake.push(CatalogEvent::EditRead {
            req,
            id,
            row: row.map(Box::new),
        });
        self.l.laufen(1);
    }

    /// Decode liefert den Proxy des aktuellen Bildes; wartet auf den Upload.
    fn proxy(&mut self, id: i64) {
        let generation = self.open.generation_of(id).expect("Decode beauftragt");
        self.open.push(LoupeOpenEvent::Editable {
            id,
            generation,
            proxy: Arc::new(Rgb16Image {
                width: 300,
                height: 200,
                data: vec![30_000; 300 * 200 * 3],
            }),
            meta: RawMeta::default(),
        });
        self.l.warte("Proxy im Lupen-Platz", |l| {
            l.a().loupe().is_some_and(|v| v.installed)
        });
        self.l.laufen(1);
    }

    fn fehler(&mut self, id: i64) {
        let generation = self.open.generation_of(id).expect("Decode beauftragt");
        self.open.push(LoupeOpenEvent::Failed {
            id,
            generation,
            err: "kaputt".into(),
        });
        self.l.laufen(2);
    }

    fn quelle(&self) -> Option<InstantSource> {
        self.l
            .a()
            .loupe()
            .and_then(|v| v.instant.as_ref().map(|i| i.source))
    }

    fn fokus_in_lupe(&self) -> bool {
        common::by_test_id(&self.l.h, ids::LOUPE)
            .query(by().predicate(|n| n.is_focused()))
            .is_some()
    }
}

fn edit_row(hash: u8) -> EditRow {
    let mut state = EditorState::new().to_edit_state();
    state.adjustments.exposure = 0.5;
    EditRow {
        state,
        revision: 1,
        edit_hash: [hash; 32],
        provisional: false,
    }
}

fn mit_zeilen(z: HashMap<i64, ImageRow>) -> Aufbau {
    Aufbau {
        zeilen: z,
        ..Aufbau::default()
    }
}

fn testbild_gross(dir: &TempDir, w: u32, h: u32) -> PathBuf {
    let p = dir.join("gross.jpg");
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x + y) % 239) as u8])
    });
    img.save(&p).unwrap();
    p
}

/// Bild 1 im Editor oeffnen und warten, bis Proxy und Vollbild da sind.
fn editor_mit_bild_1(t: &mut T) {
    t.l.klick_id(&ids::image_edit(ImageId(1)));
    let req =
        t.l.fake
            .calls()
            .iter()
            .find_map(|c| match c {
                Call::LoadEdit(ImageId(1), r) => Some(*r),
                _ => None,
            })
            .expect("load_edit");
    t.l.fake.push(CatalogEvent::Edit {
        req,
        id: ImageId(1),
        state: None,
        revision: 0,
        sidecar: None,
    });
    t.l.warte("Editor bearbeitbar mit Vollbild", |l| {
        l.a()
            .session()
            .is_some_and(|s| s.stage == Stage::Editable && s.proxy_installed && s.full_available)
    });
    t.l.laufen(2);
}

/// Von `logic()` bestellte Wartezeit bis zum naechsten Frame (letzter
/// Schritt).
fn repaint_delay(l: &L) -> std::time::Duration {
    l.h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map_or(std::time::Duration::MAX, |v| v.repaint_delay)
}

fn proxy_installs(t: &T) -> usize {
    t.l.render
        .installs()
        .iter()
        .filter(|k| **k == lumen::render::PreparedKind::Proxy)
        .count()
}

fn testbild(dir: &TempDir) -> PathBuf {
    let p = dir.join("bild.jpg");
    let img = image::RgbImage::from_fn(48, 32, |x, y| {
        image::Rgb([(x * 5) as u8, (y * 7) as u8, ((x + y) * 3) as u8])
    });
    img.save(&p).unwrap();
    p
}

// ----- Oeffnen -----

#[test]
fn oeffnen_per_knopf_und_doppelklick() {
    let mut t = lupe(6);
    assert_eq!(
        t.l.text(&ids::image_loupe(ImageId(3))),
        "„b3.jpg“ in der Lupe ansehen"
    );
    t.l.klick_id(&ids::image_loupe(ImageId(3)));
    t.l.laufen(2);
    assert!(t.offen());
    assert_eq!(t.aktuell(), Some(3));
    assert!(t.l.gibt(ids::LOUPE));
    assert_eq!(t.l.text(ids::LOUPE), "Lupe: b3.jpg");
    assert_eq!(t.l.text(ids::LOUPE_TITLE), "b3.jpg");
    assert_eq!(t.l.text(ids::LOUPE_POSITION), "3 / 6");
    assert_eq!(t.l.a().view(), MainView::Library);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(2);
    assert!(!t.offen());
    // Abstand zum letzten Klick, sonst zaehlt egui einen Dreifachklick.
    t.l.laufen(30);
    t.l.doppelklick_kachel(5);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(5));
    assert_eq!(t.l.a().view(), MainView::Library, "Doppelklick = Lupe");
    // Liste: Doppelklick auf die Zeile (Vorschaubild-Flaeche).
    let mut t = lupe_mit(
        4,
        Aufbau {
            einstellungen: Box::new(|s| {
                s.library.view = lumen_core::library::view_prefs::LibraryView::List
            }),
            ..Aufbau::default()
        },
    );
    let r = common::by_test_id(&t.l.h, &ids::image_row(ImageId(2))).rect();
    t.l.klick_mit(r.min + vec2(60.0, 30.0), Modifiers::NONE, true);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(2));
    assert_eq!(t.l.text(ids::LOUPE), "Lupe: b2.jpg");
}

#[test]
fn knopf_aus_bei_leerer_liste() {
    let mut t = lupe(0);
    assert!(t.l.app().dispatch(cmd::LIBRARY_LOUPE_OPEN).is_none());
    assert!(!t.offen());
    let eintrag =
        t.l.a()
            .menu_model()
            .entries(lumen::ui::Menu::View)
            .iter()
            .find(|e| e.id == cmd::LIBRARY_LOUPE_OPEN)
            .cloned()
            .unwrap();
    assert!(!eintrag.enabled);
}

#[test]
fn menue_ansicht_lupe() {
    let mut t = lupe(4);
    let eintrag = |t: &T| {
        t.l.a()
            .menu_model()
            .entries(lumen::ui::Menu::View)
            .iter()
            .find(|e| e.id == cmd::LIBRARY_LOUPE_OPEN)
            .map(|e| (e.title, e.enabled))
    };
    assert_eq!(eintrag(&t), Some(("Lupe", true)));
    t.l.klick_id(ids::MENU_VIEW);
    t.l.laufen(1);
    // N7 Task 8: der Eintrag zeigt das Kuerzel „Enter“ (Label „Lupe“ +
    // Kuerzeltext).
    let p =
        t.l.h
            .query(by().predicate(|n| {
                n.label()
                    .is_some_and(|l| l.starts_with("Lupe") && l.contains("Enter"))
            }))
            .expect("Menueeintrag Lupe")
            .rect()
            .center();
    t.l.klick_mit(p, Modifiers::NONE, false);
    t.l.laufen(2);
    // Ohne aktives Bild: das erste der Liste.
    assert_eq!(t.aktuell(), Some(1));
    assert_eq!(eintrag(&t), Some(("Lupe", false)), "schon offen");
}

// ----- Sofortbild und Live-Bild -----

#[test]
fn sofortbild_aus_kachel_lru_im_naechsten_frame() {
    let dir = TempDir::new("lupe-lru");
    let db = thumb_cache(&dir, &[(2, ThumbKind::Embedded, None)]);
    let mut t = lupe_mit(
        4,
        Aufbau {
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    t.l.warte("Kachel-Textur", |l| {
        l.a().library().textures.get(ImageId(2)).is_some()
    });
    let kachel =
        t.l.a()
            .library()
            .textures
            .get(ImageId(2))
            .map(|e| (e.w, e.h));
    t.l.klick_kachel(2, Modifiers::NONE);
    // Sofort beim Oeffnen (erstes `logic()` nach dem Befehl): die
    // Kachel-Textur, gezeichnet im naechsten Frame.
    t.l.app().dispatch(cmd::LIBRARY_LOUPE_OPEN);
    t.l.step();
    assert_eq!(t.quelle(), Some(InstantSource::TileLru));
    assert_eq!(
        t.l.a()
            .loupe()
            .unwrap()
            .instant
            .as_ref()
            .map(|i| (i.size[0], i.size[1])),
        kachel
    );
    // Erster Frame des Modals ist der unsichtbare Groessen-Durchlauf von
    // egui; im naechsten steht das Bild ohne Decode schon da.
    t.l.step();
    t.l.step();
    assert!(t.l.gibt(ids::LOUPE_IMAGE));
    assert!(
        t.open
            .calls()
            .iter()
            .all(|c| !matches!(c, FakeOpenCall::Cancel(_)))
    );
    assert!(!t.l.gibt(ids::LOUPE_PLACEHOLDER));
    assert!(!t.l.gibt(ids::LOUPE_STALE), "Kamera-Vorschau nie veraltet");
}

#[test]
fn vorschau_1600er_ersetzt_400er() {
    let dir = TempDir::new("lupe-1600");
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
    let mut t = lupe_mit(
        4,
        Aufbau {
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.warte("1600er aus dem Cache", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.instant.as_ref())
            .is_some_and(|i| i.is_1600 && i.source == InstantSource::Cache)
    });
    let i = t.l.a().loupe().unwrap().instant.clone().unwrap();
    assert_eq!(i.size, [1600, 1200]);
}

#[test]
fn placeholder_ohne_cache() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(2);
    assert!(!t.l.gibt(ids::LOUPE_IMAGE));
    assert_eq!(
        t.l.text(ids::LOUPE_PLACEHOLDER),
        "Noch keine Vorschau – wird erzeugt …"
    );
}

#[test]
fn live_bild_ersetzt_sofortbild() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    let (w, _, nommap) = t.open.requests()[0].0[0].clone().unwrap();
    assert_eq!(w, 2);
    assert!(!nommap);
    t.antworte_edit(None);
    t.proxy(2);
    t.l.laufen(2);
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(0)), 1);
    let v = t.l.a().loupe().unwrap();
    assert!(v.live);
    assert!(t.l.gibt(ids::LOUPE_IMAGE));
    // Gleicher Stand: kein zweiter Render.
    t.l.laufen(4);
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(0)), 1);
    assert!(
        t.l.render.slot_installs().contains(&RenderSlot::Loupe(0)),
        "Proxy im Lupen-Platz"
    );
}

#[test]
fn decode_fehler_ohne_cache_platzhalter() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(1);
    t.fehler(2);
    assert_eq!(
        t.l.text(ids::LOUPE_PLACEHOLDER),
        "Bild kann nicht gelesen werden. kaputt"
    );
}

#[test]
fn decode_fehler_mit_cache_bleibt_sofortbild() {
    let dir = TempDir::new("lupe-fehler");
    let db = thumb_cache(&dir, &[(2, ThumbKind::Embedded, None)]);
    let mut t = lupe_mit(
        3,
        Aufbau {
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.warte("Sofortbild", |l| {
        l.a().loupe().is_some_and(|v| v.instant.is_some())
    });
    t.fehler(2);
    assert!(t.l.gibt(ids::LOUPE_IMAGE));
    assert!(!t.l.gibt(ids::LOUPE_PLACEHOLDER));
}

#[test]
fn offline_bild_hinweis() {
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.offline = true;
    r.volume_id = VolumeId(2);
    z.insert(2, r);
    let mut r = zeile(3);
    r.missing = true;
    z.insert(3, r);
    let mut t = lupe_mit(4, mit_zeilen(z));
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    assert!(t.l.hat_text("Laufwerk nicht verbunden"));
    // Kein Decode fuer das Offline-Bild (Nachbar 1 wird vorab geladen).
    let ohne = |t: &T, id: i64| {
        t.open
            .requests()
            .iter()
            .all(|(w, _)| w.iter().flatten().all(|e| e.0 != id))
    };
    assert!(ohne(&t, 2), "kein Decode offline");
    assert!(t.l.aus(ids::LOUPE_EDIT));
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert!(t.l.hat_text("Datei fehlt – Ordner wieder verbinden"));
    assert_eq!(
        t.l.text(ids::LOUPE_PLACEHOLDER),
        "Datei fehlt – keine Vorschau vorhanden."
    );
    assert!(ohne(&t, 3), "kein Decode fuer fehlende Datei");
    assert!(t.l.aus(ids::LOUPE_EDIT));
}

#[test]
fn no_mmap_aus_volume_art() {
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.volume_id = VolumeId(2);
    z.insert(2, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    t.l.fake.push(CatalogEvent::Volumes(vec![
        common_vol(1, VolumeKind::Fixed),
        common_vol(2, VolumeKind::Removable),
    ]));
    t.l.laufen(2);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    let e = t.open.requests()[0].0[0].clone().unwrap();
    assert_eq!(e, (2, PathBuf::from("/fotos/b2.jpg"), true));
    t.l.app().dispatch(cmd::LOUPE_PREV);
    t.l.laufen(2);
    let e = t.open.requests().last().unwrap().0[0].clone().unwrap();
    assert_eq!(e, (1, PathBuf::from("/fotos/b1.jpg"), false));
    assert_eq!(
        t.open.calls().last().map(|c| matches!(
            c,
            FakeOpenCall::Request {
                dir: NavDir::Backward,
                ..
            }
        )),
        Some(true)
    );
}

fn common_vol(id: i64, kind: VolumeKind) -> VolumeStatus {
    VolumeStatus {
        id: VolumeId(id),
        label: None,
        online: true,
        mount_path: PathBuf::from(format!("/vol{id}")),
        kind,
        is_card: false,
    }
}

#[test]
fn lupe_klemmt_wie_editor() {
    let mut t = lupe(2);
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(1);
    // Ungeklemmter Batch-Stand: Crop ausserhalb 0..1, Winkel 60 Grad.
    let mut row = edit_row(7);
    row.state.crop = Some(lumen_core::transform::CropRect {
        x0: -0.5,
        y0: 0.2,
        x1: 1.7,
        y1: 0.9,
    });
    row.state.straighten_angle = 60f64.to_radians();
    let stand = row.state.clone();
    t.antworte_edit(Some(row));
    t.proxy(1);
    let (_, p) = t.l.render.slot_calls().last().cloned().unwrap();
    // Wie der Editor beim Laden: `apply_edit_state`, dann `normalized()`.
    let mut ed = EditorState::new();
    ed.apply_edit_state(stand);
    let erwartet = lumen::params::params_for_state(&ed.to_edit_state(), None);
    assert_eq!(p.geometry, erwartet.geometry);
    assert!(
        p.geometry.straighten_angle < 60f64.to_radians(),
        "Winkel geklemmt"
    );
    assert!(
        p.geometry.crop.x0 >= 0.0 && p.geometry.crop.x1 <= 1.0,
        "Crop geklemmt"
    );
}

#[test]
fn loupe_stale_nur_bei_anderem_edit_hash() {
    let dir = TempDir::new("lupe-stale");
    let db = thumb_cache(
        &dir,
        &[
            (1, ThumbKind::Developed, Some([7; 32])),
            (2, ThumbKind::Developed, Some([8; 32])),
        ],
    );
    let mut z = HashMap::new();
    for id in [1, 2] {
        let mut r = zeile(id);
        r.edit_hash = Some([7; 32]);
        z.insert(id, r);
    }
    let mut t = lupe_mit(
        2,
        Aufbau {
            zeilen: z,
            thumbs: Some(db),
            ..Aufbau::default()
        },
    );
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.warte("Sofortbild 1", |l| {
        l.a().loupe().is_some_and(|v| v.instant.is_some())
    });
    t.l.laufen(1);
    assert!(!t.l.gibt(ids::LOUPE_STALE), "gleicher Hash");
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.warte("Sofortbild 2", |l| {
        l.a().loupe().is_some_and(|v| v.instant.is_some())
    });
    t.l.laufen(1);
    assert!(t.l.gibt(ids::LOUPE_STALE), "anderer Hash");
    assert_eq!(t.l.text(ids::LOUPE_STALE), "Vorschau veraltet");
    // Live-Bild: kein Abzeichen mehr.
    t.antworte_edit(Some(edit_row(7)));
    t.proxy(2);
    t.l.laufen(1);
    assert!(!t.l.gibt(ids::LOUPE_STALE));
}

#[test]
fn loupe_sidecar_hinweis() {
    // Alle vier Zustaende ohne Katalog-Edit: N6-Abzeichentext, Standard-Stand.
    let faelle = [
        (SidecarState::Newer, Some("Bearbeitung aus neuerer Version")),
        (SidecarState::Corrupt, Some("Bearbeitung nicht lesbar")),
        (SidecarState::Unreadable, Some("Bearbeitung nicht lesbar")),
        (
            SidecarState::Mismatch,
            Some("Begleitdatei gehört zu einer anderen Datei"),
        ),
        (SidecarState::None, None),
    ];
    let mut z = HashMap::new();
    for (i, (zustand, _)) in faelle.iter().enumerate() {
        let mut r = zeile(i as i64 + 1);
        r.sidecar_state = *zustand;
        z.insert(i as i64 + 1, r);
    }
    let mut t = lupe_mit(faelle.len() as i64, mit_zeilen(z));
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(1);
    for (i, (zustand, text)) in faelle.iter().enumerate() {
        let id = i as i64 + 1;
        if i > 0 {
            t.l.app().dispatch(cmd::LOUPE_NEXT);
            t.l.laufen(2);
        }
        assert_eq!(t.aktuell(), Some(id));
        match text {
            Some(text) => assert_eq!(t.l.text(ids::LOUPE_SIDECAR), *text, "{zustand:?}"),
            None => assert!(!t.l.gibt(ids::LOUPE_SIDECAR), "{zustand:?}"),
        }
        t.antworte_edit(Some(edit_row(3)));
        t.proxy(id);
        // Fremde Begleitdatei: Standard statt Katalog-Stand.
        let (_, p) = t.l.render.slot_calls().last().cloned().unwrap();
        let erwartet = if text.is_some() { 0.0 } else { 0.5 };
        assert_eq!(p.adjustments.exposure, erwartet, "{zustand:?}");
    }
}

// ----- Blaettern, Leiste, Ansagen -----

#[test]
fn blaettern_knoepfe_rand_bleibt_fokussiert() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(2);
    assert!(t.l.aus(ids::LOUPE_PREV), "am Anfang aus");
    t.l.klick_id(ids::LOUPE_PREV);
    assert_eq!(t.aktuell(), Some(1), "kein Umlauf");
    assert_eq!(t.l.fokus_id().as_deref(), Some(ids::LOUPE_PREV));
    t.l.klick_id(ids::LOUPE_NEXT);
    t.l.klick_id(ids::LOUPE_NEXT);
    assert_eq!(t.aktuell(), Some(3));
    assert!(t.l.aus(ids::LOUPE_NEXT));
    t.l.klick_id(ids::LOUPE_NEXT);
    assert_eq!(t.aktuell(), Some(3));
    assert_eq!(t.l.fokus_id().as_deref(), Some(ids::LOUPE_NEXT));
    assert_eq!(t.l.ansage(), "b3.jpg, Bild 3 von 3");
}

#[test]
fn meta_leiste_ziel_aktuelles_bild() {
    let mut t = lupe(4);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.l.fake.clear_calls();
    t.l.klick_id(&ids::meta_star(ids::LOUPE_PREFIX, 4));
    let calls = t.l.fake.calls();
    assert!(
        calls.iter().any(|c| matches!(
            c,
            Call::SetMeta(ids, p, _) if ids == &vec![ImageId(2)] && p.rating == Some(4)
        )),
        "{calls:?}"
    );
    t.l.klick_id(&ids::meta_pick(ids::LOUPE_PREFIX));
    assert!(t.l.fake.calls().iter().any(|c| matches!(
        c,
        Call::SetMeta(ids, p, _) if ids == &vec![ImageId(2)]
            && p.flag == Some(lumen_core::library::meta::ImageFlag::Pick)
    )));
    assert_eq!(t.aktuell(), Some(2), "ohne Auto-Weiter bleibt das Bild");
}

/// Abschluss-Review R1 (app-loupe 7): Auto-Weiter ist ein Haekchen im Menue
/// „Bibliothek“ (Spec „Tastenbelegung“: Menue-Umschalter) mit demselben
/// Zustand wie die Checkbox der Lupe, schaltbar auch ohne Lupe.
#[test]
fn auto_weiter_im_menue() {
    use lumen::ui::Menu;
    let mut t = lupe(3);
    let eintrag = |t: &T| {
        t.l.a()
            .menu_model()
            .entries(Menu::Library)
            .iter()
            .find(|e| e.id == cmd::LIBRARY_AUTO_ADVANCE)
            .map(|e| (e.title, e.checked, e.enabled))
    };
    assert_eq!(
        eintrag(&t),
        Some(("Nach Bewertung automatisch weiter", Some(false), true))
    );
    t.l.klick_id(ids::MENU_LIBRARY);
    t.l.laufen(1);
    assert!(t.l.hat_text("Nach Bewertung automatisch weiter"));
    t.l.taste(Key::Escape, Modifiers::NONE);
    t.l.app().dispatch(cmd::LIBRARY_AUTO_ADVANCE);
    t.l.laufen(1);
    assert!(t.l.a().settings.library.auto_advance);
    assert_eq!(eintrag(&t).map(|e| e.1), Some(Some(true)));
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(2);
    assert!(t.l.gedrueckt(ids::LOUPE_AUTO_ADVANCE), "gleicher Zustand");
}

#[test]
fn auto_weiter_ansage() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(2);
    assert!(!t.l.gedrueckt(ids::LOUPE_AUTO_ADVANCE));
    t.l.klick_id(ids::LOUPE_AUTO_ADVANCE);
    assert!(t.l.a().settings.library.auto_advance);
    t.l.klick_id(&ids::meta_star(ids::LOUPE_PREFIX, 3));
    assert_eq!(t.aktuell(), Some(2));
    let a = t.l.ansage();
    assert!(a.ends_with("weiter: b2.jpg, Bild 2 von 3"), "{a}");
    // Letztes Bild: kein Weiter.
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(1);
    t.l.klick_id(&ids::meta_star(ids::LOUPE_PREFIX, 2));
    assert_eq!(t.aktuell(), Some(3));
}

#[test]
fn gleiche_ansage_zweimal() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(2);
    // Zweimal dieselbe Bewertung (Taste 2; ein zweiter Klick auf den
    // aktiven Stern loescht ihn).
    t.l.app().dispatch(cmd::LIBRARY_RATE[2]);
    t.l.laufen(1);
    let erst = t.l.ansage();
    t.l.app().dispatch(cmd::LIBRARY_RATE[2]);
    t.l.laufen(1);
    let zweit = t.l.ansage();
    t.l.app().dispatch(cmd::LIBRARY_RATE[2]);
    t.l.laufen(1);
    let dritt = t.l.ansage();
    assert_ne!(erst, zweit, "zweite gleiche Ansage unterscheidbar");
    assert_eq!(zweit, format!("{erst}\u{a0}"));
    assert_eq!(dritt, erst, "abwechselnd");
}

#[test]
fn verlorenes_bild_nach_neuladen() {
    let mut t = lupe(4);
    t.l.klick_id(&ids::image_loupe(ImageId(3)));
    t.l.laufen(2);
    // Neues Ergebnis ohne Bild 3 (z. B. Filter).
    t.l.app().dispatch(cmd::LIBRARY_RESCAN);
    t.l.laufen(1);
    t.l.antworte_query(vec![ImageId(1), ImageId(2), ImageId(4)]);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(4));
    let a = t.l.ansage();
    assert!(a.contains("b4.jpg, Bild 3 von 3"), "{a}");
}

#[test]
fn leere_liste_schliesst_fokus_heading() {
    let mut t = lupe(2);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.l.app().dispatch(cmd::LIBRARY_RESCAN);
    t.l.laufen(1);
    t.l.antworte_query(vec![]);
    t.l.laufen(3);
    assert!(!t.offen());
    assert_eq!(t.l.fokus_id().as_deref(), Some(ids::LIBRARY_HEADING));
}

#[test]
fn fehlendes_bild_nicht_uebersprungen() {
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.missing = true;
    z.insert(2, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(1);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(2), "fehlende Datei wird gezeigt");
}

// ----- Fokus -----

#[test]
fn fokus_rueckgabe_raster_liste_knopf() {
    // Raster, Knopf: Kachel des zuletzt gezeigten Bildes.
    let mut t = lupe(4);
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(2);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(1);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(3);
    assert_eq!(t.l.a().library().active(), Some(ImageId(2)));
    assert_eq!(
        t.l.fokus_id().as_deref(),
        Some(ids::image_tile(ImageId(2)).as_str())
    );
    // Liste, Knopf: Knopf „Lupe“ der Zeile.
    let mut t = lupe_mit(
        4,
        Aufbau {
            einstellungen: Box::new(|s| {
                s.library.view = lumen_core::library::view_prefs::LibraryView::List
            }),
            ..Aufbau::default()
        },
    );
    t.l.klick_id(&ids::image_loupe(ImageId(3)));
    t.l.laufen(2);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(3);
    assert_eq!(
        t.l.fokus_id().as_deref(),
        Some(ids::image_loupe(ImageId(3)).as_str())
    );
    // Liste, Befehl (Taste): die Zeile (aktiv ist noch Bild 3).
    t.l.app().dispatch(cmd::LIBRARY_LOUPE_OPEN);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(3);
    assert_eq!(
        t.l.fokus_id().as_deref(),
        Some(ids::image_row(ImageId(3)).as_str())
    );
}

#[test]
fn raster_unter_lupe_nicht_gezeichnet() {
    // Optimierungsrunde N7 Task 16 (`ui_cpu` beim Verschieben): unter der
    // Lupe (Vollbild-Dialog) zeichnet die Bibliothek ihr Raster nicht;
    // nach dem Schliessen ist es wieder da.
    let mut t = lupe(4);
    assert_eq!(t.l.zaehle(&ids::image_tile(ImageId(3))), 1);
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(2);
    assert!(t.offen());
    assert_eq!(t.l.zaehle(&ids::image_tile(ImageId(3))), 0);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(3);
    assert_eq!(t.l.zaehle(&ids::image_tile(ImageId(3))), 1);
}

#[test]
fn fokus_start_und_tab_reihenfolge() {
    // N11 Task 6: die Lupe ist ein Bereich unter Menueleiste und Reitern;
    // Tab laeuft Menueleiste -> Reiter -> Lupe (Zeichenreihenfolge).
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(3);
    assert_eq!(t.l.fokus_id().as_deref(), Some(ids::LOUPE_CLOSE));
    let mut folge = Vec::new();
    for i in 0..40 {
        t.l.taste(Key::Tab, Modifiers::NONE);
        let id = t.l.fokus_id();
        let k = if t.fokus_in_lupe() {
            'L'
        } else {
            match id.as_deref() {
                Some(x) if x.starts_with("editor-menu-") => 'M',
                Some(x) if x == ids::VIEW_LIBRARY || x == ids::VIEW_EDITOR => 'V',
                _ => panic!("Tab {i}: Fokus ausserhalb {id:?}"),
            }
        };
        folge.push((k, id));
    }
    pruefe_tab_folge(&folge);
}

/// Menueleiste vor den Reitern, nach den Reitern die Lupe bzw. der
/// Vergleich (`L`); alle drei kommen vor.
fn pruefe_tab_folge(folge: &[(char, Option<String>)]) {
    let pos = |id: &str| folge.iter().position(|(_, f)| f.as_deref() == Some(id));
    let datei = pos(ids::MENU_FILE).expect("Menue Datei im Tab-Umlauf");
    let reiter = pos(ids::VIEW_LIBRARY).expect("Reiter Bibliothek im Tab-Umlauf");
    assert!(datei < reiter, "Menueleiste vor den Reitern: {folge:?}");
    let mut nach_reiter = false;
    for w in folge.windows(2) {
        if w[0].0 == 'V' && w[1].0 != 'V' {
            assert_eq!(w[1].0, 'L', "nach den Reitern folgt der Bereich: {folge:?}");
            nach_reiter = true;
        }
        if w[0].0 == 'L' && w[1].0 != 'L' {
            assert_eq!(
                w[1].0, 'M',
                "nach dem Bereich folgt die Menueleiste: {folge:?}"
            );
        }
    }
    assert!(
        nach_reiter,
        "Uebergang Reiter -> Bereich gesehen: {folge:?}"
    );
}

#[test]
fn lupe_kein_modal() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    let n = common::by_test_id(&t.l.h, ids::LOUPE);
    assert!(!n.accesskit_node().is_modal(), "kein Modal");
    assert_eq!(n.accesskit_node().role(), egui::accesskit::Role::Region);
    assert!(t.l.gibt(ids::MENU_FILE), "Menueleiste sichtbar");
    assert!(t.l.gibt(ids::VIEW_LIBRARY), "Reiter sichtbar");
}

#[test]
fn menueleiste_bei_offener_lupe_klickbar() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    assert!(t.offen());
    t.l.klick_id(ids::MENU_HELP);
    t.l.laufen(1);
    let p =
        t.l.h
            .get(by().predicate(|n| {
                n.author_id().is_none()
                    && n.label()
                        .is_some_and(|l| l.starts_with(lumen::strings::MENU_HELP_SHORTCUTS))
            }))
            .rect()
            .center();
    t.l.klick_mit(p, Modifiers::NONE, false);
    t.l.laufen(1);
    assert!(t.l.a().help_open(), "Hilfe offen");
    assert!(t.offen(), "Lupe weiter offen");
}

#[test]
fn esc_schliesst_offenes_menue_zuerst() {
    let menues = |t: &T| {
        t.l.h
            .query_all(by().predicate(|n| n.role() == egui::accesskit::Role::Menu))
            .count()
    };
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    let vor = menues(&t);
    t.l.klick_id(ids::MENU_VIEW);
    t.l.laufen(1);
    assert!(egui::Popup::is_any_open(&t.l.h.ctx), "Menue Ansicht offen");
    t.l.taste(Key::Escape, Modifiers::NONE);
    t.l.laufen(1);
    assert!(t.offen(), "erstes Esc schliesst nur das Menue");
    assert!(!egui::Popup::is_any_open(&t.l.h.ctx), "Menue zu");
    // Die Menueleiste ist selbst ein `Menu`-Knoten: kein weiterer offen.
    assert_eq!(menues(&t), vor, "kein offenes Menue");
    t.l.taste(Key::Escape, Modifiers::NONE);
    t.l.laufen(2);
    assert!(!t.offen(), "zweites Esc schliesst die Lupe");
}

// ----- N11 Task 7: Reiter und Menue unter der Lupe -----

#[test]
fn reiter_editor_oeffnet_lupenbild_ohne_sitzung() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    assert!(t.l.a().session().is_none(), "keine Sitzung");
    assert!(!t.l.aus(ids::VIEW_EDITOR), "Reiter Editor an");
    t.l.klick_id(ids::VIEW_EDITOR);
    t.l.laufen(2);
    assert!(!t.offen(), "Lupe zu");
    assert_eq!(t.l.a().view(), MainView::Editor);
    assert_eq!(t.l.a().session().and_then(|s| s.image_id), Some(ImageId(2)));
}

#[test]
fn reiter_editor_folgt_geblaettertem_bild() {
    let dir = TempDir::new("lupe-reiter-editor");
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.path = testbild(&dir);
    r.file_name = "bild.jpg".into();
    z.insert(1, r);
    let mut t = lupe_mit(4, mit_zeilen(z));
    editor_mit_bild_1(&mut t);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(30);
    assert_eq!(t.l.a().view(), MainView::Library);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(3));
    t.l.klick_id(ids::VIEW_EDITOR);
    t.l.laufen(2);
    assert!(!t.offen(), "Lupe zu");
    assert_eq!(t.l.a().view(), MainView::Editor);
    assert_eq!(t.l.a().session().and_then(|s| s.image_id), Some(ImageId(3)));
}

#[test]
fn reiter_bibliothek_schliesst_lupe() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    assert!(t.offen());
    t.l.klick_id(ids::VIEW_LIBRARY);
    t.l.laufen(3);
    assert!(!t.offen(), "Lupe zu");
    assert_eq!(t.l.a().view(), MainView::Library);
    assert_eq!(
        t.l.fokus_id().as_deref(),
        Some(ids::image_tile(ImageId(2)).as_str())
    );
}

#[test]
fn reiter_marketplace_schliesst_lupe() {
    let net = common::fake_net::FakeNet::new();
    let port = net.clone();
    let mut t = lupe_mit(
        3,
        Aufbau {
            deps: Box::new(move |d| d.net = Some(port.port())),
            ..Aufbau::default()
        },
    );
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    assert!(t.offen());
    t.l.klick_id(ids::MARKETPLACE_OPEN);
    t.l.laufen(3);
    assert!(!t.offen(), "Lupe zu");
    assert_eq!(t.l.a().view(), MainView::Marketplace);
    drop(net);
}

#[test]
fn menue_export_unter_lupe_aus() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    assert!(t.offen());
    let modell = t.l.a().menu_model();
    for id in [cmd::FILE_EXPORT, cmd::FILE_OPEN] {
        let e = modell
            .entries(lumen::ui::Menu::File)
            .iter()
            .find(|e| e.id == id)
            .unwrap_or_else(|| panic!("{id} im Menue Datei"))
            .clone();
        assert!(!e.enabled, "{id} unter der Lupe aus");
    }
    assert_eq!(t.l.app().dispatch(cmd::FILE_EXPORT), None);
    t.l.laufen(1);
    assert!(t.offen(), "Lupe weiter offen");
}

#[test]
fn genau_eine_announce_region() {
    let mut t = lupe(3);
    assert_eq!(t.l.zaehle(ids::LIBRARY_ANNOUNCE), 1);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    assert_eq!(t.l.zaehle(ids::LIBRARY_ANNOUNCE), 1);
    let im_dialog = common::by_test_id(&t.l.h, ids::LOUPE)
        .query(by().predicate(|n| n.author_id() == Some(ids::LIBRARY_ANNOUNCE)))
        .is_some();
    assert!(im_dialog, "Region im Dialog");
}

#[test]
fn testids_vollstaendig() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    for id in [
        ids::LOUPE,
        ids::LOUPE_DIALOG,
        ids::LOUPE_TITLE,
        ids::LOUPE_POSITION,
        ids::LOUPE_CLOSE,
        ids::LOUPE_PREV,
        ids::LOUPE_NEXT,
        ids::LOUPE_PLACEHOLDER,
        ids::LOUPE_EDIT,
        ids::LOUPE_AUTO_ADVANCE,
    ] {
        assert!(t.l.gibt(id), "{id}");
    }
}

// ----- Editor, GPU, Vorschaubild -----

#[test]
fn editor_oeffnen_schliesst_lupe() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.l.klick_id(ids::LOUPE_EDIT);
    t.l.laufen(2);
    assert!(!t.offen());
    assert_eq!(t.l.a().view(), MainView::Editor);
    assert_eq!(t.l.a().session().and_then(|s| s.image_id), Some(ImageId(2)));
    assert!(t.l.render.slot_drops().contains(&RenderSlot::Loupe(0)));
}

#[test]
fn kein_sidecar_beim_ansehen() {
    // RAW mit Objektivprofil-Treffer: der Standard-Stand bringt ein Profil
    // mit, geschrieben wird trotzdem nichts.
    let mut z = HashMap::new();
    for id in [1, 2] {
        let mut r = zeile(id);
        r.format = Some("raw:nef".into());
        r.make = Some("Nikon".into());
        r.model = Some("NIKON D7100".into());
        r.focal_len = Some(18.0);
        z.insert(id, r);
    }
    let mut t = lupe_mit(3, mit_zeilen(z));
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(1);
    t.antworte_edit(None);
    t.proxy(1);
    let (_, p) = t.l.render.slot_calls().last().cloned().unwrap();
    let (profil, _) =
        lumen_core::lens_profile::auto_lens(Some("Nikon"), Some("NIKON D7100"), Some(18.0))
            .expect("Profiltreffer");
    assert_eq!(p.geometry.lens, profil, "Standard-Stand mit Profil");
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.spaeter(5_000);
    t.l.laufen(2);
    let calls = t.l.fake.calls();
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, Call::UpsertEdit(..) | Call::LoadEdit(..))),
        "{calls:?}"
    );
}

#[test]
fn vorschaubild_auffrischen_nach_2s() {
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.edit_hash = Some([3; 32]);
    z.insert(1, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(1);
    t.antworte_edit(Some(edit_row(3)));
    t.proxy(1);
    t.l.spaeter(1_500);
    assert!(t.l.render.thumb_slot_requests().is_empty(), "vor 2 s nicht");
    // Zur Frist genau ein Frame (Weckruf: `auffrischen_weckt_ohne_eingabe`).
    t.l.uhr.advance(500);
    t.l.step();
    assert_eq!(
        t.l.render.thumb_slot_requests(),
        vec![(RenderSlot::Loupe(0), 1600)]
    );
    // Ergebnis ueber `poll_thumb` -> JPEG auf `lumen-io` -> `store_thumb`.
    t.l.warte("store_thumb", |l| {
        l.fake.calls().contains(&Call::StoreThumb(ImageId(1)))
    });
    // Unbearbeitet: nie.
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(1);
    t.antworte_edit(None);
    t.proxy(2);
    t.l.spaeter(3_000);
    assert_eq!(t.l.render.thumb_slot_requests().len(), 1);
}

#[test]
fn auffrischen_weckt_ohne_eingabe() {
    // Ohne Eingabe laeuft `logic()` nur auf Bestellung: die 2-s-Frist muss
    // als Wartezeit bis zum naechsten Frame bestellt sein. Bild 1 erst
    // spaeter zeigen, damit die Frist nicht mit den Wiederholungen der
    // Bibliothek (Seiten, Vorschaubilder) zusammenfaellt.
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.edit_hash = Some([3; 32]);
    z.insert(1, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(1);
    t.antworte_edit(None);
    t.l.spaeter(1_500);
    t.l.app().dispatch(cmd::LOUPE_PREV);
    t.l.laufen(1);
    assert_eq!(t.aktuell(), Some(1));
    t.antworte_edit(Some(edit_row(3)));
    t.proxy(1);
    t.l.spaeter(1_500);
    t.l.laufen(2);
    assert!(t.l.render.thumb_slot_requests().is_empty(), "vor 2 s nicht");
    // Hoechstens bis zur Frist warten; kuerzer nur, wenn ein Thread der
    // Bibliothek gerade weckt (Waker, 0 ns). Ohne Frist: 1 s.
    let rest = repaint_delay(&t.l);
    assert!(
        rest <= std::time::Duration::from_millis(500),
        "Weckruf zur 2-s-Frist: {rest:?} {:?}",
        t.l.h.ctx.repaint_causes()
    );
    // Genau ein Frame zur Frist reicht.
    t.l.uhr.advance(500);
    t.l.step();
    assert_eq!(
        t.l.render.thumb_slot_requests(),
        vec![(RenderSlot::Loupe(0), 1600)]
    );
}

#[test]
fn geraeteverlust_schliesst_lupe() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.l.render.set_lost("weg".into());
    t.l.laufen(2);
    assert!(!t.offen());
    assert!(t.l.a().lost_page().is_some(), "N3-Neustartweg");
    let drops = t.l.render.slot_drops();
    assert!(drops.contains(&RenderSlot::Loupe(0)));
    assert!(drops.contains(&RenderSlot::Tile));
}

#[test]
fn editor_gpu_frei_beim_oeffnen() {
    // Bild 1 liegt echt auf der Platte und ist im Editor bearbeitbar.
    let dir = TempDir::new("lupe-gpu");
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.path = testbild(&dir);
    r.file_name = "bild.jpg".into();
    z.insert(1, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    t.l.klick_id(&ids::image_edit(ImageId(1)));
    let req =
        t.l.fake
            .calls()
            .iter()
            .find_map(|c| match c {
                Call::LoadEdit(ImageId(1), r) => Some(*r),
                _ => None,
            })
            .expect("load_edit");
    t.l.fake.push(CatalogEvent::Edit {
        req,
        id: ImageId(1),
        state: None,
        revision: 0,
        sidecar: None,
    });
    t.l.warte("Editor bearbeitbar", |l| {
        l.a()
            .session()
            .is_some_and(|s| s.stage == Stage::Editable && s.proxy_installed)
    });
    t.l.laufen(2);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(2);
    assert_eq!(t.l.render.editor_releases(), 0);
    t.l.laufen(30);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(1);
    assert_eq!(t.l.render.editor_releases(), 1);
    assert!(!t.l.a().session().unwrap().proxy_installed);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(1);
    t.l.klick_id(&ids::image_loupe(ImageId(3)));
    t.l.laufen(1);
    assert_eq!(t.l.render.editor_releases(), 1, "schon frei");
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(1);
    // Zurueck in den Editor: Proxy der Sitzung neu hochladen, ein Develop.
    let vorher = t.l.render.develop_calls(RenderSlot::Editor);
    t.l.app().dispatch(cmd::VIEW_EDITOR);
    t.l.warte("Editor neu aufgebaut", |l| {
        l.a().session().is_some_and(|s| s.proxy_installed)
    });
    t.l.laufen(5);
    assert!(t.l.render.slot_installs().contains(&RenderSlot::Editor));
    assert_eq!(t.l.render.develop_calls(RenderSlot::Editor), vorher + 1);
}

#[test]
fn wischen_blaettert_rad_nicht() {
    let mut t = lupe(4);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    let mitte = common::by_test_id(&t.l.h, ids::LOUPE_DIALOG)
        .rect()
        .center();
    let rad = |t: &mut T, unit: MouseWheelUnit, source: MouseWheelSource, dx: f32, p: Pos2| {
        t.l.schritt(|i| {
            i.events.push(Event::PointerMoved(p));
            i.events.push(Event::MouseWheel {
                unit,
                delta: vec2(dx, 0.0),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source,
            });
        });
        t.l.laufen(1);
    };
    // Mausrad (Zeilen) blaettert nicht.
    rad(
        &mut t,
        MouseWheelUnit::Line,
        MouseWheelSource::Wheel,
        -3.0,
        mitte,
    );
    for _ in 0..3 {
        rad(
            &mut t,
            MouseWheelUnit::Point,
            MouseWheelSource::Wheel,
            -30.0,
            mitte,
        );
    }
    assert_eq!(t.aktuell(), Some(2));
    // Touchpad-Wischer nach links: weiter.
    for _ in 0..3 {
        rad(
            &mut t,
            MouseWheelUnit::Point,
            MouseWheelSource::Trackpad,
            -30.0,
            mitte,
        );
    }
    assert_eq!(t.aktuell(), Some(3));
    // Ziehen nach rechts: zurueck.
    let a = pos2(mitte.x - 40.0, mitte.y);
    let b = pos2(mitte.x + 60.0, mitte.y);
    t.l.schritt(|i| i.events.push(Event::PointerMoved(a)));
    t.l.schritt(|i| {
        i.events.push(Event::PointerButton {
            pos: a,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        })
    });
    for k in 1..=5 {
        let p = a + (b - a) * (k as f32 / 5.0);
        t.l.schritt(|i| i.events.push(Event::PointerMoved(p)));
    }
    t.l.schritt(|i| {
        i.events.push(Event::PointerButton {
            pos: b,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        })
    });
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(2));
}

// ----- Echter Decode-Thread -----

#[test]
fn echter_oeffner_liefert_proxy() {
    let dir = TempDir::new("lupe-echt");
    let p = testbild(&dir);
    let o = LoupeOpener::spawn(Arc::new(DecoderRegistry::with_builtin()), Arc::new(|| {}));
    o.request([Some((7, p, false)), None, None], NavDir::Forward, 3);
    let bis = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut proxy = None;
    while proxy.is_none() {
        for e in o.poll() {
            assert_eq!((e.id(), e.generation()), (7, 3));
            if let LoupeOpenEvent::Editable { proxy: p, .. } = e {
                proxy = Some(p);
            }
        }
        assert!(std::time::Instant::now() < bis, "kein Proxy");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let p = proxy.unwrap();
    assert_eq!((p.width, p.height), (48, 32));
}

#[test]
fn editor_neuaufbau_nach_fenstergroesse_aus_full() {
    let dir = TempDir::new("lupe-neuaufbau");
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.path = testbild_gross(&dir, 2400, 1600);
    r.file_name = "gross.jpg".into();
    z.insert(1, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    editor_mit_bild_1(&mut t);
    let kante_vorher = t.l.a().session().unwrap().proxy_edge;
    let installs_vorher = proxy_installs(&t);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(30);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(1);
    assert!(t.offen());
    // Fenster kleiner, waehrend die Lupe offen ist: der Neuaufbau aus `Full`
    // laeuft, landet aber nicht im Editor (GPU-Mittel bleiben frei).
    t.l.h.set_size(vec2(700.0, 500.0));
    t.l.step();
    t.l.spaeter(400);
    t.l.warte("neue Proxy-Kante", |l| {
        l.a().session().unwrap().proxy_edge != kante_vorher
    });
    for _ in 0..40 {
        t.l.laufen(0);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(proxy_installs(&t), installs_vorher, "nichts in den Editor");
    assert!(!t.l.a().session().unwrap().proxy_installed);
    assert!(t.l.a().session().unwrap().proxy_edge < kante_vorher);
    // Zurueck in den Editor: Neuaufbau aus `Full` in der neuen Kante, nicht
    // der behaltene Proxy der alten Fenstergroesse.
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(1);
    t.l.app().dispatch(cmd::VIEW_EDITOR);
    t.l.warte("Editor neu aufgebaut", |l| {
        l.a().session().is_some_and(|s| s.proxy_installed)
    });
    t.l.laufen(3);
    assert_eq!(proxy_installs(&t), installs_vorher + 1);
    assert!(
        !t.l.render.slot_installs().contains(&RenderSlot::Editor),
        "kein Neuaufbau aus dem veralteten Proxy"
    );
}

#[test]
fn vergleich_vorher_seite_nach_lupe_neu() {
    // Vergleich an, Editor -> Bibliothek -> Lupe -> Editor: der Neuaufbau
    // installiert eine frische Vorher-Textur und muss sie neu rendern.
    let dir = TempDir::new("lupe-vorher");
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.path = testbild(&dir);
    r.file_name = "bild.jpg".into();
    z.insert(1, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    editor_mit_bild_1(&mut t);
    let vorher_renders = |t: &T| {
        t.l.render
            .calls()
            .iter()
            .filter(|c| c.target == lumen::render::Target::Before)
            .count()
    };
    t.l.app().dispatch(cmd::VIEW_COMPARE);
    t.l.laufen(3);
    assert!(
        vorher_renders(&t) >= 1,
        "Vergleich rendert die Vorher-Seite"
    );
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(30);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(1);
    assert!(t.offen());
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(1);
    let n = vorher_renders(&t);
    t.l.app().dispatch(cmd::VIEW_EDITOR);
    t.l.warte("Editor neu aufgebaut", |l| {
        l.a().session().is_some_and(|s| s.proxy_installed)
    });
    t.l.laufen(3);
    assert!(
        vorher_renders(&t) > n,
        "Vorher-Seite nach dem Neuaufbau leer"
    );
}

#[test]
fn lupen_arbeit_erst_in_logic() {
    // `dispatch` (auch aus dem Menue in `ui()`) und Aktionen der Leiste
    // merken sich nur die Anforderung; Plaetze, Editor-GPU und Decode
    // fasst erst `logic()` an.
    let mut t = lupe(3);
    t.l.app().dispatch(cmd::LIBRARY_LOUPE_OPEN);
    assert!(!t.offen(), "dispatch merkt sich nur");
    assert!(t.l.render.slot_drops().is_empty());
    assert!(t.open.calls().is_empty());
    t.l.step();
    assert!(t.offen());
    assert!(t.l.render.slot_drops().contains(&RenderSlot::Loupe(0)));
    t.l.laufen(2);
    let drops = t.l.render.slot_drops().len();
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    assert!(t.offen());
    assert_eq!(t.l.render.slot_drops().len(), drops);
    t.l.step();
    assert!(!t.offen());
    assert!(t.l.render.slot_drops().len() > drops);
}

#[test]
fn ui_anforderung_bestellt_naechsten_frame() {
    // Klick auf „Lupe“ in `ui()` merkt nur vor; ohne weitere Eingabe muss
    // ein Folgeframe bestellt sein, in dem `logic()` die Lupe oeffnet.
    let mut t = lupe(3);
    let p = common::by_test_id(&t.l.h, &ids::image_loupe(ImageId(2)))
        .rect()
        .center();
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
    assert!(!t.offen(), "erst im naechsten logic()");
    assert_eq!(
        repaint_delay(&t.l),
        std::time::Duration::ZERO,
        "Folgeframe bestellt: {:?}",
        t.l.h.ctx.repaint_causes()
    );
    t.l.step();
    assert!(t.offen());
}

#[test]
fn editor_wechsel_schliesst_lupe_in_logic() {
    // `set_view(Editor)` (auch aus `ui()`) schliesst die Lupe erst in
    // `logic()`; die Plaetze werden dort frei.
    let dir = TempDir::new("lupe-wechsel");
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.path = testbild(&dir);
    r.file_name = "bild.jpg".into();
    z.insert(1, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    editor_mit_bild_1(&mut t);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(30);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(1);
    assert!(t.offen());
    let drops = t.l.render.slot_drops().len();
    t.l.app().set_view(MainView::Editor);
    assert!(t.offen(), "set_view merkt nur vor");
    assert_eq!(t.l.render.slot_drops().len(), drops);
    t.l.step();
    assert!(!t.offen());
    assert!(t.l.render.slot_drops().len() > drops);
    t.l.warte("Editor neu aufgebaut", |l| {
        l.a().session().is_some_and(|s| s.proxy_installed)
    });
}

/// Review Task 7, Important 1: ein gescheiterter Upload des aktuellen Bildes
/// wird nicht alle 50 ms wiederholt; OOM schaltet das Vorab-Entwickeln aus.
/// Re-Review 1: nach dem Freigeben der Nachbarn genau ein weiterer Versuch;
/// scheitert auch der, bleibt das Bild gesperrt.
#[test]
fn upload_fehler_ein_versuch_kein_dauerwecken() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.antworte_edit(None);
    for _ in 0..2 {
        t.l.render
            .script_prepare_error(lumen::render::RenderError::oom("voll"));
    }
    let generation = t.open.generation_of(2).expect("Decode beauftragt");
    let ereignis = || LoupeOpenEvent::Editable {
        id: 2,
        generation,
        proxy: Arc::new(Rgb16Image {
            width: 300,
            height: 200,
            data: vec![30_000; 300 * 200 * 3],
        }),
        meta: RawMeta::default(),
    };
    t.open.push(ereignis());
    t.l.warte("Upload gescheitert", |l| {
        l.a().loupe().is_some_and(|v| v.gpu_failed)
    });
    t.l.laufen(8);
    let bild = t.l.a().loupe().unwrap().generation;
    let versuche =
        t.l.render
            .proxy_jobs()
            .iter()
            .filter(|g| **g == bild)
            .count();
    assert_eq!(
        versuche, 2,
        "ein Versuch plus genau einer nach der Freigabe"
    );
    assert_eq!(t.l.render.develop_calls(RenderSlot::Loupe(0)), 0);
    assert!(
        t.l.gibt(ids::LOUPE_PLACEHOLDER),
        "Rueckfall auf den Platzhalter"
    );
    let z = t.l.a().loupe_counters();
    assert_eq!(z.shown_oom, 2);
    assert_eq!(z.prefetch_disabled_oom, 1, "Vorab-Entwickeln aus");
    let rest = repaint_delay(&t.l);
    assert!(
        rest > std::time::Duration::from_millis(50),
        "kein Dauerwecken: {rest:?} {:?}",
        t.l.h.ctx.repaint_causes()
    );
    // Neuer Proxy: neuer Versuch; der Render scheitert einmal und wird
    // nicht wiederholt.
    t.l.render.script_target_oom();
    t.open.push(ereignis());
    t.l.warte("Render gescheitert", |l| {
        l.a()
            .loupe()
            .is_some_and(|v| v.gpu_failed && v.rendered.is_some())
    });
    t.l.laufen(8);
    assert_eq!(
        t.l.render.develop_calls(RenderSlot::Loupe(0)),
        0,
        "kein zweiter Versuch"
    );
    assert_eq!(t.l.a().loupe_counters().shown_oom, 3);
    let rest = repaint_delay(&t.l);
    assert!(
        rest > std::time::Duration::from_millis(50),
        "kein Dauerwecken nach Render-Fehler: {rest:?} {:?}",
        t.l.h.ctx.repaint_causes()
    );
}

/// Review R2 app-loupe, Finding 3: scheitert der Render des aktuellen Bildes,
/// entwickelt ein neuer Proxy desselben Bildes neu (wie der Vergleich), statt
/// beim Sofortbild bzw. Platzhalter zu bleiben.
#[test]
fn render_fehler_neuer_proxy_entwickelt_neu() {
    let mut t = lupe(3);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.antworte_edit(None);
    // Erster Render und der eine Versuch nach dem Freigeben der Nachbarn
    // scheitern.
    t.l.render.script_target_oom();
    t.l.render.script_target_oom();
    t.proxy(2);
    t.l.warte("Render gescheitert", |l| {
        l.a()
            .loupe()
            .is_some_and(|v| v.gpu_failed && v.rendered.is_some())
    });
    t.l.laufen(4);
    let vorher = t.l.render.develop_calls(RenderSlot::Loupe(0));
    assert!(!t.l.a().loupe().unwrap().live, "kein Live-Bild");
    // Neu-Decode desselben Bildes (z. B. nach `cancel` + Fensterauftrag).
    t.proxy(2);
    t.l.warte("neu entwickelt", |l| {
        l.a().loupe().is_some_and(|v| v.live && !v.gpu_failed)
    });
    assert!(
        t.l.render.develop_calls(RenderSlot::Loupe(0)) > vorher,
        "neuer Render"
    );
}

/// Abschluss-Review R1 (app-loupe 1): fehlende, offline liegende und nicht
/// lesbare Bilder wecken die Lupe nicht alle 50 ms; ein laufender Decode,
/// dessen Datei verschwindet, wartet nicht mehr.
#[test]
fn unerreichbar_oder_kaputt_kein_dauerwecken() {
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.missing = true;
    z.insert(1, r);
    let mut r = zeile(2);
    r.offline = true;
    r.volume_id = VolumeId(2);
    z.insert(2, r);
    let mut t = lupe_mit(4, mit_zeilen(z));
    // Die Vorschaubild-Leser von Bibliothek und Lupe (echte Threads) wecken
    // einmal per `waker`, wenn ihre Antwort eintrifft; landet das kurz vor
    // dem geprueften Frame, meldet egui 0 ns. Das ist kein Dauerwecken: darum
    // bis zu 5 s auf einen ruhigen Frame warten. Wer alle 50 ms weckt, wird
    // nie ruhig.
    let ohne_wecken = |t: &mut T, was: &str| {
        let bis = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let rest = repaint_delay(&t.l);
            if rest > std::time::Duration::from_millis(50) {
                return;
            }
            assert!(
                std::time::Instant::now() < bis,
                "{was}: {rest:?} {:?}",
                t.l.h.ctx.repaint_causes()
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
            t.l.laufen(0);
        }
    };
    t.l.klick_id(&ids::image_loupe(ImageId(1)));
    t.l.laufen(4);
    ohne_wecken(&mut t, "Datei fehlt");
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(4);
    assert_eq!(t.aktuell(), Some(2));
    ohne_wecken(&mut t, "offline");
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(3));
    assert!(t.l.a().loupe().is_some_and(|v| v.decoding), "Decode laeuft");
    // Datei verschwindet waehrend des Decodes: der Thread verwirft ihn ohne
    // Ereignis, die Lupe wartet nicht mehr darauf.
    t.l.zeilen.entry(3).or_insert_with(|| zeile(3)).missing = true;
    t.l.fake.push(CatalogEvent::ImagesChanged(vec![ImageId(3)]));
    t.l.laufen(4);
    assert!(t.l.a().loupe().is_some_and(|v| !v.decoding));
    ohne_wecken(&mut t, "Datei waehrend des Decodes weg");
    // Lesefehler.
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(4));
    t.fehler(4);
    t.l.laufen(4);
    ohne_wecken(&mut t, "Lesefehler");
}

/// Abschluss-Review R1 (app-loupe 4 und 13): „Im Editor öffnen“ aus der
/// Lupe der Bibliothek und ein Datei-Dialog bei offener Lupe zeigen den
/// Editor mit dem Proxy des neuen Bildes; die Lupe ist zu.
#[test]
fn editor_aus_lupe_und_dialog_bekommt_proxy() {
    let dir = TempDir::new("lupe-r1-editor");
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.path = testbild(&dir);
    r.file_name = "bild.jpg".into();
    z.insert(2, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.l.klick_id(ids::LOUPE_EDIT);
    t.l.laufen(2);
    assert!(!t.offen());
    assert_eq!(t.l.a().view(), MainView::Editor);
    t.l.warte("Proxy im Editor", |l| {
        l.a().session().is_some_and(|s| s.proxy_installed)
    });
    // Ein Datei-Dialog (Portal, nicht modal) liefert bei offener Lupe.
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(2);
    t.l.klick_id(&ids::image_loupe(ImageId(3)));
    t.l.laufen(2);
    assert!(t.offen());
    let datei = testbild_gross(&dir, 64, 48);
    t.l.app().open(datei.clone());
    t.l.laufen(1);
    assert!(!t.offen(), "Lupe zu");
    assert_eq!(t.l.a().view(), MainView::Editor);
    t.l.warte("Proxy der Datei im Editor", |l| {
        l.a()
            .session()
            .is_some_and(|s| s.path == datei && s.proxy_installed)
    });
}

/// Abschluss-Review R1 (app-loupe 10): scheitert der Neuaufbau des Editors
/// nach der Lupe, zeigt der Editor ein Fehlerbanner, und der naechste
/// Wechsel in den Editor versucht es erneut.
#[test]
fn editor_neuaufbau_fehler_banner_und_neuer_versuch() {
    let dir = TempDir::new("lupe-r1-neuaufbau");
    let mut z = HashMap::new();
    let mut r = zeile(1);
    r.path = testbild(&dir);
    r.file_name = "bild.jpg".into();
    z.insert(1, r);
    let mut t = lupe_mit(3, mit_zeilen(z));
    editor_mit_bild_1(&mut t);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(30);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(1);
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(1);
    t.l.render
        .script_prepare_error(lumen::render::RenderError::gpu("weg"));
    t.l.app().dispatch(cmd::VIEW_EDITOR);
    t.l.warte("Fehlerbanner", |l| {
        l.a()
            .banner(lumen::session::BannerKind::Error)
            .is_some_and(|b| b.text.contains("weg"))
    });
    assert!(!t.l.a().session().unwrap().proxy_installed);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.l.laufen(2);
    t.l.app().dispatch(cmd::VIEW_EDITOR);
    t.l.warte("Editor neu aufgebaut", |l| {
        l.a().session().is_some_and(|s| s.proxy_installed)
    });
}

/// Abschluss-Review R1 (app-loupe 6): ist die Cache-Datei beim ersten
/// Lesen nicht lesbar (hier: noch nicht da), liest die Lupe nach der Frist
/// erneut und zeigt dann das Vorschaubild (offline: kein Live-Bild).
#[test]
fn vorschaubild_nach_retry() {
    let dir = TempDir::new("lupe-r1-retry");
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.offline = true;
    r.volume_id = VolumeId(2);
    z.insert(2, r);
    let mut t = lupe_mit(
        3,
        Aufbau {
            zeilen: z,
            thumbs: Some(dir.join("thumbs.sqlite")),
            ..Aufbau::default()
        },
    );
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(3);
    assert!(t.quelle().is_none(), "noch kein Vorschaubild");
    let vorher = t.l.a().__loupe_thumb_requests().len();
    thumb_cache(&dir, &[(2, ThumbKind::Embedded, None)]);
    t.l.uhr.advance(1_100);
    t.l.warte("Vorschaubild nach erneutem Lesen", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.instant.as_ref().map(|i| i.source))
            == Some(InstantSource::Cache)
    });
    assert!(
        t.l.a().__loupe_thumb_requests().len() > vorher,
        "neu gelesen"
    );
}

// ----- Tasten (Task 8) -----

/// Einzeltasten der Lupe: Bewertung, Label, Markierung auf das gezeigte
/// Bild (mit Auto-Weiter), Pfeile blaettern, Enter/C/? tun nichts.
#[test]
fn lupe_tasten_bewerten_und_blaettern() {
    let mut t = lupe(4);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.l.fake.clear_calls();
    t.l.taste(Key::Num4, Modifiers::NONE);
    t.l.taste(Key::Num6, Modifiers::NONE);
    t.l.taste(Key::P, Modifiers::SHIFT);
    let metas: Vec<_> =
        t.l.fake
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::SetMeta(ids, p, _) => Some((ids, p)),
                _ => None,
            })
            .collect();
    assert_eq!(metas.len(), 3, "{metas:?}");
    assert!(metas.iter().all(|(ids, _)| ids == &vec![ImageId(2)]));
    assert_eq!(metas[0].1.rating, Some(4));
    assert_eq!(
        metas[1].1.color_label,
        Some(Some(lumen_core::library::meta::ColorLabel::Red))
    );
    assert_eq!(
        metas[2].1.flag,
        Some(lumen_core::library::meta::ImageFlag::Pick)
    );
    assert_eq!(t.aktuell(), Some(2), "ohne Auto-Weiter bleibt das Bild");
    // Pfeile blaettern, auch bei abgeschalteten Einzeltasten.
    t.l.taste(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(t.aktuell(), Some(3));
    t.l.app()
        .update_settings(|s| s.single_key_shortcuts = false);
    t.l.taste(Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(t.aktuell(), Some(2));
    t.l.fake.clear_calls();
    t.l.taste(Key::Num3, Modifiers::NONE);
    assert!(
        !t.l.fake
            .calls()
            .iter()
            .any(|c| matches!(c, Call::SetMeta(..))),
        "Einzeltaste aus"
    );
    t.l.app().update_settings(|s| s.single_key_shortcuts = true);
    // C und ? tun in der Lupe nichts; die Lupe bleibt offen. (Enter
    // loest wie im Web den fokussierten Knopf aus, hier `loupe-close`;
    // dass Enter selbst keinen Befehl hat, prueft `keys_library.rs`.)
    let vorher = t.l.a().dispatch_log().len();
    t.l.taste(Key::C, Modifiers::NONE);
    t.l.taste(Key::Questionmark, Modifiers::SHIFT);
    t.l.taste(Key::F1, Modifiers::NONE);
    let neu: Vec<&str> = t.l.a().dispatch_log()[vorher..].to_vec();
    assert!(neu.is_empty(), "{neu:?}");
    assert!(t.offen());
    assert!(!t.l.gibt(ids::HELP_DIALOG));
    // Auto-Weiter: die Taste bewertet und blaettert weiter.
    t.l.klick_id(ids::LOUPE_AUTO_ADVANCE);
    t.l.taste(Key::Num2, Modifiers::NONE);
    assert_eq!(t.aktuell(), Some(3));
}

/// Esc-Stapel in der Lupe (Builder-Ruling 17): erst der Zoom, dann die
/// Lupe, dann die Auswahl.
#[test]
fn esc_erst_zoom_dann_dialog() {
    let mut t = lupe(4);
    t.l.klick_kachel(1, Modifiers::COMMAND);
    t.l.klick_kachel(3, Modifiers::COMMAND);
    t.l.laufen(1);
    assert_eq!(t.l.a().library().selection().len(), 2);
    t.l.klick_id(&ids::image_loupe(ImageId(2)));
    t.l.laufen(2);
    t.antworte_edit(None);
    t.proxy(2);
    t.l.taste(Key::Z, Modifiers::NONE);
    assert!(
        t.l.a().loupe().is_some_and(|v| v.state.zoom.is_some()),
        "Z zoomt"
    );
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(t.offen(), "Esc verlaesst nur den Zoom");
    assert!(t.l.a().loupe().is_some_and(|v| v.state.zoom.is_none()));
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(!t.offen(), "zweites Esc schliesst die Lupe");
    assert_eq!(t.l.a().library().selection().len(), 2, "Auswahl bleibt");
    t.l.taste(Key::Escape, Modifiers::NONE);
    assert!(t.l.a().library().selection().is_empty(), "drittes Esc");
}

/// Enter auf einer Listenzeile oeffnet die Lupe; Esc gibt den Fokus an die
/// Zeile zurueck.
#[test]
fn enter_aus_liste_fokus_zurueck_zeile() {
    let mut t = lupe_mit(
        4,
        Aufbau {
            einstellungen: Box::new(|s| {
                s.library.view = lumen_core::library::view_prefs::LibraryView::List
            }),
            ..Aufbau::default()
        },
    );
    let zeile = ids::image_row(ImageId(3));
    let r = common::by_test_id(&t.l.h, &zeile).rect();
    t.l.klick_mit(pos2(r.min.x + 120.0, r.center().y), Modifiers::NONE, false);
    assert_eq!(t.l.fokus_id().as_deref(), Some(zeile.as_str()));
    t.l.taste(Key::Enter, Modifiers::NONE);
    t.l.laufen(1);
    assert_eq!(t.aktuell(), Some(3));
    t.l.taste(Key::Escape, Modifiers::NONE);
    t.l.laufen(2);
    assert!(!t.offen());
    assert_eq!(t.l.fokus_id().as_deref(), Some(zeile.as_str()));
}

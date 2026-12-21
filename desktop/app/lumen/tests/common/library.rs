//! Gemeinsamer Aufbau der Bibliotheks-kittests (Plan N6 Task 14): App mit
//! `FakeCatalog`, geoeffnetem Katalog, beantworteter Abfrage und
//! synthetischen Zeilen, die `bediene` auf jeden Seitenabruf liefert.
#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, Pos2, RawInput, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable, by};
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::render::FakeRenderer;
use lumen::render::fake::FakeHandle;
use lumen::settings::Settings;
use lumen_catalog::db::OpenInfo;
use lumen_catalog::query::QueryResult;
use lumen_catalog::schema::{HashState, ImageRow, MetaState, SidecarState};
use lumen_catalog::{CatalogEvent, FolderId, ImageId, VolumeId};
use lumen_core::library::meta::ImageMeta;
use lumen_core::library::sharpness::SharpnessState;

use super::fake_catalog::{Call, FakeCatalog};
use super::{by_test_id, query_by_test_id, step_with_hook};

pub type App = LumenApp<FakeRenderer>;

/// Synthetische Zeile: JPEG, Bewertung 0, Metadaten gelesen.
pub fn zeile(id: i64) -> ImageRow {
    ImageRow {
        id: ImageId(id),
        folder_id: FolderId(1),
        volume_id: VolumeId(1),
        path: PathBuf::from(format!("/fotos/b{id}.jpg")),
        file_name: format!("b{id}.jpg"),
        size: 1000,
        mtime_ns: 1,
        format: Some("jpeg".into()),
        compression: None,
        width: Some(400),
        height: Some(300),
        captured_at: None,
        sort_time: id,
        make: None,
        model: None,
        lens: None,
        focal_len: None,
        iso: None,
        f_number: None,
        exposure_time: None,
        meta: ImageMeta::default(),
        missing: false,
        offline: false,
        meta_state: MetaState::Done,
        hash_state: HashState::Done,
        sidecar_state: SidecarState::None,
        edit_hash: None,
        imported_at: 0,
        sharpness: SharpnessState::Unchecked,
    }
}

pub fn geoeffnet() -> CatalogEvent {
    CatalogEvent::Opened(OpenInfo {
        catalog_uuid: "u".into(),
        created: true,
        migrated_from: None,
        backup: None,
        was_unclean: false,
    })
}

/// Haken auf die Abhaengigkeiten vor `LumenApp::new`.
pub type DepsHook = Box<dyn FnOnce(&mut AppDeps<FakeRenderer>) + Send>;

/// Aufbau-Optionen.
pub struct Aufbau {
    pub groesse: egui::Vec2,
    pub ppp: f32,
    /// Vor dem Oeffnen auf die Einstellungen angewandt.
    pub einstellungen: Box<dyn FnOnce(&mut Settings)>,
    /// Besondere Zeilen (sonst `zeile(id)`).
    pub zeilen: HashMap<i64, ImageRow>,
    /// Cache-Datei fuer `thumbs_path` (echtes `thumbs.sqlite`).
    pub thumbs: Option<PathBuf>,
    /// Vor `LumenApp::new` auf die Abhaengigkeiten angewandt (Dialog,
    /// Dateimanager; Task 15).
    pub deps: DepsHook,
    /// N11: die App startet ohne Katalog (`deps.catalog = None` im Haken,
    /// z. B. `AwaitFolder`); kein `Opened`, keine Abfrage beantworten.
    pub ohne_katalog: bool,
}

impl Default for Aufbau {
    fn default() -> Self {
        Aufbau {
            groesse: vec2(1420.0, 760.0),
            ppp: 1.0,
            einstellungen: Box::new(|_| {}),
            zeilen: HashMap::new(),
            thumbs: None,
            deps: Box::new(|_| {}),
            ohne_katalog: false,
        }
    }
}

pub struct L {
    pub h: Harness<'static, App>,
    /// Griff auf den `FakeRenderer` der App (N6 Task 20).
    pub render: FakeHandle,
    pub fake: FakeCatalog,
    pub uhr: Arc<FakeClock>,
    pub zeilen: HashMap<i64, ImageRow>,
    /// Bis hierher sind die aufgezeichneten Aufrufe beantwortet.
    beantwortet: usize,
    /// `bediene` beantwortet Export-Zeilenabrufe (`u64::MAX`) nicht (der
    /// Test antwortet selbst, z. B. mit einem Fehler).
    pub export_zeilen_selbst: bool,
    /// (Uhrzeit, Zahl der `Query`-Aufrufe) nach jedem `spaeter`.
    protokoll: Vec<(u64, usize)>,
}

/// Bibliothek mit `n` Bildern (IDs 1..=n) in Standardgroesse.
pub fn bibliothek(n: i64) -> L {
    bibliothek_mit(n, Aufbau::default())
}

pub fn bibliothek_mit(n: i64, a: Aufbau) -> L {
    let ids: Vec<ImageId> = (1..=n).map(ImageId).collect();
    bibliothek_ids(ids, a)
}

pub fn bibliothek_ids(ids: Vec<ImageId>, a: Aufbau) -> L {
    let uhr = Arc::new(FakeClock::new(1_000));
    let fake = FakeCatalog::new();
    if let Some(p) = &a.thumbs {
        fake.set_thumbs_path(p.clone());
    }
    let mut port = Some(fake.port());
    let mut deps_hook = Some(a.deps);
    let uhr2 = Arc::clone(&uhr);
    let griff: Arc<std::sync::Mutex<Option<FakeHandle>>> = Arc::default();
    let griff2 = Arc::clone(&griff);
    let h = Harness::builder()
        .with_size(a.groesse)
        .with_pixels_per_point(a.ppp)
        // Doppelklick braucht < 0,3 s zwischen den Klicks.
        .with_step_dt(1.0 / 60.0)
        .build_eframe(move |cc| {
            let (r, handle) = FakeRenderer::new(&cc.egui_ctx);
            *griff2.lock().unwrap() = Some(handle);
            let mut deps = AppDeps::test(r, uhr2);
            deps.catalog = port.take();
            if let Some(f) = deps_hook.take() {
                f(&mut deps);
            }
            LumenApp::new(cc, deps)
        });
    let render = griff.lock().unwrap().take().expect("FakeRenderer angelegt");
    let mut l = L {
        h,
        render,
        fake,
        uhr,
        zeilen: a.zeilen,
        beantwortet: 0,
        export_zeilen_selbst: false,
        protokoll: Vec::new(),
    };
    l.h.step();
    let f = a.einstellungen;
    l.app().update_settings(f);
    if a.ohne_katalog {
        l.laufen(2);
        return l;
    }
    l.fake.push(geoeffnet());
    l.step();
    l.antworte_query(ids);
    l.laufen(4);
    l
}

impl L {
    pub fn app(&mut self) -> &mut App {
        self.h.state_mut()
    }

    pub fn a(&self) -> &App {
        self.h.state()
    }

    pub fn step(&mut self) {
        self.h.step();
    }

    /// Frames mit Antworten auf Seitenabrufe dazwischen.
    pub fn laufen(&mut self, n: usize) {
        for _ in 0..n {
            self.bediene();
            self.h.step();
        }
        self.bediene();
        self.h.step();
    }

    /// Jede neue `FetchRows`-Anfrage mit Zeilen beantworten.
    pub fn bediene(&mut self) {
        let calls = self.fake.calls();
        for c in &calls[self.beantwortet.min(calls.len())..] {
            if let Call::FetchRows(ids, generation) = c
                && !(self.export_zeilen_selbst && *generation == u64::MAX)
            {
                let rows = ids
                    .iter()
                    .map(|id| {
                        self.zeilen
                            .get(&id.0)
                            .cloned()
                            .unwrap_or_else(|| zeile(id.0))
                    })
                    .collect();
                self.fake.push(CatalogEvent::Rows {
                    generation: *generation,
                    rows,
                });
            }
        }
        self.beantwortet = calls.len();
    }

    /// Generation der letzten Abfrage.
    pub fn letzte_generation(&self) -> u64 {
        self.fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::Query(_, g) => Some(*g),
                _ => None,
            })
            .expect("keine Abfrage")
    }

    /// Antwort auf die letzte Abfrage.
    pub fn antworte_query(&mut self, ids: Vec<ImageId>) {
        let generation = self.letzte_generation();
        let n = ids.len();
        self.fake.push(CatalogEvent::QueryDone(QueryResult {
            generation,
            ids,
            filtered_total: n,
            source_total: n,
            hidden_last_import: 0,
        }));
        self.step();
    }

    pub fn schritt(&mut self, f: impl FnOnce(&mut RawInput)) {
        step_with_hook(&mut self.h, f);
    }

    /// Taste druecken und loslassen (ueber den `raw_input_hook`).
    pub fn taste(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.schritt(|i| {
                i.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                })
            });
        }
        self.laufen(1);
    }

    pub fn klick_mit(&mut self, p: Pos2, modifiers: Modifiers, doppelt: bool) {
        self.schritt(|i| i.events.push(Event::PointerMoved(p)));
        let runden = if doppelt { 2 } else { 1 };
        for _ in 0..runden {
            for gedrueckt in [true, false] {
                self.schritt(|i| {
                    i.events.push(Event::ModifiersChanged(modifiers));
                    i.events.push(Event::PointerButton {
                        pos: p,
                        button: egui::PointerButton::Primary,
                        pressed: gedrueckt,
                        modifiers,
                    })
                });
            }
        }
        self.schritt(|i| i.events.push(Event::ModifiersChanged(Modifiers::NONE)));
        self.laufen(1);
    }

    pub fn klick_id(&mut self, id: &str) {
        let p = by_test_id(&self.h, id).rect().center();
        self.klick_mit(p, Modifiers::NONE, false);
    }

    /// Klick auf die Bildflaeche einer Kachel (Mitte des Bildes).
    pub fn klick_kachel(&mut self, id: i64, modifiers: Modifiers) {
        let p = self.bildpunkt(id);
        self.klick_mit(p, modifiers, false);
    }

    pub fn doppelklick_kachel(&mut self, id: i64) {
        let p = self.bildpunkt(id);
        self.klick_mit(p, Modifiers::NONE, true);
    }

    /// Ein Punkt auf der Bildflaeche (oberes Drittel der Kachel, rechts der
    /// Checkbox).
    pub fn bildpunkt(&self, id: i64) -> Pos2 {
        let r = by_test_id(&self.h, &lumen::ui::ids::image_tile(ImageId(id))).rect();
        egui::pos2(r.center().x, r.min.y + r.height() * 0.35)
    }

    pub fn gibt(&self, id: &str) -> bool {
        query_by_test_id(&self.h, id).is_some()
    }

    pub fn text(&self, id: &str) -> String {
        let n = by_test_id(&self.h, id);
        let a = n.accesskit_node();
        a.label().or_else(|| a.value()).unwrap_or_default()
    }

    /// Wert (AccessKit `value`) des Knotens, z. B. Inhalt eines Textfelds.
    pub fn wert(&self, id: &str) -> String {
        by_test_id(&self.h, id)
            .accesskit_node()
            .value()
            .unwrap_or_default()
    }

    /// Namen bzw. Werte aller Knoten unter dem Knoten mit dieser Test-ID.
    pub fn texte_in(&self, id: &str) -> Vec<String> {
        by_test_id(&self.h, id)
            .query_all(by())
            .filter_map(|c| {
                let a = c.accesskit_node();
                a.label().or_else(|| a.value())
            })
            .collect()
    }

    /// Rechteck des Textknotens (Rolle Label) mit diesem Text unter `id`.
    pub fn text_rect(&self, id: &str, text: &str) -> egui::Rect {
        by_test_id(&self.h, id)
            .query_all(by())
            .find(|c| {
                let a = c.accesskit_node();
                a.role() == egui::accesskit::Role::Label
                    && a.label().or_else(|| a.value()).as_deref() == Some(text)
            })
            .unwrap_or_else(|| panic!("{text:?} nicht unter {id}"))
            .rect()
    }

    /// Test-ID des fokussierten Knotens.
    pub fn fokus_id(&self) -> Option<String> {
        self.h
            .query(by().predicate(|n| n.is_focused()))
            .and_then(|n| n.accesskit_node().author_id().map(str::to_owned))
    }

    /// Zahl der Knoten mit diesem Test-ID-Praefix.
    pub fn zaehle(&self, praefix: &str) -> usize {
        self.h
            .query_all(
                by().predicate(move |n| n.author_id().is_some_and(|a| a.starts_with(praefix))),
            )
            .count()
    }

    pub fn warte(&mut self, was: &str, mut ok: impl FnMut(&mut L) -> bool) {
        let bis = Instant::now() + Duration::from_secs(60);
        loop {
            self.laufen(0);
            if ok(self) {
                return;
            }
            assert!(Instant::now() < bis, "Zeit abgelaufen: {was}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Zeit vorstellen und einen Frame laufen lassen.
    pub fn spaeter(&mut self, ms: u64) {
        self.uhr.advance(ms);
        self.laufen(0);
        let n = self.fake.count(|c| matches!(c, Call::Query(..)));
        let t = self.uhr_ms();
        self.protokoll.push((t, n));
    }

    pub fn uhr_ms(&self) -> u64 {
        use lumen::clock::Clock as _;
        self.uhr.now()
    }

    /// Uhrzeit je `Query`-Aufruf (erster `spaeter`-Frame, nach dem er
    /// gezaehlt war).
    pub fn query_zeiten(&self) -> Vec<u64> {
        let n = self.fake.count(|c| matches!(c, Call::Query(..)));
        (0..n)
            .filter_map(|i| self.protokoll.iter().find(|(_, k)| *k > i).map(|(t, _)| *t))
            .collect()
    }
}

/// Echtes `thumbs.sqlite` mit einer 400er je Eintrag (ID, Art, Edit-Hash).
pub fn thumb_cache(
    dir: &super::TempDir,
    eintraege: &[(i64, lumen_catalog::ThumbKind, Option<[u8; 32]>)],
) -> PathBuf {
    let db = dir.join("thumbs.sqlite");
    let c = lumen_catalog::ThumbCache::open(&db, "u");
    let px = lumen_raw::ThumbPixels {
        w: 800,
        h: 600,
        rgba: (0..800u32 * 600)
            .flat_map(|i| [(i % 251) as u8, 200, 40, 255])
            .collect(),
        from_embedded: true,
    };
    let (w, h, jpeg) = lumen_catalog::thumbs::encode_thumb(&px, 400);
    for (id, kind, edit) in eintraege {
        c.put_400(ImageId(*id), *kind, [1; 32], *edit, w, h, jpeg.clone())
            .unwrap();
    }
    db
}

// ----- Task 15: Leisten und Zustaende -----

impl L {
    /// Letzte Abfrage (Quelle, Filter, Sticky).
    pub fn letzte_query(&self) -> lumen_catalog::query::LibraryQuery {
        self.fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::Query(q, _) => Some(q.clone()),
                _ => None,
            })
            .expect("keine Abfrage")
    }

    pub fn zahl_queries(&self) -> usize {
        self.fake.count(|c| matches!(c, Call::Query(..)))
    }

    /// Rechtecke aller Knoten mit diesem Namen (ohne Auswahlfelder).
    fn rects_mit_text(&self, text: &str) -> Vec<egui::Rect> {
        let t = text.to_owned();
        self.h
            .query_all(by().predicate(move |n| {
                n.label().or_else(|| n.value()).as_deref() == Some(t.as_str())
                    && n.role() != egui::accesskit::Role::ComboBox
            }))
            .map(|n| n.rect())
            .collect()
    }

    /// Auswahlfeld oeffnen und die Option waehlen, die das Oeffnen neu
    /// gebracht hat (gleichnamige Knoepfe der Kacheln bleiben aussen vor).
    pub fn waehle(&mut self, feld: &str, option: &str) {
        let vorher = self.rects_mit_text(option);
        self.klick_id(feld);
        self.laufen(1);
        let neu: Vec<egui::Rect> = self
            .rects_mit_text(option)
            .into_iter()
            .filter(|r| !vorher.contains(r))
            .collect();
        assert_eq!(
            neu.len(),
            1,
            "Option {option:?} in {feld} nicht eindeutig: {neu:?}"
        );
        self.klick_mit(neu[0].center(), Modifiers::NONE, false);
    }

    /// Wert bzw. Text des Auswahlfelds.
    pub fn feld_text(&self, feld: &str) -> String {
        let n = by_test_id(&self.h, feld);
        let a = n.accesskit_node();
        a.value().unwrap_or_default()
    }

    /// `aria-pressed` eines Knopfs.
    pub fn gedrueckt(&self, id: &str) -> bool {
        by_test_id(&self.h, id).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    }

    pub fn ansage(&self) -> String {
        self.text(lumen::ui::ids::LIBRARY_ANNOUNCE)
    }

    /// Ist der Knopf aus?
    pub fn aus(&self, id: &str) -> bool {
        by_test_id(&self.h, id).accesskit_node().is_disabled()
    }
}

/// Ordnerknoten fuer `CatalogEvent::Folders`.
pub fn ordner(
    id: i64,
    parent: Option<i64>,
    name: &str,
    n: usize,
    offline: bool,
) -> lumen_catalog::FolderNode {
    lumen_catalog::FolderNode {
        id: FolderId(id),
        parent: parent.map(FolderId),
        volume_id: VolumeId(1),
        rel_path: name.to_owned(),
        abs_path: PathBuf::from(format!("/fotos/{name}")),
        name: name.to_owned(),
        count_recursive: n,
        is_root: parent.is_none(),
        offline,
    }
}

impl L {
    /// Gibt es einen Knoten mit genau diesem Namen?
    pub fn hat_text(&self, t: &str) -> bool {
        self.h.query_all_by_label(t).next().is_some()
    }
}

// ----- Editor mit echten Bildern (N7 Task 12) -----

/// Kleines echtes JPEG (40 x 30, Verlauf).
pub fn jpeg(path: &std::path::Path) {
    let img = image::RgbImage::from_fn(40, 30, |x, y| {
        image::Rgb([(x * 6) as u8, (y * 8) as u8, ((x + y) * 3) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

/// Bibliothek mit `n` echten JPEGs `b<id>.jpg` in `dir`; `f` passt jede
/// Zeile an.
pub fn echte_bibliothek(dir: &super::TempDir, n: i64, f: impl Fn(&mut ImageRow)) -> L {
    echte_bibliothek_mit(dir, n, f, Box::new(|_| {}))
}

/// Wie `echte_bibliothek`, mit Haken auf die Abhaengigkeiten (z. B.
/// Dateidialog, N7 Task 13).
pub fn echte_bibliothek_mit(
    dir: &super::TempDir,
    n: i64,
    f: impl Fn(&mut ImageRow),
    deps: DepsHook,
) -> L {
    let zeilen: HashMap<i64, ImageRow> = (1..=n)
        .map(|id| {
            let mut r = zeile(id);
            r.path = dir.join(format!("b{id}.jpg"));
            jpeg(&r.path);
            f(&mut r);
            (id, r)
        })
        .collect();
    bibliothek_ids(
        (1..=n).map(ImageId).collect(),
        Aufbau {
            zeilen,
            deps,
            ..Aufbau::default()
        },
    )
}

impl L {
    /// Bild `id` im Editor oeffnen (Katalog ohne Stand) und warten, bis es
    /// bearbeitbar ist.
    pub fn oeffne_editor(&mut self, id: i64) {
        self.oeffne_editor_bis(id, lumen::session::Stage::Editable);
    }

    /// Wie `oeffne_editor`, wartet aber nur bis zur Stufe `stufe` (z. B.
    /// `Preview` mit angehaltenem Decoder).
    pub fn oeffne_editor_bis(&mut self, id: i64, stufe: lumen::session::Stage) {
        self.app().open_catalog_image(ImageId(id));
        self.laufen(1);
        let req = self
            .fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::LoadEdit(i, r) if *i == ImageId(id) => Some(*r),
                _ => None,
            })
            .expect("kein load_edit");
        self.fake.push(CatalogEvent::Edit {
            req,
            id: ImageId(id),
            state: None,
            revision: 0,
            sidecar: None,
        });
        self.laufen(1);
        self.warte(&format!("Bild {id} {stufe:?}"), |l| {
            l.a().session().and_then(|s| s.image_id) == Some(ImageId(id)) && l.a().stage() == stufe
        });
    }

    /// Letzte `list_presets`-Anfrage beantworten.
    pub fn antworte_presets(&mut self, presets: Vec<lumen_catalog::PresetRow>) {
        let req = self
            .fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::ListPresets(r) => Some(*r),
                _ => None,
            })
            .expect("keine Preset-Abfrage");
        self.fake.push(CatalogEvent::PresetsListed { req, presets });
        self.laufen(2);
    }

    /// Preset-Dialog per `P` oeffnen (leere Liste) und das Namensfeld
    /// `preset-save-name` fokussieren (echtes Textfeld, Task 12).
    pub fn preset_namensfeld(&mut self) {
        self.taste(Key::P, Modifiers::NONE);
        self.antworte_presets(Vec::new());
        self.klick_id(lumen::ui::ids::PRESET_SAVE_NAME);
        assert_eq!(
            self.fokus_id().as_deref(),
            Some(lumen::ui::ids::PRESET_SAVE_NAME)
        );
        assert!(self.h.ctx.text_edit_focused(), "Namensfeld fokussiert");
    }
}

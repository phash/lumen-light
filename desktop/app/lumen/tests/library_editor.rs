//! Bibliothek ↔ Editor (Plan N6 Task 16, Spec „Bibliothek ↔ Editor“,
//! „Begleitdatei `.lumen` und Katalog“): Oeffnen per `ImageId`, Startzustand
//! aus dem Katalog, Blaettern ueber die Ergebnisliste, Autosave zuerst in den
//! Katalog. `FakeCatalog` + `FakeRenderer`; Lesen und Schreiben der
//! Begleitdateien laufen echt auf `lumen-io`.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::TempDir;
use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek, bibliothek_ids, bibliothek_mit, thumb_cache, zeile};
use egui::{Key, Modifiers};
use lumen::catalog_bridge::CatalogPort;
use lumen::folder::NavDir;
use lumen::session::{BannerKind, Stage};
use lumen::strings;
use lumen::ui::ids;
use lumen::view::View as MainView;
use lumen_catalog::events::StoredSidecar;
use lumen_catalog::schema::ImageRow;
use lumen_catalog::{
    CatalogEvent, EditVersion, ImageId, ThumbKind, VolumeId, VolumeKind, VolumeStatus,
};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::edit_state::ImageEditState;
use lumen_core::editor::keys::cmd;
use lumen_core::library::filter::ImageSort;
use lumen_raw::OpenOptions;
use lumen_sidecar::{Fingerprint, ImageRef, SidecarFile, beside_path, to_bytes};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

// ----- Helfer -----

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(40, 30, |x, y| {
        image::Rgb([(x * 6) as u8, (y * 8) as u8, ((x + y) * 3) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

/// Zeilen mit echten JPEGs in `dir` (`b<id>.jpg`).
fn echte_zeilen(dir: &Path, ids: &[i64]) -> HashMap<i64, ImageRow> {
    ids.iter()
        .map(|&id| {
            let mut r = zeile(id);
            r.path = dir.join(format!("b{id}.jpg"));
            jpeg(&r.path);
            (id, r)
        })
        .collect()
}

fn stand(e: f64) -> ImageEditState {
    let mut adj = serde_json::to_value(lumen_core::adjustments::Adjustments::new_image()).unwrap();
    adj["exposure"] = json!(e);
    serde_json::from_value(json!({ "adjustments": adj })).unwrap()
}

fn fingerabdruck(p: &Path) -> Fingerprint {
    Fingerprint(Sha256::digest(std::fs::read(p).unwrap()).into())
}

/// Passende Begleitdatei (Groesse und Fingerabdruck) neben `foto`.
fn passende_begleitdatei(foto: &Path, e: f64) {
    let size = std::fs::metadata(foto).unwrap().len();
    let file = SidecarFile {
        writer: "Lumen Test".into(),
        saved_at: "2026-11-30T10:00:00.000Z".into(),
        image: ImageRef::for_photo(foto, size, fingerabdruck(foto), None),
        edit_state: stand(e),
    };
    std::fs::write(beside_path(foto), to_bytes(&file)).unwrap();
}

fn gelesen(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

fn belichtung_in(p: &Path) -> f64 {
    gelesen(p)["editState"]["adjustments"]["exposure"]
        .as_f64()
        .unwrap()
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn vol(
    id: i64,
    label: Option<&str>,
    online: bool,
    kind: VolumeKind,
    is_card: bool,
    mount: &Path,
) -> VolumeStatus {
    VolumeStatus {
        id: VolumeId(id),
        label: label.map(str::to_owned),
        online,
        mount_path: mount.to_path_buf(),
        kind,
        is_card,
    }
}

fn volumes(l: &mut L, v: Vec<VolumeStatus>) {
    l.fake.push(CatalogEvent::Volumes(v));
    l.laufen(1);
}

/// Katalog-ID des offenen Bildes.
fn offen(l: &L) -> Option<i64> {
    l.a().session().and_then(|s| s.image_id).map(|i| i.0)
}

fn lade_aufrufe(l: &L, id: i64) -> usize {
    l.fake
        .count(|c| matches!(c, Call::LoadEdit(i, _) if *i == ImageId(id)))
}

/// Letztes `load_edit(id)` beantworten.
fn antworte_edit(l: &mut L, id: i64, state: Option<ImageEditState>, revision: i64) {
    antworte_edit_sig(l, id, state, revision, None);
}

/// Wie `antworte_edit`, mit gemerkter Begleitdatei-Signatur.
fn antworte_edit_sig(
    l: &mut L,
    id: i64,
    state: Option<ImageEditState>,
    revision: i64,
    sidecar: Option<StoredSidecar>,
) {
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
        sidecar,
    });
    l.laufen(1);
}

/// Signatur der Datei `p`, wie der Katalog sie nach dem Schreiben merkt.
fn signatur_von(p: &Path) -> StoredSidecar {
    let b = std::fs::read(p).unwrap();
    StoredSidecar {
        saved_at: Some("2026-11-30T10:00:00.000Z".into()),
        len: b.len() as u64,
        mtime_ns: None,
        sha256: Sha256::digest(&b).into(),
    }
}

/// Bild `id` offen und bearbeitbar.
fn warte_offen(l: &mut L, id: i64) {
    l.warte(&format!("Bild {id} bearbeitbar"), |l| {
        offen(l) == Some(id) && l.a().stage() == Stage::Editable
    });
}

fn warte_fingerabdruck(l: &mut L) {
    l.warte("Fingerabdruck", |l| {
        l.a().session().is_some_and(|s| s.fingerprint.is_some())
    });
}

fn oeffnen_und_bearbeitbar(l: &mut L, id: i64, state: Option<ImageEditState>) {
    l.app().open_catalog_image(ImageId(id));
    l.laufen(1);
    antworte_edit(l, id, state, 0);
    warte_offen(l, id);
}

fn zurueck(l: &mut L) {
    l.app().dispatch(cmd::VIEW_LIBRARY);
    l.laufen(2);
    assert_eq!(l.a().view(), MainView::Library);
}

fn belichtung(l: &L) -> f64 {
    l.a().state().adjustments.exposure
}

#[cfg(unix)]
fn ist_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

// ----- Oeffnen -----

/// N6 „Oeffnen per E, Enter, Doppelklick, Knopf“ -> N7 Task 8: Editor per
/// Knopf und E; Enter (und Doppelklick, `tests/loupe.rs`) oeffnet die Lupe,
/// aus der E den Editor oeffnet.
#[test]
fn oeffnen_per_e_knopf_enter_lupe() {
    let mut l = bibliothek(12);
    let pruefe = |l: &L, id: i64| {
        assert_eq!(l.a().view(), MainView::Editor, "Bild {id}");
        assert_eq!(offen(l), Some(id));
        assert_eq!(
            l.a().session().unwrap().path,
            // `open_path` macht Pfade absolut (`cli::absolute`): unter
            // Windows wird `/fotos` zu `C:\fotos` (Task 22, Windows-VM).
            lumen::cli::absolute(PathBuf::from(format!("/fotos/b{id}.jpg")))
        );
        assert_eq!(lade_aufrufe(l, id), 1, "load_edit({id})");
    };
    l.klick_id(&ids::image_edit(ImageId(2)));
    pruefe(&l, 2);
    zurueck(&mut l);
    l.klick_kachel(3, Modifiers::NONE);
    l.taste(Key::E, Modifiers::NONE);
    pruefe(&l, 3);
    zurueck(&mut l);
    // Enter oeffnet die Lupe, nicht den Editor; E in der Lupe dann den
    // Editor mit dem gezeigten Bild.
    l.klick_kachel(4, Modifiers::NONE);
    l.taste(Key::Enter, Modifiers::NONE);
    assert_eq!(l.a().view(), MainView::Library);
    assert_eq!(l.a().loupe().map(|v| v.state.current), Some(4));
    assert_eq!(lade_aufrufe(&l, 4), 0, "Enter oeffnet keinen Editor");
    l.taste(Key::E, Modifiers::NONE);
    l.laufen(2);
    assert!(!l.a().loupe_is_open(), "Lupe zu");
    pruefe(&l, 4);
    zurueck(&mut l);
    l.klick_id(&ids::image_edit(ImageId(5)));
    pruefe(&l, 5);
}

#[test]
fn offline_banner_kein_wechsel() {
    let mut z = HashMap::new();
    let mut r = zeile(3);
    r.offline = true;
    r.volume_id = VolumeId(2);
    z.insert(3, r);
    let mut r = zeile(4);
    r.missing = true;
    z.insert(4, r);
    let mut l = bibliothek_mit(
        6,
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    volumes(
        &mut l,
        vec![
            vol(1, None, true, VolumeKind::Fixed, false, Path::new("/fotos")),
            vol(
                2,
                Some("T7"),
                false,
                VolumeKind::Removable,
                false,
                Path::new("/run/media/m/T7"),
            ),
        ],
    );
    l.klick_id(&ids::image_edit(ImageId(3)));
    assert_eq!(l.a().view(), MainView::Library);
    assert_eq!(
        l.text(ids::LIBRARY_BANNER),
        "Das Laufwerk „T7“ ist nicht verbunden."
    );
    assert_eq!(lade_aufrufe(&l, 3), 0);
    assert!(l.a().session().is_none());
    l.klick_id(&ids::image_edit(ImageId(4)));
    assert_eq!(l.a().view(), MainView::Library);
    assert_eq!(l.text(ids::LIBRARY_BANNER), strings::FILE_MISSING);
    assert_eq!(l.text(ids::LIBRARY_BANNER), "Die Datei fehlt.");
    assert_eq!(lade_aufrufe(&l, 4), 0);
    assert!(l.a().session().is_none());
    // Ein verfuegbares Bild oeffnet und nimmt den Hinweis weg.
    l.klick_id(&ids::image_edit(ImageId(1)));
    assert_eq!(l.a().view(), MainView::Editor);
    assert!(l.a().library_notice().is_none());
}

#[test]
fn startzustand_aus_katalog() {
    let d = TempDir::new("t16-start");
    let z = echte_zeilen(d.path(), &[1, 2, 3]);
    let (p1, p2) = (z[&1].path.clone(), z[&2].path.clone());
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2), ImageId(3)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    // Zeile im Katalog: ihr Stand, auch gegen eine passende Begleitdatei,
    // deren Signatur der Katalog gemerkt hat (keine Fremdaenderung, kein
    // Banner).
    passende_begleitdatei(&p1, 0.3);
    let sig1 = signatur_von(&beside_path(&p1));
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    l.warte("Proxy und Begleitdatei", |l| {
        l.a()
            .session()
            .is_some_and(|s| s.proxy_installed && s.sidecar.is_some())
    });
    l.laufen(3);
    assert_ne!(
        l.a().stage(),
        Stage::Editable,
        "ohne Antwort auf load_edit nicht bearbeitbar"
    );
    antworte_edit_sig(&mut l, 1, Some(stand(0.8)), 3, Some(sig1));
    warte_offen(&mut l, 1);
    assert_eq!(belichtung(&l), 0.8);
    assert!(l.a().banner(BannerKind::Sidecar).is_none());
    // Ohne Zeile: Begleitdatei wie in N3.
    passende_begleitdatei(&p2, 0.3);
    oeffnen_und_bearbeitbar(&mut l, 2, None);
    assert_eq!(belichtung(&l), 0.3);
    // Ohne Zeile und ohne Begleitdatei: Standard.
    oeffnen_und_bearbeitbar(&mut l, 3, None);
    assert_eq!(belichtung(&l), 0.0);
}

/// Review Task 16 (Spec „Externe Aenderung … Oeffnen im Editor“): die
/// Begleitdatei hat eine andere Signatur als die gemerkte → N3-Konflikt:
/// die Sitzung (Katalog-Stand) gewinnt, Banner mit „Fremde Version
/// übernehmen“, das den Stand der Datei anwendet.
#[test]
fn startzustand_katalog_fremde_begleitdatei_konflikt() {
    let d = TempDir::new("t16-fremd");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let (p1, p2) = (z[&1].path.clone(), z[&2].path.clone());
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    // Katalog merkte die Signatur eines frueheren Stands (0.5); die Datei
    // wurde seitdem fremd auf 0.3 geaendert.
    passende_begleitdatei(&p1, 0.5);
    let alt = signatur_von(&beside_path(&p1));
    passende_begleitdatei(&p1, 0.3);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    l.warte("Begleitdatei gelesen", |l| {
        l.a().session().is_some_and(|s| s.sidecar.is_some())
    });
    antworte_edit_sig(&mut l, 1, Some(stand(0.8)), 3, Some(alt));
    warte_offen(&mut l, 1);
    l.laufen(2);
    assert_eq!(belichtung(&l), 0.8, "Sitzung (Katalog) gewinnt");
    let b = l.a().banner(BannerKind::Sidecar).expect("Konflikt-Banner");
    assert_eq!(b.text, strings::SIDECAR_CHANGED_KEPT);
    assert!(
        b.actions
            .iter()
            .any(|a| a.test_id == ids::SIDECAR_TAKE_FOREIGN),
        "„Fremde Version übernehmen“ fehlt"
    );
    l.klick_id(ids::SIDECAR_TAKE_FOREIGN);
    l.laufen(2);
    assert_eq!(belichtung(&l), 0.3, "fremde Version uebernommen");
    assert!(l.a().banner(BannerKind::Sidecar).is_none());

    // Zeile ohne gemerkte Signatur (nie geschrieben) gegen eine Datei mit
    // anderem Stand: ebenfalls Konflikt.
    passende_begleitdatei(&p2, 0.2);
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    l.warte("Begleitdatei 2 gelesen", |l| {
        l.a()
            .session()
            .is_some_and(|s| s.image_id == Some(ImageId(2)) && s.sidecar.is_some())
    });
    antworte_edit_sig(&mut l, 2, Some(stand(0.9)), 1, None);
    warte_offen(&mut l, 2);
    l.laufen(2);
    assert_eq!(belichtung(&l), 0.9);
    assert!(l.a().banner(BannerKind::Sidecar).is_some());
}

// ----- Blaettern -----

#[test]
fn blaettern_folgt_liste() {
    let ids: Vec<ImageId> = [5, 2, 9, 1].into_iter().map(ImageId).collect();
    let mut l = bibliothek_ids(
        ids,
        Aufbau {
            einstellungen: Box::new(|s| {
                s.library.filter.min_rating = 2;
                s.library.filter.sort = ImageSort::RatingDesc;
            }),
            ..Aufbau::default()
        },
    );
    let q = l.letzte_query();
    assert_eq!(q.filter.sort, ImageSort::RatingDesc);
    assert!(q.filter.is_active());
    l.app().open_catalog_image(ImageId(5));
    l.laufen(1);
    assert_eq!(offen(&l), Some(5));
    assert!(l.a().position_text().ends_with("1 von 4"));
    for soll in [2, 9, 1] {
        l.app().navigate(NavDir::Next, false);
        l.laufen(1);
        assert_eq!(offen(&l), Some(soll), "weiter");
        assert_eq!(l.a().view(), MainView::Editor);
    }
    assert!(l.a().position_text().ends_with("4 von 4"));
    for soll in [9, 2, 5] {
        l.app().navigate(NavDir::Prev, false);
        l.laufen(1);
        assert_eq!(offen(&l), Some(soll), "zurueck");
    }
}

#[test]
fn blaettern_ueberspringt_fehlende_und_offline_mit_ansage() {
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.missing = true;
    z.insert(2, r);
    let mut r = zeile(3);
    r.volume_id = VolumeId(2);
    z.insert(3, r);
    let mut r = zeile(5);
    r.missing = true;
    z.insert(5, r);
    let mut l = bibliothek_mit(
        5,
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    volumes(
        &mut l,
        vec![
            vol(1, None, true, VolumeKind::Fixed, false, Path::new("/fotos")),
            vol(
                2,
                Some("T7"),
                false,
                VolumeKind::Removable,
                false,
                Path::new("/mnt/t7"),
            ),
        ],
    );
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    l.app().navigate(NavDir::Next, false);
    l.laufen(1);
    assert_eq!(offen(&l), Some(4));
    assert_eq!(
        l.a().announcement(),
        "2 nicht verfügbare Bilder übersprungen."
    );
    // In dieser Richtung nur noch Fehlendes: stehen bleiben.
    let g = l.a().generation();
    l.app().navigate(NavDir::Next, false);
    l.laufen(1);
    assert_eq!(offen(&l), Some(4));
    assert_eq!(l.a().generation(), g);
    l.app().navigate(NavDir::Prev, false);
    l.laufen(1);
    assert_eq!(offen(&l), Some(1));
    assert_eq!(
        l.a().announcement(),
        "2 nicht verfügbare Bilder übersprungen."
    );
}

#[test]
fn blaettern_ende_bleibt_stehen() {
    let mut l = bibliothek(3);
    l.app().open_catalog_image(ImageId(3));
    l.laufen(1);
    let g = l.a().generation();
    l.app().navigate(NavDir::Next, false);
    l.laufen(1);
    assert_eq!(offen(&l), Some(3));
    assert_eq!(l.a().generation(), g, "kein Umbruch am Ende");
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    let g = l.a().generation();
    l.app().navigate(NavDir::Prev, false);
    l.laufen(1);
    assert_eq!(offen(&l), Some(1));
    assert_eq!(l.a().generation(), g, "kein Umbruch am Anfang");
}

#[test]
fn zurueck_fokussiert_kachel() {
    let mut l = bibliothek(200);
    assert_eq!(l.a().library().scroll_offset(), 0.0);
    l.app().open_catalog_image(ImageId(150));
    l.laufen(1);
    assert_eq!(l.a().view(), MainView::Editor);
    assert_eq!(offen(&l), Some(150));
    l.taste(Key::G, Modifiers::NONE);
    assert_eq!(l.a().view(), MainView::Library);
    l.laufen(4);
    assert_eq!(l.a().library().active(), Some(ImageId(150)));
    let kachel = ids::image_tile(ImageId(150));
    assert_eq!(l.fokus_id().as_deref(), Some(kachel.as_str()));
    let r = common::by_test_id(&l.h, &kachel).rect();
    let raster = common::by_test_id(&l.h, ids::IMAGE_GRID).rect();
    assert!(
        r.min.y >= raster.min.y - 0.5 && r.max.y <= raster.max.y + 0.5,
        "Kachel {r:?} im sichtbaren Raster {raster:?}"
    );
}

// ----- Autosave zuerst in den Katalog -----

#[test]
fn autosave_katalog_vor_datei() {
    let d = TempDir::new("t16-autosave");
    let z = echte_zeilen(d.path(), &[1]);
    let foto = z[&1].path.clone();
    let neben = beside_path(&foto);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    let folge: Arc<Mutex<Vec<(&'static str, bool)>>> = Arc::default();
    let (f2, n2) = (Arc::clone(&folge), neben.clone());
    l.fake.set_probe(Arc::new(move |c| {
        let name = match c {
            Call::UpsertEdit(..) => "upsert_edit",
            Call::SidecarWritten(_) => "sidecar_written",
            _ => return,
        };
        f2.lock().unwrap().push((name, n2.exists()));
    }));
    oeffnen_und_bearbeitbar(&mut l, 1, None);
    warte_fingerabdruck(&mut l);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    l.laufen(1);
    l.uhr.advance(1_300);
    l.warte("sidecar_written", |l| {
        l.fake.count(|c| *c == Call::SidecarWritten(ImageId(1))) == 1
    });
    assert_eq!(
        *folge.lock().unwrap(),
        vec![("upsert_edit", false), ("sidecar_written", true)],
        "erst der Katalog, dann die Datei"
    );
    assert_eq!(belichtung_in(&neben), 0.5);
    // Ohne Zeile (Revision 0): erwartete Revision `None` (N7 Task 10).
    assert_eq!(
        l.fake
            .count(|c| matches!(c, Call::UpsertEdit(ImageId(1), None, _))),
        1
    );
    // Die Datei war vor dem Schreiben als eigenes Schreiben angemeldet.
    let b = std::fs::read(&neben).unwrap();
    let sha: [u8; 32] = Sha256::digest(&b).into();
    assert!(
        l.fake
            .own_writes()
            .is_own(&neben, b.len() as u64, sha, unix_ms()),
        "eigenes Schreiben angemeldet"
    );
    assert_eq!(l.fake.count(|c| matches!(c, Call::SidecarFailed(_))), 0);
}

/// (erwartete Revision, req) des letzten `upsert_edit`.
fn letztes_upsert(l: &L) -> (Option<i64>, u64) {
    l.fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::UpsertEdit(_, e, r) => Some((*e, *r)),
            _ => None,
        })
        .expect("kein upsert_edit")
}

fn revision_offen(l: &L) -> i64 {
    l.a().session().map_or(-1, |s| s.edit_revision)
}

/// Katalog-Bild 1 mit Revision 3 offen, `upsert_edit` blockiert (der Test
/// antwortet). Liefert den Pfad der Begleitdatei.
fn offen_rev3_blockiert(l: &mut L) {
    l.fake.set_auto_edit_answer(false);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(l, 1, Some(stand(0.1)), 3);
    warte_offen(l, 1);
    warte_fingerabdruck(l);
    assert_eq!(revision_offen(l), 3);
}

/// Belichtung setzen, Autosave faellig machen, warten bis die Datei sie
/// enthaelt.
fn speichern_bis_datei(l: &mut L, neben: &Path, e: f64) {
    l.app().set_adjustment(AdjustmentKey::Exposure, e);
    l.laufen(1);
    l.uhr.advance(1_300);
    let n = neben.to_path_buf();
    l.warte("Datei geschrieben", move |_| {
        n.exists() && belichtung_in(&n) == e
    });
    l.laufen(2);
}

fn upserts(l: &L) -> usize {
    l.fake.count(|c| matches!(c, Call::UpsertEdit(..)))
}

fn stempel(l: &L) -> usize {
    l.fake.count(|c| *c == Call::SidecarWritten(ImageId(1)))
}

/// N7 Task 10 (Fix 1): Writer blockiert, mehrere Autosaves hintereinander.
/// Hoechstens ein `upsert_edit` je Bild unterwegs; der juengste Stand geht
/// nach `EditStored` mit dessen Revision raus, kein Konflikt; gestempelt
/// wird nur die Datei eines gespeicherten Standes.
#[test]
fn zwei_autosaves_vor_editstored_ohne_konflikt() {
    let d = TempDir::new("t10-zwei");
    let z = echte_zeilen(d.path(), &[1]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    offen_rev3_blockiert(&mut l);

    speichern_bis_datei(&mut l, &neben, 0.5);
    assert_eq!(upserts(&l), 1);
    let (erwartet, req1) = letztes_upsert(&l);
    assert_eq!(erwartet, Some(3));
    assert_eq!(stempel(&l), 0, "vor EditStored nie gestempelt");
    // Zwei weitere Staende, die Dateien gehen sofort raus, der Katalog
    // wartet; der juengste gewinnt.
    speichern_bis_datei(&mut l, &neben, 0.7);
    speichern_bis_datei(&mut l, &neben, 0.9);
    assert_eq!(upserts(&l), 1, "{:?}", l.fake.calls());

    l.fake.push(CatalogEvent::EditStored {
        req: req1,
        id: ImageId(1),
        revision: 4,
        edit_hash: [0; 32],
    });
    l.laufen(2);
    assert_eq!(upserts(&l), 2);
    let (erwartet, req2) = letztes_upsert(&l);
    assert_eq!(erwartet, Some(4));
    let letzter = l.fake.upserted().pop().unwrap();
    assert_eq!(letzter.state.adjustments.exposure, 0.9, "juengster Stand");
    assert_eq!(revision_offen(&l), 4);
    assert_eq!(stempel(&l), 0, "Datei von Stand 1 ist ueberschrieben");

    l.fake.push(CatalogEvent::EditStored {
        req: req2,
        id: ImageId(1),
        revision: 5,
        edit_hash: [0; 32],
    });
    l.laufen(2);
    assert_eq!(revision_offen(&l), 5);
    assert_eq!(stempel(&l), 1);
    // Ruling 10: gestempelt mit der Revision der Bestaetigung und dem Hash
    // des geschriebenen Stands (Abschluss-Review R2 catalog 1).
    assert_eq!(
        l.fake.written_versions(),
        vec![(ImageId(1), EditVersion::of(5, &letzter.state))]
    );
    assert_eq!(l.a().edit_counters().conflicts, 0);
    assert_eq!(upserts(&l), 2);
}

/// N7 Task 10 (Fix 1): Beenden (`exit_sync`) wartet mit der Frist des
/// Beendens auf die Antwort des Katalogs und schickt danach den juengsten
/// Stand mit der neuen Revision.
#[test]
fn beenden_wartet_auf_upsert_antwort() {
    let d = TempDir::new("t10-beenden");
    let z = echte_zeilen(d.path(), &[1]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    offen_rev3_blockiert(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    let (_, req1) = letztes_upsert(&l);
    // Neuer Stand, noch nicht faellig; die Antwort auf das erste
    // `upsert_edit` liegt bereit, wenn das Beenden beginnt.
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    l.laufen(1);
    l.fake.push(CatalogEvent::EditStored {
        req: req1,
        id: ImageId(1),
        revision: 4,
        edit_hash: [0; 32],
    });
    let start = std::time::Instant::now();
    let fehler = l.app().exit_sync();
    assert!(fehler.is_empty(), "{fehler:?}");
    assert_eq!(belichtung_in(&neben), 0.7);
    assert_eq!(upserts(&l), 2, "{:?}", l.fake.calls());
    let (erwartet, _) = letztes_upsert(&l);
    assert_eq!(erwartet, Some(4));
    assert_eq!(l.a().edit_counters().conflicts, 0);
    // Ohne zweite Antwort endet das Warten an der Frist (3 s).
    assert!(start.elapsed() >= std::time::Duration::from_millis(2_900));
}

fn jetzt_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// N7 Task 10 Fix-Runde 2 (N1): ein Writer-Fehler (`EditFailed`) gibt die
/// Spur frei, stempelt nicht und haelt den juengsten Stand fuer den
/// naechsten Ausloeser (Fokus zurueck); der naechste Stand geht sofort
/// raus, Beenden wartet nicht auf eine Antwort, die nie kommt.
#[test]
fn upsert_fehler_gibt_spur_frei() {
    let d = TempDir::new("t10-fehler");
    let z = echte_zeilen(d.path(), &[1]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    l.fake.set_fail_edits(true);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(0.1)), 3);
    warte_offen(&mut l, 1);
    warte_fingerabdruck(&mut l);

    speichern_bis_datei(&mut l, &neben, 0.5);
    assert_eq!(upserts(&l), 1);
    assert_eq!(l.a().edit_counters().failures, 1);
    assert_eq!(stempel(&l), 0);

    // Naechster Stand: sofort, mit unveraenderter Revision.
    l.fake.set_fail_edits(false);
    speichern_bis_datei(&mut l, &neben, 0.7);
    assert_eq!(upserts(&l), 2, "{:?}", l.fake.calls());
    let u = l.fake.upserted();
    assert_eq!(u[1].expected, Some(3));
    assert_eq!(u[1].state.adjustments.exposure, 0.7);
    assert_eq!(revision_offen(&l), 4);
    l.warte("gestempelt", |l| stempel(l) == 1);

    // Wieder ein Fehler; Fokus zurueck sendet den liegengebliebenen Stand.
    l.fake.set_fail_edits(true);
    speichern_bis_datei(&mut l, &neben, 0.9);
    assert_eq!(upserts(&l), 3);
    assert_eq!(l.a().edit_counters().failures, 2);
    l.fake.set_fail_edits(false);
    l.schritt(|i| i.events.push(egui::Event::WindowFocused(true)));
    l.laufen(2);
    let u = l.fake.upserted();
    assert_eq!(u.len(), 4, "{:?}", l.fake.calls());
    assert_eq!(u[3].state.adjustments.exposure, 0.9);
    assert_eq!(u[3].expected, Some(4));

    // Wieder ein Fehler: Beenden wartet nicht die Frist ab.
    l.fake.set_fail_edits(true);
    speichern_bis_datei(&mut l, &neben, 1.1);
    let start = std::time::Instant::now();
    assert!(l.app().exit_sync().is_empty());
    assert!(
        start.elapsed() < std::time::Duration::from_millis(1_500),
        "{:?}",
        start.elapsed()
    );
}

/// N7 Task 10 Fix-Runde 2 (N2): Writer belegt, Bild 1 bearbeiten,
/// wegblaettern, zurueck: der Editor zeigt den juengsten eigenen Stand,
/// nicht die (ueberholte) Antwort von `load_edit`.
#[test]
fn zurueckblaettern_zeigt_wartenden_stand() {
    let d = TempDir::new("t10-zurueck");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    offen_rev3_blockiert(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    let (_, req1) = letztes_upsert(&l);
    // Neuer Stand, Bildwechsel schreibt ihn sofort; der Katalog wartet.
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    l.laufen(1);
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    warte_offen(&mut l, 2);
    let n = neben.clone();
    l.warte("Datei 0.7", move |_| belichtung_in(&n) == 0.7);
    l.laufen(2);
    assert_eq!(upserts(&l), 1);

    // Zurueck: der Writer beantwortet erst upsert 1, dann `load_edit` mit
    // dem Stand 0.5 (FIFO); der wartende Stand 0.7 ist inzwischen unterwegs.
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    l.fake.push(CatalogEvent::EditStored {
        req: req1,
        id: ImageId(1),
        revision: 4,
        edit_hash: [0; 32],
    });
    antworte_edit(&mut l, 1, Some(stand(0.5)), 4);
    warte_offen(&mut l, 1);
    assert_eq!(belichtung(&l), 0.7, "juengster eigener Stand");
    assert_eq!(upserts(&l), 2);
    let (erwartet, req2) = letztes_upsert(&l);
    assert_eq!(erwartet, Some(4));
    l.fake.push(CatalogEvent::EditStored {
        req: req2,
        id: ImageId(1),
        revision: 5,
        edit_hash: [0; 32],
    });
    l.laufen(2);
    assert_eq!(revision_offen(&l), 5);
    assert_eq!(l.a().edit_counters().conflicts, 0);
}

/// N7 Task 10 Fix-Runde 2 (N3): ein wartender Stand traegt beim Senden
/// den Zeitpunkt seiner Entstehung (= `savedAt` seiner Datei), nicht die
/// Sendezeit; eine zwischendurch fremd geschriebene `.lumen` bleibt
/// juenger und gewinnt beim Abgleich (`external_change`).
#[test]
fn wartender_stand_behaelt_entstehungszeit() {
    let d = TempDir::new("t10-zeit");
    let z = echte_zeilen(d.path(), &[1]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    offen_rev3_blockiert(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    let (_, req1) = letztes_upsert(&l);
    let vor_b = jetzt_ms();
    speichern_bis_datei(&mut l, &neben, 0.7);
    let nach_b = jetzt_ms();
    assert_eq!(upserts(&l), 1);
    // Fremde Datei danach (spaeteres `savedAt`), dann antwortet der Writer.
    std::thread::sleep(std::time::Duration::from_millis(30));
    let fremd = jetzt_ms();
    l.fake.push(CatalogEvent::EditStored {
        req: req1,
        id: ImageId(1),
        revision: 4,
        edit_hash: [0; 32],
    });
    l.laufen(2);
    let u = l.fake.upserted();
    assert_eq!(u.len(), 2);
    assert_eq!(u[1].state.adjustments.exposure, 0.7);
    assert!(
        (vor_b..=nach_b).contains(&u[1].at_ms),
        "at_ms {} nicht in [{vor_b}, {nach_b}]",
        u[1].at_ms
    );
    assert!(u[1].at_ms < fremd, "fremde Datei bleibt juenger");
}

/// N7 Task 10 (Fix 1): bei `EditConflict` wird die Datei nie mit der
/// erwarteten Revision gestempelt, Revision und Editor-Stand bleiben, der
/// Konflikt wird gezaehlt. Abschluss-Review R2 app-data 1: die abgelehnte
/// Datei geht mit der Katalog-Revision an den Writer (er stempelt nur einen
/// gleichen Stand, sonst Neuversuch bzw. Loeschen).
#[test]
fn konflikt_stempelt_nie() {
    let d = TempDir::new("t10-konflikt");
    let z = echte_zeilen(d.path(), &[1]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    offen_rev3_blockiert(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    let (erwartet, req) = letztes_upsert(&l);
    assert_eq!(erwartet, Some(3));
    let abgelehnt = lumen_catalog::edit_hash::edit_hash(&stand_offen(&l));
    l.fake.push(CatalogEvent::EditConflict {
        req,
        id: ImageId(1),
        current_revision: 6,
    });
    l.laufen(2);
    assert_eq!(l.a().edit_counters().conflicts, 1);
    assert_eq!(
        l.fake.written_versions(),
        vec![(
            ImageId(1),
            EditVersion {
                revision: 6,
                edit_hash: abgelehnt
            }
        )],
        "nur mit der Katalog-Revision gemeldet"
    );
    assert_eq!(revision_offen(&l), 3, "Konflikt aendert die Revision nicht");
    assert_eq!(belichtung(&l), 0.5, "Stand des Editors bleibt");
    // Auch ein spaeteres fremdes `EditStored` mit derselben req stempelt
    // nichts mehr.
    l.fake.push(CatalogEvent::EditStored {
        req,
        id: ImageId(1),
        revision: 4,
        edit_hash: [0; 32],
    });
    l.laufen(2);
    assert_eq!(stempel(&l), 1);
    assert_eq!(revision_offen(&l), 3);
}

/// Stand des Editors als Edit-State.
fn stand_offen(l: &L) -> ImageEditState {
    l.a().state().to_edit_state()
}

/// Abschluss-Review R2 app-data 1: nach `EditConflict` laedt der Editor den
/// Katalog-Stand neu und schreibt ihn neben das Foto (statt der abgelehnten
/// eigenen Datei), ohne `upsert_edit`, gestempelt mit der Katalog-Revision.
/// Danach speichert die Sitzung normal mit dieser Revision.
#[test]
fn konflikt_neuladen_schreibt_katalogstand_in_datei() {
    let d = TempDir::new("r2-konflikt-datei");
    let z = echte_zeilen(d.path(), &[1]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    offen_rev3_blockiert(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    let (_, req) = letztes_upsert(&l);
    l.fake.push(CatalogEvent::EditConflict {
        req,
        id: ImageId(1),
        current_revision: 6,
    });
    l.laufen(2);
    assert_eq!(lade_aufrufe(&l, 1), 2, "Katalog-Stand angefragt");
    antworte_edit(&mut l, 1, Some(stand(-1.0)), 6);
    assert_eq!(belichtung(&l), -1.0, "Katalog gewinnt");
    assert_eq!(revision_offen(&l), 6);
    let n = neben.clone();
    l.warte("Katalog-Stand in der Datei", move |_| {
        belichtung_in(&n) == -1.0
    });
    l.warte("gestempelt", |l| l.fake.written_versions().len() == 2);
    let neu = lumen_catalog::edit_hash::edit_hash(&stand_offen(&l));
    assert_eq!(
        l.fake.written_versions()[1],
        (
            ImageId(1),
            EditVersion {
                revision: 6,
                edit_hash: neu
            }
        )
    );
    assert_eq!(upserts(&l), 1, "kein upsert_edit: {:?}", l.fake.calls());
    // Eigene Aenderung danach: normal mit der neuen Revision.
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.2);
    l.laufen(1);
    l.uhr.advance(1_300);
    l.warte("upsert", |l| upserts(l) == 2);
    assert_eq!(letztes_upsert(&l).0, Some(6));
}

/// N7 Task 10 (Fix 2): ein Katalog-Foto, spaeter lose geoeffnet (Dialog,
/// Kommandozeile), hat keinen Katalog-Bezug (A22): kein `upsert_edit` (also
/// kein Konflikt), die Datei wird geschrieben und nicht als eigenes
/// Schreiben angemeldet, damit der Abgleich sie uebernimmt.
#[test]
fn katalog_foto_lose_geoeffnet_ohne_konflikt() {
    let d = TempDir::new("t10-lose");
    let z = echte_zeilen(d.path(), &[1]);
    let foto = z[&1].path.clone();
    let neben = beside_path(&foto);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(0.1)), 3);
    warte_offen(&mut l, 1);
    warte_fingerabdruck(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    l.warte("gestempelt", |l| stempel(l) == 1);
    assert_eq!(upserts(&l), 1);

    l.app().open(foto.clone());
    l.warte("lose bearbeitbar", |l| {
        l.a().stage() == Stage::Editable && l.a().session().is_some_and(|s| s.image_id.is_none())
    });
    warte_fingerabdruck(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.8);
    assert_eq!(upserts(&l), 1, "lose Sitzung schreibt nicht in den Katalog");
    assert_eq!(l.a().edit_counters().conflicts, 0);
    assert_eq!(stempel(&l), 1);
    let b = std::fs::read(&neben).unwrap();
    let sha: [u8; 32] = Sha256::digest(&b).into();
    let jetzt = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    assert!(
        !l.fake
            .own_writes()
            .is_own(&neben, b.len() as u64, sha, jetzt),
        "nicht als eigenes Schreiben angemeldet"
    );
}

#[cfg(unix)]
#[test]
fn autosave_fehler_pending() {
    use std::os::unix::fs::PermissionsExt;
    if ist_root() {
        eprintln!("SKIP autosave_fehler_pending (root)");
        return;
    }
    let d = TempDir::new("t16-fehler");
    let ordner = d.join("fotos");
    std::fs::create_dir_all(&ordner).unwrap();
    let z = echte_zeilen(&ordner, &[1]);
    let foto = z[&1].path.clone();
    std::fs::set_permissions(&ordner, std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    oeffnen_und_bearbeitbar(&mut l, 1, None);
    warte_fingerabdruck(&mut l);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    l.laufen(1);
    l.uhr.advance(1_300);
    l.warte("sidecar_failed", |l| {
        l.fake.count(|c| *c == Call::SidecarFailed(ImageId(1))) >= 1
    });
    assert_eq!(l.fake.count(|c| matches!(c, Call::UpsertEdit(..))), 1);
    assert_eq!(l.fake.count(|c| matches!(c, Call::SidecarWritten(_))), 0);
    assert!(!beside_path(&foto).exists());
    std::fs::set_permissions(&ordner, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(windows)]
#[test]
fn autosave_fehler_pending() {
    eprintln!("SKIP autosave_fehler_pending (Windows)");
}

#[test]
fn karten_bild_ausweichordner() {
    let d = TempDir::new("t16-karte");
    let karte = d.join("karte");
    let ordner = karte.join("DCIM/100NIKON");
    std::fs::create_dir_all(&ordner).unwrap();
    let daten = d.join("daten");
    std::fs::create_dir_all(&daten).unwrap();
    let foto = ordner.join("DSC_0001.JPG");
    jpeg(&foto);
    let mut r = zeile(1);
    r.path = foto.clone();
    r.volume_id = VolumeId(2);
    let daten2 = daten.clone();
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: HashMap::from([(1, r)]),
            deps: Box::new(move |deps| deps.data_dir = Some(daten2)),
            ..Aufbau::default()
        },
    );
    volumes(
        &mut l,
        vec![vol(
            2,
            Some("NIKON"),
            true,
            VolumeKind::Removable,
            true,
            &karte,
        )],
    );
    oeffnen_und_bearbeitbar(&mut l, 1, None);
    assert_eq!(l.a().loader_no_mmap(), Some(true));
    warte_fingerabdruck(&mut l);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    l.laufen(1);
    l.uhr.advance(1_300);
    l.warte("sidecar_written", |l| {
        l.fake.count(|c| *c == Call::SidecarWritten(ImageId(1))) == 1
    });
    assert!(!beside_path(&foto).exists(), "nichts neben dem Kartenfoto");
    let dateien: Vec<PathBuf> = std::fs::read_dir(daten.join("sidecars"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "lumen"))
        .collect();
    assert_eq!(dateien.len(), 1, "{dateien:?}");
    assert_eq!(belichtung_in(&dateien[0]), 0.4);
    let neben_auf_karte = std::fs::read_dir(&ordner).unwrap().count();
    assert_eq!(neben_auf_karte, 1, "auf der Karte nur das Foto");
}

#[test]
fn keine_zeile_beim_blossen_oeffnen() {
    let d = TempDir::new("t16-nur-ansehen");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let foto = z[&1].path.clone();
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    oeffnen_und_bearbeitbar(&mut l, 1, Some(stand(0.2)));
    warte_fingerabdruck(&mut l);
    l.uhr.advance(2_000);
    l.laufen(5);
    zurueck(&mut l);
    oeffnen_und_bearbeitbar(&mut l, 2, None);
    l.uhr.advance(2_000);
    l.laufen(5);
    assert_eq!(l.fake.count(|c| matches!(c, Call::UpsertEdit(..))), 0);
    assert!(!beside_path(&foto).exists());
}

#[test]
fn fingerprint_an_katalog() {
    let d = TempDir::new("t16-fingerabdruck");
    let z = echte_zeilen(d.path(), &[1]);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    l.warte("take_fingerprint", |l| {
        l.fake.count(|c| *c == Call::TakeFingerprint(ImageId(1))) == 1
    });
    // Lose Datei: kein Fingerabdruck an den Katalog.
    let lose = d.join("lose.jpg");
    jpeg(&lose);
    l.app().open(lose);
    l.warte("lose Datei", |l| {
        l.a().session().is_some_and(|s| s.fingerprint.is_some())
    });
    l.laufen(3);
    assert_eq!(l.fake.count(|c| matches!(c, Call::TakeFingerprint(_))), 1);
}

#[test]
fn edit_changed_markiert_stale() {
    let d = TempDir::new("t16-stale");
    let mut z = echte_zeilen(d.path(), &[1, 2]);
    z.get_mut(&1).unwrap().edit_hash = Some([9; 32]);
    let db = thumb_cache(&d, &[(1, ThumbKind::Developed, Some([9; 32]))]);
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
    oeffnen_und_bearbeitbar(&mut l, 1, Some(stand(0.0)));
    // Der Katalog kennt nach dem Speichern einen neuen Edit-Hash.
    l.zeilen.get_mut(&1).unwrap().edit_hash = Some([7; 32]);
    let abrufe = |l: &L| {
        l.fake
            .count(|c| matches!(c, Call::FetchRows(v, _) if v == &vec![ImageId(1)]))
    };
    let vorher = abrufe(&l);
    let _ = l.app().events();
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    l.laufen(1);
    l.uhr.advance(300);
    l.laufen(2);
    assert!(abrufe(&l) > vorher, "EditChanged laedt die Zeile neu");
    let ev = l.app().events();
    assert!(
        ev.iter().any(|e| matches!(
            e,
            lumen::events::AppEvent::EditChanged(b) if b.id == Some(ImageId(1))
        )),
        "{ev:?}"
    );
    zurueck(&mut l);
    assert!(l.gibt(&ids::image_stale(ImageId(1))));
    assert_eq!(l.text(&ids::image_stale(ImageId(1))), strings::BADGE_STALE);
}

#[test]
fn lose_datei_banner_und_aufnahme() {
    let d = TempDir::new("t16-lose");
    let ordner = d.join("lose");
    std::fs::create_dir_all(&ordner).unwrap();
    let foto = ordner.join("a.jpg");
    jpeg(&foto);
    let mut l = bibliothek(3);
    l.app().open(foto.clone());
    l.warte("lose Datei bearbeitbar", |l| {
        l.a().stage() == Stage::Editable
    });
    assert_eq!(l.a().view(), MainView::Editor);
    assert_eq!(
        l.a()
            .banner(BannerKind::CatalogAddFolder)
            .map(|b| b.text.as_str()),
        Some("Dieses Bild ist nicht im Katalog.")
    );
    assert_eq!(
        l.text(ids::CATALOG_ADD_FOLDER_BANNER),
        "Dieses Bild ist nicht im Katalog."
    );
    assert_eq!(
        l.text(ids::CATALOG_ADD_FOLDER),
        "Ordner in den Katalog aufnehmen"
    );
    l.klick_id(ids::CATALOG_ADD_FOLDER);
    assert_eq!(
        l.fake.count(|c| *c == Call::ImportFolder(ordner.clone())),
        1,
        "{:?}",
        l.fake.calls()
    );
    assert!(l.a().banner(BannerKind::CatalogAddFolder).is_none());
    // Katalog-Bild: kein solches Banner.
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    assert!(l.a().banner(BannerKind::CatalogAddFolder).is_none());
    assert!(!l.gibt(ids::CATALOG_ADD_FOLDER_BANNER));
}

#[test]
fn editor_wechseldatentraeger_ohne_mmap() {
    let mut z = HashMap::new();
    for (id, v) in [(1, 1), (2, 2), (3, 3)] {
        let mut r = zeile(id);
        r.volume_id = VolumeId(v);
        z.insert(id, r);
    }
    let mut l = bibliothek_mit(
        3,
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    volumes(
        &mut l,
        vec![
            vol(1, None, true, VolumeKind::Fixed, false, Path::new("/fotos")),
            vol(
                2,
                Some("T7"),
                true,
                VolumeKind::Removable,
                false,
                Path::new("/fotos"),
            ),
            vol(
                3,
                Some("NAS"),
                true,
                VolumeKind::Network,
                false,
                Path::new("/fotos"),
            ),
        ],
    );
    for (id, soll) in [(1, false), (2, true), (3, true), (1, false)] {
        l.app().open_catalog_image(ImageId(id));
        l.laufen(1);
        assert_eq!(offen(&l), Some(id));
        assert_eq!(l.a().loader_no_mmap(), Some(soll), "Bild {id}");
    }
    // lumen-raw-Ebene: so geoeffnet wird nie gemappt.
    let d = TempDir::new("t16-mmap");
    let p = d.join("a.jpg");
    jpeg(&p);
    let opts = OpenOptions {
        no_mmap: true,
        ..OpenOptions::default()
    };
    let src = lumen_raw::__staged_source(&p, &opts).unwrap();
    assert!(!src.is_mapped());
}

#[test]
fn pending_writes_schreibt_ueber_io() {
    let d = TempDir::new("t16-pending");
    let foto = d.join("p.jpg");
    jpeg(&foto);
    let mut l = bibliothek(2);
    // Hash bewusst nicht der des Stands: die App reicht die Version des
    // Katalogs unveraendert durch.
    let auftrag = EditVersion {
        revision: 7,
        edit_hash: [0x5a; 32],
    };
    l.fake.push(CatalogEvent::PendingWrites {
        sidecar: vec![(ImageId(7), foto.clone(), stand(0.6), auftrag)],
    });
    l.laufen(1);
    l.warte("sidecar_written", |l| {
        l.fake.count(|c| *c == Call::SidecarWritten(ImageId(7))) == 1
    });
    // Ruling 10: die Version (Revision + Hash) des Auftrags geht mit zurueck.
    assert_eq!(l.fake.written_versions(), vec![(ImageId(7), auftrag)]);
    let neben = beside_path(&foto);
    assert_eq!(belichtung_in(&neben), 0.6);
    let v = gelesen(&neben);
    assert_eq!(
        v["image"]["size"].as_u64(),
        Some(std::fs::metadata(&foto).unwrap().len())
    );
    let fp = fingerabdruck(&foto);
    let hex: String = fp.0.iter().map(|b| format!("{b:02x}")).collect();
    assert!(
        v["image"]["fingerprint"]
            .as_str()
            .is_some_and(|s| s.contains(&hex)),
        "{v}"
    );
    let b = std::fs::read(&neben).unwrap();
    let sha: [u8; 32] = Sha256::digest(&b).into();
    assert!(
        l.fake
            .own_writes()
            .is_own(&neben, b.len() as u64, sha, unix_ms())
    );
    assert_eq!(l.fake.count(|c| matches!(c, Call::SidecarFailed(_))), 0);
}

/// Review Task 16: `PendingWrites` ueber einer inzwischen defekten `.lumen`
/// schreibt nicht (Spec: nur „lesbar und Version 1“ wird neu geschrieben);
/// der Inhalt bleibt, kein `sidecar_written`/`sidecar_failed`.
#[test]
fn pending_writes_defekte_datei_unberuehrt() {
    let d = TempDir::new("t16-pending-defekt");
    let (kaputt, gut) = (d.join("k.jpg"), d.join("g.jpg"));
    jpeg(&kaputt);
    jpeg(&gut);
    let neben = beside_path(&kaputt);
    let inhalt = b"{\"lumenSidecar\": 1, kaputt".to_vec();
    std::fs::write(&neben, &inhalt).unwrap();
    let mut l = bibliothek(2);
    // `lumen-io` arbeitet der Reihe nach: ist `gut` geschrieben, ist `kaputt`
    // entschieden.
    l.fake.push(CatalogEvent::PendingWrites {
        sidecar: vec![
            (
                ImageId(7),
                kaputt.clone(),
                stand(0.6),
                EditVersion::of(1, &stand(0.6)),
            ),
            (
                ImageId(8),
                gut.clone(),
                stand(0.4),
                EditVersion::of(1, &stand(0.4)),
            ),
        ],
    });
    l.laufen(1);
    l.warte("sidecar_written 8", |l| {
        l.fake.count(|c| *c == Call::SidecarWritten(ImageId(8))) == 1
    });
    l.laufen(2);
    assert_eq!(
        std::fs::read(&neben).unwrap(),
        inhalt,
        "defekte Datei ueberschrieben"
    );
    assert_eq!(
        l.fake.count(|c| matches!(
            c,
            Call::SidecarWritten(ImageId(7)) | Call::SidecarFailed(ImageId(7))
        )),
        0
    );
}

// ----- Review r1 APPEDITOR-11: Neustart behaelt den Katalog-Kontext -----

type Aufrufe = Arc<Mutex<Vec<(Vec<std::ffi::OsString>, Vec<(String, String)>)>>>;

struct MerkSpawner(Aufrufe);

impl lumen::app::RestartSpawner for MerkSpawner {
    fn spawn(&self, args: &[std::ffi::OsString], env: &[(String, String)]) -> std::io::Result<()> {
        self.0.lock().unwrap().push((args.to_vec(), env.to_vec()));
        Ok(())
    }
}

fn mit_spawner(a: &Aufrufe) -> L {
    let a = Arc::clone(a);
    bibliothek_mit(
        3,
        Aufbau {
            deps: Box::new(move |d| d.restart_spawner = Some(Box::new(MerkSpawner(a)))),
            ..Aufbau::default()
        },
    )
}

/// Katalog-Bild im Editor: der Neustart bekommt die ID, nicht den Pfad.
#[test]
fn neustart_katalogbild_behaelt_id() {
    let aufrufe: Aufrufe = Arc::default();
    let mut l = mit_spawner(&aufrufe);
    l.app().open_catalog_image(ImageId(2));
    l.laufen(3);
    l.app().dispatch(cmd::VIEW_EDITOR);
    l.laufen(1);
    assert_eq!(l.a().session().and_then(|s| s.image_id), Some(ImageId(2)));
    l.render.set_lost("Geraet weg".into());
    l.step();
    let v = aufrufe.lock().unwrap().clone();
    assert_eq!(v.len(), 1);
    assert!(v[0].0.is_empty(), "kein Pfad: {:?}", v[0].0);
    assert!(
        v[0].1
            .contains(&("LUMEN_RESTART_IMAGE_ID".to_owned(), "2".to_owned())),
        "{:?}",
        v[0].1
    );
}

/// Bibliothek offen: der Neustart startet wieder in der Bibliothek.
#[test]
fn neustart_bibliothek_bleibt_bibliothek() {
    let aufrufe: Aufrufe = Arc::default();
    let mut l = mit_spawner(&aufrufe);
    l.render.set_lost("Geraet weg".into());
    l.step();
    let v = aufrufe.lock().unwrap().clone();
    assert_eq!(v.len(), 1);
    assert!(v[0].0.is_empty());
    assert!(
        v[0].1
            .contains(&("LUMEN_RESTART_VIEW".to_owned(), "library".to_owned())),
        "{:?}",
        v[0].1
    );
}

/// Start nach einem Neustart mit Katalog-Bild: es wird geoeffnet, sobald
/// der Katalog offen ist.
#[test]
fn start_nach_neustart_oeffnet_katalogbild() {
    let mut l = bibliothek_mit(
        3,
        Aufbau {
            deps: Box::new(|d| {
                d.restarted = Some(1);
                d.restart_view = lumen::lifecycle::RestartView {
                    image_id: Some(3),
                    library: false,
                };
            }),
            ..Aufbau::default()
        },
    );
    l.laufen(3);
    assert_eq!(l.a().session().and_then(|s| s.image_id), Some(ImageId(3)));
    assert!(
        l.fake
            .calls()
            .iter()
            .any(|c| matches!(c, Call::LoadEdit(ImageId(3), _)))
    );
}

// ----- N7 Task 11: Batch und Upsert-Warteschlange, R1 -----

/// N7 Task 11 (R1 aus Task 10): ein liegengebliebener Stand eines
/// weggeblaetterten Bildes behaelt seine Revision bis zur Bestaetigung;
/// der Neuversuch geht mit ihr raus (nicht mit `None` = sicherer Konflikt).
#[test]
fn wiederholung_nach_wegblaettern_behaelt_revision() {
    let d = TempDir::new("t11-r1");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    l.fake.set_fail_edits(true);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(0.1)), 3);
    warte_offen(&mut l, 1);
    warte_fingerabdruck(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    assert_eq!(l.a().edit_counters().failures, 1);
    // Wegblaettern: die Datei ist geschrieben, nur der Katalog fehlt.
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    warte_offen(&mut l, 2);
    l.laufen(2);
    l.fake.set_fail_edits(false);
    l.schritt(|i| i.events.push(egui::Event::WindowFocused(true)));
    l.laufen(2);
    let u = l.fake.upserted();
    let letzter = u.iter().rev().find(|u| u.id == ImageId(1)).unwrap();
    assert_eq!(u.iter().filter(|u| u.id == ImageId(1)).count(), 2);
    assert_eq!(letzter.state.adjustments.exposure, 0.5);
    assert_eq!(letzter.expected, Some(3), "Revision bis zur Bestaetigung");
    assert_eq!(l.a().edit_counters().conflicts, 0);
}

/// N7 Task 11: zwischen eigenem bestaetigten und eigenem unterwegs
/// befindlichem Stand hat ein Batch das Bild geaendert. Beim erneuten
/// Oeffnen gewinnt der Katalog (Revision passt nicht zur Kette des eigenen
/// Standes): der Editor zeigt den Batch-Stand, der eigene Stand endet als
/// gezaehlter Konflikt und ueberschreibt den Batch nie.
#[test]
fn batch_zwischen_eigenen_staenden_gewinnt_katalog() {
    let d = TempDir::new("t11-batch-spur");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    offen_rev3_blockiert(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    let (_, req1) = letztes_upsert(&l);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    l.laufen(1);
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    warte_offen(&mut l, 2);
    let n = neben.clone();
    l.warte("Datei 0.7", move |_| belichtung_in(&n) == 0.7);
    l.laufen(2);
    // Zurueck: upsert 1 gespeichert (4), der wartende Stand geht mit 4 raus;
    // danach (Batch: 5) beantwortet der Writer `load_edit`.
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    l.fake.push(CatalogEvent::EditStored {
        req: req1,
        id: ImageId(1),
        revision: 4,
        edit_hash: [0; 32],
    });
    l.laufen(1);
    assert_eq!(upserts(&l), 2);
    let (erwartet, req2) = letztes_upsert(&l);
    assert_eq!(erwartet, Some(4));
    antworte_edit(&mut l, 1, Some(stand(-1.0)), 5);
    warte_offen(&mut l, 1);
    assert_eq!(belichtung(&l), -1.0, "Batch-Stand, nicht der eigene");
    assert_eq!(revision_offen(&l), 5);
    l.fake.push(CatalogEvent::EditConflict {
        req: req2,
        id: ImageId(1),
        current_revision: 5,
    });
    l.laufen(2);
    assert_eq!(l.a().edit_counters().conflicts, 1);
    assert_eq!(revision_offen(&l), 5);
    assert_eq!(belichtung(&l), -1.0);
    assert_eq!(
        upserts(&l),
        2,
        "kein weiterer Versuch: {:?}",
        l.fake.calls()
    );
    // Fix-Runde 1 (Review Important 2): nichts geht verloren.
    let verloren = l
        .a()
        .lost_own_state(ImageId(1))
        .expect("eigener Stand abrufbar");
    assert_eq!(verloren.adjustments.exposure, 0.7);
}

/// N7 Task 11: ein liegengebliebener eigener Stand (Writer-Fehler, Basis
/// Revision 3) trifft beim erneuten Oeffnen auf Revision 4 (Batch): der
/// Katalog gewinnt, der eigene Stand wird verworfen und gezaehlt, der
/// naechste Ausloeser sendet ihn nicht mehr.
#[test]
fn liegengebliebener_stand_verliert_gegen_batch() {
    let d = TempDir::new("t11-batch-retry");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    l.fake.set_fail_edits(true);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(0.1)), 3);
    warte_offen(&mut l, 1);
    warte_fingerabdruck(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    assert_eq!(upserts(&l), 1);
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    warte_offen(&mut l, 2);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(-1.0)), 4);
    warte_offen(&mut l, 1);
    assert_eq!(belichtung(&l), -1.0);
    assert_eq!(revision_offen(&l), 4);
    assert_eq!(l.a().edit_counters().conflicts, 1);
    l.fake.set_fail_edits(false);
    l.schritt(|i| i.events.push(egui::Event::WindowFocused(true)));
    l.laufen(2);
    assert_eq!(upserts(&l), 1, "verworfen: {:?}", l.fake.calls());
}

/// N7 Task 11: ohne Batch dazwischen gewinnt der liegengebliebene eigene
/// Stand weiter (Revision = seine Basis) und geht beim Ausloeser mit ihr raus.
#[test]
fn liegengebliebener_stand_gewinnt_ohne_batch() {
    let d = TempDir::new("t11-retry-gleich");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    l.fake.set_fail_edits(true);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(0.1)), 3);
    warte_offen(&mut l, 1);
    warte_fingerabdruck(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    warte_offen(&mut l, 2);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(0.1)), 3);
    warte_offen(&mut l, 1);
    assert_eq!(belichtung(&l), 0.5, "eigener Stand");
    l.fake.set_fail_edits(false);
    l.schritt(|i| i.events.push(egui::Event::WindowFocused(true)));
    l.laufen(2);
    let u = l.fake.upserted();
    assert_eq!(u.len(), 2);
    assert_eq!(u[1].expected, Some(3));
    assert_eq!(u[1].state.adjustments.exposure, 0.5);
    assert_eq!(l.a().edit_counters().conflicts, 0);
}

// ----- N7 Task 11, Fix-Runde 1 -----

/// Review Important 2: ein liegengebliebener eigener Stand, den ein Batch
/// ueberholt hat, wird beim erneuten Oeffnen nicht gesendet, bleibt aber
/// fuer die Konfliktbehandlung abrufbar (Spec: „nichts geht verloren“).
#[test]
fn verworfener_eigener_stand_bleibt_abrufbar() {
    let d = TempDir::new("t11-verloren");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    l.fake.set_fail_edits(true);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(0.1)), 3);
    warte_offen(&mut l, 1);
    warte_fingerabdruck(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    warte_offen(&mut l, 2);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(-1.0)), 4);
    warte_offen(&mut l, 1);
    assert_eq!(belichtung(&l), -1.0);
    // N7 Task 14: der verworfene Stand ist ein Undo-Schritt vor dem
    // Katalog-Stand (mit Banner); der Eintrag ist danach leer.
    assert!(l.a().lost_own_state(ImageId(1)).is_none(), "angeboten");
    assert!(l.gibt(ids::EDITOR_CONFLICT_NOTICE));
    l.app().undo();
    l.laufen(1);
    assert_eq!(belichtung(&l), 0.5, "eigener Stand per Strg+Z");
    assert!(l.a().lost_own_state(ImageId(2)).is_none());
}

/// Bild 1 offen mit Katalog-Stand (Revision 1) und von Lumen geschriebener
/// Begleitdatei 0.8; liefert deren SHA-256.
fn offen_mit_datei(l: &mut L, neben: &Path) -> [u8; 32] {
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(l, 1, Some(stand(0.1)), 1);
    warte_offen(l, 1);
    warte_fingerabdruck(l);
    speichern_bis_datei(l, neben, 0.8);
    l.warte("gestempelt", |l| stempel(l) == 1);
    Sha256::digest(std::fs::read(neben).unwrap()).into()
}

/// Review Important 1: Rueckgaengig trifft das offene Bild (ohne offene
/// Autosave-Arbeit). Die Batch-Datei wird geloescht, der Editor zeigt den
/// wiederhergestellten Stand „ohne Bearbeitung“, ohne neuen Autosave; nach
/// dem Schliessen bleibt die Datei weg und der Katalog bekommt nichts.
#[test]
fn undo_bei_offenem_bild_loescht_und_zeigt_ohne_bearbeitung() {
    let d = TempDir::new("t11-undo-offen");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let foto = z[&1].path.clone();
    let neben = beside_path(&foto);
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    let sha = offen_mit_datei(&mut l, &neben);
    let vorher = upserts(&l);
    l.fake.push(CatalogEvent::SidecarObsolete {
        id: ImageId(1),
        photo: foto.clone(),
        sha256: sha,
        on_card: false,
    });
    l.laufen(1);
    let n = neben.clone();
    l.warte("Datei geloescht", move |_| !n.exists());
    // Der Editor laedt den Katalog-Stand neu (nach Rueckgaengig: kein Edit).
    l.warte("neu geladen", |l| {
        l.fake
            .count(|c| matches!(c, Call::LoadEdit(i, _) if *i == ImageId(1)))
            == 2
    });
    antworte_edit(&mut l, 1, None, 0);
    l.laufen(2);
    assert_eq!(belichtung(&l), 0.0, "Stand ohne Bearbeitung");
    assert_eq!(revision_offen(&l), 0);
    l.uhr.advance(5_000);
    l.laufen(3);
    assert_eq!(upserts(&l), vorher, "kein Autosave des Batch-Stands");
    assert!(!neben.exists());
    assert_eq!(
        l.fake
            .count(|c| matches!(c, Call::SidecarDeleteDone(i) if *i == ImageId(1))),
        1
    );
    // Schliessen (anderes Bild): Datei bleibt weg, nichts geschrieben.
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    warte_offen(&mut l, 2);
    l.uhr.advance(5_000);
    l.laufen(3);
    assert!(!neben.exists());
    assert_eq!(upserts(&l), vorher);
}

/// Review Important 1: arbeitet der Autosave des Bildes noch, wartet das
/// Loeschen; danach passt die SHA-256 nicht mehr (neuer eigener Stand) und
/// die Datei bleibt, erledigt wird trotzdem gemeldet.
#[test]
fn undo_wartet_auf_autosave_und_laesst_neuen_stand() {
    let d = TempDir::new("t11-undo-autosave");
    let z = echte_zeilen(d.path(), &[1]);
    let foto = z[&1].path.clone();
    let neben = beside_path(&foto);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    let sha = offen_mit_datei(&mut l, &neben);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.9);
    l.laufen(1);
    l.fake.push(CatalogEvent::SidecarObsolete {
        id: ImageId(1),
        photo: foto.clone(),
        sha256: sha,
        on_card: false,
    });
    l.laufen(3);
    assert!(neben.exists(), "wartet auf den Autosave");
    assert_eq!(belichtung_in(&neben), 0.8);
    l.uhr.advance(1_300);
    let n = neben.clone();
    l.warte("neuer Stand geschrieben", move |_| belichtung_in(&n) == 0.9);
    l.warte("erledigt", |l| {
        l.fake
            .count(|c| matches!(c, Call::SidecarDeleteDone(i) if *i == ImageId(1)))
            == 1
    });
    assert!(neben.exists(), "eigener neuer Stand bleibt");
    assert_eq!(belichtung(&l), 0.9);
}

/// Abschluss-Review Nachlauf 2 catalog 3: zwei Vormerkungen fuer dasselbe
/// Foto (Batch-Datei und eine andere ueberholte Datei) kommen, waehrend der
/// Autosave arbeitet. Beide warten und werden danach behandelt; die zweite
/// verdraengt die erste nicht.
#[test]
fn zwei_vormerkungen_warten_beide_auf_autosave() {
    let d = TempDir::new("nl2-zwei-vormerkungen");
    let z = echte_zeilen(d.path(), &[1]);
    let foto = z[&1].path.clone();
    let neben = beside_path(&foto);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    let sha = offen_mit_datei(&mut l, &neben);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.9);
    l.laufen(1);
    for sha256 in [sha, [7u8; 32]] {
        l.fake.push(CatalogEvent::SidecarObsolete {
            id: ImageId(1),
            photo: foto.clone(),
            sha256,
            on_card: false,
        });
    }
    l.laufen(3);
    assert!(neben.exists(), "wartet auf den Autosave");
    l.uhr.advance(1_300);
    let n = neben.clone();
    l.warte("neuer Stand geschrieben", move |_| belichtung_in(&n) == 0.9);
    l.warte("beide erledigt", |l| {
        l.fake
            .count(|c| matches!(c, Call::SidecarDeleteDone(i) if *i == ImageId(1)))
            == 2
    });
    assert!(neben.exists(), "eigener neuer Stand bleibt");
}

// ----- N7 Task 11, Fix-Runde 2 -----

/// Bis zum Neuladen nach geloeschter Batch-Datei (Bild 1 offen, Stand 0.8);
/// liefert den Pfad der Begleitdatei.
fn bis_neuladen(l: &mut L, foto: &Path) -> PathBuf {
    let neben = beside_path(foto);
    let sha: [u8; 32] = Sha256::digest(std::fs::read(&neben).unwrap()).into();
    l.fake.push(CatalogEvent::SidecarObsolete {
        id: ImageId(1),
        photo: foto.to_path_buf(),
        sha256: sha,
        on_card: false,
    });
    l.laufen(1);
    let n = neben.clone();
    l.warte("Datei geloescht", move |_| !n.exists());
    l.warte("neu angefragt", |l| {
        l.fake
            .count(|c| matches!(c, Call::LoadEdit(i, _) if *i == ImageId(1)))
            == 2
    });
    neben
}

/// Review Important A: das Neuladen nach Rueckgaengig ist ein Undo-Schritt;
/// Strg+Z im Editor stellt den Stand davor (Batch-Stand) wieder her.
#[test]
fn neuladen_nach_undo_ist_undo_schritt() {
    let d = TempDir::new("t11-neuladen-undo");
    let z = echte_zeilen(d.path(), &[1]);
    let foto = z[&1].path.clone();
    let neben = beside_path(&foto);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    offen_mit_datei(&mut l, &neben);
    bis_neuladen(&mut l, &foto);
    antworte_edit(&mut l, 1, None, 0);
    l.laufen(2);
    assert_eq!(belichtung(&l), 0.0);
    l.app().undo();
    l.laufen(1);
    assert_eq!(
        belichtung(&l),
        0.8,
        "Strg+Z holt den Stand vor dem Neuladen"
    );
}

/// Review Important A: trifft die Antwort mitten in einer Geste ein (Aenderung
/// aus dem letzten Frame, dem Autosave noch unbekannt), bleibt der Editor-
/// Stand; der eigene Stand ist als ueberholt abrufbar.
#[test]
fn neuladen_mitten_im_ziehen_behaelt_geste() {
    let d = TempDir::new("t11-neuladen-zug");
    let z = echte_zeilen(d.path(), &[1]);
    let foto = z[&1].path.clone();
    let neben = beside_path(&foto);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    offen_mit_datei(&mut l, &neben);
    bis_neuladen(&mut l, &foto);
    l.app().set_drag(true);
    l.app().set_adjustment(AdjustmentKey::Exposure, 0.3);
    // N7 Task 14: die Antwort wartet bis zum Ende der Geste. Im Test endet
    // sie im naechsten `ui()` (kein Regler gezogen), darum genau ein Frame.
    let req = l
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
        req,
        id: ImageId(1),
        state: None,
        revision: 0,
        sidecar: None,
    });
    l.step();
    assert_eq!(belichtung(&l), 0.3, "Geste bleibt");
    let eigen = l
        .a()
        .lost_own_state(ImageId(1))
        .expect("ueberholt, abrufbar");
    assert_eq!(eigen.adjustments.exposure, 0.3);
    l.app().set_drag(false);
    l.laufen(1);
    // Nach der Geste gilt der Katalogstand; Strg+Z holt die Geste.
    assert_eq!(belichtung(&l), 0.0);
    assert!(l.a().lost_own_state(ImageId(1)).is_none());
    l.app().undo();
    l.laufen(1);
    assert_eq!(belichtung(&l), 0.3);
}

/// Review Minor: Rueckgaengig, waehrend das Bild noch laedt (Katalog-Antwort
/// mit dem Batch-Stand schon da): der Editor fragt neu an und startet mit dem
/// Stand nach dem Rueckgaengig.
#[test]
fn undo_waehrend_laden_startet_mit_stand_danach() {
    let d = TempDir::new("t11-undo-laden");
    let z = echte_zeilen(d.path(), &[1, 2]);
    let foto = z[&1].path.clone();
    let neben = beside_path(&foto);
    let mut l = bibliothek_ids(
        vec![ImageId(1), ImageId(2)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    let sha = offen_mit_datei(&mut l, &neben);
    l.app().open_catalog_image(ImageId(2));
    l.laufen(1);
    antworte_edit(&mut l, 2, None, 0);
    warte_offen(&mut l, 2);
    // Wieder oeffnen; die Katalog-Antwort (Batch-Stand) ist da, die
    // Sitzung aber noch nicht bearbeitbar.
    l.app().open_catalog_image(ImageId(1));
    l.fake.push(CatalogEvent::SidecarObsolete {
        id: ImageId(1),
        photo: foto.clone(),
        sha256: sha,
        on_card: false,
    });
    let req = l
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
        req,
        id: ImageId(1),
        state: Some(Box::new(stand(0.8))),
        revision: 1,
        sidecar: None,
    });
    l.laufen(1);
    let n = neben.clone();
    l.warte("Datei geloescht", move |_| !n.exists());
    l.warte("neu angefragt", |l| {
        l.fake
            .count(|c| matches!(c, Call::LoadEdit(i, _) if *i == ImageId(1)))
            == 3
    });
    antworte_edit(&mut l, 1, None, 0);
    warte_offen(&mut l, 1);
    assert_eq!(belichtung(&l), 0.0, "Stand nach dem Rueckgaengig");
    assert_eq!(revision_offen(&l), 0);
}

// ----- Abschluss-Review Nachlauf app-data -----

/// Nachlauf app-data 5: ein liegengebliebener Stand (Writer-Fehler) geht
/// beim Beenden noch einmal an den Katalog, mit seiner Revision; Beenden
/// wartet auf die Antwort.
#[test]
fn beenden_sendet_liegengebliebenen_stand() {
    let d = TempDir::new("nl-beenden-retry");
    let z = echte_zeilen(d.path(), &[1]);
    let neben = beside_path(&z[&1].path);
    let mut l = bibliothek_ids(
        vec![ImageId(1)],
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    l.fake.set_fail_edits(true);
    l.app().open_catalog_image(ImageId(1));
    l.laufen(1);
    antworte_edit(&mut l, 1, Some(stand(0.1)), 3);
    warte_offen(&mut l, 1);
    warte_fingerabdruck(&mut l);
    speichern_bis_datei(&mut l, &neben, 0.5);
    assert_eq!(upserts(&l), 1);
    assert_eq!(l.a().edit_counters().failures, 1);
    l.fake.set_fail_edits(false);
    let fehler = l.app().exit_sync();
    assert!(fehler.is_empty(), "{fehler:?}");
    let u = l.fake.upserted();
    assert_eq!(u.len(), 2, "{:?}", l.fake.calls());
    assert_eq!(u[1].state.adjustments.exposure, 0.5);
    assert_eq!(u[1].expected, Some(3));
    assert_eq!(l.fake.revision(ImageId(1)), 4, "im Katalog angekommen");
}

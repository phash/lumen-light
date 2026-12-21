//! Export-Dialog, Strg+E, `[export]`-Einstellungen, Jobleiste und
//! Rueckfrage beim Beenden (Plan N8 Task 9, Spec „Einstieg“, „Dialog“,
//! „Fortschritt, Abbruch, Fehler“). `FakeCatalog` + `FakeExport`; das
//! offene Bild ist ein echtes JPEG.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::TempDir;
use common::fake_catalog::Call;
use common::fake_export::FakeExport;
use common::library::{Aufbau, L, bibliothek_ids, zeile};
use egui::{Key, Modifiers};
use lumen::app::{DialogMissing, FileDialogPort, FolderRevealPort};
use lumen::export_worker::{ExportEvent, ExportJobId, ExportProgress};
use lumen::session::Stage;
use lumen::settings::Settings;
use lumen::start_state::StartHint;
use lumen::strings;
use lumen::ui::ids;
use lumen::view::View as MainView;
use lumen_catalog::schema::ImageRow;
use lumen_catalog::{CardId, CardInfo, CatalogEvent, ImageId, VolumeId, VolumeKind, VolumeStatus};
use lumen_core::adjustments::AdjustmentKey;
use lumen_core::editor::keys::cmd;
use lumen_export::{ExportError, Format, Preset, Size, Target};

// ----- Helfer -----

struct OrdnerDialog(Mutex<Option<PathBuf>>);

impl FileDialogPort for OrdnerDialog {
    fn pick(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(None)
    }
    fn pick_folder(&self, _start: Option<PathBuf>) -> Result<Option<PathBuf>, DialogMissing> {
        Ok(self.0.lock().unwrap().clone())
    }
}

#[derive(Default)]
struct Zeigen(Mutex<Vec<PathBuf>>);

impl FolderRevealPort for Zeigen {
    fn reveal(&self, path: &Path) {
        self.0.lock().unwrap().push(path.to_path_buf());
    }
}

struct Mit {
    l: L,
    export: FakeExport,
    zeigen: Arc<Zeigen>,
}

/// Bibliothek mit Export-Attrappe; `zeilen` ersetzen `zeile(id)`.
fn mit(n: i64, zeilen: HashMap<i64, ImageRow>, ordner: Option<PathBuf>) -> Mit {
    mit_einstellungen(n, zeilen, ordner, Box::new(|_| {}))
}

fn mit_einstellungen(
    n: i64,
    zeilen: HashMap<i64, ImageRow>,
    ordner: Option<PathBuf>,
    einstellungen: Box<dyn FnOnce(&mut Settings)>,
) -> Mit {
    let export = FakeExport::default();
    let zeigen = Arc::new(Zeigen::default());
    let (e2, z2) = (export.clone(), Arc::clone(&zeigen));
    let l = bibliothek_ids(
        (1..=n).map(ImageId).collect(),
        Aufbau {
            zeilen,
            einstellungen,
            deps: Box::new(move |d| {
                d.export = Some(Box::new(e2));
                d.reveal = Some(z2 as Arc<dyn FolderRevealPort>);
                d.file_dialog = Some(Box::new(OrdnerDialog(Mutex::new(ordner))));
            }),
            ..Aufbau::default()
        },
    );
    Mit { l, export, zeigen }
}

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(40, 30, |x, y| {
        image::Rgb([(x * 6) as u8, (y * 8) as u8, ((x + y) * 3) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

/// Zeilen mit echten JPEGs in `dir` (`b<id>.jpg`).
fn echte_zeilen(dir: &Path, ids_: &[i64]) -> HashMap<i64, ImageRow> {
    ids_.iter()
        .map(|&id| {
            let mut r = zeile(id);
            r.path = dir.join(format!("b{id}.jpg"));
            jpeg(&r.path);
            (id, r)
        })
        .collect()
}

/// Letztes `load_edit(id)` beantworten (ohne Katalogstand).
fn antworte_edit(l: &mut L, id: i64) {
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
        state: None,
        revision: 0,
        sidecar: None,
    });
    l.laufen(1);
}

fn lade_aufrufe(l: &L, id: i64) -> usize {
    l.fake
        .count(|c| matches!(c, Call::LoadEdit(i, _) if *i == ImageId(id)))
}

/// Bild `id` im Editor oeffnen, bis bearbeitbar und Fingerabdruck da.
fn im_editor(l: &mut L, id: i64) {
    l.app().open_catalog_image(ImageId(id));
    l.laufen(1);
    antworte_edit(l, id);
    l.warte("bearbeitbar", |l| {
        l.a().stage() == Stage::Editable && l.a().session().is_some_and(|s| s.fingerprint.is_some())
    });
}

/// Bis das Vollbild des offenen Bildes da ist (vor `__forget_full_image`,
/// N11 Task 1: sonst setzt ein spaetes `StageEvent::Full` es neu).
fn bis_vollbild(l: &mut L) {
    l.warte("Vollbild", |l| {
        l.a().session().is_some_and(|s| s.full_available)
    });
}

fn strg_e(l: &mut L) {
    l.taste(Key::E, Modifiers::CTRL);
    l.laufen(1);
}

fn waehle(l: &mut L, ids_: &[i64]) {
    for id in ids_ {
        l.klick_kachel(*id, Modifiers::CTRL);
    }
}

/// Auswahl ueber die Stapelleiste aufheben (falls es eine gibt).
fn auswahl_leeren(l: &mut L) {
    if l.gibt(ids::BATCH_CLEAR_SELECTION) {
        l.klick_id(ids::BATCH_CLEAR_SELECTION);
        l.laufen(1);
    }
}

fn gestartet(e: &FakeExport) -> Vec<Vec<PathBuf>> {
    e.0.lock()
        .unwrap()
        .started
        .iter()
        .map(|s| s.1.clone())
        .collect()
}

fn fotos(n: &[i64]) -> Vec<PathBuf> {
    n.iter()
        .map(|i| PathBuf::from(format!("/fotos/b{i}.jpg")))
        .collect()
}

/// Dialog fuer Bild 1 bestaetigen und den Katalogstand liefern: ein Stapel.
fn ein_export(m: &mut Mit) -> ExportJobId {
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    antworte_edit(&mut m.l, 1);
    m.l.laufen(1);
    assert_eq!(gestartet(&m.export).len(), 1);
    ExportJobId(1)
}

// ----- Einstieg -----

#[test]
fn strg_e_editor_oeffnet_dialog_ein_bild() {
    let d = TempDir::new("n8-export-editor");
    let mut m = mit(3, echte_zeilen(d.path(), &[1, 2, 3]), None);
    im_editor(&mut m.l, 2);
    assert_eq!(m.l.a().view(), MainView::Editor);
    strg_e(&mut m.l);
    let dialog = m.l.a().export_dialog().expect("Dialog offen");
    assert_eq!(dialog.count, 1);
    assert!(m.l.gibt(ids::EXPORT_DIALOG));
    assert!(m.l.hat_text("Exportieren — 1 Bild"));
    // Bestaetigen: das offene Bild mit seinem Stand im Speicher, ohne
    // `load_edit`.
    m.l.app().set_adjustment(AdjustmentKey::Exposure, 0.5);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.warte("gestartet", |l| l.a().export_waiting() == 0);
    m.l.laufen(1);
    let s = m.export.0.lock().unwrap();
    assert_eq!(s.items.len(), 1);
    let item = &s.items[0][0];
    let live = item.live.as_ref().expect("live");
    assert_eq!(live.0.adjustments.exposure, 0.5);
    assert!(item.catalog.is_none());
    assert_eq!(item.path, m.l.a().session().unwrap().path);
    assert_eq!(lade_aufrufe(&m.l, 2), 1, "nur das Oeffnen");
}

#[test]
fn strg_e_bibliothek_auswahl() {
    let mut m = mit(6, HashMap::new(), None);
    waehle(&mut m.l, &[2, 3, 5]);
    strg_e(&mut m.l);
    assert_eq!(m.l.a().export_dialog().unwrap().count, 3);
    assert!(m.l.hat_text("Exportieren — 3 Bilder"));
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    for id in [2, 3, 5] {
        antworte_edit(&mut m.l, id);
    }
    m.l.laufen(1);
    assert_eq!(gestartet(&m.export), vec![fotos(&[2, 3, 5])]);
    // Auch ueber die Stapelleiste.
    m.l.klick_id(ids::BATCH_EXPORT);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_dialog().unwrap().count, 3);
}

#[test]
fn ohne_auswahl_aktives_bild() {
    let mut m = mit(4, HashMap::new(), None);
    assert!(m.l.a().library().selection().ids().is_empty());
    strg_e(&mut m.l);
    assert_eq!(m.l.a().export_dialog().unwrap().count, 1);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    assert_eq!(lade_aufrufe(&m.l, 1), 1, "Katalogstand des aktiven Bildes");
    assert!(gestartet(&m.export).is_empty(), "wartet auf den Stand");
    antworte_edit(&mut m.l, 1);
    m.l.laufen(1);
    assert_eq!(gestartet(&m.export), vec![fotos(&[1])]);
    let s = m.export.0.lock().unwrap();
    assert!(s.items[0][0].live.is_none());
}

/// Spec „Einstieg“ (Review Minor 2): ohne Auswahl und ohne aktives Bild ist
/// Strg+E bzw. der Menuepunkt aus; mit aktivem Bild an.
#[test]
fn strg_e_bibliothek_ohne_bild_inaktiv() {
    let mut leer = mit(0, HashMap::new(), None);
    assert!(leer.l.a().library().active().is_none());
    assert!(!leer.l.a().command_env().export);
    assert_eq!(leer.l.app().dispatch(cmd::FILE_EXPORT), None);
    strg_e(&mut leer.l);
    assert!(leer.l.a().export_dialog().is_none());
    let m = mit(2, HashMap::new(), None);
    assert!(m.l.a().library().selection().ids().is_empty());
    assert!(m.l.a().command_env().export, "aktives Bild");
}

/// Ledger Task 9 Punkt 1: das offene Bild geht live in den Stapel (erst mit
/// vollem Bild), andere Bilder holen ihren Katalogstand erst nach dem
/// Autosave-Flush (`upsert_edit` vor `load_edit`).
#[test]
fn offenes_bild_live_katalog_erst_nach_flush() {
    let d = TempDir::new("n8-export-flush");
    let mut m = mit(3, echte_zeilen(d.path(), &[1, 2, 3]), None);
    im_editor(&mut m.l, 1);
    m.l.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    m.l.laufen(1);
    m.l.app().dispatch(cmd::VIEW_LIBRARY);
    m.l.laufen(2);
    // Der Wechsel in die Bibliothek hat geschrieben; erst nach dessen Ende
    // wieder bearbeiten, damit beim Bestaetigen ein Autosave aussteht.
    m.l.warte("Begleitdatei geschrieben", |l| {
        l.fake.count(|c| *c == Call::SidecarWritten(ImageId(1))) == 1
    });
    m.l.app().set_adjustment(AdjustmentKey::Exposure, 0.9);
    auswahl_leeren(&mut m.l);
    waehle(&mut m.l, &[1, 2]);
    strg_e(&mut m.l);
    let vorher = m.l.fake.calls().len();
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    let calls = m.l.fake.calls();
    let upsert = calls[vorher..]
        .iter()
        .position(|c| matches!(c, Call::UpsertEdit(i, ..) if *i == ImageId(1)))
        .map(|p| p + vorher)
        .expect("Autosave beim Bestaetigen im Katalog");
    let laden = calls[vorher..]
        .iter()
        .position(|c| matches!(c, Call::LoadEdit(i, _) if *i == ImageId(2)))
        .map(|p| p + vorher)
        .expect("load_edit fuer Bild 2");
    assert!(upsert < laden, "erst upsert_edit, dann load_edit");
    assert_eq!(lade_aufrufe(&m.l, 1), 1, "das offene Bild nicht neu laden");
    antworte_edit(&mut m.l, 2);
    m.l.warte("gestartet", |l| l.a().export_waiting() == 0);
    let s = m.export.0.lock().unwrap();
    let items = &s.items[0];
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0].live.as_ref().expect("live").0.adjustments.exposure,
        0.9
    );
    assert_eq!(items[1].path, d.path().join("b2.jpg"));
    assert!(items[1].live.is_none());
}

#[test]
fn offline_gezaehlt_und_uebersprungen() {
    let mut z = HashMap::new();
    for id in [2, 3] {
        let mut r = zeile(id);
        r.volume_id = VolumeId(2);
        z.insert(id, r);
    }
    let mut m = mit(4, z, None);
    let vol = |id: i64, online: bool| VolumeStatus {
        id: VolumeId(id),
        label: None,
        online,
        mount_path: PathBuf::from(format!("/v{id}")),
        kind: VolumeKind::Removable,
        is_card: false,
    };
    m.l.fake
        .push(CatalogEvent::Volumes(vec![vol(1, true), vol(2, false)]));
    m.l.laufen(1);
    waehle(&mut m.l, &[1, 2, 3, 4]);
    strg_e(&mut m.l);
    m.l.laufen(2);
    let dialog = m.l.a().export_dialog().unwrap();
    assert_eq!((dialog.count, dialog.offline), (4, 2));
    assert_eq!(
        m.l.text(ids::EXPORT_OFFLINE),
        "2 Bilder offline, werden übersprungen."
    );
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    assert_eq!(lade_aufrufe(&m.l, 2) + lade_aufrufe(&m.l, 3), 0);
    antworte_edit(&mut m.l, 1);
    antworte_edit(&mut m.l, 4);
    m.l.laufen(1);
    assert_eq!(gestartet(&m.export), vec![fotos(&[1, 4])]);
}

// ----- Dialog -----

#[test]
fn vorgabe_web_setzt_felder() {
    let mut m = mit(2, HashMap::new(), None);
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_PRESET_TIFF);
    m.l.laufen(1);
    let d = m.l.a().export_dialog().unwrap();
    assert_eq!(d.preset, Some(Preset::Tiff16));
    assert_eq!(d.opts.format, Format::Tiff { deflate: true });
    assert!(m.l.gibt(ids::EXPORT_TIFF_COMPRESSION));
    assert!(!m.l.gibt(ids::EXPORT_QUALITY));
    m.l.klick_id(ids::EXPORT_PRESET_WEB);
    m.l.laufen(1);
    let d = m.l.a().export_dialog().unwrap();
    assert_eq!(d.preset, Some(Preset::Web));
    assert_eq!(d.opts, Preset::Web.options(Target::BesideOriginal));
    assert_eq!((d.quality, d.long_edge), (85, 2048));
    assert!(m.l.gibt(ids::EXPORT_QUALITY));
}

#[test]
fn feld_aendern_hebt_vorgabe_auf() {
    let mut m = mit(2, HashMap::new(), None);
    strg_e(&mut m.l);
    assert_eq!(m.l.a().export_dialog().unwrap().preset, Some(Preset::Web));
    m.l.waehle(ids::EXPORT_FORMAT, strings::EXPORT_FORMAT_PNG);
    m.l.laufen(1);
    let d = m.l.a().export_dialog().unwrap();
    assert_eq!(d.opts.format, Format::Png);
    assert_eq!(d.preset, None);
    m.l.klick_id(ids::EXPORT_PRESET_FULL);
    m.l.klick_id(ids::EXPORT_SIZE_LONG_EDGE);
    m.l.laufen(1);
    let d = m.l.a().export_dialog().unwrap();
    assert_eq!(d.opts.size, Size::LongEdge(2048));
    assert_eq!(d.preset, None);
    m.l.klick_id(ids::EXPORT_PRESET_FULL);
    m.l.klick_id(ids::EXPORT_META_NONE);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_dialog().unwrap().preset, None);
}

#[test]
fn letzte_werte_in_settings() {
    let dir = TempDir::new("n8-export-settings");
    let pfad = dir.join("settings.toml");
    let mut m = mit(2, HashMap::new(), None);
    let s = m.l.a().settings.clone();
    m.l.app().set_settings(s, Some(pfad.clone()));
    // Langsames Schreiben (fsync auf voller Platte) nachstellen: der Test
    // darf die Datei erst nach dem Schreiber lesen.
    m.l.app().settings_writer.__set_write_delay(200);
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_PRESET_TIFF);
    m.l.klick_id(ids::EXPORT_META_NONE);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    m.l.spaeter(1_100);
    m.l.laufen(2);
    // `tick` hat den Stand an `lumen-settings` abgegeben; geschrieben wird
    // dort asynchron (APPEDITOR-12) -> auf den Schreiber warten.
    let w = &m.l.a().settings_writer;
    assert!(
        w.wait_idle(std::time::Duration::from_secs(10)),
        "settings.toml nicht geschrieben"
    );
    assert!(!w.pending(), "Stand nicht abgegeben");
    let text = std::fs::read_to_string(&pfad).expect("settings.toml");
    assert!(text.contains("[export]"), "{text}");
    let (geladen, fehler) = Settings::load(Some(&pfad));
    assert!(fehler.is_none(), "{fehler:?}");
    let e = geladen.export.clone();
    assert_eq!(e.options().format, Format::Tiff { deflate: true }, "{text}");
    assert_eq!(e.options().size, Size::Original);
    // Neuer Start liest die Werte.
    let mut neu = mit_einstellungen(2, HashMap::new(), None, Box::new(move |s| s.export = e));
    strg_e(&mut neu.l);
    let d = neu.l.a().export_dialog().unwrap();
    assert_eq!(d.opts.format, Format::Tiff { deflate: true });
    assert_eq!(d.opts.meta, lumen_export::MetaMode::None);
    assert_eq!(d.preset, None);
}

#[test]
fn karte_als_fester_ordner_gesperrt() {
    let mut m = mit(
        2,
        HashMap::new(),
        Some(PathBuf::from("/media/karte/Export")),
    );
    m.l.fake.push(CatalogEvent::CardDetected(CardInfo {
        id: CardId("k1".into()),
        label: "NIKON".into(),
        root: PathBuf::from("/media/karte"),
    }));
    m.l.laufen(1);
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_TARGET_FIXED);
    m.l.warte("Ordner gewaehlt", |l| {
        l.a().export_dialog().is_some_and(|d| d.fixed())
    });
    m.l.laufen(1);
    assert!(m.l.a().export_dialog().unwrap().card_target);
    assert_eq!(
        m.l.text(ids::EXPORT_CARD_TARGET),
        "Exportieren auf die Speicherkarte ist nicht möglich."
    );
    assert!(m.l.aus(ids::EXPORT_CONFIRM));
    // Enter exportiert nicht.
    m.l.taste(Key::Enter, Modifiers::NONE);
    assert!(m.l.a().export_dialog().is_some());
    // Neben dem Original: erlaubt; die Kartenwurzeln gehen an den Export.
    m.l.klick_id(ids::EXPORT_TARGET_BESIDE);
    m.l.laufen(1);
    assert!(!m.l.aus(ids::EXPORT_CONFIRM));
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    antworte_edit(&mut m.l, 1);
    m.l.laufen(1);
    let s = m.export.0.lock().unwrap();
    assert_eq!(s.card_roots, vec![PathBuf::from("/media/karte")]);
    assert_eq!(s.started[0].2.target, Target::BesideOriginal);
}

#[test]
fn enter_exportiert_esc_schliesst() {
    let mut m = mit(2, HashMap::new(), None);
    strg_e(&mut m.l);
    assert!(m.l.a().export_dialog().is_some());
    m.l.taste(Key::Escape, Modifiers::NONE);
    assert!(m.l.a().export_dialog().is_none());
    assert_eq!(lade_aufrufe(&m.l, 1), 0);
    strg_e(&mut m.l);
    m.l.taste(Key::Enter, Modifiers::NONE);
    assert!(m.l.a().export_dialog().is_none());
    assert_eq!(lade_aufrufe(&m.l, 1), 1);
    antworte_edit(&mut m.l, 1);
    m.l.laufen(1);
    assert_eq!(gestartet(&m.export), vec![fotos(&[1])]);
}

/// Review Fixrunde 1: Live wartet auf das Vollbild; wechselt das Bild
/// vorher (Autosave laeuft noch), geht der letzte Stand im Speicher in den
/// Stapel, nicht ein neu gelesener.
#[test]
fn wechsel_vor_vollbild_exportiert_stand_im_speicher() {
    let d = TempDir::new("n8-export-wechsel");
    let mut m = mit(3, echte_zeilen(d.path(), &[1, 2, 3]), None);
    im_editor(&mut m.l, 1);
    bis_vollbild(&mut m.l);
    m.l.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    m.l.laufen(1);
    m.l.app().__forget_full_image();
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(2);
    assert_eq!(m.l.a().export_waiting(), 1, "wartet auf das Vollbild");
    assert!(gestartet(&m.export).is_empty());
    // Autosave faellig: Schreibauftrag laeuft, dann weiter bearbeiten.
    m.l.uhr.advance(1_300);
    m.l.laufen(1);
    m.l.app().set_adjustment(AdjustmentKey::Exposure, 0.8);
    m.l.laufen(1);
    assert!(gestartet(&m.export).is_empty());
    // Bildwechsel vor dem Vollbild.
    m.l.app().open_catalog_image(ImageId(2));
    m.l.laufen(1);
    m.l.warte("gestartet", |l| l.a().export_waiting() == 0);
    assert_eq!(lade_aufrufe(&m.l, 1), 1, "Stand nicht neu gelesen");
    let s = m.export.0.lock().unwrap();
    let item = &s.items[0][0];
    assert_eq!(item.path, d.path().join("b1.jpg"));
    assert!(item.live.is_none() && item.catalog.is_none());
    assert_eq!(
        item.state.as_ref().expect("Stand").adjustments.exposure,
        0.8
    );
}

/// Abschluss-Review R2 app-data 3: scheitert das Neu-Dekodieren des
/// abgegebenen Vollbilds (Datei weg), meldet der Editor es, und ein Export
/// des offenen Bildes laeuft ueber die Datei mit dem Stand im Speicher,
/// statt ohne Meldung zu warten.
#[test]
fn neu_decode_gescheitert_export_ueber_datei() {
    let d = TempDir::new("r2-refill-fehler");
    let mut m = mit(1, echte_zeilen(d.path(), &[1]), None);
    im_editor(&mut m.l, 1);
    bis_vollbild(&mut m.l);
    m.l.app().set_adjustment(AdjustmentKey::Exposure, 0.4);
    m.l.laufen(1);
    // Vollbild abgegeben (wie nach der Lupe), die Datei ist inzwischen weg.
    std::fs::remove_file(d.path().join("b1.jpg")).unwrap();
    m.l.app().__reload_full();
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    m.l.warte("Neu-Decode gescheitert", |l| {
        l.a().session().is_some_and(|s| s.full_lost)
    });
    m.l.laufen(1);
    assert!(
        m.l.text(ids::EDITOR_ERROR)
            .starts_with(strings::ERR_FULL_RELOAD_PREFIX),
        "{}",
        m.l.text(ids::EDITOR_ERROR)
    );
    m.l.warte("gestartet", |l| l.a().export_waiting() == 0);
    let s = m.export.0.lock().unwrap();
    let item = &s.items[0][0];
    assert_eq!(item.path, d.path().join("b1.jpg"));
    assert!(item.live.is_none(), "kein Vollbild im Speicher");
    assert_eq!(
        item.state.as_ref().expect("Stand").adjustments.exposure,
        0.4
    );
}

// ----- Jobleiste, Ende, Beenden -----

#[test]
fn jobleiste_zeigt_export_und_abbruch() {
    let mut m = mit(2, HashMap::new(), None);
    let job = ein_export(&mut m);
    m.export.push(ExportEvent::Progress(ExportProgress {
        job,
        done: 1,
        total: 3,
        failed: 0,
    }));
    m.l.laufen(1);
    assert!(m.l.gibt(ids::JOB_BAR));
    assert_eq!(m.l.text(&ids::export_job(job)), "Export 1/3");
    m.l.klick_id(&ids::export_job_cancel(job));
    m.l.laufen(1);
    assert_eq!(m.export.0.lock().unwrap().cancelled, vec![job]);
    // Auch im Editor.
    let d = TempDir::new("n8-export-leiste");
    let mut e = mit(1, echte_zeilen(d.path(), &[1]), None);
    let job = ein_export_editor(&mut e);
    e.export.push(ExportEvent::Progress(ExportProgress {
        job,
        done: 0,
        total: 1,
        failed: 0,
    }));
    e.l.laufen(1);
    assert_eq!(e.l.a().view(), MainView::Editor);
    assert_eq!(e.l.text(&ids::export_job(job)), "Export 0/1");
}

fn ein_export_editor(m: &mut Mit) -> ExportJobId {
    im_editor(&mut m.l, 1);
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.warte("gestartet", |l| l.a().export_waiting() == 0);
    m.l.laufen(1);
    assert_eq!(gestartet(&m.export).len(), 1);
    ExportJobId(1)
}

#[test]
fn fehlerliste_nach_ende() {
    let mut m = mit(2, HashMap::new(), None);
    let job = ein_export(&mut m);
    m.export.push(ExportEvent::ItemFailed {
        job,
        path: PathBuf::from("/fotos/b1.jpg"),
        error: ExportError::DiskFull,
    });
    m.export.push(ExportEvent::ItemDone {
        job,
        path: PathBuf::from("/fotos/b2.jpg"),
        out: PathBuf::from("/fotos/Export/b2.jpg"),
        hint: StartHint::SidecarNewer,
        catalog: true,
    });
    m.export.push(ExportEvent::Finished {
        job,
        done: 1,
        failed: 1,
        out_dirs: vec![PathBuf::from("/fotos/Export")],
        cancelled: false,
    });
    m.export.set_running(false);
    m.l.laufen(1);
    assert_eq!(m.l.text(ids::EXPORT_DONE), "1 exportiert, 1 Fehler");
    m.l.klick_id(ids::EXPORT_DONE);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_result_open(), Some(job));
    assert!(m.l.gibt(ids::EXPORT_ERRORS));
    assert!(m.l.hat_text("/fotos/b1.jpg – Kein Platz mehr am Ziel"));
    assert!(
        m.l.hat_text("/fotos/b2.jpg – Begleitdatei neuer als Katalog, Katalogstand exportiert")
    );
    m.l.klick_id(ids::EXPORT_ERRORS_CLOSE);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_result_open(), None);
    // Ordner oeffnen, dann Meldung schliessen.
    m.l.klick_id(ids::EXPORT_OPEN_FOLDER);
    m.l.laufen(1);
    assert_eq!(
        *m.zeigen.0.lock().unwrap(),
        vec![PathBuf::from("/fotos/Export")]
    );
    m.l.klick_id(ids::EXPORT_DONE_CLOSE);
    m.l.laufen(1);
    assert!(!m.l.gibt(ids::EXPORT_DONE));
    assert!(m.l.a().export_jobs().jobs().is_empty());
}

/// E14: defekte bzw. unlesbare Begleitdatei = Hinweis, Text je nach
/// Startstand (Katalog oder Standard); fremdes Bild ohne Hinweis.
#[test]
fn hinweis_begleitdatei_defekt() {
    let mut m = mit(2, HashMap::new(), None);
    let job = ein_export(&mut m);
    for (n, hint, catalog) in [
        (1, StartHint::SidecarBroken, true),
        (2, StartHint::SidecarUnreadable, false),
        (3, StartHint::SidecarOtherImage, true),
    ] {
        m.export.push(ExportEvent::ItemDone {
            job,
            path: PathBuf::from(format!("/fotos/b{n}.jpg")),
            out: PathBuf::from(format!("/fotos/Export/b{n}.jpg")),
            hint,
            catalog,
        });
    }
    m.export.push(ExportEvent::Finished {
        job,
        done: 3,
        failed: 0,
        out_dirs: vec![PathBuf::from("/fotos/Export")],
        cancelled: false,
    });
    m.l.laufen(1);
    assert_eq!(m.l.text(ids::EXPORT_DONE), "3 Bilder exportiert");
    m.l.klick_id(ids::EXPORT_DONE);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_result_open(), Some(job));
    assert!(
        m.l.hat_text("/fotos/b1.jpg – Begleitdatei defekt oder unlesbar, Katalogstand exportiert")
    );
    assert!(m.l.hat_text(
        "/fotos/b2.jpg – Begleitdatei defekt oder unlesbar, Standardeinstellungen exportiert"
    ));
    assert_eq!(
        m.l.texte_in(ids::EXPORT_ERRORS)
            .iter()
            .filter(|t| t.starts_with("/fotos/b3.jpg"))
            .count(),
        0
    );
    // Esc schliesst die Liste (Esc-Stapel, Task 8).
    m.l.taste(Key::Escape, Modifiers::NONE);
    assert_eq!(m.l.a().export_result_open(), None);
    assert!(!m.l.gibt(ids::EXPORT_ERRORS));
}

#[test]
fn erfolg_meldung_ohne_liste() {
    let mut m = mit(2, HashMap::new(), None);
    let job = ein_export(&mut m);
    m.export.push(ExportEvent::Finished {
        job,
        done: 12,
        failed: 0,
        out_dirs: vec![PathBuf::from("/fotos/Export")],
        cancelled: false,
    });
    m.l.laufen(1);
    assert_eq!(m.l.text(ids::EXPORT_DONE), "12 Bilder exportiert");
    m.l.klick_id(ids::EXPORT_DONE);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_result_open(), None);
}

#[test]
fn beenden_fragt_bei_laufendem_export() {
    let mut m = mit(2, HashMap::new(), None);
    let job = ein_export(&mut m);
    m.export.push(ExportEvent::Progress(ExportProgress {
        job,
        done: 5,
        total: 12,
        failed: 0,
    }));
    m.l.laufen(1);
    m.l.app().dispatch(cmd::FILE_QUIT);
    m.l.laufen(1);
    assert!(m.l.gibt(ids::EXPORT_QUIT_DIALOG));
    assert!(m.l.hat_text("Export läuft (5 / 12). Beenden bricht ihn ab."));
    // Esc: weiter exportieren.
    m.l.taste(Key::Escape, Modifiers::NONE);
    assert_eq!(m.l.a().export_quit_question(), None);
    assert!(!m.l.gibt(ids::EXPORT_QUIT_DIALOG));
    // „Abbrechen“ ebenso.
    m.l.app().dispatch(cmd::FILE_QUIT);
    m.l.laufen(1);
    m.l.klick_id(ids::EXPORT_QUIT_CANCEL);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_quit_question(), None);
    assert!(m.export.0.lock().unwrap().cancelled.is_empty());
    // „Trotzdem beenden“ bricht den Export ab.
    m.l.app().dispatch(cmd::FILE_QUIT);
    m.l.laufen(1);
    m.l.klick_id(ids::EXPORT_QUIT_ANYWAY);
    m.l.laufen(1);
    assert_eq!(m.export.0.lock().unwrap().cancelled, vec![job]);
}

/// N8 I3: ein bestaetigter Stapel, der noch auf den Katalogstand bzw. das
/// Vollbild wartet, steht als „Export wartet“ in der Jobleiste (mit
/// Abbrechen) und haelt das Beenden mit der Rueckfrage auf.
#[test]
fn wartender_export_sichtbar_und_beenden_fragt() {
    let mut m = mit(2, HashMap::new(), None);
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_waiting(), 1);
    assert!(gestartet(&m.export).is_empty(), "wartet auf load_edit");
    assert!(m.l.gibt(ids::JOB_BAR));
    assert_eq!(m.l.text(&ids::export_waiting(1)), "Export wartet 0/1");
    // Beenden fragt, obwohl der Export-Thread noch nichts hat.
    m.l.app().dispatch(cmd::FILE_QUIT);
    m.l.laufen(1);
    assert!(m.l.gibt(ids::EXPORT_QUIT_DIALOG));
    assert!(m.l.hat_text("Export läuft (0 / 1). Beenden bricht ihn ab."));
    m.l.klick_id(ids::EXPORT_QUIT_CANCEL);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_waiting(), 1, "weiter warten");
    // Abbrechen in der Jobleiste verwirft den Stapel; eine spaete Antwort
    // startet nichts.
    m.l.klick_id(&ids::export_waiting_cancel(1));
    m.l.laufen(1);
    assert_eq!(m.l.a().export_waiting(), 0);
    assert!(!m.l.gibt(&ids::export_waiting(1)));
    antworte_edit(&mut m.l, 1);
    m.l.laufen(1);
    assert!(gestartet(&m.export).is_empty());
    // „Trotzdem beenden“ verwirft wartende Stapel.
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_waiting(), 1);
    m.l.app().dispatch(cmd::FILE_QUIT);
    m.l.laufen(1);
    m.l.klick_id(ids::EXPORT_QUIT_ANYWAY);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_waiting(), 0);
}

/// N8 I3 im Editor: Strg+E, während das Vollbild fehlt (abgegeben).
#[test]
fn wartender_export_im_editor_sichtbar() {
    let d = TempDir::new("n8-export-wartet-editor");
    let mut m = mit(1, echte_zeilen(d.path(), &[1]), None);
    im_editor(&mut m.l, 1);
    bis_vollbild(&mut m.l);
    m.l.app().__forget_full_image();
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    assert_eq!(m.l.a().export_waiting(), 1, "wartet auf das Vollbild");
    assert_eq!(m.l.a().view(), MainView::Editor);
    assert_eq!(m.l.text(&ids::export_waiting(1)), "Export wartet 0/1");
    m.l.app().dispatch(cmd::FILE_QUIT);
    m.l.laufen(1);
    assert!(m.l.gibt(ids::EXPORT_QUIT_DIALOG));
}

/// N11 Task 1: der Haken hinterlaesst den Zustand wie `__reload_full`
/// (ohne Neu-Decode): kein Vollbild, `full_available` aus.
#[test]
fn vollbild_vergessen_setzt_zustand_wie_neu_decode() {
    let d = TempDir::new("n11-vergessen");
    let mut m = mit(1, echte_zeilen(d.path(), &[1]), None);
    im_editor(&mut m.l, 1);
    bis_vollbild(&mut m.l);
    let reloads = m.l.a().__full_reloads();
    m.l.app().__forget_full_image();
    m.l.laufen(2);
    assert!(!m.l.a().__has_full_image());
    assert!(
        !m.l.a().session().expect("Sitzung").full_available,
        "wie __reload_full"
    );
    assert_eq!(m.l.a().__full_reloads(), reloads, "kein Neu-Decode");
}

/// N11 Task 1: ohne Vollbild bricht der Haken laut ab.
#[test]
#[should_panic(expected = "erst auf full_available warten")]
fn vollbild_vergessen_ohne_vollbild_bricht_ab() {
    let d = TempDir::new("n11-vergessen-ohne");
    let mut m = mit(1, echte_zeilen(d.path(), &[1]), None);
    m.l.app().__forget_full_image();
}

/// Review Minor 1: endet ein neuer Stapel, verschwindet die Meldung eines
/// aelteren mit Fehlern nicht still; sie erscheint nach dem Schliessen der
/// neueren. Reine Erfolgsmeldungen aelterer Stapel schliessen weiter.
#[test]
fn aeltere_fehlermeldung_bleibt() {
    let mut m = mit(2, HashMap::new(), None);
    let erster = ein_export(&mut m);
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    antworte_edit(&mut m.l, 1);
    m.l.laufen(1);
    assert_eq!(gestartet(&m.export).len(), 2);
    let zweiter = ExportJobId(2);
    m.export.push(ExportEvent::ItemFailed {
        job: erster,
        path: PathBuf::from("/fotos/b1.jpg"),
        error: ExportError::DiskFull,
    });
    m.export.push(ExportEvent::Finished {
        job: erster,
        done: 0,
        failed: 1,
        out_dirs: Vec::new(),
        cancelled: false,
    });
    m.l.laufen(1);
    m.export.push(ExportEvent::Finished {
        job: zweiter,
        done: 1,
        failed: 0,
        out_dirs: vec![PathBuf::from("/fotos/Export")],
        cancelled: false,
    });
    m.l.laufen(1);
    assert!(
        m.l.a().export_jobs().get(erster).is_some(),
        "Fehlerbericht weg"
    );
    assert_eq!(m.l.text(ids::EXPORT_DONE), "1 Bild exportiert");
    m.l.klick_id(ids::EXPORT_DONE_CLOSE);
    m.l.laufen(1);
    assert_eq!(m.l.text(ids::EXPORT_DONE), "0 exportiert, 1 Fehler");
    m.l.klick_id(ids::EXPORT_DONE);
    m.l.laufen(1);
    assert!(m.l.hat_text("/fotos/b1.jpg – Kein Platz mehr am Ziel"));
    // Erfolgsmeldung eines aelteren Stapels schliesst beim naechsten Ende.
    let mut e = mit(2, HashMap::new(), None);
    let a = ein_export(&mut e);
    strg_e(&mut e.l);
    e.l.klick_id(ids::EXPORT_CONFIRM);
    e.l.laufen(1);
    antworte_edit(&mut e.l, 1);
    e.l.laufen(1);
    for job in [a, ExportJobId(2)] {
        e.export.push(ExportEvent::Finished {
            job,
            done: 1,
            failed: 0,
            out_dirs: Vec::new(),
            cancelled: false,
        });
        e.l.laufen(1);
    }
    assert!(e.l.a().export_jobs().get(a).is_none());
}

/// Review Minor 8: ein vorzeitig abgebrochener Stapel meldet sich nicht wie
/// ein erfolgreicher; Abbruch nach dem letzten Bild schon.
#[test]
fn abbruch_meldet_abgebrochen() {
    let mut m = mit(2, HashMap::new(), None);
    let job = ein_export(&mut m);
    m.export.push(ExportEvent::Progress(ExportProgress {
        job,
        done: 3,
        total: 12,
        failed: 0,
    }));
    m.export.push(ExportEvent::Finished {
        job,
        done: 3,
        failed: 0,
        out_dirs: vec![PathBuf::from("/fotos/Export")],
        cancelled: true,
    });
    m.l.laufen(1);
    assert_eq!(
        m.l.text(ids::EXPORT_DONE),
        "Abgebrochen: 3 von 12 exportiert"
    );
    assert_eq!(
        lumen::library::job_bar::export_done_text(3, 1, 12, true),
        "Abgebrochen: 3 von 12 exportiert, 1 Fehler"
    );
    assert_eq!(
        lumen::library::job_bar::export_done_text(12, 0, 12, true),
        "12 Bilder exportiert"
    );
}

// ----- Test-IDs -----

/// Alle Export-IDs erscheinen mit AccessKit-Namen (Szenario zu `EXPORT` in
/// `tests/ui_ids.rs`).
#[test]
fn testids_vollstaendig() {
    let pruefe = |l: &L, liste: &[&str]| {
        let ohne: Vec<&str> = liste
            .iter()
            .copied()
            .filter(|id| !l.gibt(id) || l.text(id).trim().is_empty())
            .collect();
        assert!(ohne.is_empty(), "fehlt oder ohne Namen: {ohne:?}");
    };
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.volume_id = VolumeId(2);
    z.insert(2, r);
    let mut m = mit(3, z, Some(PathBuf::from("/media/karte/x")));
    m.l.fake.push(CatalogEvent::Volumes(vec![VolumeStatus {
        id: VolumeId(2),
        label: None,
        online: false,
        mount_path: PathBuf::from("/v2"),
        kind: VolumeKind::Removable,
        is_card: false,
    }]));
    m.l.fake.push(CatalogEvent::CardDetected(CardInfo {
        id: CardId("k1".into()),
        label: "NIKON".into(),
        root: PathBuf::from("/media/karte"),
    }));
    m.l.laufen(1);
    waehle(&mut m.l, &[1, 2]);
    assert!(m.l.gibt(ids::BATCH_EXPORT));
    strg_e(&mut m.l);
    m.l.laufen(1);
    pruefe(
        &m.l,
        &[
            ids::EXPORT_DIALOG,
            ids::EXPORT_PRESET_WEB,
            ids::EXPORT_PRESET_FULL,
            ids::EXPORT_PRESET_TIFF,
            ids::EXPORT_FORMAT,
            ids::EXPORT_QUALITY,
            ids::EXPORT_SIZE_ORIGINAL,
            ids::EXPORT_SIZE_LONG_EDGE,
            ids::EXPORT_WIDTH,
            ids::EXPORT_META_CAMERA,
            ids::EXPORT_META_NONE,
            ids::EXPORT_TARGET_BESIDE,
            ids::EXPORT_TARGET_FIXED,
            ids::EXPORT_TARGET_FOLDER,
            ids::EXPORT_TARGET_PICK,
            ids::EXPORT_OFFLINE,
            ids::EXPORT_CANCEL,
            ids::EXPORT_CONFIRM,
        ],
    );
    m.l.klick_id(ids::EXPORT_PRESET_TIFF);
    m.l.klick_id(ids::EXPORT_TARGET_FIXED);
    m.l.warte("Ordner gewaehlt", |l| {
        l.a().export_dialog().is_some_and(|d| d.fixed())
    });
    m.l.laufen(1);
    pruefe(
        &m.l,
        &[ids::EXPORT_TIFF_COMPRESSION, ids::EXPORT_CARD_TARGET],
    );
    m.l.klick_id(ids::EXPORT_TARGET_BESIDE);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    antworte_edit(&mut m.l, 1);
    m.l.laufen(1);
    let job = ExportJobId(1);
    m.export.push(ExportEvent::Progress(ExportProgress {
        job,
        done: 0,
        total: 1,
        failed: 0,
    }));
    m.l.laufen(1);
    pruefe(&m.l, &[&ids::export_job(job), &ids::export_job_cancel(job)]);
    m.l.app().dispatch(cmd::FILE_QUIT);
    m.l.laufen(1);
    pruefe(
        &m.l,
        &[
            ids::EXPORT_QUIT_DIALOG,
            ids::EXPORT_QUIT_ANYWAY,
            ids::EXPORT_QUIT_CANCEL,
        ],
    );
    m.l.klick_id(ids::EXPORT_QUIT_CANCEL);
    m.export.push(ExportEvent::ItemFailed {
        job,
        path: PathBuf::from("/fotos/b1.jpg"),
        error: ExportError::Gpu("x".into()),
    });
    m.export.push(ExportEvent::Finished {
        job,
        done: 0,
        failed: 1,
        out_dirs: vec![PathBuf::from("/fotos/Export")],
        cancelled: false,
    });
    m.l.laufen(1);
    pruefe(&m.l, &[ids::EXPORT_DONE, ids::EXPORT_DONE_CLOSE]);
    m.l.klick_id(ids::EXPORT_DONE);
    m.l.laufen(1);
    pruefe(&m.l, &[ids::EXPORT_ERRORS, ids::EXPORT_ERRORS_CLOSE]);
    // „Ordner öffnen“ nur mit exportierten Bildern.
    m.l.klick_id(ids::EXPORT_ERRORS_CLOSE);
    m.l.klick_id(ids::EXPORT_DONE_CLOSE);
    m.l.laufen(1);
    let job = ein_export_weiterer(&mut m);
    m.export.push(ExportEvent::Finished {
        job,
        done: 1,
        failed: 0,
        out_dirs: vec![PathBuf::from("/fotos/Export")],
        cancelled: false,
    });
    m.l.laufen(1);
    pruefe(&m.l, &[ids::EXPORT_OPEN_FOLDER]);
}

/// Weiterer Stapel mit Bild 1 (Bild 2 ist im Szenario offline und wird
/// uebersprungen).
fn ein_export_weiterer(m: &mut Mit) -> ExportJobId {
    m.l.klick_kachel(1, Modifiers::NONE);
    m.l.laufen(1);
    let vorher = gestartet(&m.export).len();
    let geladen = lade_aufrufe(&m.l, 1);
    strg_e(&mut m.l);
    // Auswahl 1 und 2 (2 offline, uebersprungen) oder nur 1.
    assert!(m.l.a().export_dialog().is_some());
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    assert_eq!(lade_aufrufe(&m.l, 1), geladen + 1);
    antworte_edit(&mut m.l, 1);
    m.l.laufen(1);
    assert_eq!(gestartet(&m.export).len(), vorher + 1);
    ExportJobId(vorher as u64 + 1)
}

/// Review r2 APPLIBRARY-8: ein gescheiterter Export-Zeilenabruf (z. B.
/// `SQLITE_BUSY`) streicht die Bilder nicht sofort; erst nach drei
/// Fehlversuchen gelten sie als nicht lieferbar.
#[test]
fn export_zeilen_fehler_wiederholt() {
    let mut m = mit(600, HashMap::new(), None);
    m.l.export_zeilen_selbst = true;
    let alle: Vec<i64> = (1..=600).collect();
    m.l.app().__library_mut().selection_mut().select_all(&alle);
    strg_e(&mut m.l);
    assert_eq!(m.l.a().export_dialog().unwrap().count, 600);
    let abrufe = |l: &L| -> Vec<Vec<ImageId>> {
        l.fake
            .calls()
            .iter()
            .filter_map(|c| match c {
                Call::FetchRows(ids, g) if *g == u64::MAX => Some(ids.clone()),
                _ => None,
            })
            .collect()
    };
    let erst = abrufe(&m.l);
    assert_eq!(erst.len(), 1, "ein Abruf zur Zeit");
    let ziel = *erst[0].last().expect("nicht gecachte Zeile gefragt");
    for versuch in 1..=3 {
        m.l.fake.push(CatalogEvent::QueryFailed {
            generation: u64::MAX,
            msg: "database is locked".into(),
        });
        m.l.laufen(2);
        let n = abrufe(&m.l)
            .iter()
            .filter(|ids| ids.contains(&ziel))
            .count();
        if versuch < 3 {
            assert_eq!(n, versuch + 1, "Versuch {versuch}: erneut gefragt");
        } else {
            assert_eq!(n, 3, "nach drei Fehlern nicht mehr gefragt");
        }
    }
}

// ----- N7 Task 11 (R2 aus Task 10) -----

/// Export eines weggeblaetterten Katalogbildes, dessen eigener Stand noch
/// unbestaetigt liegt (Writer-Fehler): exportiert wird dieser Stand, nicht
/// die (aeltere) Antwort von `load_edit`, genau wie der Editor beim
/// erneuten Oeffnen.
#[test]
fn export_nimmt_eigenen_unbestaetigten_stand() {
    let d = TempDir::new("t11-export-eigen");
    let mut m = mit(3, echte_zeilen(d.path(), &[1, 2, 3]), None);
    m.l.fake.set_fail_edits(true);
    im_editor(&mut m.l, 1);
    m.l.app().set_adjustment(AdjustmentKey::Exposure, 0.7);
    m.l.laufen(1);
    // Wechsel schreibt die Datei; `upsert_edit` scheitert, der Stand bleibt
    // liegen.
    m.l.app().open_catalog_image(ImageId(2));
    m.l.laufen(1);
    antworte_edit(&mut m.l, 2);
    m.l.warte("Bild 2 bearbeitbar", |l| {
        l.a().session().and_then(|s| s.image_id) == Some(ImageId(2))
            && l.a().stage() == Stage::Editable
    });
    m.l.warte("upsert 1 gescheitert", |l| {
        l.a().edit_counters().failures == 1
    });
    m.l.app().dispatch(cmd::VIEW_LIBRARY);
    m.l.laufen(2);
    auswahl_leeren(&mut m.l);
    waehle(&mut m.l, &[1]);
    strg_e(&mut m.l);
    m.l.klick_id(ids::EXPORT_CONFIRM);
    m.l.laufen(1);
    antworte_edit(&mut m.l, 1);
    m.l.laufen(1);
    assert_eq!(gestartet(&m.export).len(), 1);
    let s = m.export.0.lock().unwrap();
    let item = &s.items[0][0];
    let (state, _) = item.catalog.as_ref().expect("eigener Stand");
    assert_eq!(state.adjustments.exposure, 0.7);
}

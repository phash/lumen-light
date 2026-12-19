//! YAML-Import und -Export der Presets (Plan N7 Task 13, Spec „YAML“):
//! Dateidialog ueber `FakeDialog`, Lesen und atomares Schreiben auf
//! `lumen-io`, Format ausschliesslich ueber lumen-core `profile_yaml`.
//! `FakeCatalog` mit echten JPEGs, `FakeRenderer`, Dateien in Scratch-Ordnern.

mod common;

use std::path::{Path, PathBuf};
use std::time::Instant;

use common::TempDir;
use common::fake_catalog::Call;
use common::fake_dialog::FakeDialog;
use common::library::{L, echte_bibliothek_mit};
use egui::{Key, Modifiers};
use egui_kittest::kittest::NodeT;
use lumen::app::DialogMissing;
use lumen::io_worker::{MAX_PROFILE_BYTES, read_profile};
use lumen::session::BannerKind;
use lumen::strings;
use lumen::ui::ids;
use lumen_catalog::{
    CatalogEvent, PresetBodyState, PresetDbError, PresetId, PresetOrigin, PresetRow,
};
use lumen_core::adjustments::Adjustments;
use lumen_core::editor::keys::cmd;
use lumen_core::presets::{PresetBody, default_presets, export_file_name};
use lumen_core::profile_yaml::{ProfileFile, parse_profile_yaml, serialize_profile_yaml};

// ----- Aufbau -----

struct T {
    l: L,
    d: FakeDialog,
    dir: TempDir,
}

fn mit_dialog(name: &str, editor: bool) -> T {
    let dir = TempDir::new(name);
    let d = FakeDialog::default();
    let port = d.clone();
    let mut l = echte_bibliothek_mit(
        &dir,
        1,
        |_| {},
        Box::new(move |deps| deps.file_dialog = Some(port.port())),
    );
    if editor {
        l.oeffne_editor(1);
    }
    T { l, d, dir }
}

/// Editor mit Bild 1 (bearbeitbar).
fn editor(name: &str) -> T {
    mit_dialog(name, true)
}

/// Nur die Bibliothek, kein Bild offen.
fn bibliothek(name: &str) -> T {
    mit_dialog(name, false)
}

fn row(id: i64, name: &str, body: PresetBodyState) -> PresetRow {
    PresetRow {
        id: PresetId(id),
        name: name.to_owned(),
        origin: PresetOrigin::Own,
        builtin_key: None,
        body,
        created_at: 0,
        updated_at: 0,
        remote: None,
    }
}

fn eigener_body() -> PresetBody {
    let mut adjustments = Adjustments::new_image();
    adjustments.exposure = 0.7;
    PresetBody {
        adjustments,
        masks: Vec::new(),
        geometry: None,
    }
}

fn profil_text(name: &str, b: &PresetBody) -> String {
    serialize_profile_yaml(&ProfileFile {
        name: name.to_owned(),
        adjustments: b.adjustments.clone(),
        masks: b.masks.clone(),
        geometry: b.geometry.clone(),
    })
}

impl T {
    /// Preset-Dialog per `P` oeffnen und mit `rows` beantworten.
    fn dialog(&mut self, rows: Vec<PresetRow>) {
        self.l.taste(Key::P, Modifiers::NONE);
        assert!(self.l.a().preset_dialog_open(), "Dialog offen");
        self.l.antworte_presets(rows);
        assert!(self.l.gibt(ids::PRESET_LIST));
    }

    fn fehler(&self) -> Option<String> {
        self.l.a().preset_dialog().and_then(|d| d.error.clone())
    }

    fn warte_fehler(&mut self) -> String {
        self.l.warte("Fehlertext im Dialog", |l| {
            l.a().preset_dialog().is_some_and(|d| d.error.is_some())
        });
        self.fehler().unwrap()
    }

    /// Fehlertext leeren und einen Frame zeichnen (der Fuss rutscht dabei
    /// nach oben; ein Klick nach alter Lage ginge daneben).
    fn fehler_weg(&mut self) {
        if let Some(d) = self.l.app().__preset_dialog_mut() {
            d.error = None;
        }
        self.l.laufen(1);
    }

    fn create_req(&self) -> Option<(String, PresetOrigin, u64)> {
        self.l.fake.calls().iter().rev().find_map(|c| match c {
            Call::CreatePreset(n, o, r) => Some((n.clone(), *o, *r)),
            _ => None,
        })
    }

    fn warte_create(&mut self) -> (String, PresetOrigin, u64) {
        self.l
            .warte("create_preset", |l| !l.fake.created_presets().is_empty());
        self.create_req().unwrap()
    }

    /// Datei im Scratch-Ordner anlegen.
    fn datei(&self, name: &str, inhalt: &[u8]) -> PathBuf {
        let p = self.dir.join(name);
        std::fs::write(&p, inhalt).unwrap();
        p
    }

    /// Import ueber den Dialog-Knopf mit `p` als Wahl.
    fn importiere(&mut self, p: &Path) {
        self.d.naechste_wahl(Ok(Some(p.to_path_buf())));
        self.l.klick_id(ids::PRESET_IMPORT_INPUT);
    }

    /// Wartet, bis der Importversuch fertig ist (Fehlertext oder Auftrag);
    /// gibt den Fehlertext zurueck.
    fn import_fehler(&mut self, p: &Path) -> String {
        self.importiere(p);
        let text = self.warte_fehler();
        assert!(self.l.fake.created_presets().is_empty(), "kein Preset");
        text
    }

    fn exportiere(&mut self, id: i64, ziel: &Path) {
        self.d.naechstes_ziel(Ok(Some(ziel.to_path_buf())));
        self.l.klick_id(&ids::preset_export(PresetId(id)));
    }
}

#[cfg(unix)]
fn ist_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[cfg(unix)]
fn chmod(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
}

// ----- Export -----

#[test]
fn export_dateiname_und_inhalt() {
    let mut t = editor("t13-export");
    let body = eigener_body();
    t.dialog(vec![row(
        21,
        "Mein Look / 2",
        PresetBodyState::Ok(body.clone()),
    )]);
    let ziel = t.dir.join("out.yaml");
    t.exportiere(21, &ziel);
    t.l.warte("Datei geschrieben", |_| ziel.exists());
    let calls = t.d.save_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1, export_file_name("Mein Look / 2"));
    assert_eq!(calls[0].1, "Mein_Look_2.yaml");
    assert_eq!(
        std::fs::read_to_string(&ziel).unwrap(),
        profil_text("Mein Look / 2", &body)
    );
    assert_eq!(t.fehler(), None);
    // Keine Temp-Datei bleibt liegen.
    let namen: Vec<String> = std::fs::read_dir(t.dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("out.yaml"))
        .collect();
    assert_eq!(namen, vec!["out.yaml".to_owned()]);
}

#[cfg(unix)]
#[test]
fn export_atomar_ziel_unberuehrt_bei_fehler() {
    if ist_root() {
        eprintln!("SKIP export_atomar_ziel_unberuehrt_bei_fehler (root)");
        return;
    }
    let mut t = editor("t13-export-ro");
    t.dialog(vec![row(
        21,
        "Mein Look",
        PresetBodyState::Ok(eigener_body()),
    )]);
    let ro = t.dir.join("ro");
    std::fs::create_dir(&ro).unwrap();
    let ziel = ro.join("alt.yaml");
    std::fs::write(&ziel, "alt").unwrap();
    chmod(&ro, 0o555);
    t.exportiere(21, &ziel);
    let text = t.warte_fehler();
    let inhalt = std::fs::read_to_string(&ziel).unwrap();
    let namen: Vec<_> = std::fs::read_dir(&ro)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    chmod(&ro, 0o755);
    assert!(
        text.starts_with(strings::PROFILE_WRITE_FAILED_PREFIX),
        "{text}"
    );
    assert!(
        text.len() > strings::PROFILE_WRITE_FAILED_PREFIX.len(),
        "mit Grund"
    );
    assert_eq!(inhalt, "alt", "Ziel unveraendert");
    assert_eq!(
        namen,
        vec![std::ffi::OsString::from("alt.yaml")],
        "keine Temp-Datei"
    );
}

#[cfg(not(unix))]
#[test]
fn export_atomar_ziel_unberuehrt_bei_fehler() {
    eprintln!("SKIP export_atomar_ziel_unberuehrt_bei_fehler (Windows)");
}

#[test]
fn export_beschaedigt_rohtext() {
    let mut t = editor("t13-export-roh");
    let roh_kaputt = "{\"adjustments\": {kaputt ü\n";
    let roh_neu = "{\"bodyVersion\": 2, \"adjustments\": {}}";
    t.dialog(vec![
        row(30, "Kaputt?", PresetBodyState::Damaged(roh_kaputt.into())),
        row(31, "CON", PresetBodyState::Newer(roh_neu.into())),
    ]);
    // Beschaedigt: Export bleibt moeglich (Spec „Datenmodell“).
    assert!(
        !common::by_test_id(&t.l.h, &ids::preset_export(PresetId(30)))
            .accesskit_node()
            .is_disabled()
    );
    for (id, roh, name) in [(30, roh_kaputt, "Kaputt?"), (31, roh_neu, "CON")] {
        let ziel = t.dir.join(format!("roh-{id}.yaml"));
        t.exportiere(id, &ziel);
        t.l.warte("Rohdaten geschrieben", |_| ziel.exists());
        assert_eq!(std::fs::read(&ziel).unwrap(), roh.as_bytes(), "{id}");
        assert_eq!(t.d.save_calls().last().unwrap().1, export_file_name(name));
    }
    assert_eq!(t.d.save_calls()[1].1, "_CON.yaml");
}

#[test]
fn export_ueber_menue_geladenes_preset() {
    let mut t = editor("t13-export-menue");
    assert!(
        !t.l.a()
            .commands
            .is_enabled(cmd::PRESETS_EXPORT_YAML, &t.l.a().command_env()),
        "ohne geladenes Preset aus"
    );
    // Preset 50 importieren -> geladen.
    let body = eigener_body();
    let p = t.datei("a.yaml", profil_text("Import", &body).as_bytes());
    t.dialog(Vec::new());
    t.importiere(&p);
    let (_, _, req) = t.warte_create();
    t.l.fake.push(CatalogEvent::PresetCreated {
        req,
        preset: row(50, "Import", PresetBodyState::Ok(body.clone())),
    });
    t.l.laufen(2);
    assert_eq!(t.l.a().loaded_preset_id(), Some(PresetId(50)));
    t.l.taste(Key::P, Modifiers::NONE);
    assert!(!t.l.a().preset_dialog_open());
    let ziel = t.dir.join("menue.yaml");
    t.d.naechstes_ziel(Ok(Some(ziel.clone())));
    assert_eq!(
        t.l.app().dispatch(cmd::PRESETS_EXPORT_YAML),
        Some(cmd::PRESETS_EXPORT_YAML)
    );
    t.l.laufen(1);
    t.l.antworte_presets(vec![row(50, "Import", PresetBodyState::Ok(body.clone()))]);
    t.l.warte("Datei geschrieben", |_| ziel.exists());
    assert_eq!(t.d.save_calls().last().unwrap().1, "Import.yaml");
    assert_eq!(
        std::fs::read_to_string(&ziel).unwrap(),
        profil_text("Import", &body)
    );
}

#[test]
fn export_auf_karte_abgelehnt() {
    let mut t = editor("t13-export-karte");
    let karte = t.dir.join("karte");
    std::fs::create_dir(&karte).unwrap();
    t.l.fake.set_card_target(karte.clone());
    t.dialog(vec![row(
        21,
        "Mein Look",
        PresetBodyState::Ok(eigener_body()),
    )]);
    let ziel = karte.join("x.yaml");
    t.exportiere(21, &ziel);
    let text = t.warte_fehler();
    assert_eq!(
        text,
        format!(
            "{}{}",
            strings::PROFILE_WRITE_FAILED_PREFIX,
            strings::IO_REASON_ON_CARD
        )
    );
    assert_eq!(
        std::fs::read_dir(&karte).unwrap().count(),
        0,
        "nichts auf der Karte"
    );
    // Nachlauf app-data 7: die Pruefung laeuft auf `lumen-io` (Wurzeln vom
    // Katalog ohne Dateizugriff), nie synchron ueber den Katalog in `logic()`.
    assert_eq!(t.l.fake.target_on_card_calls(), 0);
    assert_eq!(
        t.l.a().settings.presets.last_dir,
        None,
        "Karte nicht gemerkt"
    );
}

// ----- Import -----

#[test]
fn import_zu_gross_vor_dem_lesen() {
    let mut t = editor("t13-gross");
    t.dialog(Vec::new());
    let p = t.dir.join("gross.yaml");
    let f = std::fs::File::create(&p).unwrap();
    f.set_len(MAX_PROFILE_BYTES + 1).unwrap();
    drop(f);
    // Ohne Leserecht: der Text kommt trotzdem aus den Metadaten (vor dem
    // Lesen).
    #[cfg(unix)]
    let ohne_recht = !ist_root();
    #[cfg(unix)]
    if ohne_recht {
        chmod(&p, 0o000);
    }
    let text = t.import_fehler(&p);
    #[cfg(unix)]
    if ohne_recht {
        chmod(&p, 0o644);
    }
    assert_eq!(text, strings::PROFILE_TOO_LARGE);
    assert_eq!(text, "Datei zu groß (max. 256 KB für ein Profil).");
    // Genau die Grenze geht durch die Groessenpruefung.
    let ok = t.datei("grenze.yaml", &vec![b'#'; MAX_PROFILE_BYTES as usize]);
    assert_ne!(read_profile(&ok).unwrap_err(), strings::PROFILE_TOO_LARGE);
}

#[test]
fn import_kein_utf8() {
    let mut t = editor("t13-utf8");
    t.dialog(Vec::new());
    let p = t.datei(
        "bin.yaml",
        b"lumenProfile: 1\nname: \xff\xfe\nadjustments: {}\n",
    );
    let text = t.import_fehler(&p);
    assert_eq!(text, "Ungültige YAML-Datei.");
}

#[test]
fn import_n1_fehlertexte_unveraendert() {
    let mut t = editor("t13-n1");
    t.dialog(Vec::new());
    for (i, inhalt) in [
        "lumenProfile: 1\nname: x\nadjustments: {exposure: 7}\n",
        "lumenProfile: 2\nname: x\nadjustments: {}\n",
        "lumenProfile: 1\nname: x\nadjustments: {}\nmasks: 3\n",
        "a: [\n",
    ]
    .into_iter()
    .enumerate()
    {
        let p = t.datei(&format!("n1-{i}.yaml"), inhalt.as_bytes());
        let erwartet = parse_profile_yaml(inhalt).unwrap_err().to_string();
        let text = t.import_fehler(&p);
        assert_eq!(text, erwartet, "{inhalt}");
        if i == 0 {
            assert!(text.starts_with("Profil-Datei hat ungültige Anpassungen: "));
        }
        t.fehler_weg();
    }
}

#[test]
fn import_name_zu_lang() {
    let mut t = editor("t13-lang");
    t.dialog(Vec::new());
    let name = "x".repeat(81);
    let p = t.datei("lang.yaml", profil_text(&name, &eigener_body()).as_bytes());
    let text = t.import_fehler(&p);
    assert_eq!(text, "Name ist zu lang (max. 80 Zeichen).");
}

#[test]
fn import_name_vergeben() {
    let mut t = editor("t13-vergeben");
    t.dialog(Vec::new());
    let p = t.datei(
        "v.yaml",
        profil_text("Mein Look", &eigener_body()).as_bytes(),
    );
    t.importiere(&p);
    let (name, origin, req) = t.warte_create();
    assert_eq!((name.as_str(), origin), ("Mein Look", PresetOrigin::Yaml));
    t.l.fake.push(CatalogEvent::PresetFailed {
        req,
        err: PresetDbError::NameTaken,
    });
    t.l.laufen(2);
    assert_eq!(
        t.fehler().as_deref(),
        Some("Ein Preset mit diesem Namen existiert bereits.")
    );
    assert_eq!(t.l.a().loaded_preset_id(), None);
    assert!(
        t.l.a().preset_dialog().unwrap().busy.is_none(),
        "wieder frei"
    );
}

#[test]
fn import_im_editor_wird_loaded() {
    let mut t = editor("t13-loaded");
    t.dialog(Vec::new());
    let body = eigener_body();
    let p = t.datei("i.yaml", profil_text("  Importiert  ", &body).as_bytes());
    t.importiere(&p);
    let (name, origin, req) = t.warte_create();
    assert_eq!(name, "Importiert", "getrimmt");
    assert_eq!(origin, PresetOrigin::Yaml);
    assert_eq!(t.l.fake.created_presets()[0].1, body);
    assert!(
        t.l.a().preset_dialog().unwrap().busy.is_some(),
        "Auftrag laeuft"
    );
    t.l.fake.push(CatalogEvent::PresetCreated {
        req,
        preset: row(50, "Importiert", PresetBodyState::Ok(body)),
    });
    t.l.laufen(2);
    assert_eq!(t.l.a().loaded_preset_id(), Some(PresetId(50)));
    assert_eq!(t.l.a().announcement(), "Preset „Importiert“ importiert");
    assert!(t.l.gibt(&ids::preset_item(PresetId(50))), "in der Liste");
    assert_eq!(t.fehler(), None);
}

#[test]
fn import_aus_bibliothek_nur_ansage() {
    let mut t = bibliothek("t13-bibliothek");
    let body = eigener_body();
    let p = t.datei("b.yaml", profil_text("Aus Bibliothek", &body).as_bytes());
    t.d.naechste_wahl(Ok(Some(p)));
    assert_eq!(
        t.l.app().dispatch(cmd::PRESETS_IMPORT_YAML),
        Some(cmd::PRESETS_IMPORT_YAML)
    );
    let (name, origin, req) = t.warte_create();
    assert_eq!(
        (name.as_str(), origin),
        ("Aus Bibliothek", PresetOrigin::Yaml)
    );
    t.l.fake.push(CatalogEvent::PresetCreated {
        req,
        preset: row(51, "Aus Bibliothek", PresetBodyState::Ok(body)),
    });
    t.l.laufen(2);
    assert_eq!(
        t.l.a().library().announcement(),
        "Preset „Aus Bibliothek“ importiert"
    );
    assert_eq!(t.l.a().loaded_preset_id(), None);
    assert!(!t.l.a().preset_dialog_open());
}

#[test]
fn import_unbekannte_bloecke_toleriert() {
    let mut t = editor("t13-bloecke");
    t.dialog(Vec::new());
    let body = eigener_body();
    let mut text = profil_text("Mit Plugin", &body);
    text.push_str("plugins:\n  foo:\n    staerke: 3\n");
    let p = t.datei("p.yaml", text.as_bytes());
    t.importiere(&p);
    let (name, _, _) = t.warte_create();
    assert_eq!(name, "Mit Plugin");
    assert_eq!(t.l.fake.created_presets()[0].1, body);
    assert_eq!(t.fehler(), None);
}

#[test]
fn import_unlesbare_datei() {
    let mut t = editor("t13-unlesbar");
    t.dialog(Vec::new());
    // Nach dem Dialog geloescht.
    let weg = t.datei("weg.yaml", b"lumenProfile: 1\n");
    std::fs::remove_file(&weg).unwrap();
    let text = t.import_fehler(&weg);
    assert!(
        text.starts_with(strings::PROFILE_READ_FAILED_PREFIX),
        "{text}"
    );
    t.fehler_weg();
    // Ordner gewaehlt.
    let ordner = t.dir.join("ordner.yaml");
    std::fs::create_dir(&ordner).unwrap();
    let text = t.import_fehler(&ordner);
    assert!(
        text.starts_with(strings::PROFILE_READ_FAILED_PREFIX),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn import_ohne_leserecht() {
    if ist_root() {
        eprintln!("SKIP import_ohne_leserecht (root)");
        return;
    }
    let mut t = editor("t13-leserecht");
    t.dialog(Vec::new());
    let p = t.datei("r.yaml", profil_text("Geheim", &eigener_body()).as_bytes());
    chmod(&p, 0o000);
    let text = t.import_fehler(&p);
    chmod(&p, 0o644);
    assert!(
        text.starts_with(strings::PROFILE_READ_FAILED_PREFIX),
        "{text}"
    );
}

#[cfg(not(unix))]
#[test]
fn import_ohne_leserecht() {
    eprintln!("SKIP import_ohne_leserecht (Windows)");
}

#[test]
fn rundreise_default() {
    let mut t = editor("t13-rundreise");
    let d = &default_presets().presets[3];
    t.dialog(vec![PresetRow {
        id: PresetId(4),
        name: d.name.clone(),
        origin: PresetOrigin::Default,
        builtin_key: Some(d.key.clone()),
        body: PresetBodyState::Ok(d.body.clone()),
        created_at: 0,
        updated_at: 0,
        remote: None,
    }]);
    let ziel = t.dir.join("rund.yaml");
    t.exportiere(4, &ziel);
    t.l.warte("Datei geschrieben", |_| ziel.exists());
    t.importiere(&ziel);
    let (name, origin, _) = t.warte_create();
    assert_eq!(name, d.name);
    assert_eq!(origin, PresetOrigin::Yaml);
    assert_eq!(t.l.fake.created_presets()[0].1, d.body, "gleicher Body");
}

#[test]
fn last_dir_gemerkt() {
    let mut t = editor("t13-lastdir");
    assert_eq!(t.l.a().settings.presets.last_dir, None);
    t.dialog(vec![row(
        21,
        "Mein Look",
        PresetBodyState::Ok(eigener_body()),
    )]);
    let unter = t.dir.join("unter");
    std::fs::create_dir(&unter).unwrap();
    let p = unter.join("x.yaml");
    std::fs::write(&p, profil_text("Eins", &eigener_body())).unwrap();
    t.importiere(&p);
    t.warte_create();
    assert_eq!(t.d.pick_starts(), vec![None]);
    assert_eq!(
        t.l.a().settings.presets.last_dir.as_deref(),
        Some(unter.as_path())
    );
    // Naechster Dialog (Import und Export) startet dort.
    t.d.naechste_wahl(Ok(None));
    t.l.app().dispatch(cmd::PRESETS_IMPORT_YAML);
    let d = t.d.clone();
    t.l.warte("zweite Wahl", move |_| d.pick_starts().len() == 2);
    assert_eq!(t.d.pick_starts()[1].as_deref(), Some(unter.as_path()));
    // Export in einen anderen Ordner merkt diesen.
    let ziel_dir = t.dir.join("ziel");
    std::fs::create_dir(&ziel_dir).unwrap();
    let ziel = ziel_dir.join("e.yaml");
    t.exportiere(21, &ziel);
    let zd = ziel_dir.clone();
    t.l.warte("Datei geschrieben und Ordner gemerkt", move |l| {
        ziel.exists() && l.a().settings.presets.last_dir.as_deref() == Some(zd.as_path())
    });
    assert_eq!(
        t.d.save_calls().last().unwrap().0.as_deref(),
        Some(unter.as_path())
    );
    assert_eq!(
        t.l.a().settings.presets.last_dir.as_deref(),
        Some(ziel_dir.as_path())
    );
    // Rundreise ueber settings.toml.
    let datei = t.dir.join("settings.toml");
    std::fs::write(&datei, t.l.a().settings.to_toml()).unwrap();
    let (s, w) = lumen::settings::Settings::load(Some(&datei));
    assert_eq!(w, None);
    assert_eq!(s.presets.last_dir.as_deref(), Some(ziel_dir.as_path()));
}

/// Abschluss-Review Nachlauf 2 app-data 5: ist `lumen-io` weg, antwortet
/// der Ersatz ohne Kartenpruefung. Der Ordner wird dann nicht Startordner
/// des naechsten Dialogs (er koennte auf einer Karte liegen).
#[test]
fn export_ohne_io_merkt_ordner_nicht() {
    let mut t = editor("nl2-export-ohne-io");
    t.dialog(vec![row(
        21,
        "Mein Look",
        PresetBodyState::Ok(eigener_body()),
    )]);
    t.l.app().__io_stop_thread();
    let ziel_dir = t.dir.join("ziel");
    std::fs::create_dir(&ziel_dir).unwrap();
    let ziel = ziel_dir.join("e.yaml");
    t.exportiere(21, &ziel);
    let text = t.warte_fehler();
    assert_eq!(
        text,
        format!(
            "{}{}",
            strings::PROFILE_WRITE_FAILED_PREFIX,
            strings::IO_REASON_OTHER
        )
    );
    assert!(!ziel.exists());
    assert_eq!(
        t.l.a().settings.presets.last_dir,
        None,
        "ungeprueft nicht gemerkt"
    );
}

#[test]
fn dialog_fehlt_n3_banner() {
    let mut t = editor("t13-dialog-fehlt");
    t.dialog(vec![row(
        21,
        "Mein Look",
        PresetBodyState::Ok(eigener_body()),
    )]);
    t.d.naechste_wahl(Err(DialogMissing));
    t.l.klick_id(ids::PRESET_IMPORT_INPUT);
    t.l.warte("Banner", |l| {
        l.a().banner(BannerKind::DialogMissing).is_some()
    });
    assert_eq!(
        t.l.a().banner(BannerKind::DialogMissing).unwrap().text,
        strings::ERR_DIALOG_MISSING
    );
    assert!(t.l.fake.created_presets().is_empty());
    // Export ebenso.
    t.l.app().dismiss_banner(BannerKind::DialogMissing);
    t.d.naechstes_ziel(Err(DialogMissing));
    t.l.klick_id(&ids::preset_export(PresetId(21)));
    t.l.warte("Banner Export", |l| {
        l.a().banner(BannerKind::DialogMissing).is_some()
    });
}

#[test]
fn yaml_256kb_unter_500ms() {
    let dir = TempDir::new("t13-256kb");
    let mut text = profil_text("Gross", &eigener_body());
    text.push_str("extra:\n");
    let zeile = format!("  - {}\n", "abcdefghij".repeat(6));
    while text.len() + zeile.len() <= MAX_PROFILE_BYTES as usize {
        text.push_str(&zeile);
    }
    assert!(text.len() as u64 > MAX_PROFILE_BYTES - 100);
    let p = dir.join("gross.yaml");
    std::fs::write(&p, &text).unwrap();
    let start = Instant::now();
    let (name, body) = read_profile(&p).expect("gueltig");
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    eprintln!(
        "MESSUNG yaml_import_256kb: {ms:.2} ms ({} Bytes, Spec-Ziel 50 ms, Grenze 500 ms)",
        text.len()
    );
    assert_eq!(name, "Gross");
    assert_eq!(body, eigener_body());
    assert!(ms < 500.0, "{ms} ms");
}

// ----- Katalog nimmt den Auftrag nicht an (Uebertrag Task 12) -----

#[test]
fn writer_weg_kein_haengender_auftrag() {
    let mut t = editor("t13-writer-weg");
    t.dialog(Vec::new());
    t.l.fake.set_writer_gone(true);
    // Speichern (Task-12-Weg).
    t.l.klick_id(ids::PRESET_SAVE_NAME);
    t.l.schritt(|i| i.events.push(egui::Event::Text("Neu".into())));
    t.l.laufen(1);
    t.l.klick_id(ids::PRESET_SAVE_CONFIRM);
    t.l.laufen(2);
    assert_eq!(t.l.fake.count(|c| matches!(c, Call::CreatePreset(..))), 1);
    assert!(
        t.l.a().preset_dialog().unwrap().busy.is_none(),
        "nicht belegt"
    );
    assert_eq!(
        t.l.a().banner(BannerKind::Error).map(|b| b.text.as_str()),
        Some(PresetDbError::Busy.text())
    );
    // Import ueber denselben Weg.
    t.l.app().dismiss_banner(BannerKind::Error);
    let p = t.datei("w.yaml", profil_text("Weg", &eigener_body()).as_bytes());
    t.importiere(&p);
    t.l.warte("zweites create_preset", |l| {
        l.fake.count(|c| matches!(c, Call::CreatePreset(..))) == 2
    });
    t.l.laufen(1);
    assert!(
        t.l.a().preset_dialog().unwrap().busy.is_none(),
        "nicht belegt"
    );
    assert_eq!(
        t.l.a().banner(BannerKind::Error).map(|b| b.text.as_str()),
        Some(PresetDbError::Busy.text())
    );
    // Writer wieder da: Speichern geht wieder (kein haengender Auftrag).
    t.l.fake.set_writer_gone(false);
    t.l.klick_id(ids::PRESET_SAVE_CONFIRM);
    t.l.laufen(2);
    assert_eq!(t.l.fake.count(|c| matches!(c, Call::CreatePreset(..))), 3);
    assert!(t.l.a().preset_dialog().unwrap().busy.is_some(), "laeuft");
}

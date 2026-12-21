//! `settings.toml` (Spec „Einstellungen“, Plan Task 12).

mod common;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::TempDir;
use lumen::clock::{Clock, FakeClock};
use lumen::render::FakeRenderer;
use lumen::settings::{Settings, SettingsWriter};
use lumen::{AppDeps, LumenApp, strings};

#[test]
fn standardwerte() {
    let (s, warnung) = Settings::load(None);
    assert_eq!(warnung, None);
    assert!(s.single_key_shortcuts);
    assert_eq!(s.last_folder, None);
    assert!(s.sections.is_empty());
    assert!(s.section_open("builtin.light"));
    for zu in [
        "builtin.color",
        "builtin.hsl",
        "builtin.curve",
        "builtin.geometry",
        "builtin.lens",
    ] {
        assert!(!s.section_open(zu), "{zu} standardmaessig offen");
    }
    // Fehlende Datei: Standard ohne Warnung.
    let dir = TempDir::new("settings-fehlt");
    let (s2, w2) = Settings::load(Some(&dir.join("settings.toml")));
    assert_eq!(w2, None);
    assert_eq!(s2, s);
}

#[test]
fn unbekannte_schluessel_bleiben() {
    let dir = TempDir::new("settings-unbekannt");
    let p = dir.join("settings.toml");
    std::fs::write(
        &p,
        "foo = 1\nsingle_key_shortcuts = false\n\n[sections]\n\"builtin.hsl\" = true\n\n[plugin]\nbar = \"baz\"\n",
    )
    .unwrap();
    let (s, w) = Settings::load(Some(&p));
    assert_eq!(w, None);
    assert!(!s.single_key_shortcuts);
    assert!(s.section_open("builtin.hsl"));
    let text = s.to_toml();
    let t: toml::Table = text.parse().unwrap();
    assert_eq!(t["foo"].as_integer(), Some(1), "{text}");
    assert_eq!(t["plugin"]["bar"].as_str(), Some("baz"), "{text}");
    assert_eq!(t["single_key_shortcuts"].as_bool(), Some(false));
    // Rundreise ueber to_toml -> Datei -> load bleibt gleich.
    std::fs::write(&p, &text).unwrap();
    let (s2, _) = Settings::load(Some(&p));
    assert_eq!(s2, s);
    assert_eq!(s2.to_toml(), text);
}

#[test]
fn defekte_datei_standard_mit_warnung() {
    let dir = TempDir::new("settings-defekt");
    let p = dir.join("settings.toml");
    for kaputt in [
        "das ist [kein toml",
        "single_key_shortcuts = \"ja\"\n",
        "sections = 3\n",
        "[sections]\n\"builtin.light\" = 1\n",
        "last_folder = 5\n",
    ] {
        std::fs::write(&p, kaputt).unwrap();
        let (s, w) = Settings::load(Some(&p));
        let w = w.unwrap_or_else(|| panic!("keine Warnung fuer {kaputt:?}"));
        assert!(w.starts_with(strings::SETTINGS_DEFECT_PREFIX), "{w}");
        assert!(w.contains(&p.display().to_string()), "{w}");
        assert_eq!(s, Settings::default(), "{kaputt:?}");
    }
    // Der Ersatz schreibt eine gueltige Datei mit Standardwerten.
    let (s, _) = Settings::load(Some(&p));
    std::fs::write(&p, s.to_toml()).unwrap();
    assert_eq!(Settings::load(Some(&p)), (Settings::default(), None));
}

#[test]
fn sektion_gespeichert_schlaegt_standard() {
    let mut s = Settings::default();
    s.set_section("builtin.light", false);
    s.set_section("builtin.curve", true);
    assert!(!s.section_open("builtin.light"));
    assert!(s.section_open("builtin.curve"));
    let dir = TempDir::new("settings-sektion");
    let p = dir.join("settings.toml");
    std::fs::write(&p, s.to_toml()).unwrap();
    let (s2, _) = Settings::load(Some(&p));
    assert!(!s2.section_open("builtin.light"));
    assert!(s2.section_open("builtin.curve"));
    assert!(!s2.section_open("builtin.color"));
    // Letzter Ordner ueberlebt die Rundreise.
    let mut s3 = s2.clone();
    s3.set_last_folder(&dir.join("Ärger Ordner"));
    std::fs::write(&p, s3.to_toml()).unwrap();
    let (s4, _) = Settings::load(Some(&p));
    assert_eq!(s4.last_folder, Some(dir.join("Ärger Ordner")));
}

#[test]
fn entprellt_eine_sekunde() {
    let dir = TempDir::new("settings-entprellt");
    // Ordner existiert noch nicht: der Schreiber legt ihn an.
    let p = dir.join("lumen").join("settings.toml");
    let uhr = Arc::new(FakeClock::new(10_000));
    let mut w = SettingsWriter::new(Some(p.clone()), uhr.clone());
    let mut s = Settings::default();

    s.set_section("builtin.hsl", true);
    w.changed(&s);
    assert!(!w.tick().unwrap());
    uhr.advance(500);
    s.set_section("builtin.curve", true);
    w.changed(&s);
    uhr.advance(999);
    assert!(!w.tick().unwrap(), "zu frueh geschrieben");
    assert!(!p.exists());
    uhr.advance(1);
    assert_eq!(uhr.now(), 11_500);
    assert!(w.tick().unwrap(), "nach 1000 ms nicht abgegeben");
    assert!(
        w.wait_idle(Duration::from_secs(10)),
        "lumen-settings fertig"
    );
    assert_eq!(w.writes(), 1);
    assert!(!w.pending());
    let (geladen, _) = Settings::load(Some(&p));
    assert_eq!(geladen, s);
    // Kein weiterer Schreibvorgang ohne Aenderung.
    uhr.advance(5_000);
    assert!(!w.tick().unwrap());
    assert_eq!(w.writes(), 1);
    // flush_now schreibt sofort (Beenden).
    s.single_key_shortcuts = false;
    w.changed(&s);
    w.flush_now().unwrap();
    assert_eq!(w.writes(), 2);
    assert!(!w.pending());
    assert_eq!(Settings::load(Some(&p)).0, s);
    // Keine Temp-Dateien bleiben liegen.
    let rest: Vec<PathBuf> = std::fs::read_dir(p.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(rest, std::slice::from_ref(&p));
}

/// R2-APPEDITOR-6: `tick` (UI-Thread) gibt nur ab; das Schreiben mit
/// fsync laeuft auf `lumen-settings`. `flush_now` wartet und schreibt den
/// neuesten Stand.
#[test]
fn schreiben_blockiert_tick_nicht() {
    let dir = TempDir::new("settings-thread");
    let p = dir.join("settings.toml");
    let uhr = Arc::new(FakeClock::new(0));
    let mut w = SettingsWriter::new(Some(p.clone()), uhr.clone());
    w.__set_write_delay(500);
    let mut s = Settings::default();
    s.set_section("builtin.hsl", true);
    w.changed(&s);
    uhr.advance(1_000);
    let t0 = std::time::Instant::now();
    assert!(w.tick().unwrap());
    let dauer = t0.elapsed();
    assert!(
        dauer < Duration::from_millis(100),
        "tick blockierte {dauer:?}"
    );
    // Neuerer Stand, sofort beim Beenden: gewinnt.
    s.single_key_shortcuts = false;
    w.changed(&s);
    w.flush_now().unwrap();
    assert!(!w.pending());
    assert_eq!(Settings::load(Some(&p)).0, s);
    // Der aeltere Hintergrund-Stand ueberholt ihn nicht mehr.
    assert!(w.wait_idle(Duration::from_secs(10)));
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(Settings::load(Some(&p)).0, s);
}

/// R2-APPEDITOR-3: ungueltiges UTF-8 ist defekt, nicht unlesbar:
/// Standardwerte, Warnung „beschaedigt“, Schreiben erlaubt; vorher `.bak`.
#[test]
fn ungueltiges_utf8_gilt_als_defekt() {
    let dir = TempDir::new("settings-utf8");
    let p = dir.join("settings.toml");
    std::fs::write(&p, [0xFF, 0xFE, b'a']).unwrap();
    let (s, w, beschreibbar) = Settings::load_checked(Some(&p));
    assert_eq!(s, Settings::default());
    let w = w.expect("Warnung");
    assert!(w.starts_with(strings::SETTINGS_DEFECT_PREFIX), "{w}");
    assert!(beschreibbar);
    // Ueber die App: Aenderung + Beenden schreibt, die alte Datei liegt
    // als `.bak` daneben.
    let uhr = Arc::new(FakeClock::new(10_000));
    let u = uhr.clone();
    let p2 = p.clone();
    let mut h = egui_kittest::Harness::new_eframe(move |cc| {
        let (r, _) = FakeRenderer::new(&cc.egui_ctx);
        let mut deps = AppDeps::test(r, u);
        deps.settings_path = Some(p2);
        LumenApp::new(cc, deps)
    });
    let app = h.state_mut();
    app.update_settings(|s| s.set_section("builtin.hsl", true));
    let _ = app.exit_sync();
    drop(h);
    assert!(Settings::load(Some(&p)).0.section_open("builtin.hsl"));
    let bak = lumen::settings::backup_path(&p);
    assert_eq!(std::fs::read(&bak).unwrap(), vec![0xFF, 0xFE, b'a']);
}

#[test]
fn ohne_pfad_nur_im_speicher() {
    let uhr = Arc::new(FakeClock::new(0));
    let mut w = SettingsWriter::new(None, uhr.clone());
    w.changed(&Settings::default());
    uhr.advance(2_000);
    assert!(!w.tick().unwrap());
    w.flush_now().unwrap();
    assert_eq!(w.writes(), 0);
    assert!(!w.pending());
}

/// App-Verdrahtung (Review Task 12): egui zeichnet nur auf Anlass. Nach der
/// letzten Aenderung muss `tick_logic` selbst einen Frame zum Faelligkeits-
/// zeitpunkt bestellen, sonst wird erst bei der naechsten Eingabe geschrieben.
#[test]
fn app_bestellt_frame_zum_schreiben() {
    let dir = TempDir::new("settings-app-weckt");
    let p = dir.join("settings.toml");
    let uhr = Arc::new(FakeClock::new(10_000));
    let u = uhr.clone();
    let mut h = egui_kittest::Harness::new_eframe(|cc| {
        let (r, _) = FakeRenderer::new(&cc.egui_ctx);
        LumenApp::new(cc, AppDeps::test(r, u))
    });
    let ctx = h.ctx.clone();
    let wuensche: Arc<Mutex<Vec<Duration>>> = Arc::default();
    let w = wuensche.clone();
    ctx.set_repaint_observer(move |i| w.lock().unwrap().push(i.delay));
    let app = h.state_mut();
    app.set_settings(Settings::default(), Some(p.clone()));
    app.update_settings(|s| s.set_section("builtin.hsl", true));
    assert!(app.settings.section_open("builtin.hsl"));

    // Makro statt Closure: zwischen den Schritten wird `app` gelesen.
    macro_rules! schritt {
        ($vor:expr) => {{
            uhr.advance($vor);
            wuensche.lock().unwrap().clear();
            app.tick_logic(&ctx);
            std::mem::take(&mut *wuensche.lock().unwrap())
        }};
    }
    let w0 = schritt!(0);
    assert!(!p.exists(), "zu frueh geschrieben");
    assert!(
        w0.contains(&Duration::from_millis(1_000)),
        "kein Frame zum Schreiben bestellt: {w0:?}"
    );
    let w1 = schritt!(400);
    assert!(!p.exists());
    assert!(
        w1.contains(&Duration::from_millis(600)),
        "Restzeit nicht bestellt: {w1:?}"
    );
    let w2 = schritt!(600);
    assert!(app.settings_writer.wait_idle(Duration::from_secs(10)));
    assert!(p.exists(), "nach 1000 ms nicht geschrieben");
    assert!(w2.is_empty(), "nach dem Schreiben weiter geweckt: {w2:?}");
    assert!(Settings::load(Some(&p)).0.section_open("builtin.hsl"));
    // Ohne Aenderung bestellt tick_logic nichts.
    assert!(schritt!(5_000).is_empty());
}

/// APPEDITOR-10: nicht lesbare Datei (Rechte) wird in dieser Sitzung nicht
/// durch Standardwerte ersetzt. Als root laesst sich die Datei immer lesen:
/// dann gezaehlter SKIP.
#[cfg(unix)]
#[test]
fn unlesbar_wird_nicht_ueberschrieben() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("settings-unlesbar");
    let p = dir.join("settings.toml");
    let inhalt = "single_key_shortcuts = false\n\n[plugin]\nbar = \"baz\"\n";
    std::fs::write(&p, inhalt).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&p).is_ok() {
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        println!("SKIP unlesbar_wird_nicht_ueberschrieben (root)");
        return;
    }
    let (s, w, beschreibbar) = Settings::load_checked(Some(&p));
    assert_eq!(s, Settings::default());
    let w = w.expect("Warnung");
    assert!(w.starts_with(strings::SETTINGS_UNREADABLE_PREFIX), "{w}");
    assert!(!beschreibbar);
    // Ueber die App: Aenderung + Beenden schreibt nichts.
    let uhr = Arc::new(FakeClock::new(10_000));
    let u = uhr.clone();
    let p2 = p.clone();
    let mut h = egui_kittest::Harness::new_eframe(move |cc| {
        let (r, _) = FakeRenderer::new(&cc.egui_ctx);
        let mut deps = AppDeps::test(r, u);
        deps.settings_path = Some(p2);
        LumenApp::new(cc, deps)
    });
    let ctx = h.ctx.clone();
    let app = h.state_mut();
    app.update_settings(|s| s.set_section("builtin.hsl", true));
    uhr.advance(5_000);
    app.tick_logic(&ctx);
    let _ = app.exit_sync();
    drop(h);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), inhalt);
}

/// N9: `[net] server`, Standard `https://lumen.mr-development.de`,
/// `LUMEN_SERVER_URL` vor der Datei; der Standard wird nicht geschrieben.
#[test]
fn net_server_standard_datei_und_umgebung() {
    let (s, _) = Settings::load(None);
    assert_eq!(s.net.server, "https://lumen.mr-development.de");
    assert!(!s.to_toml().contains("[net]"), "Standard nicht geschrieben");
    let dir = TempDir::new("settings-net");
    let p = dir.join("settings.toml");
    std::fs::write(&p, "[net]\nserver = \"http://127.0.0.1:8000\"\n").unwrap();
    let (s, w) = Settings::load(Some(&p));
    assert_eq!(w, None);
    assert_eq!(s.net.server, "http://127.0.0.1:8000");
    assert!(s.to_toml().contains("server = \"http://127.0.0.1:8000\""));
    assert_eq!(s.net.effective_server(None), "http://127.0.0.1:8000");
    assert_eq!(s.net.effective_server(Some("  ")), "http://127.0.0.1:8000");
    assert_eq!(
        s.net.effective_server(Some("https://example.test")),
        "https://example.test"
    );
}

/// N10: `[update]` und `[onboarding]` laufen rund, Standard wird nicht geschrieben.
#[test]
fn update_und_onboarding_rundlauf() {
    let dir = TempDir::new("settings-n10");
    let p = dir.join("settings.toml");
    std::fs::write(
        &p,
        "[update]\ncheck = true\nlast_check_at = 1800000000\ndismissed = \"0.2.0\"\n\n[onboarding]\ndone = true\n",
    )
    .unwrap();
    let (s, w) = Settings::load(Some(&p));
    assert_eq!(w, None);
    assert_eq!(s.update.check, Some(true));
    assert_eq!(s.update.last_check_at, Some(1_800_000_000));
    assert_eq!(s.update.dismissed.as_deref(), Some("0.2.0"));
    assert!(s.onboarding.done);
    let text = s.to_toml();
    assert!(text.contains("[update]") && text.contains("[onboarding]"));
    std::fs::write(&p, &text).unwrap();
    let (s2, w2) = Settings::load(Some(&p));
    assert_eq!(w2, None);
    assert_eq!(s2, s);
}

#[test]
fn update_und_onboarding_standard_nicht_geschrieben() {
    let (s, _) = Settings::load(None);
    assert_eq!(s.update.check, None);
    assert!(!s.onboarding.done);
    let text = s.to_toml();
    assert!(!text.contains("[update]"), "{text}");
    assert!(!text.contains("[onboarding]"), "{text}");
}

#[test]
fn update_falscher_typ_warnt_und_nimmt_standard() {
    let dir = TempDir::new("settings-n10-typ");
    let p = dir.join("settings.toml");
    std::fs::write(&p, "[update]\ncheck = \"ja\"\n").unwrap();
    let (s, w) = Settings::load(Some(&p));
    assert!(w.is_some(), "Warnung erwartet");
    assert_eq!(s, Settings::default());
    std::fs::write(&p, "[onboarding]\ndone = 1\n").unwrap();
    let (s, w) = Settings::load(Some(&p));
    assert!(w.is_some());
    assert_eq!(s, Settings::default());
}

#[test]
fn update_und_onboarding_unbekannte_schluessel_bleiben() {
    let dir = TempDir::new("settings-n10-extra");
    let p = dir.join("settings.toml");
    std::fs::write(
        &p,
        "[update]\ncheck = false\nzukunft = 7\n\n[onboarding]\nseite = 2\n",
    )
    .unwrap();
    let (s, w) = Settings::load(Some(&p));
    assert_eq!(w, None);
    assert_eq!(s.update.check, Some(false));
    let text = s.to_toml();
    assert!(text.contains("zukunft = 7"), "{text}");
    assert!(text.contains("seite = 2"), "{text}");
    assert!(text.contains("check = false"), "{text}");
}

// N11: `[storage]` (Spec „Lumen-Ordner“).

#[test]
fn storage_dir_rundreise() {
    let dir = TempDir::new("settings-storage");
    let p = dir.join("settings.toml");
    let lumen_dir = dir.join("Lumen");
    let alt = dir.join("Alt");
    let alt_cache = dir.join("Alt").join("cache");
    // TOML-Literal-Strings ('...') kennen keine Escapes: Windows-Pfade bleiben heil.
    std::fs::write(
        &p,
        format!(
            "[storage]\ndir = '{}'\nmoved_from = '{}'\nmoved_from_cache = '{}'\nzukunft = 3\n",
            lumen_dir.display(),
            alt.display(),
            alt_cache.display()
        ),
    )
    .unwrap();
    let (s, w) = Settings::load(Some(&p));
    assert_eq!(w, None);
    assert_eq!(s.storage.dir.as_deref(), Some(lumen_dir.as_path()));
    assert_eq!(s.storage.moved_from.as_deref(), Some(alt.as_path()));
    assert_eq!(
        s.storage.moved_from_cache.as_deref(),
        Some(alt_cache.as_path())
    );
    let text = s.to_toml();
    assert!(text.contains("[storage]"), "{text}");
    assert!(text.contains("zukunft = 3"), "{text}");
    std::fs::write(&p, &text).unwrap();
    let (s2, w2) = Settings::load(Some(&p));
    assert_eq!(w2, None);
    assert_eq!(s2, s);
}

#[test]
fn storage_dir_relativ_ist_fehler() {
    let dir = TempDir::new("settings-storage-rel");
    let p = dir.join("settings.toml");
    std::fs::write(&p, "[storage]\ndir = \"rel\"\n").unwrap();
    let (s, w) = Settings::load(Some(&p));
    let w = w.expect("Warnung erwartet");
    assert!(w.contains("storage.dir: absoluter Pfad erwartet"), "{w}");
    assert_eq!(s.storage.dir, None);
}

#[test]
fn leere_storage_tabelle_wird_nicht_geschrieben() {
    let (s, _) = Settings::load(None);
    assert_eq!(s.storage.dir, None);
    let text = s.to_toml();
    assert!(!text.contains("[storage]"), "{text}");
    // Leere Tabelle in der Datei wird ebenfalls nicht zurueckgeschrieben.
    let dir = TempDir::new("settings-storage-leer");
    let p = dir.join("settings.toml");
    std::fs::write(&p, "[storage]\n").unwrap();
    let (s, w) = Settings::load(Some(&p));
    assert_eq!(w, None);
    assert!(!s.to_toml().contains("[storage]"));
}

#[test]
fn filter_schaerfe_persistiert() {
    use lumen_core::library::sharpness::SharpnessFilter;

    let dir = TempDir::new("settings-schaerfe");
    let p = dir.join("settings.toml");
    std::fs::write(&p, "[library.filter]\nsharpness = \"unsharp\"\n").unwrap();
    let (mut s, w) = Settings::load(Some(&p));
    assert_eq!(w, None);
    assert_eq!(s.library.filter.sharpness, SharpnessFilter::Unsharp);
    assert!(s.library.filter.is_active());

    // Rundreise: Schluessel `sharpness` unter `[library.filter]`.
    let text = s.to_toml();
    let t: toml::Table = text.parse().unwrap();
    assert_eq!(
        t["library"]["filter"]["sharpness"].as_str(),
        Some("unsharp"),
        "{text}"
    );
    std::fs::write(&p, &text).unwrap();
    let (s2, _) = Settings::load(Some(&p));
    assert_eq!(s2, s);

    // „alle“ = Schluessel fehlt.
    s.library.filter.sharpness = SharpnessFilter::All;
    let text = s.to_toml();
    let t: toml::Table = text.parse().unwrap();
    let fehlt = t
        .get("library")
        .and_then(|l| l.get("filter"))
        .and_then(|f| f.get("sharpness"))
        .is_none();
    assert!(fehlt, "{text}");

    // Unbekannter Wert faellt still auf „alle“.
    std::fs::write(&p, "[library.filter]\nsharpness = \"blurry\"\n").unwrap();
    let (s3, w3) = Settings::load(Some(&p));
    assert_eq!(w3, None);
    assert_eq!(s3.library.filter.sharpness, SharpnessFilter::All);
}

// Final-Review storage-2: `[storage]` ueberlebt eine defekte oder
// unlesbare Datei (nachsichtig bzw. aus `settings.toml.bak`).

#[test]
fn storage_bleibt_bei_anderem_defekten_schluessel() {
    let dir = TempDir::new("settings-storage-nachsichtig");
    let p = dir.join("settings.toml");
    let lumen_dir = dir.join("Lumen");
    std::fs::write(
        &p,
        format!(
            "single_key_shortcuts = 3\n[storage]\ndir = '{}'\nmoved_from = 7\n",
            lumen_dir.display()
        ),
    )
    .unwrap();
    let (s, w, beschreibbar) = Settings::load_checked(Some(&p));
    assert!(w.is_some(), "Warnung erwartet");
    assert!(beschreibbar);
    assert_eq!(s.storage.dir.as_deref(), Some(lumen_dir.as_path()));
    assert_eq!(s.storage.moved_from, None);
    assert!(s.single_key_shortcuts, "Rest Standard");
}

#[test]
fn storage_aus_bak_wenn_kein_toml() {
    let dir = TempDir::new("settings-storage-bak");
    let p = dir.join("settings.toml");
    let lumen_dir = dir.join("Lumen");
    std::fs::write(&p, "das ist [kein toml").unwrap();
    std::fs::write(
        lumen::settings::backup_path(&p),
        format!("[storage]\ndir = '{}'\n", lumen_dir.display()),
    )
    .unwrap();
    let (s, w, _) = Settings::load_checked(Some(&p));
    assert!(w.is_some());
    assert_eq!(s.storage.dir.as_deref(), Some(lumen_dir.as_path()));
    // Ohne `.bak`: leer.
    std::fs::remove_file(lumen::settings::backup_path(&p)).unwrap();
    let (s, _, _) = Settings::load_checked(Some(&p));
    assert_eq!(s.storage.dir, None);
}

#[test]
fn storage_aus_bak_wenn_unlesbar() {
    let dir = TempDir::new("settings-storage-unlesbar");
    let p = dir.join("settings.toml");
    // Ein Ordner statt der Datei: nicht lesbar (auch unter Windows und root).
    std::fs::create_dir_all(&p).unwrap();
    let lumen_dir = dir.join("Lumen");
    std::fs::write(
        lumen::settings::backup_path(&p),
        format!("[storage]\ndir = '{}'\n", lumen_dir.display()),
    )
    .unwrap();
    let (s, w, beschreibbar) = Settings::load_checked(Some(&p));
    assert!(w.is_some());
    assert!(!beschreibbar);
    assert_eq!(s.storage.dir.as_deref(), Some(lumen_dir.as_path()));
}

/// Final-Review storage-4: der Katalog-Crate kennt die Einstellungsdateien
/// beim Namen (Zielpruefung im Konfigordner); beide Seiten bleiben gleich.
#[test]
fn konfigdateien_wie_settings() {
    let p = std::path::Path::new("/x").join(lumen::settings::FILE_NAME);
    assert_eq!(
        lumen_catalog::lumen_dir::CONFIG_FILES,
        [
            lumen::settings::FILE_NAME.to_owned(),
            lumen::settings::backup_path(&p)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        ]
        .map(|s| Box::leak(s.into_boxed_str()) as &str)
    );
}

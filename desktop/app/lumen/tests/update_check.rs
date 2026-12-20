//! Update-Hinweis (N10 Task 5): reine Faelligkeits-/Ergebnislogik und der
//! Ablauf in der App gegen `FakeNet` und einen Browser-Ersatz.

mod common;

use std::io;
use std::sync::{Arc, Mutex};

use common::fake_net::FakeNet;
use common::library::*;
use egui_kittest::kittest::Queryable as _;
use lumen::session::BannerKind;
use lumen::settings::UpdateSettings;
use lumen::strings;
use lumen::ui::ids;
use lumen::update_check::{Trigger, UpdateCheck, UpdateOutcome};
use lumen_core::editor::keys::cmd;
use lumen_net::__semver::Version;
use lumen_net::{BrowserOpener, NetError, NetEvent, NetRequest, Releases};

const TAG: i64 = 86_400;

fn eigene() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap()
}

fn einst(check: Option<bool>, last: Option<i64>) -> UpdateSettings {
    let mut s = UpdateSettings::default();
    s.check = check;
    s.last_check_at = last;
    s
}

fn releases(v: &str) -> Releases {
    Releases {
        version: Version::parse(v).unwrap(),
        date: "2026-12-20".into(),
        files: Vec::new(),
    }
}

// ----- reine Logik -----

#[test]
fn check_none_nie_faellig() {
    let u = UpdateCheck::new(0);
    assert!(!u.due(&einst(None, None), 1_000_000_000, 1_800_000_000));
    assert!(!u.due(&einst(Some(false), None), 1_000_000_000, 1_800_000_000));
    assert!(u.due(&einst(Some(true), None), 1_000_000_000, 1_800_000_000));
}

#[test]
fn nicht_vor_10_s() {
    let u = UpdateCheck::new(5_000);
    let s = einst(Some(true), None);
    assert!(!u.due(&s, 14_999, 0));
    assert!(u.due(&s, 15_000, 0));
}

#[test]
fn nach_24_h_wieder() {
    let u = UpdateCheck::new(0);
    let s = einst(Some(true), Some(1_000));
    assert!(u.due(&s, 20_000, 1_000 + TAG));
}

#[test]
fn nicht_vor_24_h() {
    let u = UpdateCheck::new(0);
    let s = einst(Some(true), Some(1_000));
    assert!(!u.due(&s, 20_000, 1_000 + TAG - 1));
}

#[test]
fn uhr_zurueck_erlaubt_check() {
    let u = UpdateCheck::new(0);
    // Letzter Check liegt mehr als 24 h in der Zukunft: Uhr ist zurueckgesprungen.
    assert!(u.due(&einst(Some(true), Some(10_000 + TAG + 1)), 20_000, 10_000));
    assert!(!u.due(&einst(Some(true), Some(10_000 + TAG)), 20_000, 10_000));
}

#[test]
fn auto_fehler_still() {
    let mut u = UpdateCheck::new(0);
    let r = Err(NetError::Offline);
    let o = u.on_result(Trigger::Auto, &r, &eigene(), &einst(Some(true), None));
    assert_eq!(o, UpdateOutcome::Silent);
}

#[test]
fn manual_fehler_meldet() {
    let mut u = UpdateCheck::new(0);
    let r = Err(NetError::Offline);
    let o = u.on_result(Trigger::Manual, &r, &eigene(), &einst(None, None));
    assert_eq!(o, UpdateOutcome::Failed(NetError::Offline.to_string()));
}

#[test]
fn dismissed_still_bei_auto() {
    let mut u = UpdateCheck::new(0);
    let mut s = einst(Some(true), None);
    s.dismissed = Some("9.9.9".into());
    let r = Ok(releases("9.9.9"));
    assert_eq!(
        u.on_result(Trigger::Auto, &r, &eigene(), &s),
        UpdateOutcome::Silent
    );
    assert_eq!(
        u.on_result(Trigger::Manual, &r, &eigene(), &s),
        UpdateOutcome::Available(Version::new(9, 9, 9))
    );
    // Andere neue Version bleibt sichtbar.
    let r = Ok(releases("9.9.10"));
    assert_eq!(
        u.on_result(Trigger::Auto, &r, &eigene(), &s),
        UpdateOutcome::Available(Version::new(9, 9, 10))
    );
}

#[test]
fn vorabversion_ignoriert() {
    let mut u = UpdateCheck::new(0);
    let s = einst(Some(true), None);
    let r = Ok(releases("99.0.0-beta.1"));
    assert_eq!(
        u.on_result(Trigger::Auto, &r, &eigene(), &s),
        UpdateOutcome::Silent
    );
    assert_eq!(
        u.on_result(Trigger::Manual, &r, &eigene(), &s),
        UpdateOutcome::UpToDate
    );
}

#[test]
fn manual_aktuell_meldet() {
    let mut u = UpdateCheck::new(0);
    let s = einst(None, None);
    let r = Ok(releases(env!("CARGO_PKG_VERSION")));
    assert_eq!(
        u.on_result(Trigger::Manual, &r, &eigene(), &s),
        UpdateOutcome::UpToDate
    );
    assert_eq!(
        u.on_result(Trigger::Auto, &r, &eigene(), &s),
        UpdateOutcome::Silent
    );
}

// ----- App -----

#[derive(Clone, Default)]
struct FakeOpener(Arc<Mutex<Vec<String>>>);

impl BrowserOpener for FakeOpener {
    fn open(&self, url: &str) -> io::Result<()> {
        self.0.lock().unwrap().push(url.to_owned());
        Ok(())
    }
}

struct U {
    l: L,
    net: FakeNet,
    opener: FakeOpener,
}

fn app(check: Option<bool>) -> U {
    let net = FakeNet::new();
    let port = net.clone();
    let opener = FakeOpener::default();
    let o2 = opener.clone();
    let l = bibliothek_mit(
        2,
        Aufbau {
            einstellungen: Box::new(move |s| {
                s.update.check = check;
                s.net.server = "https://lumen.example/".into();
            }),
            deps: Box::new(move |d| {
                d.net = Some(port.port());
                d.browser = Some(Box::new(o2));
            }),
            ..Aufbau::default()
        },
    );
    U { l, net, opener }
}

impl U {
    fn zahl(&self) -> usize {
        self.net
            .sent()
            .iter()
            .filter(|(_, r)| matches!(r, NetRequest::Releases))
            .count()
    }

    fn antwort(&mut self, v: &str) {
        let (request_id, _) = self
            .net
            .letzte(|r| matches!(r, NetRequest::Releases))
            .expect("Abruf gesendet");
        self.net.push(NetEvent::Releases {
            request_id,
            result: Ok(releases(v)),
        });
        self.l.laufen(2);
    }
}

#[test]
fn opt_in_sendet_nach_10_s() {
    let mut u = app(Some(true));
    u.l.spaeter(5_000);
    assert_eq!(u.zahl(), 0, "vor 10 s nichts");
    u.l.spaeter(4_000);
    assert_eq!(u.zahl(), 0);
    u.l.spaeter(2_000);
    assert_eq!(u.zahl(), 1, "danach genau ein Abruf");
    u.l.spaeter(60_000);
    u.l.laufen(3);
    assert_eq!(u.zahl(), 1, "kein zweiter vor 24 h");
    assert!(u.l.a().settings.update.last_check_at.is_some());
}

#[test]
fn ohne_opt_in_sendet_nie() {
    for check in [None, Some(false)] {
        let mut u = app(check);
        u.l.spaeter(48 * 3_600 * 1_000);
        u.l.laufen(3);
        assert_eq!(u.zahl(), 0, "{check:?}");
    }
}

#[test]
fn banner_zeigt_neue_version() {
    let mut u = app(Some(true));
    u.l.spaeter(11_000);
    u.antwort("9.9.9");
    assert!(u.l.gibt(ids::UPDATE_BANNER));
    assert_eq!(
        u.l.text(ids::UPDATE_BANNER),
        format!(
            "{}9.9.9{}",
            strings::UPDATE_AVAILABLE_PREFIX,
            strings::UPDATE_AVAILABLE_SUFFIX
        )
    );
    assert!(u.l.gibt(ids::UPDATE_BANNER_DOWNLOAD));
}

#[test]
fn ausblenden_setzt_dismissed() {
    let mut u = app(Some(true));
    u.l.spaeter(11_000);
    u.antwort("9.9.9");
    assert!(u.l.gibt(ids::UPDATE_BANNER));
    u.l.h.get_by_label(strings::BANNER_DISMISS_LABEL).click();
    u.l.laufen(2);
    assert!(!u.l.gibt(ids::UPDATE_BANNER));
    assert_eq!(u.l.a().settings.update.dismissed.as_deref(), Some("9.9.9"));
}

#[test]
fn download_knopf_oeffnet_download_seite() {
    let mut u = app(Some(true));
    u.l.spaeter(11_000);
    u.antwort("9.9.9");
    u.l.klick_id(ids::UPDATE_BANNER_DOWNLOAD);
    u.l.laufen(2);
    assert_eq!(
        *u.opener.0.lock().unwrap(),
        vec!["https://lumen.example/download".to_owned()]
    );
}

#[test]
fn menue_prueft_sofort_ohne_opt_in() {
    let mut u = app(None);
    assert_eq!(u.zahl(), 0);
    u.l.app().dispatch(cmd::HELP_CHECK_UPDATE).unwrap();
    u.l.laufen(2);
    assert_eq!(u.zahl(), 1, "sofort, ohne 10 s");
    assert!(u.l.a().settings.update.last_check_at.is_some());
    assert_eq!(u.l.a().settings.update.check, None, "Opt-in bleibt aus");
    u.antwort(env!("CARGO_PKG_VERSION"));
    assert_eq!(u.l.text(ids::UPDATE_BANNER), strings::UPDATE_UP_TO_DATE);
    assert!(!u.l.gibt(ids::UPDATE_BANNER_DOWNLOAD));
}

#[test]
fn menue_fehler_meldet() {
    let mut u = app(None);
    u.l.app().dispatch(cmd::HELP_CHECK_UPDATE).unwrap();
    u.l.laufen(2);
    let (request_id, _) = u.net.letzte(|r| matches!(r, NetRequest::Releases)).unwrap();
    u.net.push(NetEvent::Releases {
        request_id,
        result: Err(NetError::Offline),
    });
    u.l.laufen(2);
    assert_eq!(
        u.l.text(ids::UPDATE_BANNER),
        format!("{}{}", strings::UPDATE_FAILED_PREFIX, NetError::Offline)
    );
    assert!(u.l.a().banner(BannerKind::Update).is_some());
}

#[test]
fn marketplace_schliessen_verliert_manuelle_antwort_nicht() {
    let mut u = app(None);
    u.l.app().dispatch(cmd::HELP_CHECK_UPDATE).unwrap();
    u.l.laufen(2);
    u.l.klick_id(ids::MARKETPLACE_OPEN);
    u.l.laufen(2);
    u.l.app().dispatch(cmd::VIEW_LIBRARY).unwrap();
    u.l.laufen(2);
    assert!(u.net.cancels() >= 1, "Schliessen bricht ab");
    u.antwort("9.9.9");
    assert!(u.l.gibt(ids::UPDATE_BANNER));
}

#[test]
fn quellcode_link_oeffnet_tag_url_ueber_browser_port() {
    let mut u = app(None);
    u.l.app().dispatch(cmd::HELP_ABOUT).unwrap();
    u.l.laufen(2);
    assert!(u.l.gibt(ids::ABOUT_SOURCE));
    assert!(
        u.l.text(ids::ABOUT_SOURCE)
            .contains("https://github.com/phash/lumen-light")
    );
    u.l.klick_id(ids::ABOUT_SOURCE);
    u.l.laufen(2);
    assert_eq!(
        *u.opener.0.lock().unwrap(),
        vec![format!(
            "https://github.com/phash/lumen-light/tree/v{}",
            env!("CARGO_PKG_VERSION")
        )]
    );
}

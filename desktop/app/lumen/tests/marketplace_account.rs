//! Konto im Marketplace-Bereich (N9 Task 13, Spec „Konto in der App“,
//! „Zurückziehen“, „Melden“, „App: UI“) gegen `FakeNet` und `FakeCatalog`.

mod common;

use common::fake_catalog::Call;
use common::fake_net::FakeNet;
use common::library::{Aufbau, L, bibliothek_mit};
use egui::{Key, Modifiers};
use lumen::strings;
use lumen::ui::ids;
use lumen_catalog::{
    CatalogEvent, OwnRemote, PresetBodyState, PresetDbError, PresetId, PresetOrigin, PresetRow,
    RemoteInfo,
};
use lumen_core::adjustments::Adjustments;
use lumen_core::editor::keys::cmd;
use lumen_core::presets::PresetBody;
use lumen_net::wire::{Author, Meta, OwnPreset, PresetPage, PresetSummary, Profile};
use lumen_net::{AccountNotice, AccountState, NetError, NetEvent, NetRequest};
use uuid::Uuid;

struct M {
    l: L,
    net: FakeNet,
}

fn app() -> M {
    let net = FakeNet::new();
    let port = net.clone();
    let l = bibliothek_mit(
        3,
        Aufbau {
            deps: Box::new(move |d| d.net = Some(port.port())),
            ..Aufbau::default()
        },
    );
    M { l, net }
}

fn uuid(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

fn summary(n: u8) -> PresetSummary {
    PresetSummary {
        id: uuid(n),
        name: format!("Preset {n}"),
        genre: Some("nature".into()),
        description: Some("Beschreibung lang genug".into()),
        author: Author {
            display_name: "Manuel".into(),
        },
        published_at: "2026-12-01T10:30:00Z".into(),
        downloads: 0,
        schema_version: 1,
        groups: vec!["tone".into()],
        preview_url: format!("/api/v1/marketplace/presets/{}/preview.jpg", uuid(n)),
    }
}

fn eigenes(n: u8, status: &str) -> OwnPreset {
    OwnPreset {
        id: uuid(n),
        name: format!("Mein Preset {n}"),
        status: status.into(),
        genre: Some("city".into()),
        description: Some("Beschreibung lang genug".into()),
        schema_version: 1,
        groups: vec!["tone".into()],
        download_count: 3,
        report_count: 0,
        published_at: "2026-12-01T10:30:00Z".into(),
    }
}

fn meta() -> Meta {
    Meta {
        api_version: 1,
        preset_schema_version: 1,
        min_client_version: lumen_net::__semver::Version::new(0, 1, 0),
    }
}

/// Konto-Merkmal des angemeldeten Kontos in diesen Tests (R15).
const KONTO: &str = "konto-a";

fn angemeldet(name: Option<&str>, persistent: bool) -> NetEvent {
    angemeldet_als(name, persistent, Some(KONTO))
}

fn angemeldet_als(name: Option<&str>, persistent: bool, konto: Option<&str>) -> NetEvent {
    NetEvent::LoginState {
        state: AccountState::LoggedIn {
            display_name: name.map(str::to_owned),
            persistent,
            account: konto.map(str::to_owned),
        },
        notice: None,
    }
}

fn abgemeldet(notice: Option<AccountNotice>) -> NetEvent {
    NetEvent::LoginState {
        state: AccountState::LoggedOut,
        notice,
    }
}

fn zeile(id: i64, origin: PresetOrigin, remote: Option<Uuid>) -> PresetRow {
    zeile_konto(id, origin, remote, Some(KONTO))
}

/// Zeile mit Konto-Merkmal `konto` an der Server-ID.
fn zeile_konto(
    id: i64,
    origin: PresetOrigin,
    remote: Option<Uuid>,
    konto: Option<&str>,
) -> PresetRow {
    PresetRow {
        id: PresetId(id),
        name: format!("Lokal {id}"),
        origin,
        builtin_key: None,
        body: PresetBodyState::Ok(PresetBody {
            adjustments: Adjustments::new_image(),
            masks: Vec::new(),
            geometry: None,
        }),
        created_at: 0,
        updated_at: 0,
        remote: remote.map(|r| RemoteInfo {
            id: r.to_string(),
            genre: None,
            description: None,
            author: None,
            published_at_ms: Some(1),
            downloaded_at_ms: None,
            account: konto.map(str::to_owned),
        }),
    }
}

impl M {
    fn laufen(&mut self, n: usize) {
        self.l.laufen(n);
    }

    fn id_von(&self, f: impl Fn(&NetRequest) -> bool) -> u64 {
        self.net.letzte(f).expect("Auftrag gesendet").0
    }

    fn zahl(&self, f: impl Fn(&NetRequest) -> bool) -> usize {
        self.net.sent().iter().filter(|(_, r)| f(r)).count()
    }

    fn push(&mut self, e: NetEvent) {
        self.net.push(e);
        self.laufen(2);
    }

    /// Bereich offen, Meta ok, Liste mit `items`.
    fn offen(&mut self, items: Vec<PresetSummary>) {
        self.l.klick_id(ids::MARKETPLACE_OPEN);
        self.laufen(2);
        let request_id = self.id_von(|r| matches!(r, NetRequest::Meta));
        self.push(NetEvent::Meta {
            request_id,
            result: Ok(meta()),
        });
        let request_id = self.id_von(|r| matches!(r, NetRequest::List { .. }));
        self.push(NetEvent::Page {
            request_id,
            result: Ok(PresetPage {
                items,
                next_cursor: None,
            }),
        });
    }

    /// Profil-Antwort auf den letzten `Profile`-Auftrag.
    fn antworte_profil(&mut self, handle: Option<&str>) {
        let request_id = self.id_von(|r| *r == NetRequest::Profile);
        self.push(NetEvent::Profile {
            request_id,
            result: Ok(Profile {
                id: uuid(99),
                handle: handle.map(str::to_owned),
                bio: None,
            }),
        });
    }

    fn antworte_eigene(&mut self, liste: Vec<OwnPreset>) {
        let request_id = self.id_von(|r| *r == NetRequest::MyPublished);
        self.push(NetEvent::MyPublished {
            request_id,
            result: Ok(liste),
        });
    }

    /// Offen und angemeldet (ueber den Schluesselbund: Profil ohne Wechsel).
    fn offen_angemeldet(&mut self, items: Vec<PresetSummary>) {
        self.offen(items);
        self.push(angemeldet(None, true));
    }
}

#[test]
fn start_ohne_konto_auftrag_oeffnen_fragt_profil_einmal() {
    let mut m = app();
    m.laufen(5);
    assert!(m.net.sent().is_empty(), "kein Netz beim Start");
    m.offen(Vec::new());
    assert_eq!(m.zahl(|r| *r == NetRequest::Profile), 1);
    // Profil ohne Anmeldung: der Thread meldet nur den Stand.
    m.push(abgemeldet(None));
    assert!(m.l.gibt(ids::ACCOUNT_LOGIN));
    assert!(!m.l.gibt(ids::ACCOUNT_NAME));
    // Erneut oeffnen fragt nicht noch einmal.
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    m.l.klick_id(ids::MARKETPLACE_OPEN);
    m.laufen(3);
    assert_eq!(m.zahl(|r| *r == NetRequest::Profile), 1);
}

#[test]
fn login_zeigt_name_oder_angemeldet_nie_email() {
    let mut m = app();
    m.offen(Vec::new());
    m.push(abgemeldet(None));
    assert_eq!(m.l.text(ids::ACCOUNT_LOGIN), strings::ACCOUNT_LOGIN);
    // Knopf laeuft ueber den Befehl `builtin.account.login`.
    m.l.klick_id(ids::ACCOUNT_LOGIN);
    m.laufen(2);
    assert_eq!(m.zahl(|r| *r == NetRequest::Login), 1);
    m.push(NetEvent::LoginState {
        state: AccountState::LoggingIn,
        notice: None,
    });
    assert!(!m.l.gibt(ids::ACCOUNT_LOGIN));
    assert!(m.l.gibt(ids::ACCOUNT_LOGIN_CANCEL));
    // Fertig angemeldet, Profil ohne Handle (Token-Claim waere die E-Mail).
    // `finish_login` holt das Profil selbst: kein zweiter Auftrag (Review T13).
    m.push(angemeldet(None, true));
    assert_eq!(m.zahl(|r| *r == NetRequest::Profile), 1);
    assert_eq!(m.l.text(ids::ACCOUNT_NAME), strings::ACCOUNT_LOGGED_IN);
    assert!(!m.l.hat_text("manuel@local.test"));
    assert!(!m.l.gibt(ids::ACCOUNT_NOT_PERSISTENT));
    assert!(m.l.gibt(ids::ACCOUNT_LOGOUT));
    // Mit Handle: der Handle.
    m.push(angemeldet(Some("lichtmaler"), true));
    assert_eq!(m.l.text(ids::ACCOUNT_NAME), "lichtmaler");
    // Abmelden ueber den Knopf (Befehl `builtin.account.logout`).
    m.l.klick_id(ids::ACCOUNT_LOGOUT);
    m.laufen(2);
    assert_eq!(m.zahl(|r| *r == NetRequest::Logout), 1);
    m.push(abgemeldet(Some(AccountNotice::RevokeFailed)));
    assert!(m.l.gibt(ids::ACCOUNT_LOGIN));
    assert!(!m.l.gibt(ids::ACCOUNT_NAME));
    assert_eq!(
        m.l.text(ids::MARKETPLACE_NOTICE),
        AccountNotice::RevokeFailed.to_string()
    );
}

#[test]
fn nur_login_state_bestimmt_den_stand() {
    // Gespeicherte Anmeldung ohne Handle: `lumen-net` meldet nach dem Profil
    // immer den Stand (Review T13); das Profil allein raet nichts.
    let mut m = app();
    m.offen(Vec::new());
    m.antworte_profil(None);
    assert!(!m.l.gibt(ids::ACCOUNT_NAME), "Profil allein ist kein Stand");
    assert!(m.l.gibt(ids::ACCOUNT_LOGIN));
    m.push(angemeldet(None, false));
    assert_eq!(m.l.text(ids::ACCOUNT_NAME), strings::ACCOUNT_LOGGED_IN);
    assert!(m.l.gibt(ids::ACCOUNT_NOT_PERSISTENT));
    assert_eq!(m.zahl(|r| *r == NetRequest::MyPublished), 1);
}

#[test]
fn befehle_anmelden_abmelden_und_abbrechen() {
    let mut m = app();
    m.offen(Vec::new());
    m.push(abgemeldet(None));
    m.l.app().dispatch(cmd::ACCOUNT_LOGIN);
    m.laufen(2);
    assert_eq!(m.zahl(|r| *r == NetRequest::Login), 1);
    m.push(NetEvent::LoginState {
        state: AccountState::LoggingIn,
        notice: None,
    });
    m.l.klick_id(ids::ACCOUNT_LOGIN_CANCEL);
    m.laufen(2);
    assert_eq!(m.zahl(|r| *r == NetRequest::CancelLogin), 1);
    m.push(abgemeldet(Some(AccountNotice::LoginCancelled)));
    assert_eq!(
        m.l.text(ids::MARKETPLACE_NOTICE),
        AccountNotice::LoginCancelled.to_string()
    );
    m.push(angemeldet(None, true));
    m.l.app().dispatch(cmd::ACCOUNT_LOGOUT);
    m.laufen(2);
    assert_eq!(m.zahl(|r| *r == NetRequest::Logout), 1);
}

/// Final-Review N9 (app#1): Abmelden, sofort den Bereich verlassen -> das
/// Abmelden wird nicht mit den Marketplace-Auftraegen verworfen.
#[test]
fn logout_dann_bereich_verlassen_logout_wirkt() {
    let mut m = app();
    m.offen_angemeldet(vec![summary(1)]);
    m.l.klick_id(ids::ACCOUNT_LOGOUT);
    m.laufen(2);
    let logout = m.id_von(|r| *r == NetRequest::Logout);
    let vorschau = m.id_von(|r| matches!(r, NetRequest::Preview { .. }));
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    assert_eq!(m.net.cancels(), 1, "Verlassen bricht ab");
    assert!(!m.net.laeuft(vorschau), "Vorschau verworfen");
    assert!(m.net.laeuft(logout), "Abmelden laeuft weiter");
    // Der Netz-Thread meldet den Stand auch bei geschlossenem Bereich.
    m.push(abgemeldet(None));
    m.l.klick_id(ids::MARKETPLACE_OPEN);
    m.laufen(3);
    assert!(m.l.gibt(ids::ACCOUNT_LOGIN));
    assert!(!m.l.gibt(ids::ACCOUNT_NAME));
}

#[test]
fn ohne_schluesselbund_hinweis() {
    let mut m = app();
    m.offen(Vec::new());
    m.push(angemeldet(Some("lichtmaler"), false));
    assert_eq!(
        m.l.text(ids::ACCOUNT_NOT_PERSISTENT),
        strings::ACCOUNT_NOT_PERSISTENT
    );
    assert_eq!(
        strings::ACCOUNT_NOT_PERSISTENT,
        "Anmeldung wird nicht gespeichert."
    );
    m.push(angemeldet(Some("lichtmaler"), true));
    assert!(!m.l.gibt(ids::ACCOUNT_NOT_PERSISTENT));
    // Nach einem Refresh ohne Schluesselbund kippt `persistent` auf false.
    m.push(angemeldet(Some("lichtmaler"), false));
    assert!(m.l.gibt(ids::ACCOUNT_NOT_PERSISTENT));
}

#[test]
fn zurueckziehen_entfernt_aus_liste_und_loescht_remote_id() {
    let mut m = app();
    m.offen_angemeldet(vec![summary(1), summary(2)]);
    assert_eq!(m.zahl(|r| *r == NetRequest::MyPublished), 1);
    m.antworte_eigene(vec![eigenes(1, "public"), eigenes(3, "hidden")]);
    assert!(m.l.gibt(ids::MY_PUBLISHED_LIST));
    assert!(m.l.gibt(&ids::my_published_withdraw(uuid(1))));
    assert!(m.l.gibt(&ids::my_published_withdraw(uuid(3))));
    // Erst nachfragen (endgueltig), dann senden.
    m.l.klick_id(&ids::my_published_withdraw(uuid(1)));
    m.laufen(2);
    assert_eq!(m.zahl(|r| matches!(r, NetRequest::Withdraw(_))), 0);
    m.l.klick_id(&ids::my_published_withdraw_confirm(uuid(1)));
    m.laufen(2);
    let request_id = m.id_von(|r| *r == NetRequest::Withdraw(uuid(1)));
    m.push(NetEvent::Withdrawn {
        request_id,
        id: uuid(1),
        result: Ok(()),
    });
    assert!(!m.l.gibt(&ids::my_published_withdraw(uuid(1))));
    assert!(m.l.gibt(&ids::my_published_withdraw(uuid(3))));
    // Auch aus dem Raster verschwunden.
    assert!(!m.l.gibt(&ids::marketplace_card(uuid(1))));
    assert!(m.l.gibt(&ids::marketplace_card(uuid(2))));
    assert_eq!(
        m.l.text(ids::MARKETPLACE_NOTICE),
        strings::MY_PUBLISHED_WITHDRAWN
    );
    // Lokale remote_id loeschen: nur am eigenen Preset mit dieser ID.
    m.l.antworte_presets(vec![
        zeile(5, PresetOrigin::Own, Some(uuid(3))),
        zeile(7, PresetOrigin::Own, Some(uuid(1))),
        zeile(8, PresetOrigin::Marketplace, Some(uuid(1))),
        zeile(9, PresetOrigin::Own, None),
    ]);
    let entkoppelt: Vec<(PresetId, Option<OwnRemote>)> =
        m.l.fake
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::SetPresetRemote(id, remote, _) => Some((id, remote)),
                _ => None,
            })
            .collect();
    assert_eq!(entkoppelt, vec![(PresetId(7), None)]);
}

#[test]
fn zurueckziehen_fehler_bleibt_in_der_liste() {
    let mut m = app();
    m.offen_angemeldet(Vec::new());
    m.antworte_eigene(vec![eigenes(1, "public")]);
    m.l.klick_id(&ids::my_published_withdraw(uuid(1)));
    m.laufen(2);
    m.l.klick_id(&ids::my_published_withdraw_confirm(uuid(1)));
    m.laufen(2);
    let request_id = m.id_von(|r| *r == NetRequest::Withdraw(uuid(1)));
    // Abgleich der eigenen Liste schon angefragt; danach keine weitere Liste.
    let listen = |m: &M| {
        m.l.fake
            .calls()
            .iter()
            .filter(|c| matches!(c, Call::ListPresets(_)))
            .count()
    };
    let vorher = listen(&m);
    m.push(NetEvent::Withdrawn {
        request_id,
        id: uuid(1),
        result: Err(NetError::Offline),
    });
    assert!(m.l.gibt(&ids::my_published_withdraw(uuid(1))));
    assert_eq!(
        m.l.text(ids::MARKETPLACE_NOTICE),
        strings::MARKETPLACE_UNREACHABLE
    );
    assert_eq!(listen(&m), vorher, "ohne Erfolg nichts am Katalog");
}

#[test]
fn melden_nur_angemeldet() {
    let mut m = app();
    m.offen(vec![summary(1)]);
    m.push(abgemeldet(None));
    m.l.klick_id(&ids::marketplace_card(uuid(1)));
    m.laufen(2);
    assert!(m.l.gibt(ids::MARKETPLACE_DETAIL));
    assert!(!m.l.gibt(ids::MARKETPLACE_REPORT), "ohne Konto kein Melden");
    m.push(angemeldet(Some("lichtmaler"), true));
    assert_eq!(
        m.l.text(ids::MARKETPLACE_REPORT),
        strings::MARKETPLACE_REPORT
    );
    m.l.klick_id(ids::MARKETPLACE_REPORT);
    m.laufen(2);
    assert!(m.l.gibt(ids::MARKETPLACE_REPORT_REASON));
    assert!(m.l.aus(ids::MARKETPLACE_REPORT_SEND), "erst Grund waehlen");
    m.l.waehle(ids::MARKETPLACE_REPORT_REASON, strings::REPORT_REASON_SPAM);
    m.laufen(2);
    assert!(!m.l.aus(ids::MARKETPLACE_REPORT_SEND));
    m.l.klick_id(ids::MARKETPLACE_REPORT_SEND);
    m.laufen(2);
    let request_id = m.id_von(|r| {
        *r == NetRequest::Report {
            id: uuid(1),
            reason: strings::REPORT_REASON_SPAM.to_owned(),
        }
    });
    // 403 (Konto zu neu): Server-Text 1:1, Formular bleibt.
    let text = "Dein Konto ist noch zu neu zum Melden.";
    m.push(NetEvent::Reported {
        request_id,
        id: uuid(1),
        result: Err(NetError::Server {
            code: "account_too_new".into(),
            message: text.into(),
        }),
    });
    assert_eq!(m.l.text(ids::MARKETPLACE_NOTICE), text);
    assert!(m.l.gibt(ids::MARKETPLACE_REPORT_SEND));
    m.l.klick_id(ids::MARKETPLACE_REPORT_SEND);
    m.laufen(2);
    let request_id = m.id_von(|r| matches!(r, NetRequest::Report { .. }));
    m.push(NetEvent::Reported {
        request_id,
        id: uuid(1),
        result: Ok(()),
    });
    assert_eq!(m.l.text(ids::MARKETPLACE_NOTICE), strings::REPORT_SENT);
    assert!(!m.l.gibt(ids::MARKETPLACE_REPORT_REASON));
    // Abmelden nimmt das Melden wieder weg.
    m.push(abgemeldet(None));
    assert!(!m.l.gibt(ids::MARKETPLACE_REPORT));
}

#[test]
fn esc_schliesst_erst_melden_dann_detail() {
    let mut m = app();
    m.offen_angemeldet(vec![summary(1)]);
    m.l.klick_id(&ids::marketplace_card(uuid(1)));
    m.laufen(2);
    m.l.klick_id(ids::MARKETPLACE_REPORT);
    m.laufen(2);
    assert!(m.l.gibt(ids::MARKETPLACE_REPORT_CANCEL));
    m.l.taste(Key::Escape, Modifiers::NONE);
    m.laufen(2);
    assert!(!m.l.gibt(ids::MARKETPLACE_REPORT_REASON));
    assert!(m.l.gibt(ids::MARKETPLACE_DETAIL));
    m.l.taste(Key::Escape, Modifiers::NONE);
    m.laufen(2);
    assert!(!m.l.gibt(ids::MARKETPLACE_DETAIL));
}

#[test]
fn refresh_abgelehnt_zeigt_bitte_erneut_anmelden() {
    let mut m = app();
    m.offen_angemeldet(Vec::new());
    m.antworte_eigene(vec![eigenes(1, "public")]);
    assert!(m.l.gibt(ids::MY_PUBLISHED_LIST));
    m.push(abgemeldet(Some(AccountNotice::ReloginRequired)));
    assert_eq!(m.l.text(ids::MARKETPLACE_NOTICE), "Bitte erneut anmelden.");
    assert!(m.l.gibt(ids::ACCOUNT_LOGIN));
    assert!(!m.l.gibt(ids::ACCOUNT_NAME));
    assert!(!m.l.gibt(ids::MY_PUBLISHED_LIST));
}

#[test]
fn login_stand_kommt_auch_bei_geschlossenem_bereich() {
    // `LoginState` wird nie verworfen: auch ausserhalb des Bereichs merken.
    let mut m = app();
    m.offen(Vec::new());
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    m.push(angemeldet(Some("lichtmaler"), false));
    m.l.klick_id(ids::MARKETPLACE_OPEN);
    m.laufen(2);
    assert_eq!(m.l.text(ids::ACCOUNT_NAME), "lichtmaler");
    assert!(m.l.gibt(ids::ACCOUNT_NOT_PERSISTENT));
}

#[test]
fn angemeldet_bei_geschlossenem_bereich_laedt_liste_beim_oeffnen() {
    let mut m = app();
    m.offen(Vec::new());
    m.push(abgemeldet(None));
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    // Anmeldung ueber den Befehl, Bereich zu: kein Profil, keine Liste
    // (den Handle bringt der LoginState aus `finish_login`).
    m.l.app().dispatch(cmd::ACCOUNT_LOGIN);
    m.laufen(2);
    assert_eq!(m.zahl(|r| *r == NetRequest::Login), 1);
    m.push(angemeldet(Some("lichtmaler"), true));
    assert_eq!(m.zahl(|r| *r == NetRequest::Profile), 1);
    assert_eq!(m.zahl(|r| *r == NetRequest::MyPublished), 0);
    // Oeffnen: eigene Liste, kein zweites Profil.
    m.offen(Vec::new());
    assert_eq!(m.zahl(|r| *r == NetRequest::Profile), 1);
    assert_eq!(m.zahl(|r| *r == NetRequest::MyPublished), 1);
    assert_eq!(m.l.text(ids::ACCOUNT_NAME), "lichtmaler");
    // Erneut oeffnen: Liste neu (Abgleich), Profil nicht.
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    m.offen(Vec::new());
    assert_eq!(m.zahl(|r| *r == NetRequest::Profile), 1);
    assert_eq!(m.zahl(|r| *r == NetRequest::MyPublished), 2);
}

/// Alle `set_preset_remote`-Aufrufe (Preset, neuer Wert).
fn entkoppelt(m: &M) -> Vec<(PresetId, Option<OwnRemote>)> {
    m.l.fake
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::SetPresetRemote(id, remote, _) => Some((id, remote)),
            _ => None,
        })
        .collect()
}

#[test]
fn zurueckgezogen_bei_geschlossenem_bereich_abgleich_beim_oeffnen() {
    // Review T13 (Important): Bereich zu zwischen Bestaetigen und
    // `Withdrawn` -> `cancel_all` verwirft die Antwort. Der Abgleich nach
    // der naechsten eigenen Liste loescht die Verknuepfung trotzdem.
    let mut m = app();
    m.offen_angemeldet(Vec::new());
    m.antworte_eigene(vec![eigenes(1, "public"), eigenes(3, "hidden")]);
    // Abgleich der ersten Liste: alles noch veroeffentlicht.
    m.l.antworte_presets(vec![
        zeile(7, PresetOrigin::Own, Some(uuid(1))),
        zeile(5, PresetOrigin::Own, Some(uuid(3))),
    ]);
    assert!(entkoppelt(&m).is_empty());
    m.l.klick_id(&ids::my_published_withdraw(uuid(1)));
    m.laufen(2);
    m.l.klick_id(&ids::my_published_withdraw_confirm(uuid(1)));
    m.laufen(2);
    let request_id = m.id_von(|r| *r == NetRequest::Withdraw(uuid(1)));
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    // Antwort kommt nach dem Schliessen: verworfen.
    m.push(NetEvent::Withdrawn {
        request_id,
        id: uuid(1),
        result: Ok(()),
    });
    assert!(entkoppelt(&m).is_empty());
    m.l.klick_id(ids::MARKETPLACE_OPEN);
    m.laufen(2);
    assert_eq!(m.zahl(|r| *r == NetRequest::MyPublished), 2);
    m.antworte_eigene(vec![eigenes(3, "hidden")]);
    m.l.antworte_presets(vec![
        zeile(7, PresetOrigin::Own, Some(uuid(1))),
        zeile(8, PresetOrigin::Marketplace, Some(uuid(1))),
        zeile(5, PresetOrigin::Own, Some(uuid(3))),
        zeile(9, PresetOrigin::Own, None),
    ]);
    assert_eq!(entkoppelt(&m), vec![(PresetId(7), None)]);
}

#[test]
fn im_web_zurueckgezogen_wird_abgeglichen() {
    let mut m = app();
    m.offen_angemeldet(Vec::new());
    m.antworte_eigene(vec![eigenes(3, "public")]);
    m.l.antworte_presets(vec![
        zeile(7, PresetOrigin::Own, Some(uuid(1))),
        zeile(4, PresetOrigin::Yaml, Some(uuid(2))),
        zeile(8, PresetOrigin::Marketplace, Some(uuid(1))),
        zeile(5, PresetOrigin::Own, Some(uuid(3))),
    ]);
    assert_eq!(
        entkoppelt(&m),
        vec![(PresetId(7), None), (PresetId(4), None)]
    );
}

#[test]
fn eigene_liste_fehler_kein_abgleich() {
    let mut m = app();
    m.offen_angemeldet(Vec::new());
    let request_id = m.id_von(|r| *r == NetRequest::MyPublished);
    m.push(NetEvent::MyPublished {
        request_id,
        result: Err(NetError::Offline),
    });
    assert!(
        !m.l.fake
            .calls()
            .iter()
            .any(|c| matches!(c, Call::ListPresets(_))),
        "ohne vollstaendige Liste kein Abgleich"
    );
}

#[test]
fn entkoppeln_fehler_wird_gezeigt() {
    // Review T13 Minor 3: `PresetFailed` zu `set_preset_remote` nicht still
    // verwerfen; fremde Fehler-Antworten zeigen kein falsches Banner.
    let mut m = app();
    m.offen_angemeldet(Vec::new());
    m.antworte_eigene(Vec::new());
    m.l.antworte_presets(vec![zeile(7, PresetOrigin::Own, Some(uuid(1)))]);
    let req =
        m.l.fake
            .calls()
            .into_iter()
            .find_map(|c| match c {
                Call::SetPresetRemote(_, _, req) => Some(req),
                _ => None,
            })
            .expect("set_preset_remote");
    m.l.fake.push(CatalogEvent::PresetFailed {
        req,
        err: PresetDbError::Db("Platte voll".into()),
    });
    m.laufen(2);
    assert_eq!(
        m.l.text(ids::MARKETPLACE_NOTICE),
        PresetDbError::Db("Platte voll".into()).text()
    );
    // Unbekannte Nummer: nichts.
    m.l.klick_id(ids::MARKETPLACE_NOTICE_CLOSE);
    m.laufen(2);
    m.l.fake.push(CatalogEvent::PresetFailed {
        req: 987_654,
        err: PresetDbError::Busy,
    });
    m.laufen(2);
    assert!(!m.l.gibt(ids::MARKETPLACE_NOTICE));
    assert!(!m.l.gibt(ids::EDITOR_ERROR));
}

#[test]
fn testids_vollstaendig() {
    let mut m = app();
    m.offen(vec![summary(1)]);
    m.push(abgemeldet(None));
    assert!(m.l.gibt(ids::ACCOUNT_LOGIN));
    m.push(NetEvent::LoginState {
        state: AccountState::LoggingIn,
        notice: None,
    });
    assert!(m.l.gibt(ids::ACCOUNT_LOGIN_CANCEL));
    m.push(angemeldet(None, false));
    m.antworte_eigene(vec![eigenes(1, "public")]);
    m.l.klick_id(&ids::marketplace_card(uuid(1)));
    m.laufen(2);
    m.l.klick_id(ids::MARKETPLACE_REPORT);
    m.laufen(2);
    m.l.klick_id(&ids::my_published_withdraw(uuid(1)));
    m.laufen(2);
    for id in [
        ids::ACCOUNT_LOGOUT,
        ids::ACCOUNT_NAME,
        ids::ACCOUNT_NOT_PERSISTENT,
        ids::MY_PUBLISHED_LIST,
        ids::MARKETPLACE_REPORT,
        ids::MARKETPLACE_REPORT_REASON,
        ids::MARKETPLACE_REPORT_SEND,
        ids::MARKETPLACE_REPORT_CANCEL,
    ] {
        assert!(m.l.gibt(id), "{id} fehlt");
    }
    assert!(m.l.gibt(&ids::my_published_withdraw_confirm(uuid(1))));
    m.l.klick_id(ids::MARKETPLACE_REPORT_CANCEL);
    m.laufen(2);
    assert!(!m.l.gibt(ids::MARKETPLACE_REPORT_REASON));
}

// ----- Ruling R15: Konto-Merkmal und Wettlauf mit dem Veroeffentlichen -----

#[test]
fn abgleich_nur_fuer_presets_des_aktuellen_kontos() {
    let mut m = app();
    m.offen(Vec::new());
    m.push(angemeldet_als(None, true, Some("konto-b")));
    m.antworte_eigene(vec![eigenes(3, "public")]);
    m.l.antworte_presets(vec![
        // Konto A (vorher angemeldet): bleibt verknuepft.
        zeile_konto(7, PresetOrigin::Own, Some(uuid(1)), Some("konto-a")),
        // Ohne Merkmal: unbekanntes Konto, bleibt.
        zeile_konto(6, PresetOrigin::Yaml, Some(uuid(2)), None),
        // Konto B, nicht mehr auf dem Server: wird entkoppelt.
        zeile_konto(5, PresetOrigin::Own, Some(uuid(4)), Some("konto-b")),
        // Konto B, noch auf dem Server: bleibt.
        zeile_konto(4, PresetOrigin::Own, Some(uuid(3)), Some("konto-b")),
    ]);
    assert_eq!(entkoppelt(&m), vec![(PresetId(5), None)]);
}

#[test]
fn ohne_konto_merkmal_kein_abgleich() {
    // Stand ohne Merkmal (Profil noch unbekannt): nichts entkoppeln.
    let mut m = app();
    m.offen(Vec::new());
    m.push(angemeldet_als(None, true, None));
    m.antworte_eigene(Vec::new());
    // Ohne Merkmal fragt der Abgleich den Katalog gar nicht erst.
    assert!(
        !m.l.fake
            .calls()
            .iter()
            .any(|c| matches!(c, Call::ListPresets(_))),
        "keine Preset-Abfrage ohne Konto-Merkmal"
    );
    assert!(entkoppelt(&m).is_empty());
}

#[test]
fn veroeffentlicht_waehrend_abgleich_bleibt_verknuepft() {
    // Eigene Liste kam vor dem Veroeffentlichen (ohne das neue Preset), die
    // Katalog-Liste danach (mit der neuen Server-ID): nicht entkoppeln.
    let mut m = app();
    m.offen_angemeldet(Vec::new());
    m.antworte_eigene(vec![eigenes(3, "public")]);
    m.l.app().__note_published(&uuid(9).to_string());
    m.laufen(1);
    m.l.antworte_presets(vec![
        zeile(7, PresetOrigin::Own, Some(uuid(9))),
        zeile(5, PresetOrigin::Own, Some(uuid(3))),
        zeile(4, PresetOrigin::Own, Some(uuid(1))),
    ]);
    assert_eq!(entkoppelt(&m), vec![(PresetId(4), None)]);
}

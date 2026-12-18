//! Marketplace-Bereich (N9 Task 12, Spec „Marketplace lesen“,
//! „Herunterladen“, „App: UI“) gegen `FakeNet` und `FakeCatalog`.

mod common;

use common::fake_catalog::Call;
use common::fake_net::FakeNet;
use common::library::{Aufbau, L, bibliothek_mit};
use lumen::strings;
use lumen::ui::ids;
use lumen::view::View;
use lumen_catalog::{AddOutcome, CatalogEvent, PresetId};
use lumen_core::editor::keys::cmd;
use lumen_net::wire::{Author, Meta, PresetDownload, PresetPage, PresetSummary};
use lumen_net::{NetError, NetEvent, NetRequest, Sort};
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

fn summary(n: u8, schema_version: u32) -> PresetSummary {
    PresetSummary {
        id: uuid(n),
        name: format!("Preset {n}"),
        genre: Some("nature".into()),
        description: Some("Beschreibung lang genug".into()),
        author: Author {
            display_name: "Manuel".into(),
        },
        published_at: "2026-12-01T10:30:00Z".into(),
        downloads: u64::from(n),
        schema_version,
        groups: vec!["tone".into()],
        preview_url: format!("/api/v1/marketplace/presets/{}/preview.jpg", uuid(n)),
    }
}

fn meta() -> Meta {
    Meta {
        api_version: 1,
        preset_schema_version: 1,
        min_client_version: semver_null(),
    }
}

fn semver_null() -> lumen_net::__semver::Version {
    lumen_net::__semver::Version::new(0, 1, 0)
}

impl M {
    fn laufen(&mut self, n: usize) {
        self.l.laufen(n);
    }

    fn oeffnen(&mut self) {
        self.l.klick_id(ids::MARKETPLACE_OPEN);
        self.laufen(2);
    }

    fn id_von(&self, f: impl Fn(&NetRequest) -> bool) -> u64 {
        self.net.letzte(f).expect("Auftrag gesendet").0
    }

    fn antworte_meta(&mut self, result: Result<Meta, NetError>) {
        let request_id = self.id_von(|r| matches!(r, NetRequest::Meta));
        self.net.push(NetEvent::Meta { request_id, result });
        self.laufen(2);
    }

    fn antworte_liste(&mut self, items: Vec<PresetSummary>, next: Option<&str>) {
        let request_id = self.id_von(|r| matches!(r, NetRequest::List { .. }));
        self.net.push(NetEvent::Page {
            request_id,
            result: Ok(PresetPage {
                items,
                next_cursor: next.map(str::to_owned),
            }),
        });
        self.laufen(2);
    }

    /// Bereich offen, Meta ok, Liste mit `items`, Konto abgemeldet.
    fn mit_liste(&mut self, items: Vec<PresetSummary>, next: Option<&str>) {
        self.oeffnen();
        self.antworte_meta(Ok(meta()));
        self.antworte_liste(items, next);
        self.antworte_profil_abgemeldet();
    }

    /// Nach `Meta` fragt der Bereich den Anmeldestand (Task 13); ohne
    /// Anmeldung antwortet der Thread mit dem Stand und `NotLoggedIn`.
    fn antworte_profil_abgemeldet(&mut self) {
        let request_id = self.id_von(|r| *r == NetRequest::Profile);
        self.net.push(NetEvent::LoginState {
            state: lumen_net::AccountState::LoggedOut,
            notice: None,
        });
        self.net.push(NetEvent::Profile {
            request_id,
            result: Err(NetError::NotLoggedIn),
        });
        self.laufen(2);
    }

    fn listen(&self) -> Vec<NetRequest> {
        self.net
            .sent()
            .into_iter()
            .map(|(_, r)| r)
            .filter(|r| matches!(r, NetRequest::List { .. }))
            .collect()
    }

    /// Detail oeffnen und herunterladen; liefert die Katalog-Anfrage.
    fn herunterladen(&mut self, p: &PresetSummary) -> u64 {
        self.l.klick_id(&ids::marketplace_card(p.id));
        self.laufen(2);
        assert!(self.l.gibt(ids::MARKETPLACE_DETAIL), "Detail offen");
        self.l.klick_id(ids::MARKETPLACE_DOWNLOAD);
        self.laufen(2);
        let request_id = self.id_von(|r| *r == NetRequest::Download(p.id));
        self.net.push(NetEvent::Downloaded {
            request_id,
            result: Ok(PresetDownload {
                preset: p.clone(),
                body: serde_json::json!({"adjustments": {}}),
            }),
        });
        self.laufen(2);
        self.l
            .fake
            .calls()
            .into_iter()
            .rev()
            .find_map(|c| match c {
                Call::AddMarketplacePreset(remote, req) if remote == p.id.to_string() => Some(req),
                _ => None,
            })
            .expect("Katalog-Auftrag")
    }
}

#[test]
fn start_sendet_keine_netzanfrage() {
    let mut m = app();
    m.laufen(10);
    assert!(m.net.sent().is_empty(), "{:?}", m.net.sent());
    // Reiter da, Liste nicht geladen.
    assert!(m.l.gibt(ids::MARKETPLACE_OPEN));
    assert!(!m.l.gibt(ids::MARKETPLACE_GRID));
    assert_eq!(
        m.net.server().as_deref(),
        Some(lumen::settings::NET_SERVER_DEFAULT)
    );
}

#[test]
fn marketplace_oeffnen_fragt_meta_dann_liste() {
    let mut m = app();
    m.oeffnen();
    assert_eq!(m.l.a().view(), View::Marketplace);
    let sent = m.net.sent_ohne_vorschau();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].1, NetRequest::Meta);
    m.antworte_meta(Ok(meta()));
    assert_eq!(
        m.listen(),
        vec![NetRequest::List {
            genre: None,
            sort: Sort::New,
            cursor: None,
        }]
    );
    m.antworte_liste(vec![summary(1, 1), summary(2, 1)], None);
    // Task 13: Anmeldestand einmal erfragt (hier: abgemeldet).
    m.antworte_profil_abgemeldet();
    assert!(m.l.gibt(ids::MARKETPLACE_GRID));
    assert!(m.l.gibt(&ids::marketplace_card(uuid(1))));
    assert!(m.l.gibt(&ids::marketplace_card(uuid(2))));
    assert!(
        !m.l.gibt(ids::MARKETPLACE_MORE),
        "kein Cursor, kein Nachladen"
    );
    assert!(!m.l.gibt(ids::MARKETPLACE_TOO_OLD));
    // Vorschaubilder anonym ueber die previewUrl.
    let vorschau: Vec<NetRequest> = m
        .net
        .sent()
        .into_iter()
        .map(|(_, r)| r)
        .filter(|r| matches!(r, NetRequest::Preview { .. }))
        .collect();
    assert_eq!(vorschau.len(), 2, "{vorschau:?}");
    // Erneutes Oeffnen mit fertiger Liste laedt nicht neu.
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    assert_eq!(m.net.cancels(), 1, "Schliessen bricht ab");
    let vorher = m.net.sent_ohne_vorschau().len();
    m.oeffnen();
    assert_eq!(m.net.sent_ohne_vorschau().len(), vorher);
}

#[test]
fn offline_zeigt_fehler_und_retry_bibliothek_bleibt_bedienbar() {
    let mut m = app();
    m.oeffnen();
    m.antworte_meta(Err(NetError::Offline));
    assert!(m.l.gibt(ids::MARKETPLACE_ERROR));
    assert_eq!(
        m.l.text(ids::MARKETPLACE_ERROR),
        strings::MARKETPLACE_UNREACHABLE
    );
    assert_eq!(
        m.l.text(ids::MARKETPLACE_ERROR),
        "Marketplace nicht erreichbar."
    );
    assert!(m.l.gibt(ids::MARKETPLACE_RETRY));
    m.l.klick_id(ids::MARKETPLACE_RETRY);
    m.laufen(2);
    let metas = m
        .net
        .sent()
        .iter()
        .filter(|(_, r)| *r == NetRequest::Meta)
        .count();
    assert_eq!(metas, 2, "Erneut versuchen fragt wieder Meta");
    // Zeitlimit ebenso; Server-Fehler 1:1.
    m.antworte_meta(Err(NetError::Server {
        code: "rate_limited".into(),
        message: "Zu viele Anfragen. Bitte warte eine Minute.".into(),
    }));
    assert_eq!(
        m.l.text(ids::MARKETPLACE_ERROR),
        "Zu viele Anfragen. Bitte warte eine Minute."
    );
    // Bibliothek bleibt bedienbar.
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    assert_eq!(m.l.a().view(), View::Library);
    assert!(m.l.gibt(ids::IMAGE_GRID));
    assert!(m.l.gibt(&ids::image_tile(lumen_catalog::ImageId(2))));
    m.l.klick_kachel(2, egui::Modifiers::NONE);
    m.laufen(1);
    assert_eq!(m.l.a().library().active(), Some(lumen_catalog::ImageId(2)));
}

#[test]
fn herunterladen_legt_preset_an_und_meldet() {
    let mut m = app();
    let p = summary(1, 1);
    m.mit_liste(vec![p.clone()], None);
    let req = m.herunterladen(&p);
    let dl = m.l.fake.marketplace_added();
    assert_eq!(dl.len(), 1);
    assert_eq!(dl[0].remote_id, p.id.to_string());
    assert_eq!(dl[0].name, "Preset 1");
    assert_eq!(dl[0].genre.as_deref(), Some("nature"));
    assert_eq!(dl[0].author.as_deref(), Some("Manuel"));
    assert_eq!(dl[0].published_at_ms, Some(1_796_121_000_000));
    assert_eq!(dl[0].schema_version, 1);
    assert_eq!(dl[0].body, serde_json::json!({"adjustments": {}}));
    m.l.fake.push(CatalogEvent::MarketplacePresetAdded {
        req,
        result: Ok(AddOutcome::Added {
            id: PresetId(7),
            name: "Preset 1 (2)".into(),
        }),
    });
    m.laufen(2);
    assert_eq!(
        m.l.text(ids::MARKETPLACE_NOTICE),
        "„Preset 1 (2)“ ist jetzt in deinen Presets."
    );
    assert_eq!(m.l.a().marketplace().local_preset(), Some(PresetId(7)));
    assert!(!m.l.a().marketplace().downloading());
}

#[test]
fn zweites_herunterladen_schon_vorhanden() {
    let mut m = app();
    let p = summary(1, 1);
    m.mit_liste(vec![p.clone()], None);
    let req = m.herunterladen(&p);
    m.l.fake.push(CatalogEvent::MarketplacePresetAdded {
        req,
        result: Ok(AddOutcome::Added {
            id: PresetId(3),
            name: "Preset 1".into(),
        }),
    });
    m.laufen(2);
    let req2 = m.herunterladen(&p);
    assert_ne!(req, req2);
    m.l.fake.push(CatalogEvent::MarketplacePresetAdded {
        req: req2,
        result: Ok(AddOutcome::AlreadyPresent { id: PresetId(3) }),
    });
    m.laufen(2);
    assert_eq!(
        m.l.text(ids::MARKETPLACE_NOTICE),
        "Schon in deinen Presets."
    );
    assert_eq!(m.l.a().marketplace().local_preset(), Some(PresetId(3)));
    // Neuere Version: Hinweis im Detail und in der Meldung.
    let neu = summary(2, 2);
    let mut m = app();
    m.mit_liste(vec![neu.clone()], None);
    let req = m.herunterladen(&neu);
    assert!(m.l.gibt(ids::MARKETPLACE_NEWER));
    assert_eq!(
        m.l.text(ids::MARKETPLACE_NEWER),
        "Mit einer neueren Lumen-Version erstellt."
    );
    m.l.fake.push(CatalogEvent::MarketplacePresetAdded {
        req,
        result: Ok(AddOutcome::Added {
            id: PresetId(9),
            name: "Preset 2".into(),
        }),
    });
    m.laufen(2);
    assert!(
        m.l.text(ids::MARKETPLACE_NOTICE)
            .ends_with(strings::MARKETPLACE_NEWER)
    );
}

#[test]
fn too_old_lesen_ja_veroeffentlichen_aus() {
    let mut m = app();
    m.oeffnen();
    m.antworte_meta(Err(NetError::TooOld));
    assert_eq!(m.listen().len(), 1, "Liste trotzdem geladen");
    m.antworte_liste(vec![summary(1, 1)], None);
    assert!(m.l.gibt(ids::MARKETPLACE_GRID));
    assert!(m.l.gibt(ids::MARKETPLACE_TOO_OLD));
    assert_eq!(
        m.l.text(ids::MARKETPLACE_TOO_OLD),
        "Bitte Lumen aktualisieren."
    );
    assert!(!m.l.a().marketplace().publish_allowed());
    // Mit passender Version erlaubt.
    let mut m = app();
    m.mit_liste(vec![summary(1, 1)], None);
    assert!(m.l.a().marketplace().publish_allowed());
    assert!(!m.l.gibt(ids::MARKETPLACE_TOO_OLD));
}

#[test]
fn sortierung_und_genre_senden_parameter() {
    let mut m = app();
    m.mit_liste(vec![summary(1, 1)], None);
    m.l.klick_id(ids::MARKETPLACE_SORT_POPULAR);
    m.laufen(2);
    assert_eq!(
        m.listen().last(),
        Some(&NetRequest::List {
            genre: None,
            sort: Sort::Popular,
            cursor: None,
        })
    );
    m.antworte_liste(vec![summary(2, 1)], None);
    m.l.waehle(ids::MARKETPLACE_GENRE, strings::GENRE_NATURE);
    m.laufen(2);
    assert_eq!(
        m.listen().last(),
        Some(&NetRequest::List {
            genre: Some("nature".into()),
            sort: Sort::Popular,
            cursor: None,
        })
    );
    m.antworte_liste(vec![summary(3, 1)], None);
    assert!(m.l.gibt(&ids::marketplace_card(uuid(3))));
    assert!(!m.l.gibt(&ids::marketplace_card(uuid(1))), "Liste ersetzt");
    m.l.klick_id(ids::MARKETPLACE_SORT_NEW);
    m.laufen(2);
    assert_eq!(
        m.listen().last(),
        Some(&NetRequest::List {
            genre: Some("nature".into()),
            sort: Sort::New,
            cursor: None,
        })
    );
}

#[test]
fn nachladen_mit_cursor() {
    let mut m = app();
    m.mit_liste(vec![summary(1, 1), summary(2, 1)], Some("2"));
    assert!(m.l.gibt(ids::MARKETPLACE_MORE));
    m.l.klick_id(ids::MARKETPLACE_MORE);
    m.laufen(2);
    assert_eq!(
        m.listen().last(),
        Some(&NetRequest::List {
            genre: None,
            sort: Sort::New,
            cursor: Some("2".into()),
        })
    );
    m.antworte_liste(vec![summary(3, 1)], None);
    for n in 1..=3 {
        assert!(m.l.gibt(&ids::marketplace_card(uuid(n))), "Karte {n}");
    }
    assert!(!m.l.gibt(ids::MARKETPLACE_MORE), "letzte Seite");
}

/// Alle Marketplace-IDs aus `ui_ids.rs` (Szenario fuer `ids_vollstaendig_abgedeckt`).
#[test]
fn testids_vollstaendig() {
    let mut m = app();
    m.oeffnen();
    m.antworte_meta(Err(NetError::Offline));
    assert!(m.l.gibt(ids::MARKETPLACE_ERROR) && m.l.gibt(ids::MARKETPLACE_RETRY));
    m.l.klick_id(ids::MARKETPLACE_RETRY);
    m.laufen(2);
    m.antworte_meta(Err(NetError::TooOld));
    m.antworte_liste(vec![summary(1, 2)], Some("1"));
    let p = summary(1, 2);
    let req = m.herunterladen(&p);
    m.l.fake.push(CatalogEvent::MarketplacePresetAdded {
        req,
        result: Ok(AddOutcome::AlreadyPresent { id: PresetId(1) }),
    });
    m.laufen(2);
    for id in [
        ids::MARKETPLACE_OPEN,
        ids::MARKETPLACE_GRID,
        ids::MARKETPLACE_DETAIL,
        ids::MARKETPLACE_DETAIL_CLOSE,
        ids::MARKETPLACE_DOWNLOAD,
        ids::MARKETPLACE_SORT_NEW,
        ids::MARKETPLACE_SORT_POPULAR,
        ids::MARKETPLACE_GENRE,
        ids::MARKETPLACE_MORE,
        ids::MARKETPLACE_TOO_OLD,
        ids::MARKETPLACE_NOTICE,
        ids::MARKETPLACE_NEWER,
    ] {
        assert!(m.l.gibt(id), "{id} fehlt");
    }
    m.l.klick_id(ids::MARKETPLACE_DETAIL_CLOSE);
    m.laufen(2);
    assert!(!m.l.gibt(ids::MARKETPLACE_DETAIL));
    // Menue-Befehl wie der Reiter.
    m.l.app().dispatch(cmd::VIEW_LIBRARY);
    m.laufen(1);
    m.l.app().dispatch(cmd::VIEW_MARKETPLACE);
    m.laufen(1);
    assert_eq!(m.l.a().view(), View::Marketplace);
}

#[test]
fn ohne_netz_kein_marketplace() {
    let mut l = common::library::bibliothek(2);
    assert!(!l.gibt(ids::MARKETPLACE_OPEN));
    l.app().dispatch(cmd::VIEW_MARKETPLACE);
    l.laufen(1);
    assert_eq!(l.a().view(), View::Library);
}

// ----- Review Task 12, Runde 1 -----

/// JPEG mit 800 x 533 (Server-Vorschauen sind bis 1600 px gross).
fn gross_jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_fn(800, 533, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

/// Beantwortet Vorschau-Anfragen, bis keine neuen mehr kommen; liefert die
/// Zahl der Anfragen je Preset.
fn vorschauen_bedienen(m: &mut M, bytes: &[u8]) -> std::collections::HashMap<Uuid, usize> {
    let mut beantwortet = std::collections::HashSet::new();
    let mut ruhig = 0;
    for _ in 0..400 {
        m.laufen(1);
        let neu: Vec<(u64, Uuid)> = m
            .net
            .sent()
            .into_iter()
            .filter_map(|(r, q)| match q {
                NetRequest::Preview { id, .. } if !beantwortet.contains(&r) => Some((r, id)),
                _ => None,
            })
            .collect();
        if neu.is_empty() {
            ruhig += 1;
            if ruhig > 20 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            continue;
        }
        ruhig = 0;
        for (r, id) in neu {
            beantwortet.insert(r);
            m.net.push(NetEvent::Preview {
                request_id: r,
                id,
                result: Ok(bytes.to_vec()),
            });
        }
    }
    let mut zahl = std::collections::HashMap::new();
    for (_, q) in m.net.sent() {
        if let NetRequest::Preview { id, .. } = q {
            *zahl.entry(id).or_insert(0) += 1;
        }
    }
    zahl
}

#[test]
fn viele_presets_keine_endlosen_vorschauen() {
    let mut m = app();
    let items: Vec<PresetSummary> = (1..=48).map(|n| summary(n, 1)).collect();
    m.mit_liste(items, None);
    let jpeg = gross_jpeg();
    let zahl = vorschauen_bedienen(&mut m, &jpeg);
    assert!(!zahl.is_empty(), "sichtbare Karten holen Vorschauen");
    for (id, n) in &zahl {
        assert_eq!(*n, 1, "Vorschau {id} {n}-mal angefragt");
    }
    assert!(!m.l.a().marketplace().busy(), "nichts mehr ausstehend");
    // Ruhe: weitere Frames senden nichts.
    let vorher = m.net.sent().len();
    m.laufen(10);
    assert_eq!(m.net.sent().len(), vorher);
}

#[test]
fn verlassen_gibt_vorschau_texturen_frei() {
    let mut m = app();
    m.mit_liste(vec![summary(1, 1), summary(2, 1)], None);
    let jpeg = gross_jpeg();
    vorschauen_bedienen(&mut m, &jpeg);
    assert!(m.l.a().marketplace().previews.bytes() > 0);
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    assert_eq!(m.l.a().marketplace().previews.bytes(), 0);
}

#[test]
fn esc_schliesst_detail() {
    let mut m = app();
    let p = summary(1, 1);
    m.mit_liste(vec![p.clone()], None);
    m.l.klick_id(&ids::marketplace_card(p.id));
    m.laufen(2);
    assert!(m.l.gibt(ids::MARKETPLACE_DETAIL));
    m.l.taste(egui::Key::Escape, egui::Modifiers::NONE);
    m.laufen(2);
    assert!(
        !m.l.gibt(ids::MARKETPLACE_DETAIL),
        "Esc schliesst das Detail"
    );
    assert_eq!(m.l.a().view(), View::Marketplace);
}

#[test]
fn verlassen_waehrend_anlegen_haengt_nicht() {
    let mut m = app();
    let p = summary(1, 1);
    m.mit_liste(vec![p.clone()], None);
    let _req = m.herunterladen(&p);
    assert!(
        m.l.a().marketplace().downloading(),
        "Katalog-Antwort steht aus"
    );
    // Antwort des Katalogs geht verloren; Bereich verlassen und zurueck.
    m.l.klick_id(ids::VIEW_LIBRARY);
    m.laufen(2);
    m.oeffnen();
    assert!(!m.l.a().marketplace().downloading());
    assert!(by_label_enabled(&m, ids::MARKETPLACE_DOWNLOAD));
}

fn by_label_enabled(m: &M, id: &str) -> bool {
    use egui_kittest::kittest::NodeT;
    !common::by_test_id(&m.l.h, id)
        .accesskit_node()
        .is_disabled()
}

#[test]
fn meldung_schliessen_hat_eigenes_label() {
    let mut m = app();
    let p = summary(1, 1);
    m.mit_liste(vec![p.clone()], None);
    let req = m.herunterladen(&p);
    m.l.fake.push(CatalogEvent::MarketplacePresetAdded {
        req,
        result: Ok(AddOutcome::AlreadyPresent { id: PresetId(1) }),
    });
    m.laufen(2);
    assert_eq!(m.l.text(ids::MARKETPLACE_NOTICE_CLOSE), "Meldung schließen");
    m.l.klick_id(ids::MARKETPLACE_NOTICE_CLOSE);
    m.laufen(2);
    assert!(!m.l.gibt(ids::MARKETPLACE_NOTICE));
}

#[test]
fn esc_im_marketplace_trotz_alter_entfernen_rueckfrage() {
    // Review Runde 2: eine offene Rueckfrage der Bibliothek frisst das Esc
    // im Marketplace nicht.
    let mut m = app();
    m.l.klick_id(&ids::image_delete(lumen_catalog::ImageId(2)));
    m.laufen(2);
    assert!(m.l.gibt(&ids::image_delete_confirm(lumen_catalog::ImageId(2))));
    let p = summary(1, 1);
    m.mit_liste(vec![p.clone()], None);
    m.l.klick_id(&ids::marketplace_card(p.id));
    m.laufen(2);
    assert!(m.l.gibt(ids::MARKETPLACE_DETAIL));
    m.l.taste(egui::Key::Escape, egui::Modifiers::NONE);
    m.laufen(2);
    assert!(
        !m.l.gibt(ids::MARKETPLACE_DETAIL),
        "erstes Esc schliesst das Detail"
    );
}

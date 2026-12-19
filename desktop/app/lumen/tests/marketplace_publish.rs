//! Veroeffentlichen aus dem Preset-Dialog (N9 Task 14, Spec „Veröffentlichen
//! aus der App“, M7.3, M7.4, Ruling R15) gegen `FakeNet`, `FakeCatalog` und
//! `FakeExport` (Vorschau-Render). Echte JPEGs, `FakeRenderer`.

mod common;

use common::TempDir;
use common::fake_catalog::Call;
use common::fake_export::FakeExport;
use common::fake_net::FakeNet;
use common::library::{Aufbau, L, echte_bibliothek_mit};
use egui::{Event, Key, Modifiers};
use lumen::export_worker::{PreviewDone, PreviewError};
use lumen::strings;
use lumen::ui::ids;
use lumen_catalog::{
    AddOutcome, CatalogEvent, OwnRemote, PresetBodyState, PresetId, PresetOrigin, PresetRow,
    RemoteInfo,
};
use lumen_core::adjustments::Adjustments;
use lumen_core::batch::batch_states;
use lumen_core::editor::EditorState;
use lumen_core::editor::defaults::batch_base_without_edit;
use lumen_core::editor::keys::cmd;
use lumen_core::history::Millis;
use lumen_core::mask::MaskKind;
use lumen_core::presets::{PresetBody, profile_state};
use lumen_core::profile_groups::GroupKey;
use lumen_net::wire::{Author, Meta, PresetDownload, PresetPage, PresetSummary, PublishRequest};
use lumen_net::{AccountState, NetError, NetEvent, NetRequest};
use uuid::Uuid;

const KONTO: &str = "konto-a";
const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xD9];
const SERVER_ID: &str = "3f2b8c1e-5a47-4d0e-9b6a-7c1d2e4f8a90";
/// 2026-12-01 10:30:00 UTC.
const PUBLISHED_MS: i64 = 1_796_121_000_000;

// ----- Aufbau -----

/// Eigenes Preset 21: Belichtung 0,7 und ein Verlauf (setzt tone + masks).
fn eigener_body() -> PresetBody {
    let mut s = EditorState::new();
    s.add_mask(MaskKind::Linear, Millis(1));
    let mut adjustments = Adjustments::new_image();
    adjustments.exposure = 0.7;
    PresetBody {
        adjustments,
        masks: s.to_edit_state().masks,
        geometry: None,
    }
}

fn zeile(id: i64, name: &str, origin: PresetOrigin, body: PresetBodyState) -> PresetRow {
    PresetRow {
        id: PresetId(id),
        name: name.to_owned(),
        origin,
        builtin_key: None,
        body,
        created_at: 0,
        updated_at: 0,
        remote: None,
    }
}

fn remote(id: &str) -> RemoteInfo {
    RemoteInfo {
        id: id.to_owned(),
        genre: None,
        description: None,
        author: None,
        published_at_ms: Some(PUBLISHED_MS),
        downloaded_at_ms: None,
        account: Some(KONTO.to_owned()),
    }
}

/// 21 eigen, 22 eigen beschaedigt, 23 Marketplace, 24 eigen veroeffentlicht,
/// 1 Default.
fn presets() -> Vec<PresetRow> {
    let mut d = zeile(
        1,
        "Basis",
        PresetOrigin::Default,
        PresetBodyState::Ok(eigener_body()),
    );
    d.builtin_key = Some("basis".into());
    let mut m = zeile(
        23,
        "Markt",
        PresetOrigin::Marketplace,
        PresetBodyState::Ok(eigener_body()),
    );
    m.remote = Some(RemoteInfo {
        account: None,
        author: Some("Anna".into()),
        ..remote("11111111-1111-4111-8111-111111111111")
    });
    let mut v = zeile(
        24,
        "Schon draussen",
        PresetOrigin::Own,
        PresetBodyState::Ok(eigener_body()),
    );
    v.remote = Some(remote("22222222-2222-4222-8222-222222222222"));
    vec![
        d,
        m,
        zeile(
            21,
            "Mein Look",
            PresetOrigin::Own,
            PresetBodyState::Ok(eigener_body()),
        ),
        v,
        zeile(
            22,
            "Kaputt",
            PresetOrigin::Own,
            PresetBodyState::Damaged("{".into()),
        ),
    ]
}

struct T {
    l: L,
    net: FakeNet,
    export: FakeExport,
    _dir: TempDir,
}

fn deps(net: &FakeNet, export: Option<&FakeExport>) -> common::library::DepsHook {
    let n = net.clone();
    let e = export.cloned();
    Box::new(move |d| {
        d.net = Some(n.port());
        if let Some(e) = e {
            d.export = Some(Box::new(e));
        }
    })
}

/// Bild 1 im Editor bearbeitbar, Netz und Export als Attrappen.
fn editor(name: &str) -> T {
    let dir = TempDir::new(name);
    let net = FakeNet::new();
    let export = FakeExport::default();
    let mut l = echte_bibliothek_mit(&dir, 2, |_| {}, deps(&net, Some(&export)));
    l.oeffne_editor(1);
    T {
        l,
        net,
        export,
        _dir: dir,
    }
}

fn angemeldet(name: Option<&str>) -> NetEvent {
    NetEvent::LoginState {
        state: AccountState::LoggedIn {
            display_name: name.map(str::to_owned),
            persistent: true,
            account: Some(KONTO.to_owned()),
        },
        notice: None,
    }
}

fn abgemeldet() -> NetEvent {
    NetEvent::LoginState {
        state: AccountState::LoggedOut,
        notice: None,
    }
}

fn summary(id: &str) -> PresetSummary {
    PresetSummary {
        id: Uuid::parse_str(id).unwrap(),
        name: "Mein Look".into(),
        genre: Some("nature".into()),
        description: Some("Kraeftig und warm".into()),
        author: Author {
            display_name: "lichtmaler".into(),
        },
        published_at: "2026-12-01T10:30:00Z".into(),
        downloads: 0,
        schema_version: 1,
        groups: vec!["tone".into(), "masks".into()],
        preview_url: format!("/api/v1/marketplace/presets/{id}/preview.jpg?v=1"),
    }
}

impl T {
    fn laufen(&mut self, n: usize) {
        self.l.laufen(n);
    }

    fn push(&mut self, e: NetEvent) {
        self.net.push(e);
        self.laufen(2);
    }

    fn zahl(&self, f: impl Fn(&NetRequest) -> bool) -> usize {
        self.net.sent().iter().filter(|(_, r)| f(r)).count()
    }

    fn id_von(&self, f: impl Fn(&NetRequest) -> bool) -> u64 {
        self.net.letzte(f).expect("Auftrag gesendet").0
    }

    /// Dialog per `P` oeffnen und die Liste beantworten.
    fn dialog(&mut self) {
        self.l.taste(Key::P, Modifiers::NONE);
        assert!(self.l.a().preset_dialog_open(), "Dialog offen");
        self.l.antworte_presets(presets());
        assert!(self.l.gibt(ids::PRESET_LIST));
    }

    fn waehle(&mut self, id: i64) {
        self.l.klick_id(&ids::preset_select(PresetId(id)));
        self.laufen(1);
    }

    /// Stand bekannt (angemeldet) und Formular fuer Preset 21 offen.
    fn formular(&mut self, name: Option<&str>) {
        self.push(angemeldet(name));
        self.dialog();
        self.waehle(21);
        self.l.klick_id(ids::PRESET_PUBLISH_OPEN);
        self.laufen(2);
        assert!(self.l.gibt(ids::PRESET_PUBLISH_PANEL), "Formular offen");
    }

    /// Text tippen (Taste + Text-Ereignis, wie ein echtes Fenster).
    fn tippe(&mut self, s: &str) {
        for ch in s.chars() {
            let key = Key::from_name(&ch.to_uppercase().to_string());
            self.l.schritt(|i| {
                if let Some(key) = key {
                    i.events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    });
                }
                i.events.push(Event::Text(ch.to_string()));
            });
        }
        self.laufen(1);
    }

    fn feld(&mut self, id: &str, text: &str) {
        self.l.klick_id(id);
        self.laufen(1);
        assert_eq!(self.l.fokus_id().as_deref(), Some(id), "Fokus in {id}");
        self.tippe(text);
    }

    fn genre(&mut self) {
        self.l
            .waehle(ids::PRESET_PUBLISH_GENRE, strings::GENRE_NATURE);
        self.laufen(1);
    }

    /// Genre, Beschreibung und Haken (alles Pflicht ausser Handle).
    fn ausfuellen(&mut self) {
        self.genre();
        self.feld(ids::PRESET_PUBLISH_DESCRIPTION, "Kraeftig und warm");
        self.l.klick_id(ids::PRESET_PUBLISH_CONSENT);
        self.laufen(1);
    }

    fn senden_aus(&self) -> bool {
        self.l.aus(ids::PRESET_PUBLISH_SEND)
    }

    fn senden(&mut self) {
        assert!(!self.senden_aus(), "Senden an");
        self.l.klick_id(ids::PRESET_PUBLISH_SEND);
        self.laufen(2);
    }

    /// Letzter Vorschau-Auftrag (Nummer, Auftrag).
    fn vorschau(&self) -> Option<(u64, lumen::export_worker::PreviewJob)> {
        self.export.0.lock().unwrap().previews.last().cloned()
    }

    fn vorschau_fertig(&mut self, result: Result<Vec<u8>, PreviewError>) {
        let (id, _) = self.vorschau().expect("Vorschau-Auftrag");
        self.export.push_preview(PreviewDone { id, result });
        self.laufen(2);
    }

    fn publish(&self) -> Option<(u64, PublishRequest, Vec<u8>)> {
        self.net
            .sent()
            .into_iter()
            .rev()
            .find_map(|(id, r)| match r {
                NetRequest::Publish {
                    preset,
                    preview_jpeg,
                } => Some((id, preset, preview_jpeg)),
                _ => None,
            })
    }

    fn remote_calls(&self) -> Vec<(PresetId, Option<OwnRemote>)> {
        self.l
            .fake
            .calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::SetPresetRemote(id, r, _) => Some((id, r)),
                _ => None,
            })
            .collect()
    }
}

// ----- Tests -----

/// Decoder, der eine Vorschau liefert und den Decode bis zum Abbruch
/// anhaelt (Bild bleibt in `Stage::Preview`, kein Bild fuer die Vorschau).
struct HalteDecoder;

const HALTE_KENNUNG: &[u8] = b"LUMENT14HALT";

impl lumen_raw::Decoder for HalteDecoder {
    fn id(&self) -> &str {
        "lumen-t14-halt"
    }

    fn probe(&self, head: &[u8], _ext: &str) -> lumen_raw::Claim {
        if head.len() > 4 + HALTE_KENNUNG.len()
            && &head[4..4 + HALTE_KENNUNG.len()] == HALTE_KENNUNG
        {
            lumen_raw::Claim::Primary
        } else {
            lumen_raw::Claim::No
        }
    }

    fn embedded_preview(
        &self,
        _src: &lumen_raw::RawSource,
        _min: u32,
    ) -> Result<Option<Vec<u8>>, lumen_raw::RawError> {
        let img =
            image::RgbImage::from_fn(32, 24, |x, y| image::Rgb([x as u8 * 8, y as u8 * 8, 90]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        Ok(Some(out.into_inner()))
    }

    fn decode(
        &self,
        _src: &lumen_raw::RawSource,
        _mode: lumen_raw::DecodeMode,
        cx: &lumen_raw::TaskCx,
        _out: &mut dyn lumen_raw::ImageSink,
    ) -> Result<lumen_raw::RawMeta, lumen_raw::RawError> {
        while !cx.is_cancelled() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Err(lumen_raw::RawError::Cancelled)
    }
}

#[test]
fn knopf_aus_ohne_bild() {
    let dir = TempDir::new("t14-ohne-bild");
    let mut z = common::library::zeile(1);
    z.path = dir.join("halt.NEF");
    let mut b = b"II*\0".to_vec();
    b.extend_from_slice(HALTE_KENNUNG);
    b.resize(256, 0);
    std::fs::write(&z.path, b).unwrap();
    let net = FakeNet::new();
    let export = FakeExport::default();
    let n = net.clone();
    let e = export.clone();
    let mut l = common::library::bibliothek_ids(
        vec![lumen_catalog::ImageId(1)],
        Aufbau {
            zeilen: [(1, z)].into_iter().collect(),
            deps: Box::new(move |d| {
                let mut r = lumen_raw::DecoderRegistry::with_builtin();
                r.register(std::sync::Arc::new(HalteDecoder), 10);
                d.registry = std::sync::Arc::new(r);
                d.net = Some(n.port());
                d.export = Some(Box::new(e));
            }),
            ..Default::default()
        },
    );
    l.oeffne_editor_bis(1, lumen::session::Stage::Preview);
    let mut t = T {
        l,
        net,
        export,
        _dir: dir,
    };
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    assert!(t.l.gibt(ids::PRESET_PUBLISH_NO_IMAGE));
    assert_eq!(
        t.l.text(ids::PRESET_PUBLISH_NO_IMAGE),
        "Wähle ein Bild für die Vorschau."
    );
    assert!(t.senden_aus(), "ohne Bild kein Senden");
    t.l.klick_id(ids::PRESET_PUBLISH_SEND);
    t.laufen(2);
    assert!(t.vorschau().is_none());
    assert_eq!(t.zahl(|r| matches!(r, NetRequest::Publish { .. })), 0);
}

#[test]
fn nicht_angemeldet_startet_login() {
    let mut t = editor("t14-login");
    t.dialog();
    t.waehle(21);
    // Stand unbekannt: erst fragen (Schluesselbund), dann anmelden.
    t.l.klick_id(ids::PRESET_PUBLISH_OPEN);
    t.laufen(2);
    assert_eq!(t.zahl(|r| *r == NetRequest::Profile), 1);
    assert_eq!(t.zahl(|r| *r == NetRequest::Login), 0);
    let request_id = t.id_von(|r| *r == NetRequest::Profile);
    t.push(abgemeldet());
    t.push(NetEvent::Profile {
        request_id,
        result: Err(NetError::NotLoggedIn),
    });
    assert_eq!(t.zahl(|r| *r == NetRequest::Login), 1);
    assert!(t.l.gibt(ids::PRESET_PUBLISH_PANEL));
    assert!(t.senden_aus());
    // Anmeldung abgebrochen, zweiter Klick: Stand bekannt, sofort anmelden.
    t.l.klick_id(ids::PRESET_PUBLISH_CANCEL);
    t.laufen(2);
    t.l.klick_id(ids::PRESET_PUBLISH_OPEN);
    t.laufen(2);
    assert_eq!(t.zahl(|r| *r == NetRequest::Profile), 1);
    assert_eq!(t.zahl(|r| *r == NetRequest::Login), 2);
    // Angemeldet: Formular bedienbar, ohne neues Profil.
    t.push(angemeldet(Some("lichtmaler")));
    t.ausfuellen();
    assert!(!t.senden_aus());
    // Kein Netz ausser auf Nutzeraktion, keine Vorschau ohne Senden.
    assert!(t.vorschau().is_none());
}

#[test]
fn ohne_handle_feld_pflicht_und_set_handle_vor_publish() {
    let mut t = editor("t14-handle");
    t.formular(None);
    assert!(t.l.gibt(ids::PRESET_PUBLISH_HANDLE));
    assert!(t.l.hat_text("Name im Marketplace"));
    t.ausfuellen();
    assert!(t.senden_aus(), "Handle ist Pflicht");
    t.feld(ids::PRESET_PUBLISH_HANDLE, "lichtmaler");
    t.senden();
    assert_eq!(
        t.zahl(|r| *r == NetRequest::SetHandle("lichtmaler".into())),
        1
    );
    assert!(t.vorschau().is_some(), "Vorschau rendert parallel");
    t.vorschau_fertig(Ok(JPEG.to_vec()));
    assert!(t.publish().is_none(), "erst Handle, dann Veroeffentlichen");
    let handle_req = t.id_von(|r| matches!(r, NetRequest::SetHandle(_)));
    t.push(angemeldet(Some("lichtmaler")));
    t.push(NetEvent::Profile {
        request_id: handle_req,
        result: Ok(lumen_net::wire::Profile {
            id: Uuid::from_bytes([9; 16]),
            handle: Some("lichtmaler".into()),
            bio: None,
        }),
    });
    let (publish_req, preset, jpeg) = t.publish().expect("Publish gesendet");
    assert!(handle_req < publish_req);
    assert_eq!(jpeg, JPEG);
    assert_eq!(preset.name, "Mein Look");
    assert_eq!(preset.genre.as_deref(), Some("nature"));
    assert_eq!(preset.description.as_deref(), Some("Kraeftig und warm"));
    assert_eq!(preset.schema_version, lumen_net::PRESET_SCHEMA_VERSION);
    // Gruppen = was das Preset setzt (Belichtung, Verlauf).
    assert_eq!(preset.groups, vec!["tone".to_owned(), "masks".to_owned()]);
    let body: PresetBody = serde_json::from_value(preset.body).expect("Body");
    assert_eq!(body, eigener_body());
}

#[test]
fn handle_regel_wie_server() {
    use lumen::marketplace::publish::handle_valid;
    for ok in [
        "abc",
        "lichtmaler",
        "max-mueller-2",
        "0-9",
        &"a".repeat(40),
        "  abc  ",
    ] {
        assert!(handle_valid(ok), "gueltig: {ok:?}");
    }
    for falsch in [
        "",
        "jo",
        "Manuel",
        "max mueller",
        "max_mueller",
        "m\u{fc}ller",
        "a.b",
        &"a".repeat(41),
    ] {
        assert!(!handle_valid(falsch), "ungueltig: {falsch:?}");
    }
}

#[test]
fn ungueltiger_handle_knopf_aus_mit_hinweis() {
    let mut t = editor("t14-handle-regel");
    t.formular(None);
    assert!(t.l.hat_text(strings::PRESET_PUBLISH_HANDLE_RULE));
    t.ausfuellen();
    t.feld(ids::PRESET_PUBLISH_HANDLE, "jo");
    assert!(t.senden_aus(), "zu kurz");
    t.tippe("-1");
    assert!(!t.senden_aus(), "jo-1 gueltig");
    t.tippe("X");
    assert!(t.senden_aus(), "Grossbuchstabe");
    assert!(
        t.net
            .sent()
            .iter()
            .all(|(_, r)| !matches!(r, NetRequest::SetHandle(_))),
        "nichts gesendet"
    );
}

#[test]
fn handle_fehler_kein_publish() {
    let mut t = editor("t14-handle-fehler");
    t.formular(None);
    t.ausfuellen();
    t.feld(ids::PRESET_PUBLISH_HANDLE, "lichtmaler");
    t.senden();
    let handle_req = t.id_von(|r| matches!(r, NetRequest::SetHandle(_)));
    t.vorschau_fertig(Ok(JPEG.to_vec()));
    t.push(NetEvent::Profile {
        request_id: handle_req,
        result: Err(NetError::Server {
            code: "handle_taken".into(),
            message: "Dieser Name ist schon vergeben.".into(),
        }),
    });
    assert!(t.publish().is_none());
    assert_eq!(
        t.l.text(ids::PRESET_PUBLISH_ERROR),
        "Dieser Name ist schon vergeben."
    );
    assert!(!t.senden_aus(), "erneut senden moeglich");
}

#[test]
fn haken_pflicht() {
    let mut t = editor("t14-haken");
    t.formular(Some("lichtmaler"));
    assert!(
        t.l.hat_text("Das Vorschaubild wird öffentlich. Achte darauf, wer darauf zu sehen ist.")
    );
    assert!(!t.l.gibt(ids::PRESET_PUBLISH_HANDLE), "Handle bekannt");
    t.genre();
    t.feld(ids::PRESET_PUBLISH_DESCRIPTION, "Kraeftig und warm");
    assert!(t.senden_aus(), "ohne Haken aus");
    t.l.klick_id(ids::PRESET_PUBLISH_CONSENT);
    t.laufen(1);
    assert!(!t.senden_aus());
    t.l.klick_id(ids::PRESET_PUBLISH_CONSENT);
    t.laufen(1);
    assert!(t.senden_aus(), "Haken weg: wieder aus");
}

#[test]
fn genre_und_beschreibung_pflicht_min_10() {
    let mut t = editor("t14-pflicht");
    t.formular(Some("lichtmaler"));
    t.l.klick_id(ids::PRESET_PUBLISH_CONSENT);
    t.laufen(1);
    t.feld(ids::PRESET_PUBLISH_DESCRIPTION, "123456789");
    assert!(t.senden_aus(), "ohne Genre und mit 9 Zeichen");
    t.genre();
    assert!(t.senden_aus(), "9 Zeichen");
    t.feld(ids::PRESET_PUBLISH_DESCRIPTION, "0");
    assert_eq!(t.l.wert(ids::PRESET_PUBLISH_DESCRIPTION), "1234567890");
    assert!(!t.senden_aus(), "10 Zeichen");
    // Name vorbelegt.
    assert_eq!(t.l.wert(ids::PRESET_PUBLISH_NAME), "Mein Look");
}

#[test]
fn vorschau_basis_ohne_edit_mit_preset_und_grenze() {
    let mut t = editor("t14-vorschau");
    // Eigener Stand im Editor zaehlt nicht fuer die Vorschau.
    t.l.app()
        .set_adjustment(lumen_core::adjustments::AdjustmentKey::Contrast, 40.0);
    t.laufen(1);
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    assert!(t.vorschau().is_none(), "kein Bild ohne Nutzeraktion");
    t.senden();
    let (_, job) = t.vorschau().expect("Vorschau-Auftrag");
    let basis = batch_base_without_edit(false, None, None, None);
    let erwartet = batch_states(
        &[basis],
        &profile_state(&eigener_body()),
        &GroupKey::ALL.into_iter().collect(),
    )
    .unwrap()
    .remove(0);
    assert_eq!(job.state, erwartet);
    assert_eq!(job.state.adjustments.contrast, 0.0);
    assert!(job.path.ends_with("b1.jpg"), "{:?}", job.path);
    // Grenze: 1 MiB minus Teil `preset` minus 4 KiB.
    t.vorschau_fertig(Ok(JPEG.to_vec()));
    let (_, preset, _) = t.publish().expect("Publish");
    let json = serde_json::to_vec(&preset).unwrap();
    assert_eq!(job.limit, lumen_export::preview_limit(json.len()));
}

#[test]
fn vorschau_zu_gross_fehlertext() {
    let mut t = editor("t14-zu-gross");
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    t.vorschau_fertig(Err(PreviewError::TooBig));
    assert!(t.publish().is_none());
    assert_eq!(t.l.text(ids::PRESET_PUBLISH_ERROR), "Vorschaubild zu groß.");
}

#[test]
fn erfolg_setzt_remote_id_und_zeigt_datum() {
    let mut t = editor("t14-erfolg");
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    assert_eq!(t.zahl(|r| matches!(r, NetRequest::SetHandle(_))), 0);
    t.vorschau_fertig(Ok(JPEG.to_vec()));
    let (request_id, _, _) = t.publish().expect("Publish");
    t.push(NetEvent::Published {
        request_id,
        result: Ok(summary(SERVER_ID)),
    });
    assert_eq!(
        t.remote_calls(),
        vec![(
            PresetId(21),
            Some(OwnRemote {
                remote_id: SERVER_ID.into(),
                published_at_ms: PUBLISHED_MS,
                account: Some(KONTO.into()),
            })
        )]
    );
    assert!(!t.l.gibt(ids::PRESET_PUBLISH_PANEL), "Formular zu");
    assert!(
        !t.l.gibt(ids::PRESET_PUBLISH_OPEN),
        "M7.3: nicht noch einmal"
    );
    assert_eq!(
        t.l.text(ids::PRESET_PUBLISHED_AT),
        "Veröffentlicht am 01.12.2026"
    );
}

/// Final-Review N9 (app#3): ein gesendetes Veroeffentlichen haelt das
/// Beenden mit der Rueckfrage auf wie ein Export-Stapel; davor nicht.
#[test]
fn beenden_fragt_bei_gesendetem_veroeffentlichen() {
    let mut t = editor("t14-beenden");
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    // Vorschau laeuft noch, nichts gesendet: Beenden fragt nicht.
    assert!(!t.l.a().publish_sent());
    t.vorschau_fertig(Ok(JPEG.to_vec()));
    let (request_id, _, _) = t.publish().expect("Publish");
    assert!(t.l.a().publish_sent());
    t.l.app().dispatch(cmd::FILE_QUIT);
    t.laufen(1);
    assert!(t.l.gibt(ids::EXPORT_QUIT_DIALOG));
    assert!(t.l.hat_text(strings::PUBLISH_QUIT));
    assert!(!t.l.hat_text("Export läuft"), "kein Export-Text");
    // Abbrechen: App laeuft weiter.
    t.l.klick_id(ids::EXPORT_QUIT_CANCEL);
    t.laufen(1);
    assert_eq!(t.l.a().export_quit_question(), None);
    // Erneut beenden; die Antwort kommt: Rueckfrage erledigt sich.
    t.l.app().dispatch(cmd::FILE_QUIT);
    t.laufen(1);
    assert!(t.l.gibt(ids::EXPORT_QUIT_DIALOG));
    t.push(NetEvent::Published {
        request_id,
        result: Ok(summary(SERVER_ID)),
    });
    assert_eq!(t.l.a().export_quit_question(), None);
    assert!(!t.l.gibt(ids::EXPORT_QUIT_DIALOG));
    assert_eq!(t.remote_calls().len(), 1, "Server-ID gemerkt");
}

#[test]
fn server_fehler_text_1zu1() {
    for (code, message) in [
        ("name_taken", "Du hast schon ein Preset mit diesem Namen."),
        (
            "publish_blocked",
            "Dein Konto darf gerade nichts veröffentlichen.",
        ),
        ("quota", "Du hast die Höchstzahl an Presets erreicht."),
        (
            "rate_limited",
            "Zu viele Anfragen. Bitte versuche es später erneut.",
        ),
        (
            "schema_too_new",
            "Der Server kennt dieses Preset-Format noch nicht.",
        ),
    ] {
        let mut t = editor(&format!("t14-fehler-{code}"));
        t.formular(Some("lichtmaler"));
        t.ausfuellen();
        t.senden();
        t.vorschau_fertig(Ok(JPEG.to_vec()));
        let (request_id, _, _) = t.publish().expect("Publish");
        t.push(NetEvent::Published {
            request_id,
            result: Err(NetError::Server {
                code: code.into(),
                message: message.into(),
            }),
        });
        assert_eq!(t.l.text(ids::PRESET_PUBLISH_ERROR), message, "{code}");
        assert!(t.remote_calls().is_empty());
        assert!(t.l.gibt(ids::PRESET_PUBLISH_PANEL), "Formular bleibt");
        assert!(!t.senden_aus(), "{code}: erneut senden moeglich");
    }
    // Offline: fester Text.
    let mut t = editor("t14-fehler-offline");
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    t.vorschau_fertig(Ok(JPEG.to_vec()));
    let (request_id, _, _) = t.publish().expect("Publish");
    t.push(NetEvent::Published {
        request_id,
        result: Err(NetError::Offline),
    });
    assert_eq!(
        t.l.text(ids::PRESET_PUBLISH_ERROR),
        strings::MARKETPLACE_UNREACHABLE
    );
}

#[test]
fn damaged_oder_marketplace_preset_kein_publish() {
    let mut t = editor("t14-kein-publish");
    t.push(angemeldet(Some("lichtmaler")));
    t.dialog();
    t.waehle(21);
    assert!(t.l.gibt(ids::PRESET_PUBLISH_OPEN), "eigenes Preset");
    for id in [22, 23, 1] {
        t.waehle(id);
        assert!(!t.l.gibt(ids::PRESET_PUBLISH_OPEN), "Preset {id}");
    }
    // Veroeffentlichtes eigenes Preset: Datum statt Knopf.
    t.waehle(24);
    assert!(!t.l.gibt(ids::PRESET_PUBLISH_OPEN));
    assert_eq!(
        t.l.text(ids::PRESET_PUBLISHED_AT),
        "Veröffentlicht am 01.12.2026"
    );
}

#[test]
fn loeschen_veroeffentlicht_warnt() {
    let mut t = editor("t14-loeschen");
    t.dialog();
    t.l.klick_id(&ids::preset_delete(PresetId(24)));
    t.laufen(1);
    let w = ids::preset_delete_public_warning(PresetId(24));
    assert!(t.l.gibt(&w));
    assert_eq!(
        t.l.text(&w),
        "Die veröffentlichte Fassung bleibt im Marketplace. Zum Entfernen dort zurückziehen."
    );
    t.l.klick_id(&ids::preset_delete_cancel(PresetId(24)));
    t.l.klick_id(&ids::preset_delete(PresetId(21)));
    t.laufen(1);
    assert!(!t.l.gibt(&ids::preset_delete_public_warning(PresetId(21))));
    // Marketplace-Kopie: keine Warnung (nicht selbst veroeffentlicht).
    t.l.klick_id(&ids::preset_delete_cancel(PresetId(21)));
    t.l.klick_id(&ids::preset_delete(PresetId(23)));
    t.laufen(1);
    assert!(!t.l.gibt(&ids::preset_delete_public_warning(PresetId(23))));
    // Loeschen zieht nicht zurueck.
    t.l.klick_id(&ids::preset_delete_confirm(PresetId(23)));
    t.laufen(2);
    assert_eq!(t.zahl(|r| matches!(r, NetRequest::Withdraw(_))), 0);
}

#[test]
fn dialog_zu_waehrend_veroeffentlichen_setzt_trotzdem_remote() {
    let mut t = editor("t14-dialog-zu");
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    t.vorschau_fertig(Ok(JPEG.to_vec()));
    let (request_id, _, _) = t.publish().expect("Publish");
    // Bereichswechsel waehrend des Auftrags bricht ihn nicht ab.
    t.l.klick_id(ids::PRESET_CLOSE);
    t.laufen(1);
    t.l.app().dispatch(cmd::VIEW_MARKETPLACE);
    t.laufen(2);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.laufen(2);
    t.push(NetEvent::Published {
        request_id,
        result: Ok(summary(SERVER_ID)),
    });
    assert_eq!(t.remote_calls().len(), 1);
}

#[test]
fn m74_heruntergeladen_in_presets_anzeigen() {
    let mut t = editor("t14-m74");
    t.l.app().dispatch(cmd::VIEW_MARKETPLACE);
    t.laufen(2);
    let request_id = t.id_von(|r| matches!(r, NetRequest::Meta));
    t.push(NetEvent::Meta {
        request_id,
        result: Ok(Meta {
            api_version: 1,
            preset_schema_version: 1,
            min_client_version: lumen_net::__semver::Version::new(0, 1, 0),
        }),
    });
    let p = summary(SERVER_ID);
    let request_id = t.id_von(|r| matches!(r, NetRequest::List { .. }));
    t.push(NetEvent::Page {
        request_id,
        result: Ok(PresetPage {
            items: vec![p.clone()],
            next_cursor: None,
        }),
    });
    t.l.klick_id(&ids::marketplace_card(p.id));
    t.laufen(2);
    t.l.klick_id(ids::MARKETPLACE_DOWNLOAD);
    t.laufen(2);
    let request_id = t.id_von(|r| *r == NetRequest::Download(p.id));
    t.push(NetEvent::Downloaded {
        request_id,
        result: Ok(PresetDownload {
            preset: p.clone(),
            body: serde_json::json!({"adjustments": {}}),
        }),
    });
    let req =
        t.l.fake
            .calls()
            .into_iter()
            .rev()
            .find_map(|c| match c {
                Call::AddMarketplacePreset(_, req) => Some(req),
                _ => None,
            })
            .expect("Katalog-Auftrag");
    t.l.fake.push(CatalogEvent::MarketplacePresetAdded {
        req,
        result: Ok(AddOutcome::AlreadyPresent { id: PresetId(23) }),
    });
    t.laufen(2);
    assert!(t.l.gibt(ids::MARKETPLACE_SHOW_IN_PRESETS));
    t.l.klick_id(ids::MARKETPLACE_SHOW_IN_PRESETS);
    t.laufen(2);
    assert!(t.l.a().preset_dialog_open(), "Dialog offen");
    t.l.antworte_presets(presets());
    assert_eq!(
        t.l.a().preset_dialog().and_then(|d| d.selected),
        Some(PresetId(23))
    );
    assert!(
        t.l.gibt(ids::PRESET_SELECTED_NAME),
        "Auswahl sichtbar im Fuss"
    );
    assert_eq!(t.l.text(ids::PRESET_SELECTED_NAME), "„Markt“");
}

// ----- Review Fixrunde 1 -----

/// Bis `Publish` gesendet: Vorschau fertig melden, Auftrag zurueck.
fn bis_publish(t: &mut T) -> u64 {
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    t.vorschau_fertig(Ok(JPEG.to_vec()));
    t.publish().expect("Publish gesendet").0
}

#[test]
fn abbrechen_vor_senden_bricht_ab() {
    // Vorschau rendert noch: „Abbrechen“ bricht wirklich ab.
    let mut t = editor("t14f-abbrechen");
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    assert!(t.vorschau().is_some());
    assert!(!t.l.aus(ids::PRESET_PUBLISH_CANCEL), "Abbrechen bedienbar");
    t.l.klick_id(ids::PRESET_PUBLISH_CANCEL);
    t.laufen(2);
    assert!(!t.l.gibt(ids::PRESET_PUBLISH_PANEL), "Formular zu");
    assert!(!t.l.a().publishing(), "Auftrag verworfen");
    // Die spaete Vorschau loest nichts mehr aus.
    t.vorschau_fertig(Ok(JPEG.to_vec()));
    assert!(t.publish().is_none(), "nichts veroeffentlicht");
    // Erneut oeffnen und senden geht.
    t.l.klick_id(ids::PRESET_PUBLISH_OPEN);
    t.laufen(2);
    assert!(t.l.gibt(ids::PRESET_PUBLISH_PANEL));
}

#[test]
fn nach_senden_kein_abbrechen_und_esc_schliesst_nicht() {
    let mut t = editor("t14f-gesendet");
    bis_publish(&mut t);
    assert!(t.l.aus(ids::PRESET_PUBLISH_CANCEL), "Abbrechen aus");
    assert_eq!(
        t.l.text(ids::PRESET_PUBLISH_LOCKED),
        strings::PRESET_PUBLISH_LOCKED
    );
    t.l.taste(Key::Escape, Modifiers::NONE);
    t.laufen(2);
    assert!(t.l.gibt(ids::PRESET_PUBLISH_PANEL), "Esc schliesst nicht");
    assert!(t.l.a().preset_dialog_open());
}

#[test]
fn fehler_nach_schliessen_wird_angesagt() {
    let mut t = editor("t14f-fehler-zu");
    let request_id = bis_publish(&mut t);
    // Dialog geht zu (Bereichswechsel), das Veroeffentlichen laeuft weiter.
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.laufen(2);
    assert!(!t.l.a().preset_dialog_open());
    t.push(NetEvent::Published {
        request_id,
        result: Err(NetError::Server {
            code: "quota".into(),
            message: "Du hast die Höchstzahl an Presets erreicht.".into(),
        }),
    });
    assert_eq!(
        t.l.a().announcement(),
        "Du hast die Höchstzahl an Presets erreicht."
    );
    let n = t.l.a().marketplace().notice().expect("Meldung");
    assert!(n.error);
    assert_eq!(n.text, "Du hast die Höchstzahl an Presets erreicht.");
}

#[test]
fn profil_offline_zeigt_fehler_statt_login() {
    let mut t = editor("t14f-offline");
    t.dialog();
    t.waehle(21);
    t.l.klick_id(ids::PRESET_PUBLISH_OPEN);
    t.laufen(2);
    let request_id = t.id_von(|r| *r == NetRequest::Profile);
    t.push(NetEvent::Profile {
        request_id,
        result: Err(NetError::Offline),
    });
    assert_eq!(t.zahl(|r| *r == NetRequest::Login), 0, "kein Login");
    assert_eq!(
        t.l.text(ids::PRESET_PUBLISH_ERROR),
        strings::MARKETPLACE_UNREACHABLE
    );
}

#[test]
fn ohne_vollbild_wartet_auf_vollbild() {
    // Kein zweiter voller Decode auf `lumen-export`: die Vorschau wartet auf
    // das Vollbild des Editors.
    let mut t = editor("t14f-vollbild");
    t.l.warte("Vollbild", |l| l.a().__has_full_image());
    t.l.app().__forget_full_image();
    assert!(!t.l.a().__has_full_image());
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    let ende = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while t.vorschau().is_none() {
        assert!(std::time::Instant::now() < ende, "kein Auftrag");
        t.laufen(1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Jeder Auftrag traegt das Vollbild des Editors (nie `full: None`).
    let alle = t.export.0.lock().unwrap().previews.clone();
    assert_eq!(alle.len(), 1);
    let job = &alle[0].1;
    assert!(job.full.is_some(), "Vollbild des Editors");
}

#[test]
fn veroeffentlicht_waehrend_abgleich_echter_weg() {
    // R15-Wettlauf ueber den echten Weg: eigene Liste (ohne das neue Preset)
    // kommt vor `Published`, die Katalog-Liste danach mit der neuen
    // Server-ID; nur das wirklich fehlende eigene Preset wird entkoppelt.
    let mut t = editor("t14f-wettlauf");
    let publish_req = bis_publish(&mut t);
    t.l.app().dispatch(cmd::VIEW_MARKETPLACE);
    t.laufen(2);
    let request_id = t.id_von(|r| matches!(r, NetRequest::Meta));
    t.push(NetEvent::Meta {
        request_id,
        result: Ok(Meta {
            api_version: 1,
            preset_schema_version: 1,
            min_client_version: lumen_net::__semver::Version::new(0, 1, 0),
        }),
    });
    t.laufen(2);
    let request_id = t.id_von(|r| *r == NetRequest::MyPublished);
    t.push(NetEvent::MyPublished {
        request_id,
        result: Ok(Vec::new()),
    });
    t.push(NetEvent::Published {
        request_id: publish_req,
        result: Ok(summary(SERVER_ID)),
    });
    let mut neu = zeile(
        21,
        "Mein Look",
        PresetOrigin::Own,
        PresetBodyState::Ok(eigener_body()),
    );
    neu.remote = Some(remote(SERVER_ID));
    let mut alt = zeile(
        24,
        "Schon draussen",
        PresetOrigin::Own,
        PresetBodyState::Ok(eigener_body()),
    );
    alt.remote = Some(remote("22222222-2222-4222-8222-222222222222"));
    t.l.antworte_presets(vec![neu, alt]);
    let entkoppelt: Vec<PresetId> = t
        .remote_calls()
        .into_iter()
        .filter(|(_, r)| r.is_none())
        .map(|(id, _)| id)
        .collect();
    assert_eq!(entkoppelt, vec![PresetId(24)]);
}

// ----- Review Fixrunde 2 -----

/// Formular gesendet, Vorschau rendert noch (kein `Publish`).
fn gesendet_vor_publish(t: &mut T) -> u64 {
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    let (id, _) = t.vorschau().expect("Vorschau-Auftrag");
    assert!(t.publish().is_none());
    id
}

/// Spaete Vorschau: es darf nichts veroeffentlicht werden.
fn spaete_vorschau_ohne_publish(t: &mut T, id: u64) {
    t.export.push_preview(PreviewDone {
        id,
        result: Ok(JPEG.to_vec()),
    });
    t.laufen(3);
    assert!(t.publish().is_none(), "nichts veroeffentlicht");
    assert!(!t.l.a().publishing(), "Auftrag verworfen");
    assert!(
        t.export.0.lock().unwrap().cancelled_previews.contains(&id),
        "Vorschau aus der Warteschlange genommen"
    );
}

#[test]
fn esc_vor_senden_verwirft_auftrag() {
    let mut t = editor("t14f2-esc");
    let id = gesendet_vor_publish(&mut t);
    t.l.taste(Key::Escape, Modifiers::NONE);
    t.laufen(2);
    assert!(
        !t.l.gibt(ids::PRESET_PUBLISH_PANEL),
        "Esc schliesst vor dem Senden"
    );
    spaete_vorschau_ohne_publish(&mut t, id);
}

#[test]
fn preset_wechsel_vor_senden_verwirft_auftrag() {
    let mut t = editor("t14f2-wechsel");
    let id = gesendet_vor_publish(&mut t);
    // Auswahl im Dialog unter dem Formular aendern (wie ein Klick auf eine
    // andere Zeile).
    t.l.app()
        .__preset_dialog_mut()
        .expect("Dialog")
        .select(PresetId(24));
    t.laufen(2);
    assert!(!t.l.gibt(ids::PRESET_PUBLISH_PANEL));
    spaete_vorschau_ohne_publish(&mut t, id);
}

#[test]
fn dialog_zu_vor_senden_verwirft_auftrag() {
    let mut t = editor("t14f2-dialog-zu");
    let id = gesendet_vor_publish(&mut t);
    t.l.app().dispatch(cmd::VIEW_LIBRARY);
    t.laufen(2);
    assert!(!t.l.a().preset_dialog_open());
    spaete_vorschau_ohne_publish(&mut t, id);
}

#[test]
fn neu_dekodieren_gescheitert_beendet_mit_fehler() {
    let mut t = editor("t14f2-refill");
    t.l.warte("Vollbild", |l| l.a().__has_full_image());
    // Datei weg, Vollbild abgegeben: das Neu-Dekodieren scheitert.
    let pfad = t.l.a().session().expect("Sitzung").path.clone();
    std::fs::remove_file(&pfad).unwrap();
    t.l.app().__forget_full_image();
    t.formular(Some("lichtmaler"));
    t.ausfuellen();
    t.senden();
    t.l.warte("Fehler", |l| l.gibt(ids::PRESET_PUBLISH_ERROR));
    assert_eq!(
        t.l.text(ids::PRESET_PUBLISH_ERROR),
        strings::PRESET_PUBLISH_FULL_FAILED
    );
    assert!(!t.l.a().publishing());
    for _ in 0..20 {
        t.laufen(1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(t.l.a().__full_reloads(), 1, "genau ein Neu-Dekodieren");
    assert!(t.vorschau().is_none());
    assert!(!t.senden_aus(), "erneut senden moeglich");
}

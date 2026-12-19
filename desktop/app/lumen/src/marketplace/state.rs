//! Zustand des Marketplace-Bereichs (N9, Spec „Marketplace lesen“,
//! „Herunterladen“, „App: UI“). Nur `logic()` aendert ihn; `ui()` liest ihn
//! und liefert `MktAction`s, die der naechste `logic()`-Lauf ausfuehrt.
//!
//! Ablauf beim Oeffnen: `Meta`, danach die erste Seite der Liste. Eine zu
//! alte App (`NetError::TooOld`) liest trotzdem, Veroeffentlichen bleibt aus
//! (`publish_allowed`). Schliessen bricht alle Auftraege ab (`cancel_all`).

use std::collections::{HashMap, HashSet};

use lumen_catalog::{AddOutcome, MarketplacePreset, PresetId};
use lumen_net::wire::{PresetDownload, PresetSummary};
use lumen_net::{NetError, NetEvent, NetRequest, Sort};
use uuid::Uuid;

use super::account::{Account, AccountAction};
use super::previews::{PreviewKey, PreviewSize, Previews};
use crate::catalog_bridge::CatalogPort;
use crate::net_bridge::NetPort;
use crate::strings;

/// Hoechstens so viele Vorschaubilder gleichzeitig angefragt.
pub const PREVIEWS_IN_FLIGHT: usize = 4;

/// Genres des Servers (`PresetGenre`, `backend/app/schemas.py`) in Anzeigereihenfolge.
pub const GENRES: [&str; 8] = [
    "portrait",
    "landscape",
    "city",
    "nature",
    "animals",
    "sports",
    "blackandwhite",
    "other",
];

/// Anzeigename eines Genres; unbekannte Schluessel unveraendert.
pub fn genre_label(key: &str) -> &str {
    match key {
        "portrait" => strings::GENRE_PORTRAIT,
        "landscape" => strings::GENRE_LANDSCAPE,
        "city" => strings::GENRE_CITY,
        "nature" => strings::GENRE_NATURE,
        "animals" => strings::GENRE_ANIMALS,
        "sports" => strings::GENRE_SPORT,
        "blackandwhite" => strings::GENRE_BLACKANDWHITE,
        "other" => strings::GENRE_OTHER,
        k => k,
    }
}

/// Phase der Liste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Noch nie geladen (kein Netz).
    Idle,
    Loading,
    Ready,
    /// Fehlertext fuer `marketplace-error`.
    Error(String),
}

/// Meldung ueber der Liste (`marketplace-notice`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub error: bool,
    /// M7.4: Meldung zum Herunterladen dieses Presets („In Presets anzeigen“).
    pub preset: Option<PresetId>,
}

/// Was die Oberflaeche ausloest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MktAction {
    Retry,
    Sort(Sort),
    Genre(Option<String>),
    More,
    OpenDetail(Uuid),
    CloseDetail,
    Download(Uuid),
    DismissNotice,
    /// Sichtbare Karten (nur bei Aenderung gemeldet, sonst bliebe `busy()` an).
    Visible(Vec<Uuid>),
    /// Konto, eigene Presets, Melden (Task 13).
    Account(AccountAction),
    /// Befehl ueber den `CommandBus` (Anmelden/Abmelden); `ui()` gibt ihn an
    /// `App::dispatch`, er erreicht `tick` nie.
    Command(&'static str),
    /// M7.4 (Task 14): heruntergeladenes Preset im Preset-Dialog zeigen; die
    /// App wechselt in den Editor und oeffnet den Dialog mit der Auswahl.
    ShowInPresets(PresetId),
}

/// Text fuer einen Netzfehler: Netz weg = fester Text, Server-Texte 1:1.
pub fn error_text(e: &NetError) -> String {
    match e {
        NetError::Offline | NetError::Timeout => strings::MARKETPLACE_UNREACHABLE.to_owned(),
        NetError::TooOld => strings::MARKETPLACE_TOO_OLD.to_owned(),
        e => e.to_string(),
    }
}

/// Laufendes Anlegen im Katalog.
struct Adding {
    req: u64,
    newer: bool,
}

/// Zustand des Bereichs; `T` = Textur (egui in der App).
pub struct MarketplaceState<T> {
    open: bool,
    /// Beim naechsten `tick` laden (Oeffnen ohne Liste).
    start_pending: bool,
    phase: Phase,
    too_old: bool,
    meta_ok: bool,
    meta_req: Option<u64>,
    /// (Nummer, anhaengen)
    list_req: Option<(u64, bool)>,
    items: Vec<PresetSummary>,
    next_cursor: Option<String>,
    sort: Sort,
    genre: Option<String>,
    pub(super) detail: Option<Uuid>,
    download: Option<(u64, Uuid)>,
    adding: Option<Adding>,
    pub(super) notice: Option<Notice>,
    preview_reqs: HashMap<u64, PreviewKey>,
    /// Schon geholte Vorschauen dieser Liste (nie zweimal anfragen; nur eine
    /// aus der LRU verdraengte darf neu, Review Task 12).
    fetched: HashSet<PreviewKey>,
    /// Sichtbare Karten laut letztem `ui()`.
    visible: Vec<Uuid>,
    actions: Vec<MktAction>,
    /// Zuletzt angelegtes bzw. schon vorhandenes Preset (M7.4 „waehlt es aus“).
    local_preset: Option<PresetId>,
    /// Konto (Task 13, `account.rs`).
    pub(super) account: Account,
    /// Nach dem Oeffnen einmal den Kontostand pruefen, sobald `Meta` ok ist.
    account_check: bool,
    pub previews: Previews<T>,
}

impl<T> MarketplaceState<T> {
    pub fn new(previews: Previews<T>) -> Self {
        MarketplaceState {
            open: false,
            start_pending: false,
            phase: Phase::Idle,
            too_old: false,
            meta_ok: false,
            meta_req: None,
            list_req: None,
            items: Vec::new(),
            next_cursor: None,
            sort: Sort::New,
            genre: None,
            detail: None,
            download: None,
            adding: None,
            notice: None,
            preview_reqs: HashMap::new(),
            fetched: HashSet::new(),
            visible: Vec::new(),
            actions: Vec::new(),
            local_preset: None,
            account: Account::default(),
            account_check: false,
            previews,
        }
    }

    // ----- Lesen (UI, Tests) -----

    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn phase(&self) -> &Phase {
        &self.phase
    }
    pub fn too_old(&self) -> bool {
        self.too_old
    }
    /// Veroeffentlichen erlaubt: Meta geprueft und App nicht zu alt (Task 14).
    pub fn publish_allowed(&self) -> bool {
        self.meta_ok && !self.too_old
    }
    pub fn items(&self) -> &[PresetSummary] {
        &self.items
    }
    pub fn next_cursor(&self) -> Option<&str> {
        self.next_cursor.as_deref()
    }
    pub fn sort(&self) -> Sort {
        self.sort
    }
    pub fn genre(&self) -> Option<&str> {
        self.genre.as_deref()
    }
    pub fn detail(&self) -> Option<&PresetSummary> {
        let id = self.detail?;
        self.items.iter().find(|p| p.id == id)
    }
    /// Sichtbare Karten (zuletzt gemeldet).
    pub fn visible(&self) -> &[Uuid] {
        &self.visible
    }
    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }
    pub fn local_preset(&self) -> Option<PresetId> {
        self.local_preset
    }
    /// M7.4: Preset fuer „In Presets anzeigen“, solange die Meldung zum
    /// Herunterladen steht.
    pub fn show_in_presets(&self) -> Option<PresetId> {
        self.notice.as_ref().and_then(|n| n.preset)
    }

    /// Meldung von aussen (Task 14: Fehler eines Veroeffentlichens, dessen
    /// Formular schon zu ist).
    pub fn show_notice(&mut self, text: String, error: bool) {
        self.notice = Some(Notice {
            text,
            error,
            preset: None,
        });
    }
    /// Laeuft ein Herunterladen (Netz oder Katalog)?
    pub fn downloading(&self) -> bool {
        self.download.is_some() || self.adding.is_some()
    }
    pub fn loading_more(&self) -> bool {
        matches!(self.list_req, Some((_, true)))
    }
    /// Wartet der Bereich auf Antworten (Frames bestellen)?
    pub fn busy(&self) -> bool {
        self.start_pending
            || self.meta_req.is_some()
            || self.list_req.is_some()
            || self.download.is_some()
            || !self.preview_reqs.is_empty()
            || !self.actions.is_empty()
            || self.account.busy()
    }

    /// Esc im Bereich: erst „Melden“, dann die Rueckfrage beim
    /// Zurueckziehen, dann das Detail (`None` = nichts offen).
    pub fn esc_action(&self) -> Option<MktAction> {
        if self.account.report().is_some() {
            Some(MktAction::Account(AccountAction::CloseReport))
        } else if self.account.confirm().is_some() {
            Some(MktAction::Account(AccountAction::CancelWithdraw))
        } else if self.detail.is_some() {
            Some(MktAction::CloseDetail)
        } else {
            None
        }
    }

    // ----- Aendern -----

    /// Aktion aus `ui()`, ausgefuehrt im naechsten `tick`.
    pub fn push_action(&mut self, a: MktAction) {
        self.actions.push(a);
    }

    /// Bereich geoeffnet (Nutzeraktion): ohne Liste wird geladen.
    pub fn open(&mut self) {
        self.open = true;
        self.account_check = true;
        if !matches!(self.phase, Phase::Ready) {
            self.start_pending = true;
        }
    }

    /// Bereich geschlossen: alle Auftraege abbrechen. `cancel_net` = `false`,
    /// solange ein Auftrag ausserhalb des Bereichs laeuft (Veroeffentlichen
    /// aus dem Preset-Dialog, Task 14); Antworten des Bereichs verfallen
    /// dann ueber die zurueckgesetzten Nummern.
    pub fn close(&mut self, net: &mut dyn NetPort, cancel_net: bool) {
        if !self.open {
            return;
        }
        self.open = false;
        self.start_pending = false;
        if cancel_net {
            net.cancel_all();
        }
        let meta = self.meta_req.take().is_some();
        let erste_seite = matches!(self.list_req.take(), Some((_, false)));
        if meta || erste_seite {
            self.phase = if self.items.is_empty() {
                Phase::Idle
            } else {
                Phase::Ready
            };
        }
        self.download = None;
        // Eine verlorene Katalog-Antwort darf das Herunterladen nicht sperren.
        self.adding = None;
        self.preview_reqs.clear();
        self.fetched.clear();
        self.visible.clear();
        self.actions.clear();
        self.account_check = false;
        self.account.on_close();
        // Texturen frei (eigenes 48-MiB-Budget nur solange der Bereich offen ist).
        self.previews.clear();
    }

    /// Aktionen ausfuehren, Vorschaubilder nachfragen (nur `logic()`).
    pub fn tick(&mut self, net: &mut dyn NetPort, catalog: Option<&dyn CatalogPort>) {
        // Anmelden/Abmelden auch bei geschlossenem Bereich (Befehle).
        self.run_account_cmds(net);
        if !self.open {
            return;
        }
        if std::mem::take(&mut self.start_pending) {
            self.start(net);
        }
        for a in std::mem::take(&mut self.actions) {
            self.run(a, net, catalog);
        }
        // Konto erst nach erfolgreichem `Meta` (Server erreichbar).
        if self.account_check && self.meta_ok && self.meta_req.is_none() {
            self.account_check = false;
            self.account_after_meta(net);
        }
        self.request_previews(net);
    }

    fn start(&mut self, net: &mut dyn NetPort) {
        self.phase = Phase::Loading;
        self.list_req = None;
        self.meta_req = Some(net.send(NetRequest::Meta));
    }

    fn send_list(&mut self, net: &mut dyn NetPort, append: bool) {
        let cursor = if append {
            self.next_cursor.clone()
        } else {
            None
        };
        let id = net.send(NetRequest::List {
            genre: self.genre.clone(),
            sort: self.sort,
            cursor,
        });
        self.list_req = Some((id, append));
    }

    fn run(&mut self, a: MktAction, net: &mut dyn NetPort, catalog: Option<&dyn CatalogPort>) {
        match a {
            MktAction::Retry => self.start(net),
            MktAction::Sort(s) => {
                if s != self.sort {
                    self.sort = s;
                    self.relist(net);
                }
            }
            MktAction::Genre(g) => {
                if g != self.genre {
                    self.genre = g;
                    self.relist(net);
                }
            }
            MktAction::More => {
                if self.next_cursor.is_some() && self.list_req.is_none() {
                    self.send_list(net, true);
                }
            }
            MktAction::OpenDetail(id) => self.detail = Some(id),
            MktAction::CloseDetail => self.detail = None,
            MktAction::Download(id) => {
                if catalog.is_some() && !self.downloading() {
                    self.notice = None;
                    self.download = Some((net.send(NetRequest::Download(id)), id));
                }
            }
            MktAction::DismissNotice => self.notice = None,
            MktAction::Visible(v) => self.visible = v,
            MktAction::Account(a) => self.account_action(a, net),
            MktAction::Command(_) | MktAction::ShowInPresets(_) => {}
        }
    }

    /// Sortierung oder Genre neu: erste Seite (die alte Liste bleibt bis zur Antwort).
    fn relist(&mut self, net: &mut dyn NetPort) {
        if self.meta_req.is_some() {
            // Liste kommt ohnehin nach `Meta` mit den neuen Werten.
            return;
        }
        if matches!(self.phase, Phase::Error(_) | Phase::Idle) {
            self.phase = Phase::Loading;
        }
        self.send_list(net, false);
    }

    /// Vorschauen nur fuer das offene Detail und sichtbare Karten, jede
    /// hoechstens einmal je Liste; sichtbare bleiben in der LRU (`touch`).
    fn request_previews(&mut self, net: &mut dyn NetPort) {
        let mut wanted: Vec<PreviewKey> = Vec::new();
        if let Some(d) = self.detail {
            wanted.push((d, PreviewSize::Detail));
        }
        wanted.extend(self.visible.iter().map(|id| (*id, PreviewSize::Card)));
        // Verdraengt und noch gewuenscht: Platzhalter, kein zweiter Auftrag
        // in dieser Liste (sonst Endlosschleife). Nur unsichtbar verdraengte
        // duerfen spaeter neu geholt werden.
        for k in self.previews.take_evicted() {
            if !wanted.contains(&k) {
                self.fetched.remove(&k);
            }
        }
        self.previews.set_pinned(wanted.iter().copied());
        for key in wanted {
            if self.preview_reqs.len() >= PREVIEWS_IN_FLIGHT {
                break;
            }
            if self.fetched.contains(&key) || self.previews.known(key) {
                continue;
            }
            let Some(url) = self
                .items
                .iter()
                .find(|p| p.id == key.0)
                .map(|p| p.preview_url.clone())
            else {
                continue;
            };
            self.fetched.insert(key);
            let r = net.send(NetRequest::Preview { id: key.0, url });
            self.preview_reqs.insert(r, key);
        }
    }

    /// Antwort des Netz-Threads. `catalog` fuer das Anlegen nach dem Download.
    pub fn on_net_event(
        &mut self,
        e: NetEvent,
        catalog: Option<&dyn CatalogPort>,
        next_req: &mut dyn FnMut() -> u64,
        net: &mut dyn NetPort,
    ) {
        let Some(e) = self.on_account_event(e, catalog, next_req, net) else {
            return;
        };
        match e {
            NetEvent::Meta { request_id, result } if self.meta_req == Some(request_id) => {
                self.meta_req = None;
                match result {
                    Ok(_) => {
                        self.meta_ok = true;
                        self.too_old = false;
                        self.send_list(net, false);
                    }
                    Err(NetError::TooOld) => {
                        // Lesen ja, Veroeffentlichen aus.
                        self.meta_ok = true;
                        self.too_old = true;
                        self.send_list(net, false);
                    }
                    Err(e) => self.phase = Phase::Error(error_text(&e)),
                }
            }
            NetEvent::Page { request_id, result }
                if self.list_req.map(|(r, _)| r) == Some(request_id) =>
            {
                let append = self.list_req.is_some_and(|(_, a)| a);
                self.list_req = None;
                match result {
                    Ok(page) => {
                        if append {
                            for p in page.items {
                                if !self.items.iter().any(|x| x.id == p.id) {
                                    self.items.push(p);
                                }
                            }
                        } else {
                            self.items = page.items;
                            // Neue Liste: Vorschauen duerfen neu geholt werden.
                            self.fetched.clear();
                        }
                        self.next_cursor = page.next_cursor;
                        self.phase = Phase::Ready;
                    }
                    Err(e) if append => {
                        self.notice = Some(Notice {
                            text: error_text(&e),
                            error: true,
                            preset: None,
                        });
                    }
                    Err(e) => self.phase = Phase::Error(error_text(&e)),
                }
            }
            NetEvent::Preview {
                request_id, result, ..
            } => {
                let Some(key) = self.preview_reqs.remove(&request_id) else {
                    return;
                };
                match result {
                    Ok(bytes) => self.previews.decode_later(key, bytes),
                    Err(_) => self.previews.mark_failed(key),
                }
            }
            NetEvent::Downloaded { request_id, result }
                if self.download.map(|(r, _)| r) == Some(request_id) =>
            {
                self.download = None;
                match result {
                    Ok(dl) => self.add_to_catalog(dl, catalog, next_req),
                    Err(e) => {
                        self.notice = Some(Notice {
                            text: error_text(&e),
                            error: true,
                            preset: None,
                        });
                    }
                }
            }
            // Veroeffentlichen (Task 14), veraltete Antworten: nicht hier.
            _ => {}
        }
    }

    /// Zurueckgezogenes Preset aus Liste und Detail nehmen.
    pub(super) fn remove_item(&mut self, id: Uuid) {
        self.items.retain(|p| p.id != id);
        self.visible.retain(|v| *v != id);
        if self.detail == Some(id) {
            self.detail = None;
        }
    }

    fn add_to_catalog(
        &mut self,
        dl: PresetDownload,
        catalog: Option<&dyn CatalogPort>,
        next_req: &mut dyn FnMut() -> u64,
    ) {
        let newer = dl.preset.schema_version > lumen_net::PRESET_SCHEMA_VERSION;
        let mp = marketplace_preset(dl);
        let req = next_req();
        let ok = catalog.is_some_and(|c| c.add_marketplace_preset(mp, req));
        if ok {
            self.adding = Some(Adding { req, newer });
        } else {
            self.notice = Some(Notice {
                text: strings::MARKETPLACE_ADD_FAILED.to_owned(),
                error: true,
                preset: None,
            });
        }
    }

    /// `CatalogEvent::MarketplacePresetAdded`; `false`, wenn die Antwort nicht
    /// zu diesem Bereich gehoert.
    pub fn on_added(&mut self, req: u64, result: Result<AddOutcome, String>) -> bool {
        let Some(a) = self.adding.as_ref().filter(|a| a.req == req) else {
            return false;
        };
        let newer = a.newer;
        self.adding = None;
        let notice = match result {
            Ok(AddOutcome::Added { id, name }) => {
                self.local_preset = Some(id);
                let mut text = format!(
                    "{}{name}{}",
                    strings::MARKETPLACE_ADDED_PREFIX,
                    strings::MARKETPLACE_ADDED_SUFFIX
                );
                if newer {
                    text.push(' ');
                    text.push_str(strings::MARKETPLACE_NEWER);
                }
                Notice {
                    text,
                    error: false,
                    preset: Some(id),
                }
            }
            Ok(AddOutcome::AlreadyPresent { id }) => {
                self.local_preset = Some(id);
                Notice {
                    text: strings::MARKETPLACE_ALREADY_PRESENT.to_owned(),
                    error: false,
                    preset: Some(id),
                }
            }
            Err(text) => Notice {
                text,
                error: true,
                preset: None,
            },
        };
        self.notice = Some(notice);
        true
    }
}

/// Download -> Auftrag an den Katalog (Body unveraendert, Spec „Herunterladen“).
pub fn marketplace_preset(dl: PresetDownload) -> MarketplacePreset {
    let p = dl.preset;
    MarketplacePreset {
        remote_id: p.id.to_string(),
        name: p.name,
        genre: p.genre,
        description: p.description,
        author: Some(p.author.display_name).filter(|a| !a.trim().is_empty()),
        published_at_ms: rfc3339_to_ms(&p.published_at),
        schema_version: p.schema_version,
        body: dl.body,
    }
}

/// `JJJJ-MM-TT` aus RFC 3339 als „TT.MM.JJJJ“; sonst der Text unveraendert.
pub fn date_text(rfc3339: &str) -> String {
    let b = rfc3339.as_bytes();
    if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        format!("{}.{}.{}", &rfc3339[8..10], &rfc3339[5..7], &rfc3339[0..4])
    } else {
        rfc3339.to_owned()
    }
}

/// RFC 3339 (`Z` oder `+hh:mm`/`-hh:mm`, Bruchteil optional) -> ms UTC.
pub fn rfc3339_to_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') {
        return None;
    }
    if b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = b.get(r)?;
        if part.is_empty() || !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        Some(
            part.iter()
                .fold(0i64, |acc, d| acc * 10 + i64::from(d - b'0')),
        )
    };
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut i = 19;
    let mut ms = 0i64;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
        let frac = &s[start..i.min(start + 3)];
        ms = frac.parse::<i64>().ok()? * 10i64.pow(3 - frac.len() as u32);
    }
    let offset_min = match b.get(i)? {
        b'Z' | b'z' if i + 1 == b.len() => 0,
        c @ (b'+' | b'-') if i + 6 == b.len() && b[i + 3] == b':' => {
            let v = num(i + 1..i + 3)? * 60 + num(i + 4..i + 6)?;
            if *c == b'+' { v } else { -v }
        }
        _ => return None,
    };
    let days = days_from_civil(y, mo, d);
    let secs = days * 86_400 + h * 3600 + mi * 60 + sec - offset_min * 60;
    Some(secs * 1000 + ms)
}

/// Tage seit 1970-01-01 (Howard Hinnant, proleptisch gregorianisch).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeit_mit_und_ohne_bruchteil_und_versatz() {
        assert_eq!(rfc3339_to_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            rfc3339_to_ms("2026-12-01T10:30:00Z"),
            Some(1_796_121_000_000)
        );
        assert_eq!(
            rfc3339_to_ms("2026-12-01T11:30:00.250+01:00"),
            Some(1_796_121_000_250)
        );
        assert_eq!(rfc3339_to_ms("2026-12-01"), None);
        assert_eq!(rfc3339_to_ms("2026-13-01T10:30:00Z"), None);
    }

    /// Netz-Attrappe: merkt Auftraege, antwortet nicht selbst.
    #[derive(Default)]
    struct Netz {
        sent: Vec<(u64, NetRequest)>,
    }

    impl NetPort for Netz {
        fn send(&mut self, r: NetRequest) -> u64 {
            let id = self.sent.len() as u64 + 1;
            self.sent.push((id, r));
            id
        }
        fn poll(&mut self) -> Vec<NetEvent> {
            Vec::new()
        }
        fn cancel_all(&mut self) {}
    }

    fn summary(n: u128) -> PresetSummary {
        PresetSummary {
            id: Uuid::from_u128(n),
            name: format!("P{n}"),
            genre: None,
            description: None,
            author: lumen_net::wire::Author {
                display_name: "A".into(),
            },
            published_at: "2026-12-01T10:30:00Z".into(),
            downloads: 0,
            schema_version: 1,
            groups: Vec::new(),
            preview_url: format!("/p/{n}.jpg"),
        }
    }

    fn quadrat_jpeg() -> Vec<u8> {
        let img = image::RgbImage::from_fn(320, 320, |x, y| image::Rgb([x as u8, y as u8, 7]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    }

    #[test]
    fn mehr_sichtbar_als_budget_jede_vorschau_einmal() {
        // Review Runde 2: 160 quadratische Karten (je 400 KiB) brauchen mehr
        // als 48 MiB. Sichtbare werden nie verdraengt, keine fragt zweimal.
        use super::super::previews::PREVIEW_BUDGET;
        let n = 160;
        let mut s: MarketplaceState<()> = MarketplaceState::new(Previews::new(None));
        s.open = true;
        s.phase = Phase::Ready;
        s.items = (1..=n).map(summary).collect();
        s.push_action(MktAction::Visible(s.items.iter().map(|p| p.id).collect()));
        let mut net = Netz::default();
        let jpeg = quadrat_jpeg();
        let mut beantwortet = 0;
        let mut hochgeladen = 0;
        let ende = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut ruhig = 0;
        while ruhig < 50 {
            assert!(std::time::Instant::now() < ende, "kein Ende");
            s.tick(&mut net, None);
            let neu: Vec<(u64, Uuid)> = net.sent[beantwortet..]
                .iter()
                .filter_map(|(r, q)| match q {
                    NetRequest::Preview { id, .. } => Some((*r, *id)),
                    _ => None,
                })
                .collect();
            beantwortet = net.sent.len();
            for (request_id, id) in &neu {
                let e = NetEvent::Preview {
                    request_id: *request_id,
                    id: *id,
                    result: Ok(jpeg.clone()),
                };
                s.on_net_event(e, None, &mut || 0, &mut net);
            }
            let k = s.previews.upload_frame(|_, _, _, _| ());
            hochgeladen += k;
            if neu.is_empty() && k == 0 && !s.busy() && hochgeladen >= n as usize {
                ruhig += 1;
            } else {
                ruhig = 0;
            }
            if k == 0 && neu.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        let mut zahl: HashMap<Uuid, usize> = HashMap::new();
        for (_, q) in &net.sent {
            if let NetRequest::Preview { id, .. } = q {
                *zahl.entry(*id).or_insert(0) += 1;
            }
        }
        assert_eq!(zahl.len(), n as usize, "jede sichtbare Karte angefragt");
        assert!(zahl.values().all(|c| *c == 1), "doppelt angefragt");
        assert!(!s.busy());
        assert!(
            s.previews.bytes() > PREVIEW_BUDGET,
            "Budget kurz ueberschritten"
        );
        // Sichtbar = alle da, keine verdraengt.
        for p in &s.items {
            assert!(s.previews.known((p.id, PreviewSize::Card)));
        }
    }

    #[test]
    fn verdraengte_noch_gewuenschte_nicht_neu() {
        // Unsichtbar gewordene Karte wird verdraengt; wird sie im selben Tick
        // wieder gewuenscht, bleibt sie Platzhalter (kein zweiter Auftrag).
        let mut s: MarketplaceState<()> = MarketplaceState::new(Previews::new(None));
        s.open = true;
        s.phase = Phase::Ready;
        s.items = vec![summary(1)];
        let key = (Uuid::from_u128(1), PreviewSize::Card);
        s.fetched.insert(key);
        s.visible = vec![key.0];
        s.previews.__evict_for_test(key);
        let mut net = Netz::default();
        s.tick(&mut net, None);
        assert!(net.sent.is_empty(), "{:?}", net.sent);
        assert!(s.fetched.contains(&key));
    }

    #[test]
    fn datum_deutsch() {
        assert_eq!(date_text("2026-12-01T10:30:00Z"), "01.12.2026");
    }
}

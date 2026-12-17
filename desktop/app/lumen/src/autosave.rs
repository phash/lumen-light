//! Autosave in die Begleitdatei (Spec „Wann geschrieben wird“,
//! „Fingerabdruck später prüfen“, „Lesen, Prüfen, Ausnahmen“, „Konflikt“).
//!
//! Reine Zustandsmaschine ohne Uhr und ohne Dateien: die App ruft sie mit
//! dem Zeitpunkt auf, schickt die `WriteOrder`s an `lumen-io` und meldet die
//! Ergebnisse zurueck. `Autosave` ist ein Bild, `AutosaveQueue` haelt alle
//! Bilder mit offener Arbeit ueber Bildwechsel hinweg (Plan-Ruling 20).
//!
//! - Baseline = serialisierter `editState` nach dem Laden bzw. nach dem
//!   letzten erfolgreichen Schreiben. Geschrieben wird nur, wenn der neueste
//!   Stand davon abweicht (Oeffnen allein schreibt nie).
//! - Entprellt 1 200 ms gleitend; sofort bei Bildwechsel, Fokusverlust,
//!   Beenden, nach einem Konflikt und nach „Trotzdem behalten“.
//! - Ein Auftrag zur Zeit; danach nur der neueste Stand.
//! - Fehler: Wiederholung nach 2, 5, 10, 30 s, dann alle 30 s.
//! - Gesperrt: neuere Version und nicht lesbar (nie), ohne Fingerabdruck
//!   (bis er da ist), offene Frage „gehoert evtl. zu einer anderen Datei“
//!   (bis zur Antwort; Bildwechsel/Beenden gilt als „Trotzdem behalten“).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use lumen_core::edit_state::ImageEditState;
use lumen_sidecar::{
    DiskState, Fingerprint, ImageRef, Loaded, SidecarFile, WriteError, Written, rfc3339_utc_millis,
};

use crate::clock::Millis;

/// Entprellung nach der letzten Aenderung.
pub const AUTOSAVE_DEBOUNCE_MS: u64 = 1_200;
/// Wartezeiten nach dem 1., 2., 3., 4. Fehlschlag; danach immer die letzte.
pub const RETRY_MS: [u64; 4] = [2_000, 5_000, 10_000, 30_000];
/// `writer` der Begleitdatei.
pub const WRITER: &str = concat!("Lumen ", env!("CARGO_PKG_VERSION"));

/// Eine fortlaufende Nummer fuer die ganze App (Auftraege, Fehlerreihenfolge).
#[derive(Clone, Debug, Default)]
pub struct Tickets(Arc<AtomicU64>);

impl Tickets {
    /// Naechste Nummer, beginnt bei 1.
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }
}

/// Warum gerade nicht geschrieben wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    /// Begleitdatei aus einer neueren Lumen-Version: nie.
    Newer,
    /// Begleitdatei nicht lesbar: nie.
    Unreadable,
    /// Fingerabdruck des Fotos fehlt noch (Spec: erster Autosave wartet).
    AwaitingFingerprint,
    /// Fremder Fingerabdruck nach eigener Aenderung: wartet auf die Antwort.
    AwaitingAnswer,
}

/// Was beim Oeffnen gefunden wurde (aus `Loaded` und der Dateigroesse).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadKind {
    Missing,
    /// Groesse gleich, Stand vorlaeufig angewendet; Fingerabdruck der Datei.
    Matching(Fingerprint),
    /// Groesse verschieden: „anderes Bild“, Stand nicht angewendet.
    OtherImage,
    Newer,
    Unreadable,
    Corrupt,
}

impl LoadKind {
    /// Einordnung eines Lesergebnisses; `file_size` = `StageEvent::FileSize`.
    pub fn of(loaded: &Loaded, file_size: Option<u64>) -> LoadKind {
        match loaded {
            Loaded::Missing => LoadKind::Missing,
            Loaded::Ok { file, .. } if Some(file.image.size) == file_size => {
                LoadKind::Matching(file.image.fingerprint)
            }
            Loaded::Ok { .. } => LoadKind::OtherImage,
            Loaded::Newer { .. } => LoadKind::Newer,
            Loaded::Corrupt { .. } => LoadKind::Corrupt,
            Loaded::Unreadable { .. } => LoadKind::Unreadable,
        }
    }
}

/// Ergebnis des Ladens fuer ein Bild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadInfo {
    pub kind: LoadKind,
    /// Plattenstand der gelesenen Datei (Konfliktpruefung).
    pub disk: Option<DiskState>,
    /// Groesse der Bilddatei.
    pub size: Option<u64>,
}

impl LoadInfo {
    pub fn of(loaded: &Loaded, file_size: Option<u64>) -> LoadInfo {
        let disk = match loaded {
            Loaded::Ok { disk, .. } | Loaded::Newer { disk, .. } | Loaded::Corrupt { disk, .. } => {
                Some(*disk)
            }
            Loaded::Missing | Loaded::Unreadable { .. } => None,
        };
        LoadInfo {
            kind: LoadKind::of(loaded, file_size),
            disk,
            size: file_size,
        }
    }
}

/// Abgleich des Fingerabdrucks mit dem der Begleitdatei.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FingerprintOutcome {
    /// Gleich, oder es gab nichts zu vergleichen.
    Match,
    /// Fremd, Nutzer hat nichts geaendert: App setzt auf Standard
    /// („anderes Bild“) und ruft `set_baseline`.
    ForeignUnchanged,
    /// Fremd nach eigener Aenderung: Frage „Trotzdem behalten / Verwerfen“.
    ForeignChanged,
}

/// Schreibauftrag fuer `lumen-io`.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteOrder {
    pub ticket: u64,
    pub photo: PathBuf,
    pub edit_state: ImageEditState,
    pub image: ImageRef,
    pub expected: Option<DiskState>,
    pub backup_first: bool,
    /// Nur in den Ausweichordner (Karten-Volume, N6 A47).
    pub fallback_only: bool,
}

impl WriteOrder {
    /// Inhalt der Begleitdatei; `savedAt` = jetzt (beim Einreihen).
    pub fn to_file(&self) -> SidecarFile {
        self.to_file_at(SystemTime::now())
    }

    /// Wie `to_file` mit festem `savedAt` (der Katalog bekommt denselben
    /// Zeitpunkt als `at_ms`, N7 Task 10).
    pub fn to_file_at(&self, t: SystemTime) -> SidecarFile {
        SidecarFile {
            writer: WRITER.to_owned(),
            saved_at: rfc3339_utc_millis(t),
            image: self.image.clone(),
            edit_state: self.edit_state.clone(),
        }
    }
}

/// Was ein Schreibergebnis fuer die App bedeutet. `Conflict` ist gross,
/// entsteht aber hoechstens einmal je Schreibversuch (wie `Loaded`).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum WriteOutcome {
    Saved,
    /// E/A-Fehler, Wiederholung geplant.
    Failed,
    /// Datei hatte sich geaendert: der eigene Stand wird sofort neu
    /// geschrieben (aktive Sitzung gewinnt); `foreign` = fremder Stand, falls
    /// lesbar und gueltig.
    Conflict {
        foreign: Option<ImageEditState>,
    },
    /// Die Datei ist jetzt neuer bzw. nicht lesbar: nie mehr schreiben.
    Blocked(Block),
    /// Stand ungueltig (`WriteError::Invalid`, CORE-2): nichts geschrieben,
    /// keine Wiederholung mit demselben Stand; erst eine neue Aenderung
    /// wird wieder geschrieben.
    Invalid,
}

/// Stand der Schreibauftraege beim Beenden (`AutosaveQueue::quit_progress`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuitProgress {
    /// Nichts mehr offen (geschrieben, nichts zu schreiben oder nie zu
    /// schreiben).
    Done,
    /// Ein Auftrag laeuft oder wartet (Fingerabdruck, noch nicht geschickt).
    Waiting { file_name: String },
    /// Ein Auftrag ist gescheitert; benannt nach der Datei des neuesten.
    Failed { file_name: String },
}

/// Speicherstatus (Spec „Speicherstatus“, nur bei Fehler sichtbar).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    Idle,
    Failed { file_name: String },
}

fn bytes(s: &ImageEditState) -> Vec<u8> {
    // Serialisieren eines reinen Datentyps scheitert nicht.
    serde_json::to_vec(s).unwrap_or_default()
}

/// Autosave eines Bildes.
#[derive(Debug)]
pub struct Autosave {
    photo: PathBuf,
    file_name: String,
    tickets: Tickets,
    baseline: Vec<u8>,
    latest: ImageEditState,
    latest_bytes: Vec<u8>,
    /// Letzte Aenderung, die noch in keinem Auftrag steckt.
    changed_at: Option<Millis>,
    /// Sofort schreiben (Bildwechsel, Fokus, Konflikt, Antwort).
    now_due: bool,
    blocked: Option<Block>,
    /// Fingerabdruck der vorlaeufig angewendeten Begleitdatei, bis der
    /// eigene da ist.
    sidecar_fp: Option<Fingerprint>,
    size: Option<u64>,
    fingerprint: Option<Fingerprint>,
    backup_before_first_write: bool,
    expected: Option<DiskState>,
    /// Ticket und Bytes des laufenden Auftrags.
    in_flight: Option<(u64, Vec<u8>)>,
    /// Die Baseline wurde waehrend des laufenden Auftrags neu gesetzt (N7
    /// Task 14, Katalogstand neu geladen): dessen Ergebnis wird nicht zur
    /// Baseline, sonst gaelte ein ueberholter eigener Stand als gespeichert.
    rebased: bool,
    failures: usize,
    retry_at: Option<Millis>,
    /// Reihenfolgenummer des letzten Fehlers (fuer „neuester Fehler“).
    failed: Option<u64>,
    /// Bytes eines vom Schreiber als ungueltig abgelehnten Standes: dieser
    /// Stand wird nie wiederholt (CORE-2, Review r2).
    invalid: Option<Vec<u8>>,
    /// Das Bild ist offen (eine offene Frage bleibt nur dann offen).
    open: bool,
    /// Liegt auf einem Karten-Volume: nur Ausweichordner (N6 A47).
    fallback_only: bool,
}

impl Autosave {
    /// Neues Bild nach dem Lesen der Begleitdatei; `state` = Stand nach dem
    /// Anwenden (Baseline).
    pub fn new(photo: PathBuf, info: LoadInfo, state: &ImageEditState, tickets: Tickets) -> Self {
        let file_name = photo
            .file_name()
            .unwrap_or(photo.as_os_str())
            .to_string_lossy()
            .into_owned();
        let b = bytes(state);
        let mut a = Autosave {
            photo,
            file_name,
            tickets,
            baseline: b.clone(),
            latest: state.clone(),
            latest_bytes: b,
            changed_at: None,
            now_due: false,
            blocked: None,
            sidecar_fp: None,
            size: None,
            fingerprint: None,
            backup_before_first_write: false,
            expected: None,
            in_flight: None,
            rebased: false,
            failures: 0,
            retry_at: None,
            failed: None,
            invalid: None,
            open: true,
            fallback_only: false,
        };
        a.reload(info);
        a
    }

    /// Ergebnis eines (erneuten) Lesens uebernehmen; laufende Arbeit bleibt.
    /// Eine schon bestehende `.bak`-Pflicht bleibt bis zum ersten
    /// erfolgreichen Schreiben (eine Wiederholung kann sonst vor dem neuen
    /// Fingerabdruck ohne Sicherung schreiben).
    fn reload(&mut self, info: LoadInfo) {
        self.size = info.size;
        self.expected = info.disk;
        self.sidecar_fp = None;
        self.open = true;
        self.blocked = match info.kind {
            LoadKind::Newer => Some(Block::Newer),
            LoadKind::Unreadable => Some(Block::Unreadable),
            _ => None,
        };
        match info.kind {
            LoadKind::Matching(fp) => {
                // Fingerabdruck des Fotos schon bekannt (wieder geoeffnet):
                // sofort vergleichen; die Frage kommt wie bisher mit dem
                // Fingerabdruck der neuen Ladung.
                if self.fingerprint.is_some_and(|f| f != fp) {
                    self.backup_before_first_write = true;
                }
                self.sidecar_fp = Some(fp);
            }
            LoadKind::OtherImage | LoadKind::Corrupt => self.backup_before_first_write = true,
            _ => {}
        }
        if self.blocked.is_none() && (self.fingerprint.is_none() || self.size.is_none()) {
            self.blocked = Some(Block::AwaitingFingerprint);
        }
    }

    pub fn photo(&self) -> &Path {
        &self.photo
    }

    /// Karten-Volume (N6 A47): Begleitdatei nur in den Ausweichordner.
    pub fn set_fallback_only(&mut self, on: bool) {
        self.fallback_only = on;
    }

    pub fn blocked(&self) -> Option<Block> {
        self.blocked
    }

    pub fn backup_before_first_write(&self) -> bool {
        self.backup_before_first_write
    }

    /// Plattenstand, den die App zuletzt gelesen oder geschrieben hat.
    pub fn expected(&self) -> Option<DiskState> {
        self.expected
    }

    /// Neuester Stand weicht von der Baseline ab.
    pub fn unsaved(&self) -> bool {
        self.latest_bytes != self.baseline
    }

    fn never(&self) -> bool {
        matches!(self.blocked, Some(Block::Newer | Block::Unreadable))
    }

    /// Laufender Auftrag, geplante Wiederholung, Fehler oder ungespeicherter
    /// Stand (ausser bei „nie schreiben“).
    pub fn has_pending_work(&self) -> bool {
        self.in_flight.is_some()
            || self.retry_at.is_some()
            || self.failed.is_some()
            || (self.unsaved() && !self.never())
    }

    pub fn status(&self) -> SaveStatus {
        match self.failed {
            Some(_) => SaveStatus::Failed {
                file_name: self.file_name.clone(),
            },
            None => SaveStatus::Idle,
        }
    }

    /// Neuer Stand nach einer Nutzeraenderung.
    pub fn on_change(&mut self, state: &ImageEditState, now: Millis) {
        let b = bytes(state);
        if b == self.latest_bytes {
            return;
        }
        self.latest = state.clone();
        self.latest_bytes = b;
        self.changed_at = Some(now);
    }

    /// Stand als neue Baseline (fremder Stand neu geladen, „anderes Bild“
    /// nach Fingerabdruck, „Verwerfen“): nichts zu schreiben.
    pub fn set_baseline(&mut self, state: &ImageEditState) {
        self.latest = state.clone();
        self.latest_bytes = bytes(state);
        self.baseline = self.latest_bytes.clone();
        self.changed_at = None;
        self.now_due = false;
        self.rebased = self.in_flight.is_some();
    }

    /// Stand als Ziel, das noch auf die Platte muss (Katalog-Stand nach dem
    /// Neuladen, N7 Abschluss-Review R2 app-data 1/4): wie `set_baseline`,
    /// aber faellig. Bis eine Datei mit diesem Stand geschrieben ist, gilt
    /// kein Stand als gespeichert; ein laufender Auftrag (aelterer Stand)
    /// wird danach nicht zur Baseline.
    pub fn rewrite(&mut self, state: &ImageEditState) {
        self.latest = state.clone();
        self.latest_bytes = bytes(state);
        self.baseline.clear();
        self.changed_at = None;
        self.now_due = true;
        self.rebased = self.in_flight.is_some();
    }

    /// Die Begleitdatei wurde geloescht (veraltet, N7 Task 11): das naechste
    /// Schreiben erwartet keine Datei.
    pub fn forget_disk(&mut self) {
        self.expected = None;
        self.sidecar_fp = None;
    }

    /// Die Datei ist jetzt neuer oder nicht lesbar (Fokus-Rueckkehr).
    pub fn set_blocked(&mut self, b: Block) {
        self.blocked = Some(b);
    }

    /// Neuer Plattenstand nach einer Pruefung (fremd neu geladen).
    pub fn set_expected(&mut self, disk: Option<DiskState>) {
        self.expected = disk;
    }

    /// Fremd geaenderte Begleitdatei passt nicht zum offenen Bild (Groesse
    /// oder Fingerabdruck, Final-Review 5): Plattenstand merken, Stand nicht
    /// uebernommen, vor dem ersten Schreiben nach `.bak` (Fall „anderes
    /// Bild“).
    pub fn foreign_other_image(&mut self, disk: DiskState) {
        self.expected = Some(disk);
        self.sidecar_fp = None;
        self.backup_before_first_write = true;
    }

    /// Fremd geaenderte Begleitdatei mit passender Groesse uebernommen, der
    /// Fingerabdruck des Fotos fehlt noch: er wird beim Eintreffen
    /// verglichen (Spec „Fingerabdruck später prüfen“).
    pub fn set_sidecar_fingerprint(&mut self, fp: Fingerprint) {
        self.sidecar_fp = Some(fp);
    }

    /// Fingerabdruck des Fotos ist da. `user_changed`: der Nutzer hat seit
    /// dem Laden etwas geaendert.
    pub fn on_fingerprint(&mut self, fp: Fingerprint, user_changed: bool) -> FingerprintOutcome {
        self.fingerprint = Some(fp);
        if self.blocked == Some(Block::AwaitingFingerprint) && self.size.is_some() {
            self.blocked = None;
        }
        let Some(sfp) = self.sidecar_fp.take() else {
            return FingerprintOutcome::Match;
        };
        if sfp == fp {
            return FingerprintOutcome::Match;
        }
        self.backup_before_first_write = true;
        if !user_changed {
            return FingerprintOutcome::ForeignUnchanged;
        }
        if self.open && self.blocked.is_none() {
            self.blocked = Some(Block::AwaitingAnswer);
        } else {
            // Bild schon gewechselt: gilt als „Trotzdem behalten“.
            self.now_due = true;
        }
        FingerprintOutcome::ForeignChanged
    }

    /// Der Worker endete ohne Fingerabdruck (Lesefehler, Panik): nie
    /// schreiben, Speicherstatus meldet den Fehler.
    pub fn on_hash_missing(&mut self) {
        if self.fingerprint.is_some() {
            return;
        }
        if self.unsaved() && !self.never() {
            self.failed = Some(self.tickets.next());
        }
        self.changed_at = None;
        self.now_due = false;
        // Ohne Fingerabdruck kann es keinen Auftrag geben; der ungespeicherte
        // Stand bleibt fuer den Speicherstatus stehen. „Nie schreiben“
        // (neuere Version, unlesbar) bleibt.
        if matches!(self.blocked, None | Some(Block::AwaitingFingerprint)) {
            self.blocked = Some(Block::AwaitingFingerprint);
        }
    }

    /// „Trotzdem behalten“: alte Datei sichern, dann sofort schreiben.
    pub fn answer_keep(&mut self, _now: Millis) {
        if self.blocked == Some(Block::AwaitingAnswer) {
            self.blocked = None;
        }
        self.backup_before_first_write = true;
        self.now_due = true;
    }

    /// „Verwerfen“: `state` (Standard) gilt als Baseline, danach wie
    /// „anderes Bild“ (vor dem ersten Schreiben sichern).
    pub fn answer_discard(&mut self, state: &ImageEditState) {
        if self.blocked == Some(Block::AwaitingAnswer) {
            self.blocked = None;
        }
        self.backup_before_first_write = true;
        self.set_baseline(state);
    }

    /// Bildwechsel: offene Frage gilt als „Trotzdem behalten“; ein
    /// abweichender Stand wird sofort geschrieben (wenn moeglich).
    pub fn on_switch_away(&mut self, now: Millis) -> Option<WriteOrder> {
        if self.blocked == Some(Block::AwaitingAnswer) {
            self.answer_keep(now);
        }
        self.open = false;
        if self.unsaved() {
            self.now_due = true;
        }
        self.due(now)
    }

    /// Fenster verliert den Fokus: sofort schreiben.
    pub fn on_focus_lost(&mut self, _now: Millis) {
        if self.unsaved() {
            self.now_due = true;
        }
    }

    /// Beenden: wie Bildwechsel; eine geplante Wiederholung laeuft sofort.
    pub fn on_quit(&mut self, now: Millis) -> Vec<WriteOrder> {
        if self.in_flight.is_none() && !self.never() {
            self.retry_at = None;
        }
        let open = self.open;
        let r = self.on_switch_away(now);
        self.open = open;
        r.into_iter().collect()
    }

    /// Stand fuer das Beenden: laufender oder noch nicht geschickter
    /// Auftrag (auch ohne Fingerabdruck) = warten; gescheitert = Fehler;
    /// sonst fertig (auch „nie schreiben“).
    pub fn quit_progress(&self) -> QuitProgress {
        if self.in_flight.is_some() {
            return QuitProgress::Waiting {
                file_name: self.file_name.clone(),
            };
        }
        if self.failed.is_some() {
            return QuitProgress::Failed {
                file_name: self.file_name.clone(),
            };
        }
        // Ohne Fingerabdruck kann der Hash noch kommen (danach schreibt
        // `due`); scheitert er, setzt `on_hash_missing` den Fehler.
        if self.unsaved() && matches!(self.blocked, None | Some(Block::AwaitingFingerprint)) {
            return QuitProgress::Waiting {
                file_name: self.file_name.clone(),
            };
        }
        QuitProgress::Done
    }

    /// Frist, ab der `due` einen Auftrag liefert.
    pub fn next_deadline(&self) -> Option<Millis> {
        if self.in_flight.is_some() || self.blocked.is_some() {
            return None;
        }
        if self.invalid.as_deref() == Some(self.latest_bytes.as_slice()) {
            return None;
        }
        if let Some(t) = self.retry_at {
            return Some(t);
        }
        if !self.unsaved() {
            return None;
        }
        if self.now_due {
            return Some(0);
        }
        Some(
            self.changed_at
                .map_or(0, |t| t.saturating_add(AUTOSAVE_DEBOUNCE_MS)),
        )
    }

    /// Faelliger Auftrag, falls einer ansteht.
    pub fn due(&mut self, now: Millis) -> Option<WriteOrder> {
        if self.in_flight.is_none() && !self.unsaved() {
            // Zurueck auf der Baseline (z. B. Undo bis zum Anfang).
            self.changed_at = None;
            self.now_due = false;
            self.retry_at = None;
            self.failed = None;
            return None;
        }
        let deadline = self.next_deadline()?;
        if now < deadline {
            return None;
        }
        let (size, fingerprint) = (self.size?, self.fingerprint?);
        let ticket = self.tickets.next();
        self.in_flight = Some((ticket, self.latest_bytes.clone()));
        self.rebased = false;
        self.changed_at = None;
        self.now_due = false;
        self.retry_at = None;
        Some(WriteOrder {
            ticket,
            photo: self.photo.clone(),
            edit_state: self.latest.clone(),
            image: ImageRef::for_photo(&self.photo, size, fingerprint, None),
            expected: self.expected,
            backup_first: self.backup_before_first_write,
            fallback_only: self.fallback_only,
        })
    }

    /// Ergebnis eines Auftrags; `None`, wenn das Ticket nicht passt.
    pub fn on_write_result(
        &mut self,
        ticket: u64,
        result: Result<Written, WriteError>,
        now: Millis,
    ) -> Option<WriteOutcome> {
        let (t, written) = self.in_flight.take()?;
        if t != ticket {
            self.in_flight = Some((t, written));
            return None;
        }
        let rebased = std::mem::take(&mut self.rebased);
        Some(match result {
            Ok(w) => {
                if !rebased {
                    self.baseline = written;
                }
                self.expected = Some(w.disk);
                self.backup_before_first_write = false;
                self.failures = 0;
                self.retry_at = None;
                self.failed = None;
                self.invalid = None;
                WriteOutcome::Saved
            }
            Err(WriteError::Conflict { current }) => self.on_conflict(current),
            Err(WriteError::Invalid(e)) => {
                // Gleicher Stand scheitert immer wieder: nie wiederholen,
                // aber als Fehler melden (Speicherstatus, Beenden).
                eprintln!(
                    "lumen: Begleitdatei {} nicht geschrieben: {e}",
                    self.photo.display()
                );
                self.invalid = Some(written);
                self.retry_at = None;
                self.failed = Some(self.tickets.next());
                WriteOutcome::Invalid
            }
            Err(_) => {
                self.failures += 1;
                let i = (self.failures - 1).min(RETRY_MS.len() - 1);
                self.retry_at = Some(now.saturating_add(RETRY_MS[i]));
                self.failed = Some(self.tickets.next());
                WriteOutcome::Failed
            }
        })
    }

    fn on_conflict(&mut self, current: Loaded) -> WriteOutcome {
        match current {
            Loaded::Newer { disk, .. } => {
                self.expected = Some(disk);
                self.blocked = Some(Block::Newer);
                self.failed = None;
                self.retry_at = None;
                WriteOutcome::Blocked(Block::Newer)
            }
            Loaded::Unreadable { .. } => {
                self.blocked = Some(Block::Unreadable);
                self.failed = None;
                self.retry_at = None;
                WriteOutcome::Blocked(Block::Unreadable)
            }
            Loaded::Ok { file, disk, .. } => {
                self.expected = Some(disk);
                self.now_due = true;
                WriteOutcome::Conflict {
                    foreign: Some(file.edit_state),
                }
            }
            Loaded::Corrupt { disk, .. } => {
                self.expected = Some(disk);
                self.now_due = true;
                WriteOutcome::Conflict { foreign: None }
            }
            Loaded::Missing => {
                self.expected = None;
                self.now_due = true;
                WriteOutcome::Conflict { foreign: None }
            }
        }
    }
}

/// Alle Bilder mit offener Arbeit (Plan-Ruling 20), Schluessel = Pfad des
/// Fotos, wie es geoeffnet wurde.
#[derive(Debug, Default)]
pub struct AutosaveQueue {
    entries: HashMap<PathBuf, Autosave>,
    open: Option<PathBuf>,
    tickets: Tickets,
}

impl AutosaveQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Eintrag eines Bildes (offen oder mit offener Arbeit).
    pub fn entry(&mut self, photo: &Path) -> Option<&mut Autosave> {
        self.entries.get_mut(photo)
    }

    pub fn get(&self, photo: &Path) -> Option<&Autosave> {
        self.entries.get(photo)
    }

    /// Naechste Auftragsnummer (gemeinsame Folge mit den Autosave-
    /// Auftraegen; N6 liegengebliebene Begleitdateien).
    pub fn next_ticket(&self) -> u64 {
        self.tickets.next()
    }

    /// Eintrag des offenen Bildes.
    pub fn open_entry(&mut self) -> Option<&mut Autosave> {
        let p = self.open.as_ref()?;
        self.entries.get_mut(p)
    }

    /// Bildwechsel zu `photo`: das alte Bild schreibt sofort (falls noetig);
    /// Eintraege ohne offene Arbeit fallen weg.
    pub fn switch_to(&mut self, photo: PathBuf, now: Millis) -> Option<WriteOrder> {
        let order = self
            .open
            .take()
            .and_then(|p| self.entries.get_mut(&p))
            .and_then(|e| e.on_switch_away(now));
        self.entries
            .retain(|p, e| *p == photo || e.has_pending_work());
        if let Some(e) = self.entries.get_mut(&photo) {
            e.open = true;
        }
        self.open = Some(photo);
        order
    }

    /// Begleitdatei des offenen Bildes gelesen; `state` = angewendeter Stand.
    /// Hat das Bild noch einen ungespeicherten Stand (erneut geoeffnet, der
    /// Auftrag wartet noch), gilt dieser: er wird zurueckgegeben und die App
    /// wendet ihn an.
    pub fn loaded(
        &mut self,
        photo: &Path,
        info: LoadInfo,
        state: &ImageEditState,
    ) -> Option<ImageEditState> {
        if let Some(e) = self.entries.get_mut(photo)
            && e.has_pending_work()
        {
            e.reload(info);
            return e.unsaved().then(|| e.latest.clone());
        }
        let e = Autosave::new(photo.to_path_buf(), info, state, self.tickets.clone());
        self.entries.insert(photo.to_path_buf(), e);
        None
    }

    /// Ergebnis eines Auftrags, an das Bild mit diesem Ticket (auch wenn es
    /// nicht mehr offen ist). Ein nicht offenes Bild ohne offene Arbeit faellt
    /// danach weg.
    pub fn on_write_result(
        &mut self,
        ticket: u64,
        result: Result<Written, WriteError>,
        now: Millis,
    ) -> Option<(PathBuf, WriteOutcome)> {
        let photo = self
            .entries
            .iter()
            .find(|(_, e)| e.in_flight.as_ref().is_some_and(|(t, _)| *t == ticket))
            .map(|(p, _)| p.clone())?;
        let e = self.entries.get_mut(&photo)?;
        let outcome = e.on_write_result(ticket, result, now)?;
        if self.open.as_ref() != Some(&photo) && !e.has_pending_work() {
            self.entries.remove(&photo);
        }
        Some((photo, outcome))
    }

    /// Alle faelligen Auftraege (auch Wiederholungen nicht offener Bilder).
    pub fn due(&mut self, now: Millis) -> Vec<WriteOrder> {
        let mut v: Vec<WriteOrder> = self
            .entries
            .values_mut()
            .filter_map(|e| e.due(now))
            .collect();
        v.sort_by_key(|o| o.ticket);
        v
    }

    pub fn next_deadline(&self) -> Option<Millis> {
        self.entries
            .values()
            .filter_map(Autosave::next_deadline)
            .min()
    }

    pub fn on_focus_lost(&mut self, now: Millis) {
        for e in self.entries.values_mut() {
            e.on_focus_lost(now);
        }
    }

    /// Beenden: alle Bilder schreiben sofort, offene Fragen gelten als
    /// „Trotzdem behalten“.
    pub fn on_quit(&mut self, now: Millis) -> Vec<WriteOrder> {
        let mut v: Vec<WriteOrder> = self
            .entries
            .values_mut()
            .flat_map(|e| e.on_quit(now))
            .collect();
        v.sort_by_key(|o| o.ticket);
        v
    }

    /// Stand aller Bilder fuer das Beenden: ein Fehler (der neueste) geht
    /// vor, dann Warten, sonst fertig.
    pub fn quit_progress(&self) -> QuitProgress {
        if let SaveStatus::Failed { file_name } = self.status() {
            // Ein Bild mit laufendem Auftrag kann noch gelingen.
            if !self.entries.values().any(|e| e.in_flight.is_some()) {
                return QuitProgress::Failed { file_name };
            }
        }
        self.entries
            .values()
            .map(Autosave::quit_progress)
            .find(|p| *p != QuitProgress::Done)
            .map_or(QuitProgress::Done, |p| match p {
                QuitProgress::Failed { file_name } => QuitProgress::Waiting { file_name },
                p => p,
            })
    }

    /// Neuester Fehler aller Bilder, benannt nach dessen Datei.
    pub fn status(&self) -> SaveStatus {
        self.entries
            .values()
            .filter_map(|e| e.failed.map(|n| (n, e)))
            .max_by_key(|(n, _)| *n)
            .map_or(SaveStatus::Idle, |(_, e)| e.status())
    }
}

//! Volumes: Identitaet, Art, Einhaengepunkt, online/offline (Spec N6
//! „Volumes, offline und fehlt“, A41, A48, A58) und der Thread
//! `lumen-volumes`, der sie zusammen mit den Karten (`card`) beobachtet.
//!
//! Linux: `/proc/self/mountinfo` (Feld 4 Mount-Wurzel, Feld 5
//! Einhaengepunkt), UUID ueber `/dev/disk/by-uuid`, Art ueber `/sys`
//! (`volumes/linux.rs`). Windows: Laufwerksbuchstaben, Volume-GUID, Bus-Typ
//! (`volumes/windows.rs`). Die Plattform-Teile sind reine Funktionen plus
//! eine `SystemVolumes`-Quelle; Tests nehmen `FakeVolumes`.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::card::{CardId, CardInfo, cards_from_roots, cards_from_volumes};
use crate::events::{CatalogEvent, Sink};
use crate::ids::VolumeId;
use crate::writer::CatalogCmd;

mod linux;
pub mod windows;

pub use linux::{
    LinuxProbe, MountEntry, case_insensitive_fs, classify_kind, effective_dev, identity_for,
    linux_volume_infos, parse_mountinfo,
};

/// Art eines Volumes (`volumes.kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VolumeKind {
    Fixed,
    Removable,
    Network,
}

impl VolumeKind {
    pub fn as_sql(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Removable => "removable",
            Self::Network => "network",
        }
    }

    pub fn from_sql(s: &str) -> Option<Self> {
        match s {
            "fixed" => Some(Self::Fixed),
            "removable" => Some(Self::Removable),
            "network" => Some(Self::Network),
            _ => None,
        }
    }

    /// Watcher nur auf festen Laufwerken (Spec „Watcher“: Wechseldatentraeger
    /// blockieren sonst „Hardware sicher entfernen“, inotify sieht keine
    /// fremden Netz-Clients).
    pub fn watched(self) -> bool {
        self == Self::Fixed
    }

    /// Hash-Job laeuft nur auf festen Laufwerken automatisch (A24).
    pub fn auto_hash(self) -> bool {
        self == Self::Fixed
    }
}

/// Ein eingehaengtes Volume, wie die Quelle es sieht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VolumeInfo {
    /// `uuid:<uuid>:<mount-root>` | `win:<guid>` (Wechselmedium
    /// `win:<guid>:<seriennummer>`) | `net:<quelle>` | `path:<einhaengepunkt>`
    /// (A41).
    pub identity: String,
    pub kind: VolumeKind,
    /// `DCIM/` in der Wurzel (A47: Lumen schreibt dort nie).
    pub is_card: bool,
    pub case_insensitive: bool,
    pub label: Option<String>,
    pub mount_path: PathBuf,
}

/// Zustand eines Katalog-Volumes fuer die App (`CatalogEvent::Volumes`).
/// `mount_path` = aktueller Einhaengepunkt, offline der zuletzt gesehene.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VolumeStatus {
    pub id: VolumeId,
    pub label: Option<String>,
    pub online: bool,
    pub mount_path: PathBuf,
    pub kind: VolumeKind,
    pub is_card: bool,
}

/// Quelle der eingehaengten Volumes. `scan` liefert alle Einhaengepunkte
/// (auch dieselbe Identitaet mehrfach); `wait_change` blockiert hoechstens
/// `timeout` und meldet `true`, wenn sich etwas geaendert haben kann.
pub trait VolumeSource: Send {
    fn scan(&mut self) -> Vec<VolumeInfo>;
    fn wait_change(&mut self, timeout: Duration) -> bool;

    /// Karten unter den Volumes des letzten `scan`. Standard: jedes Volume
    /// mit `DCIM/` in der Wurzel; `SystemVolumes` schraenkt nach Plattform
    /// ein (Linux nur unter `/run/media/$USER/` und `/media/$USER/`, Windows
    /// ohne Systemlaufwerk, Netz, CD).
    fn cards(&mut self, vols: &[VolumeInfo]) -> Vec<CardInfo> {
        cards_from_volumes(vols)
    }
}

/// Testquelle: Volumes von aussen gesetzt; Klone teilen den Zustand.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct FakeVolumes {
    state: Arc<(Mutex<FakeState>, Condvar)>,
}

#[derive(Default)]
struct FakeState {
    vols: Vec<VolumeInfo>,
    version: u64,
    seen: u64,
}

impl FakeVolumes {
    pub fn new(vols: Vec<VolumeInfo>) -> Self {
        let f = Self::default();
        f.set(vols);
        f
    }

    /// Ersetzt die Volumes und weckt `wait_change`.
    pub fn set(&self, vols: Vec<VolumeInfo>) {
        let (m, cv) = &*self.state;
        let mut s = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        s.vols = vols;
        s.version += 1;
        cv.notify_all();
    }
}

impl VolumeSource for FakeVolumes {
    fn scan(&mut self) -> Vec<VolumeInfo> {
        let (m, _) = &*self.state;
        let mut s = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        s.seen = s.version;
        s.vols.clone()
    }

    fn wait_change(&mut self, timeout: Duration) -> bool {
        let (m, cv) = &*self.state;
        let s = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (s, _) = cv
            .wait_timeout_while(s, timeout, |s| s.version == s.seen)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        s.version != s.seen
    }
}

#[cfg(target_os = "linux")]
pub use linux::SystemVolumes;
#[cfg(windows)]
pub use windows::SystemVolumes;

/// Andere Plattformen (nicht Ziel von v1): keine Volumes.
#[cfg(not(any(target_os = "linux", windows)))]
#[derive(Default)]
pub struct SystemVolumes;

#[cfg(not(any(target_os = "linux", windows)))]
impl SystemVolumes {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
impl VolumeSource for SystemVolumes {
    fn scan(&mut self) -> Vec<VolumeInfo> {
        Vec::new()
    }

    fn wait_change(&mut self, timeout: Duration) -> bool {
        std::thread::sleep(timeout);
        false
    }
}

/// Vergleichsschluessel eines Pfadteils (Windows: Laufwerk und Namen ohne
/// Gross/Klein, `\\?\C:` = `C:`).
fn component_keys(path: &Path) -> Option<Vec<(String, Option<String>)>> {
    let fold = |s: &str| {
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s.to_owned()
        }
    };
    let mut out = Vec::new();
    let mut absolute = false;
    for c in path.components() {
        match c {
            Component::Prefix(p) => {
                absolute = true;
                let key = match p.kind() {
                    Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                        format!("{}:", char::from(d).to_ascii_uppercase())
                    }
                    Prefix::UNC(s, h) | Prefix::VerbatimUNC(s, h) => format!(
                        "\\\\{}\\{}",
                        s.to_string_lossy().to_lowercase(),
                        h.to_string_lossy().to_lowercase()
                    ),
                    _ => p.as_os_str().to_string_lossy().to_lowercase(),
                };
                out.push((key, None));
            }
            Component::RootDir => {
                absolute = true;
                out.push(("/".to_owned(), None));
            }
            Component::CurDir => {}
            Component::ParentDir => out.push(("..".to_owned(), Some("..".to_owned()))),
            Component::Normal(n) => {
                let s = n.to_string_lossy();
                out.push((fold(&s), Some(s.into_owned())));
            }
        }
    }
    absolute.then_some(out)
}

/// Volume und `rel_path` ('/'-getrennt, `''` = Wurzel) eines absoluten
/// Pfades: laengster Einhaengepunkt als Praefix (je Pfadteil); ist dieselbe
/// Identitaet mehrfach eingehaengt, gilt der kuerzeste Einhaengepunkt.
/// Der Aufrufer kanonisiert den Pfad vorher.
pub fn resolve_path(path: &Path, vols: &[VolumeInfo]) -> Option<(VolumeInfo, String)> {
    let p = component_keys(path)?;
    let mut best: Option<(&VolumeInfo, usize)> = None;
    for v in vols {
        let Some(m) = component_keys(&v.mount_path) else {
            continue;
        };
        let hit = m.len() <= p.len() && m.iter().zip(&p).all(|(a, b)| a.0 == b.0);
        if hit && best.is_none_or(|(_, n)| m.len() > n) {
            best = Some((v, m.len()));
        }
    }
    let (hit, n) = best?;
    let rel = p[n..]
        .iter()
        .filter_map(|(_, orig)| orig.as_deref())
        .collect::<Vec<_>>()
        .join("/");
    let chosen = dedupe_identities(vols)
        .into_iter()
        .find(|v| v.identity == hit.identity)
        .unwrap_or_else(|| hit.clone());
    Some((chosen, rel))
}

/// Eine Zeile je Identitaet: der kuerzeste Einhaengepunkt (Laenge, dann
/// lexikalisch), Reihenfolge der ersten Nennung.
pub fn dedupe_identities(vols: &[VolumeInfo]) -> Vec<VolumeInfo> {
    let mut out: Vec<VolumeInfo> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    for v in vols {
        match index.get(v.identity.as_str()) {
            Some(&i) => {
                let cur = &out[i].mount_path;
                let key = |p: &Path| (p.as_os_str().len(), p.to_path_buf());
                if key(&v.mount_path) < key(cur) {
                    out[i] = v.clone();
                }
            }
            None => {
                index.insert(&v.identity, out.len());
                out.push(v.clone());
            }
        }
    }
    out
}

/// Geraetenummer des Dateisystems, auf dem `path` laut mountinfo liegt:
/// der laengste Einhaengepunkt, der `path` enthaelt (bei gleichem der
/// spaetere, er verdeckt den frueheren). Reine Funktion, kein Dateizugriff.
pub fn dev_from_mountinfo(entries: &[MountEntry], path: &Path) -> Option<u64> {
    let mut best: Option<&MountEntry> = None;
    for e in entries {
        if !path.starts_with(&e.mount_point) {
            continue;
        }
        let len = e.mount_point.components().count();
        if best.is_none_or(|b| len >= b.mount_point.components().count()) {
            best = Some(e);
        }
    }
    best.map(|e| (u64::from(e.dev.0) << 32) | u64::from(e.dev.1))
}

#[cfg(target_os = "linux")]
fn mountinfo_entries() -> Option<Vec<MountEntry>> {
    std::fs::read_to_string("/proc/self/mountinfo")
        .ok()
        .map(|t| parse_mountinfo(&t))
}

/// `st_dev` per `stat` (nur Unix ausserhalb Linux, nie fuer Netz-Volumes).
#[cfg(all(unix, not(target_os = "linux")))]
fn stat_dev(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    #[cfg(test)]
    tests::STATS.with(|s| s.borrow_mut().push(p.to_path_buf()));
    std::fs::metadata(p).ok().map(|m| m.dev())
}

/// Geraetenummern der Einhaengepunkte beim Volume-Scan. Nie ein `stat` auf
/// ein Netz-Volume (ein haengender `hard`-NFS-Mount hielte `lumen-volumes`
/// fest, R2-CATALOGA-1): Linux liest nur mountinfo, andere Unix-Systeme
/// lassen Netz-Volumes aus. Windows: leer (dort verschwindet ein
/// ausgehaengtes Laufwerk samt Pfad).
pub(crate) fn mount_dev_table(vols: &[VolumeInfo]) -> HashMap<PathBuf, u64> {
    #[cfg(target_os = "linux")]
    {
        let Some(entries) = mountinfo_entries() else {
            return HashMap::new();
        };
        vols.iter()
            .filter_map(|v| {
                dev_from_mountinfo(&entries, &v.mount_path).map(|d| (v.mount_path.clone(), d))
            })
            .collect()
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        vols.iter()
            .filter(|v| v.kind != VolumeKind::Network)
            .filter_map(|v| stat_dev(&v.mount_path).map(|d| (v.mount_path.clone(), d)))
            .collect()
    }
    #[cfg(not(unix))]
    {
        let _ = vols;
        HashMap::new()
    }
}

/// Aktuelle Geraetenummer am Einhaengepunkt (Gegenstueck zu
/// `mount_dev_table`; Linux nur mountinfo, kein `stat`).
pub(crate) fn mount_dev_now(p: &Path) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        dev_from_mountinfo(&mountinfo_entries()?, p)
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        stat_dev(p)
    }
    #[cfg(not(unix))]
    {
        let _ = p;
        None
    }
}

/// Auftraege an `lumen-volumes`.
pub(crate) enum VolCmd {
    Dismiss(CardId),
    Stop,
}

/// Wie oft der Thread auf Auftraege schaut (Obergrenze fuer das Warten beim
/// Beenden).
const SLICE: Duration = Duration::from_millis(100);
/// Rueckfall: spaetestens so oft neu einlesen (Spec: Linux 2 s; Windows
/// fragt ohnehin alle 1,5 s ab).
const RESCAN: Duration = Duration::from_secs(2);

/// Thread `lumen-volumes`: liest die Quelle beim Start und bei jeder
/// Aenderung, meldet geaenderte Volume-Listen an den Writer und Karten
/// direkt an die App (`CardDetected`/`CardGone`).
pub(crate) struct VolumeWatch {
    source: Box<dyn VolumeSource>,
    /// `LUMEN_CARD_ROOTS` ersetzt die Erkennung.
    card_roots: Option<Vec<PathBuf>>,
    sink: Sink,
    writer: Sender<CatalogCmd>,
    last: Option<Vec<VolumeInfo>>,
    /// Bekannte Karten in Reihenfolge der Erkennung.
    cards: Vec<CardInfo>,
    /// Ignoriert bis zum Aushaengen (`dismiss_card`).
    dismissed: HashSet<CardId>,
    /// Gemeinsame Kartenliste (Kamera-Import, `Jobs::cards`); vor jedem
    /// `CardDetected`/`CardGone` aktualisiert.
    shared: Arc<Mutex<Vec<CardInfo>>>,
    /// Gemeinsame Volume-Liste (Schreibsperre auf Karten, `Jobs::card_vols`).
    shared_vols: Arc<Mutex<Option<Vec<VolumeInfo>>>>,
    /// Geraetenummer je Einhaengepunkt (`Jobs::mount_devs`).
    shared_devs: Arc<Mutex<HashMap<PathBuf, u64>>>,
}

impl VolumeWatch {
    pub(crate) fn new(
        source: Box<dyn VolumeSource>,
        card_roots: Option<Vec<PathBuf>>,
        sink: Sink,
        writer: Sender<CatalogCmd>,
        shared: Arc<Mutex<Vec<CardInfo>>>,
        shared_vols: Arc<Mutex<Option<Vec<VolumeInfo>>>>,
        shared_devs: Arc<Mutex<HashMap<PathBuf, u64>>>,
    ) -> Self {
        Self {
            shared_vols,
            shared_devs,
            source,
            card_roots,
            sink,
            writer,
            last: None,
            cards: Vec::new(),
            dismissed: HashSet::new(),
            shared,
        }
    }

    pub(crate) fn run(mut self, rx: Receiver<VolCmd>) {
        crate::prio::lower_current_thread();
        self.scan();
        let mut last_scan = Instant::now();
        while self.commands(&rx) {
            let changed = self.source.wait_change(SLICE);
            // Auftraege vor dem Einlesen: ein `dismiss_card` vor dem
            // Neu-Einhaengen gilt schon fuer diese Abfrage.
            if !self.commands(&rx) {
                return;
            }
            if changed || last_scan.elapsed() >= RESCAN {
                self.scan();
                last_scan = Instant::now();
            }
        }
    }

    /// Wartende Auftraege abarbeiten; `false` = beenden.
    fn commands(&mut self, rx: &Receiver<VolCmd>) -> bool {
        loop {
            match rx.try_recv() {
                Ok(VolCmd::Dismiss(id)) => {
                    if self.cards.iter().any(|c| c.id == id) {
                        self.dismissed.insert(id);
                    }
                }
                Ok(VolCmd::Stop) | Err(TryRecvError::Disconnected) => return false,
                Err(TryRecvError::Empty) => return true,
            }
        }
    }

    fn scan(&mut self) {
        let vols = self.source.scan();
        let cards = match &self.card_roots {
            Some(roots) => cards_from_roots(roots),
            None => self.source.cards(&vols),
        };
        // Kartenliste vor der Volume-Liste: wer eine Volume-Liste sieht,
        // sieht auch die Karten dieses Stands (Schreibsperre A47).
        *self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = cards.clone();
        let devs = mount_dev_table(&vols);
        *self
            .shared_devs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = devs;
        *self
            .shared_vols
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(vols.clone());
        if self.last.as_ref() != Some(&vols) {
            // Writer beendet: Katalog wird geschlossen, nichts mehr zu tun.
            let _ = self.writer.send(CatalogCmd::Volumes(vols.clone()));
            self.last = Some(vols);
        }
        self.diff_cards(cards);
    }

    fn diff_cards(&mut self, now: Vec<CardInfo>) {
        *self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = now.clone();
        let gone: Vec<CardId> = self
            .cards
            .iter()
            .filter(|c| !now.iter().any(|n| n.id == c.id))
            .map(|c| c.id.clone())
            .collect();
        for id in gone {
            self.dismissed.remove(&id);
            self.sink.send(CatalogEvent::CardGone(id));
        }
        let mut next = Vec::with_capacity(now.len());
        // Bekannte zuerst in alter Reihenfolge, neue dahinter.
        for old in &self.cards {
            if let Some(n) = now.iter().find(|n| n.id == old.id) {
                if n != old && !self.dismissed.contains(&n.id) {
                    self.sink.send(CatalogEvent::CardDetected(n.clone()));
                }
                next.push(n.clone());
            }
        }
        for n in now {
            if !next.iter().any(|c| c.id == n.id) {
                self.sink.send(CatalogEvent::CardDetected(n.clone()));
                next.push(n);
            }
        }
        self.cards = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::mpsc::channel;

    thread_local! {
        /// Pfade, auf die dieser Thread ein `stat` fuer die Geraetenummer
        /// gemacht hat (nur Unix ausserhalb Linux; Linux macht keins).
        pub(super) static STATS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    }

    const MOUNTINFO: &str = "\
22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
40 22 0:52 / /mnt/nas rw,relatime shared:9 - nfs4 server:/export rw
41 22 8:17 / /mnt/nasx rw,relatime shared:10 - ext4 /dev/sdb1 rw
";

    /// R2-CATALOGB-1: Geraetenummer aus mountinfo, ohne `stat`.
    #[test]
    fn mount_intact_aus_mountinfo() {
        let e = parse_mountinfo(MOUNTINFO);
        let nas = (u64::from(0u32) << 32) | 52;
        let wurzel = (8u64 << 32) | 2;
        assert_eq!(dev_from_mountinfo(&e, Path::new("/mnt/nas")), Some(nas));
        assert_eq!(
            dev_from_mountinfo(&e, Path::new("/mnt/nas/2026/a")),
            Some(nas)
        );
        assert_eq!(
            dev_from_mountinfo(&e, Path::new("/mnt/nasx")),
            Some((8u64 << 32) | 17)
        );
        assert_eq!(dev_from_mountinfo(&e, Path::new("/home")), Some(wurzel));
        // Ausgehaengt: der leere Ordner liegt auf der Wurzel.
        let ohne: Vec<MountEntry> = e
            .iter()
            .filter(|m| m.mount_point != Path::new("/mnt/nas"))
            .cloned()
            .collect();
        assert_eq!(
            dev_from_mountinfo(&ohne, Path::new("/mnt/nas")),
            Some(wurzel)
        );
        // Darueber eingehaengt: der spaetere Eintrag gilt.
        let mut doppelt = e.clone();
        doppelt.push(MountEntry {
            dev: (0, 99),
            ..e[1].clone()
        });
        assert_eq!(
            dev_from_mountinfo(&doppelt, Path::new("/mnt/nas")),
            Some(99)
        );
    }

    /// R2-CATALOGA-1: der Volume-Scan fasst ein Netz-Volume nie per `stat`
    /// an (haengender `hard`-NFS-Mount).
    #[test]
    fn netz_volume_ohne_stat() {
        let dir = std::env::temp_dir().join(format!("lumen-vol-netz-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let vol = VolumeInfo {
            identity: "net:server:/export".to_owned(),
            kind: VolumeKind::Network,
            is_card: false,
            case_insensitive: false,
            label: None,
            mount_path: dir.clone(),
        };
        let (wtx, _wrx) = channel();
        let (etx, _erx) = channel();
        let devs = Arc::new(Mutex::new(HashMap::new()));
        let mut w = VolumeWatch::new(
            Box::new(FakeVolumes::new(vec![vol])),
            None,
            Sink::new(etx, Arc::new(|| {})),
            wtx,
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(Mutex::new(None)),
            Arc::clone(&devs),
        );
        STATS.with(|s| s.borrow_mut().clear());
        w.scan();
        let gestatet = STATS.with(|s| s.borrow().clone());
        assert!(gestatet.is_empty(), "{gestatet:?}");
        // Gegenwert ohne Dateizugriff: Linux kennt die Geraetenummer aus
        // mountinfo, also auch die Pruefung „noch eingehaengt“.
        #[cfg(target_os = "linux")]
        assert!(devs.lock().unwrap().contains_key(&dir));
        assert!(STATS.with(|s| s.borrow().is_empty()));
        let _ = mount_dev_now(&dir);
        #[cfg(target_os = "linux")]
        assert!(STATS.with(|s| s.borrow().is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

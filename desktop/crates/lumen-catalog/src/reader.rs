//! Lese-Thread `lumen-catalog-read`: eigene Verbindung (`db::open_reader`,
//! `query_only`), Abfragen, Seiten, Ordnerbaum. Im WAL-Modus wartet er nie auf
//! den Schreiber. Bis der Writer das Oeffnen meldet, werden Auftraege
//! gepuffert (eine `query` direkt nach `Catalog::open` geht nicht verloren).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};

use rusqlite::Connection;

use crate::db::{CatalogPaths, open_reader};
use crate::events::{CatalogEvent, FolderNode, Sink};
use crate::ids::{FolderId, ImageId, ImportId, VolumeId};
use crate::query::{LibraryQuery, fetch_rows, ordner_pfad, query_result, sharpness_candidates};

pub(crate) enum ReaderCmd {
    /// Vom Writer nach erfolgreichem Oeffnen.
    Open(CatalogPaths),
    /// Vom Writer: Oeffnen gescheitert (Text fuer `QueryFailed`).
    Failed(String),
    /// Vom Writer vor Wiederherstellen/Schliessen: Verbindung schliessen,
    /// danach puffern; Quittung ueber den Kanal.
    Close(SyncSender<()>),
    /// Vom Writer: eingehaengte Volumes (fuer `offline` in Zeilen und Baum).
    Online(HashSet<VolumeId>),
    /// Ordnerbaum neu senden.
    Folders,
    /// Quellen-Zaehler neu berechnen (`SourceCounts` nur bei Aenderung).
    Counts,
    Query {
        q: LibraryQuery,
        generation: u64,
    },
    Rows {
        ids: Vec<ImageId>,
        generation: u64,
    },
    /// Bearbeitung lesen (N7 Lupe) → `EditRead`.
    ReadEdit {
        id: ImageId,
        req: u64,
    },
    /// Presets lesen (N7) → `PresetsListed`.
    ListPresets {
        req: u64,
    },
    /// N11: Kandidaten des Schaerfe-Checks → `SharpnessCandidates`.
    SharpnessCandidates {
        ids: Vec<ImageId>,
        req: u64,
    },
    Shutdown,
}

enum State {
    Pending(VecDeque<ReaderCmd>),
    Open(Connection),
    Failed(String),
}

pub(crate) struct Reader {
    state: State,
    sink: Sink,
    corrupt: Arc<AtomicBool>,
    /// Ergebnis der letzten Abfrage (Sticky-Anker).
    last_ids: Vec<ImageId>,
    /// Eingehaengte Volumes; `None` = noch keine Abfrage (dann gilt jedes
    /// Volume als eingehaengt).
    online: Option<HashSet<VolumeId>>,
    /// Zuletzt gesendete Zaehler.
    counts: Option<Zaehler>,
}

/// `(all, last_import, missing)`.
type Zaehler = (u64, Option<(ImportId, u64)>, u64);

impl Reader {
    pub(crate) fn new(sink: Sink, corrupt: Arc<AtomicBool>) -> Self {
        Self {
            state: State::Pending(VecDeque::new()),
            sink,
            corrupt,
            last_ids: Vec::new(),
            online: None,
            counts: None,
        }
    }

    pub(crate) fn run(mut self, rx: Receiver<ReaderCmd>) {
        while let Ok(cmd) = rx.recv() {
            if !self.handle(cmd) {
                break;
            }
        }
    }

    /// `false` = Thread beenden.
    fn handle(&mut self, cmd: ReaderCmd) -> bool {
        match cmd {
            ReaderCmd::Shutdown => return false,
            ReaderCmd::Close(ack) => {
                if !matches!(self.state, State::Pending(_)) {
                    self.state = State::Pending(VecDeque::new());
                }
                let _ = ack.send(());
            }
            ReaderCmd::Open(paths) => match open_reader(&paths) {
                Ok(conn) => {
                    self.counts = None;
                    let queued = self.take_queue();
                    self.state = State::Open(conn);
                    for c in queued {
                        self.handle(c);
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    self.sink
                        .send(CatalogEvent::Error(format!("Lese-Verbindung: {msg}")));
                    self.fail_all(msg);
                }
            },
            ReaderCmd::Failed(msg) => self.fail_all(msg),
            ReaderCmd::Online(set) => self.online = Some(set),
            work => match &mut self.state {
                State::Pending(q) => q.push_back(work),
                State::Failed(msg) => {
                    let msg = msg.clone();
                    self.answer_failed(work, msg);
                }
                State::Open(_) => self.work(work),
            },
        }
        true
    }

    fn take_queue(&mut self) -> VecDeque<ReaderCmd> {
        match &mut self.state {
            State::Pending(q) => std::mem::take(q),
            _ => VecDeque::new(),
        }
    }

    fn fail_all(&mut self, msg: String) {
        let queued = self.take_queue();
        self.state = State::Failed(msg.clone());
        for c in queued {
            self.answer_failed(c, msg.clone());
        }
    }

    fn answer_failed(&self, cmd: ReaderCmd, msg: String) {
        match cmd {
            ReaderCmd::Query { generation, .. } | ReaderCmd::Rows { generation, .. } => {
                self.sink
                    .send(CatalogEvent::QueryFailed { generation, msg });
            }
            ReaderCmd::ReadEdit { id, req } => {
                self.sink.send(CatalogEvent::Error(msg));
                self.sink
                    .send(CatalogEvent::EditRead { req, id, row: None });
            }
            ReaderCmd::ListPresets { req } => {
                self.sink.send(CatalogEvent::PresetFailed {
                    req,
                    err: crate::presets::PresetDbError::Db(msg),
                });
            }
            ReaderCmd::SharpnessCandidates { req, .. } => {
                self.sink.send(CatalogEvent::Error(msg));
                self.sink.send(CatalogEvent::SharpnessCandidates {
                    req,
                    items: Vec::new(),
                    valid: 0,
                });
            }
            _ => {}
        }
    }

    fn work(&mut self, cmd: ReaderCmd) {
        let State::Open(conn) = &self.state else {
            return;
        };
        match cmd {
            ReaderCmd::Query { q, generation } => {
                match query_result(conn, &q, &self.last_ids, generation) {
                    Ok(r) => {
                        self.last_ids = r.ids.clone();
                        self.sink.send(CatalogEvent::QueryDone(r));
                    }
                    Err(e) => {
                        let msg = self.sqlite_msg(&e);
                        self.sink
                            .send(CatalogEvent::QueryFailed { generation, msg });
                    }
                }
            }
            ReaderCmd::Rows { ids, generation } => {
                let online = match &self.online {
                    Some(set) => Ok(set.clone()),
                    None => all_volumes(conn),
                };
                match online.and_then(|on| fetch_rows(conn, &ids, &on)) {
                    Ok(rows) => self.sink.send(CatalogEvent::Rows { generation, rows }),
                    Err(e) => {
                        let msg = self.sqlite_msg(&e);
                        self.sink
                            .send(CatalogEvent::QueryFailed { generation, msg });
                    }
                }
            }
            ReaderCmd::SharpnessCandidates { ids, req } => {
                let online = match &self.online {
                    Some(set) => Ok(set.clone()),
                    None => all_volumes(conn),
                };
                match online.and_then(|on| sharpness_candidates(conn, &ids, &on)) {
                    Ok((items, valid)) => {
                        self.sink
                            .send(CatalogEvent::SharpnessCandidates { req, items, valid })
                    }
                    Err(e) => {
                        let msg = self.sqlite_msg(&e);
                        self.sink.send(CatalogEvent::Error(msg));
                        self.sink.send(CatalogEvent::SharpnessCandidates {
                            req,
                            items: Vec::new(),
                            valid: 0,
                        });
                    }
                }
            }
            ReaderCmd::ReadEdit { id, req } => {
                let row = match crate::edits::load(conn, id) {
                    Ok(r) => r.map(Box::new),
                    Err(e) => {
                        let msg = self.sqlite_msg(&e);
                        self.sink.send(CatalogEvent::Error(msg));
                        None
                    }
                };
                self.sink.send(CatalogEvent::EditRead { req, id, row });
            }
            ReaderCmd::ListPresets { req } => match crate::presets::list(conn) {
                Ok(presets) => self.sink.send(CatalogEvent::PresetsListed { req, presets }),
                Err(e) => {
                    let msg = self.sqlite_msg(&e);
                    let err = match crate::presets::PresetDbError::from(e) {
                        crate::presets::PresetDbError::Db(_) => {
                            crate::presets::PresetDbError::Db(msg)
                        }
                        other => other,
                    };
                    self.sink.send(CatalogEvent::PresetFailed { req, err });
                }
            },
            ReaderCmd::Folders => match folder_nodes(conn, self.online.as_ref()) {
                Ok(f) => self.sink.send(CatalogEvent::Folders(f)),
                Err(e) => {
                    let msg = self.sqlite_msg(&e);
                    self.sink.send(CatalogEvent::Error(msg));
                }
            },
            ReaderCmd::Counts => match source_counts(conn) {
                Ok(c) if self.counts != Some(c) => {
                    self.counts = Some(c);
                    let (all, last_import, missing) = c;
                    self.sink.send(CatalogEvent::SourceCounts {
                        all,
                        last_import,
                        missing,
                    });
                }
                Ok(_) => {}
                Err(e) => {
                    let msg = self.sqlite_msg(&e);
                    self.sink.send(CatalogEvent::Error(msg));
                }
            },
            _ => {}
        }
    }

    /// Text des Fehlers; Beschaedigung meldet zusaetzlich einmal `Corrupt`
    /// und stoppt den Writer (gemeinsame Marke).
    fn sqlite_msg(&self, e: &rusqlite::Error) -> String {
        if crate::writer::is_corrupt(e) && !self.corrupt.swap(true, Ordering::SeqCst) {
            self.sink.send(CatalogEvent::Corrupt);
        }
        e.to_string()
    }
}

/// Zaehler der Quellenleiste: alle Bilder, juengster Import mit Bildern
/// (gleiche Regel wie `Source::LastImport`) samt heutiger Bildzahl, fehlende.
fn source_counts(conn: &Connection) -> rusqlite::Result<Zaehler> {
    let (all, missing): (i64, i64) = conn
        .prepare_cached("SELECT count(*), coalesce(sum(missing), 0) FROM images")?
        .query_row([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let last: Option<i64> = conn
        .prepare_cached("SELECT max(id) FROM imports WHERE added > 0")?
        .query_row([], |r| r.get(0))?;
    let n = |v: i64| u64::try_from(v).unwrap_or(0);
    let last_import = match last {
        Some(id) => {
            let c: i64 = conn
                .prepare_cached("SELECT count(*) FROM images WHERE import_id = ?1")?
                .query_row([id], |r| r.get(0))?;
            Some((ImportId(id), n(c)))
        }
        None => None,
    };
    Ok((n(all), last_import, n(missing)))
}

/// Vor der ersten Volume-Abfrage gilt jedes Volume als eingehaengt.
fn all_volumes(conn: &Connection) -> rusqlite::Result<HashSet<VolumeId>> {
    let mut st = conn.prepare_cached("SELECT id FROM volumes")?;
    let rows = st.query_map([], |r| Ok(VolumeId(r.get(0)?)))?;
    rows.collect()
}

/// Ordnerbaum mit rekursiven Zaehlern (Teilbaum = gleiche Regel wie
/// `Source::Folder { recursive: true }`: gleiches Volume, `rel_path` gleich
/// oder darunter, Volume-Wurzel `''` umfasst alles). `online` = eingehaengte
/// Volumes (`None` = alle).
pub(crate) fn folder_nodes(
    conn: &Connection,
    online: Option<&HashSet<VolumeId>>,
) -> rusqlite::Result<Vec<FolderNode>> {
    let mut st = conn.prepare_cached(
        "SELECT f.id, f.parent_id, f.volume_id, f.rel_path, f.is_root, v.last_mount_path, v.label,
           (SELECT count(*) FROM images i WHERE i.folder_id = f.id)
         FROM folders f JOIN volumes v ON v.id = f.volume_id
         ORDER BY f.volume_id, f.rel_path, f.id",
    )?;
    let mut direct = Vec::new();
    let mut nodes: Vec<FolderNode> = st
        .query_map([], |r| {
            let rel: String = r.get(3)?;
            let mount: String = r.get(5)?;
            let label: Option<String> = r.get(6)?;
            let n: i64 = r.get(7)?;
            let volume_id = VolumeId(r.get(2)?);
            let name = match rel.rsplit('/').next() {
                Some(last) if !rel.is_empty() => last.to_owned(),
                _ => label.filter(|l| !l.is_empty()).unwrap_or_else(|| {
                    std::path::Path::new(&mount)
                        .file_name()
                        .map_or_else(|| mount.clone(), |n| n.to_string_lossy().into_owned())
                }),
            };
            Ok((
                FolderNode {
                    id: FolderId(r.get(0)?),
                    parent: r.get::<_, Option<i64>>(1)?.map(FolderId),
                    volume_id,
                    abs_path: ordner_pfad(&mount, &rel),
                    rel_path: rel,
                    name,
                    count_recursive: 0,
                    is_root: r.get(4)?,
                    offline: online.is_some_and(|s| !s.contains(&volume_id)),
                },
                usize::try_from(n).unwrap_or(0),
            ))
        })?
        .map(|r| {
            r.map(|(node, n)| {
                direct.push(n);
                node
            })
        })
        .collect::<rusqlite::Result<_>>()?;
    let index: HashMap<(VolumeId, String), usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| ((n.volume_id, n.rel_path.clone()), i))
        .collect();
    for i in 0..nodes.len() {
        let n = direct[i];
        if n == 0 {
            continue;
        }
        let volume = nodes[i].volume_id;
        let mut rel = nodes[i].rel_path.clone();
        loop {
            if let Some(&j) = index.get(&(volume, rel.clone())) {
                nodes[j].count_recursive += n;
            }
            if rel.is_empty() {
                break;
            }
            match rel.rfind('/') {
                Some(p) => rel.truncate(p),
                None => rel.clear(),
            }
        }
    }
    Ok(nodes)
}

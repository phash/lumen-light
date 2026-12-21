//! Bibliotheks-Abfragen als SQL (Spec N6 „Abfrage-Semantik (SQL, gleich der
//! Web-API)“). Semantik = Referenz `lumen_core::library::query::{matches,
//! compare, merge_sticky}`; `tests/query.rs` vergleicht beide.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::LazyLock;

use lumen_core::library::filter::{ColorLabelFilter, FlagFilter, ImageSort, LibraryFilter};
use lumen_core::library::meta::ImageMeta;
use lumen_core::library::query::merge_sticky;
use lumen_core::library::sharpness::{
    SHARPNESS_VERDICT_VERSION, SharpnessFilter, SharpnessRecord, SharpnessState, SharpnessVerdict,
    sharpness_state,
};
use rusqlite::types::{Type, Value};
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};

use crate::ids::{FolderId, ImageId, VolumeId};
use crate::schema::{
    HashState, ImageRow, MetaState, SharpCandidate, SidecarState, flag_from_sql, label_from_sql,
};

/// Parameter je Statement in `fetch_rows`.
const CHUNK: usize = 500;

/// Quelle der Bibliothek (Quellenleiste).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    All,
    /// `import_id = (SELECT max(id) FROM imports WHERE added > 0)`.
    LastImport,
    /// `missing = 1`.
    Missing,
    /// Ordner, rekursiv = Teilbaum auf demselben Volume.
    Folder {
        id: FolderId,
        recursive: bool,
    },
}

/// Eine Abfrage: Quelle, Filter (inkl. Sortierung), Sticky-IDs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryQuery {
    pub source: Source,
    pub filter: LibraryFilter,
    /// Seit der letzten Filter-/Quellen-/Sortieraenderung selbst geaenderte
    /// Bilder: bleiben an ihrer bisherigen Stelle (Spec „Sticky“, A34).
    pub sticky: Vec<ImageId>,
}

/// Ergebnis einer Abfrage mit Generation (nur die neueste gewinnt).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryResult {
    pub generation: u64,
    /// Sortierte IDs inkl. Sticky.
    pub ids: Vec<ImageId>,
    /// Anzahl im gefilterten Satz (ohne nicht passende Sticky-IDs).
    pub filtered_total: usize,
    /// Anzahl der Quelle ohne Filter.
    pub source_total: usize,
    /// Bilder des letzten Imports in der Quelle, die der Filter ausblendet
    /// (fuer `import-hidden-notice`).
    pub hidden_last_import: usize,
}

/// WHERE-Teil (mit `AND` verknuepfte Klammern) und seine Parameter.
struct Bedingung {
    sql: String,
    params: Vec<Value>,
}

impl Bedingung {
    fn new() -> Self {
        Self {
            sql: String::from("1"),
            params: Vec::new(),
        }
    }

    fn und(&mut self, teil: &str, params: impl IntoIterator<Item = Value>) {
        self.sql.push_str(" AND (");
        self.sql.push_str(teil);
        self.sql.push(')');
        self.params.extend(params);
    }
}

/// Bedingung der Quelle; `Ok(None)`, wenn der Ordner nicht (mehr) existiert.
fn quelle(conn: &Connection, source: Source) -> rusqlite::Result<Option<Bedingung>> {
    let mut b = Bedingung::new();
    match source {
        Source::All => {}
        Source::LastImport => b.und(
            "import_id = (SELECT max(id) FROM imports WHERE added > 0)",
            [],
        ),
        Source::Missing => b.und("missing = 1", []),
        Source::Folder { id, recursive } => {
            if !recursive {
                b.und("folder_id = ?", [Value::Integer(id.0)]);
            } else {
                let Some((volume, rel)) = conn
                    .query_row(
                        "SELECT volume_id, rel_path FROM folders WHERE id = ?1",
                        [id.0],
                        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
                    )
                    .optional()?
                else {
                    return Ok(None);
                };
                if rel.is_empty() {
                    // Volume-Wurzel: alle Ordner des Volumes (A41).
                    b.und(
                        "folder_id IN (SELECT id FROM folders WHERE volume_id = ?)",
                        [Value::Integer(volume)],
                    );
                } else {
                    // Bereichsvergleich, binaer: '0' ist das Zeichen nach '/'.
                    b.und(
                        "folder_id IN (SELECT id FROM folders WHERE volume_id = ? AND \
                         (rel_path = ? OR (rel_path >= ? AND rel_path < ?)))",
                        [
                            Value::Integer(volume),
                            Value::Text(rel.clone()),
                            Value::Text(format!("{rel}/")),
                            Value::Text(format!("{rel}0")),
                        ],
                    );
                }
            }
        }
    }
    Ok(Some(b))
}

/// N11: gueltiges Schaerfe-Urteil als SQL-Ausdruck (0/1, nie NULL) ueber
/// die Spalten von `images` (unqualifiziert). Die Messversion steht als
/// Literal darin, damit die Bind-Reihenfolge der uebrigen Filterparameter
/// gleich bleibt. Regel = `lumen_core::library::sharpness::sharpness_state`:
/// haben Urteil und Bild einen Inhalts-Hash, zaehlt nur dessen Gleichheit,
/// sonst Groesse + mtime (Preflight F12). Wie `image_row` gilt ein Urteil
/// ohne `sharp_size`/`sharp_mtime_ns` nie (dort gibt es dann keinen
/// `SharpnessRecord`), auch bei gleichem Hash.
static SHARP_VALID_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "COALESCE((sharp_version = {SHARPNESS_VERDICT_VERSION} AND sharp_verdict IS NOT NULL AND \
         sharp_size IS NOT NULL AND sharp_mtime_ns IS NOT NULL AND \
         (CASE WHEN sharp_sha256 IS NOT NULL AND content_sha256 IS NOT NULL \
         THEN sharp_sha256 = content_sha256 \
         ELSE (sharp_size = size AND sharp_mtime_ns = mtime_ns) END)), 0)"
    )
});

fn sharp_valid_sql() -> String {
    SHARP_VALID_SQL.clone()
}

/// Filter-Bedingung (Web `GET /images`): `None`, wenn kein Filter aktiv ist.
fn filter_sql(f: &LibraryFilter) -> Option<Bedingung> {
    let mut teile: Vec<String> = Vec::new();
    let mut params = Vec::new();
    if f.min_rating > 0 {
        teile.push("rating >= ?".into());
        params.push(Value::Integer(i64::from(f.min_rating)));
    }
    if !f.color_labels.is_empty() {
        let farben: Vec<&str> = f
            .color_labels
            .iter()
            .filter(|l| **l != ColorLabelFilter::None)
            .map(|l| l.wire_name())
            .collect();
        let mut oder = Vec::new();
        if !farben.is_empty() {
            oder.push(format!(
                "color_label IN ({})",
                vec!["?"; farben.len()].join(", ")
            ));
            params.extend(farben.iter().map(|s| Value::Text((*s).to_owned())));
        }
        if f.color_labels.contains(&ColorLabelFilter::None) {
            oder.push("color_label IS NULL".into());
        }
        teile.push(oder.join(" OR "));
    }
    let flag = match f.flag {
        FlagFilter::All => None,
        FlagFilter::Pick => Some("pick"),
        FlagFilter::None => Some("none"),
        FlagFilter::Reject => Some("reject"),
    };
    if let Some(flag) = flag {
        teile.push("flag = ?".into());
        params.push(Value::Text(flag.to_owned()));
    }
    // N11: `Unknown` passt nur zu „alle“ (nie „unscharf“, nie „ungeprueft“).
    match f.sharpness {
        SharpnessFilter::All => {}
        SharpnessFilter::Sharp => {
            teile.push(format!("{} AND sharp_verdict = 'sharp'", sharp_valid_sql()));
        }
        SharpnessFilter::Unsharp => {
            teile.push(format!(
                "{} AND sharp_verdict = 'unsharp'",
                sharp_valid_sql()
            ));
        }
        SharpnessFilter::Unchecked => teile.push(format!("NOT {}", sharp_valid_sql())),
    }
    if teile.is_empty() {
        return None;
    }
    Some(Bedingung {
        sql: teile
            .iter()
            .map(|t| format!("({t})"))
            .collect::<Vec<_>>()
            .join(" AND "),
        params,
    })
}

/// ORDER BY laut Spec-Tabelle, immer `id` als letzter Tiebreak.
fn order_sql(sort: ImageSort) -> &'static str {
    match sort {
        ImageSort::CreatedDesc => "sort_time DESC, id",
        ImageSort::CreatedAsc => "sort_time ASC, id",
        ImageSort::RatingDesc => "rating DESC, sort_time DESC, id",
        ImageSort::NameAsc => "name_key ASC, id",
    }
}

fn count(conn: &Connection, b: &Bedingung) -> rusqlite::Result<usize> {
    let sql = format!("SELECT count(*) FROM images WHERE {}", b.sql);
    let n: i64 = conn.query_row(&sql, params_from_iter(&b.params), |r| r.get(0))?;
    Ok(usize::try_from(n).unwrap_or(0))
}

/// Gefilterte, sortierte IDs (SQL ohne Sticky, dann `merge_sticky` gegen
/// `previous`), Anzahl im gefilterten Satz, Anzahl der Quelle. Sticky-IDs,
/// die nicht mehr im Katalog stehen, fallen weg.
pub fn run_query(
    conn: &Connection,
    q: &LibraryQuery,
    previous: &[ImageId],
) -> rusqlite::Result<(Vec<ImageId>, usize, usize)> {
    let Some(mut b) = quelle(conn, q.source)? else {
        return Ok((Vec::new(), 0, 0));
    };
    let source_total = count(conn, &b)?;
    if let Some(f) = filter_sql(&q.filter) {
        b.und(&f.sql, f.params);
    }
    let sql = format!(
        "SELECT id FROM images WHERE {} ORDER BY {}",
        b.sql,
        order_sql(q.filter.sort)
    );
    let mut st = conn.prepare(&sql)?;
    let fresh: Vec<i64> = st
        .query_map(params_from_iter(&b.params), |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let filtered_total = fresh.len();
    if q.sticky.is_empty() {
        return Ok((
            fresh.into_iter().map(ImageId).collect(),
            filtered_total,
            source_total,
        ));
    }
    let sticky = existing(conn, &q.sticky)?;
    let previous: Vec<i64> = previous.iter().map(|i| i.0).collect();
    let ids = merge_sticky(&fresh, &previous, &sticky)
        .into_iter()
        .map(ImageId)
        .collect();
    Ok((ids, filtered_total, source_total))
}

/// Die IDs aus `ids`, die noch in `images` stehen.
fn existing(conn: &Connection, ids: &[ImageId]) -> rusqlite::Result<HashSet<i64>> {
    let mut out = HashSet::new();
    for chunk in ids.chunks(CHUNK) {
        let sql = format!(
            "SELECT id FROM images WHERE id IN ({})",
            vec!["?"; chunk.len()].join(", ")
        );
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params_from_iter(chunk.iter().map(|i| i.0)), |r| r.get(0))?;
        for id in rows {
            out.insert(id?);
        }
    }
    Ok(out)
}

/// Bilder des letzten Imports in der Quelle, die der Filter ausblendet.
fn hidden_last_import(conn: &Connection, q: &LibraryQuery) -> rusqlite::Result<usize> {
    let Some(f) = filter_sql(&q.filter) else {
        return Ok(0);
    };
    let Some(mut b) = quelle(conn, q.source)? else {
        return Ok(0);
    };
    b.und(
        "import_id = (SELECT max(id) FROM imports WHERE added > 0)",
        [],
    );
    // CASE statt NOT: NULL (z. B. `color_label IN (...)` bei NULL) zaehlt
    // als ausgeblendet.
    let sql = format!(
        "SELECT coalesce(sum(CASE WHEN {} THEN 0 ELSE 1 END), 0) FROM images WHERE {}",
        f.sql, b.sql
    );
    let mut params = f.params;
    params.extend(b.params);
    let n: i64 = conn.query_row(&sql, params_from_iter(&params), |r| r.get(0))?;
    Ok(usize::try_from(n).unwrap_or(0))
}

/// `run_query` plus `hidden_last_import`, verpackt mit der Generation (fuer
/// den Lese-Thread ab Task 4).
pub fn query_result(
    conn: &Connection,
    q: &LibraryQuery,
    previous: &[ImageId],
    generation: u64,
) -> rusqlite::Result<QueryResult> {
    let (ids, filtered_total, source_total) = run_query(conn, q, previous)?;
    Ok(QueryResult {
        generation,
        ids,
        filtered_total,
        source_total,
        hidden_last_import: hidden_last_import(conn, q)?,
    })
}

const ROW_SQL: &str = "SELECT i.id, i.folder_id, f.volume_id, v.last_mount_path, f.rel_path,
  i.file_name, i.size, i.mtime_ns, i.format, i.compression, i.width, i.height, i.captured_at,
  i.sort_time, i.make, i.model, i.lens, i.focal_len, i.iso, i.f_number, i.exposure_time,
  i.rating, i.color_label, i.flag, i.missing, i.meta_state, i.hash_state, i.sidecar_state,
  e.edit_hash, i.imported_at,
  i.sharp_verdict, i.sharp_version, i.sharp_size, i.sharp_mtime_ns, i.sharp_sha256, i.content_sha256
FROM images i
JOIN folders f ON f.id = i.folder_id
JOIN volumes v ON v.id = f.volume_id
LEFT JOIN edits e ON e.image_id = i.id
WHERE i.id IN";

fn bad(idx: usize, ty: Type, what: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(idx, ty, format!("unbekannter Wert: {what}").into())
}

fn zustand<T>(r: &Row<'_>, idx: usize, f: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let s: String = r.get(idx)?;
    f(&s).ok_or_else(|| bad(idx, Type::Text, &s))
}

/// Absoluter Ordnerpfad: Einhaengepunkt + `rel_path` ('/'-getrennt).
pub(crate) fn ordner_pfad(mount: &str, rel: &str) -> PathBuf {
    let mut p = PathBuf::from(mount);
    for teil in rel.split('/').filter(|t| !t.is_empty()) {
        p.push(teil);
    }
    p
}

/// Absoluter Pfad: Einhaengepunkt + `rel_path` ('/'-getrennt) + Dateiname.
fn absolut(mount: &str, rel: &str, name: &str) -> PathBuf {
    let mut p = ordner_pfad(mount, rel);
    p.push(name);
    p
}

fn hash32(r: &Row<'_>, idx: usize, what: &str) -> rusqlite::Result<Option<[u8; 32]>> {
    let v: Option<Vec<u8>> = r.get(idx)?;
    match v {
        None => Ok(None),
        Some(v) => Ok(Some(
            <[u8; 32]>::try_from(v.as_slice()).map_err(|_| bad(idx, Type::Blob, what))?,
        )),
    }
}

/// N11: Schaerfe-Zustand aus `sharp_*` ab Spalte `idx` und
/// `content_sha256` (`idx + 5`). Ohne Urteil, Version, Groesse oder mtime
/// gibt es kein Urteil (der Writer schreibt immer alle zusammen).
fn sharp_state(
    r: &Row<'_>,
    idx: usize,
    size: u64,
    mtime_ns: i64,
) -> rusqlite::Result<SharpnessState> {
    let verdict: Option<String> = r.get(idx)?;
    let version: Option<i64> = r.get(idx + 1)?;
    let sharp_size: Option<i64> = r.get(idx + 2)?;
    let sharp_mtime: Option<i64> = r.get(idx + 3)?;
    let sha256 = hash32(r, idx + 4, "sharp_sha256")?;
    let content = hash32(r, idx + 5, "content_sha256")?;
    let rec = match (verdict, version, sharp_size, sharp_mtime) {
        (Some(v), Some(version), Some(s), Some(m)) => Some(SharpnessRecord {
            verdict: SharpnessVerdict::from_wire(&v).ok_or_else(|| bad(idx, Type::Text, &v))?,
            // Ausserhalb von u32 ist nie die aktuelle Version (wie im SQL).
            version: u32::try_from(version).unwrap_or(u32::MAX),
            size: u64::try_from(s).unwrap_or(u64::MAX),
            mtime_ns: m,
            sha256,
        }),
        _ => None,
    };
    Ok(sharpness_state(rec.as_ref(), size, mtime_ns, content))
}

fn image_row(r: &Row<'_>, online: &HashSet<VolumeId>) -> rusqlite::Result<ImageRow> {
    let volume_id = VolumeId(r.get(2)?);
    let mount: String = r.get(3)?;
    let rel: String = r.get(4)?;
    let file_name: String = r.get(5)?;
    let size: i64 = r.get(6)?;
    let size = u64::try_from(size).map_err(|_| bad(6, Type::Integer, "size"))?;
    let mtime_ns: i64 = r.get(7)?;
    let rating: u8 = r.get(21)?;
    let label: Option<String> = r.get(22)?;
    let edit_hash: Option<Vec<u8>> = r.get(28)?;
    let edit_hash = match edit_hash {
        None => None,
        Some(v) => {
            Some(<[u8; 32]>::try_from(v.as_slice()).map_err(|_| bad(28, Type::Blob, "edit_hash"))?)
        }
    };
    Ok(ImageRow {
        id: ImageId(r.get(0)?),
        folder_id: FolderId(r.get(1)?),
        volume_id,
        path: absolut(&mount, &rel, &file_name),
        file_name,
        size,
        mtime_ns,
        format: r.get(8)?,
        compression: r.get(9)?,
        width: r.get(10)?,
        height: r.get(11)?,
        captured_at: r.get(12)?,
        sort_time: r.get(13)?,
        make: r.get(14)?,
        model: r.get(15)?,
        lens: r.get(16)?,
        focal_len: r.get::<_, Option<f64>>(17)?.map(|v| v as f32),
        iso: r.get(18)?,
        f_number: r.get::<_, Option<f64>>(19)?.map(|v| v as f32),
        exposure_time: r.get(20)?,
        meta: ImageMeta {
            rating,
            color_label: label_from_sql(label.as_deref())
                .ok_or_else(|| bad(22, Type::Text, label.as_deref().unwrap_or("")))?,
            flag: zustand(r, 23, flag_from_sql)?,
        },
        missing: r.get(24)?,
        offline: !online.contains(&volume_id),
        meta_state: zustand(r, 25, MetaState::from_sql)?,
        hash_state: zustand(r, 26, HashState::from_sql)?,
        sidecar_state: zustand(r, 27, SidecarState::from_sql)?,
        edit_hash,
        imported_at: r.get(29)?,
        sharpness: sharp_state(r, 30, size, mtime_ns)?,
    })
}

/// Volle Zeilen in der Reihenfolge von `ids` (Statements zu je 500
/// Parametern); unbekannte IDs fallen weg. `offline` = Volume nicht in
/// `online`.
pub fn fetch_rows(
    conn: &Connection,
    ids: &[ImageId],
    online: &HashSet<VolumeId>,
) -> rusqlite::Result<Vec<ImageRow>> {
    let mut by_id: HashMap<ImageId, ImageRow> = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(CHUNK) {
        let sql = format!("{ROW_SQL} ({})", vec!["?"; chunk.len()].join(", "));
        let mut st = conn.prepare_cached(&sql)?;
        let rows = st.query_map(params_from_iter(chunk.iter().map(|i| i.0)), |r| {
            image_row(r, online)
        })?;
        for row in rows {
            let row = row?;
            by_id.insert(row.id, row);
        }
    }
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

/// N11 Schaerfe-Check: von `ids` (Reihenfolge wie gegeben, doppelte und
/// unbekannte fallen weg) die Bilder ohne gueltiges Urteil als Kandidaten,
/// dazu die Zahl der Bilder mit gueltigem Urteil. Statements zu je `CHUNK`
/// Parametern; `offline` = Volume nicht in `online`.
pub fn sharpness_candidates(
    conn: &Connection,
    ids: &[ImageId],
    online: &HashSet<VolumeId>,
) -> rusqlite::Result<(Vec<SharpCandidate>, usize)> {
    let mut seen = HashSet::with_capacity(ids.len());
    let ids: Vec<ImageId> = ids.iter().copied().filter(|i| seen.insert(*i)).collect();
    let mut by_id: HashMap<ImageId, SharpCandidate> = HashMap::new();
    let mut valid = 0;
    for chunk in ids.chunks(CHUNK) {
        let sql = format!(
            "SELECT i.id, v.last_mount_path, f.rel_path, i.file_name, i.size, i.mtime_ns,
               i.content_sha256, i.missing, f.volume_id, {}
             FROM images i
             JOIN folders f ON f.id = i.folder_id
             JOIN volumes v ON v.id = f.volume_id
             WHERE i.id IN ({})",
            sharp_valid_sql(),
            vec!["?"; chunk.len()].join(", ")
        );
        let mut st = conn.prepare_cached(&sql)?;
        let rows = st.query_map(params_from_iter(chunk.iter().map(|i| i.0)), |r| {
            let ok: bool = r.get(9)?;
            if ok {
                return Ok(None);
            }
            let mount: String = r.get(1)?;
            let rel: String = r.get(2)?;
            let name: String = r.get(3)?;
            let size: i64 = r.get(4)?;
            let volume_id = VolumeId(r.get(8)?);
            Ok(Some(SharpCandidate {
                id: ImageId(r.get(0)?),
                path: absolut(&mount, &rel, &name),
                size: u64::try_from(size).map_err(|_| bad(4, Type::Integer, "size"))?,
                mtime_ns: r.get(5)?,
                content_sha256: hash32(r, 6, "content_sha256")?,
                offline: !online.contains(&volume_id),
                missing: r.get(7)?,
            }))
        })?;
        for row in rows {
            match row? {
                Some(c) => {
                    by_id.insert(c.id, c);
                }
                None => valid += 1,
            }
        }
    }
    let items = ids.iter().filter_map(|id| by_id.remove(id)).collect();
    Ok((items, valid))
}

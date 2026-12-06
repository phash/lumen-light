//! Vorschaubild-Cache `thumbs.sqlite` (Spec N6 „Vorschaubild-Cache“, A14,
//! A16, A50, A70): 400er als JPEG-BLOB in einer eigenen Datenbank im
//! Cache-Ordner, 1600er als Dateien `thumbs/ab/cd/<id>-<sig8hex>-1600.jpg`.
//!
//! - Schluessel: `src_sig` = SHA-256(Groesse ‖ mtime_ns), nach fertigem
//!   Inhalts-Hash der Inhalts-Hash (umgeschluesselt, nicht neu erzeugt).
//! - Gueltig, wenn `src_sig`, `edit_hash` und `GEN_VERSION` passen; ein
//!   abweichender `edit_hash` ist nur „veraltet“ (Abzeichen), der alte
//!   Eintrag bleibt angezeigt, bis der neue da ist.
//! - Nur der Katalog (Writer) oeffnet schreibend (`ThumbCache::open`:
//!   defekt → loeschen und neu, fremde `catalog_uuid` → leeren); die
//!   App-Threads `lumen-thumb-io` lesen ueber `ThumbCache::open_reader`
//!   (`query_only`, keine Reparatur).
//!
//! Die Writer-Seite (Signatur eines Bildes, Ziele fuer `rebuild_thumbs`)
//! steht unten (`pub(crate)`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use lumen_raw::ThumbPixels;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::ids::{ImageId, VolumeId};
use crate::query::{LibraryQuery, ordner_pfad};
use crate::volumes::VolumeKind;

/// Erzeuger-Version: bei Aenderung gelten alle Eintraege als veraltet.
pub const GEN_VERSION: u32 = 1;
/// Lange Kante der Raster-/Listen-Vorschau (Web `THUMB_EDGE`).
pub const THUMB_EDGE: u32 = 400;
/// Lange Kante der grossen Vorschau (nur als Datei).
pub const THUMB_PREVIEW_EDGE: u32 = 1600;
/// JPEG-Qualitaet beider Groessen.
pub const JPEG_QUALITY: u8 = 85;

/// Woher ein Vorschaubild stammt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThumbKind {
    /// Eingebettete Kamera-Vorschau (RAW) bzw. das Bild selbst (JPEG/PNG/TIFF).
    Embedded,
    /// Mit Bearbeitung gerendert (Editor oder Hintergrund-Renderer).
    Developed,
    /// Voller RAW-Decode ohne Bearbeitung (keine bzw. zu kleine Vorschau).
    Decoded,
}

impl ThumbKind {
    pub fn as_sql(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::Developed => "developed",
            Self::Decoded => "decoded",
        }
    }

    pub fn from_sql(s: &str) -> Option<Self> {
        match s {
            "embedded" => Some(Self::Embedded),
            "developed" => Some(Self::Developed),
            "decoded" => Some(Self::Decoded),
            _ => None,
        }
    }
}

/// Quellsignatur vor dem Inhalts-Hash: SHA-256 von `size` ‖ `mtime_ns`
/// (je Little Endian).
pub fn src_sig_stat(size: u64, mtime_ns: i64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(size.to_le_bytes());
    h.update(mtime_ns.to_le_bytes());
    h.finalize().into()
}

/// Ein Cache-Eintrag. 400er tragen `jpeg`, 1600er `file` (absolut).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbEntry {
    pub kind: ThumbKind,
    pub src_sig: [u8; 32],
    pub edit_hash: Option<[u8; 32]>,
    pub gen_version: u32,
    pub w: u32,
    pub h: u32,
    pub jpeg: Option<Vec<u8>>,
    pub file: Option<PathBuf>,
}

/// Zustand eines Eintrags gegenueber dem aktuellen Bild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Validity {
    Valid,
    /// Bearbeitung anders: weiter anzeigen, Abzeichen `image-stale-{id}`.
    Stale,
    /// Quelle oder Erzeuger-Version anders: neu erzeugen.
    Outdated,
}

pub fn validity(e: &ThumbEntry, cur_sig: [u8; 32], cur_edit: Option<[u8; 32]>) -> Validity {
    if e.src_sig != cur_sig || e.gen_version != GEN_VERSION {
        Validity::Outdated
    } else if e.edit_hash != cur_edit {
        Validity::Stale
    } else {
        Validity::Valid
    }
}

// ------------------------------------------------------------ Kodieren

/// Zielgroesse wie `lumen_raw::box_downscale`: lange Kante auf `edge`,
/// gerundet; kleinere Bilder unveraendert (nie hochskalieren).
fn target_size(w: u32, h: u32, edge: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= edge {
        return (w, h);
    }
    let scale = f64::from(edge) / f64::from(long);
    let tw = (f64::from(w) * scale).round().max(1.0) as u32;
    let th = (f64::from(h) * scale).round().max(1.0) as u32;
    (tw, th)
}

/// Flaechen-Gewichte einer Achse (wie `lumen_raw::downscale`): Zielpixel i
/// deckt [i*s, (i+1)*s) ab.
fn axis_weights(src: usize, dst: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = src as f64 / dst as f64;
    (0..dst)
        .map(|i| {
            let a = i as f64 * scale;
            let b = ((i + 1) as f64 * scale).min(src as f64);
            let i0 = a.floor() as usize;
            let i1 = (b.ceil() as usize).min(src);
            let w = (i0..i1)
                .map(|j| ((((j + 1) as f64).min(b) - (j as f64).max(a)) / scale) as f32)
                .collect();
            (i0, w)
        })
        .collect()
}

/// Flaechen-Box-Verkleinerung RGBA8 → RGB8 (Alpha faellt weg).
fn box_rgb8(px: &ThumbPixels, tw: u32, th: u32) -> Vec<u8> {
    let (w, h) = (px.w as usize, px.h as usize);
    let (tw, th) = (tw as usize, th as usize);
    let mut out = vec![0u8; tw * th * 3];
    if (tw, th) == (w, h) {
        for (o, i) in out
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(px.rgba.as_chunks::<4>().0)
        {
            o.copy_from_slice(&i[..3]);
        }
        return out;
    }
    let xs = axis_weights(w, tw);
    let ys = axis_weights(h, th);
    let mut row = vec![0f32; tw * 3];
    let mut acc = vec![0f32; tw * 3];
    for (oy, (y0, wy)) in ys.iter().enumerate() {
        acc.iter_mut().for_each(|a| *a = 0.0);
        for (k, &fy) in wy.iter().enumerate() {
            let base = (y0 + k) * w * 4;
            for (ox, (x0, wx)) in xs.iter().enumerate() {
                let (mut r, mut g, mut b) = (0f32, 0f32, 0f32);
                for (j, &fx) in wx.iter().enumerate() {
                    let i = base + (x0 + j) * 4;
                    r += fx * f32::from(px.rgba[i]);
                    g += fx * f32::from(px.rgba[i + 1]);
                    b += fx * f32::from(px.rgba[i + 2]);
                }
                row[ox * 3] = r;
                row[ox * 3 + 1] = g;
                row[ox * 3 + 2] = b;
            }
            for (a, v) in acc.iter_mut().zip(&row) {
                *a += fy * v;
            }
        }
        let dst = &mut out[oy * tw * 3..(oy + 1) * tw * 3];
        for (d, a) in dst.iter_mut().zip(&acc) {
            *d = a.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Box-Verkleinerung auf lange Kante `edge` (nie hochskalieren), JPEG
/// Qualitaet 85 ohne Metadaten. Liefert Masse und JPEG; leeres JPEG, wenn
/// die Pixel unbrauchbar sind (Groesse 0, Puffer zu kurz).
pub fn encode_thumb(px: &ThumbPixels, edge: u32) -> (u32, u32, Vec<u8>) {
    let (tw, th) = target_size(px.w, px.h, edge.max(1));
    if px.w == 0 || px.h == 0 || px.rgba.len() < px.w as usize * px.h as usize * 4 {
        return (tw, th, Vec::new());
    }
    let rgb = box_rgb8(px, tw, th);
    let mut jpeg = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY);
    use image::ImageEncoder;
    if enc
        .write_image(&rgb, tw, th, image::ExtendedColorType::Rgb8)
        .is_err()
    {
        jpeg.clear();
    }
    (tw, th, jpeg)
}

// ------------------------------------------------------------ Datenbank

/// Fehler eines Schreibvorgangs im Cache.
#[derive(Debug, thiserror::Error)]
pub enum ThumbError {
    #[error("Vorschaubild-Cache: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Vorschaubild-Datei: {0}")]
    Io(#[from] std::io::Error),
}

impl ThumbError {
    /// Cache-Datei beschaedigt (dann still loeschen und neu anlegen).
    pub fn is_corrupt(&self) -> bool {
        matches!(self, Self::Sqlite(e) if crate::writer::is_corrupt(e))
    }
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS cache_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS thumbs (
  image_id     INTEGER NOT NULL,
  size_px      INTEGER NOT NULL CHECK (size_px IN (400, 1600)),
  kind         TEXT NOT NULL CHECK (kind IN ('embedded','developed','decoded')),
  src_sig      BLOB NOT NULL,
  edit_hash    BLOB,
  gen_version  INTEGER NOT NULL,
  w INTEGER NOT NULL, h INTEGER NOT NULL,
  jpeg         BLOB,
  file_rel     TEXT,
  bytes        INTEGER NOT NULL,
  created_at   INTEGER NOT NULL,
  last_used_at INTEGER NOT NULL,
  PRIMARY KEY (image_id, size_px)
);";

/// Ordner der 1600er neben der Cache-Datei (`CatalogPaths::thumbs_dir`).
fn files_dir(path: &Path) -> PathBuf {
    path.with_file_name("thumbs")
}

fn blob32(v: Option<Vec<u8>>) -> Option<[u8; 32]> {
    v.and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
}

fn read_entry(
    conn: &Connection,
    dir: &Path,
    id: ImageId,
    size: u32,
) -> rusqlite::Result<Option<ThumbEntry>> {
    conn.prepare_cached(
        "SELECT kind, src_sig, edit_hash, gen_version, w, h, jpeg, file_rel
         FROM thumbs WHERE image_id = ?1 AND size_px = ?2",
    )?
    .query_row(params![id.0, size], |r| {
        let kind: String = r.get(0)?;
        let file: Option<String> = r.get(7)?;
        Ok((
            kind,
            r.get::<_, Vec<u8>>(1)?,
            r.get::<_, Option<Vec<u8>>>(2)?,
            r.get::<_, u32>(3)?,
            r.get::<_, u32>(4)?,
            r.get::<_, u32>(5)?,
            r.get::<_, Option<Vec<u8>>>(6)?,
            file,
        ))
    })
    .optional()
    .map(|o| {
        o.and_then(|(kind, sig, edit, gen_version, w, h, jpeg, file)| {
            Some(ThumbEntry {
                kind: ThumbKind::from_sql(&kind)?,
                src_sig: blob32(Some(sig))?,
                edit_hash: blob32(edit),
                gen_version,
                w,
                h,
                jpeg,
                file: file.map(|f| dir.join(f)),
            })
        })
    })
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Cache-Datei samt WAL/SHM und 1600er-Ordner loeschen.
fn wipe(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
    let _ = std::fs::remove_dir_all(files_dir(path));
}

/// Schreibender Cache (nur auf dem Writer des Katalogs).
pub struct ThumbCache {
    conn: Connection,
    dir: PathBuf,
}

impl ThumbCache {
    /// Oeffnet bzw. legt an. Defekt (Oeffnen/Lesen scheitert) → still
    /// loeschen und neu; andere `catalog_uuid` → leeren (Katalog neu
    /// angelegt). Geht auch das Anlegen nicht (Ordner nicht beschreibbar),
    /// arbeitet der Cache im Speicher.
    pub fn open(path: &Path, catalog_uuid: &str) -> ThumbCache {
        match Self::try_open(path, catalog_uuid) {
            Ok(c) => c,
            Err(_) => {
                wipe(path);
                Self::try_open(path, catalog_uuid).unwrap_or_else(|e| {
                    eprintln!("lumen-catalog: Vorschaubild-Cache nur im Speicher: {e}");
                    Self::in_memory(path)
                })
            }
        }
    }

    /// Beschaedigt im Betrieb: loeschen und neu anlegen.
    pub(crate) fn recreate(path: &Path, catalog_uuid: &str) -> ThumbCache {
        wipe(path);
        Self::open(path, catalog_uuid)
    }

    fn in_memory(path: &Path) -> ThumbCache {
        let conn = Connection::open_in_memory().expect("SQLite im Speicher");
        let _ = conn.execute_batch(SCHEMA);
        ThumbCache {
            conn,
            dir: files_dir(path),
        }
    }

    fn try_open(path: &Path, catalog_uuid: &str) -> Result<ThumbCache, ThumbError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let _mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY;")?;
        conn.execute_batch(SCHEMA)?;
        let uuid: Option<String> = conn
            .query_row(
                "SELECT value FROM cache_meta WHERE key = 'catalog_uuid'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let dir = files_dir(path);
        if uuid.as_deref() != Some(catalog_uuid) {
            if uuid.is_some() {
                conn.execute("DELETE FROM thumbs", [])?;
                let _ = std::fs::remove_dir_all(&dir);
            }
            conn.execute(
                "INSERT OR REPLACE INTO cache_meta (key, value) VALUES ('catalog_uuid', ?1)",
                [catalog_uuid],
            )?;
        }
        conn.execute(
            "INSERT OR REPLACE INTO cache_meta (key, value) VALUES ('gen_version', ?1)",
            [GEN_VERSION.to_string()],
        )?;
        Ok(ThumbCache { conn, dir })
    }

    /// Nur lesend (`lumen-thumb-io`): `query_only`, keine Reparatur, kein
    /// Leeren; eine unbrauchbare Datei ist `Err` und bleibt unveraendert.
    pub fn open_reader(path: &Path) -> rusqlite::Result<ThumbReader> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "query_only", "ON")?;
        conn.query_row("SELECT count(*) FROM cache_meta", [], |r| {
            r.get::<_, i64>(0)
        })?;
        Ok(ThumbReader {
            conn,
            dir: files_dir(path),
        })
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Ordner der 1600er-Dateien.
    pub fn files_dir(&self) -> &Path {
        &self.dir
    }

    pub fn get(&self, id: ImageId, size: u32) -> Option<ThumbEntry> {
        read_entry(&self.conn, &self.dir, id, size).ok().flatten()
    }

    /// 400er speichern (ersetzt den alten Eintrag; `created_at` = jetzt).
    #[allow(clippy::too_many_arguments)]
    pub fn put_400(
        &self,
        id: ImageId,
        kind: ThumbKind,
        src_sig: [u8; 32],
        edit_hash: Option<[u8; 32]>,
        w: u32,
        h: u32,
        jpeg: Vec<u8>,
    ) -> Result<(), ThumbError> {
        let now = crate::writer::now_ms();
        let bytes = i64::try_from(jpeg.len()).unwrap_or(i64::MAX);
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO thumbs (image_id, size_px, kind, src_sig, edit_hash,
                   gen_version, w, h, jpeg, file_rel, bytes, created_at, last_used_at)
                 VALUES (?1, 400, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, ?9, ?10, ?10)",
            )?
            .execute(params![
                id.0,
                kind.as_sql(),
                &src_sig[..],
                edit_hash.as_ref().map(|e| &e[..]),
                GEN_VERSION,
                w,
                h,
                jpeg,
                bytes,
                now
            ])?;
        Ok(())
    }

    /// 1600er als Datei `dir/ab/cd/<id>-<sig8hex>-1600.jpg` (atomar:
    /// Temp-Datei im selben Ordner, dann umbenennen) plus Zeile; eine alte
    /// Datei unter anderem Namen wird danach geloescht. `dir` ist der Ordner
    /// neben der Cache-Datei (`CatalogPaths::thumbs_dir`), gegen den `get`
    /// die Datei aufloest.
    #[allow(clippy::too_many_arguments)]
    pub fn put_1600(
        &self,
        id: ImageId,
        kind: ThumbKind,
        src_sig: [u8; 32],
        edit_hash: Option<[u8; 32]>,
        w: u32,
        h: u32,
        jpeg: &[u8],
        dir: &Path,
    ) -> Result<(), ThumbError> {
        static N: AtomicU32 = AtomicU32::new(0);
        let s = hex(&src_sig);
        let rel = format!("{}/{}/{}-{}-1600.jpg", &s[0..2], &s[2..4], id.0, &s[0..8]);
        let target = dir.join(&rel);
        let parent = target.parent().unwrap_or(dir);
        std::fs::create_dir_all(parent)?;
        let tmp = parent.join(format!(
            ".tmp-{}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            id.0
        ));
        let written = std::fs::write(&tmp, jpeg).and_then(|()| std::fs::rename(&tmp, &target));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        let old: Option<Option<String>> = self
            .conn
            .prepare_cached("SELECT file_rel FROM thumbs WHERE image_id = ?1 AND size_px = 1600")?
            .query_row([id.0], |r| r.get(0))
            .optional()?;
        let now = crate::writer::now_ms();
        let bytes = i64::try_from(jpeg.len()).unwrap_or(i64::MAX);
        self.conn
            .prepare_cached(
                "INSERT OR REPLACE INTO thumbs (image_id, size_px, kind, src_sig, edit_hash,
                   gen_version, w, h, jpeg, file_rel, bytes, created_at, last_used_at)
                 VALUES (?1, 1600, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, ?9, ?10, ?10)",
            )?
            .execute(params![
                id.0,
                kind.as_sql(),
                &src_sig[..],
                edit_hash.as_ref().map(|e| &e[..]),
                GEN_VERSION,
                w,
                h,
                rel,
                bytes,
                now
            ])?;
        if let Some(Some(old)) = old
            && old != rel
        {
            let _ = std::fs::remove_file(self.dir.join(old));
        }
        Ok(())
    }

    /// Inhalts-Hash bekannt (A70): alle Eintraege des Bildes bekommen ihn als
    /// `src_sig`; nichts wird neu erzeugt, `created_at` bleibt.
    pub fn rekey(&self, id: ImageId, content_sha: [u8; 32]) -> Result<(), ThumbError> {
        self.conn
            .prepare_cached("UPDATE thumbs SET src_sig = ?2 WHERE image_id = ?1")?
            .execute(params![id.0, &content_sha[..]])?;
        Ok(())
    }

    /// Wie `rekey`, aber nur Eintraege, die noch zur Signatur `old` gehoeren
    /// (ein Eintrag einer frueheren Dateiversion bleibt veraltet). Liefert
    /// die Zahl umgeschluesselter Eintraege.
    pub(crate) fn rekey_from(
        &self,
        id: ImageId,
        old: [u8; 32],
        content_sha: [u8; 32],
    ) -> Result<usize, ThumbError> {
        Ok(self
            .conn
            .prepare_cached("UPDATE thumbs SET src_sig = ?3 WHERE image_id = ?1 AND src_sig = ?2")?
            .execute(params![id.0, &old[..], &content_sha[..]])?)
    }

    pub fn touch(&self, id: ImageId, size: u32, now: i64) -> Result<(), ThumbError> {
        self.conn
            .prepare_cached(
                "UPDATE thumbs SET last_used_at = ?3 WHERE image_id = ?1 AND size_px = ?2",
            )?
            .execute(params![id.0, size, now])?;
        Ok(())
    }

    /// 1600er nach `last_used_at` (aelteste zuerst) loeschen, bis ihre
    /// Summe hoechstens `max_bytes` ist. Liefert die Zahl geloeschter.
    pub fn evict_1600(&self, max_bytes: u64) -> Result<usize, ThumbError> {
        let max = i64::try_from(max_bytes).unwrap_or(i64::MAX);
        let mut sum: i64 = self.conn.query_row(
            "SELECT coalesce(sum(bytes), 0) FROM thumbs WHERE size_px = 1600",
            [],
            |r| r.get(0),
        )?;
        if sum <= max {
            return Ok(0);
        }
        let rows: Vec<(i64, Option<String>, i64)> = {
            let mut st = self.conn.prepare_cached(
                "SELECT image_id, file_rel, bytes FROM thumbs WHERE size_px = 1600
                 ORDER BY last_used_at, image_id",
            )?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let tx = self.conn.unchecked_transaction()?;
        let mut files = Vec::new();
        let mut n = 0;
        for (id, file, bytes) in rows {
            if sum <= max {
                break;
            }
            tx.prepare_cached("DELETE FROM thumbs WHERE image_id = ?1 AND size_px = 1600")?
                .execute([id])?;
            files.extend(file);
            sum -= bytes;
            n += 1;
        }
        tx.commit()?;
        for f in files {
            let _ = std::fs::remove_file(self.dir.join(f));
        }
        Ok(n)
    }

    /// Eintraege (und 1600er-Dateien) dieser Bilder loeschen.
    pub fn remove(&self, ids: &[ImageId]) -> Result<(), ThumbError> {
        let tx = self.conn.unchecked_transaction()?;
        let mut files = Vec::new();
        for id in ids {
            let f: Option<Option<String>> = tx
                .prepare_cached(
                    "SELECT file_rel FROM thumbs WHERE image_id = ?1 AND size_px = 1600",
                )?
                .query_row([id.0], |r| r.get(0))
                .optional()?;
            files.extend(f.flatten());
            tx.prepare_cached("DELETE FROM thumbs WHERE image_id = ?1")?
                .execute([id.0])?;
        }
        tx.commit()?;
        for f in files {
            let _ = std::fs::remove_file(self.dir.join(f));
        }
        Ok(())
    }
}

/// Lesender Zugriff (`lumen-thumb-io`).
pub struct ThumbReader {
    conn: Connection,
    dir: PathBuf,
}

impl ThumbReader {
    pub fn get(&self, id: ImageId, size: u32) -> Option<ThumbEntry> {
        read_entry(&self.conn, &self.dir, id, size).ok().flatten()
    }
}

// ------------------------------------------------------------ App-Schnittstelle

/// Vom Editor bzw. Hintergrund-Renderer erzeugtes Vorschaubild
/// (`Catalog::store_thumb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedThumb {
    pub kind: ThumbKind,
    /// Aus `CatalogEvent::ThumbWanted` (bzw. die Signatur, die die App beim
    /// Oeffnen kannte).
    pub src_sig: [u8; 32],
    pub edit_hash: Option<[u8; 32]>,
    pub w400: u32,
    pub h400: u32,
    pub jpeg400: Vec<u8>,
    pub jpeg1600: Option<(u32, u32, Vec<u8>)>,
}

/// Bereich fuer „Vorschaubilder neu erzeugen“: Auswahl bzw. aktuelle Quelle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbScope {
    Images(Vec<ImageId>),
    Query(LibraryQuery),
}

// ------------------------------------------------------------ Writer-Seite

/// Ergebnis eines eingebetteten Vorschaubilds (Phase 2 bzw. Pool-Auftrag).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ThumbResult {
    pub id: ImageId,
    /// 400 oder 1600.
    pub edge: u32,
    /// Signatur der Datei beim Lesen (Groesse/mtime laut `stat`).
    pub src_sig: [u8; 32],
    /// Masse und JPEG; `None` = keine eingebettete Vorschau.
    pub image: Option<(u32, u32, Vec<u8>)>,
    /// RAW ohne bzw. mit zu kleiner Vorschau: `decoded`-Auftrag an die App.
    pub want_decoded: bool,
    /// Neu-Erzeugen: ersetzt auch einen gueltigen Eintrag gleicher Art.
    pub force: bool,
}

/// Was der Writer ueber ein Bild fuer Vorschaubilder wissen muss.
#[derive(Clone, Debug)]
pub(crate) struct ImageThumbInfo {
    pub path: PathBuf,
    pub volume: VolumeId,
    pub kind: VolumeKind,
    pub missing: bool,
    pub size: u64,
    pub mtime_ns: i64,
    pub content: Option<[u8; 32]>,
    /// `state_json` und `edit_hash` der Bearbeitung.
    pub edit: Option<(String, [u8; 32])>,
}

impl ImageThumbInfo {
    pub fn stat_sig(&self) -> [u8; 32] {
        src_sig_stat(self.size, self.mtime_ns)
    }

    /// Aktuelle Quellsignatur: Inhalts-Hash, sonst Groesse ‖ mtime.
    pub fn cur_sig(&self) -> [u8; 32] {
        self.content.unwrap_or_else(|| self.stat_sig())
    }

    /// Gehoert `sig` zur aktuellen Dateiversion (vor oder nach dem Hash)?
    pub fn matches(&self, sig: [u8; 32]) -> bool {
        sig == self.stat_sig() || self.content == Some(sig)
    }

    pub fn edit_hash(&self) -> Option<[u8; 32]> {
        self.edit.as_ref().map(|(_, h)| *h)
    }

    /// Wechseldatentraeger/Netz: nie mappen (A43).
    pub fn no_mmap(&self) -> bool {
        !matches!(self.kind, VolumeKind::Fixed)
    }
}

pub(crate) fn image_info(
    conn: &Connection,
    id: ImageId,
) -> rusqlite::Result<Option<ImageThumbInfo>> {
    conn.prepare_cached(
        "SELECT v.last_mount_path, f.rel_path, i.file_name, v.id, v.kind, i.missing, i.size,
                i.mtime_ns, i.content_sha256, e.state_json, e.edit_hash
         FROM images i JOIN folders f ON f.id = i.folder_id JOIN volumes v ON v.id = f.volume_id
         LEFT JOIN edits e ON e.image_id = i.id WHERE i.id = ?1",
    )?
    .query_row([id.0], |r| {
        let mount: String = r.get(0)?;
        let rel: String = r.get(1)?;
        let name: String = r.get(2)?;
        let kind: String = r.get(4)?;
        let mut path = ordner_pfad(&mount, &rel);
        path.push(name);
        let json: Option<String> = r.get(9)?;
        let hash = blob32(r.get(10)?);
        Ok(ImageThumbInfo {
            path,
            volume: VolumeId(r.get(3)?),
            kind: VolumeKind::from_sql(&kind).unwrap_or(VolumeKind::Network),
            missing: r.get(5)?,
            size: u64::try_from(r.get::<_, i64>(6)?).unwrap_or(0),
            mtime_ns: r.get(7)?,
            content: blob32(r.get(8)?),
            edit: json.zip(hash),
        })
    })
    .optional()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zielgroesse_wie_box_downscale() {
        assert_eq!(target_size(6000, 4000, 400), (400, 267));
        assert_eq!(target_size(320, 200, 400), (320, 200));
        assert_eq!(target_size(1, 9000, 400), (1, 400));
    }

    #[test]
    fn box_mittelt_flaechen() {
        // 2x1 schwarz/weiss → 1x1 grau.
        let px = ThumbPixels {
            w: 2,
            h: 1,
            rgba: vec![0, 0, 0, 255, 255, 255, 255, 255],
            from_embedded: false,
        };
        assert_eq!(box_rgb8(&px, 1, 1), vec![128, 128, 128]);
    }
}

//! Vorschaubild-Cache `thumbs.sqlite` (Plan N6 Task 10): Gueltigkeit,
//! Umschluesseln nach dem Hash (A70), Leeren/Ersetzen, Raeumung der 1600er,
//! Entfernen, eingebettete 400er im Import, `decoded`-/`developed`-Auftraege
//! an die App, 1600er bei Bedarf.

mod common;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use common::*;
use lumen_catalog::ImageId;
use lumen_catalog::events::CatalogEvent;
use lumen_catalog::thumbs::{
    GEN_VERSION, RenderedThumb, THUMB_EDGE, THUMB_PREVIEW_EDGE, ThumbCache, ThumbEntry, ThumbKind,
    ThumbReader, Validity, encode_thumb, src_sig_stat, validity,
};
use lumen_catalog::{Catalog, VolumeKind};
use lumen_raw::{
    Claim, DecodeMode, Decoder, DecoderRegistry, ImageDecoder, ImageSink, RawError, RawMeta,
    RawSource, TaskCx, ThumbPixels,
};

// ------------------------------------------------------------ Helfer

fn eintrag(sig: [u8; 32], edit: Option<[u8; 32]>) -> ThumbEntry {
    ThumbEntry {
        kind: ThumbKind::Embedded,
        src_sig: sig,
        edit_hash: edit,
        gen_version: GEN_VERSION,
        w: 400,
        h: 300,
        jpeg: Some(vec![1]),
        file: None,
    }
}

/// `created_at` eines Eintrags direkt aus der Cache-Datei.
fn erzeugt(db: &Path, id: i64, size: u32) -> i64 {
    rusqlite::Connection::open(db)
        .unwrap()
        .query_row(
            "SELECT created_at FROM thumbs WHERE image_id = ?1 AND size_px = ?2",
            rusqlite::params![id, size],
            |r| r.get(0),
        )
        .unwrap()
}

/// Pixel einer Flaeche `w`×`h` (Verlauf).
fn pixel(w: u32, h: u32) -> ThumbPixels {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(&[(x % 256) as u8, (y % 256) as u8, 128, 255]);
        }
    }
    ThumbPixels {
        w,
        h,
        rgba,
        from_embedded: false,
    }
}

fn jpeg_masse(jpeg: &[u8]) -> (u32, u32) {
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .expect("JPEG dekodierbar");
    (img.width(), img.height())
}

fn leser(t: &TempDir) -> ThumbReader {
    ThumbCache::open_reader(&t.paths().thumbs_db()).expect("Cache lesbar")
}

/// Haelt jeden Hash-Job vor dem Hashen an, bis das gelieferte Flag gesetzt
/// ist (hoechstens `WARTEN`). Ohne diese Sperre schluesselt ein schneller
/// Rechner die 400er schon um (A70), bevor der Test die Signatur vor dem
/// Hash prueft.
fn hash_anhalten(cat: &Catalog) -> Arc<AtomicBool> {
    let frei = Arc::new(AtomicBool::new(false));
    let f2 = Arc::clone(&frei);
    cat.__on_hash(Some(Box::new(move |_| {
        let ende = Instant::now() + WARTEN;
        while !f2.load(Ordering::SeqCst) && Instant::now() < ende {
            std::thread::sleep(Duration::from_millis(2));
        }
    })));
    frei
}

/// Wartet, bis fuer alle `ids` ein `ThumbStored` kam.
fn warte_gespeichert(cat: &Catalog, rest: &mut Vec<CatalogEvent>, ids: &[ImageId]) {
    let mut offen: HashSet<ImageId> = ids.iter().copied().collect();
    while !offen.is_empty() {
        let id = warte(cat, rest, |e| match e {
            CatalogEvent::ThumbStored(id) if offen.contains(id) => Some(*id),
            _ => None,
        });
        offen.remove(&id);
    }
}

/// Felder eines `ThumbWanted` fuer `id`.
type Wunsch = (ThumbKind, PathBuf, bool, [u8; 32], bool);

fn warte_wunsch(
    cat: &Catalog,
    rest: &mut Vec<CatalogEvent>,
    id: ImageId,
    ok: impl Fn(&Wunsch) -> bool,
) -> Wunsch {
    warte(cat, rest, |e| match e {
        CatalogEvent::ThumbWanted {
            id: i,
            kind,
            path,
            no_mmap,
            src_sig,
            edit,
        } if *i == id => {
            let w = (*kind, path.clone(), *no_mmap, *src_sig, edit.is_some());
            ok(&w).then_some(w)
        }
        _ => None,
    })
}

/// Groesse und mtime einer Zeile.
fn groesse_mtime(t: &TempDir, id: ImageId) -> (u64, i64) {
    direkt(&t.paths())
        .query_row(
            "SELECT size, mtime_ns FROM images WHERE id = ?1",
            [id.0],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)),
        )
        .unwrap()
}

fn id_von(t: &TempDir, name: &str) -> ImageId {
    ImageId(
        ids_nach_name(&t.paths())
            .into_iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("{name} fehlt"))
            .1,
    )
}

/// Fake-RAW (`IIU\0` = RW2-Kopf) fuer den Decoder ohne Vorschau.
fn fake_raw(laenge: usize) -> Vec<u8> {
    let mut v = b"IIU\0".to_vec();
    v.resize(laenge, 0);
    v
}

/// Fake-RAW-Decoder: zustaendig fuer `IIU\0`, Metadaten fest, kein
/// Pixel-Decode; eingebettete Vorschau = das feste JPEG bzw. keine.
struct OhneVorschau(Option<Vec<u8>>);

impl Decoder for OhneVorschau {
    fn id(&self) -> &str {
        "ohne-vorschau"
    }
    fn probe(&self, head: &[u8], _ext: &str) -> Claim {
        if head.starts_with(b"IIU\0") {
            Claim::Primary
        } else {
            Claim::No
        }
    }
    fn embedded_preview(
        &self,
        _src: &RawSource,
        _min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, RawError> {
        Ok(self.0.clone())
    }
    fn read_meta(&self, _src: &RawSource, _cx: &TaskCx) -> Result<RawMeta, RawError> {
        Ok(RawMeta {
            make: "Fake".to_owned(),
            model: "Ohne Vorschau".to_owned(),
            width: Some(120),
            height: Some(80),
            ..RawMeta::default()
        })
    }
    fn decode(
        &self,
        _src: &RawSource,
        _mode: DecodeMode,
        _cx: &TaskCx,
        _out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        Err(RawError::Unsupported {
            detail: "Fake ohne Decode".to_owned(),
        })
    }
}

fn ohne_vorschau_registry() -> DecoderRegistry {
    fake_registry(None)
}

/// Fake-RAW mit eingebetteter Vorschau `vorschau` (JPEG) bzw. ohne.
fn fake_registry(vorschau: Option<Vec<u8>>) -> DecoderRegistry {
    let mut reg = DecoderRegistry::empty();
    reg.register(Arc::new(OhneVorschau(vorschau)), 0);
    reg.register(Arc::new(ImageDecoder), 0);
    reg
}

/// Korpus-Datei in den Ordner kopieren; `None` (SKIP) ohne Korpus, Panik mit
/// `LUMEN_REQUIRE_FIXTURES=1`.
fn korpus(name: &str, ziel: &Path) -> Option<PathBuf> {
    match lumen_raw::testutil::fixture(name) {
        Some(src) => {
            std::fs::create_dir_all(ziel).unwrap();
            let p = ziel.join(name);
            std::fs::copy(src, &p).unwrap();
            Some(p)
        }
        None => {
            assert!(!lumen_raw::testutil::require_fixtures(), "{name} fehlt");
            None
        }
    }
}

/// Lange Kante der eingebetteten Vorschau fuer `min_edge` (kleinste
/// ausreichende, sonst die groesste).
fn vorschau_kante(p: &Path, min_edge: u32) -> u32 {
    let src = RawSource::open(p).unwrap();
    let v = DecoderRegistry::with_builtin()
        .embedded_preview(&src, min_edge)
        .unwrap()
        .expect("Vorschau");
    v.width.max(v.height)
}

// ------------------------------------------------------------ rein

#[test]
fn gueltigkeit() {
    let sig = src_sig_stat(1000, 42);
    let edit = Some([3u8; 32]);
    assert_eq!(validity(&eintrag(sig, edit), sig, edit), Validity::Valid);
    assert_eq!(validity(&eintrag(sig, None), sig, None), Validity::Valid);
    assert_eq!(
        validity(&eintrag(sig, None), sig, edit),
        Validity::Stale,
        "Edit anders"
    );
    assert_eq!(
        validity(&eintrag(sig, edit), sig, Some([4u8; 32])),
        Validity::Stale
    );
    assert_eq!(
        validity(&eintrag(sig, edit), src_sig_stat(1000, 43), edit),
        Validity::Outdated,
        "Signatur anders"
    );
    let mut alt = eintrag(sig, edit);
    alt.gen_version = GEN_VERSION + 1;
    assert_eq!(validity(&alt, sig, edit), Validity::Outdated, "Version");
    // Signatur: SHA-256(size ‖ mtime_ns), je Little Endian.
    assert_ne!(src_sig_stat(1, 2), src_sig_stat(2, 1));
    assert_eq!(src_sig_stat(7, -3), src_sig_stat(7, -3));
}

#[test]
fn kein_hochskalieren() {
    let (w, h, j) = encode_thumb(&pixel(320, 200), THUMB_EDGE);
    assert_eq!((w, h), (320, 200));
    assert_eq!(jpeg_masse(&j), (320, 200));
    let (w, h, j) = encode_thumb(&pixel(1000, 500), THUMB_EDGE);
    assert_eq!((w, h), (400, 200));
    assert_eq!(jpeg_masse(&j), (400, 200));
    let (w, h, _) = encode_thumb(&pixel(1000, 2000), THUMB_PREVIEW_EDGE);
    assert_eq!((w, h), (800, 1600));
    // Im Import: gradient.jpg (200x100) bleibt 200x100.
    let t = TempDir::new("klein");
    let root = t.0.join("fotos");
    datei(&root.join("klein.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let id = id_von(&t, "klein.jpg");
    warte_gespeichert(&cat, &mut rest, &[id]);
    let e = leser(&t).get(id, 400).expect("400er");
    assert_eq!((e.kind, e.w, e.h), (ThumbKind::Embedded, 200, 100));
    assert_eq!(jpeg_masse(e.jpeg.as_ref().unwrap()), (200, 100));
    ohne_fehler(&rest);
    cat.shutdown();
}

// ------------------------------------------------------------ Cache-Datei

#[test]
fn umschluesseln_nach_hash() {
    let t = TempDir::new("rekey");
    let db = t.paths().thumbs_db();
    let c = ThumbCache::open(&db, "u1");
    let sig = src_sig_stat(1000, 5);
    c.put_400(
        ImageId(1),
        ThumbKind::Embedded,
        sig,
        None,
        10,
        8,
        vec![1, 2, 3],
    )
    .unwrap();
    let vorher = erzeugt(&db, 1, 400);
    std::thread::sleep(std::time::Duration::from_millis(5));
    let sha = [7u8; 32];
    c.rekey(ImageId(1), sha).unwrap();
    let e = c.get(ImageId(1), 400).unwrap();
    assert_eq!(e.src_sig, sha);
    assert_eq!(validity(&e, sha, None), Validity::Valid);
    assert_eq!(
        e.jpeg.as_deref(),
        Some(&[1u8, 2, 3][..]),
        "nicht neu erzeugt"
    );
    assert_eq!(erzeugt(&db, 1, 400), vorher, "created_at gleich");
}

#[test]
fn uuid_wechsel_leert() {
    let t = TempDir::new("uuid");
    let db = t.paths().thumbs_db();
    let dir = t.paths().thumbs_dir();
    let sig = src_sig_stat(1, 1);
    let datei_1600 = {
        let c = ThumbCache::open(&db, "aaaa");
        c.put_400(ImageId(1), ThumbKind::Embedded, sig, None, 4, 4, vec![9])
            .unwrap();
        c.put_1600(ImageId(1), ThumbKind::Embedded, sig, None, 4, 4, &[8], &dir)
            .unwrap();
        c.get(ImageId(1), 1600).unwrap().file.unwrap()
    };
    assert!(datei_1600.is_file());
    {
        // Gleicher Katalog: bleibt.
        let c = ThumbCache::open(&db, "aaaa");
        assert!(c.get(ImageId(1), 400).is_some());
    }
    let c = ThumbCache::open(&db, "bbbb");
    assert!(c.get(ImageId(1), 400).is_none());
    assert!(c.get(ImageId(1), 1600).is_none());
    assert!(!datei_1600.exists(), "1600er-Datei geloescht");
}

#[test]
fn defekte_db_ersetzt() {
    let t = TempDir::new("defekt");
    let db = t.paths().thumbs_db();
    datei(&db, &b"das ist keine Datenbank. ".repeat(200));
    let c = ThumbCache::open(&db, "u1");
    assert!(c.get(ImageId(1), 400).is_none(), "leer");
    c.put_400(
        ImageId(1),
        ThumbKind::Embedded,
        [1; 32],
        None,
        1,
        1,
        vec![1],
    )
    .unwrap();
    assert!(c.get(ImageId(1), 400).is_some());
    drop(c);
    let kopf = std::fs::read(&db).unwrap();
    assert!(kopf.starts_with(b"SQLite format 3\0"), "neu angelegt");
}

#[test]
fn leser_repariert_nicht() {
    let t = TempDir::new("leser");
    let db = t.paths().thumbs_db();
    let muell = b"kein SQLite, bitte nicht anfassen. ".repeat(100);
    datei(&db, &muell);
    assert!(ThumbCache::open_reader(&db).is_err());
    assert_eq!(std::fs::read(&db).unwrap(), muell, "Datei unveraendert");
    // Fehlende Datei: ebenfalls Err, keine neue Datei.
    let fehlt = t.0.join("cache2/thumbs.sqlite");
    assert!(ThumbCache::open_reader(&fehlt).is_err());
    assert!(!fehlt.exists());
}

#[test]
fn raeumung_1600_lru() {
    let t = TempDir::new("lru");
    let db = t.paths().thumbs_db();
    let dir = t.paths().thumbs_dir();
    let c = ThumbCache::open(&db, "u1");
    let mut dateien = Vec::new();
    for (i, zeit) in [(1, 10), (2, 40), (3, 20), (4, 30)] {
        let sig = src_sig_stat(i as u64, 0);
        c.put_1600(
            ImageId(i),
            ThumbKind::Embedded,
            sig,
            None,
            100,
            50,
            &vec![0u8; 1000],
            &dir,
        )
        .unwrap();
        c.touch(ImageId(i), 1600, zeit).unwrap();
        dateien.push(c.get(ImageId(i), 1600).unwrap().file.unwrap());
    }
    assert_eq!(c.evict_1600(10_000).unwrap(), 0, "unter der Grenze");
    // 4000 Bytes > 2500: zuerst 1 (t=10), dann 3 (t=20).
    assert_eq!(c.evict_1600(2500).unwrap(), 2);
    assert!(c.get(ImageId(1), 1600).is_none());
    assert!(c.get(ImageId(3), 1600).is_none());
    assert!(c.get(ImageId(2), 1600).is_some());
    assert!(c.get(ImageId(4), 1600).is_some());
    assert!(!dateien[0].exists() && !dateien[2].exists(), "Dateien weg");
    assert!(dateien[1].is_file() && dateien[3].is_file());
}

#[test]
fn entfernen_loescht_eintraege() {
    // Cache allein.
    let t = TempDir::new("entfernen");
    {
        let db = t.paths().thumbs_db();
        let c = ThumbCache::open(&db, "u1");
        let sig = src_sig_stat(5, 5);
        c.put_400(ImageId(5), ThumbKind::Embedded, sig, None, 1, 1, vec![1])
            .unwrap();
        c.put_1600(
            ImageId(5),
            ThumbKind::Embedded,
            sig,
            None,
            1,
            1,
            &[2],
            &t.paths().thumbs_dir(),
        )
        .unwrap();
        let f = c.get(ImageId(5), 1600).unwrap().file.unwrap();
        c.remove(&[ImageId(5)]).unwrap();
        assert!(c.get(ImageId(5), 400).is_none());
        assert!(c.get(ImageId(5), 1600).is_none());
        assert!(!f.exists());
    }
    let _ = std::fs::remove_dir_all(t.paths().cache_dir);
    // Katalog: Entfernen aus dem Katalog nimmt die Eintraege mit.
    let root = t.0.join("fotos");
    datei(&root.join("a.jpg"), &jpeg());
    datei(&root.join("b.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let (a, b) = (id_von(&t, "a.jpg"), id_von(&t, "b.jpg"));
    warte_gespeichert(&cat, &mut rest, &[a, b]);
    cat.remove_images(vec![a], 1);
    cat.__writer_barrier();
    let l = leser(&t);
    assert!(l.get(a, 400).is_none(), "a entfernt");
    assert!(l.get(b, 400).is_some(), "b bleibt");
    ohne_fehler(&rest);
    cat.shutdown();
}

// ------------------------------------------------------------ Import

#[test]
fn import_erzeugt_400er() {
    let t = TempDir::new("import400");
    let root = t.0.join("fotos");
    let namen = ["Nikon_D7100.NEF", "Canon_EOS_R.CR3", "Fujifilm_X-Pro1.RAF"];
    let raws: Vec<PathBuf> = namen.iter().filter_map(|n| korpus(n, &root)).collect();
    datei(&root.join("bild.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let frei = hash_anhalten(&cat);
    let job = cat.import_folder(root.clone());
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.failed, 0, "{:?}", s.errors);
    let mut ids: Vec<ImageId> = raws
        .iter()
        .map(|p| id_von(&t, p.file_name().unwrap().to_str().unwrap()))
        .collect();
    ids.push(id_von(&t, "bild.jpg"));
    warte_gespeichert(&cat, &mut rest, &ids);
    let l = leser(&t);
    let mut geprueft = 0;
    for (p, id) in raws.iter().zip(&ids) {
        let e = l.get(*id, 400).expect("400er");
        assert_eq!(e.kind, ThumbKind::Embedded, "{p:?}");
        let lang = e.w.max(e.h);
        assert!(lang > 0 && lang <= THUMB_EDGE, "{p:?}: {}x{}", e.w, e.h);
        assert_eq!(lang, vorschau_kante(p, THUMB_EDGE).min(THUMB_EDGE), "{p:?}");
        let jpeg = e.jpeg.as_ref().unwrap();
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));
        assert_eq!(jpeg_masse(jpeg), (e.w, e.h), "{p:?}");
        let (size, mtime) = groesse_mtime(&t, *id);
        assert_eq!(
            e.src_sig,
            src_sig_stat(size, mtime),
            "Signatur vor dem Hash"
        );
        assert_eq!(e.edit_hash, None);
        geprueft += 1;
    }
    frei.store(true, Ordering::SeqCst);
    if lumen_raw::testutil::require_fixtures() {
        assert_eq!(geprueft, namen.len());
    }
    eprintln!("import_erzeugt_400er: {geprueft} RAW geprueft");
    let j = l.get(*ids.last().unwrap(), 400).expect("JPEG-400er");
    assert_eq!(j.kind, ThumbKind::Embedded);
    // Kein Wunsch an die App fuer Bilder mit ausreichender Vorschau.
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, CatalogEvent::ThumbWanted { .. })),
        "{rest:?}"
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn orientierung_angewandt() {
    let t = TempDir::new("hochformat");
    let root = t.0.join("fotos");
    let Some(p) = korpus("Nikon_1_S2_portrait.NEF", &root) else {
        return;
    };
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let id = id_von(&t, "Nikon_1_S2_portrait.NEF");
    warte_gespeichert(&cat, &mut rest, &[id]);
    let e = leser(&t).get(id, 400).expect("400er");
    assert!(e.h > e.w, "Hochformat: {}x{}", e.w, e.h);
    assert_eq!(jpeg_masse(e.jpeg.as_ref().unwrap()), (e.w, e.h));
    eprintln!("orientierung_angewandt: {} geprueft (1 Datei)", p.display());
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn ohne_vorschau_decoded_auftrag() {
    let t = TempDir::new("ohnevorschau");
    let root = t.0.join("fotos");
    datei(&root.join("a.rw2"), &fake_raw(512));
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__set_decoders(ohne_vorschau_registry());
    let job = cat.import_folder(root.clone());
    let (_, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(s.failed, 0, "{:?}", s.errors);
    let id = id_von(&t, "a.rw2");
    let (size, mtime) = groesse_mtime(&t, id);
    let (kind, path, no_mmap, sig, edit) = warte_wunsch(&cat, &mut rest, id, |_| true);
    assert_eq!(kind, ThumbKind::Decoded);
    assert_eq!(path, kanonisch(&root).join("a.rw2"));
    assert!(!no_mmap, "festes Laufwerk wird gemappt");
    assert_eq!(sig, src_sig_stat(size, mtime));
    assert!(!edit);
    assert!(
        leser(&t).get(id, 400).is_none(),
        "kein Eintrag ohne Vorschau"
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn thumb_wanted_no_mmap_fuer_wechseldatentraeger() {
    let t = TempDir::new("nommap");
    let stick = t.0.join("stick");
    datei(&stick.join("DCIM/a.rw2"), &fake_raw(512));
    let (cat, _fake, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &stick, VolumeKind::Removable)],
    );
    cat.__set_decoders(ohne_vorschau_registry());
    let job = cat.import_folder(stick.join("DCIM"));
    job_ende(&cat, &mut rest, job);
    let id = id_von(&t, "a.rw2");
    let (kind, _, no_mmap, _, _) = warte_wunsch(&cat, &mut rest, id, |_| true);
    assert_eq!(kind, ThumbKind::Decoded);
    assert!(no_mmap, "Wechseldatentraeger: open_read");
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn store_thumb_veraltete_signatur_verworfen() {
    // Wechseldatentraeger: kein automatischer Hash, die Signatur bleibt
    // Groesse ‖ mtime (sonst traegt der neue Auftrag den Inhalts-Hash).
    let t = TempDir::new("veraltet");
    let root = t.0.join("stick");
    let f = root.join("a.rw2");
    datei(&f, &fake_raw(512));
    let (cat, _fake, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &root, VolumeKind::Removable)],
    );
    cat.__set_decoders(ohne_vorschau_registry());
    let job = cat.import_folder(root.clone());
    job_ende(&cat, &mut rest, job);
    let id = id_von(&t, "a.rw2");
    let (_, _, _, alt, _) = warte_wunsch(&cat, &mut rest, id, |_| true);

    // Datei aendert sich; der Katalog erfaehrt es (Neu-Einlesen).
    datei(&f, &fake_raw(1024));
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let (size, mtime) = groesse_mtime(&t, id);
    let neu = src_sig_stat(size, mtime);
    assert_ne!(neu, alt);
    warte_wunsch(&cat, &mut rest, id, |w| w.3 == neu);
    rest.clear();

    let (w, h, jpeg) = encode_thumb(&pixel(120, 80), THUMB_EDGE);
    let gerendert = |sig| RenderedThumb {
        kind: ThumbKind::Decoded,
        src_sig: sig,
        edit_hash: None,
        w400: w,
        h400: h,
        jpeg400: jpeg.clone(),
        jpeg1600: None,
    };
    cat.store_thumb(id, gerendert(alt));
    let (kind, _, _, sig, _) = warte_wunsch(&cat, &mut rest, id, |_| true);
    assert_eq!((kind, sig), (ThumbKind::Decoded, neu), "neuer Auftrag");
    assert!(leser(&t).get(id, 400).is_none(), "veraltet verworfen");
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, CatalogEvent::ThumbStored(i) if *i == id))
    );

    // Gegenprobe: passende Signatur wird gespeichert.
    cat.store_thumb(id, gerendert(neu));
    warte_gespeichert(&cat, &mut rest, &[id]);
    let e = leser(&t).get(id, 400).expect("gespeichert");
    assert_eq!(
        (e.kind, e.src_sig, e.w, e.h),
        (ThumbKind::Decoded, neu, w, h)
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn bild_1600_bei_bedarf() {
    let t = TempDir::new("b1600");
    let root = t.0.join("fotos");
    let raws: Vec<PathBuf> = ["Nikon_D7100.NEF", "Canon_EOS_R.CR3"]
        .iter()
        .filter_map(|n| korpus(n, &root))
        .collect();
    datei(&root.join("klein.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let mut faelle: Vec<(ImageId, u32)> = raws
        .iter()
        .map(|p| {
            let id = id_von(&t, p.file_name().unwrap().to_str().unwrap());
            // Kleinste Vorschau >= 1600, sonst die groesste.
            (
                id,
                vorschau_kante(p, THUMB_PREVIEW_EDGE).min(THUMB_PREVIEW_EDGE),
            )
        })
        .collect();
    faelle.push((id_von(&t, "klein.jpg"), 200));
    let ids: Vec<ImageId> = faelle.iter().map(|f| f.0).collect();
    warte_gespeichert(&cat, &mut rest, &ids);
    let l = leser(&t);
    for (id, _) in &faelle {
        assert!(l.get(*id, 1600).is_none(), "nicht beim Import");
    }
    for (id, _) in &faelle {
        cat.want_1600(*id);
    }
    warte_gespeichert(&cat, &mut rest, &ids);
    for (id, lang) in &faelle {
        let e = l.get(*id, 1600).expect("1600er");
        let f = e.file.as_ref().expect("Datei");
        assert!(f.is_file(), "{f:?}");
        assert!(e.jpeg.is_none(), "1600er nur als Datei");
        assert_eq!(e.w.max(e.h), *lang, "{id:?}");
        let jpeg = std::fs::read(f).unwrap();
        assert_eq!(jpeg_masse(&jpeg), (e.w, e.h));
        let name = f.file_name().unwrap().to_str().unwrap();
        assert!(
            name.starts_with(&format!("{}-", id.0)) && name.ends_with("-1600.jpg"),
            "{name}"
        );
    }
    eprintln!("bild_1600_bei_bedarf: {} RAW geprueft", raws.len());
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn hash_fertig_schluesselt_um_ohne_neu() {
    // Hash-Job (festes Laufwerk).
    let t = TempDir::new("hashrekey");
    let root = t.0.join("fotos");
    datei(&root.join("a.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    // Hash erst nach der Pruefung des 400ers freigeben.
    let frei = hash_anhalten(&cat);
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let id = id_von(&t, "a.jpg");
    warte_gespeichert(&cat, &mut rest, &[id]);
    let db = t.paths().thumbs_db();
    let (size, mtime) = groesse_mtime(&t, id);
    let e = leser(&t).get(id, 400).unwrap();
    assert_eq!(e.src_sig, src_sig_stat(size, mtime), "vor dem Hash");
    let vorher = erzeugt(&db, id.0, 400);
    frei.store(true, std::sync::atomic::Ordering::SeqCst);
    let paths = t.paths();
    warte_db(&cat, &mut rest, || {
        wert::<String>(&paths, "SELECT hash_state FROM images") == "done"
    });
    cat.__writer_barrier();
    rest.extend(cat.poll());
    let sha: Vec<u8> = wert(&paths, "SELECT content_sha256 FROM images");
    let e = leser(&t).get(id, 400).unwrap();
    assert_eq!(e.src_sig.to_vec(), sha, "umgeschluesselt");
    assert_eq!(erzeugt(&db, id.0, 400), vorher, "nicht neu erzeugt");
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, CatalogEvent::ThumbStored(i) if *i == id)),
        "kein ThumbStored"
    );
    ohne_fehler(&rest);
    cat.shutdown();

    // take_fingerprint (Wechseldatentraeger: kein automatischer Hash).
    let t = TempDir::new("fprekey");
    let stick = t.0.join("stick");
    let f = stick.join("DCIM/a.jpg");
    datei(&f, &jpeg());
    let (cat, _fake, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &stick, VolumeKind::Removable)],
    );
    let job = cat.import_folder(stick.join("DCIM"));
    job_ende(&cat, &mut rest, job);
    let id = id_von(&t, "a.jpg");
    warte_gespeichert(&cat, &mut rest, &[id]);
    let db = t.paths().thumbs_db();
    let vorher = erzeugt(&db, id.0, 400);
    let (size, mtime) = groesse_mtime(&t, id);
    let sha = lumen_raw::hash::sha256_file(&f, &TaskCx::default()).unwrap();
    cat.take_fingerprint(id, size, mtime, sha);
    cat.__writer_barrier();
    rest.extend(cat.poll());
    let e = leser(&t).get(id, 400).unwrap();
    assert_eq!(e.src_sig, sha, "umgeschluesselt");
    assert_eq!(erzeugt(&db, id.0, 400), vorher);
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, CatalogEvent::ThumbStored(i) if *i == id))
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn neu_erzeugen_und_entwickelt() {
    // Zusatz zur Planliste: `rebuild_thumbs` (eingebettet im Pool, Bilder mit
    // Bearbeitung als `Developed`-Auftrag) und `store_thumb` mit 1600er.
    // Wechseldatentraeger: kein Hash dazwischen, die Signatur bleibt fest.
    let t = TempDir::new("rebuild");
    let root = t.0.join("stick");
    datei(&root.join("a.jpg"), &jpeg());
    datei(&root.join("b.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &root, VolumeKind::Removable)],
    );
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let (a, b) = (id_von(&t, "a.jpg"), id_von(&t, "b.jpg"));
    warte_gespeichert(&cat, &mut rest, &[a, b]);
    cat.upsert_edit(b, &stand(0.5), jetzt_ms(), None, 1);
    let hash = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::EditStored { id, edit_hash, .. } if *id == b => Some(*edit_hash),
        _ => None,
    });
    rest.clear();

    let job = cat.rebuild_thumbs(lumen_catalog::ThumbScope::Images(vec![a, b]));
    let (kind, s) = job_ende(&cat, &mut rest, job);
    assert_eq!(kind, lumen_catalog::JobKind::Thumbs);
    assert!(!s.cancelled);
    warte_gespeichert(&cat, &mut rest, &[a]);
    let (k, _, _, sig, edit) = warte_wunsch(&cat, &mut rest, b, |_| true);
    assert_eq!(k, ThumbKind::Developed);
    assert!(edit, "Stand dabei");
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, CatalogEvent::ThumbStored(i) if *i == b)),
        "b nicht eingebettet neu"
    );

    // Entwickeltes Vorschaubild mit 1600er speichern.
    let (w, h, j400) = encode_thumb(&pixel(400, 200), THUMB_EDGE);
    let (w2, h2, j1600) = encode_thumb(&pixel(1600, 800), THUMB_PREVIEW_EDGE);
    cat.store_thumb(
        b,
        RenderedThumb {
            kind: ThumbKind::Developed,
            src_sig: sig,
            edit_hash: Some(hash),
            w400: w,
            h400: h,
            jpeg400: j400,
            jpeg1600: Some((w2, h2, j1600)),
        },
    );
    warte_gespeichert(&cat, &mut rest, &[b]);
    let l = leser(&t);
    let e = l.get(b, 400).unwrap();
    assert_eq!(e.kind, ThumbKind::Developed);
    assert_eq!(validity(&e, sig, Some(hash)), Validity::Valid);
    assert!(l.get(b, 1600).unwrap().file.unwrap().is_file());
    // Gueltiger 1600er: kein neuer Auftrag, nur `ThumbStored`.
    rest.clear();
    cat.want_1600(b);
    warte_gespeichert(&cat, &mut rest, &[b]);
    cat.__writer_barrier();
    rest.extend(cat.poll());
    assert!(
        !rest
            .iter()
            .any(|e| matches!(e, CatalogEvent::ThumbWanted { .. })),
        "{rest:?}"
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

/// Entwickelter Render fuer `id` (400er aus `pixel(w, h)`).
fn entwickelt(
    kind: ThumbKind,
    sig: [u8; 32],
    hash: Option<[u8; 32]>,
    w: u32,
    h: u32,
) -> RenderedThumb {
    let (w, h, jpeg) = encode_thumb(&pixel(w, h), THUMB_EDGE);
    RenderedThumb {
        kind,
        src_sig: sig,
        edit_hash: hash,
        w400: w,
        h400: h,
        jpeg400: jpeg,
        jpeg1600: None,
    }
}

#[test]
fn spaeter_render_ersetzt_entwickelt_nicht() {
    // Review Task 10: ein spaeter `Decoded`-Render bzw. ein Render mit
    // aelterem `edit_hash` ersetzt kein gueltiges entwickeltes Vorschaubild.
    // Wechseldatentraeger: kein Hash dazwischen, die Signatur bleibt fest.
    let t = TempDir::new("spaet");
    let root = t.0.join("stick");
    datei(&root.join("a.jpg"), &jpeg());
    datei(&root.join("b.jpg"), &jpeg());
    let (cat, _fake, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &root, VolumeKind::Removable)],
    );
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let (a, b) = (id_von(&t, "a.jpg"), id_von(&t, "b.jpg"));
    warte_gespeichert(&cat, &mut rest, &[a, b]);
    let sig_b = {
        let (s, m) = groesse_mtime(&t, b);
        src_sig_stat(s, m)
    };
    cat.upsert_edit(b, &stand(0.5), jetzt_ms(), None, 1);
    let h1 = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::EditStored { id, edit_hash, .. } if *id == b => Some(*edit_hash),
        _ => None,
    });
    cat.store_thumb(
        b,
        entwickelt(ThumbKind::Developed, sig_b, Some(h1), 400, 200),
    );
    warte_gespeichert(&cat, &mut rest, &[b]);
    let l = leser(&t);
    let vorher = l.get(b, 400).unwrap();
    assert_eq!(vorher.kind, ThumbKind::Developed);

    // Spaeter `Decoded`-Render (ohne Bearbeitung) kommt danach an.
    rest.clear();
    cat.store_thumb(b, entwickelt(ThumbKind::Decoded, sig_b, None, 300, 300));
    cat.__writer_barrier();
    rest.extend(cat.poll());
    assert_eq!(l.get(b, 400).unwrap(), vorher, "entwickelt bleibt");
    assert!(
        !rest.iter().any(|e| matches!(
            e,
            CatalogEvent::ThumbStored(i) | CatalogEvent::ThumbWanted { id: i, .. } if *i == b
        )),
        "{rest:?}"
    );

    // Neuere Bearbeitung, ihr Render zuerst, der aeltere danach.
    cat.upsert_edit(b, &stand(0.8), jetzt_ms(), Some(1), 2);
    let h2 = warte(&cat, &mut rest, |e| match e {
        CatalogEvent::EditStored { id, edit_hash, .. } if *id == b => Some(*edit_hash),
        _ => None,
    });
    assert_ne!(h1, h2);
    cat.store_thumb(
        b,
        entwickelt(ThumbKind::Developed, sig_b, Some(h2), 400, 100),
    );
    warte_gespeichert(&cat, &mut rest, &[b]);
    let neu = l.get(b, 400).unwrap();
    assert_eq!(neu.edit_hash, Some(h2));
    rest.clear();
    cat.store_thumb(
        b,
        entwickelt(ThumbKind::Developed, sig_b, Some(h1), 400, 200),
    );
    cat.__writer_barrier();
    rest.extend(cat.poll());
    assert_eq!(l.get(b, 400).unwrap(), neu, "aelterer Render verworfen");
    assert!(
        !rest.iter().any(|e| matches!(
            e,
            CatalogEvent::ThumbStored(i) | CatalogEvent::ThumbWanted { id: i, .. } if *i == b
        )),
        "neuerer gueltig: kein neuer Auftrag {rest:?}"
    );

    // Nur ein veralteter Render, kein gueltiges entwickeltes: verworfen und
    // neu beauftragt.
    cat.upsert_edit(b, &stand(1.1), jetzt_ms(), Some(2), 3);
    warte(&cat, &mut rest, |e| match e {
        CatalogEvent::EditStored { id, .. } if *id == b => Some(()),
        _ => None,
    });
    rest.clear();
    cat.store_thumb(
        b,
        entwickelt(ThumbKind::Developed, sig_b, Some(h2), 400, 50),
    );
    let (k, _, _, _, edit) = warte_wunsch(&cat, &mut rest, b, |_| true);
    assert_eq!(k, ThumbKind::Developed);
    assert!(edit);
    assert_eq!(l.get(b, 400).unwrap(), neu, "nicht ueberschrieben");

    // Ohne Bearbeitung: ein gueltiges entwickeltes (edit_hash None) bleibt.
    let sig_a = {
        let (s, m) = groesse_mtime(&t, a);
        src_sig_stat(s, m)
    };
    cat.store_thumb(a, entwickelt(ThumbKind::Developed, sig_a, None, 400, 200));
    warte_gespeichert(&cat, &mut rest, &[a]);
    let ea = l.get(a, 400).unwrap();
    assert_eq!(ea.kind, ThumbKind::Developed);
    cat.store_thumb(a, entwickelt(ThumbKind::Decoded, sig_a, None, 300, 300));
    cat.__writer_barrier();
    rest.extend(cat.poll());
    assert_eq!(
        l.get(a, 400).unwrap(),
        ea,
        "entwickelt bleibt ohne Bearbeitung"
    );
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn bild_1600_ohne_vorschau_decoded_auftrag() {
    // Review Task 10: RAW ohne Vorschau → `want_1600` antwortet mit
    // `ThumbWanted { Decoded }` statt mit nichts.
    let t = TempDir::new("b1600ohne");
    let root = t.0.join("fotos");
    datei(&root.join("a.rw2"), &fake_raw(512));
    let (cat, _fake, mut rest) = katalog(&t, Vec::new());
    cat.__set_decoders(ohne_vorschau_registry());
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let id = id_von(&t, "a.rw2");
    warte_wunsch(&cat, &mut rest, id, |w| w.0 == ThumbKind::Decoded);
    cat.__writer_barrier();
    rest.clear();
    cat.want_1600(id);
    let (k, _, _, _, edit) = warte_wunsch(&cat, &mut rest, id, |_| true);
    assert_eq!(k, ThumbKind::Decoded);
    assert!(!edit);
    assert!(leser(&t).get(id, 1600).is_none());
    ohne_fehler(&rest);
    cat.shutdown();
}

#[test]
fn bild_1600_vorschau_unter_400_decoded_auftrag() {
    // Review Task 10: Vorschau kleiner als 400 → kein 1600er kleiner als der
    // 400er, sondern `ThumbWanted { Decoded }`; ist der 400er schon
    // `Decoded`, geht der Auftrag direkt an die App.
    let t = TempDir::new("b1600klein");
    let root = t.0.join("stick");
    datei(&root.join("a.rw2"), &fake_raw(512));
    let (cat, _fake, mut rest) = katalog(
        &t,
        vec![volume("uuid:stick:/", &root, VolumeKind::Removable)],
    );
    let (_, _, klein) = encode_thumb(&pixel(160, 120), THUMB_EDGE);
    cat.__set_decoders(fake_registry(Some(klein)));
    let job = cat.import_folder(root);
    job_ende(&cat, &mut rest, job);
    let id = id_von(&t, "a.rw2");
    warte_gespeichert(&cat, &mut rest, &[id]);
    let (_, _, _, sig, _) = warte_wunsch(&cat, &mut rest, id, |w| w.0 == ThumbKind::Decoded);
    let l = leser(&t);
    let e = l.get(id, 400).unwrap();
    assert_eq!((e.kind, e.w, e.h), (ThumbKind::Embedded, 160, 120));
    cat.__writer_barrier();
    rest.clear();

    cat.want_1600(id);
    let (k, _, _, _, _) = warte_wunsch(&cat, &mut rest, id, |_| true);
    assert_eq!(k, ThumbKind::Decoded);
    cat.__writer_barrier();
    rest.extend(cat.poll());
    assert!(l.get(id, 1600).is_none(), "kein 1600er unter dem 400er");

    // 400er jetzt `Decoded`: `want_1600` beauftragt direkt.
    cat.store_thumb(id, entwickelt(ThumbKind::Decoded, sig, None, 400, 300));
    warte_gespeichert(&cat, &mut rest, &[id]);
    assert_eq!(l.get(id, 400).unwrap().kind, ThumbKind::Decoded);
    rest.clear();
    cat.want_1600(id);
    let (k, _, _, _, _) = warte_wunsch(&cat, &mut rest, id, |_| true);
    assert_eq!(k, ThumbKind::Decoded);
    cat.__writer_barrier();
    rest.extend(cat.poll());
    assert!(l.get(id, 1600).is_none());
    ohne_fehler(&rest);
    cat.shutdown();
}

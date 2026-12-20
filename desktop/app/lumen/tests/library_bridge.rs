//! App-Fundament der Bibliothek (Plan N6 Task 12), reine Logik ohne
//! Fenster: Zeilen-Cache mit Feld-Sequenzen (Web `metaSync.ts:75-161`),
//! Textur-LRU nach Byte-Budget (A50), `lumen-thumb-io` mit 1600er ab 480
//! Geraetepixeln (Builder-Ruling 13), 1600er-Auftraege und Raeumung,
//! physische Kerne aus der Topologie (A68).

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::TempDir;
use common::fake_catalog::{Call, FakeCatalog};
use lumen::catalog_bridge::physical_cores;
use lumen::catalog_bridge::row_cache::{ROW_CACHE_CAP, RowCache};
use lumen::catalog_bridge::textures::{
    TEX_BUDGET, TEX_BUDGET_MAX, TextureLru, UPLOADS_PER_FRAME, budget_for,
};
use lumen::catalog_bridge::thumb_io::{THREADS, ThumbIo, ThumbLoaded, wants_1600};
use lumen::library::state::LibraryState;
use lumen::settings::Settings;
use lumen_catalog::db::OpenInfo;
use lumen_catalog::schema::{HashState, ImageRow, MetaState, SidecarState};
use lumen_catalog::thumbs::encode_thumb;
use lumen_catalog::{CatalogEvent, FolderId, ImageId, ThumbCache, ThumbKind, VolumeId};
use lumen_core::library::meta::{ColorLabel, ImageFlag, ImageMeta, ImageMetaPatch};
use lumen_core::library::sharpness::SharpnessState;
use lumen_raw::ThumbPixels;

const MIB: u64 = 1024 * 1024;

fn zeile(id: i64, meta: ImageMeta) -> ImageRow {
    ImageRow {
        id: ImageId(id),
        folder_id: FolderId(1),
        volume_id: VolumeId(1),
        path: PathBuf::from(format!("/fotos/b{id}.jpg")),
        file_name: format!("b{id}.jpg"),
        size: 1000,
        mtime_ns: 1,
        format: Some("jpeg".into()),
        compression: None,
        width: Some(400),
        height: Some(300),
        captured_at: None,
        sort_time: id,
        make: None,
        model: None,
        lens: None,
        focal_len: None,
        iso: None,
        f_number: None,
        exposure_time: None,
        meta,
        missing: false,
        offline: false,
        meta_state: MetaState::Done,
        hash_state: HashState::Done,
        sidecar_state: SidecarState::None,
        edit_hash: None,
        imported_at: 0,
        sharpness: SharpnessState::Unchecked,
    }
}

fn meta(rating: u8, label: Option<ColorLabel>, flag: ImageFlag) -> ImageMeta {
    ImageMeta {
        rating,
        color_label: label,
        flag,
    }
}

fn rating(r: u8) -> ImageMetaPatch {
    ImageMetaPatch {
        rating: Some(r),
        ..Default::default()
    }
}

fn label(l: Option<ColorLabel>) -> ImageMetaPatch {
    ImageMetaPatch {
        color_label: Some(l),
        ..Default::default()
    }
}

fn gezeigt(c: &RowCache, id: i64) -> ImageMeta {
    c.peek(ImageId(id)).expect("Zeile im Cache").meta
}

// ----- Zeilen-Cache -----

#[test]
fn optimistisch_dann_bestaetigt() {
    let mut c = RowCache::new();
    c.insert_page(vec![zeile(1, ImageMeta::default())]);
    c.apply_optimistic(&[ImageId(1)], rating(4), 1);
    assert_eq!(gezeigt(&c, 1).rating, 4, "sofort sichtbar");
    c.confirm(1);
    assert_eq!(gezeigt(&c, 1).rating, 4);
    // Eine frische Seite mit dem bestaetigten Wert aendert nichts.
    c.reconcile_page(vec![zeile(1, meta(4, None, ImageFlag::None))]);
    assert_eq!(gezeigt(&c, 1).rating, 4);
}

#[test]
fn fehler_rollt_nur_eigene_felder() {
    let mut c = RowCache::new();
    c.insert_page(vec![zeile(1, meta(2, None, ImageFlag::None))]);
    c.apply_optimistic(&[ImageId(1)], rating(5), 1);
    c.apply_optimistic(&[ImageId(1)], label(Some(ColorLabel::Red)), 2);
    c.rollback(1);
    let m = gezeigt(&c, 1);
    assert_eq!(m.rating, 2, "Bewertung zurueck");
    assert_eq!(m.color_label, Some(ColorLabel::Red), "Label bleibt");
    c.confirm(2);
    assert_eq!(
        gezeigt(&c, 1),
        meta(2, Some(ColorLabel::Red), ImageFlag::None)
    );
}

#[test]
fn neuere_eingabe_gewinnt_gegen_bestaetigung() {
    let mut c = RowCache::new();
    c.insert_page(vec![zeile(1, ImageMeta::default())]);
    c.apply_optimistic(&[ImageId(1)], rating(3), 1);
    c.apply_optimistic(&[ImageId(1)], rating(5), 2);
    c.confirm(1);
    assert_eq!(gezeigt(&c, 1).rating, 5, "neuere Eingabe bleibt sichtbar");
    // Scheitert die neuere, gilt der bestaetigte Stand der aelteren.
    c.rollback(2);
    assert_eq!(gezeigt(&c, 1).rating, 3);
}

#[test]
fn frische_seite_ueberschreibt_ausstehendes_nicht() {
    let mut c = RowCache::new();
    c.insert_page(vec![
        zeile(1, ImageMeta::default()),
        zeile(2, ImageMeta::default()),
    ]);
    c.apply_optimistic(&[ImageId(1), ImageId(2)], rating(4), 7);
    c.reconcile_page(vec![
        zeile(1, meta(0, Some(ColorLabel::Blue), ImageFlag::Pick)),
        zeile(2, ImageMeta::default()),
    ]);
    let m = gezeigt(&c, 1);
    assert_eq!(m.rating, 4, "ausstehender Wert bleibt");
    assert_eq!(
        m.color_label,
        Some(ColorLabel::Blue),
        "andere Felder aus der Seite"
    );
    assert_eq!(m.flag, ImageFlag::Pick);
    assert_eq!(gezeigt(&c, 2).rating, 4);
    // Ein verdraengtes Bild bekommt seinen ausstehenden Wert beim Neuladen.
    let mut voll = RowCache::new();
    voll.apply_optimistic(&[ImageId(9)], rating(1), 1);
    voll.insert_page(vec![zeile(9, ImageMeta::default())]);
    assert_eq!(gezeigt(&voll, 9).rating, 1);
}

#[test]
fn lru_2000() {
    assert_eq!(ROW_CACHE_CAP, 2_000);
    let mut c = RowCache::new();
    c.insert_page(
        (1..=2_000)
            .map(|i| zeile(i, ImageMeta::default()))
            .collect(),
    );
    assert_eq!(c.len(), 2_000);
    c.insert_page(vec![zeile(2_001, ImageMeta::default())]);
    assert_eq!(c.len(), 2_000);
    assert!(c.peek(ImageId(1)).is_none(), "aelteste Zeile verdraengt");
    assert!(c.peek(ImageId(2_001)).is_some());
}

#[test]
fn peek_befoerdert_nicht() {
    let mut c = RowCache::new();
    c.insert_page(
        (1..=2_000)
            .map(|i| zeile(i, ImageMeta::default()))
            .collect(),
    );
    for _ in 0..3 {
        assert!(c.peek(ImageId(1)).is_some());
    }
    c.insert_page(vec![zeile(2_001, ImageMeta::default())]);
    assert!(c.peek(ImageId(1)).is_none(), "peek hat befoerdert");
    // touch befoerdert: jetzt faellt 3 statt 2 heraus.
    c.touch(&[ImageId(2)]);
    c.insert_page(vec![zeile(2_002, ImageMeta::default())]);
    assert!(c.peek(ImageId(2)).is_some());
    assert!(c.peek(ImageId(3)).is_none());
}

// ----- Textur-LRU -----

fn geladen(id: i64, w: u32, h: u32) -> ThumbLoaded {
    ThumbLoaded {
        id: ImageId(id),
        kind: ThumbKind::Embedded,
        edit_hash: None,
        src_sig: [0; 32],
        w,
        h,
        rgba: vec![128; (w * h * 4) as usize],
        is_1600: false,
    }
}

#[test]
fn textur_budget() {
    // 300 sichtbare 250x188-Kacheln (Kachel 200 bei dpr 1,25): 3 x passt.
    let kachel = 250 * 188 * 4;
    assert_eq!(budget_for(300 * kachel), TEX_BUDGET);
    // 900 Kacheln zu 4 MiB: angehoben, aber nie ueber 384 MiB.
    assert_eq!(budget_for(900 * 4 * MIB), TEX_BUDGET_MAX);
    assert_eq!(TEX_BUDGET, 192 * MIB);
    assert_eq!(TEX_BUDGET_MAX, 384 * MIB);
    let mut lru: TextureLru<u32> = TextureLru::new();
    lru.set_visible_bytes(900 * 4 * MIB);
    assert_eq!(lru.budget(), TEX_BUDGET_MAX);
    for i in 0..900 {
        lru.queue(geladen(i, 1024, 1024), false);
        while lru.queued() > 0 {
            lru.upload_frame(|_, _, _, _| 0);
            assert!(lru.bytes() <= TEX_BUDGET_MAX, "Budget ueberschritten");
        }
    }
    assert_eq!(lru.len() as u64, TEX_BUDGET_MAX / (4 * MIB));
    // Die zuletzt hochgeladenen bleiben, die aeltesten fallen heraus.
    assert!(lru.get(ImageId(899)).is_some());
    assert!(lru.get(ImageId(0)).is_none());
}

#[test]
fn hoechstens_8_uploads_je_frame() {
    assert_eq!(UPLOADS_PER_FRAME, 8);
    let mut lru: TextureLru<u32> = TextureLru::new();
    for i in 0..20 {
        lru.queue(geladen(i, 10, 10), false);
    }
    let mut n = 0;
    assert_eq!(
        lru.upload_frame(|_, _, _, _| {
            n += 1;
            n
        }),
        8
    );
    assert_eq!(lru.queued(), 12);
    assert_eq!(lru.upload_frame(|_, _, _, _| 0), 8);
    assert_eq!(lru.upload_frame(|_, _, _, _| 0), 4);
    assert_eq!(lru.upload_frame(|_, _, _, _| 0), 0);
    // Graustufen (abgelehnt) einmal beim Hochladen.
    let mut farbig = geladen(50, 1, 1);
    farbig.rgba = vec![255, 0, 0, 255];
    lru.queue(farbig, true);
    let mut gesehen = Vec::new();
    lru.upload_frame(|_, _, _, px| {
        gesehen = px.to_vec();
        0
    });
    assert_eq!(gesehen[0], gesehen[1]);
    assert_eq!(gesehen[1], gesehen[2]);
    assert_eq!(gesehen[3], 255);
    assert!(lru.get(ImageId(50)).unwrap().grey);
}

/// G3b (Manuel 2026-12-10, A): sichtbare Kacheln ueberholen den Vorlauf in
/// der Upload-Warteschlange; die 8er-Grenze gilt weiter fuer den Vorlauf.
#[test]
fn sichtbare_vor_dem_vorlauf_hochgeladen() {
    let mut lru: TextureLru<u32> = TextureLru::new();
    for i in 0..20 {
        lru.queue(geladen(i, 10, 10), false);
    }
    for i in 100..105 {
        lru.queue(geladen(i, 10, 10), false);
    }
    let sichtbar: Vec<ImageId> = (100..105).map(ImageId).collect();
    let mut reihenfolge = Vec::new();
    let n = lru.upload_frame_with(&sichtbar, |id, _, _, _| {
        reihenfolge.push(id.0);
        0
    });
    assert_eq!(n, 8, "5 sichtbare + 3 Vorlauf");
    assert_eq!(reihenfolge, [100, 101, 102, 103, 104, 0, 1, 2]);
    // Ohne sichtbare: Vorlauf weiter hoechstens 8 je Frame, alte Reihenfolge.
    let mut reihenfolge = Vec::new();
    assert_eq!(
        lru.upload_frame_with(&sichtbar, |id, _, _, _| {
            reihenfolge.push(id.0);
            0
        }),
        8
    );
    assert_eq!(reihenfolge, (3..11).collect::<Vec<i64>>());
}

/// Alle wartenden sichtbaren Kacheln im selben Frame, auch mehr als 8; der
/// Vorlauf faellt dann in diesem Frame weg (Grenze 8 je Frame fuer ihn).
#[test]
fn sichtbare_ohne_8er_grenze() {
    let mut lru: TextureLru<u32> = TextureLru::new();
    for i in 0..10 {
        lru.queue(geladen(i, 10, 10), false);
    }
    for i in 100..130 {
        lru.queue(geladen(i, 10, 10), false);
    }
    let sichtbar: Vec<ImageId> = (100..130).map(ImageId).collect();
    assert_eq!(lru.upload_frame_with(&sichtbar, |_, _, _, _| 0), 30);
    assert!((100..130).all(|i| lru.get(ImageId(i)).is_some()));
    assert_eq!(lru.queued(), 10);
    assert_eq!(lru.upload_frame_with(&sichtbar, |_, _, _, _| 0), 8);
    assert_eq!(lru.upload_frame_with(&sichtbar, |_, _, _, _| 0), 2);
    // `upload_frame` ohne Sichtbare = alte Regel (hoechstens 8).
    for i in 200..230 {
        lru.queue(geladen(i, 10, 10), false);
    }
    assert_eq!(lru.upload_frame(|_, _, _, _| 0), 8);
}

/// `LibraryState::tick` laedt die zuletzt gezeichneten sichtbaren Kacheln
/// zuerst und ohne 8er-Grenze hoch.
#[test]
fn tick_sichtbare_zuerst() {
    use lumen::library::state::GridLayout;
    let fake = FakeCatalog::new();
    let s = Settings::default();
    let mut lib: LibraryState<()> = LibraryState::new();
    lib.handle(geoeffnet(), &fake, &s);
    for i in 1..=12 {
        lib.on_thumb_loaded(geladen(i, 10, 10), &fake);
    }
    for i in 41..=60 {
        lib.on_thumb_loaded(geladen(i, 10, 10), &fake);
    }
    let layout = GridLayout {
        cols: 4,
        row_h: 100.0,
        view_h: 500.0,
    };
    let sichtbar: Vec<ImageId> = (41..=60).map(ImageId).collect();
    lib.note_drawn(layout, 1_000.0, sichtbar.clone(), None, 200);
    lib.tick(&fake, |_, _, _, _| ());
    assert!(sichtbar.iter().all(|id| lib.textures.get(*id).is_some()));
    assert!(lib.textures.get(ImageId(1)).is_none());
    assert_eq!(lib.textures.queued(), 12);
}

/// Lese-Threads des Vorschaubild-Caches (Manuel 2026-12-10, G3b = A):
/// `ThumbIo::new` startet wirklich vier benannte Threads (APPLIBRARY-18).
/// Review r2 APPLIBRARY-7: gezaehlt werden nur die eigenen (frueher alle
/// des Prozesses, flakig bei parallelen Tests mit eigenem ThumbIo).
#[test]
fn vier_lese_threads() {
    assert_eq!(THREADS, 4);
    let dir = TempDir::new("thumbio-threads");
    let io = ThumbIo::new(cache(&dir), Arc::new(|| {}));
    let mut namen = io.__live_threads();
    namen.sort();
    assert_eq!(
        namen,
        (0..4)
            .map(|i| format!("lumen-thumb-io-{i}"))
            .collect::<Vec<_>>()
    );
    drop(io);
}

// ----- lumen-thumb-io -----

fn pixel(w: u32, h: u32) -> ThumbPixels {
    ThumbPixels {
        w,
        h,
        rgba: (0..w * h)
            .flat_map(|i| [(i % 251) as u8, (i % 7) as u8 * 30, 90, 255])
            .collect(),
        from_embedded: true,
    }
}

/// Cache mit Bild 1 (400er + 1600er-Datei) und Bild 2 (nur 400er,
/// entwickelt mit Edit-Hash).
fn cache(dir: &TempDir) -> PathBuf {
    let db = dir.join("thumbs.sqlite");
    let c = ThumbCache::open(&db, "uuid-test");
    let (w, h, jpeg) = encode_thumb(&pixel(800, 600), 400);
    c.put_400(
        ImageId(1),
        ThumbKind::Embedded,
        [1; 32],
        None,
        w,
        h,
        jpeg.clone(),
    )
    .unwrap();
    let (w16, h16, j16) = encode_thumb(&pixel(800, 600), 1600);
    let files = c.files_dir().to_path_buf();
    c.put_1600(
        ImageId(1),
        ThumbKind::Embedded,
        [1; 32],
        None,
        w16,
        h16,
        &j16,
        &files,
    )
    .unwrap();
    c.put_400(
        ImageId(2),
        ThumbKind::Developed,
        [2; 32],
        Some([9; 32]),
        w,
        h,
        jpeg,
    )
    .unwrap();
    db
}

fn warte(io: &ThumbIo) -> ThumbLoaded {
    let bis = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(l) = io.try_recv() {
            return l;
        }
        assert!(Instant::now() < bis, "kein Vorschaubild geladen");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn thumb_io_1600_ab_480_geraetepixel() {
    assert!(wants_1600(320.0, 1.5), "320 x 1,5 = 480");
    assert!(!wants_1600(320.0, 1.25), "320 x 1,25 = 400");
    let dir = TempDir::new("thumbio-1600");
    let db = cache(&dir);
    let weck = Arc::new(AtomicUsize::new(0));
    let w2 = Arc::clone(&weck);
    let io = ThumbIo::new(
        db,
        Arc::new(move || {
            w2.fetch_add(1, Ordering::SeqCst);
        }),
    );
    io.request(ImageId(1), 480);
    let l = warte(&io);
    assert!(l.is_1600, "ab 480 Geraetepixeln die 1600er-Datei");
    assert_eq!((l.w, l.h), (480, 360), "auf Anzeigegroesse verkleinert");
    assert_eq!(l.rgba.len(), (l.w * l.h * 4) as usize);
    io.request(ImageId(1), 400);
    let l = warte(&io);
    assert!(!l.is_1600, "darunter der BLOB");
    assert_eq!((l.w, l.h), (400, 300));
    // Nie hochskaliert.
    io.request(ImageId(1), 300);
    assert_eq!(warte(&io).w, 300);
    assert!(
        weck.load(Ordering::SeqCst) >= 3,
        "jede Antwort weckt die App"
    );
    // Ohne Eintrag: gemeldet als fehlend, nichts geladen.
    io.request(ImageId(77), 400);
    let bis = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(id) = io.try_recv_missing() {
            assert_eq!(id, ImageId(77));
            break;
        }
        assert!(Instant::now() < bis, "Fehlen nicht gemeldet");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn thumb_loaded_traegt_kind_und_hash() {
    let dir = TempDir::new("thumbio-kind");
    let io = ThumbIo::new(cache(&dir), Arc::new(|| {}));
    io.request(ImageId(2), 400);
    let l = warte(&io);
    assert_eq!(l.id, ImageId(2));
    assert_eq!(l.kind, ThumbKind::Developed);
    assert_eq!(l.edit_hash, Some([9; 32]));
    assert_eq!(l.src_sig, [2; 32]);
    assert!(!l.is_1600);
    // 1600 gewuenscht, aber keine Datei: der BLOB mit `is_1600 = false`.
    io.request(ImageId(2), 640);
    let l = warte(&io);
    assert!(!l.is_1600);
    assert_eq!((l.w, l.h), (400, 300));
}

// ----- 1600er-Auftraege und Raeumung -----

fn geoeffnet() -> CatalogEvent {
    CatalogEvent::Opened(OpenInfo {
        catalog_uuid: "u".into(),
        created: false,
        migrated_from: None,
        backup: None,
        was_unclean: false,
    })
}

#[test]
fn fehlende_1600_fordert_einmal_an() {
    let fake = FakeCatalog::new();
    let s = Settings::default();
    let mut lib: LibraryState<()> = LibraryState::new();
    lib.handle(geoeffnet(), &fake, &s);
    fake.clear_calls();
    lib.request_thumb(ImageId(1), 480);
    lib.on_thumb_loaded(geladen(1, 400, 300), &fake);
    lib.on_thumb_loaded(geladen(1, 400, 300), &fake);
    assert_eq!(
        fake.calls(),
        [Call::Want1600(ImageId(1))],
        "genau ein Auftrag"
    );
    // Bis dahin steht die 400er als Textur bereit (hochskaliert gezeichnet).
    lib.textures.upload_frame(|_, _, _, _| ());
    let t = lib.textures.get(ImageId(1)).unwrap();
    assert!(!t.is_1600);
    // Nach `ThumbStored` wird neu angefordert, ohne neuen Auftrag.
    lib.handle(CatalogEvent::ThumbStored(ImageId(1)), &fake, &s);
    assert!(lib.queued_requests().contains(&(ImageId(1), 480)));
    assert_eq!(fake.count(|c| matches!(c, Call::Want1600(_))), 1);
    // Unter 480 Geraetepixeln nie.
    lib.request_thumb(ImageId(2), 400);
    lib.on_thumb_loaded(geladen(2, 400, 300), &fake);
    assert_eq!(fake.count(|c| matches!(c, Call::Want1600(_))), 1);
}

#[test]
fn raeumung_1600_mit_einstellung() {
    let fake = FakeCatalog::new();
    let mut s = Settings::default();
    assert_eq!(s.cache.thumbs_1600_max_mb, 2_048);
    s.cache.thumbs_1600_max_mb = 100;
    let mut lib: LibraryState<()> = LibraryState::new();
    lib.handle(geoeffnet(), &fake, &s);
    assert_eq!(
        fake.count(|c| *c == Call::Evict1600(100 * MIB)),
        1,
        "beim Start geraeumt"
    );
    // Nach je 50 neuen 1600ern erneut.
    for i in 0..50 {
        lib.request_thumb(ImageId(i), 600);
        lib.on_thumb_loaded(geladen(i, 400, 300), &fake);
        lib.handle(CatalogEvent::ThumbStored(ImageId(i)), &fake, &s);
        let n = fake.count(|c| matches!(c, Call::Evict1600(_)));
        assert_eq!(n, if i < 49 { 1 } else { 2 }, "nach {} neuen", i + 1);
    }
}

#[test]
fn physische_kerne_aus_sysfs() {
    assert_eq!(physical_cores(&[]), 0);
    // 4 Kerne mit SMT: je zwei logische teilen sich (Paket, Kern).
    assert_eq!(
        physical_cores(&[
            (0, 0),
            (0, 1),
            (0, 2),
            (0, 3),
            (0, 0),
            (0, 1),
            (0, 2),
            (0, 3)
        ]),
        4
    );
    // Zwei Sockel mit gleichen core_id zaehlen doppelt.
    assert_eq!(physical_cores(&[(0, 0), (0, 1), (1, 0), (1, 1)]), 4);
}

// ----- Anforderung im Sprung-Frame (Manuel 2026-12-11, G3b = A3) -----

/// Bibliothek mit `n` Bildern, gezeichnet bei Offset 1 000 (4 Spalten,
/// Zeile 100 px, Sicht 200 px, sichtbar 41..=48), Vorlauf schon angefordert.
fn gezeichnet(n: i64) -> (FakeCatalog, Settings, LibraryState<()>) {
    use lumen::library::state::GridLayout;
    use lumen_catalog::query::QueryResult;
    let fake = FakeCatalog::new();
    let s = Settings::default();
    let mut lib: LibraryState<()> = LibraryState::new();
    lib.handle(geoeffnet(), &fake, &s);
    lib.handle(
        CatalogEvent::QueryDone(QueryResult {
            generation: 1,
            ids: (1..=n).map(ImageId).collect(),
            filtered_total: n as usize,
            source_total: n as usize,
            hidden_last_import: 0,
        }),
        &fake,
        &s,
    );
    let layout = GridLayout {
        cols: 4,
        row_h: 100.0,
        view_h: 200.0,
    };
    lib.note_drawn(layout, 1_000.0, (41..=48).map(ImageId).collect(), None, 200);
    lib.tick_view(&fake, &s);
    (fake, s, lib)
}

/// Neue Reihenfolge nach dem Zeichnen (Import, Sortierung): die sichtbaren
/// IDs des letzten Frames stehen jetzt absteigend in `ids`. `tick_view`
/// darf daran nicht scheitern (Windows-VM: Ueberlauf bei `b - a` in
/// `ordner_hinzufuegen_bis_kacheln`) und fordert die Seiten um die
/// sichtbaren Bilder an.
#[test]
fn neue_reihenfolge_vor_dem_naechsten_frame() {
    use lumen_catalog::query::QueryResult;
    let (fake, s, mut lib) = gezeichnet(1_000);
    lib.handle(
        CatalogEvent::QueryDone(QueryResult {
            generation: 1,
            ids: (1..=1_000).rev().map(ImageId).collect(),
            filtered_total: 1_000,
            source_total: 1_000,
            hidden_last_import: 0,
        }),
        &fake,
        &s,
    );
    let erste = lib.index_of(ImageId(41)).expect("41");
    let letzte = lib.index_of(ImageId(48)).expect("48");
    assert!(erste > letzte, "Testvoraussetzung: {erste} > {letzte}");
    let vorher = fake.calls().len();
    lib.tick_view(&fake, &s);
    let seiten = fake.calls()[vorher..]
        .iter()
        .filter(|c| matches!(c, Call::FetchRows(ids, _) if ids.contains(&ImageId(41))))
        .count();
    assert!(seiten > 0, "{:?}", fake.calls());
}

fn angefragt(lib: &LibraryState<()>) -> Vec<ImageId> {
    lib.queued_requests().iter().map(|(id, _)| *id).collect()
}

/// Sprung per Scroll-Anforderung: `tick_view` fordert die Kacheln des
/// Sprungziels schon im Frame an, in dem `ui()` sie zum ersten Mal zeigt
/// (gleiche Zeilenrechnung wie `ScrollArea::show_rows`: erste Zeile
/// abgerundet, letzte aufgerundet plus eine); die Anforderung bleibt fuer
/// `ui()` stehen.
#[test]
fn sprungziel_im_selben_frame_angefordert() {
    let (fake, s, mut lib) = gezeichnet(1_000);
    let vorher = angefragt(&lib).len();
    lib.request_scroll(20_000.0);
    lib.tick_view(&fake, &s);
    let neu = angefragt(&lib)[vorher..].to_vec();
    let erwartet: Vec<ImageId> = (801..=812).map(ImageId).collect();
    assert_eq!(neu[..erwartet.len()], erwartet[..], "Sprungziel zuerst");
    assert_eq!(
        lib.take_scroll_request(),
        Some(20_000.0),
        "Anforderung bleibt"
    );
}

/// Review r2 APPLIBRARY-2: mit echtem `lumen-thumb-io` und gesetztem
/// `keep`-Filter verwirft der Leser die Sprungziele nicht (sonst nimmt
/// `on_thumb_dropped` sie aus `loading` und die Vorabanforderung ist
/// wirkungslos).
#[test]
fn sprungziel_wird_nicht_verworfen() {
    use lumen::library::state::GridLayout;
    let dir = TempDir::new("thumbio-sprung");
    let (fake, s, mut lib) = gezeichnet(1_000);
    lib.start_thumb_io(cache(&dir), Arc::new(|| {}));
    let layout = GridLayout {
        cols: 4,
        row_h: 100.0,
        view_h: 200.0,
    };
    // Andere Sicht: `keep` wird auf Sicht + Vorlauf gesetzt.
    lib.note_drawn(layout, 1_100.0, (45..=52).map(ImageId).collect(), None, 200);
    lib.tick_view(&fake, &s);
    lib.tick(&fake, |_, _, _, _| ());
    lib.request_scroll(20_000.0);
    lib.tick_view(&fake, &s);
    let ziele: Vec<ImageId> = (801..=812).map(ImageId).collect();
    let bis = Instant::now() + Duration::from_secs(20);
    while ziele.iter().any(|id| lib.loading_ids().any(|l| l == *id)) {
        assert!(Instant::now() < bis, "keine Antwort");
        lib.tick(&fake, |_, _, _, _| ());
        std::thread::sleep(Duration::from_millis(5));
    }
    // Leerer Cache: jedes Ziel wurde gelesen („fehlt“), keins verworfen.
    let verworfen: Vec<ImageId> = ziele
        .iter()
        .copied()
        .filter(|id| !lib.no_thumb(*id))
        .collect();
    assert!(verworfen.is_empty(), "verworfen: {verworfen:?}");
}

/// Fortlaufendes Scrollen (Mausrad, Ziehen, Rollbalken; im Bench der
/// Scroll-Treiber von `LUMEN_DIAG=library`) laeuft in egui ohne
/// Sprung-Vorabanforderung: `request_scroll_continuous` setzt nur die
/// Position, `tick_view` fordert fuer das Ziel nichts vorab an.
#[test]
fn fortlaufendes_scrollen_ohne_vorabanforderung() {
    let (fake, s, mut lib) = gezeichnet(1_000);
    let vorher = angefragt(&lib).len();
    lib.request_scroll_continuous(20_000.0);
    lib.tick_view(&fake, &s);
    let neu = angefragt(&lib)[vorher..].to_vec();
    assert!(
        !neu.iter().any(|id| (801..=812).contains(&id.0)),
        "kein Sprung-Vorlauf: {neu:?}"
    );
    assert_eq!(lib.take_scroll_request(), Some(20_000.0), "Position bleibt");
    // Danach ist eine Sprung-Anforderung wieder ein Sprung.
    lib.request_scroll(20_000.0);
    lib.tick_view(&fake, &s);
    let neu = angefragt(&lib)[vorher..].to_vec();
    assert!(neu.contains(&ImageId(801)), "Sprung wieder mit Vorlauf");
}

/// Sprung hinter das Ende: Ziel wird wie in der ScrollArea an den Rand
/// geklemmt (letzte Zeilen).
#[test]
fn sprungziel_am_ende_geklemmt() {
    let (fake, s, mut lib) = gezeichnet(1_000);
    let vorher = angefragt(&lib).len();
    lib.request_scroll(1.0e9);
    lib.tick_view(&fake, &s);
    let neu = angefragt(&lib)[vorher..].to_vec();
    let erwartet: Vec<ImageId> = (989..=1_000).map(ImageId).collect();
    assert_eq!(neu[..erwartet.len()], erwartet[..]);
}

/// Scroll-Anker (A60) nach einer Neuabfrage: die Vorab-Anforderung liest
/// die Anker-Position nur, `ui()` bekommt sie unveraendert.
#[test]
fn scroll_anker_bleibt_mit_vorab_anforderung() {
    use lumen_catalog::query::QueryResult;
    let (fake, s, mut lib) = gezeichnet(100);
    lib.requery(&fake, &s);
    // 8 neue Bilder vorn = 2 Zeilen: Anker 41 rutscht um 200 px.
    let mut neu: Vec<ImageId> = (1_001..=1_008).map(ImageId).collect();
    neu.extend((1..=100).map(ImageId));
    lib.handle(
        CatalogEvent::QueryDone(QueryResult {
            generation: 2,
            ids: neu,
            filtered_total: 108,
            source_total: 108,
            hidden_last_import: 0,
        }),
        &fake,
        &s,
    );
    lib.tick_view(&fake, &s);
    assert_eq!(lib.take_scroll_request(), Some(1_200.0));
    assert!(lib.visible().contains(&ImageId(41)));
}

// ----- Textur-Vorlauf (Task 21, Spec „Anzeige“, A50) -----

/// Nach den sichtbaren Kacheln je ein Bildschirm darunter und darueber
/// (G3b: hereinscrollende Kacheln haben ihre Textur schon).
#[test]
fn textur_vorlauf_ein_bildschirm() {
    use lumen::library::state::GridLayout;
    use lumen_catalog::query::QueryResult;
    let fake = FakeCatalog::new();
    let s = Settings::default();
    let mut lib: LibraryState<()> = LibraryState::new();
    lib.handle(geoeffnet(), &fake, &s);
    lib.handle(
        CatalogEvent::QueryDone(QueryResult {
            generation: 1,
            ids: (1..=100).map(ImageId).collect(),
            filtered_total: 100,
            source_total: 100,
            hidden_last_import: 0,
        }),
        &fake,
        &s,
    );
    // 4 Spalten, 2 sichtbare Zeilen ab Index 40: Bildschirm = (2 + 1) × 4.
    let layout = GridLayout {
        cols: 4,
        row_h: 100.0,
        view_h: 200.0,
    };
    let sichtbar: Vec<ImageId> = (41..=48).map(ImageId).collect();
    lib.note_drawn(layout, 1_000.0, sichtbar.clone(), None, 200);
    lib.tick_view(&fake, &s);
    let angefragt: Vec<ImageId> = lib.queued_requests().iter().map(|(id, _)| *id).collect();
    let mut erwartet = sichtbar;
    erwartet.extend((49..=60).map(ImageId));
    erwartet.extend((29..=40).rev().map(ImageId));
    assert_eq!(angefragt, erwartet);
    assert!(lib.queued_requests().iter().all(|(_, px)| *px == 200));
    // Naechster Frame: nichts doppelt.
    lib.tick_view(&fake, &s);
    assert_eq!(lib.queued_requests().len(), 32);
}

// ----- Review r1 (APPLIBRARY-2 ... -18) -----

fn abfrage(lib: &mut LibraryState<()>, fake: &FakeCatalog, s: &Settings, n: i64) {
    use lumen_catalog::query::QueryResult;
    let generation = fake
        .calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::Query(_, g) => Some(*g),
            _ => None,
        })
        .expect("Query");
    lib.handle(
        CatalogEvent::QueryDone(QueryResult {
            generation,
            ids: (1..=n).map(ImageId).collect(),
            filtered_total: n as usize,
            source_total: n as usize,
            hidden_last_import: 0,
        }),
        fake,
        s,
    );
}

fn letzte_meta_req(fake: &FakeCatalog) -> u64 {
    fake.calls()
        .iter()
        .rev()
        .find_map(|c| match c {
            Call::SetMeta(_, _, r) => Some(*r),
            _ => None,
        })
        .expect("SetMeta")
}

fn abgerufen(fake: &FakeCatalog) -> Vec<Vec<ImageId>> {
    fake.calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::FetchRows(ids, _) => Some(ids),
            _ => None,
        })
        .collect()
}

fn reject() -> ImageMetaPatch {
    ImageMetaPatch {
        flag: Some(ImageFlag::Reject),
        ..Default::default()
    }
}

/// APPLIBRARY-2: groessere Kachel (Liste -> Raster, Kachelgroesse,
/// Pixeldichte) laedt das Vorschaubild groesser nach; ab 480 Geraetepixeln
/// genau ein `want_1600`.
#[test]
fn groessere_kachel_laedt_neu() {
    use lumen::library::state::GridLayout;
    let fake = FakeCatalog::new();
    let s = Settings::default();
    let mut lib: LibraryState<()> = LibraryState::new();
    lib.handle(geoeffnet(), &fake, &s);
    abfrage(&mut lib, &fake, &s, 8);
    let layout = GridLayout {
        cols: 4,
        row_h: 100.0,
        view_h: 200.0,
    };
    let sicht: Vec<ImageId> = (1..=8).map(ImageId).collect();
    lib.note_drawn(layout, 0.0, sicht.clone(), None, 48);
    lib.tick_view(&fake, &s);
    assert!(lib.queued_requests().contains(&(ImageId(1), 48)));
    lib.on_thumb_loaded(geladen(1, 48, 32), &fake);
    lib.tick(&fake, |_, _, _, _| ());
    assert_eq!(lib.textures.get(ImageId(1)).unwrap().w, 48);
    lib.note_drawn(layout, 0.0, sicht.clone(), None, 200);
    lib.tick_view(&fake, &s);
    assert!(
        lib.queued_requests().contains(&(ImageId(1), 200)),
        "{:?}",
        lib.queued_requests()
    );
    // Die alte Textur bleibt bis zur neuen stehen.
    assert!(lib.textures.get(ImageId(1)).is_some());
    lib.on_thumb_loaded(geladen(1, 200, 133), &fake);
    lib.tick(&fake, |_, _, _, _| ());
    assert_eq!(lib.textures.get(ImageId(1)).unwrap().w, 200);
    // Kleiner werden laedt nicht neu.
    lib.note_drawn(layout, 0.0, sicht.clone(), None, 100);
    lib.tick_view(&fake, &s);
    assert!(!lib.queued_requests().contains(&(ImageId(1), 100)));
    // Ab 480 Geraetepixeln: neu anfordern und einmal die 1600er.
    lib.note_drawn(layout, 0.0, sicht, None, 500);
    lib.tick_view(&fake, &s);
    assert!(lib.queued_requests().contains(&(ImageId(1), 500)));
    lib.on_thumb_loaded(geladen(1, 400, 300), &fake);
    assert_eq!(fake.count(|c| *c == Call::Want1600(ImageId(1))), 1);
}

/// APPLIBRARY-3: Fehler eines Seitenabrufs, einer alten Generation oder des
/// Export-Zeilenabrufs blendet das Raster nicht aus; nur eine unbeantwortete
/// aktuelle Abfrage zaehlt als Ladefehler.
#[test]
fn seitenfehler_laesst_raster_stehen() {
    let (fake, s, mut lib) = gezeichnet(100);
    for generation in [1, 0, u64::MAX] {
        lib.handle(
            CatalogEvent::QueryFailed {
                generation,
                msg: "Lesefehler".into(),
            },
            &fake,
            &s,
        );
        assert!(!lib.load_failed(), "Generation {generation}");
    }
    assert_eq!(lib.ids().len(), 100);
    lib.requery(&fake, &s);
    lib.handle(
        CatalogEvent::QueryFailed {
            generation: 2,
            msg: "Platte weg".into(),
        },
        &fake,
        &s,
    );
    assert!(lib.load_failed(), "unbeantwortete Abfrage");
}

/// APPLIBRARY-4: nach „Neu anlegen“/„Wiederherstellen“ keine Zeilen,
/// Texturen, Sticky-IDs oder Auswahl des alten Katalogs.
#[test]
fn neu_anlegen_leert_zeilen_und_texturen() {
    use lumen::library::state::GridLayout;
    let (fake, s, mut lib) = gezeichnet(100);
    // 41 ist sichtbar (`gezeichnet`): seine Textur wird hochgeladen.
    lib.rows.insert_page(vec![zeile(41, ImageMeta::default())]);
    lib.on_thumb_loaded(geladen(41, 200, 150), &fake);
    lib.tick(&fake, |_, _, _, _| ());
    assert!(lib.textures.get(ImageId(41)).is_some());
    lib.set_meta(&fake, vec![ImageId(41)], rating(3));
    lib.selection_mut().select_all(&[41, 42]);
    assert!(!lib.sticky().is_empty());
    lib.handle(CatalogEvent::Corrupt, &fake, &s);
    lib.set_loading();
    lib.handle(geoeffnet(), &fake, &s);
    abfrage(&mut lib, &fake, &s, 1);
    assert!(
        lib.rows.peek(ImageId(41)).is_none(),
        "Zeile des alten Katalogs"
    );
    assert!(
        lib.textures.get(ImageId(41)).is_none(),
        "Textur des alten Katalogs"
    );
    assert!(lib.sticky().is_empty());
    assert!(lib.selection().is_empty());
    assert!(!lib.no_thumb(ImageId(41)));
    let layout = GridLayout {
        cols: 4,
        row_h: 100.0,
        view_h: 200.0,
    };
    fake.clear_calls();
    lib.note_drawn(layout, 0.0, vec![ImageId(1)], None, 200);
    lib.tick_view(&fake, &s);
    assert!(abgerufen(&fake).iter().any(|ids| ids.contains(&ImageId(1))));
    assert!(lib.queued_requests().contains(&(ImageId(1), 200)));
}

/// APPLIBRARY-5: `ImagesChanged` fuer eine Zeile, deren Seite gerade
/// abgerufen wird: nach der Antwort wird sie erneut geholt.
#[test]
fn geaendert_waehrend_seitenabruf() {
    let (fake, s, mut lib) = gezeichnet(100);
    assert!(!abgerufen(&fake).is_empty(), "Seitenabruf unterwegs");
    fake.clear_calls();
    lib.handle(CatalogEvent::ImagesChanged(vec![ImageId(45)]), &fake, &s);
    lib.handle(
        CatalogEvent::Rows {
            generation: 1,
            rows: (1..=100).map(|i| zeile(i, ImageMeta::default())).collect(),
        },
        &fake,
        &s,
    );
    assert!(
        abgerufen(&fake)
            .iter()
            .any(|ids| ids.contains(&ImageId(45))),
        "{:?}",
        fake.calls()
    );
    // Nur einmal.
    fake.clear_calls();
    lib.handle(
        CatalogEvent::Rows {
            generation: 1,
            rows: vec![zeile(45, meta(3, None, ImageFlag::None))],
        },
        &fake,
        &s,
    );
    assert!(abgerufen(&fake).is_empty());
}

/// APPLIBRARY-6: `lumen-thumb-io` verwirft Auftraege fuer Bilder ausserhalb
/// von Sicht und Vorlauf.
#[test]
fn thumb_io_verwirft_veraltete_auftraege() {
    let dir = TempDir::new("thumbio-veraltet");
    let io = ThumbIo::new(cache(&dir), Arc::new(|| {}));
    io.keep_only(Some([ImageId(2)].into_iter().collect()));
    for _ in 0..200 {
        io.request(ImageId(1), 400);
    }
    io.request(ImageId(2), 400);
    let l = warte(&io);
    assert_eq!(l.id, ImageId(2));
    let bis = Instant::now() + Duration::from_millis(300);
    let mut verworfen = 0;
    while Instant::now() < bis {
        assert!(io.try_recv().is_none(), "veralteter Auftrag geladen");
        while io.try_recv_dropped().is_some() {
            verworfen += 1;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(verworfen, 200, "jeder verworfene Auftrag wird gemeldet");
}

/// APPLIBRARY-6: wartende Uploads ausserhalb von Sicht und Vorlauf
/// verfallen (Speicher), die Bilder werden bei Bedarf neu angefordert.
#[test]
fn upload_warteschlange_nur_sicht_und_vorlauf() {
    let (fake, s, mut lib) = gezeichnet(1_000);
    for i in 500..1_000 {
        lib.on_thumb_loaded(geladen(i, 200, 150), &fake);
    }
    lib.on_thumb_loaded(geladen(50, 200, 150), &fake);
    lib.tick(&fake, |_, _, _, _| ());
    assert_eq!(lib.textures.queued(), 0, "nur Vorlauf bleibt");
    assert!(
        lib.textures.get(ImageId(50)).is_some(),
        "Vorlauf hochgeladen"
    );
    assert!(lib.textures.get(ImageId(700)).is_none());
    let _ = s;
}

/// APPLIBRARY-7: `Drop` wartet nicht, bis der ganze Rueckstand dekodiert ist.
#[test]
fn drop_wartet_nicht_auf_rueckstand() {
    let dir = TempDir::new("thumbio-drop");
    let io = ThumbIo::new(cache(&dir), Arc::new(|| {}));
    for _ in 0..5_000 {
        io.request(ImageId(1), 480);
    }
    std::thread::sleep(Duration::from_millis(20));
    let t = Instant::now();
    drop(io);
    assert!(
        t.elapsed() < Duration::from_millis(1_000),
        "Drop dauerte {:?}",
        t.elapsed()
    );
}

/// APPLIBRARY-8: gescheitertes „Abgelehnt“ stellt die farbige Textur wieder
/// her.
#[test]
fn ablehnen_fehler_stellt_farbe_wieder_her() {
    let (fake, s, mut lib) = gezeichnet(100);
    lib.rows.insert_page(vec![zeile(41, ImageMeta::default())]);
    lib.on_thumb_loaded(geladen(41, 200, 150), &fake);
    lib.tick(&fake, |_, _, _, _| ());
    assert!(!lib.textures.get(ImageId(41)).unwrap().grey);
    lib.set_meta(&fake, vec![ImageId(41)], reject());
    lib.on_thumb_loaded(geladen(41, 200, 150), &fake);
    lib.tick(&fake, |_, _, _, _| ());
    assert!(lib.textures.get(ImageId(41)).unwrap().grey);
    let req = letzte_meta_req(&fake);
    lib.handle(
        CatalogEvent::MetaDone {
            req,
            result: Err("Platte voll".into()),
        },
        &fake,
        &s,
    );
    assert_eq!(
        lib.rows.peek(ImageId(41)).unwrap().meta.flag,
        ImageFlag::None
    );
    assert!(
        lib.textures.get(ImageId(41)).is_none_or(|t| !t.grey),
        "graue Textur bleibt"
    );
    assert!(
        lib.loading_ids().any(|i| i == ImageId(41)),
        "neu angefordert"
    );
    lib.on_thumb_loaded(geladen(41, 200, 150), &fake);
    lib.tick(&fake, |_, _, _, _| ());
    assert!(!lib.textures.get(ImageId(41)).unwrap().grey);
}

/// APPLIBRARY-9: Cache-Datei (noch) nicht lesbar: kein dauerhaftes „ohne
/// Vorschaubild“, spaeter wird erneut geladen.
#[test]
fn leser_fehler_nicht_dauerhaft() {
    let dir = TempDir::new("thumbio-leser");
    let db = dir.join("thumbs.sqlite");
    let io = ThumbIo::new(db, Arc::new(|| {}));
    io.request(ImageId(1), 400);
    let bis = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(io.try_recv_missing().is_none(), "als fehlend gemeldet");
        if let Some(id) = io.try_recv_retry() {
            assert_eq!(id, ImageId(1));
            break;
        }
        assert!(Instant::now() < bis, "keine Antwort");
        std::thread::sleep(Duration::from_millis(5));
    }
    cache(&dir);
    io.request(ImageId(1), 400);
    assert_eq!(warte(&io).id, ImageId(1));
    // Bibliothek: nach einem Leserfehler nicht in `no_thumb`, spaeter neu.
    let (fake, s, mut lib) = gezeichnet(100);
    lib.on_thumb_retry(ImageId(41));
    assert!(!lib.no_thumb(ImageId(41)));
    assert!(!lib.loading_ids().any(|i| i == ImageId(41)));
    lib.set_now(500);
    lib.tick_view(&fake, &s);
    assert!(!lib.loading_ids().any(|i| i == ImageId(41)), "Wartezeit");
    lib.set_now(10_000);
    lib.tick_view(&fake, &s);
    assert!(
        lib.loading_ids().any(|i| i == ImageId(41)),
        "erneut angefordert"
    );
}

/// Review r2 APPLIBRARY-3: erneute Versuche (Vorschaubild, Seitenabruf)
/// bestellen einen Frame; ohne Eingabe liefe `logic()` sonst nicht.
#[test]
fn retry_bestellt_frame() {
    let (fake, s, mut lib) = gezeichnet(100);
    // Seitenabruf bei now 0 unterwegs: Wiederholung bei PAGE_RETRY_MS.
    assert_eq!(
        lib.next_deadline(),
        Some(lumen::library::state::PAGE_RETRY_MS)
    );
    lib.on_thumb_retry(ImageId(41));
    assert_eq!(
        lib.next_deadline(),
        Some(lumen::library::state::THUMB_RETRY_MS)
    );
    lib.set_now(1_500);
    lib.tick_view(&fake, &s);
    assert_eq!(
        lib.next_deadline(),
        Some(lumen::library::state::PAGE_RETRY_MS)
    );
}

/// APPLIBRARY-10: Fehlermeldung verschwindet nach der naechsten
/// erfolgreichen Speicherung; Fotowurzel-Fehler erscheint im Kamera-Dialog,
/// nicht als „Änderung nicht gespeichert“.
#[test]
fn fehler_verschwindet_nach_erfolg() {
    use lumen::library::card_dialog::CardDialog;
    use lumen::library::state::ReqKind;
    use lumen_catalog::{CardId, CardInfo, JobId};
    let (fake, s, mut lib) = gezeichnet(100);
    lib.rows.insert_page(vec![zeile(41, ImageMeta::default())]);
    lib.set_meta(&fake, vec![ImageId(41)], rating(2));
    let req = letzte_meta_req(&fake);
    lib.handle(
        CatalogEvent::MetaDone {
            req,
            result: Err("voll".into()),
        },
        &fake,
        &s,
    );
    assert!(lib.last_error().is_some());
    lib.set_meta(&fake, vec![ImageId(41)], rating(3));
    let req = letzte_meta_req(&fake);
    lib.handle(
        CatalogEvent::MetaDone {
            req,
            result: Ok(()),
        },
        &fake,
        &s,
    );
    assert!(lib.last_error().is_none(), "{:?}", lib.last_error());
    // Fotowurzel.
    let karte = CardInfo {
        id: CardId("k".into()),
        label: "K".into(),
        root: PathBuf::from("/media/K"),
    };
    lib.set_card_dialog(Some(CardDialog::new(
        karte,
        PathBuf::from("/ziel"),
        JobId(1),
    )));
    let req = lib.next_req_for(ReqKind::PhotoRoot);
    // Anfrage des aktuellen Ziels (meldet die App in `set_card_target`).
    lib.note_photo_root_req(req, PathBuf::from("/ziel"));
    lib.handle(
        CatalogEvent::MetaDone {
            req,
            result: Err("Ordner nicht anlegbar: /ziel".into()),
        },
        &fake,
        &s,
    );
    assert!(lib.last_error().is_none(), "{:?}", lib.last_error());
    let d = lib.card_dialog().unwrap();
    assert!(
        d.target_error
            .as_deref()
            .is_some_and(|t| t.contains("/ziel"))
    );
    assert!(!d.can_start());
}

/// Review r2 APPLIBRARY-4: eine spaete Antwort auf ein frueheres Ziel
/// setzt bzw. loescht den Fehler des aktuellen Ziels nicht.
#[test]
fn alte_fotowurzel_antwort_ignoriert() {
    use lumen::library::card_dialog::CardDialog;
    use lumen::library::state::ReqKind;
    use lumen_catalog::{CardId, CardInfo, JobId};
    let (fake, s, mut lib) = gezeichnet(10);
    let karte = CardInfo {
        id: CardId("k".into()),
        label: "K".into(),
        root: PathBuf::from("/media/K"),
    };
    lib.set_card_dialog(Some(CardDialog::new(karte, PathBuf::from("/a"), JobId(1))));
    // Ziel A (r1), dann Ziel B (r2), wie `set_card_target`.
    let r1 = lib.next_req_for(ReqKind::PhotoRoot);
    let f1 = lib.next_req();
    {
        let d = lib.card_dialog_mut().unwrap();
        d.set_target(PathBuf::from("/a"), f1);
    }
    lib.note_photo_root_req(r1, PathBuf::from("/a"));
    let r2 = lib.next_req_for(ReqKind::PhotoRoot);
    let f2 = lib.next_req();
    {
        let d = lib.card_dialog_mut().unwrap();
        d.set_target(PathBuf::from("/b"), f2);
    }
    lib.note_photo_root_req(r2, PathBuf::from("/b"));
    for (req, result) in [(r2, Ok(())), (r1, Err("Ordner nicht anlegbar: /a".into()))] {
        lib.handle(CatalogEvent::MetaDone { req, result }, &fake, &s);
    }
    assert_eq!(lib.card_dialog().unwrap().target_error, None);
    // Umgekehrt: Fehler von B bleibt trotz spaetem Ok von A.
    let r3 = lib.next_req_for(ReqKind::PhotoRoot);
    let r4 = lib.next_req_for(ReqKind::PhotoRoot);
    lib.note_photo_root_req(r4, PathBuf::from("/b"));
    lib.handle(
        CatalogEvent::MetaDone {
            req: r4,
            result: Err("Ordner nicht anlegbar: /b".into()),
        },
        &fake,
        &s,
    );
    lib.handle(
        CatalogEvent::MetaDone {
            req: r3,
            result: Ok(()),
        },
        &fake,
        &s,
    );
    assert!(lib.card_dialog().unwrap().target_error.is_some());
}

/// APPLIBRARY-11: entferntes Bild bekommt keine Textur aus einem laufenden
/// Ladeauftrag mehr.
#[test]
fn entferntes_bild_keine_textur() {
    let (fake, s, mut lib) = gezeichnet(100);
    lib.request_thumb(ImageId(7), 200);
    lib.handle(CatalogEvent::ImagesRemoved(vec![ImageId(7)]), &fake, &s);
    lib.on_thumb_loaded(geladen(7, 200, 150), &fake);
    lib.tick(&fake, |_, _, _, _| ());
    assert!(lib.textures.get(ImageId(7)).is_none());
    assert!(!lib.loading_ids().any(|id| id == ImageId(7)));
}

/// APPLIBRARY-12: Stapel-Meta auf grosser Auswahl ohne quadratischen
/// Aufwand.
#[test]
fn stapel_20000_schnell() {
    let (fake, _s, mut lib) = gezeichnet(100);
    let ids: Vec<ImageId> = (1..=20_000).map(ImageId).collect();
    let t = Instant::now();
    lib.set_meta(&fake, ids.clone(), rating(3));
    lib.set_meta(&fake, ids, rating(4));
    assert_eq!(lib.sticky().len(), 20_000);
    assert!(
        t.elapsed() < Duration::from_millis(400),
        "{:?}",
        t.elapsed()
    );
}

/// APPLIBRARY-13: Seiten-Vorlauf passt in den Zeilen-Cache (kein
/// Dauer-Nachladen bei grossen Fenstern mit kleinen Kacheln).
#[test]
fn vorlauf_passt_in_zeilencache() {
    use lumen::library::state::GridLayout;
    let fake = FakeCatalog::new();
    let s = Settings::default();
    let mut lib: LibraryState<()> = LibraryState::new();
    lib.handle(geoeffnet(), &fake, &s);
    abfrage(&mut lib, &fake, &s, 10_000);
    let layout = GridLayout {
        cols: 32,
        row_h: 100.0,
        view_h: 1_500.0,
    };
    let sicht: Vec<ImageId> = (4_801..=5_280).map(ImageId).collect();
    let mut t = 0;
    for _ in 0..10 {
        lib.set_now(t);
        lib.note_drawn(layout, 15_000.0, sicht.clone(), None, 140);
        fake.clear_calls();
        lib.tick_view(&fake, &s);
        for ids in abgerufen(&fake) {
            let rows = ids
                .iter()
                .map(|i| zeile(i.0, ImageMeta::default()))
                .collect();
            lib.handle(
                CatalogEvent::Rows {
                    generation: 1,
                    rows,
                },
                &fake,
                &s,
            );
        }
        t += 5_000;
    }
    assert!(
        abgerufen(&fake).is_empty(),
        "Dauer-Nachladen: {} Abrufe",
        abgerufen(&fake).len()
    );
    assert!(lib.rows.len() <= ROW_CACHE_CAP);
}

/// APPLIBRARY-17: fehlt eine Zeile in der Antwort (Bild inzwischen weg),
/// fragt die Bibliothek neu ab statt die Seite endlos nachzuladen.
#[test]
fn fehlende_zeile_loest_neuabfrage_aus() {
    let (fake, s, mut lib) = gezeichnet(100);
    let queries = |f: &FakeCatalog| f.count(|c| matches!(c, Call::Query(..)));
    let q0 = queries(&fake);
    fake.clear_calls();
    lib.handle(
        CatalogEvent::Rows {
            generation: 1,
            rows: (1..=100)
                .filter(|i| *i != 3)
                .map(|i| zeile(i, ImageMeta::default()))
                .collect(),
        },
        &fake,
        &s,
    );
    let _ = q0;
    lib.set_now(2_500);
    lib.tick_view(&fake, &s);
    assert!(abgerufen(&fake).is_empty(), "Seite erneut geholt");
    assert_eq!(queries(&fake), 1, "eine Neuabfrage");
}

/// Review r2 APPLIBRARY-1: eine Teilantwort (Auffrischen nach
/// `ImagesChanged`) wertet eine vom Zeilen-Cache verdraengte Zeile nicht
/// als verschwundenes Bild: keine Neuabfrage, und die Seite wird spaeter
/// wieder geholt (nie dauerhaft gesperrt).
#[test]
fn teilantwort_sperrt_keine_seite() {
    use lumen::library::state::GridLayout;
    let (fake, s, mut lib) = gezeichnet(1_000);
    let queries = |f: &FakeCatalog| f.count(|c| matches!(c, Call::Query(..)));
    // Alle Seitenabrufe beantworten.
    for ids in abgerufen(&fake) {
        lib.handle(
            CatalogEvent::Rows {
                generation: 1,
                rows: ids
                    .iter()
                    .map(|i| zeile(i.0, ImageMeta::default()))
                    .collect(),
            },
            &fake,
            &s,
        );
    }
    // Zeile 200 verdraengt (LRU), dann Aenderung an 41 aufgefrischt.
    lib.rows.remove(&[ImageId(200)]);
    fake.clear_calls();
    lib.handle(CatalogEvent::ImagesChanged(vec![ImageId(41)]), &fake, &s);
    for c in fake.calls() {
        if let Call::FetchRows(ids, g) = c {
            lib.handle(
                CatalogEvent::Rows {
                    generation: g,
                    rows: ids
                        .iter()
                        .map(|i| zeile(i.0, ImageMeta::default()))
                        .collect(),
                },
                &fake,
                &s,
            );
        }
    }
    assert_eq!(queries(&fake), 0, "Neuabfrage wegen verdraengter Zeile");
    // Spaeter ist 200 sichtbar: die Seite wird geholt.
    fake.clear_calls();
    lib.set_now(2_500);
    let layout = GridLayout {
        cols: 4,
        row_h: 100.0,
        view_h: 200.0,
    };
    lib.note_drawn(
        layout,
        4_900.0,
        (197..=204).map(ImageId).collect(),
        None,
        200,
    );
    lib.tick_view(&fake, &s);
    assert!(
        abgerufen(&fake)
            .iter()
            .any(|ids| ids.contains(&ImageId(200))),
        "{:?}",
        fake.calls()
    );
}

/// APPLIBRARY-18: sichtbare (beruehrte) Texturen werden nicht verdraengt,
/// solange nicht sichtbare da sind, auch ueber dem Grund-Budget.
#[test]
fn textur_budget_sichtbar_ueber_budget() {
    let mut lru: TextureLru<u32> = TextureLru::new();
    for i in 0..100 {
        lru.queue(geladen(i, 1024, 1024), false);
    }
    while lru.queued() > 0 {
        lru.upload_frame(|_, _, _, _| 0);
    }
    let sicht: Vec<ImageId> = (60..100).map(ImageId).collect();
    lru.touch(&sicht);
    let mut alle = sicht.clone();
    for i in 200..220 {
        lru.queue(geladen(i, 1024, 1024), false);
        alle.push(ImageId(i));
    }
    lru.set_visible_bytes(alle.len() as u64 * 4 * MIB);
    lru.upload_frame_with(&alle, |_, _, _, _| 0);
    for id in &alle {
        assert!(lru.get(*id).is_some(), "sichtbare {id:?} verdraengt");
    }
    assert!(lru.bytes() <= lru.budget());
}

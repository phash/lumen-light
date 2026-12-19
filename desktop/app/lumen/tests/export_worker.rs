//! N8 Task 8: Export-Thread `lumen-export` mit echtem GPU-Geraet.
//!
//! - `stapel_drei_fixtures`: D7100, S2 (Hochformat) und ein JPEG in einen
//!   festen Temp-Ordner; drei Dateien, dekodierbar, S2 hochkant, Groessen =
//!   `output_size`, EXIF Orientation 1.
//! - `neben_original_legt_export_an`, `zwei_gleichnamige_in_festen_ordner`.
//! - `abbruch_mitten_im_stapel`: Abbruch nach dem ersten `ItemDone`.
//! - `platte_voll_bricht_rest_ab`: Bild 2 scheitert mit `DiskFull`, Bild 3
//!   wird nicht mehr geschrieben.
//! - `begleitdatei_neuer_nur_hinweis`: `lumenSidecar: 99` = Hinweis
//!   `SidecarNewer`, kein Fehler.
//! - `pausiert_bei_interaktion`: solange Interaktion, keine Submits.
//! - `karte_wird_nie_beschrieben`, `offline_wird_uebersprungen`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::TempDir;
use lumen::export_worker::{
    ExportBackend, ExportEvent, ExportItem, ExportJobId, ExportProgress, ExportWorker,
};
use lumen::params::params_for_state;
use lumen::start_state::{StartHint, default_state_for};
use lumen_core::editor::EditorState;
use lumen_core::sched::CpuBudget;
use lumen_export::{ExportError, ExportOptions, Format, MetaMode, Size, Target};
use lumen_gpu::sched::SystemSchedClock;
use lumen_gpu::{Gpu, GpuScheduler, output_size};
use lumen_raw::{DecodeMode, DecoderRegistry, Notify};

/// Ein Geraet je Testprozess (wie `renderer_gpu.rs`).
fn gpu() -> Arc<Gpu> {
    static GPU: OnceLock<Arc<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| {
        let gpu = Gpu::headless().expect("GPU fuer den Test noetig");
        eprintln!(
            "Adapter: {} ({:?}, {:?})",
            gpu.adapter_info.name, gpu.adapter_info.device_type, gpu.adapter_info.backend
        );
        Arc::new(gpu)
    })
    .clone()
}

fn worker_mit(sched: Arc<GpuScheduler>) -> ExportWorker {
    let notify: Notify = Arc::new(|| {});
    ExportWorker::spawn(
        gpu().share(),
        sched,
        Arc::new(DecoderRegistry::with_builtin()),
        CpuBudget::new(4, 4),
        None,
        notify,
    )
}

fn worker() -> ExportWorker {
    worker_mit(GpuScheduler::new(Arc::new(SystemSchedClock::new())))
}

fn opts(target: Target) -> ExportOptions {
    ExportOptions {
        format: Format::Jpeg { quality: 85 },
        size: Size::Original,
        meta: MetaMode::CameraLens,
        target,
    }
}

/// Alle Ereignisse bis `Finished` des Stapels (hoechstens 10 min).
fn bis_fertig(w: &ExportWorker, job: ExportJobId) -> Vec<ExportEvent> {
    let bis = Instant::now() + Duration::from_secs(600);
    let mut alle = Vec::new();
    loop {
        for e in w.poll() {
            let ende = matches!(e, ExportEvent::Finished { job: j, .. } if j == job);
            alle.push(e);
            if ende {
                return alle;
            }
        }
        assert!(Instant::now() < bis, "Stapel nicht fertig: {alle:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn finished(ev: &[ExportEvent]) -> (u64, u64, Vec<PathBuf>, bool) {
    ev.iter()
        .find_map(|e| match e {
            ExportEvent::Finished {
                done,
                failed,
                out_dirs,
                cancelled,
                ..
            } => Some((*done, *failed, out_dirs.clone(), *cancelled)),
            _ => None,
        })
        .expect("Finished")
}

fn fertige(ev: &[ExportEvent]) -> Vec<(PathBuf, PathBuf, StartHint)> {
    ev.iter()
        .filter_map(|e| match e {
            ExportEvent::ItemDone {
                path, out, hint, ..
            } => Some((path.clone(), out.clone(), *hint)),
            _ => None,
        })
        .collect()
}

fn fehler(ev: &[ExportEvent]) -> Vec<(PathBuf, ExportError)> {
    ev.iter()
        .filter_map(|e| match e {
            ExportEvent::ItemFailed { path, error, .. } => Some((path.clone(), error.clone())),
            _ => None,
        })
        .collect()
}

/// Testbild (JPEG 200 x 100) unter `ziel`.
fn jpeg_nach(ziel: &Path) -> PathBuf {
    let quelle = common::repo_root().join("tests-fixtures/test-samples/gradient.jpg");
    std::fs::create_dir_all(ziel.parent().unwrap()).unwrap();
    std::fs::copy(&quelle, ziel).unwrap();
    ziel.to_path_buf()
}

fn dateien(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|r| {
            r.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// RAW-Fixture oder SKIP (Pflicht mit `LUMEN_REQUIRE_FIXTURES`).
fn fixture(name: &str) -> Option<PathBuf> {
    let p = lumen_raw::testutil::fixture(name);
    assert!(
        p.is_some() || !lumen_raw::testutil::require_fixtures(),
        "{name} fehlt"
    );
    p
}

#[test]
fn stapel_drei_fixtures() {
    let (Some(d7100), Some(s2)) = (
        fixture("Nikon_D7100.NEF"),
        fixture("Nikon_1_S2_portrait.NEF"),
    ) else {
        eprintln!("SKIP stapel_drei_fixtures");
        return;
    };
    let tmp = TempDir::new("export-stapel");
    let jpg = jpeg_nach(&tmp.join("quelle/Verlauf.jpg"));
    let aus = tmp.join("aus");
    std::fs::create_dir_all(&aus).unwrap();
    let w = worker();
    let quellen = [d7100, s2, jpg];
    let items = quellen.iter().cloned().map(ExportItem::file).collect();
    let job = w.start(items, opts(Target::Folder(aus.clone())));
    let ev = bis_fertig(&w, job);
    let (done, failed, out_dirs, cancelled) = finished(&ev);
    assert_eq!((done, failed, cancelled), (3, 0, false), "{ev:?}");
    assert_eq!(out_dirs, vec![aus.clone()]);
    assert_eq!(
        dateien(&aus),
        ["Nikon_1_S2_portrait.jpg", "Nikon_D7100.jpg", "Verlauf.jpg"]
    );
    let fertig = fertige(&ev);
    assert_eq!(fertig.len(), 3);
    // Reihenfolge = Stapel (FIFO).
    for ((p, _, hint), q) in fertig.iter().zip(&quellen) {
        assert_eq!(p, q);
        assert_eq!(*hint, StartHint::None);
    }
    // Letzter Fortschritt 3 / 3.
    assert!(ev.contains(&ExportEvent::Progress(ExportProgress {
        job,
        done: 3,
        total: 3,
        failed: 0
    })));
    for (quelle, _, out) in fertig.iter().map(|(p, o, h)| (p, h, o)) {
        let (img, meta) = lumen_raw::decode(quelle, DecodeMode::Full).unwrap();
        let fmt = lumen_raw::RawSource::open(quelle).ok().and_then(|s| {
            lumen_raw::detect_format(s.head(), &s.ext()).map(|f| lumen_raw::refine_format(f, &s))
        });
        let params = params_for_state(&default_state_for(fmt, Some(&meta)), None);
        let erwartet = output_size(img.width, img.height, &params);
        let bild = image::open(out).expect("dekodierbar").to_rgb8();
        assert_eq!([bild.width(), bild.height()], erwartet, "{}", out.display());
        if quelle.ends_with("Nikon_1_S2_portrait.NEF") {
            assert!(bild.height() > bild.width(), "S2 hochkant");
        }
        let exif = exif::Reader::new()
            .read_from_container(&mut std::io::BufReader::new(
                std::fs::File::open(out).unwrap(),
            ))
            .expect("EXIF");
        let o = exif
            .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
            .and_then(|f| f.value.get_uint(0));
        assert_eq!(o, Some(1), "{}", out.display());
    }
}

#[test]
fn neben_original_legt_export_an() {
    let tmp = TempDir::new("export-neben");
    let a = jpeg_nach(&tmp.join("tag/x.jpg"));
    let w = worker();
    let job = w.start(vec![ExportItem::file(a)], opts(Target::BesideOriginal));
    let ev = bis_fertig(&w, job);
    assert_eq!(finished(&ev).0, 1, "{ev:?}");
    assert_eq!(dateien(&tmp.join("tag/Export")), ["x.jpg"]);
    assert_eq!(fertige(&ev)[0].1, tmp.join("tag/Export/x.jpg"));
}

#[test]
fn zwei_gleichnamige_in_festen_ordner() {
    let tmp = TempDir::new("export-gleichnamig");
    let a = jpeg_nach(&tmp.join("a/IMG_0001.jpg"));
    let b = jpeg_nach(&tmp.join("b/IMG_0001.JPG"));
    let aus = tmp.join("aus");
    std::fs::create_dir_all(&aus).unwrap();
    let w = worker();
    let job = w.start(
        vec![ExportItem::file(a), ExportItem::file(b)],
        opts(Target::Folder(aus.clone())),
    );
    let ev = bis_fertig(&w, job);
    assert_eq!(finished(&ev).0, 2, "{ev:?}");
    assert_eq!(dateien(&aus), ["IMG_0001-2.jpg", "IMG_0001.jpg"]);
}

#[test]
fn abbruch_mitten_im_stapel() {
    let (Some(d7100), Some(s2)) = (
        fixture("Nikon_D7100.NEF"),
        fixture("Nikon_1_S2_portrait.NEF"),
    ) else {
        eprintln!("SKIP abbruch_mitten_im_stapel");
        return;
    };
    let tmp = TempDir::new("export-abbruch");
    let jpg = jpeg_nach(&tmp.join("q/a.jpg"));
    let aus = tmp.join("aus");
    std::fs::create_dir_all(&aus).unwrap();
    let w = worker();
    let job = w.start(
        vec![
            ExportItem::file(jpg),
            ExportItem::file(d7100),
            ExportItem::file(s2),
        ],
        opts(Target::Folder(aus.clone())),
    );
    let bis = Instant::now() + Duration::from_secs(300);
    let mut alle = Vec::new();
    'warten: loop {
        for e in w.poll() {
            let fertig = matches!(e, ExportEvent::ItemDone { .. });
            alle.push(e);
            if fertig {
                w.cancel(job);
                break 'warten;
            }
        }
        assert!(Instant::now() < bis, "kein ItemDone: {alle:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
    alle.extend(bis_fertig(&w, job));
    let (done, failed, _, cancelled) = finished(&alle);
    assert!(cancelled, "{alle:?}");
    assert_eq!((done, failed), (1, 0), "{alle:?}");
    assert!(fehler(&alle).is_empty(), "Abbruch ist kein Fehler");
    assert!(!w.running());
    let da = dateien(&aus);
    assert_eq!(da, ["a.jpg"], "nur das erste Bild, keine .lumen-tmp");
}

#[test]
fn platte_voll_bricht_rest_ab() {
    let tmp = TempDir::new("export-voll");
    let quellen: Vec<PathBuf> = ["a", "b", "c"]
        .iter()
        .map(|n| jpeg_nach(&tmp.join(format!("q/{n}.jpg"))))
        .collect();
    let aus = tmp.join("aus");
    std::fs::create_dir_all(&aus).unwrap();
    let w = worker();
    w.__fail_write(1, ExportError::DiskFull);
    let job = w.start(
        quellen.iter().cloned().map(ExportItem::file).collect(),
        opts(Target::Folder(aus.clone())),
    );
    let ev = bis_fertig(&w, job);
    let (done, failed, _, cancelled) = finished(&ev);
    assert_eq!((done, failed, cancelled), (1, 2, false), "{ev:?}");
    assert_eq!(fertige(&ev)[0].0, quellen[0]);
    // Bild 2 scheitert, Bild 3 wird nicht mehr versucht, bekommt aber den
    // Grund (alle weiteren wuerden auch scheitern).
    assert_eq!(
        fehler(&ev),
        vec![
            (quellen[1].clone(), ExportError::DiskFull),
            (quellen[2].clone(), ExportError::DiskFull)
        ]
    );
    assert_eq!(w.__write_attempts(), 2, "Bild 3 nie geschrieben");
    assert_eq!(dateien(&aus), ["a.jpg"]);
}

#[test]
fn begleitdatei_neuer_nur_hinweis() {
    let tmp = TempDir::new("export-neuer");
    let a = jpeg_nach(&tmp.join("q/a.jpg"));
    std::fs::write(tmp.join("q/a.jpg.lumen"), br#"{"lumenSidecar": 99}"#).unwrap();
    let b = jpeg_nach(&tmp.join("q/b.jpg"));
    std::fs::write(tmp.join("q/b.jpg.lumen"), br#"{"lumenSidecar": 99}"#).unwrap();
    // b mit Katalogstand: der Katalog gewinnt, Hinweis bleibt.
    let mut k = EditorState::new().to_edit_state();
    k.adjustments.exposure = 0.5;
    let aus = tmp.join("aus");
    std::fs::create_dir_all(&aus).unwrap();
    let w = worker();
    let job = w.start(
        vec![
            ExportItem::file(a.clone()),
            ExportItem {
                path: b.clone(),
                catalog: Some((Box::new(k), None)),
                live: None,
                state: None,
            },
        ],
        opts(Target::Folder(aus.clone())),
    );
    let ev = bis_fertig(&w, job);
    assert_eq!(finished(&ev).1, 0, "{ev:?}");
    let f = fertige(&ev);
    assert_eq!(f.len(), 2);
    assert_eq!((f[0].0.clone(), f[0].2), (a, StartHint::SidecarNewer));
    assert_eq!((f[1].0.clone(), f[1].2), (b, StartHint::SidecarNewer));
    // Begleitdatei unberuehrt.
    assert_eq!(
        std::fs::read(tmp.join("q/a.jpg.lumen")).unwrap(),
        br#"{"lumenSidecar": 99}"#
    );
}

#[test]
fn pausiert_bei_interaktion() {
    let tmp = TempDir::new("export-pause");
    let quellen: Vec<PathBuf> = ["a", "b"]
        .iter()
        .map(|n| jpeg_nach(&tmp.join(format!("q/{n}.jpg"))))
        .collect();
    let sched = GpuScheduler::new(Arc::new(SystemSchedClock::new()));
    sched.on_interaction();
    let w = worker_mit(Arc::clone(&sched));
    std::fs::create_dir_all(tmp.join("aus")).unwrap();
    let job = w.start(
        quellen.iter().cloned().map(ExportItem::file).collect(),
        opts(Target::Folder(tmp.join("aus"))),
    );
    let ende = Instant::now() + Duration::from_millis(300);
    let mut alle = Vec::new();
    while Instant::now() < ende {
        sched.on_interaction();
        assert!(!sched.in_flight(), "Submit waehrend Interaktion");
        assert_eq!(w.__tiles(), 0, "Kachel waehrend Interaktion");
        alle.extend(w.poll());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(fertige(&alle).is_empty(), "{alle:?}");
    assert_eq!(w.__write_attempts(), 0);
    alle.extend(bis_fertig(&w, job));
    assert_eq!(finished(&alle).0, 2, "{alle:?}");
    assert!(w.__tiles() >= 2);
}

#[test]
fn karte_wird_nie_beschrieben() {
    let tmp = TempDir::new("export-karte");
    let karte = tmp.join("KARTE");
    std::fs::create_dir_all(karte.join("DCIM/100NIKON")).unwrap();
    let a = jpeg_nach(&karte.join("DCIM/100NIKON/a.jpg"));
    let w = worker();
    w.set_card_roots(vec![karte.clone()]);
    // Neben dem Original auf der Karte: abgelehnt.
    let job = w.start(
        vec![ExportItem::file(a.clone())],
        opts(Target::BesideOriginal),
    );
    let ev = bis_fertig(&w, job);
    assert_eq!(fehler(&ev), vec![(a.clone(), ExportError::OnCard)]);
    assert!(!karte.join("DCIM/100NIKON/Export").exists());
    // Von der Karte in einen festen Ordner auf der Platte: erlaubt.
    let aus = tmp.join("aus");
    std::fs::create_dir_all(&aus).unwrap();
    let job = w.start(vec![ExportItem::file(a)], opts(Target::Folder(aus.clone())));
    let ev = bis_fertig(&w, job);
    assert_eq!(finished(&ev).0, 1, "{ev:?}");
    assert_eq!(dateien(&aus), ["a.jpg"]);
    assert_eq!(dateien(&karte.join("DCIM/100NIKON")), ["a.jpg"]);
}

#[test]
fn offline_wird_uebersprungen() {
    let tmp = TempDir::new("export-offline");
    let a = jpeg_nach(&tmp.join("q/a.jpg"));
    let weg = tmp.join("ausgehaengt/b.jpg");
    let aus = tmp.join("aus");
    std::fs::create_dir_all(&aus).unwrap();
    let w = worker();
    let job = w.start(
        vec![ExportItem::file(weg.clone()), ExportItem::file(a)],
        opts(Target::Folder(aus.clone())),
    );
    let ev = bis_fertig(&w, job);
    assert_eq!(fehler(&ev), vec![(weg, ExportError::Offline)]);
    assert_eq!(finished(&ev).0, 1);
    assert_eq!(dateien(&aus), ["a.jpg"]);
}

#[test]
fn geraeteverlust_ist_fehler_kein_abbruch() {
    let tmp = TempDir::new("export-geraet");
    let quellen: Vec<PathBuf> = ["a", "b", "c"]
        .iter()
        .map(|n| jpeg_nach(&tmp.join(format!("q/{n}.jpg"))))
        .collect();
    let aus = tmp.join("aus");
    std::fs::create_dir_all(&aus).unwrap();
    let w = worker();
    w.__lose_device_after(1);
    let job = w.start(
        quellen.iter().cloned().map(ExportItem::file).collect(),
        opts(Target::Folder(aus.clone())),
    );
    let ev = bis_fertig(&w, job);
    let (done, failed, _, cancelled) = finished(&ev);
    assert_eq!((done, failed, cancelled), (1, 2, false), "{ev:?}");
    let f = fehler(&ev);
    assert_eq!(
        f.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(),
        quellen[1..].to_vec()
    );
    assert!(
        f.iter().all(|(_, e)| matches!(e, ExportError::Gpu(_))),
        "{f:?}"
    );
    assert_eq!(dateien(&aus), ["a.jpg"]);
    // Spaeterer Stapel: kein leerer Erfolg, jedes Bild scheitert.
    let job2 = w.start(
        quellen.iter().cloned().map(ExportItem::file).collect(),
        opts(Target::Folder(aus.clone())),
    );
    let ev2 = bis_fertig(&w, job2);
    let (done, failed, _, cancelled) = finished(&ev2);
    assert_eq!((done, failed, cancelled), (0, 3, false), "{ev2:?}");
    assert!(
        fehler(&ev2)
            .iter()
            .all(|(_, e)| matches!(e, ExportError::Gpu(_)))
    );
    assert!(!w.running());
}

#[test]
fn panik_im_thread_beendet_running() {
    let tmp = TempDir::new("export-panik");
    let quellen: Vec<PathBuf> = ["a", "b"]
        .iter()
        .map(|n| jpeg_nach(&tmp.join(format!("q/{n}.jpg"))))
        .collect();
    let w = worker();
    w.__panic_at(1);
    std::fs::create_dir_all(tmp.join("aus")).unwrap();
    let job = w.start(
        quellen.iter().cloned().map(ExportItem::file).collect(),
        opts(Target::Folder(tmp.join("aus"))),
    );
    let warten = w.start(
        vec![ExportItem::file(quellen[0].clone())],
        opts(Target::Folder(tmp.join("aus2"))),
    );
    // Beide Stapel enden im selben Schwung: alles sammeln.
    let bis = Instant::now() + Duration::from_secs(120);
    let mut ev = Vec::new();
    while ev
        .iter()
        .filter(|e| matches!(e, ExportEvent::Finished { .. }))
        .count()
        < 2
    {
        ev.extend(w.poll());
        assert!(Instant::now() < bis, "{ev:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    let eigene: Vec<ExportEvent> = ev.iter().filter(|e| e.job() == job).cloned().collect();
    let (done, failed, _, cancelled) = finished(&eigene);
    assert_eq!((done, failed, cancelled), (1, 1, false), "{ev:?}");
    assert!(matches!(fehler(&eigene)[0].1, ExportError::Internal(_)));
    // Wartender Stapel scheitert ebenfalls, `running()` wird falsch.
    let ev2: Vec<ExportEvent> = ev.iter().filter(|e| e.job() == warten).cloned().collect();
    assert_eq!(finished(&ev2).1, 1, "{ev2:?}");
    assert!(!w.running());
    // Neuer Stapel nach der Panik: sofort gescheitert.
    let neu = w.start(
        vec![ExportItem::file(quellen[0].clone())],
        opts(Target::Folder(tmp.join("aus3"))),
    );
    let ev3 = bis_fertig(&w, neu);
    assert_eq!(finished(&ev3).1, 1, "{ev3:?}");
    assert!(!w.running());
}

#[test]
fn wartenden_stapel_abbrechen_weckt_app() {
    use std::sync::atomic::{AtomicU32, Ordering};
    let tmp = TempDir::new("export-wecken");
    let a = jpeg_nach(&tmp.join("q/a.jpg"));
    let geweckt = Arc::new(AtomicU32::new(0));
    let gw = Arc::clone(&geweckt);
    let notify: Notify = Arc::new(move || {
        gw.fetch_add(1, Ordering::SeqCst);
    });
    let sched = GpuScheduler::new(Arc::new(SystemSchedClock::new()));
    // Interaktion haelt den ersten Stapel im Decode-Tor fest.
    sched.on_interaction();
    let w = ExportWorker::spawn(
        gpu().share(),
        Arc::clone(&sched),
        Arc::new(DecoderRegistry::with_builtin()),
        CpuBudget::new(4, 4),
        None,
        notify,
    );
    std::fs::create_dir_all(tmp.join("aus")).unwrap();
    let erster = w.start(
        vec![ExportItem::file(a.clone())],
        opts(Target::Folder(tmp.join("aus"))),
    );
    let zweiter = w.start(
        vec![ExportItem::file(a)],
        opts(Target::Folder(tmp.join("aus2"))),
    );
    let vorher = geweckt.load(Ordering::SeqCst);
    w.cancel(zweiter);
    assert!(geweckt.load(Ordering::SeqCst) > vorher, "App nicht geweckt");
    let ev = w.poll();
    assert!(
        ev.contains(&ExportEvent::Finished {
            job: zweiter,
            done: 0,
            failed: 0,
            out_dirs: Vec::new(),
            cancelled: true
        }),
        "{ev:?}"
    );
    let ev = bis_fertig(&w, erster);
    assert_eq!(finished(&ev).0, 1);
}

/// Review Minor 7: fehlender fester Zielordner = Fehler je Bild mit Grund,
/// der Ordner wird nicht angelegt.
#[test]
fn fester_ordner_fehlt_nicht_angelegt() {
    let tmp = TempDir::new("export-ordner-fehlt");
    let a = jpeg_nach(&tmp.join("q/a.jpg"));
    let ziel = tmp.join("usb/Bilder");
    let w = worker();
    let job = w.start(
        vec![ExportItem::file(a)],
        opts(Target::Folder(ziel.clone())),
    );
    let ev = bis_fertig(&w, job);
    let (done, failed, _, _) = finished(&ev);
    assert_eq!((done, failed), (0, 1), "{ev:?}");
    assert_eq!(fehler(&ev)[0].1, ExportError::TargetMissing(ziel));
    assert!(!tmp.join("usb").exists());
}

/// EB-2: ein im Editor offenes Bild, dessen Laufwerk ausgehaengt ist, legt
/// mit „Neben dem Original“ keine Ordnerkette an.
#[test]
fn live_bild_offline_legt_nichts_an() {
    let tmp = TempDir::new("export-live-offline");
    let a = tmp.join("ausgehaengt/2026/a.jpg");
    let bild = Arc::new(lumen_raw::Rgb16Image {
        width: 32,
        height: 24,
        data: vec![30_000; 32 * 24 * 3],
    });
    let item = ExportItem {
        path: a.clone(),
        catalog: None,
        live: Some((
            EditorState::new().to_edit_state(),
            bild,
            None,
            lumen_raw::RawMeta::default(),
        )),
        state: None,
    };
    let w = worker();
    let job = w.start(vec![item], opts(Target::BesideOriginal));
    let ev = bis_fertig(&w, job);
    assert_eq!(fehler(&ev), vec![(a, ExportError::Offline)]);
    assert!(!tmp.join("ausgehaengt").exists());
}

/// R2-EXPORTBENCH-2: Original direkt in der Wurzel eines festen
/// Mountpunkts, Laufwerk abgezogen: der leere Mountpunkt besteht, das
/// Original nicht. Kein `Export/` auf der Systemplatte.
#[test]
fn live_bild_wurzel_offline_legt_nichts_an() {
    let tmp = TempDir::new("export-live-wurzel");
    let a = tmp.join("a.jpg");
    let bild = Arc::new(lumen_raw::Rgb16Image {
        width: 32,
        height: 24,
        data: vec![30_000; 32 * 24 * 3],
    });
    let item = ExportItem {
        path: a.clone(),
        catalog: None,
        live: Some((
            EditorState::new().to_edit_state(),
            bild,
            None,
            lumen_raw::RawMeta::default(),
        )),
        state: None,
    };
    let w = worker();
    let job = w.start(vec![item], opts(Target::BesideOriginal));
    let ev = bis_fertig(&w, job);
    assert_eq!(fehler(&ev), vec![(a, ExportError::Offline)]);
    assert!(!tmp.join("Export").exists());
}

/// EB-12: fester Zielordner auf der Karte (direkt bzw. ueber Symlink): der
/// Worker lehnt ab, die Karte bleibt unveraendert.
#[test]
fn fester_ordner_auf_karte_abgelehnt() {
    let tmp = TempDir::new("export-karte-fest");
    let karte = tmp.join("KARTE");
    std::fs::create_dir_all(karte.join("DCIM")).unwrap();
    let a = jpeg_nach(&tmp.join("platte/a.jpg"));
    let w = worker();
    w.set_card_roots(vec![karte.clone()]);
    let job = w.start(
        vec![ExportItem::file(a.clone())],
        opts(Target::Folder(karte.join("DCIM"))),
    );
    let ev = bis_fertig(&w, job);
    assert_eq!(fehler(&ev), vec![(a.clone(), ExportError::OnCard)]);
    assert!(dateien(&karte.join("DCIM")).is_empty());
    #[cfg(unix)]
    {
        let link = tmp.join("link");
        std::os::unix::fs::symlink(karte.join("DCIM"), &link).unwrap();
        let job = w.start(
            vec![ExportItem::file(a.clone())],
            opts(Target::Folder(link)),
        );
        let ev = bis_fertig(&w, job);
        assert_eq!(fehler(&ev), vec![(a, ExportError::OnCard)]);
        assert!(dateien(&karte.join("DCIM")).is_empty());
    }
}

/// N9 Task 14: Vorschaubild ueber den echten Thread (eigener Decode, kein
/// Schreiben): JPEG <= Grenze, lange Kante <= 1600, Ordner unberuehrt.
#[test]
fn vorschau_jpeg_ohne_schreiben() {
    use lumen::export_worker::{PreviewError, PreviewJob};
    let tmp = TempDir::new("export-vorschau");
    let a = jpeg_nach(&tmp.join("v/x.jpg"));
    let vorher = dateien(&tmp.join("v"));
    let w = worker();
    let state = default_state_for(None, None);
    let mut job = PreviewJob {
        path: a.clone(),
        state,
        full: None,
        limit: lumen_export::preview_limit(2_000),
    };
    let id = w.start_preview(job.clone());
    let ende = Instant::now() + Duration::from_secs(60);
    let jpeg = loop {
        if let Some(d) = w.poll_previews().into_iter().find(|d| d.id == id) {
            break d.result.expect("Vorschau");
        }
        assert!(Instant::now() < ende, "Vorschau kam nicht");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(jpeg.len() <= job.limit);
    let bild = image::load_from_memory(&jpeg).expect("JPEG");
    assert!(bild.width().max(bild.height()) <= 1600);
    assert_eq!(dateien(&tmp.join("v")), vorher, "nichts geschrieben");
    // Winzige Grenze: zu gross.
    job.limit = 10;
    let id = w.start_preview(job);
    let ende = Instant::now() + Duration::from_secs(60);
    let r = loop {
        if let Some(d) = w.poll_previews().into_iter().find(|d| d.id == id) {
            break d.result;
        }
        assert!(Instant::now() < ende, "Vorschau kam nicht");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(r, Err(PreviewError::TooBig));
}

/// Review Fixrunde 1 (Task 14): eine Vorschau wartet nicht hinter dem
/// ganzen laufenden Stapel, sondern laeuft zwischen zwei Bildern.
#[test]
fn vorschau_zwischen_zwei_bildern_eines_stapels() {
    use lumen::export_worker::PreviewJob;
    let tmp = TempDir::new("export-vorschau-zwischen");
    // Groessere Bilder, damit der Stapel deutlich laenger dauert als ein Bild.
    let mut pfade = Vec::new();
    for i in 0..6 {
        let p = tmp.join(format!("q/b{i}.jpg"));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut x = 0x9e37_79b9_u32.wrapping_add(i);
        let img = image::RgbImage::from_fn(2400, 1600, |px, py| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let n = (x & 31) as u8;
            image::Rgb([(px % 256) as u8 ^ n, (py % 256) as u8, n.wrapping_mul(7)])
        });
        img.save(&p).unwrap();
        pfade.push(p);
    }
    let w = worker();
    let ziel = tmp.join("ziel");
    std::fs::create_dir_all(&ziel).unwrap();
    let job = w.start(
        pfade.iter().cloned().map(ExportItem::file).collect(),
        opts(Target::Folder(ziel)),
    );
    // Erst wenn das erste Bild fertig ist, kommt die Vorschau dazu.
    let ende = Instant::now() + Duration::from_secs(300);
    let mut ev = Vec::new();
    while !ev.iter().any(|e| matches!(e, ExportEvent::ItemDone { .. })) {
        ev.extend(w.poll());
        assert!(Instant::now() < ende, "erstes Bild kam nicht");
        std::thread::sleep(Duration::from_millis(5));
    }
    let id = w.start_preview(PreviewJob {
        path: pfade[0].clone(),
        state: default_state_for(None, None),
        full: None,
        limit: lumen_export::preview_limit(2_000),
    });
    let fertig_vor_vorschau;
    loop {
        ev.extend(w.poll());
        if let Some(d) = w.poll_previews().into_iter().find(|d| d.id == id) {
            assert!(d.result.is_ok(), "{:?}", d.result);
            fertig_vor_vorschau = ev.iter().any(|e| matches!(e, ExportEvent::Finished { .. }));
            break;
        }
        assert!(Instant::now() < ende, "Vorschau kam nicht");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!fertig_vor_vorschau, "Vorschau erst nach dem ganzen Stapel");
    let rest = bis_fertig(&w, job);
    assert_eq!(finished(&rest).0, 6, "{rest:?}");
}

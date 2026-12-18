//! Oeffnen in drei Stufen (`open_staged`): Reihenfolge, Abbruch, Zeiten,
//! Proxy aus dem vollen Decode (Entscheidung F3), Proxy-Groesse.

#[path = "common/jpeg_patch.rs"]
mod jpeg_patch;
#[path = "common/tiff_builder.rs"]
mod tiff_builder;
#[path = "common/wecker.rs"]
mod wecker;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use image::{ImageFormat, Rgb, RgbImage};
use lumen_raw::{
    Claim, DRAG_PROXY_MIN_EDGE, DecodeMode, Decoder, DecoderRegistry, HashGate, ImageSink,
    OpenOptions, PROXY_MAX_LONG_EDGE, PixelFormat, RawCompression, RawError, RawFormat, RawMeta,
    RawSource, Rgb16Image, SourceFormat, StageEvent, StagedOpen, TaskCx, box_downscale, decode,
    drag_proxy_long_edge, open_staged, proxy_long_edge, testutil,
};
use tiff_builder::{Ifd, Wert, tiff};
use wecker::{Wecker, bis_ende, bis_ende_mit};

/// Wartezeit pro Stufe (voller Decode auf testbox unter Last).
const STUFE_MAX: Duration = Duration::from_secs(120);
/// Hoechstens so lange darf der Worker nach `cancel()`/Drop noch laufen.
const ABBRUCH_MAX: Duration = Duration::from_millis(500);
/// Grenzen aus `source_parity.rs` (mittlere Abweichung 1/255, Kanal-Mittel 0,5 %).
const MAX_MAE: f64 = 256.0;
const MAX_CHANNEL_MEAN_REL: f64 = 0.005;

fn fixture_oder_skip(name: &str) -> Option<PathBuf> {
    let p = testutil::fixture(name);
    if p.is_none() {
        assert!(!testutil::require_fixtures(), "{name} fehlt");
    }
    p
}

fn registry() -> Arc<DecoderRegistry> {
    Arc::new(DecoderRegistry::with_builtin())
}

fn temp_pfad(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lumen-staged-{}-{name}", std::process::id()))
}

fn art(e: &StageEvent) -> &'static str {
    match e {
        StageEvent::Preview { .. } => "Preview",
        StageEvent::Editable { .. } => "Editable",
        StageEvent::Full { .. } => "Full",
        StageEvent::Failed(_) => "Failed",
        StageEvent::FileSize(_) => "FileSize",
        StageEvent::Fingerprint(_) => "Fingerprint",
    }
}

fn elapsed(e: &StageEvent) -> Option<f64> {
    match e {
        StageEvent::Preview { elapsed_ms, .. }
        | StageEvent::Editable { elapsed_ms, .. }
        | StageEvent::Full { elapsed_ms, .. } => Some(*elapsed_ms),
        StageEvent::Failed(_) | StageEvent::FileSize(_) | StageEvent::Fingerprint(_) => None,
    }
}

/// Alle Ereignisse bis der Kanal zu ist.
fn alle(open: &StagedOpen) -> Vec<StageEvent> {
    let mut v = Vec::new();
    while let Some(e) = open.recv_timeout(STUFE_MAX) {
        v.push(e);
    }
    v
}

fn arten(v: &[StageEvent]) -> Vec<&'static str> {
    v.iter().map(art).collect()
}

/// Mittlere absolute Abweichung und groesste relative Kanal-Mittel-Abweichung.
fn abweichung(a: &Rgb16Image, b: &Rgb16Image) -> (f64, f64) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let mut sum = 0f64;
    let mut ma = [0f64; 3];
    let mut mb = [0f64; 3];
    for (i, (x, y)) in a.data.iter().zip(&b.data).enumerate() {
        sum += (f64::from(*x) - f64::from(*y)).abs();
        ma[i % 3] += f64::from(*x);
        mb[i % 3] += f64::from(*y);
    }
    let rel = (0..3)
        .map(|c| (ma[c] - mb[c]).abs() / mb[c].max(1.0))
        .fold(0f64, f64::max);
    (sum / a.data.len() as f64, rel)
}

/// Bit-gleich, sonst innerhalb der `source_parity`-Grenzen, aber nur, wenn
/// schon zwei einfache Decodes derselben Stufe voneinander abweichen.
fn gleich_oder_toleranz(was: &str, ist: &Rgb16Image, soll: &Rgb16Image, pfad: &Path) {
    assert_eq!(
        (ist.width, ist.height),
        (soll.width, soll.height),
        "{was}: Masse"
    );
    if ist.data == soll.data {
        eprintln!("{was}: bit-gleich");
        return;
    }
    let (zweit, _) = decode(pfad, DecodeMode::Full).expect("zweiter Decode");
    assert_ne!(
        zweit.data, soll.data,
        "{was}: weicht ab, obwohl zwei einfache Decodes bit-gleich sind"
    );
    let (mae, rel) = abweichung(ist, soll);
    eprintln!("{was}: nicht bit-gleich (OpenMP), MAE {mae:.2}, Kanal-Mittel rel {rel:.5}");
    assert!(mae <= MAX_MAE, "{was}: MAE {mae}");
    assert!(rel <= MAX_CHANNEL_MEAN_REL, "{was}: Kanal-Mittel {rel}");
}

#[test]
fn proxy_kante() {
    assert_eq!(PROXY_MAX_LONG_EDGE, 2560);
    assert_eq!(proxy_long_edge(1280, 2.0), 2560);
    assert_eq!(proxy_long_edge(1000, 1.5), 1500);
    assert_eq!(proxy_long_edge(3000, 1.0), 2560);
    assert_eq!(proxy_long_edge(0, 1.0), 1);
    assert_eq!(proxy_long_edge(999, 1.25), 1249);
    // f32-Darstellungsfehler (1.1 = 1.10000002) ergibt kein Pixel mehr.
    assert_eq!(proxy_long_edge(1000, 1.1), 1100);
    // Unsinnige DPR: mindestens 1, nie Panic.
    assert_eq!(proxy_long_edge(1000, f32::NAN), 1);
    assert_eq!(proxy_long_edge(1000, -2.0), 1);
    assert_eq!(proxy_long_edge(1000, f32::INFINITY), 2560);
    // Drag-Proxy (Ruling 4): halbe Kante, mindestens 960, nie groesser als der Proxy.
    assert_eq!(DRAG_PROXY_MIN_EDGE, 960);
    for (proxy, drag) in [
        (2560, 1280),
        (1600, 960),
        (1920, 960),
        (2000, 1000),
        (960, 960),
        (700, 700),
        (1, 1),
    ] {
        assert_eq!(drag_proxy_long_edge(proxy), drag, "Proxy {proxy}");
    }
    let d = OpenOptions::default();
    assert_eq!(
        (d.proxy_long_edge, d.full, d.max_threads),
        (2560, true, None)
    );
}

#[test]
fn stufen_in_reihenfolge() {
    let Some(path) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    let open = open_staged(path.clone(), OpenOptions::default(), registry());
    let ev = alle(&open);
    assert_eq!(arten(&ev), ["Preview", "Editable", "Full"]);
    let (voll, _) = decode(&path, DecodeMode::Full).expect("voller Decode");
    for e in &ev {
        match e {
            StageEvent::Preview {
                width,
                height,
                rgba,
                ..
            } => {
                assert_eq!(rgba.len(), *width as usize * *height as usize * 4);
            }
            StageEvent::Editable { proxy, meta, .. } => {
                assert!(proxy.width.max(proxy.height) <= 2560, "{proxy:?}");
                assert_eq!(
                    proxy.data.len(),
                    proxy.width as usize * proxy.height as usize * 3
                );
                assert_eq!(meta.make, "Nikon");
            }
            StageEvent::Full { image, meta, .. } => {
                assert_eq!((image.width, image.height), (voll.width, voll.height));
                assert!(meta.model.contains("D7100"), "{}", meta.model);
            }
            StageEvent::Failed(e) => panic!("Fehler: {e}"),
            StageEvent::FileSize(_) | StageEvent::Fingerprint(_) => {
                unreachable!("recv_timeout ueberspringt Groesse und Hash")
            }
        }
    }
    assert!(open.__worker_finished());
}

#[test]
fn ohne_voll_kein_full() {
    let Some(path) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    let opts = OpenOptions {
        full: false,
        ..OpenOptions::default()
    };
    let open = open_staged(path, opts, registry());
    let ev = alle(&open);
    assert_eq!(arten(&ev), ["Preview", "Editable"]);
    assert!(open.try_next().is_none());
}

#[test]
fn he_vorschau_dann_meldung() {
    let Some(path) = fixture_oder_skip("Nikon_Z6III_HE.NEF") else {
        return;
    };
    let open = open_staged(path, OpenOptions::default(), registry());
    let ev = alle(&open);
    assert_eq!(arten(&ev), ["Preview", "Failed"]);
    assert!(
        matches!(
            ev[1],
            StageEvent::Failed(RawError::UnsupportedCompression(
                RawCompression::HighEfficiency
            ))
        ),
        "{:?}",
        ev[1]
    );
}

#[test]
fn jpeg_ohne_vorschau() {
    let img = RgbImage::from_fn(64, 48, |x, y| Rgb([(x * 4) as u8, (y * 5) as u8, 128]));
    let path = temp_pfad("bild.jpg");
    img.save_with_format(&path, ImageFormat::Jpeg)
        .expect("JPEG schreiben");
    let open = open_staged(path.clone(), OpenOptions::default(), registry());
    let ev = alle(&open);
    let (soll, _) = decode(&path, DecodeMode::Full).expect("JPEG-Decode");
    std::fs::remove_file(&path).ok();
    assert_eq!(arten(&ev), ["Editable", "Full"]);
    let (StageEvent::Editable { proxy, .. }, StageEvent::Full { image, meta, .. }) =
        (&ev[0], &ev[1])
    else {
        unreachable!()
    };
    assert_eq!((proxy.width, proxy.height), (64, 48));
    assert_eq!(image, &soll);
    assert_eq!(proxy, image, "Full = dieselben Pixel");
    assert!(meta.orientation_applied);
}

#[test]
fn abbruch_liefert_keine_spaeteren_stufen() {
    let Some(path) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    // a) Abbruch nach der Vorschau, mitten im Decode.
    let open = open_staged(path.clone(), OpenOptions::default(), registry());
    let erstes = open.recv_timeout(STUFE_MAX).expect("erste Stufe");
    assert_eq!(art(&erstes), "Preview");
    let t0 = Instant::now();
    open.cancel();
    assert!(open.try_next().is_none());
    assert!(open.recv_timeout(Duration::from_secs(3)).is_none());
    while !open.__worker_finished() && t0.elapsed() < ABBRUCH_MAX * 4 {
        std::thread::sleep(Duration::from_millis(2));
    }
    let latenz = t0.elapsed();
    eprintln!(
        "Abbruch-Latenz (cancel): {:.1} ms",
        latenz.as_secs_f64() * 1000.0
    );
    assert!(open.__worker_finished(), "Worker laeuft noch");
    assert!(latenz <= ABBRUCH_MAX, "Latenz {latenz:?}");
    assert!(open.try_next().is_none());

    // b) Ereignisse liegen schon im Kanal: nach cancel() kommt keines mehr.
    let opts = OpenOptions {
        full: false,
        ..OpenOptions::default()
    };
    let open = open_staged(path, opts, registry());
    let t0 = Instant::now();
    while !open.__worker_finished() && t0.elapsed() < STUFE_MAX {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(open.__worker_finished());
    open.cancel();
    assert!(open.try_next().is_none(), "gepufferte Stufe nach cancel");
    assert!(open.recv_timeout(Duration::from_secs(3)).is_none());
}

#[test]
fn abbruch_durch_drop() {
    let Some(path) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    let open = open_staged(path, OpenOptions::default(), registry());
    let erstes = open.recv_timeout(STUFE_MAX).expect("erste Stufe");
    assert_eq!(art(&erstes), "Preview");
    let (tx, rx) = mpsc::channel();
    open.__on_worker_exit(Box::new(move || {
        let _ = tx.send(Instant::now());
    }));
    let t0 = Instant::now();
    drop(open);
    let ende = rx
        .recv_timeout(ABBRUCH_MAX * 4)
        .expect("Worker meldet sein Ende");
    let latenz = ende.saturating_duration_since(t0);
    eprintln!(
        "Abbruch-Latenz (drop): {:.1} ms",
        latenz.as_secs_f64() * 1000.0
    );
    assert!(latenz <= ABBRUCH_MAX, "Latenz {latenz:?}");
}

/// Dekodierbare Eintraege im Korpus (`decodable` fehlt = true): 8 Kameras
/// plus Z6III verlustfrei; HE/HE★ zaehlen nicht.
const KORPUS_DEKODIERBAR: usize = 9;

fn korpus_dekodierbar() -> Vec<String> {
    let text = std::fs::read_to_string(testutil::repo_path("tests-fixtures/manifest.json"))
        .expect("manifest.json lesbar");
    let json: serde_json::Value = serde_json::from_str(&text).expect("manifest.json gueltig");
    json["samples"]
        .as_array()
        .expect("samples-Array")
        .iter()
        .filter(|s| s["decodable"].as_bool().unwrap_or(true))
        .map(|s| s["filename"].as_str().expect("filename").to_owned())
        .collect()
}

/// F3 fuer eine Datei: Full == frischer `decode(_, Full)`, Editable ==
/// `box_downscale(Full, 2560)` bit-gleich (dieselben Pixel).
fn proxy_aus_vollem(name: &str, path: &Path) -> (Rgb16Image, Rgb16Image) {
    let open = open_staged(path.to_owned(), OpenOptions::default(), registry());
    let mut editable = None;
    let mut full = None;
    for e in alle(&open) {
        match e {
            StageEvent::Preview { .. } | StageEvent::FileSize(_) | StageEvent::Fingerprint(_) => {}
            StageEvent::Editable { proxy, .. } => editable = Some(proxy),
            StageEvent::Full { image, .. } => full = Some(image),
            StageEvent::Failed(err) => panic!("{name}: {err}"),
        }
    }
    let proxy = editable.unwrap_or_else(|| panic!("{name}: kein Editable"));
    let image = full.unwrap_or_else(|| panic!("{name}: kein Full"));
    let (voll, _) = decode(path, DecodeMode::Full).expect("voller Decode");
    gleich_oder_toleranz(&format!("{name} Full"), &image, &voll, path);
    assert_eq!(
        proxy,
        box_downscale(&image, PROXY_MAX_LONG_EDGE),
        "{name}: Editable ist nicht der verkleinerte volle Decode"
    );
    eprintln!(
        "{name}: Proxy {}x{} aus Full {}x{}",
        proxy.width, proxy.height, image.width, image.height
    );
    (proxy, image)
}

/// F3 fuer den ganzen dekodierbaren Korpus, auch X-Trans.
#[test]
fn proxy_aus_vollem_decode() {
    let namen = korpus_dekodierbar();
    assert_eq!(namen.len(), KORPUS_DEKODIERBAR, "Manifest: {namen:?}");
    let mut checked = 0;
    for name in &namen {
        let Some(path) = fixture_oder_skip(name) else {
            continue;
        };
        proxy_aus_vollem(name, &path);
        checked += 1;
    }
    eprintln!("F3: {checked} Dateien");
    if testutil::require_fixtures() {
        assert_eq!(checked, KORPUS_DEKODIERBAR, "geprueft");
    }
}

/// Unkomprimiertes 16-bit-Bayer-DNG (RGGB) mit `breite` x `hoehe`, Inhalt
/// ein deterministisches Muster mit Kanten (Demosaic hat zu tun).
fn bayer_dng(breite: u16, hoehe: u16) -> Vec<u8> {
    let (w, h) = (u32::from(breite), u32::from(hoehe));
    let mut pixel = Vec::with_capacity((w * h * 2) as usize);
    for y in 0..h {
        for x in 0..w {
            let kante = if (x / 17 + y / 13) % 2 == 0 {
                9000
            } else {
                2000
            };
            let farbe = [1500, 0, 0, 2500][((y % 2) * 2 + x % 2) as usize];
            let v = (kante + farbe + (x * 31 + y * 57) % 4000) as u16;
            pixel.extend_from_slice(&v.to_le_bytes());
        }
    }
    let bytes = pixel.len() as u32;
    let short2 = |a: u16, b: u16| [a.to_le_bytes(), b.to_le_bytes()].concat();
    tiff(
        true,
        &Ifd::neu(vec![
            (0xFE, Wert::Long(0)),
            (0x100, Wert::Long(w)),
            (0x101, Wert::Long(h)),
            (0x102, Wert::Short(16)),
            (0x103, Wert::Short(1)),
            (0x106, Wert::Short(32803)),
            (0x10F, Wert::Ascii("Lumen".to_owned())),
            (0x110, Wert::Ascii("Synthetisch".to_owned())),
            (
                0x111,
                Wert::Roh {
                    typ: 4,
                    count: 1,
                    daten: pixel,
                },
            ),
            (0x115, Wert::Short(1)),
            (0x116, Wert::Long(h)),
            (0x117, Wert::Long(bytes)),
            (0x11C, Wert::Short(1)),
            (
                0x828D,
                Wert::Roh {
                    typ: 3,
                    count: 2,
                    daten: short2(2, 2),
                },
            ),
            (
                0x828E,
                Wert::Roh {
                    typ: 1,
                    count: 4,
                    daten: vec![0, 1, 1, 2],
                },
            ),
            (
                0xC612,
                Wert::Roh {
                    typ: 1,
                    count: 4,
                    daten: vec![1, 4, 0, 0],
                },
            ),
        ]),
    )
}

/// Bayer-Sensor mit ungeraden Kanten: der Proxy behaelt die Masse des
/// vollen Decodes (301x201), nicht die auf gerade Werte gerundeten des
/// `half_size`-Decodes (150x100).
#[test]
fn ungerade_bayer_masse_im_proxy() {
    let path = temp_pfad("ungerade.dng");
    std::fs::write(&path, bayer_dng(301, 201)).expect("Temp-Datei");
    let (proxy, image) = proxy_aus_vollem("ungerade.dng", &path);
    let (halb, _) = decode(&path, DecodeMode::Half).expect("Half");
    std::fs::remove_file(&path).ok();
    assert_eq!((image.width, image.height), (301, 201), "Full");
    assert_eq!((proxy.width, proxy.height), (301, 201), "Proxy");
    assert_eq!(
        (halb.width, halb.height),
        (150, 100),
        "Half (nur Vergleich)"
    );
}

#[test]
fn zeiten_ab_dateioeffnung() {
    let Some(path) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    let t0 = Instant::now();
    let open = open_staged(path, OpenOptions::default(), registry());
    let ev = alle(&open);
    let gesamt = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(arten(&ev), ["Preview", "Editable", "Full"]);
    let z: Vec<f64> = ev.iter().filter_map(elapsed).collect();
    eprintln!(
        "D7100: Preview {:.1} ms, Editable {:.1} ms, Full {:.1} ms (gesamt {gesamt:.1} ms)",
        z[0], z[1], z[2]
    );
    assert!(z[0] > 0.0);
    // F3: Editable und Full kommen aus demselben Decode, kurz nacheinander.
    assert!(z[0] < z[1] && z[1] <= z[2], "{z:?}");
    assert!(z[2] <= gesamt, "{z:?} > {gesamt}");
}

#[test]
fn kaputte_datei_meldet_fehler() {
    let Some(src) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    let bytes = std::fs::read(src).expect("lesbar");
    let path = temp_pfad("kaputt.NEF");
    // Halbe Datei: Kopf und IFDs lesbar (LibRaw oeffnet), Rohdaten fehlen.
    std::fs::write(&path, &bytes[..bytes.len() / 2]).expect("Temp-Datei");
    let open = open_staged(path.clone(), OpenOptions::default(), registry());
    let ev = alle(&open);
    std::fs::remove_file(&path).ok();
    let letzte = ev.last().expect("mindestens ein Ereignis");
    eprintln!("kaputt: {letzte:?}");
    assert!(
        matches!(letzte, StageEvent::Failed(RawError::Corrupt { .. })),
        "{letzte:?}"
    );
    // Hoechstens eine Vorschau davor (kleines Thumbnail im Kopf).
    assert!(
        matches!(arten(&ev).as_slice(), ["Failed"] | ["Preview", "Failed"]),
        "{:?}",
        arten(&ev)
    );
    assert!(open.try_next().is_none());
}

#[test]
fn fehlende_datei_meldet_io() {
    let path = temp_pfad("gibt-es-nicht.NEF");
    let open = open_staged(path, OpenOptions::default(), registry());
    let ev = alle(&open);
    assert_eq!(arten(&ev), ["Failed"]);
    assert!(
        matches!(ev[0], StageEvent::Failed(RawError::Io(_))),
        "{:?}",
        ev[0]
    );
}

#[test]
fn zeiten_z6iii_lossless() {
    // Zeitlauf fuer das Ledger (Task 5 Step 4): Release-Binary auf CachyTop.
    let Some(path) = fixture_oder_skip("Nikon_Z6III_lossless.NEF") else {
        return;
    };
    let mut laeufe = Vec::new();
    for _ in 0..3 {
        let open = open_staged(path.clone(), OpenOptions::default(), registry());
        let ev = alle(&open);
        assert_eq!(arten(&ev), ["Preview", "Editable", "Full"]);
        let z: Vec<f64> = ev.iter().filter_map(elapsed).collect();
        if let StageEvent::Preview { width, height, .. } = &ev[0] {
            eprintln!(
                "Z6III lossless: Preview {width}x{height} {:.1} ms, Editable {:.1} ms, Full {:.1} ms",
                z[0], z[1], z[2]
            );
        }
        laeufe.push(z);
    }
    let median = |i: usize| {
        let mut v: Vec<f64> = laeufe.iter().map(|z| z[i]).collect();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    eprintln!(
        "Z6III lossless Median: Preview {:.1} ms, Editable {:.1} ms, Full {:.1} ms (Threads {})",
        median(0),
        median(1),
        median(2),
        lumen_raw::decode_threads()
    );
}

/// Fremder RAW-Decoder (spaeter Plugin): liefert je Stufe ein Bild und
/// merkt sich die Aufrufe.
struct FremdRaw {
    aufrufe: Arc<Mutex<Vec<DecodeMode>>>,
}

impl Decoder for FremdRaw {
    fn id(&self) -> &str {
        "fremd"
    }

    fn probe(&self, _head: &[u8], _ext: &str) -> Claim {
        Claim::Primary
    }

    fn embedded_preview(
        &self,
        _src: &RawSource,
        _min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, RawError> {
        Ok(None)
    }

    fn decode(
        &self,
        _src: &RawSource,
        mode: DecodeMode,
        _cx: &TaskCx,
        out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        self.aufrufe.lock().expect("lock").push(mode);
        let (w, h) = match mode {
            DecodeMode::Half => (50, 25),
            DecodeMode::Full => (100, 50),
        };
        out.alloc(w, h, PixelFormat::Rgb16)?.fill(4000);
        Ok(RawMeta::default())
    }
}

/// F3: auch ein fremder RAW-Decoder wird nur einmal voll gerufen; der Proxy
/// ist dessen volles Bild (kleiner als 2560, also unveraendert).
#[test]
fn fremder_raw_decoder_einmal_voll() {
    let aufrufe = Arc::new(Mutex::new(Vec::new()));
    let mut reg = DecoderRegistry::with_builtin();
    reg.register(
        Arc::new(FremdRaw {
            aufrufe: Arc::clone(&aufrufe),
        }),
        10,
    );
    // TIFF-Kopf mit Endung .nef: RAW, der fremde Decoder ist zuerst dran.
    let path = temp_pfad("fremd.nef");
    let mut kopf = b"II*\0\x08\0\0\0".to_vec();
    kopf.resize(256, 0);
    std::fs::write(&path, &kopf).expect("Temp-Datei");
    let open = open_staged(path.clone(), OpenOptions::default(), Arc::new(reg));
    let ev = alle(&open);
    std::fs::remove_file(&path).ok();
    assert_eq!(arten(&ev), ["Editable", "Full"], "{ev:?}");
    let (StageEvent::Editable { proxy, .. }, StageEvent::Full { image, .. }) = (&ev[0], &ev[1])
    else {
        unreachable!()
    };
    assert_eq!((proxy.width, proxy.height), (100, 50));
    assert_eq!(proxy, image);
    assert_eq!(*aufrufe.lock().expect("lock"), [DecodeMode::Full]);
}

/// Temp-JPEG mit `image`, gross genug, dass Hash und Decode messbar dauern.
fn temp_jpeg(name: &str) -> PathBuf {
    let img = RgbImage::from_fn(640, 480, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8])
    });
    let path = temp_pfad(name);
    img.save_with_format(&path, ImageFormat::Jpeg)
        .expect("JPEG schreiben");
    path
}

/// Optionen mit Weckruf, Fingerabdruck und Hash-Verzoegerung.
fn mit_hash(w: &Wecker, delay: Duration) -> OpenOptions {
    OpenOptions {
        notify: Some(w.notify()),
        fingerprint: true,
        __hash_delay: delay,
        ..OpenOptions::default()
    }
}

/// Optionen mit Weckruf, Fingerabdruck und Hash-Tor: `lumen-hash` rechnet
/// erst, wenn der Test `tor.open()` ruft (kein Wettlauf gegen die Uhr).
fn mit_tor(w: &Wecker, tor: &HashGate) -> OpenOptions {
    OpenOptions {
        notify: Some(w.notify()),
        fingerprint: true,
        __hash_gate: Some(tor.clone()),
        ..OpenOptions::default()
    }
}

fn index(v: &[StageEvent], was: &str) -> Option<usize> {
    v.iter().position(|e| art(e) == was)
}

#[test]
fn notify_je_ereignis_und_ende() {
    let Some(path) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    let w = Wecker::default();
    let opts = OpenOptions {
        notify: Some(w.notify()),
        ..OpenOptions::default()
    };
    let open = open_staged(path, opts, registry());
    let ev = bis_ende(&open, &w, STUFE_MAX);
    assert_eq!(
        arten(&ev),
        ["Preview", "FileSize", "Editable", "Full"],
        "ohne Fingerabdruck"
    );
    // Je gesendetem Ereignis ein Weckruf, dazu einer beim Ende des Workers.
    assert!(
        w.anzahl() > ev.len(),
        "{} Weckrufe fuer {} Ereignisse",
        w.anzahl(),
        ev.len()
    );
    assert!(open.is_finished());
}

/// RAW-Decoder, der beim Decode in Panik geraet.
struct PanikRaw;

/// Belegt, dass `PanikRaw::decode` wirklich lief (nur `notify_auch_nach_panik`).
static PANIK_GELAUFEN: AtomicBool = AtomicBool::new(false);

impl Decoder for PanikRaw {
    fn id(&self) -> &str {
        "panik"
    }

    fn probe(&self, _head: &[u8], _ext: &str) -> Claim {
        Claim::Primary
    }

    fn embedded_preview(
        &self,
        _src: &RawSource,
        _min_long_edge: u32,
    ) -> Result<Option<Vec<u8>>, RawError> {
        Ok(None)
    }

    fn decode(
        &self,
        _src: &RawSource,
        _mode: DecodeMode,
        _cx: &TaskCx,
        _out: &mut dyn ImageSink,
    ) -> Result<RawMeta, RawError> {
        PANIK_GELAUFEN.store(true, Ordering::SeqCst);
        panic!("absichtliche Panik im Test-Decoder");
    }
}

#[test]
fn notify_auch_nach_panik() {
    let mut reg = DecoderRegistry::with_builtin();
    reg.register(Arc::new(PanikRaw), 10);
    let path = temp_pfad("panik.nef");
    let mut kopf = b"II*\0\x08\0\0\0".to_vec();
    kopf.resize(256, 0);
    std::fs::write(&path, &kopf).expect("Temp-Datei");
    let w = Wecker::default();
    let opts = OpenOptions {
        notify: Some(w.notify()),
        ..OpenOptions::default()
    };
    let open = open_staged(path.clone(), opts, Arc::new(reg));
    let ev = bis_ende(&open, &w, STUFE_MAX);
    std::fs::remove_file(&path).ok();
    assert!(
        PANIK_GELAUFEN.load(Ordering::SeqCst),
        "Panik-Decoder lief nicht"
    );
    assert_eq!(arten(&ev), ["FileSize"], "nur die Groesse vor der Panik");
    // Ein Weckruf je Ereignis, dazu der des `EndeWaechter` nach der Panik.
    assert!(
        w.anzahl() > ev.len(),
        "{} Weckrufe fuer {} Ereignisse: Waechter weckt nach Panik nicht",
        w.anzahl(),
        ev.len()
    );
    assert!(open.is_finished());
}

#[test]
fn finished_erst_nach_hash() {
    let path = temp_jpeg("hash-spaet.jpg");
    let w = Wecker::default();
    let tor = HashGate::default();
    let open = open_staged(path.clone(), mit_tor(&w, &tor), registry());
    let (worker_tx, worker_rx) = mpsc::channel();
    open.__on_worker_exit(Box::new(move || {
        let _ = worker_tx.send(());
    }));
    let ev = bis_ende_mit(&open, &w, STUFE_MAX, |e| {
        if matches!(e, StageEvent::Full { .. }) {
            // Worker ist durch, der Hash steht noch vor dem Tor: nicht fertig.
            worker_rx
                .recv_timeout(STUFE_MAX)
                .expect("Worker endet nicht");
            assert!(!open.is_finished(), "fertig vor dem Hash");
            tor.open();
        }
        if matches!(e, StageEvent::Failed(_)) {
            // Decode gescheitert: Tor auf, damit der Test sofort mit klarer Meldung endet.
            tor.open();
        }
    });
    std::fs::remove_file(&path).ok();
    let a = arten(&ev);
    assert!(index(&ev, "Full").is_some(), "kein Full: {a:?}");
    let fp = index(&ev, "Fingerprint").unwrap_or_else(|| panic!("kein Fingerprint: {a:?}"));
    let ed = index(&ev, "Editable").unwrap_or_else(|| panic!("kein Editable: {a:?}"));
    assert!(ed < fp, "Editable vor dem verzoegerten Hash: {a:?}");
    assert_eq!(index(&ev, "FileSize"), Some(0), "{a:?}");
    assert!(open.is_finished());
}

#[test]
fn abbruch_laesst_hash_fertig_rechnen() {
    let path = temp_jpeg("hash-abbruch.jpg");
    let soll: [u8; 32] = {
        use sha2::Digest;
        sha2::Sha256::digest(std::fs::read(&path).expect("lesbar")).into()
    };
    let w = Wecker::default();
    let tor = HashGate::default();
    let open = open_staged(path.clone(), mit_tor(&w, &tor), registry());
    let mut abgebrochen = false;
    let ev = bis_ende_mit(&open, &w, STUFE_MAX, |e| {
        if matches!(e, StageEvent::FileSize(_)) {
            open.cancel();
            abgebrochen = true;
            // Erst nach dem Abbruch hashen: der Hash rechnet trotzdem fertig.
            tor.open();
        }
    });
    std::fs::remove_file(&path).ok();
    assert!(abgebrochen, "kein FileSize: {:?}", arten(&ev));
    assert_eq!(arten(&ev), ["FileSize", "Fingerprint"]);
    assert!(
        matches!(ev[1], StageEvent::Fingerprint(h) if h == soll),
        "{:?}",
        ev[1]
    );
    assert!(open.is_finished());
    assert!(open.try_next().is_none());
}

#[test]
fn is_finished_oeffentlich() {
    let path = temp_jpeg("hash-ende.jpg");
    let w = Wecker::default();
    let tor = HashGate::default();
    let open = open_staged(path.clone(), mit_tor(&w, &tor), registry());
    // Der Hash wartet vor dem Tor: so frueh kann nichts zu Ende sein.
    assert!(!open.is_finished());
    tor.open();
    let ev = bis_ende_mit(&open, &w, STUFE_MAX, |_| {});
    std::fs::remove_file(&path).ok();
    assert!(index(&ev, "Fingerprint").is_some(), "{:?}", arten(&ev));
    assert!(open.is_finished());
    assert!(open.__worker_finished(), "Alias");
}

#[test]
fn try_next_ueberspringt_groesse_und_hash() {
    let Some(path) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    let w = Wecker::default();
    let opts = mit_hash(&w, Duration::ZERO);
    // a) try_next bis zum Ende.
    let open = open_staged(path.clone(), opts.clone(), registry());
    let t0 = Instant::now();
    let mut ueber_try = Vec::new();
    loop {
        if let Some(e) = open.try_next() {
            ueber_try.push(e);
        } else if open.is_finished() {
            ueber_try.extend(open.try_next());
            break;
        } else {
            assert!(t0.elapsed() < STUFE_MAX, "kein Ende");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert_eq!(arten(&ueber_try), ["Preview", "Editable", "Full"]);
    // b) recv_timeout bis der Kanal zu ist.
    let open = open_staged(path.clone(), opts.clone(), registry());
    assert_eq!(arten(&alle(&open)), ["Preview", "Editable", "Full"]);
    // c) poll liefert Groesse und Hash dazu.
    let w = Wecker::default();
    let open = open_staged(path, mit_hash(&w, Duration::ZERO), registry());
    let ev = bis_ende(&open, &w, STUFE_MAX);
    let mut a = arten(&ev);
    a.sort_unstable();
    assert_eq!(
        a,
        ["Editable", "FileSize", "Fingerprint", "Full", "Preview"],
        "{:?}",
        arten(&ev)
    );
}

#[test]
fn weckruf_zaehlt_atomar() {
    // Weckruf ist `Send + Sync` und laesst sich aus fremden Threads rufen.
    let n = Arc::new(AtomicUsize::new(0));
    let m = Arc::clone(&n);
    let opts = OpenOptions {
        notify: Some(Arc::new(move || {
            m.fetch_add(1, Ordering::Relaxed);
        })),
        ..OpenOptions::default()
    };
    let kopie = opts.clone();
    let f = kopie.notify.expect("notify");
    std::thread::spawn(move || f()).join().expect("Thread");
    assert_eq!(n.load(Ordering::Relaxed), 1);
    assert!(format!("{opts:?}").contains("notify"), "{opts:?}");
}

/// Format des `Editable`-Ereignisses (`detect_format` + `refine_format`).
fn editable_format(open: &StagedOpen) -> Option<SourceFormat> {
    let ev = alle(open);
    let formate: Vec<Option<SourceFormat>> = ev
        .iter()
        .filter_map(|e| match e {
            StageEvent::Editable { format, .. } => Some(*format),
            _ => None,
        })
        .collect();
    assert_eq!(formate.len(), 1, "{:?}", arten(&ev));
    formate[0]
}

/// N4 Task 11: das Quellformat reist im `Editable` mit (Profil-Automatik
/// nur bei RAW, Spec-Entscheidung 23).
#[test]
fn editable_traegt_format() {
    // JPEG mit EXIF (Kamera und Objektiv gesetzt): trotzdem kein RAW.
    let exif = tiff(
        true,
        &Ifd::neu(vec![
            (0x010F, Wert::Ascii("NIKON CORPORATION".to_owned())),
            (0x0110, Wert::Ascii("NIKON D7100".to_owned())),
        ]),
    );
    let bild = RgbImage::from_pixel(16, 8, Rgb([90, 120, 150]));
    let jpeg = jpeg_patch::mit_exif(&jpeg_patch::rgb_jpeg(bild), &exif);
    let path = temp_pfad("format-exif.jpg");
    std::fs::write(&path, &jpeg).expect("Temp-Datei");
    let format = editable_format(&open_staged(
        path.clone(),
        OpenOptions::default(),
        registry(),
    ));
    std::fs::remove_file(&path).ok();
    assert_eq!(format, Some(SourceFormat::Jpeg));

    // Fremder Decoder auf einem Kopf, den kein Format kennt: kein Format.
    let mut reg = DecoderRegistry::with_builtin();
    reg.register(
        Arc::new(FremdRaw {
            aufrufe: Arc::new(Mutex::new(Vec::new())),
        }),
        10,
    );
    let path = temp_pfad("format-fremd.xyz");
    std::fs::write(&path, [0u8; 256]).expect("Temp-Datei");
    let format = editable_format(&open_staged(
        path.clone(),
        OpenOptions::default(),
        Arc::new(reg),
    ));
    std::fs::remove_file(&path).ok();
    assert_eq!(format, None);

    let Some(path) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    let format = editable_format(&open_staged(path, OpenOptions::default(), registry()));
    assert_eq!(format, Some(SourceFormat::Raw(RawFormat::Nef)));
}

/// `OpenOptions::no_mmap`: der Worker oeffnet per `RawSource::open_read`
/// (Wechseldatentraeger, Netz, A43) und liefert dieselben Stufen.
#[test]
fn open_staged_no_mmap() {
    let Some(path) = fixture_oder_skip("Nikon_D7100.NEF") else {
        return;
    };
    let ohne = OpenOptions {
        no_mmap: true,
        full: false,
        ..OpenOptions::default()
    };
    let mit = OpenOptions {
        full: false,
        ..OpenOptions::default()
    };
    let src = lumen_raw::__staged_source(&path, &ohne).expect("open_read");
    assert!(!src.is_mapped(), "no_mmap mappt");
    assert!(
        lumen_raw::__staged_source(&path, &mit)
            .expect("open")
            .is_mapped()
    );
    let a = alle(&open_staged(path.clone(), ohne, registry()));
    let b = alle(&open_staged(path, mit, registry()));
    assert_eq!(arten(&a), ["Preview", "Editable"]);
    assert_eq!(arten(&a), arten(&b));
    let proxy = |v: &[StageEvent]| match &v[1] {
        StageEvent::Editable { proxy, .. } => proxy.clone(),
        _ => unreachable!(),
    };
    assert_eq!(proxy(&a), proxy(&b), "gleiche Pixel");
}

/// Review r1 RAW-7: zu breite RAWs werden vor `unpack` abgelehnt (bei
/// `Half` zaehlt die halbe Kante).
#[test]
fn riesen_dng_vor_unpack_abgelehnt() {
    use lumen_raw::__unpacks_on_this_thread;
    let reg = DecoderRegistry::with_builtin();
    for (w, mode) in [(20_000u16, DecodeMode::Full), (40_000, DecodeMode::Half)] {
        let src = RawSource::from_bytes("riesig.dng", bayer_dng(w, 64));
        let vorher = __unpacks_on_this_thread();
        let r = reg.decode(&src, mode, &TaskCx::default());
        assert!(
            matches!(r, Err(RawError::TooLarge { .. })),
            "{w} {mode:?}: {:?}",
            r.as_ref().map(|(i, _)| (i.width, i.height))
        );
        assert_eq!(__unpacks_on_this_thread(), vorher, "{w}: kein unpack");
    }
    // Halbe Kante unter der Grenze: wird dekodiert.
    let src = RawSource::from_bytes("breit.dng", bayer_dng(20_000, 64));
    let vorher = __unpacks_on_this_thread();
    let r = reg.decode(&src, DecodeMode::Half, &TaskCx::default());
    assert!(r.is_ok(), "{:?}", r.err());
    assert_eq!(__unpacks_on_this_thread(), vorher + 1);
}

/// Ruling B (N7 Task 16 Fix-Runde 2): nach jedem vollen Decode gibt der
/// Worker freien Speicher zurueck (`lumen_raw::alloc::trim`), auch ohne
/// Fixtures pruefbar (JPEG).
#[test]
fn voller_decode_gibt_speicher_zurueck() {
    let path = temp_jpeg("trim.jpg");
    let vorher = lumen_raw::alloc::trims();
    let open = open_staged(path.clone(), OpenOptions::default(), registry());
    let arten_ = arten(&alle(&open));
    let _ = std::fs::remove_file(&path);
    assert!(arten_.contains(&"Full"), "{arten_:?}");
    assert!(lumen_raw::alloc::trims() > vorher, "trim nach dem Decode");
}

/// Ruling B: die feste mmap-Schwelle wird angenommen (App und Bench rufen
/// `configure` als erstes in `main`).
#[test]
fn allokator_konfiguration_wird_angenommen() {
    assert!(lumen_raw::alloc::configure());
}

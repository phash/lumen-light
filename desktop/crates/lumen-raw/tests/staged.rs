//! Oeffnen in drei Stufen (`open_staged`): Reihenfolge, Abbruch, Zeiten,
//! gemeinsames Entpacken fuer Half und Full (Ruling 17), Proxy-Groesse.

#[path = "common/tiff_builder.rs"]
mod tiff_builder;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use image::{ImageFormat, Rgb, RgbImage};
use lumen_raw::{
    Claim, DecodeMode, Decoder, DecoderRegistry, ImageSink, OpenOptions, PROXY_MAX_LONG_EDGE,
    PixelFormat, RawCompression, RawError, RawMeta, RawSource, Rgb16Image, StageEvent, StagedOpen,
    TaskCx, box_downscale, decode, open_staged, proxy_long_edge, testutil,
};
use tiff_builder::{Ifd, Wert, tiff};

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
    }
}

fn elapsed(e: &StageEvent) -> Option<f64> {
    match e {
        StageEvent::Preview { elapsed_ms, .. }
        | StageEvent::Editable { elapsed_ms, .. }
        | StageEvent::Full { elapsed_ms, .. } => Some(*elapsed_ms),
        StageEvent::Failed(_) => None,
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
fn gleich_oder_toleranz(
    was: &str,
    ist: &Rgb16Image,
    soll: &Rgb16Image,
    pfad: &Path,
    m: DecodeMode,
) {
    assert_eq!(
        (ist.width, ist.height),
        (soll.width, soll.height),
        "{was}: Masse"
    );
    if ist.data == soll.data {
        eprintln!("{was}: bit-gleich");
        return;
    }
    let (zweit, _) = decode(pfad, m).expect("zweiter Decode");
    let zweit = if m == DecodeMode::Half {
        box_downscale(&zweit, soll.width.max(soll.height))
    } else {
        zweit
    };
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

/// Was eine Datei fuer LibRaw ist (vor `set_half_size`).
struct Masse {
    /// Bayer mit ungerader Kante: der Half-Lauf rundet (`open.cpp:1366-1373`).
    rundet: bool,
    xtrans: bool,
}

/// Ruling 17 fuer eine Datei: Full nach Half auf demselben Handle ==
/// frischer `decode(_, Full)`, Editable == `box_downscale(decode(_, Half))`.
fn half_dann_full_wie_frisch(name: &str, path: &Path) -> Masse {
    let (w, h, filters) = lumen_raw::__libraw_sizes(path).expect("LibRaw oeffnet");
    let rundet = filters >= 1000 && (w % 2 == 1 || h % 2 == 1);
    let xtrans = filters == 9;
    eprintln!(
        "{name}: rawdata.sizes {w}x{h}, filters {filters:#x}{}{}",
        if rundet {
            ", Half rundet auf gerade Masse"
        } else {
            ""
        },
        if xtrans { ", X-Trans" } else { "" }
    );
    let open = open_staged(path.to_owned(), OpenOptions::default(), registry());
    let mut editable = None;
    let mut full = None;
    for e in alle(&open) {
        match e {
            StageEvent::Preview { .. } => {}
            StageEvent::Editable { proxy, .. } => editable = Some(proxy),
            StageEvent::Full { image, .. } => full = Some(image),
            StageEvent::Failed(err) => panic!("{name}: {err}"),
        }
    }
    let proxy = editable.unwrap_or_else(|| panic!("{name}: kein Editable"));
    let image = full.unwrap_or_else(|| panic!("{name}: kein Full"));
    let (voll, _) = decode(path, DecodeMode::Full).expect("voller Decode");
    gleich_oder_toleranz(
        &format!("{name} Full"),
        &image,
        &voll,
        path,
        DecodeMode::Full,
    );
    let (halb, _) = decode(path, DecodeMode::Half).expect("Half-Decode");
    let halb = box_downscale(&halb, PROXY_MAX_LONG_EDGE);
    gleich_oder_toleranz(
        &format!("{name} Editable"),
        &proxy,
        &halb,
        path,
        DecodeMode::Half,
    );
    Masse { rundet, xtrans }
}

/// Ruling 17 fuer den ganzen Korpus, auch X-Trans (filters 9, ohne Rundung).
/// Kein Korpus-Sensor hat ungerade Masse; das deckt
/// `half_rundet_ungerade_bayer_masse` ab.
#[test]
fn voll_aus_gleichem_entpacken() {
    let namen = korpus_dekodierbar();
    assert_eq!(namen.len(), KORPUS_DEKODIERBAR, "Manifest: {namen:?}");
    let (mut checked, mut ungerade, mut xtrans) = (0, 0, 0);
    for name in &namen {
        let Some(path) = fixture_oder_skip(name) else {
            continue;
        };
        let m = half_dann_full_wie_frisch(name, &path);
        ungerade += usize::from(m.rundet);
        xtrans += usize::from(m.xtrans);
        checked += 1;
    }
    eprintln!(
        "Ruling 17: {checked} Dateien, {ungerade} mit ungeraden Bayer-Massen, {xtrans} X-Trans"
    );
    if testutil::require_fixtures() {
        assert_eq!(checked, KORPUS_DEKODIERBAR, "geprueft");
        assert_eq!(xtrans, 1, "X-Trans (Fujifilm_X-Pro1.RAF) nicht geprueft");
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

/// Einziger eigener Code im Pfad von Ruling 17: `Handle::set_half_size`
/// rundet ungerade Bayer-Masse nur fuer den Half-Lauf und nimmt das fuer
/// Full zurueck. Kein Korpus-Sensor ist ungerade, daher ein synthetisches DNG
/// mit beiden Kanten ungerade.
#[test]
fn half_rundet_ungerade_bayer_masse() {
    let path = temp_pfad("ungerade.dng");
    std::fs::write(&path, bayer_dng(301, 201)).expect("Temp-Datei");
    let m = half_dann_full_wie_frisch("ungerade.dng", &path);
    let (halb, _) = decode(&path, DecodeMode::Half).expect("Half");
    let (voll, _) = decode(&path, DecodeMode::Full).expect("Full");
    std::fs::remove_file(&path).ok();
    assert!(m.rundet, "Rundungszweig lief nicht");
    eprintln!(
        "ungerade.dng: Half {}x{}, Full {}x{}",
        halb.width, halb.height, voll.width, voll.height
    );
    // Frischer Decode: Half aus den gerundeten Massen, Full ungerundet.
    assert_eq!((halb.width, halb.height), (150, 100), "Half");
    assert_eq!((voll.width, voll.height), (301, 201), "Full");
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
    assert!(z[0] < z[1] && z[1] < z[2], "{z:?}");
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

#[test]
fn fremder_raw_decoder_zweimal() {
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
    assert_eq!((proxy.width, proxy.height), (50, 25));
    assert_eq!((image.width, image.height), (100, 50));
    assert_eq!(
        *aufrufe.lock().expect("lock"),
        [DecodeMode::Half, DecodeMode::Full]
    );
}

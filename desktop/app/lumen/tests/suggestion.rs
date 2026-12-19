//! Smart-Suggestion im Editor (Plan N7 Task 12, Spec „Smart-Suggestion im
//! Editor“): nach dem ersten fertigen Render liest die App die entwickelte
//! Ausgabe zurueck, rechnet die Statistik ausserhalb des UI-Threads und zeigt
//! `preset-suggestion`. `FakeCatalog` + `FakeRenderer`, echte JPEGs.

mod common;

use std::path::Path;

use common::TempDir;
use common::library::{L, echte_bibliothek, jpeg};
use lumen::render::Target;
use lumen::session::{BannerKind, Stage, SuggestPhase};
use lumen::ui::ids;
use lumen_catalog::{PresetBodyState, PresetId, PresetOrigin, PresetRow};
use lumen_core::presets::default_presets;
use lumen_core::suggest_preset::Genre;
use lumen_gpu::ReadbackData;

const PORTRAIT_TEXT: &str = "Sieht aus wie Portrait — Preset anwenden?";

/// JPEG mit EXIF-Brennweite (IFD0 -> ExifIFD -> FocalLength 85/1).
fn jpeg_mit_brennweite(path: &Path, mm: u32) {
    let mut roh = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut roh, 90);
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        40,
        30,
        image::Rgb([90, 90, 90]),
    ))
    .write_with_encoder(enc)
    .unwrap();
    let mut tiff: Vec<u8> = b"II*\0".to_vec();
    tiff.extend_from_slice(&8u32.to_le_bytes());
    // IFD0 bei 8: ein Eintrag ExifIFD-Zeiger (0x8769, LONG) -> 26.
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x8769u16.to_le_bytes());
    tiff.extend_from_slice(&4u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&26u32.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    // ExifIFD bei 26: FocalLength (0x920A, RATIONAL) -> 44.
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x920Au16.to_le_bytes());
    tiff.extend_from_slice(&5u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&44u32.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    tiff.extend_from_slice(&mm.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    assert_eq!(tiff.len(), 52);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&tiff);
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend_from_slice(&u16::try_from(app1.len() + 2).unwrap().to_be_bytes());
    out.extend_from_slice(&app1);
    out.extend_from_slice(&roh[2..]);
    std::fs::write(path, out).unwrap();
}

/// Einfarbige Ausgabe (Portrait-Statistik bei 85 mm: r > g, r - b > 0,03,
/// Median 0,35..0,7).
fn ausgabe(rgb: [u8; 3]) -> ReadbackData {
    let (w, h) = (64u32, 48u32);
    ReadbackData {
        width: w,
        height: h,
        rgba: (0..w * h)
            .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
            .collect(),
    }
}

const PORTRAIT: [u8; 3] = [180, 130, 110];
const NEUTRAL: [u8; 3] = [120, 120, 120];

struct T {
    l: L,
    dir: TempDir,
}

/// Bibliothek mit `n` echten JPEGs, alle mit Brennweite 85 mm (Katalog).
fn aufbau(name: &str, n: i64) -> T {
    let dir = TempDir::new(name);
    let l = echte_bibliothek(&dir, n, |r| r.focal_len = Some(85.0));
    T { l, dir }
}

impl T {
    fn oeffne(&mut self, id: i64) {
        self.l.oeffne_editor(id);
    }

    fn anfragen(&self) -> Vec<Target> {
        self.l.render.stats_readback_requests()
    }

    fn warte_anfrage(&mut self, n: usize) {
        self.l.warte(&format!("{n} Statistik-Readbacks"), |l| {
            l.render.stats_readback_requests().len() >= n
        });
        assert_eq!(self.anfragen().len(), n);
    }

    fn warte_fertig(&mut self) {
        self.l.warte("Vorschlag gerechnet", |l| {
            l.a()
                .session()
                .is_some_and(|s| matches!(s.suggest, SuggestPhase::Done(_)))
        });
        self.l.laufen(1);
    }

    fn banner(&self) -> Option<String> {
        self.l
            .a()
            .banners()
            .iter()
            .find(|b| b.kind == BannerKind::Suggestion)
            .map(|b| b.text.clone())
    }

    fn antworte_liste(&mut self, presets: Vec<PresetRow>) {
        self.l.antworte_presets(presets);
    }
}

fn defaults() -> Vec<PresetRow> {
    default_presets()
        .presets
        .iter()
        .enumerate()
        .map(|(i, d)| PresetRow {
            id: PresetId(i as i64 + 1),
            name: d.name.clone(),
            origin: PresetOrigin::Default,
            builtin_key: Some(d.key.clone()),
            body: PresetBodyState::Ok(d.body.clone()),
            created_at: 0,
            updated_at: 0,
            remote: None,
        })
        .collect()
}

/// Bild offen, Portrait-Banner steht.
fn mit_banner(name: &str) -> T {
    let mut t = aufbau(name, 2);
    t.oeffne(1);
    t.warte_anfrage(1);
    t.l.render.script_stats_readback(Ok(ausgabe(PORTRAIT)));
    t.warte_fertig();
    assert_eq!(t.banner().as_deref(), Some(PORTRAIT_TEXT));
    t
}

#[test]
fn banner_aus_readback_der_ausgabe() {
    let mut t = aufbau("t12-s-banner", 1);
    t.oeffne(1);
    t.warte_anfrage(1);
    // Gelesen wird die entwickelte Ausgabe (`out_full`), nicht der Proxy.
    assert_eq!(t.anfragen(), vec![Target::Full]);
    assert!(
        t.l.render.readback_requests().is_empty(),
        "Auto-Ton-Readback bleibt frei"
    );
    assert!(!t.l.a().auto_busy(), "Auto-Knoepfe bleiben an");
    assert_eq!(t.banner(), None, "erst nach der Statistik");
    t.l.render.script_stats_readback(Ok(ausgabe(PORTRAIT)));
    t.warte_fertig();
    assert_eq!(
        t.l.a().session().unwrap().suggest,
        SuggestPhase::Done(Some(Genre::Portrait))
    );
    assert_eq!(t.banner().as_deref(), Some(PORTRAIT_TEXT));
    assert!(t.l.gibt(ids::PRESET_SUGGESTION));
    assert!(t.l.gibt(ids::PRESET_SUGGESTION_APPLY));
    assert!(t.l.gibt(ids::PRESET_SUGGESTION_DISMISS));
    assert_eq!(
        t.l.text(ids::PRESET_SUGGESTION_DISMISS),
        "Vorschlag ausblenden"
    );
    // Spaetere Renders fragen nicht noch einmal.
    t.l.app()
        .set_adjustment(lumen_core::adjustments::AdjustmentKey::Exposure, 0.3);
    t.l.laufen(5);
    assert_eq!(t.anfragen().len(), 1);
}

#[test]
fn lose_datei_brennweite_aus_exif() {
    let mut t = aufbau("t12-s-lose", 1);
    let mit = t.dir.join("lose85.jpg");
    jpeg_mit_brennweite(&mit, 85);
    t.l.app().open(mit.clone());
    t.l.warte("lose Datei bearbeitbar", |l| {
        l.a()
            .session()
            .is_some_and(|s| s.path.ends_with("lose85.jpg"))
            && l.a().stage() == Stage::Editable
    });
    assert_eq!(
        t.l.a()
            .session()
            .unwrap()
            .meta
            .as_ref()
            .and_then(|m| m.focal_len),
        Some(85.0)
    );
    t.warte_anfrage(1);
    t.l.render.script_stats_readback(Ok(ausgabe(PORTRAIT)));
    t.warte_fertig();
    assert_eq!(t.banner().as_deref(), Some(PORTRAIT_TEXT));
    // Ohne Brennweite: dieselbe Statistik ergibt, was `suggest_genre` ohne
    // Brennweite sagt (hier nichts).
    let ohne = t.dir.join("ohne.jpg");
    jpeg(&ohne);
    t.l.app().open(ohne);
    t.l.warte("zweite Datei bearbeitbar", |l| {
        l.a()
            .session()
            .is_some_and(|s| s.path.ends_with("ohne.jpg"))
            && l.a().stage() == Stage::Editable
    });
    t.warte_anfrage(2);
    t.l.render.script_stats_readback(Ok(ausgabe(PORTRAIT)));
    t.warte_fertig();
    let erwartet = lumen_core::suggest_preset::suggest_genre(
        &lumen_core::suggest_preset::SuggestionInput::from_stats(
            None,
            &lumen_core::auto_adjust::analyze_pixels(&ausgabe(PORTRAIT).rgba[..4 * 64]).unwrap(),
        ),
    );
    assert_eq!(erwartet, None);
    assert_eq!(t.l.a().session().unwrap().suggest, SuggestPhase::Done(None));
    assert_eq!(t.banner(), None);
}

#[test]
fn anwenden_per_builtin_key() {
    let mut t = mit_banner("t12-s-key");
    t.l.klick_id(ids::PRESET_SUGGESTION_APPLY);
    let mut v = defaults();
    let portrait = v
        .iter_mut()
        .find(|p| p.builtin_key.as_deref() == Some("portrait"))
        .unwrap();
    portrait.name = "Mein Portrait".into();
    let id = portrait.id;
    let PresetBodyState::Ok(body) = portrait.body.clone() else {
        unreachable!()
    };
    t.antworte_liste(v);
    assert_eq!(t.l.a().loaded_preset_id(), Some(id));
    let a = &t.l.a().state().adjustments;
    assert_eq!(a.exposure, body.adjustments.exposure);
    assert_eq!(a.contrast, body.adjustments.contrast);
    assert_eq!(a.saturation, body.adjustments.saturation);
    assert_eq!(t.banner(), None, "Banner weg nach Anwenden");
}

#[test]
fn geloescht_fehlertext() {
    let mut t = mit_banner("t12-s-weg");
    t.l.klick_id(ids::PRESET_SUGGESTION_APPLY);
    let v: Vec<PresetRow> = defaults()
        .into_iter()
        .filter(|p| p.name != "Portrait")
        .collect();
    t.antworte_liste(v);
    assert_eq!(t.l.a().loaded_preset_id(), None);
    assert!(
        t.l.a().banners().iter().any(|b| b.kind == BannerKind::Error
            && b.text
                == "Vorgeschlagenes Preset „Portrait\" nicht gefunden — vermutlich umbenannt oder gelöscht."),
        "{:?}",
        t.l.a().banners()
    );
    // Per Name gefunden, wenn der Schluessel fehlt (umbenannt zurueck).
    let mut t = mit_banner("t12-s-name");
    t.l.klick_id(ids::PRESET_SUGGESTION_APPLY);
    let mut v = defaults();
    for p in &mut v {
        p.builtin_key = None;
    }
    let id = v.iter().find(|p| p.name == "Portrait").unwrap().id;
    t.antworte_liste(v);
    assert_eq!(t.l.a().loaded_preset_id(), Some(id));
}

#[test]
fn ausblenden_bis_naechstes_bild() {
    let mut t = mit_banner("t12-s-aus");
    t.l.klick_id(ids::PRESET_SUGGESTION_DISMISS);
    assert_eq!(t.banner(), None);
    t.l.app()
        .set_adjustment(lumen_core::adjustments::AdjustmentKey::Exposure, 0.3);
    t.l.laufen(5);
    assert_eq!(t.banner(), None, "bleibt aus");
    assert_eq!(t.anfragen().len(), 1);
    t.oeffne(2);
    t.warte_anfrage(2);
    t.l.render.script_stats_readback(Ok(ausgabe(PORTRAIT)));
    t.warte_fertig();
    assert_eq!(t.banner().as_deref(), Some(PORTRAIT_TEXT), "naechstes Bild");
}

#[test]
fn alte_generation_verworfen() {
    let mut t = aufbau("t12-s-alt", 2);
    t.oeffne(1);
    t.warte_anfrage(1);
    // Wechsel, bevor die Ausgabe von Bild 1 zurueck ist: deren Antwort
    // gehoert nicht zu Bild 2.
    t.oeffne(2);
    t.l.render.script_stats_readback(Ok(ausgabe(PORTRAIT)));
    t.l.laufen(10);
    assert_eq!(t.banner(), None, "Portrait von Bild 1 verworfen");
    t.warte_anfrage(2);
    t.l.render.script_stats_readback(Ok(ausgabe(NEUTRAL)));
    t.warte_fertig();
    assert_eq!(t.l.a().session().unwrap().suggest, SuggestPhase::Done(None));
    assert_eq!(t.banner(), None);
}

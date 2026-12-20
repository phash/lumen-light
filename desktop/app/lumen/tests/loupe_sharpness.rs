//! Schaerfe-Overlay in Lupe und Vergleich (Plan N7 Task 7c, Spec
//! „Schärfe-Overlay“): Knopf und Menue, Messung nur auf `Full` nach sigma
//! (auch beim dritten Nachbarn, einmal je Bild), Overlay nur bei Bedarf,
//! beim Blaettern ohne Develop, Legende, Kachel-Maske im Zoom, gleiche Skala
//! im Vergleich, Zustand nicht in `settings.toml`. `FakeCatalog`,
//! `FakeRenderer`, `FakeLoupeOpen`; Taste `S` und Status je Fehlerursache
//! seit Task 8.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::TempDir;
use common::fake_catalog::Call;
use common::library::{Aufbau, L, bibliothek_mit, zeile};
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use lumen::loupe::{FakeLoupeOpen, LoupeImage, LoupeOpenEvent, OpenedFrom, SharpnessView};
use lumen::render::fake::fake_sharpness_map;
use lumen::render::{PreparedKind, RenderSlot};
use lumen::ui::ids;
use lumen_catalog::{CatalogEvent, EditRow, ImageId};
use lumen_core::editor::keys::cmd;
use lumen_gpu::OverlayMode;
use lumen_raw::{RawMeta, Rgb16Image};

// ----- Helfer -----

struct T {
    l: L,
    open: FakeLoupeOpen,
}

fn lupe(n: i64) -> T {
    lupe_mit(n, Aufbau::default())
}

fn lupe_mit(n: i64, mut a: Aufbau) -> T {
    let open = FakeLoupeOpen::default();
    let o2 = open.clone();
    let alt = a.deps;
    a.deps = Box::new(move |d| {
        alt(d);
        d.loupe_open = Some(Box::new(o2));
    });
    T {
        l: bibliothek_mit(n, a),
        open,
    }
}

/// Bild `w` x `h` mit dem Wert `v` in jedem Kanal (die Attrappe der
/// Messung leitet ihre Heatmap aus dem ersten Pixel ab).
fn bild(w: u32, h: u32, v: u16) -> Arc<Rgb16Image> {
    Arc::new(Rgb16Image {
        width: w,
        height: h,
        data: vec![v; (w * h * 3) as usize],
    })
}

/// Wert des vollen Decodes je Bild (unterscheidet die Messauftraege).
fn wert(id: i64) -> u16 {
    u16::try_from(id).unwrap() * 1_000
}

impl T {
    fn oeffne(&mut self, id: i64) {
        self.l.app().open_loupe(ImageId(id), OpenedFrom::Button);
        self.l.laufen(1);
    }

    fn aktuell(&self) -> Option<i64> {
        self.l.a().loupe().map(|v| v.state.current)
    }

    fn bild<X>(&self, id: i64, f: impl FnOnce(&LoupeImage) -> X) -> Option<X> {
        self.l.a().loupe().and_then(|v| v.image(id)).map(f)
    }

    fn platz(&self, id: i64) -> RenderSlot {
        self.l
            .a()
            .loupe()
            .and_then(|v| v.slot_of(id))
            .expect("Bild im Fenster")
    }

    fn ansicht(&mut self, c: &str) {
        self.l.app().dispatch(c);
        self.l.laufen(1);
    }

    /// Letzte Generation eines Decode-Auftrags mit `id`.
    fn generation(&self, id: i64) -> u64 {
        self.open
            .requests()
            .into_iter()
            .rev()
            .find(|(w, _)| w.iter().flatten().any(|e| e.0 == id))
            .map(|(_, g)| g)
            .expect("Decode beauftragt")
    }

    /// Antwort auf das letzte `read_edit` des Bildes.
    fn edit(&mut self, id: i64, row: Option<EditRow>) {
        let req = self
            .l
            .fake
            .calls()
            .iter()
            .rev()
            .find_map(|c| match c {
                Call::ReadEdit(i, r) if i.0 == id => Some(*r),
                _ => None,
            })
            .expect("read_edit gestellt");
        self.l.fake.push(CatalogEvent::EditRead {
            req,
            id: ImageId(id),
            row: row.map(Box::new),
        });
        self.l.laufen(1);
    }

    fn proxy_event(&mut self, id: i64) {
        let generation = self.generation(id);
        self.open.push(LoupeOpenEvent::Editable {
            id,
            generation,
            proxy: bild(300, 200, 30_000),
            meta: RawMeta::default(),
        });
    }

    /// Proxy eines Lupenbildes; das aktuelle bis zum Live-Bild.
    fn proxy(&mut self, id: i64) {
        self.proxy_event(id);
        self.l.warte("Proxy angekommen", |l| {
            l.a().loupe().is_some_and(|v| {
                v.image(id)
                    .is_some_and(|i| i.proxy.is_some() && (v.img.id != id || i.live))
            })
        });
    }

    /// `Full` (3000 x 2000, Wert je Bild) ohne zu warten.
    fn full(&mut self, id: i64) {
        let generation = self.generation(id);
        self.open.push(LoupeOpenEvent::Full {
            id,
            generation,
            full: bild(3000, 2000, wert(id)),
        });
    }

    fn warte_messung(&mut self, id: i64) {
        self.l.warte("Schaerfemessung", |l| {
            l.a()
                .loupe()
                .and_then(|v| v.image(id))
                .is_some_and(|i| i.sharp.map.is_some())
        });
        self.l.laufen(1);
    }

    /// Lupe auf `id` mit Edit, Live-Bild, `Full` und Messung.
    fn bereit(&mut self, id: i64) {
        self.oeffne(id);
        self.edit(id, None);
        self.proxy(id);
        self.full(id);
        self.warte_messung(id);
    }

    fn overlays(&self, s: RenderSlot) -> u64 {
        self.l.render.overlay_calls(s)
    }

    fn overlays_alle(&self) -> u64 {
        [0, 1, 2]
            .map(|k| self.overlays(RenderSlot::Loupe(k)))
            .iter()
            .sum::<u64>()
            + self.overlays(RenderSlot::Tile)
    }

    fn develop_lupe(&self) -> u64 {
        (0..3)
            .map(|k| self.l.render.develop_calls(RenderSlot::Loupe(k)))
            .sum()
    }

    fn erste_pixel(&self) -> Vec<u16> {
        let mut v: Vec<u16> = self
            .l
            .render
            .sharpness_jobs()
            .iter()
            .map(|j| j.first)
            .collect();
        v.sort_unstable();
        v
    }
}

// ----- Knopf, Menue, Zustand -----

#[test]
fn knopf_schaltet_reihum() {
    let mut t = lupe(3);
    t.oeffne(1);
    assert_eq!(t.l.text(ids::LOUPE_SHARPNESS), "Schärfe: Aus");
    assert!(!t.l.gedrueckt(ids::LOUPE_SHARPNESS));
    for (name, ansage) in [
        ("Schärfe: Kanten", "Schärfe: Kanten"),
        ("Schärfe: Heatmap", "Schärfe: Heatmap"),
        ("Schärfe: Aus", "Schärfe aus"),
    ] {
        t.l.klick_id(ids::LOUPE_SHARPNESS);
        t.l.laufen(1);
        assert_eq!(t.l.text(ids::LOUPE_SHARPNESS), name);
        assert_eq!(t.l.ansage(), ansage);
    }
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Off);
    t.l.klick_id(ids::LOUPE_SHARPNESS);
    t.l.laufen(1);
    assert!(t.l.gedrueckt(ids::LOUPE_SHARPNESS), "an = aria-pressed");
    let titel = common::by_test_id(&t.l.h, ids::LOUPE_SHARPNESS)
        .accesskit_node()
        .description()
        .unwrap_or_default();
    assert_eq!(titel, "Schärfe-Anzeige umschalten (S)");
}

#[test]
fn menue_radio_setzt_modus() {
    let mut t = lupe(3);
    let radios = |t: &T| {
        t.l.a()
            .menu_model()
            .entries(lumen::ui::Menu::View)
            .iter()
            .filter(|e| e.submenu == Some("Schärfe-Anzeige"))
            .map(|e| (e.id, e.title, e.radio, e.enabled))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        radios(&t),
        vec![
            (
                cmd::LOUPE_SHARPNESS_SET_OFF,
                "Schärfe: Aus",
                Some(true),
                true
            ),
            (
                cmd::LOUPE_SHARPNESS_SET_EDGES,
                "Schärfe: Kanten",
                Some(false),
                true
            ),
            (
                cmd::LOUPE_SHARPNESS_SET_HEATMAP,
                "Schärfe: Heatmap",
                Some(false),
                true
            ),
        ]
    );
    // Ueber das Menue „Ansicht → Schärfe-Anzeige → Schärfe: Heatmap“.
    t.l.klick_id(ids::MENU_VIEW);
    t.l.laufen(1);
    let p = t.l.h.get_by_label("Schärfe-Anzeige").rect().center();
    t.l.klick_mit(p, Modifiers::NONE, false);
    t.l.laufen(1);
    let p = t.l.h.get_by_label("Schärfe: Heatmap").rect().center();
    t.l.klick_mit(p, Modifiers::NONE, false);
    t.l.laufen(2);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Heatmap);
    assert_eq!(t.l.ansage(), "Schärfe: Heatmap");
    let an: Vec<Option<bool>> = radios(&t).iter().map(|r| r.2).collect();
    assert_eq!(an, vec![Some(false), Some(false), Some(true)]);
    // Befehl direkt; gleicher Zustand nochmal = keine neue Ansage.
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Edges);
    assert_eq!(t.l.ansage(), "Schärfe: Kanten");
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_OFF);
    assert_eq!(t.l.ansage(), "Schärfe aus");
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_OFF);
    assert_eq!(t.l.ansage(), "Schärfe aus", "keine Wiederholung");
    // Die Lupe zeigt denselben Zustand.
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_HEATMAP);
    t.oeffne(1);
    assert_eq!(t.l.text(ids::LOUPE_SHARPNESS), "Schärfe: Heatmap");
}

#[test]
fn neustart_aus() {
    let dir = TempDir::new("schaerfe-neustart");
    let pfad = dir.join("settings.toml");
    let aufbau = |p: std::path::PathBuf| Aufbau {
        deps: Box::new(move |d| {
            common::onboarding_fertig(&p);
            d.settings_path = Some(p)
        }),
        ..Aufbau::default()
    };
    let mut t = lupe_mit(3, aufbau(pfad.clone()));
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_HEATMAP);
    // Eine echte Einstellung aendern, damit `settings.toml` geschrieben wird.
    t.ansicht(cmd::LIBRARY_AUTO_ADVANCE);
    t.l.spaeter(5_000);
    // `onboarding_fertig` legt die Datei schon vorher an: warten, bis der
    // Kurzlaeufer `lumen-settings` den neuen Stand geschrieben hat (atomar).
    t.l.warte("settings.toml geschrieben", |_| {
        std::fs::read_to_string(&pfad).is_ok_and(|s| s.contains("auto_advance"))
    });
    let text = std::fs::read_to_string(&pfad).unwrap();
    let klein = text.to_lowercase();
    assert!(
        !klein.contains("sharp") && !klein.contains("schaerfe") && !klein.contains("schärfe"),
        "kein Schaerfe-Schluessel: {text}"
    );
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Heatmap);
    drop(t);
    let mut neu = lupe_mit(3, aufbau(pfad.clone()));
    assert_eq!(neu.l.a().sharpness_view(), SharpnessView::Off);
    neu.oeffne(1);
    assert_eq!(neu.l.text(ids::LOUPE_SHARPNESS), "Schärfe: Aus");
}

#[test]
fn legende_nur_bei_heatmap() {
    let mut t = lupe(3);
    t.oeffne(1);
    assert!(!t.l.gibt(ids::LOUPE_SHARPNESS_LEGEND));
    t.l.klick_id(ids::LOUPE_SHARPNESS);
    t.l.laufen(1);
    assert!(
        !t.l.gibt(ids::LOUPE_SHARPNESS_LEGEND),
        "Kanten ohne Legende"
    );
    t.l.klick_id(ids::LOUPE_SHARPNESS);
    t.l.laufen(1);
    assert!(t.l.gibt(ids::LOUPE_SHARPNESS_LEGEND), "Heatmap mit Legende");
    for text in ["unscharf", "scharf", "keine Struktur"] {
        assert!(
            t.l.text(ids::LOUPE_SHARPNESS_LEGEND).contains(text),
            "{text}"
        );
    }
    // Unten rechts in der Bildflaeche.
    let legende = common::by_test_id(&t.l.h, ids::LOUPE_SHARPNESS_LEGEND).rect();
    let weiter = common::by_test_id(&t.l.h, ids::LOUPE_NEXT).rect();
    assert!(legende.center().x > weiter.center().x - 200.0);
    assert!(legende.center().y > weiter.center().y);
    t.l.klick_id(ids::LOUPE_SHARPNESS);
    t.l.laufen(1);
    assert!(!t.l.gibt(ids::LOUPE_SHARPNESS_LEGEND), "aus ohne Legende");
}

// ----- Messung -----

#[test]
fn kein_overlay_vor_full() {
    let mut t = lupe(1);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.oeffne(1);
    let generation = t.generation(1);
    t.open.push(LoupeOpenEvent::Preview {
        id: 1,
        generation,
        width: 4,
        height: 3,
        rgba: vec![128; 4 * 3 * 4],
    });
    t.edit(1, None);
    t.proxy(1);
    t.l.laufen(3);
    assert!(t.bild(1, |i| i.live).unwrap(), "Live-Bild ohne Full");
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 0, "kein Overlay vor Full");
    assert!(t.l.render.sharpness_jobs().is_empty(), "nie aus dem Proxy");
    assert_eq!(
        t.l.text(ids::LOUPE_SHARPNESS_STATUS),
        "Schärfe wird gemessen …"
    );
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [false, false]);
    t.full(1);
    t.warte_messung(1);
    t.l.laufen(1);
    assert_eq!(t.erste_pixel(), vec![wert(1)], "gemessen auf Full");
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 1);
    assert!(t.l.a().__overlay_texture(RenderSlot::Loupe(0)).is_some());
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [true, false]);
    assert!(!t.l.gibt(ids::LOUPE_SHARPNESS_STATUS), "Status weg");
    // Messzeit je Bild fuer die Diagnose.
    assert_eq!(
        t.l.a()
            .sharpness_diag()
            .sharpness_ms
            .iter()
            .map(|e| e.0)
            .collect::<Vec<_>>(),
        vec![1]
    );
    // Die Overlay-Groesse folgt der Ausgabe des Platzes.
    let log = t.l.render.overlay_log();
    assert_eq!(log[0].mode, OverlayMode::Edges);
    assert_eq!(
        Some(log[0].size),
        t.l.a().__slot_texture(RenderSlot::Loupe(0)).map(|x| x.1)
    );
}

#[test]
fn nicht_messbar_bei_decode_fehler() {
    let mut z = HashMap::new();
    let mut r = zeile(2);
    r.missing = true;
    z.insert(2, r);
    let mut t = lupe_mit(
        3,
        Aufbau {
            zeilen: z,
            ..Aufbau::default()
        },
    );
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.oeffne(1);
    let generation = t.generation(1);
    t.open.push(LoupeOpenEvent::Failed {
        id: 1,
        generation,
        err: "kaputt".to_owned(),
    });
    t.l.laufen(2);
    assert_eq!(
        t.l.text(ids::LOUPE_SHARPNESS_STATUS),
        "Schärfe nicht messbar – Original nicht verfügbar"
    );
    assert!(!t.l.aus(ids::LOUPE_SHARPNESS), "Knopf bleibt bedienbar");
    t.l.klick_id(ids::LOUPE_SHARPNESS);
    t.l.laufen(1);
    assert_eq!(t.l.text(ids::LOUPE_SHARPNESS), "Schärfe: Heatmap");
    // Datei fehlt.
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(2));
    assert_eq!(
        t.l.text(ids::LOUPE_SHARPNESS_STATUS),
        "Schärfe nicht messbar – Original nicht verfügbar"
    );
    assert_eq!(t.overlays_alle(), 0);
    // Aus: kein Status.
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_OFF);
    assert!(!t.l.gibt(ids::LOUPE_SHARPNESS_STATUS));
}

#[test]
fn messung_nach_noise_auch_fuer_dritten_nachbarn() {
    let mut t = lupe(9);
    t.oeffne(5);
    t.l.render.hold_noise(true);
    for id in [4, 5, 6] {
        t.full(id);
    }
    t.l.laufen(2);
    t.l.warte("Noise-Auftrag begonnen", |l| {
        !l.render.noise_jobs().is_empty()
    });
    t.l.laufen(2);
    assert!(
        t.l.render.sharpness_jobs().is_empty(),
        "Messung erst nach sigma"
    );
    // Der dritte Nachbar hat `Full` als Rolle schon abgegeben, haelt es
    // aber fuer die Messung.
    let mut behalten = t.l.a().loupe().unwrap().kept_full();
    behalten.sort_unstable();
    assert_eq!(behalten, vec![5, 6]);
    assert_eq!(t.bild(4, |i| i.sharp.full.is_some()), Some(true));
    t.l.render.hold_noise(false);
    for id in [4, 5, 6] {
        t.warte_messung(id);
    }
    assert_eq!(t.erste_pixel(), vec![wert(4), wert(5), wert(6)]);
    // Nach dem Auftrag haelt das Bild `Full` nicht mehr fuer die Messung.
    assert_eq!(t.bild(4, |i| i.sharp.full.is_some()), Some(false));
    assert_eq!(t.bild(4, |i| i.full.is_some()), Some(false));
    // Kanten auf Proxy-Kante (ohne Proxy hoechstens 2560).
    for j in t.l.render.sharpness_jobs() {
        assert_eq!(j.size, [3000, 2000]);
        assert_eq!(j.edges_long_edge, 2560);
    }
}

#[test]
fn messung_nur_einmal_je_bild() {
    let mut t = lupe(2);
    t.oeffne(1);
    t.edit(1, None);
    t.proxy(1);
    t.proxy(2);
    t.full(1);
    t.full(2);
    t.warte_messung(1);
    t.warte_messung(2);
    assert_eq!(t.erste_pixel(), vec![wert(1), wert(2)]);
    // Proxy-Kante 300.
    assert!(
        t.l.render
            .sharpness_jobs()
            .iter()
            .all(|j| j.edges_long_edge == 300)
    );
    for c in [
        cmd::LOUPE_NEXT,
        cmd::LOUPE_PREV,
        cmd::LOUPE_NEXT,
        cmd::LOUPE_PREV,
    ] {
        t.l.app().dispatch(c);
        t.l.laufen(2);
    }
    assert_eq!(t.aktuell(), Some(1));
    // Neuer Decode desselben Bildes (z. B. fuer den Zoom): keine neue Messung.
    t.full(1);
    t.l.laufen(5);
    assert_eq!(t.l.render.sharpness_jobs().len(), 2, "einmal je Bild");
}

// ----- Overlay -----

#[test]
fn overlay_nur_bei_bedarf() {
    let mut t = lupe(1);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.bereit(1);
    t.l.laufen(3);
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 1);
    // Bewertung: kein neuer Overlay-Pass.
    t.l.klick_id("loupe-star-3");
    t.l.laufen(4);
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 1, "Bewertung ohne Pass");
    // Umschalten: genau einer.
    t.l.klick_id(ids::LOUPE_SHARPNESS);
    t.l.laufen(4);
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 2, "Umschalten = ein Pass");
    assert_eq!(
        t.l.render.overlay_log().last().map(|c| c.mode),
        Some(OverlayMode::Heatmap)
    );
    // Aus: Overlay frei, kein Pass; wieder an: ein Pass.
    t.l.klick_id(ids::LOUPE_SHARPNESS);
    t.l.laufen(2);
    assert!(t.l.a().__overlay_texture(RenderSlot::Loupe(0)).is_none());
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [false, false]);
    t.l.klick_id(ids::LOUPE_SHARPNESS);
    t.l.laufen(3);
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 3);
}

#[test]
fn blaettern_mit_overlay_ohne_develop() {
    let mut t = lupe(9);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.oeffne(5);
    t.edit(5, None);
    t.proxy(5);
    t.edit(6, None);
    t.proxy(6);
    t.full(5);
    t.full(6);
    t.warte_messung(5);
    t.warte_messung(6);
    let n6 = t.platz(6);
    t.l.warte("Overlay des Nachbarn beim Vorab-Entwickeln", |l| {
        l.render.overlay_calls(n6) >= 1
    });
    t.l.laufen(2);
    assert!(t.l.a().__overlay_texture(n6).is_some());
    assert_eq!(t.overlays(n6), 1);
    let (dev, ov) = (t.develop_lupe(), t.overlays_alle());
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.step();
    assert_eq!(t.aktuell(), Some(6));
    assert_eq!(t.develop_lupe(), dev, "kein Develop im Blaetter-Frame");
    assert_eq!(t.overlays_alle(), ov, "kein Overlay-Pass im Blaetter-Frame");
    assert!(t.l.a().__overlay_texture(RenderSlot::Loupe(0)).is_some());
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [true, false]);
}

#[test]
fn modus_bleibt_beim_blaettern_und_im_vergleich() {
    let mut t = lupe(4);
    t.oeffne(1);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_HEATMAP);
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.l.text(ids::LOUPE_SHARPNESS), "Schärfe: Heatmap");
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(2);
    assert!(!t.l.a().loupe_is_open());
    t.l.klick_kachel(1, Modifiers::COMMAND);
    t.l.klick_kachel(3, Modifiers::COMMAND);
    t.l.laufen(1);
    t.l.klick_id(ids::COMPARE_OPEN);
    t.l.laufen(2);
    assert!(t.l.a().library_compare().is_some());
    assert_eq!(t.l.text(ids::COMPARE_SHARPNESS), "Schärfe: Heatmap");
    assert!(t.l.gibt(ids::COMPARE_SHARPNESS_LEGEND));
    vergleich_bereit(&mut t, [1, 3]);
    for k in 0..2 {
        assert!(
            t.l.a().__overlay_texture(RenderSlot::Loupe(k)).is_some(),
            "Overlay Bild {k}"
        );
    }
    // Knopf im Vergleich schaltet denselben Zustand.
    t.l.klick_id(ids::COMPARE_SHARPNESS);
    t.l.laufen(1);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Off);
    assert_eq!(t.l.ansage(), "Schärfe aus");
    assert!(!t.l.gibt(ids::COMPARE_SHARPNESS_LEGEND));
}

/// Vergleich: Edit, Proxy, `Full` und Messung beider Bilder.
fn vergleich_bereit(t: &mut T, paar: [i64; 2]) {
    for id in paar {
        let req =
            t.l.fake
                .calls()
                .iter()
                .rev()
                .find_map(|c| match c {
                    Call::ReadEdit(i, r) if i.0 == id => Some(*r),
                    _ => None,
                })
                .expect("read_edit");
        t.l.fake.push(CatalogEvent::EditRead {
            req,
            id: ImageId(id),
            row: None,
        });
        t.proxy_event(id);
        t.full(id);
    }
    t.l.warte("beide live und gemessen", |l| {
        l.a()
            .library_compare()
            .is_some_and(|c| c.images.iter().all(|i| i.live && i.sharp.map.is_some()))
    });
    t.l.laufen(3);
}

#[test]
fn vergleich_gleiche_skala() {
    let mut t = lupe(4);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_HEATMAP);
    t.l.klick_kachel(2, Modifiers::COMMAND);
    t.l.klick_kachel(4, Modifiers::COMMAND);
    t.l.laufen(1);
    t.l.klick_id(ids::COMPARE_OPEN);
    t.l.laufen(2);
    vergleich_bereit(&mut t, [2, 4]);
    let log = t.l.render.overlay_log();
    let von = |s: RenderSlot| {
        log.iter()
            .rev()
            .find(|c| c.slot == s)
            .cloned()
            .expect("Overlay-Aufruf")
    };
    let (a, b) = (von(RenderSlot::Loupe(0)), von(RenderSlot::Loupe(1)));
    assert_eq!(
        (a.mode, b.mode),
        (OverlayMode::Heatmap, OverlayMode::Heatmap)
    );
    // Jede Messung geht unveraendert an den Pass: die Farbskala ist die
    // feste `HEAT_LO`..`HEAT_HI` im Shader, nicht je Bild auf 0..1 normiert.
    let leer = lumen_gpu::NoiseModel {
        sigma: [[0.0; 8]; 3],
        ref_long_edge: 3000,
    };
    let erwartet = |id: i64| fake_sharpness_map(&bild(3000, 2000, wert(id)), &leer, 300).heat;
    assert_eq!(a.heat, erwartet(2));
    assert_eq!(b.heat, erwartet(4));
    assert_ne!(
        a.heat, b.heat,
        "verschieden scharfe Bilder bleiben verschieden"
    );
    let max = |h: &[f32]| h.iter().copied().fold(f32::MIN, f32::max);
    assert!(max(&a.heat) < max(&b.heat));
    assert!(
        (max(&a.heat) - 1.0).abs() > 0.1,
        "nicht auf 1 normiert: {}",
        max(&a.heat)
    );
}

#[test]
fn zoom_nutzt_kachel_maske() {
    let mut t = lupe(1);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.bereit(1);
    t.l.laufen(2);
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 1);
    t.l.render.hold_tile(true);
    t.l.klick_id(ids::LOUPE_ZOOM_TOGGLE);
    t.l.laufen(2);
    t.l.warte("Kachel-Auftrag", |l| !l.render.tile_jobs().is_empty());
    assert_eq!(t.l.render.tile_masks(), vec![true], "mit Maskenauftrag");
    t.l.laufen(1);
    // Bis zur Kachel: die verkleinerte Maske ueber dem Basisbild, nie keine.
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [true, false]);
    t.l.render.hold_tile(false);
    t.l.warte("Kachel gerendert", |l| {
        l.render.develop_calls(RenderSlot::Tile) >= 1
    });
    t.l.laufen(2);
    assert_eq!(t.overlays(RenderSlot::Tile), 1);
    let kachel =
        t.l.render
            .overlay_log()
            .into_iter()
            .rfind(|c| c.slot == RenderSlot::Tile)
            .unwrap();
    assert!(kachel.tile_mask, "Kachel-Maske in voller Aufloesung");
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [true, true]);
    // Aus und wieder an im Zoom: das Kachel-Overlay entsteht neu, mit der
    // schon gemessenen Kachel-Maske, ohne neuen Kachel-Auftrag.
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_OFF);
    t.l.laufen(2);
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [false, false]);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_HEATMAP);
    t.l.laufen(2);
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [true, true]);
    let kachel =
        t.l.render
            .overlay_log()
            .into_iter()
            .rfind(|c| c.slot == RenderSlot::Tile)
            .unwrap();
    assert_eq!(
        (kachel.mode, kachel.tile_mask),
        (OverlayMode::Heatmap, true)
    );
    assert_eq!(t.l.render.tile_jobs().len(), 1, "keine neue Kachel");
}

#[test]
fn zoom_maske_nach_einschalten() {
    let mut t = lupe(1);
    t.bereit(1);
    t.l.klick_id(ids::LOUPE_ZOOM_TOGGLE);
    t.l.laufen(2);
    t.l.warte("Kachel gerendert", |l| {
        l.render.develop_calls(RenderSlot::Tile) >= 1
    });
    t.l.laufen(1);
    assert_eq!(t.l.render.tile_masks(), vec![false], "aus: ohne Maske");
    assert_eq!(t.overlays_alle(), 0);
    // An im Zoom: sofort die verkleinerte Maske (Basis und alte Kachel),
    // dazu eine neue Kachel mit Kachel-Maske.
    t.l.render.hold_tile(true);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.l.laufen(1);
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [true, true], "nie keine");
    let erste =
        t.l.render
            .overlay_log()
            .into_iter()
            .rfind(|c| c.slot == RenderSlot::Tile)
            .unwrap();
    assert!(!erste.tile_mask, "verkleinerte Maske bis zur Kachel-Maske");
    t.l.warte("Kachel-Auftrag mit Maske", |l| {
        l.render.tile_masks().len() == 2
    });
    assert_eq!(t.l.render.tile_masks(), vec![false, true]);
    t.l.render.hold_tile(false);
    t.l.warte("Kachel mit Maske", |l| {
        l.render
            .overlay_log()
            .iter()
            .any(|c| c.slot == RenderSlot::Tile && c.tile_mask)
    });
    t.l.laufen(1);
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [true, true]);
}

/// Szenario fuer `ui_ids.rs` (`SCHAERFE`): alle fuenf Schaerfe-IDs
/// erscheinen in Lupe bzw. Vergleich.
#[test]
fn testids_vollstaendig() {
    let mut t = lupe(3);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_HEATMAP);
    t.oeffne(1);
    for id in [
        ids::LOUPE_SHARPNESS,
        ids::LOUPE_SHARPNESS_STATUS,
        ids::LOUPE_SHARPNESS_LEGEND,
    ] {
        assert!(t.l.gibt(id), "{id}");
    }
    t.l.app().dispatch(cmd::LOUPE_CLOSE);
    t.l.laufen(2);
    t.l.klick_kachel(1, Modifiers::COMMAND);
    t.l.klick_kachel(2, Modifiers::COMMAND);
    t.l.laufen(1);
    t.l.klick_id(ids::COMPARE_OPEN);
    t.l.laufen(2);
    for id in [ids::COMPARE_SHARPNESS, ids::COMPARE_SHARPNESS_LEGEND] {
        assert!(t.l.gibt(id), "{id}");
    }
}

// ----- Fix-Runde 1 (Review Task 7c) -----

/// Eine laufende Messung haelt den Proxy des naechsten Bildes nicht auf
/// (Spec „Leistung“: verzoegert weder Sofortbild noch Live-Bild).
#[test]
fn messung_blockiert_proxy_nicht() {
    let mut t = lupe(9);
    t.oeffne(5);
    t.edit(5, None);
    t.proxy(5);
    t.l.render.hold_sharpness(true);
    t.full(5);
    t.l.warte("Messung begonnen", |l| {
        !l.render.sharpness_jobs().is_empty()
    });
    t.l.app().dispatch(cmd::LOUPE_NEXT);
    t.l.laufen(2);
    assert_eq!(t.aktuell(), Some(6));
    t.edit(6, None);
    t.proxy_event(6);
    let bis = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !t.bild(6, |i| i.live).unwrap_or(false) {
        assert!(
            std::time::Instant::now() < bis,
            "Live-Bild wartet auf die Messung"
        );
        t.l.laufen(0);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        t.bild(5, |i| i.sharp.map.is_none()).unwrap(),
        "Messung laeuft noch"
    );
    t.l.render.hold_sharpness(false);
    t.warte_messung(5);
}

/// Die Messung bekommt das volle Rauschmodell (`PreparedKind::Noise`), nicht
/// das Proxy-Modell und nicht die Untergrenze.
#[test]
fn messung_mit_vollem_modell() {
    let mut t = lupe(1);
    t.l.render.set_noise(|k, _| lumen_gpu::NoiseModel {
        sigma: [[if k == PreparedKind::Noise { 0.05 } else { 0.02 }; 8]; 3],
        ref_long_edge: 3000,
    });
    t.bereit(1);
    let jobs = t.l.render.sharpness_jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].noise.sigma, [[0.05; 8]; 3], "volles Modell");
    assert_eq!(jobs[0].noise.ref_long_edge, 3000);
}

/// Scheitert die sigma-Schaetzung, wird nicht gemessen (kein Overlay mit
/// falscher Schwelle); der Status sagt „nicht messbar“, das Bild bleibt
/// auf der GPU heil (CPU-Schaetzung, kein GPU-Fehler).
#[test]
fn kein_messen_nach_noise_fehler() {
    let mut t = lupe(1);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.l.render
        .script_noise_error(lumen::render::RenderError::new("Schaetzung kaputt"));
    t.oeffne(1);
    t.edit(1, None);
    t.proxy(1);
    t.full(1);
    t.l.warte("Noise-Ergebnis verarbeitet", |l| {
        !l.render.sharpness_jobs().is_empty()
            || l.a()
                .loupe()
                .and_then(|v| v.image(1))
                .is_some_and(|i| i.sharp.failed.is_some())
    });
    t.l.laufen(3);
    assert!(t.l.render.sharpness_jobs().is_empty(), "keine Messung");
    // Task 8: eigener Text je Ursache (das Original ist ja verfuegbar).
    assert_eq!(
        t.l.text(ids::LOUPE_SHARPNESS_STATUS),
        "Schärfe nicht messbar – Rauschschätzung fehlgeschlagen"
    );
    assert_eq!(t.bild(1, |i| i.gpu_failed), Some(false), "kein GPU-Fehler");
    assert_eq!(t.bild(1, |i| i.live), Some(true));
    assert_eq!(t.overlays_alle(), 0);
}

/// Scheitert die Messung selbst (GPU), sagt der Status das und nicht
/// „Original nicht verfügbar“ (Task 8); das Bild bleibt heil.
#[test]
fn messfehler_eigener_status() {
    let mut t = lupe(1);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.oeffne(1);
    t.edit(1, None);
    t.proxy(1);
    t.l.render.hold_sharpness(true);
    t.full(1);
    t.l.warte("Messauftrag gestellt", |l| {
        !l.render.sharpness_jobs().is_empty()
    });
    t.l.render
        .script_prepare_error(lumen::render::RenderError::new("Messung kaputt"));
    t.l.render.hold_sharpness(false);
    t.l.warte("Messfehler verarbeitet", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.image(1))
            .is_some_and(|i| i.sharp.failed.is_some())
    });
    t.l.laufen(2);
    assert_eq!(
        t.l.text(ids::LOUPE_SHARPNESS_STATUS),
        "Schärfe nicht messbar – Messung fehlgeschlagen"
    );
    assert_eq!(t.bild(1, |i| i.gpu_failed), Some(false), "Bild heil");
    assert_eq!(t.bild(1, |i| i.live), Some(true));
    assert_eq!(t.overlays_alle(), 0);
}

// ----- Taste S (Task 8) -----

#[test]
fn taste_s_schaltet_in_lupe_und_vergleich() {
    let mut t = lupe(4);
    t.oeffne(1);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Off);
    t.l.taste(Key::S, Modifiers::NONE);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Edges);
    assert_eq!(t.l.ansage(), "Schärfe: Kanten");
    // Umschalt bzw. Feststelltaste egal.
    t.l.taste(Key::S, Modifiers::SHIFT);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Heatmap);
    assert_eq!(t.l.text(ids::LOUPE_SHARPNESS), "Schärfe: Heatmap");
    // Strg+S ist keine Einzeltaste.
    t.l.taste(Key::S, Modifiers::COMMAND);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Heatmap);
    t.l.taste(Key::S, Modifiers::NONE);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Off);
    t.l.taste(Key::Escape, Modifiers::NONE);
    t.l.laufen(1);
    assert!(!t.l.a().loupe_is_open());
    // In der Bibliothek ist S frei.
    t.l.taste(Key::S, Modifiers::NONE);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Off);
    // Vergleich: S ist die einzige Einzeltaste.
    t.l.klick_kachel(1, Modifiers::COMMAND);
    t.l.klick_kachel(3, Modifiers::COMMAND);
    t.l.laufen(1);
    t.l.klick_id(ids::COMPARE_OPEN);
    t.l.laufen(2);
    assert!(t.l.a().library_compare().is_some());
    t.l.taste(Key::S, Modifiers::NONE);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Edges);
    assert_eq!(t.l.text(ids::COMPARE_SHARPNESS), "Schärfe: Kanten");
    assert_eq!(t.l.ansage(), "Schärfe: Kanten");
    // Einstellung „Einzeltasten“ aus: S tut nichts (Lupe und Vergleich).
    t.l.app()
        .update_settings(|s| s.single_key_shortcuts = false);
    t.l.taste(Key::S, Modifiers::NONE);
    assert_eq!(t.l.a().sharpness_view(), SharpnessView::Edges);
}

/// Ein fokussiertes Textfeld (spaeter das Namensfeld des Preset-Dialogs,
/// Task 12) sperrt S in Lupe und Vergleich.
#[test]
fn s_im_preset_namensfeld_nichts() {
    // Echtes Namensfeld `preset-save-name` (Task 12): `S` ist dort nur Text.
    let dir = common::TempDir::new("schaerfe-namensfeld");
    let mut l = common::library::echte_bibliothek(&dir, 1, |_| {});
    l.oeffne_editor(1);
    l.preset_namensfeld();
    let vorher = l.a().dispatch_log().len();
    for gedrueckt in [true, false] {
        l.schritt(|i| {
            i.events.push(egui::Event::Key {
                key: Key::S,
                physical_key: None,
                pressed: gedrueckt,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            if gedrueckt {
                i.events.push(egui::Event::Text("s".into()));
            }
        });
    }
    l.laufen(1);
    assert_eq!(l.a().sharpness_view(), SharpnessView::Off);
    assert!(
        l.a().dispatch_log()[vorher..].is_empty(),
        "{:?}",
        &l.a().dispatch_log()[vorher..]
    );
    assert_eq!(l.wert(ids::PRESET_SAVE_NAME), "s");
}

/// Die Messung ist im Preparer hochgeladen; ein Moduswechsel (auch im Zoom
/// mit Kachel-Maske) laedt nichts auf dem UI-Thread hoch.
#[test]
fn moduswechsel_ohne_upload() {
    let mut t = lupe(1);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.bereit(1);
    t.l.laufen(3);
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 1);
    assert_eq!(t.l.render.overlay_uploads(), 0, "Messung im Preparer");
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_HEATMAP);
    t.l.laufen(2);
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 2);
    assert_eq!(t.l.render.overlay_uploads(), 0, "Moduswechsel");
    t.l.klick_id(ids::LOUPE_ZOOM_TOGGLE);
    t.l.laufen(2);
    t.l.warte("Kachel-Overlay mit Maske", |l| {
        l.render
            .overlay_log()
            .iter()
            .any(|c| c.slot == RenderSlot::Tile && c.tile_mask)
    });
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.l.laufen(2);
    assert_eq!(t.overlays(RenderSlot::Tile), 2);
    assert_eq!(t.l.render.overlay_uploads(), 0, "Kachel-Maske im Preparer");
}

/// Scheitert ein neuer Overlay-Pass, zeigt die Lupe kein altes Overlay mit
/// alter Darstellung bzw. Geometrie.
#[test]
fn overlay_fehler_zeigt_kein_altes_overlay() {
    let mut t = lupe(1);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.bereit(1);
    t.l.laufen(3);
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [true, false]);
    t.l.render.script_target_oom();
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_HEATMAP);
    t.l.laufen(3);
    assert_eq!(t.overlays(RenderSlot::Loupe(0)), 1, "Pass gescheitert");
    assert_eq!(t.l.a().__loupe_sharpness_drawn(), [false, false]);
    assert!(t.l.a().__overlay_texture(RenderSlot::Loupe(0)).is_none());
    // Abschluss-Review R1 (app-loupe 14): OOM im Overlay-Pass schaltet das
    // Vorab-Entwickeln ab wie beim Develop.
    let z = t.l.a().loupe_counters();
    assert_eq!((z.shown_oom, z.prefetch_disabled_oom), (1, 1));
    assert!(t.l.a().loupe().is_some_and(|v| v.prefetch_off));
}

/// Abschluss-Review R1 (app-loupe 14): OOM im Overlay-Pass eines Nachbarn
/// schaltet das Vorab-Entwickeln ab (Nachbarn frei, nur noch das aktuelle
/// Bild).
#[test]
fn overlay_oom_beim_nachbarn_schaltet_vorab_ab() {
    let mut t = lupe(9);
    t.ansicht(cmd::LOUPE_SHARPNESS_SET_EDGES);
    t.oeffne(5);
    t.edit(5, None);
    t.proxy(5);
    t.edit(6, None);
    t.proxy(6);
    t.full(5);
    t.warte_messung(5);
    t.l.warte("Nachbar 6 vorab entwickelt", |l| {
        l.a()
            .loupe()
            .and_then(|v| v.image(6))
            .is_some_and(|i| i.live)
    });
    t.l.laufen(2);
    assert!(t.l.a().loupe().is_some_and(|v| !v.prefetch_off));
    t.l.render.script_target_oom();
    t.full(6);
    // Messung von 6, dann sein Overlay im Vorab-Frame (scheitert).
    t.l.warte("Vorab-Entwickeln aus", |l| {
        l.a().loupe().is_some_and(|v| v.prefetch_off)
    });
    let z = t.l.a().loupe_counters();
    assert_eq!((z.shown_oom, z.prefetch_disabled_oom), (0, 1));
}

/// Abschluss-Review R1 (app-loupe 11 und 15): wartende Auftraege fuer Bilder,
/// die die Lupe verlassen haben, laufen auf `lumen-loupe-prep` nicht mehr
/// (keine Rechenzeit, kein festgehaltenes `Full`).
#[test]
fn veraltete_auftraege_laufen_nicht() {
    let mut t = lupe(5);
    t.oeffne(2);
    t.l.render.hold_noise(true);
    t.full(2);
    t.l.warte("sigma von Bild 2 laeuft", |l| {
        l.render.noise_jobs().len() == 1
    });
    // Nachbar 3: sein sigma-Auftrag wartet hinter dem von Bild 2.
    t.full(3);
    t.l.laufen(2);
    assert_eq!(t.l.a().__loupe_mem_state()[3], 2, "zwei Auftraege offen");
    t.l.app().close_loupe(false);
    t.l.laufen(1);
    t.l.render.hold_noise(false);
    std::thread::sleep(std::time::Duration::from_millis(300));
    t.l.laufen(2);
    assert_eq!(
        t.l.render.noise_jobs().len(),
        1,
        "sigma von Bild 3 nicht gerechnet"
    );
}

//! Relativer Pfad auf der Kommandozeile (Final-Review 1): `lumen
//! DSC_0001.NEF` aus dem Fotoordner. Eigenes Testbinary mit genau einem
//! Test, weil er das Arbeitsverzeichnis des Prozesses wechselt.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::TempDir;
use egui_kittest::Harness;
use lumen::app::{AppDeps, LumenApp};
use lumen::clock::FakeClock;
use lumen::folder::NavDir;
use lumen::render::FakeRenderer;
use lumen::session::Stage;

type App = LumenApp<FakeRenderer>;

fn jpeg(path: &Path) {
    let img = image::RgbImage::from_fn(40, 30, |x, y| {
        image::Rgb([(x * 6) as u8, (y * 8) as u8, ((x + y) * 3) as u8])
    });
    img.save_with_format(path, image::ImageFormat::Jpeg)
        .unwrap();
}

fn warte(h: &mut Harness<'static, App>, was: &str, mut ok: impl FnMut(&mut App) -> bool) {
    let bis = Instant::now() + Duration::from_secs(30);
    loop {
        h.step();
        if ok(h.state_mut()) {
            return;
        }
        assert!(
            Instant::now() < bis,
            "Zeit abgelaufen: {was} (Stufe {:?}, Position {:?}, Pfad {:?})",
            h.state().stage(),
            h.state().position_text(),
            h.state().session().map(|s| s.path.clone())
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn relativer_dateipfad_aus_dem_fotoordner() {
    let d = TempDir::new("cli-relativ");
    jpeg(&d.join("a.jpg"));
    jpeg(&d.join("b.jpg"));
    let vorher = std::env::current_dir().unwrap();
    std::env::set_current_dir(d.path()).unwrap();

    let uhr = Arc::new(FakeClock::new(1_000));
    let mut h = Harness::builder()
        .with_size(egui::vec2(960.0, 600.0))
        .build_eframe(|cc| {
            let (r, _handle) = FakeRenderer::new(&cc.egui_ctx);
            let mut deps = AppDeps::test(r, uhr);
            deps.start.paths = vec![PathBuf::from("a.jpg")];
            LumenApp::new(cc, deps)
        });
    h.step();
    warte(&mut h, "Ordnerliste", |a| {
        a.stage() == Stage::Editable && a.position_text() == "a.jpg · 1 von 2"
    });
    assert!(
        h.state().session().unwrap().path.is_absolute(),
        "Pfad einmal absolut gemacht"
    );
    h.state_mut().navigate(NavDir::Next, false);
    warte(&mut h, "b.jpg offen", |a| {
        a.stage() == Stage::Editable
            && a.session()
                .is_some_and(|s| s.path.file_name() == Some("b.jpg".as_ref()))
            && a.position_text() == "b.jpg · 2 von 2"
    });
    std::env::set_current_dir(vorher).unwrap();
}

//! Regler 0 = bitgleich zu N4 (Spec N5: „kein Pass, kein Look-Drift“).
//!
//! `hashes_schreiben` (ignoriert) rendert mit dem N4-Code sieben Sets auf der
//! D7100-Golden-Quelle und schreibt die SHA-256 der RGBA8-Ausgabe nach
//! `tests/fixtures/n4-render-hashes.json`, zusammen mit Adaptername und
//! Treiberstand. Neu schreiben nach einem Treiberwechsel nur gegen den
//! N4-Code (Rezept im N5-Ledger, Task 2), nie gegen den aktuellen Stand.

#[path = "common/golden.rs"]
mod golden;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use golden::{GoldenSet, golden_root, gpu_fuer_test, load_sets, read_source, repo_root};
use lumen_gpu::{Developer, NOISE_CLASSES, NoiseModel, SourceTexture};
use sha2::{Digest, Sha256};

/// Sets der Referenz: N2-Grundlagen, Kurve (N3), HSL, Geometrie und Masken (N4).
const SETS: [&str; 7] = [
    "neutral-pv2",
    "neutral-pv1",
    "combo-pv2",
    "curve-s",
    "hsl-mix",
    "geo-combo-pv1",
    "masks-max",
];

/// Pfad der Hash-Datei, immer ueber `repo_root()` (`LUMEN_REPO_ROOT`).
fn hash_datei() -> PathBuf {
    repo_root().join("desktop/crates/lumen-gpu/tests/fixtures/n4-render-hashes.json")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 je Set der D7100-Ausgabe (`Rgba8Unorm`, Groesse `output_size`).
/// `modell`: zusaetzlich ein Rauschmodell an den Parametern (N5 Task 6);
/// mit Entrauschen-Reglern 0 darf es keinen Vorpass ausloesen.
fn render_hashes(modell: Option<NoiseModel>) -> BTreeMap<String, String> {
    let gpu = gpu_fuer_test();
    let dev = Developer::new(gpu, wgpu::TextureFormat::Rgba8Unorm);
    dev.wait_variants();
    let root = golden_root();
    let sets = load_sets(&root);
    let img = read_source(&root.join("Nikon_D7100"));
    let src = SourceTexture::upload(gpu, &img).expect("Upload");
    let hashes = SETS
        .iter()
        .map(|id| {
            let set: &GoldenSet = sets
                .iter()
                .find(|s| s.id == *id)
                .unwrap_or_else(|| panic!("Set {id} fehlt in sets.json"));
            let p = set.params().with_noise(modell);
            assert!(
                p.adjustments.noise_reduction <= 0.001
                    && p.adjustments.noise_reduction_color <= 0.001,
                "{id}: Entrauschen-Regler nicht 0"
            );
            let out = dev.render_to_rgba8(gpu, &src, &p).expect("Rendern");
            ((*id).to_owned(), hex(&Sha256::digest(&out)))
        })
        .collect();
    assert_eq!(dev.__denoise_passes(), 0, "Vorpass bei Reglern 0");
    hashes
}

#[test]
#[ignore = "schreibt die N4-Referenz; nur gegen den N4-Code laufen lassen"]
fn hashes_schreiben() {
    let gpu = gpu_fuer_test();
    let json = serde_json::json!({
        "adapter": gpu.adapter_summary().name,
        "driver_info": gpu.adapter_info.driver_info,
        "hashes": render_hashes(None),
    });
    let pfad = hash_datei();
    fs::create_dir_all(pfad.parent().expect("Elternordner")).expect("Ordner anlegen");
    let mut text = serde_json::to_string_pretty(&json).expect("JSON");
    text.push('\n');
    fs::write(&pfad, text).expect("Hash-Datei schreiben");
    eprintln!("geschrieben: {}", pfad.display());
}

/// Inhalt der Hash-Datei.
#[derive(serde::Deserialize)]
struct Referenz {
    adapter: String,
    driver_info: String,
    hashes: BTreeMap<String, String>,
}

#[test]
fn regler_null_bytegleich_n4() {
    // Detail-Regler 0 (alle sieben Sets): kein neuer Pass, keine neue
    // Stufe, Ausgabe byte-gleich zum N4-Code. Verglichen wird nur auf
    // genau dem Adapter und Treiberstand, mit dem die Datei entstand;
    // sonst gezaehlter SKIP (auch mit LUMEN_REQUIRE_FIXTURES=1, ein
    // Mesa-Update ist kein Fehler des Codes).
    let pfad = hash_datei();
    let text = fs::read_to_string(&pfad)
        .unwrap_or_else(|e| panic!("{} nicht lesbar: {e}", pfad.display()));
    let referenz: Referenz = serde_json::from_str(&text).expect("Hash-Datei");
    assert_eq!(
        referenz
            .hashes
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        {
            let mut s = SETS.to_vec();
            s.sort_unstable();
            s
        },
        "Sets der Hash-Datei"
    );
    let gpu = gpu_fuer_test();
    let adapter = gpu.adapter_summary().name;
    let treiber = gpu.adapter_info.driver_info.clone();
    if adapter != referenz.adapter || treiber != referenz.driver_info {
        eprintln!(
            "SKIP regler_null ({adapter} {treiber}, Hashes von {} {}; neu schreiben siehe Ledger)",
            referenz.adapter, referenz.driver_info
        );
        return;
    }
    // Ohne und mit Rauschmodell (N5 Task 6: nr = nrc = 0 -> kein Vorpass).
    let modell = NoiseModel {
        sigma: [[0.01; NOISE_CLASSES]; 3],
        ref_long_edge: 6000,
    };
    for (name, m) in [
        ("ohne Rauschmodell", None),
        ("mit Rauschmodell", Some(modell)),
    ] {
        let jetzt = render_hashes(m);
        let abweichend: Vec<&str> = SETS
            .iter()
            .copied()
            .filter(|id| jetzt.get(*id) != referenz.hashes.get(*id))
            .collect();
        assert!(
            abweichend.is_empty(),
            "{name}: nicht byte-gleich zu N4: {abweichend:?}"
        );
    }
    eprintln!(
        "regler_null: {} Sets byte-gleich zu N4 (ohne und mit Rauschmodell)",
        SETS.len()
    );
}

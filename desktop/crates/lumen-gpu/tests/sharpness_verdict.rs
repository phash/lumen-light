//! N11 Task 8: Urteilsregel des Schaerfe-Checks auf synthetischen
//! Heat-Gittern (Spec „Schärfe prüfen“ → „Urteil“): scharf, wenn mindestens
//! `min_blocks` 4-benachbarte Bloecke `heat >= HEAT_HI` haben; Bloecke ohne
//! Struktur zaehlen nicht; gar keine Struktur = nicht beurteilbar.

use lumen_core::library::sharpness::SharpnessVerdict;
use lumen_gpu::sharpness::{SHARP_MIN_BLOCKS, verdict_from_stats, verdict_stats};
use lumen_gpu::{HEAT_HI, HEAT_NO_STRUCTURE};

/// Gitterbreite und -hoehe in Bloecken.
const G: u32 = 10;
/// Grundwert: Struktur, aber deutlich unter `HEAT_HI`.
const GRUND: f32 = 2.0;

fn gitter(grund: f32) -> Vec<f32> {
    vec![grund; (G * G) as usize]
}

fn setze(heat: &mut [f32], x: u32, y: u32, v: f32) {
    heat[(y * G + x) as usize] = v;
}

#[test]
fn ohne_struktur_nicht_beurteilbar() {
    let heat = gitter(HEAT_NO_STRUCTURE);
    let s = verdict_stats(&heat, [G, G]);
    assert_eq!(s.structured, 0);
    assert_eq!(s.sharp_blocks, 0);
    assert_eq!(s.largest_cluster, 0);
    assert_eq!(
        verdict_from_stats(&s, SHARP_MIN_BLOCKS),
        SharpnessVerdict::Unknown
    );
    // Auch mit min_blocks 0 bleibt es nicht beurteilbar.
    assert_eq!(verdict_from_stats(&s, 0), SharpnessVerdict::Unknown);
}

#[test]
fn zwei_mal_zwei_scharf() {
    let mut heat = gitter(GRUND);
    for (x, y) in [(4, 4), (5, 4), (4, 5), (5, 5)] {
        setze(&mut heat, x, y, HEAT_HI);
    }
    let s = verdict_stats(&heat, [G, G]);
    assert_eq!(s.structured, G * G);
    assert_eq!(s.sharp_blocks, 4);
    assert_eq!(s.largest_cluster, 4);
    assert_eq!(verdict_from_stats(&s, 4), SharpnessVerdict::Sharp);
    assert_eq!(verdict_from_stats(&s, 5), SharpnessVerdict::Unsharp);
}

#[test]
fn diagonal_nicht_benachbart() {
    let mut heat = gitter(GRUND);
    for (x, y) in [(1, 1), (2, 2), (3, 3), (4, 4)] {
        setze(&mut heat, x, y, HEAT_HI + 1.0);
    }
    let s = verdict_stats(&heat, [G, G]);
    assert_eq!(s.sharp_blocks, 4);
    assert_eq!(s.largest_cluster, 1, "4er-Nachbarschaft, keine Diagonale");
    assert_eq!(verdict_from_stats(&s, 2), SharpnessVerdict::Unsharp);
    assert_eq!(verdict_from_stats(&s, 1), SharpnessVerdict::Sharp);
}

#[test]
fn zeilenumbruch_kein_nachbar() {
    // (9,2) und (0,3) liegen im Speicher direkt hintereinander.
    let mut heat = gitter(GRUND);
    setze(&mut heat, 9, 2, HEAT_HI);
    setze(&mut heat, 0, 3, HEAT_HI);
    let s = verdict_stats(&heat, [G, G]);
    assert_eq!(s.sharp_blocks, 2);
    assert_eq!(s.largest_cluster, 1);
}

#[test]
fn knapp_unter_hi_zaehlt_nicht() {
    let mut heat = gitter(GRUND);
    let knapp = f32::from_bits(HEAT_HI.to_bits() - 1);
    assert!(knapp < HEAT_HI);
    for (x, y) in [(4, 4), (5, 4), (4, 5), (5, 5)] {
        setze(&mut heat, x, y, knapp);
    }
    let s = verdict_stats(&heat, [G, G]);
    assert_eq!(s.sharp_blocks, 0);
    assert_eq!(s.largest_cluster, 0);
    assert_eq!(verdict_from_stats(&s, 1), SharpnessVerdict::Unsharp);
}

#[test]
fn ohne_struktur_zaehlt_nicht_mit() {
    // Obere Haelfte ohne Struktur, untere Haelfte Grund; ein scharfer
    // 2x2-Block quer ueber die Grenze zaehlt nur mit seinen strukturierten
    // Bloecken (Werte >= HEAT_HI sind immer strukturiert).
    let mut heat = gitter(GRUND);
    for y in 0..G / 2 {
        for x in 0..G {
            setze(&mut heat, x, y, HEAT_NO_STRUCTURE);
        }
    }
    setze(&mut heat, 3, 5, HEAT_HI);
    setze(&mut heat, 4, 5, HEAT_HI);
    let s = verdict_stats(&heat, [G, G]);
    assert_eq!(s.structured, 50);
    assert_eq!(s.sharp_blocks, 2);
    assert_eq!(s.largest_cluster, 2);
}

#[test]
fn verdict_wire_namen() {
    for v in [
        SharpnessVerdict::Sharp,
        SharpnessVerdict::Unsharp,
        SharpnessVerdict::Unknown,
    ] {
        assert_eq!(SharpnessVerdict::from_wire(v.wire_name()), Some(v));
    }
    assert_eq!(SharpnessVerdict::Sharp.wire_name(), "sharp");
    assert_eq!(SharpnessVerdict::Unsharp.wire_name(), "unsharp");
    assert_eq!(SharpnessVerdict::Unknown.wire_name(), "unknown");
    assert_eq!(SharpnessVerdict::from_wire("scharf"), None);
    assert_eq!(lumen_core::library::sharpness::SHARPNESS_VERDICT_VERSION, 1);
}

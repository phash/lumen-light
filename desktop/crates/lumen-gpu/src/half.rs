//! IEEE-754 binary16 fuer die Quelltextur, Port von `frontend/src/editor/float16.ts`.
//!
//! Die Abbildung unorm16 -> Half laeuft wie im Web ueber eine 64k-LUT von
//! `v / 65535`, korrekt gerundet direkt aus dem Double (keine Doppelrundung).
//!
//! Fuer den Upload gibt es einen zweiten, bitgleichen Weg ueber F16C (x86_64
//! mit F16C + FMA + AVX2, zur Laufzeit erkannt; N7 Task 16 Fix-Runde 4): die
//! LUT-Zugriffe (128 KB, je Wert ein Lesen) kosteten auf testbox ~7,5 ms je
//! Proxy und nach einem Takteinbruch bis 23 ms. Bitgleichheit fuer alle
//! 65 536 Werte prueft `hardware_pfad_bitgleich_mit_lut_fuer_alle_werte`.

use std::sync::OnceLock;

/// Double -> Half-Bits, round-to-nearest-even (wie `floatToHalfBits`).
pub(crate) fn f64_to_half_bits(value: f64) -> u16 {
    if value.is_nan() {
        return 0x7e00;
    }
    let sign: u16 = if value.is_sign_negative() { 0x8000 } else { 0 };
    let x = value.abs();
    if x == 0.0 {
        return sign;
    }
    if x.is_infinite() {
        return sign | 0x7c00;
    }
    if x < 2f64.powi(-14) {
        // Subnormal: Einheit 2^-24, rundet ggf. auf die kleinste Normale.
        return sign | (x * 2f64.powi(24)).round_ties_even() as u16;
    }
    let mut e = x.log2().floor() as i32;
    // log2 kann um eine Stelle daneben liegen -> korrigieren.
    let mut m = x / 2f64.powi(e);
    if m >= 2.0 {
        e += 1;
        m /= 2.0;
    } else if m < 1.0 {
        e -= 1;
        m *= 2.0;
    }
    let mut frac = ((m - 1.0) * 1024.0).round_ties_even() as u16;
    if frac == 1024 {
        frac = 0;
        e += 1;
    }
    if e > 15 {
        return sign | 0x7c00;
    }
    sign | (((e + 15) as u16) << 10) | frac
}

/// LUT unorm16 -> Half-Bits von `v / 65535` (einmal gebaut, 128 KB).
pub(crate) fn unorm16_half_lut() -> &'static [u16; 65536] {
    static LUT: OnceLock<Box<[u16; 65536]>> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut lut = Box::new([0u16; 65536]);
        for (i, slot) in lut.iter_mut().enumerate() {
            *slot = f64_to_half_bits(i as f64 / 65535.0);
        }
        lut
    })
}

/// Half-Bits fuer 1.0 (Alpha-Kanal der RGBA-Textur).
pub(crate) const HALF_ONE: u16 = 0x3c00;

/// RGB-unorm16 (`src`, 3 Werte je Pixel) -> RGBA-Half-Bits (`dst`, 4 Werte je
/// Pixel, Alpha 1), bitgleich mit `unorm16_half_lut`. Nimmt den Hardware-Weg,
/// wenn die CPU ihn kann, sonst die LUT.
///
/// Panik, wenn `src` keine ganzen Pixel enthaelt oder `dst` nicht genau
/// 4/3 so lang ist.
pub(crate) fn rgb16_zu_rgba_half(src: &[u16], dst: &mut [u16]) {
    if rgb16_zu_rgba_half_hw(src, dst).is_none() {
        rgb16_zu_rgba_half_lut(src, dst);
    }
}

fn pruefe_laengen(src: &[u16], dst: &[u16]) {
    assert!(
        src.len().is_multiple_of(3),
        "RGB-Laenge {} kein Vielfaches von 3",
        src.len()
    );
    assert!(
        dst.len() == src.len() / 3 * 4,
        "RGBA-Laenge {} passt nicht zu {} RGB-Werten",
        dst.len(),
        src.len()
    );
}

/// LUT-Weg (Rueckfall fuer CPUs ohne F16C/FMA/AVX2 und andere Architekturen).
pub(crate) fn rgb16_zu_rgba_half_lut(src: &[u16], dst: &mut [u16]) {
    pruefe_laengen(src, dst);
    let lut = unorm16_half_lut();
    for (px, o) in src
        .as_chunks::<3>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0)
    {
        *o = [
            lut[px[0] as usize],
            lut[px[1] as usize],
            lut[px[2] as usize],
            HALF_ONE,
        ];
    }
}

/// Kann diese CPU den Hardware-Weg (x86_64 mit F16C, FMA und AVX2)?
pub(crate) fn hardware_umrechnung() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("f16c")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Hardware-Weg; `None` (nichts geschrieben), wenn die CPU ihn nicht kann.
pub(crate) fn rgb16_zu_rgba_half_hw(src: &[u16], dst: &mut [u16]) -> Option<()> {
    pruefe_laengen(src, dst);
    #[cfg(target_arch = "x86_64")]
    if hardware_umrechnung() {
        // SAFETY: F16C, FMA und AVX2 sind eben zur Laufzeit erkannt worden.
        unsafe { f16c::rgb16_zu_rgba_half(src, dst) };
        return Some(());
    }
    None
}

#[cfg(target_arch = "x86_64")]
mod f16c {
    //! unorm16 -> Half per `vcvtps2ph`, korrekt gerundet wie die LUT.
    //!
    //! `v / 65535` ist fuer 0 < v < 65535 nie exakt darstellbar. Direkt
    //! `f32 -> Half` (RNE) runden ergaebe Doppelrundung (2 Werte 1 ulp daneben).
    //! Darum erst **zum Ungeraden** auf f32 runden: `q = v * (1/65535)` liegt
    //! (fuer alle 65 536 Werte, per Test) auf einem der beiden f32-Nachbarn des
    //! exakten Werts; `r = q * 65535 - v` per FMA (eine Rundung, Vorzeichen
    //! exakt) sagt, ob `q` darueber liegt -> abgeschnitten = `q - 1 ulp`, dann
    //! niedrigstes Bit setzen (Sticky). Ein so gerundeter f32 mit 13 Bits mehr
    //! als Half rundet per RNE genau wie der exakte Wert. v = 0 -> kleinste
    //! f32-Subnormale -> Half 0; v = 65535 -> 1 + 2^-23 -> Half 1.0.
    use std::arch::x86_64::*;

    /// 8 unorm16 -> 8 Half-Bits.
    #[inline]
    #[target_feature(enable = "avx2,fma,f16c")]
    fn acht(x: __m128i) -> __m128i {
        let f = _mm256_cvtepi32_ps(_mm256_cvtepu16_epi32(x));
        let c = _mm256_set1_ps(65535.0);
        let q = _mm256_mul_ps(f, _mm256_set1_ps(1.0 / 65535.0));
        let r = _mm256_fmsub_ps(q, c, f);
        // Maske -1 wo q ueber dem exakten Wert liegt: Bits - 1 = abschneiden.
        let ueber = _mm256_castps_si256(_mm256_cmp_ps::<_CMP_GT_OQ>(r, _mm256_setzero_ps()));
        let ungerade = _mm256_or_si256(
            _mm256_add_epi32(_mm256_castps_si256(q), ueber),
            _mm256_set1_epi32(1),
        );
        _mm256_cvtps_ph::<_MM_FROUND_TO_NEAREST_INT>(_mm256_castsi256_ps(ungerade))
    }

    /// Wie `super::rgb16_zu_rgba_half_lut`; Laengen sind vom Aufrufer geprueft.
    ///
    /// Je Runde 2 Pixel: 16 Bytes ab Pixel p laden (6 Werte + 2 des naechsten
    /// Pixels), per `pshufb` zu RGBA, Alpha = 65535 (-> Half 1.0), umrechnen,
    /// 16 Bytes schreiben.
    #[target_feature(enable = "avx2,fma,f16c")]
    pub(super) fn rgb16_zu_rgba_half(src: &[u16], dst: &mut [u16]) {
        let n = src.len() / 3;
        let zu_rgba = _mm_setr_epi8(0, 1, 2, 3, 4, 5, -1, -1, 6, 7, 8, 9, 10, 11, -1, -1);
        let alpha = _mm_setr_epi16(0, 0, 0, -1, 0, 0, 0, -1);
        let mut p = 0;
        // Das Laden liest 8 Werte ab 3p: braucht 3p + 8 <= 3n, also p + 3 <= n.
        while p + 3 <= n {
            // SAFETY: 3p + 8 <= src.len() (s. o.), 4p + 8 <= 4n = dst.len();
            // loadu/storeu brauchen keine Ausrichtung.
            unsafe {
                let x = _mm_loadu_si128(src.as_ptr().add(3 * p).cast());
                let x = _mm_or_si128(_mm_shuffle_epi8(x, zu_rgba), alpha);
                _mm_storeu_si128(dst.as_mut_ptr().add(4 * p).cast(), acht(x));
            }
            p += 2;
        }
        // Rest (1 oder 2 Pixel) ueber einen Puffer, gleiche Rechnung.
        while p < n {
            let mut ein = [0u16; 8];
            ein[..3].copy_from_slice(&src[3 * p..3 * p + 3]);
            ein[3] = u16::MAX;
            let mut aus = [0u16; 8];
            // SAFETY: beide Puffer haben 8 Werte = 16 Bytes.
            unsafe {
                let x = _mm_loadu_si128(ein.as_ptr().cast());
                _mm_storeu_si128(aus.as_mut_ptr().cast(), acht(x));
            }
            dst[4 * p..4 * p + 4].copy_from_slice(&aus[..4]);
            p += 1;
        }
    }
}

/// Testhaken: rechnet der Upload auf dieser CPU per F16C (sonst LUT)?
#[doc(hidden)]
pub fn __upload_per_f16c() -> bool {
    hardware_umrechnung()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eckwerte_wie_float16_ts() {
        let lut = unorm16_half_lut();
        assert_eq!(lut[0], 0x0000);
        assert_eq!(lut[65535], HALF_ONE);
        // 1/65535 ~ 1.526e-5 ist subnormal: 256 * 2^-24.
        assert_eq!(lut[1], 0x0100);
        // 32768/65535 = 0.5000076 rundet auf exakt 0.5.
        assert_eq!(lut[32768], 0x3800);
    }

    #[test]
    fn rundung_ist_round_to_nearest_even() {
        // 1 + 1/2048 liegt genau zwischen 0x3c00 und 0x3c01 -> gerade.
        assert_eq!(f64_to_half_bits(1.0 + 1.0 / 2048.0), 0x3c00);
        // 1 + 3/2048 liegt zwischen 0x3c01 und 0x3c02 -> gerade.
        assert_eq!(f64_to_half_bits(1.0 + 3.0 / 2048.0), 0x3c02);
        assert_eq!(f64_to_half_bits(65504.0), 0x7bff);
        assert_eq!(f64_to_half_bits(1.0e6), 0x7c00);
    }

    /// Alle 65 536 unorm16-Werte als RGB-Strom (plus zwei Fuellwerte),
    /// dazu der erwartete RGBA-Half-Strom aus der LUT.
    fn alle_werte() -> (Vec<u16>, Vec<u16>) {
        let mut src: Vec<u16> = (0..=u16::MAX).collect();
        src.extend([0, u16::MAX]);
        let mut erwartet = vec![0u16; src.len() / 3 * 4];
        rgb16_zu_rgba_half_lut(&src, &mut erwartet);
        (src, erwartet)
    }

    /// Zahl abweichender Werte und groesster Abstand in ulp (Half-Bits).
    fn abweichung(a: &[u16], b: &[u16]) -> (usize, i32) {
        a.iter().zip(b).fold((0, 0), |(n, m), (x, y)| {
            let d = (i32::from(*x) - i32::from(*y)).abs();
            (n + usize::from(d != 0), m.max(d))
        })
    }

    #[test]
    fn lut_pfad_setzt_alpha_eins_und_lut_werte() {
        let src = [0u16, 32768, 65535, 1, 2, 3];
        let mut dst = [0u16; 8];
        rgb16_zu_rgba_half_lut(&src, &mut dst);
        let lut = unorm16_half_lut();
        assert_eq!(
            dst,
            [
                lut[0], lut[32768], lut[65535], HALF_ONE, lut[1], lut[2], lut[3], HALF_ONE
            ]
        );
    }

    /// `LUMEN_REQUIRE_F16C` gesetzt und nicht leer/`0` (wie
    /// `LUMEN_REQUIRE_FIXTURES`).
    fn f16c_pflicht() -> bool {
        pflicht_wert(std::env::var_os("LUMEN_REQUIRE_F16C").as_deref())
    }

    fn pflicht_wert(v: Option<&std::ffi::OsStr>) -> bool {
        v.is_some_and(|v| !v.is_empty() && v != "0")
    }

    #[test]
    fn f16c_pflicht_liest_wie_require_fixtures() {
        use std::ffi::OsStr;
        assert!(!pflicht_wert(None));
        assert!(!pflicht_wert(Some(OsStr::new(""))));
        assert!(!pflicht_wert(Some(OsStr::new("0"))));
        assert!(pflicht_wert(Some(OsStr::new("1"))));
    }

    #[test]
    fn hardware_pfad_bitgleich_mit_lut_fuer_alle_werte() {
        if !hardware_umrechnung() {
            // Abschluss-Review R1 gpu-raw: `LUMEN_REQUIRE_F16C=1` (ci.sh auf
            // testbox) macht den SKIP zum Fehler, sonst bliebe der
            // Hardware-Pfad still ungeprueft.
            assert!(
                !f16c_pflicht(),
                "LUMEN_REQUIRE_F16C gesetzt, aber kein F16C/FMA/AVX2: Hardware-Pfad ungeprueft"
            );
            eprintln!("SKIP hardware_pfad_bitgleich_mit_lut_fuer_alle_werte (kein F16C/FMA/AVX2)");
            return;
        }
        let (src, erwartet) = alle_werte();
        let mut dst = vec![0u16; erwartet.len()];
        rgb16_zu_rgba_half_hw(&src, &mut dst).expect("Hardware-Pfad verfuegbar");
        let (n, ulp) = abweichung(&erwartet, &dst);
        assert_eq!((n, ulp), (0, 0), "abweichende Werte, max ulp");
        // Jede Restlaenge des Hardware-Pfads (Paare + Schwanz) und jede
        // Startlage im Strom.
        for start in 0..3 {
            for px in 1..40 {
                let s = &src[start * 1000 * 3..][..px * 3];
                let mut a = vec![0u16; px * 4];
                let mut b = vec![1u16; px * 4];
                rgb16_zu_rgba_half_lut(s, &mut a);
                rgb16_zu_rgba_half_hw(s, &mut b).expect("Hardware-Pfad verfuegbar");
                assert_eq!(a, b, "{px} Pixel ab {start}");
            }
        }
    }

    #[test]
    fn verteiler_bitgleich_mit_lut() {
        let (src, erwartet) = alle_werte();
        let mut dst = vec![0u16; erwartet.len()];
        rgb16_zu_rgba_half(&src, &mut dst);
        assert_eq!(abweichung(&erwartet, &dst), (0, 0));
        let mut leer: [u16; 0] = [];
        rgb16_zu_rgba_half(&[], &mut leer);
    }

    #[test]
    fn hardware_pfad_meldet_verfuegbarkeit() {
        let mut dst = [0u16; 4];
        let r = rgb16_zu_rgba_half_hw(&[1, 2, 3], &mut dst);
        assert_eq!(r.is_some(), hardware_umrechnung());
    }

    #[test]
    #[should_panic(expected = "RGBA-Laenge")]
    fn falsche_ziellaenge_ist_panik() {
        let mut dst = [0u16; 3];
        rgb16_zu_rgba_half(&[1, 2, 3], &mut dst);
    }

    #[test]
    fn lut_ist_monoton() {
        let lut = unorm16_half_lut();
        assert!(lut.windows(2).all(|w| w[0] <= w[1]));
    }
}

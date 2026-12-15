//! Export-Renderer in Kacheln mit 16-bit-Readback (N8 Task 6).
//!
//! `ExportRenderer::render` entwickelt eine ganze Quelle in voller
//! Ausgabegroesse `output_size(src, params)` und liefert RGB16. Die Ausgabe
//! wird in Kacheln gerendert (Start `EXPORT_TILE_START` Ausgabe-Pixel); je
//! Kachel:
//!
//! 1. Quellfenster (`source_window`): das Bild der Kachel unter UV-Matrix und
//!    Linse (Verzeichnung, TCA, gleiche Formeln wie `develop.wgsl`) auf der
//!    CPU in f64, umschliessend, plus `EXPORT_TILE_BORDER` Texel, an der
//!    Quelle geklemmt.
//! 2. Upload nur dieses Ausschnitts (`SourceTexture::upload` eines Teil-
//!    `Rgb16Image`).
//!    Der Upload (`queue.write_texture`) laeuft bewusst NICHT durch den
//!    `GpuScheduler`: Er ist ein einzelner Kopierauftrag je Kachel ohne
//!    Shader-Last; das Gate `export_bg_core_p95` misst, dass er die
//!    Editor-Frames nicht stoert (N8 Final-Review Minor 12).
//! 3. `Developer::render_uncached_ref` in Kachelgroesse, jeder Pass einzeln
//!    ueber `GpuScheduler::submit_background_or_stop`.
//! 4. Readback `Rgba16Float` -> `u16` (`(f.clamp(0, 1) * 65535).round()`),
//!    ebenfalls ueber den Scheduler, Kachel ins Ergebnis.
//!
//! Sagt die Vorhersage fuer einen Pass einer Kachel `Admit::TooBig` voraus
//! (oder fehlt GPU-Speicher), wird die Kachel halbiert, bis hinab zu
//! `EXPORT_TILE_MIN`; kleinere Kacheln laufen trotzdem (der Scheduler klemmt
//! sie auf `MAX_BG_SUBMIT_MS`). Aufloesungsabhaengiges kommt immer aus der
//! ganzen Quelle bzw. Ausgabe (`RenderRef`), das Rauschmodell ist
//! `estimate_noise(ganze Quelle, 2)` einmal je Bild (N8 Task 1). Die Caches
//! des Editors bleiben unberuehrt (eigener `Developer::new_lazy`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::Duration;

use lumen_core::lens::{DISTORTION_GAIN, TCA_GAIN, clamp_lens};
use lumen_core::transform::{apply_uv_f64, uv_transform_matrix_f64};
use lumen_raw::Rgb16Image;

use crate::denoise::{DENOISE_LEVELS, estimate_noise};
use crate::detail::detail_cache_size;
use crate::device::{Gpu, SourceTexture};
use crate::error::GpuError;
use crate::mask_effect::half_to_f32;
use crate::masks::pack_masks;
use crate::params::{DevelopParams, RenderRef, denoise_active, detail_active, output_size};
use crate::pipeline::{Developer, PassKind};
use crate::sched::{Admit, GpuScheduler};

/// Rand des Quellfensters um das Bild der Kachel in Quelltexeln (Global
/// Constraints N8: >= 64; Starlet 5 Stufen ~62 Texel, Detail-Cache 2).
pub const EXPORT_TILE_BORDER: u32 = 64;
/// Start-Kachelkante in Ausgabe-Pixeln.
pub const EXPORT_TILE_START: u32 = 1024;
/// Kleinste Kachelkante: darunter wird nicht weiter halbiert.
pub const EXPORT_TILE_MIN: u32 = 128;
/// Ausgabeformat des Export-Developers.
pub const EXPORT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Rauschschaetzung auf der ganzen Quelle, Schrittweite 2 (N5 Ruling 3).
pub const EXPORT_NOISE_STRIDE: u32 = 2;
/// Abstand der Stuetzpunkte fuer das Quellfenster in Ausgabe-Pixeln.
pub const WINDOW_SAMPLE_STEP: u32 = 8;
/// Vorhergesagte Zeit einer Readback-Kopie (klein, Budget-Pruefung).
const KOPIE_MS: f64 = 0.5;
/// Hoechstens so lange wartet der Readback auf das Abbilden.
const READBACK_WARTEN: Duration = Duration::from_secs(5);

/// Kennzahlen des letzten `render` (Testhaken `__last_stats`).
#[doc(hidden)]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExportStats {
    /// Gerenderte Kacheln.
    pub tiles: u32,
    /// Groesste Kachelkante.
    pub max_edge: u32,
    /// Kleinste Kachelkante.
    pub min_edge: u32,
    /// Alle an den Scheduler gegebenen Vorhersagen (ms) in Reihenfolge.
    pub predicted_ms: Vec<f64>,
    /// Quellfenster je Kachel (x, y, w, h).
    pub windows: Vec<[u32; 4]>,
    /// Kacheln der Ausgabe (x, y, w, h) in Render-Reihenfolge.
    pub rects: Vec<[u32; 4]>,
    /// Begonnene Kachel-Versuche, auch gescheiterte (Review r2 GPU-4).
    pub attempts: u32,
}

/// Export-Renderer, siehe Modulkommentar.
pub struct ExportRenderer {
    dev: Developer,
    sched: Arc<GpuScheduler>,
    /// Erzwungene Kachelkante (0 = keine, Testhaken).
    tile_override: AtomicU32,
    /// Nur Diagnose: immer die ganze Quelle hochladen.
    full_window: std::sync::atomic::AtomicBool,
    /// Nur Tests: kuenstliches Texturlimit fuer Quellfenster (0 = keins).
    window_limit: AtomicU32,
    /// Nur Tests: ns/px je Pass vor jeder Kachel setzen; Messungen fliessen
    /// dann nicht in die Vorhersage.
    ns_override: Mutex<Vec<(PassKind, f64)>>,
    stats: Mutex<ExportStats>,
}

fn sperre<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ExportRenderer {
    /// Eigener `Developer::new_lazy` im Format `EXPORT_FORMAT` auf dem
    /// (geteilten) Geraet `gpu`.
    pub fn new(gpu: &Gpu, sched: Arc<GpuScheduler>) -> ExportRenderer {
        ExportRenderer {
            dev: Developer::new_lazy(gpu, EXPORT_FORMAT),
            sched,
            tile_override: AtomicU32::new(0),
            full_window: std::sync::atomic::AtomicBool::new(false),
            window_limit: AtomicU32::new(0),
            ns_override: Mutex::new(Vec::new()),
            stats: Mutex::new(ExportStats::default()),
        }
    }

    /// Nur Tests: erzwingt die Kachelkante `edge` (keine Halbierung);
    /// `None` = Standard.
    #[doc(hidden)]
    pub fn __export_tile_size(&self, edge: Option<u32>) {
        self.tile_override
            .store(edge.map_or(0, |e| e.max(1)), Ordering::Relaxed);
    }

    /// Nur Tests (Review r1 GPU-2/9): die naechsten `n` GPU-Anlagen
    /// (Fenster, Vorpass-Texturen, Readback-Puffer) melden `OutOfMemory`.
    #[doc(hidden)]
    pub fn __fail_next_alloc(&self, n: u32) {
        self.dev.__fail_next_alloc(n);
    }

    /// Nur Tests (Review r2 GPU-4): Quellfenster ueber `max` je Kante
    /// melden `TextureTooLarge` wie ueber dem Texturlimit; `None` = aus.
    #[doc(hidden)]
    pub fn __window_limit(&self, max: Option<u32>) {
        self.window_limit.store(max.unwrap_or(0), Ordering::Relaxed);
    }

    /// Nur Diagnose: ganze Quelle statt Quellfenster hochladen.
    #[doc(hidden)]
    pub fn __full_window(&self, on: bool) {
        self.full_window.store(on, Ordering::Relaxed);
    }

    /// Nur Tests: ns/px eines Passes vor jeder Kachel (z. B. kuenstlich
    /// hoch); Messungen aendern die Vorhersage dann nicht mehr.
    #[doc(hidden)]
    pub fn __set_pass_ns_per_px(&self, pass: PassKind, ns: f64) {
        let mut o = sperre(&self.ns_override);
        o.retain(|(p, _)| *p != pass);
        o.push((pass, ns));
    }

    /// Nur Tests: Kennzahlen des letzten `render`.
    #[doc(hidden)]
    pub fn __last_stats(&self) -> ExportStats {
        sperre(&self.stats).clone()
    }

    /// Entwickelt `src` mit `params` in voller Ausgabegroesse
    /// (`output_size(src, params)`), RGB16, Zeilen von oben. Fehlt bei
    /// aktivem Entrauschen das Rauschmodell, schaetzt `render` es auf `src`
    /// (`estimate_noise(src, 2)`); ein gesetztes Modell bleibt. `stop` wird
    /// vor jeder Kachel und beim Warten auf den Scheduler gefragt
    /// (`GpuError::Cancelled`); `progress(fertig, gesamt)` nach jeder Kachel
    /// (`gesamt` waechst, wenn Kacheln halbiert werden).
    pub fn render(
        &self,
        gpu: &Gpu,
        src: &Rgb16Image,
        params: &DevelopParams,
        stop: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(u32, u32),
    ) -> Result<Rgb16Image, GpuError> {
        gpu.check_lost()?;
        if src.width == 0 || src.height == 0 {
            return Err(GpuError::EmptyImage);
        }
        let mut params = params.clone();
        if !params.bypass && denoise_active(&params.adjustments) && params.noise.is_none() {
            params = params.with_noise(Some(estimate_noise(src, EXPORT_NOISE_STRIDE)));
        }
        let src_size = [src.width, src.height];
        let out = output_size(src.width, src.height, &params);
        let erzwungen = match self.tile_override.load(Ordering::Relaxed) {
            0 => None,
            e => Some(e),
        };
        let start = erzwungen.unwrap_or(EXPORT_TILE_START);
        let mut offen: VecDeque<[u32; 4]> = raster(out, start).into();
        let mut gesamt = offen.len() as u32;
        let mut fertig = 0u32;
        let mut stats = ExportStats {
            min_edge: u32::MAX,
            ..ExportStats::default()
        };
        let mut ergebnis = vec![0u16; out[0] as usize * out[1] as usize * 3];
        while let Some(t) = offen.pop_front() {
            if stop() {
                *sperre(&self.stats) = stats;
                return Err(GpuError::Cancelled);
            }
            gpu.check_lost()?;
            self.overrides_setzen();
            let window = self.fenster(&params, src_size, out, t);
            let teilbar = erzwungen.is_none() && t[2].max(t[3]) > EXPORT_TILE_MIN;
            let max_vorhersage = self
                .vorhersage(&params, window, t)
                .into_iter()
                .fold(0.0, f64::max);
            if teilbar && self.sched.admit(max_vorhersage) == Admit::TooBig {
                let teile = halbieren(t);
                gesamt += teile.len() as u32 - 1;
                for k in teile.into_iter().rev() {
                    offen.push_front(k);
                }
                continue;
            }
            let r = RenderRef {
                src_size,
                window,
                out_size: out,
                out_tile: t,
            };
            stats.attempts += 1;
            let kachel = match self.kachel(gpu, src, &params, r, stop, &mut stats) {
                Ok(k) => k,
                // Speichermangel oder Fenster ueber dem Texturlimit (Review
                // r1 GPU-2): mit kleineren Kacheln weiter. Beim Texturlimit
                // nur, wenn die Teilkacheln kleinere Fenster haben (Review
                // r2 GPU-4: ganzes Quellfenster bei nicht endlicher
                // Geometrie bzw. `__full_window`), sonst sofort der Fehler.
                Err(GpuError::OutOfMemory(_)) if teilbar => {
                    let teile = halbieren(t);
                    gesamt += teile.len() as u32 - 1;
                    for k in teile.into_iter().rev() {
                        offen.push_front(k);
                    }
                    continue;
                }
                Err(GpuError::TextureTooLarge { .. })
                    if teilbar
                        && halbieren(t).iter().all(|k| {
                            let w = self.fenster(&params, src_size, out, *k);
                            w[2] < window[2] || w[3] < window[3]
                        }) =>
                {
                    let teile = halbieren(t);
                    gesamt += teile.len() as u32 - 1;
                    for k in teile.into_iter().rev() {
                        offen.push_front(k);
                    }
                    continue;
                }
                Err(e) => {
                    *sperre(&self.stats) = stats;
                    return Err(e);
                }
            };
            einsetzen(&mut ergebnis, out[0], t, &kachel);
            stats.tiles += 1;
            stats.max_edge = stats.max_edge.max(t[2].max(t[3]));
            stats.min_edge = stats.min_edge.min(t[2].max(t[3]));
            stats.windows.push(window);
            stats.rects.push(t);
            fertig += 1;
            progress(fertig, gesamt);
        }
        *sperre(&self.stats) = stats;
        Ok(Rgb16Image {
            width: out[0],
            height: out[1],
            data: ergebnis,
        })
    }

    /// Quellfenster der Kachel `t` (ganze Quelle bei `__full_window`).
    fn fenster(
        &self,
        params: &DevelopParams,
        src_size: [u32; 2],
        out: [u32; 2],
        t: [u32; 4],
    ) -> [u32; 4] {
        if self.full_window.load(Ordering::Relaxed) {
            [0, 0, src_size[0], src_size[1]]
        } else {
            source_window(params, src_size, out, t)
        }
    }

    fn overrides_setzen(&self) {
        for (p, ns) in sperre(&self.ns_override).iter() {
            self.dev.__set_pass_ns_per_px(*p, *ns);
        }
    }

    /// Vorhergesagte Zeiten aller Paesse einer Kachel (ms): Entrauschen und
    /// Detail-Cache auf dem Fenster, Masken-Wirkung und Develop auf der
    /// Kachel.
    fn vorhersage(&self, params: &DevelopParams, window: [u32; 4], t: [u32; 4]) -> Vec<f64> {
        let dev = &self.dev;
        let win_px = u64::from(window[2]) * u64::from(window[3]);
        let tile_px = u64::from(t[2]) * u64::from(t[3]);
        let mut v = Vec::with_capacity(2 * DENOISE_LEVELS + 3);
        if !params.bypass && denoise_active(&params.adjustments) && params.noise.is_some() {
            for _ in 0..DENOISE_LEVELS {
                v.push(dev.predict_pass_ms(PassKind::DenoiseH, win_px));
                v.push(dev.predict_pass_ms(PassKind::DenoiseV, win_px));
            }
            v.push(dev.predict_pass_ms(PassKind::DenoiseCompose, win_px));
        }
        if !params.bypass && detail_active(&params.adjustments) {
            let [w, h] = detail_cache_size([window[2], window[3]]);
            v.push(dev.predict_pass_ms(PassKind::DetailCache, u64::from(w) * u64::from(h)));
        }
        let c = pack_masks(&params.masks).counts;
        if !params.bypass && c[0] + c[1] + c[2] > 0 {
            v.push(dev.predict_pass_ms(PassKind::MaskEffect, tile_px));
        }
        v.push(dev.predict_pass_ms(PassKind::Develop, tile_px));
        v
    }

    /// Eine Kachel: Fenster hochladen, rendern, lesen. Rueckgabe RGB16 der
    /// Kachel (Zeilen von oben).
    fn kachel(
        &self,
        gpu: &Gpu,
        src: &Rgb16Image,
        params: &DevelopParams,
        r: RenderRef,
        stop: &dyn Fn() -> bool,
        stats: &mut ExportStats,
    ) -> Result<Vec<u16>, GpuError> {
        // Im OOM-Bereich (Review r1 GPU-2): ein OOM des Fenster-Uploads wird
        // `OutOfMemory` (Halbieren) statt eines unbehandelten Fehlers.
        let limit = self.window_limit.load(Ordering::Relaxed);
        if limit > 0 && (r.window[2] > limit || r.window[3] > limit) {
            return Err(GpuError::TextureTooLarge {
                width: r.window[2],
                height: r.window[3],
                max: limit,
            });
        }
        let teil = ausschnitt(src, r.window);
        let fenster = self
            .dev
            .anlegen(gpu, || SourceTexture::upload(gpu, &teil))??;
        drop(teil);
        let messen = sperre(&self.ns_override).is_empty();
        let mut erster_fehler: Option<GpuError> = None;
        let sched = &self.sched;
        let tex =
            self.dev
                .render_uncached_ref(gpu, &fenster, params, r, &mut |cmd, vorhergesagt| {
                    if erster_fehler.is_some() {
                        return None;
                    }
                    stats.predicted_ms.push(vorhergesagt);
                    let belastet = sched.loaded();
                    match sched.submit_background_or_stop(
                        &gpu.device,
                        &gpu.queue,
                        cmd,
                        vorhergesagt,
                        stop,
                    ) {
                        // Nur unbelastete Paesse in die Vorhersage (wie
                        // `ThumbRenderer`, 5A).
                        Ok(ms) => (messen && !belastet && !sched.loaded()).then_some(ms),
                        Err(e) => {
                            erster_fehler = Some(e);
                            None
                        }
                    }
                })?;
        if let Some(e) = erster_fehler {
            // Geraeteverlust gewinnt vor dem Fehlertext des Schedulers
            // (Review r1 GPU-5 b).
            return Err(gpu.check_lost().err().unwrap_or(e));
        }
        stats.predicted_ms.push(KOPIE_MS);
        lies_rgb16(gpu, &self.dev, sched, &tex, stop)
    }
}

/// Raster der Ausgabe `out` aus Kacheln mit Kante `edge` (Randkacheln
/// kleiner), zeilenweise von oben links.
fn raster(out: [u32; 2], edge: u32) -> Vec<[u32; 4]> {
    let edge = edge.max(1);
    let mut v = Vec::new();
    let mut y = 0;
    while y < out[1] {
        let h = edge.min(out[1] - y);
        let mut x = 0;
        while x < out[0] {
            let w = edge.min(out[0] - x);
            v.push([x, y, w, h]);
            x += w;
        }
        y += h;
    }
    v
}

/// Halbiert eine Kachel in jeder Richtung, deren Kante ueber
/// `EXPORT_TILE_MIN` liegt (2 bzw. 4 Teile, oben links zuerst).
fn halbieren(t: [u32; 4]) -> Vec<[u32; 4]> {
    let teile = |a: u32, n: u32| -> Vec<(u32, u32)> {
        if n > EXPORT_TILE_MIN {
            let h = n.div_ceil(2);
            vec![(a, h), (a + h, n - h)]
        } else {
            vec![(a, n)]
        }
    };
    let mut v = Vec::new();
    for (y, h) in teile(t[1], t[3]) {
        for (x, w) in teile(t[0], t[2]) {
            v.push([x, y, w, h]);
        }
    }
    v
}

/// Quellfenster (x, y, w, h) der Kachel `tile` der Ausgabe `out` fuer die
/// Quelle `src_size`: Bild der Kachel unter der UV-Matrix der ganzen
/// Ausgabe (f64, `uv_transform_matrix_f64`) und der Linse (Brown-Conrady
/// 1-Term mit dem Faktor fuer G sowie, bei aktiver TCA, fuer R und B, wie
/// `develop.wgsl`), umschliessend, plus 1 Texel (bilineares Lesen) und
/// `EXPORT_TILE_BORDER`, an der Quelle geklemmt.
///
/// Abgetastet wird ein Raster ueber die ganze Kachelflaeche (Pixelkanten,
/// Abstand `WINDOW_SAMPLE_STEP`, die Gegenkanten immer dabei), nicht nur
/// Ecken und Kantenmitten: die Verzeichnung ist zwischen den Ecken nicht
/// monoton (eine Kante, die die Bildmitte kreuzt, woelbt sich in der Mitte
/// am weitesten; ausserhalb von UV 0..1 kann `1 + 3 k r^2` das Vorzeichen
/// wechseln, dann liegt das Extrem sogar im Innern). Zwischen zwei
/// Stuetzpunkten weicht die Abbildung um hoechstens `s^2 / 8 * |f''|`
/// von der Sehne ab, bei s = 8 Ausgabe-Pixeln weit unter einem Texel; das
/// deckt das zusaetzliche Texel mit ab.
pub fn source_window(
    params: &DevelopParams,
    src_size: [u32; 2],
    out: [u32; 2],
    tile: [u32; 4],
) -> [u32; 4] {
    let [sw, sh] = src_size.map(f64::from);
    let g = &params.geometry;
    let m = uv_transform_matrix_f64(&g.crop, g.straighten_angle, sw / sh);
    let lens = clamp_lens(g.lens);
    let tca = lens.tca_r.abs() > 0.001 || lens.tca_b.abs() > 0.001;
    let kg = lens.distortion * DISTORTION_GAIN;
    let mut faktoren = Vec::with_capacity(3);
    if lens.distortion != 0.0 || tca {
        faktoren.push(kg);
        if tca {
            faktoren.push(kg + lens.tca_r * TCA_GAIN);
            faktoren.push(kg + lens.tca_b * TCA_GAIN);
        }
    }
    let stuetzen = |a: u32, n: u32| -> Vec<f64> {
        let mut v: Vec<f64> = (0..n)
            .step_by(WINDOW_SAMPLE_STEP as usize)
            .map(|i| f64::from(a + i))
            .collect();
        v.push(f64::from(a + n));
        v
    };
    let xs = stuetzen(tile[0], tile[2]);
    let ys = stuetzen(tile[1], tile[3]);
    let [ow, oh] = out.map(f64::from);
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut nan = false;
    // Lesepunkte zuerst an die Quelle klemmen (der Sampler klemmt an den
    // Kantentexel, `ClampToEdge`), erst danach den Rand aufschlagen: auch
    // der Kantentexel braucht seine 64 Texel Nachbarschaft im Fenster.
    let mut nimm = |u: f64, v: f64| {
        if u.is_nan() || v.is_nan() {
            nan = true;
            return;
        }
        let (px, py) = ((u * sw).clamp(0.0, sw), (v * sh).clamp(0.0, sh));
        x0 = x0.min(px);
        y0 = y0.min(py);
        x1 = x1.max(px);
        y1 = y1.max(py);
    };
    for &y in &ys {
        for &x in &xs {
            let (u, v) = apply_uv_f64(&m, x / ow, y / oh);
            if faktoren.is_empty() {
                nimm(u, v);
                continue;
            }
            let (du, dv) = (u - 0.5, v - 0.5);
            let r2 = du * du + dv * dv;
            for &k in &faktoren {
                nimm(du * (1.0 + k * r2) + 0.5, dv * (1.0 + k * r2) + 0.5);
            }
        }
    }
    let (sw_u, sh_u) = (src_size[0], src_size[1]);
    // Nicht endliche Geometrie (NaN-Winkel): ganze Quelle.
    if nan || !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
        return [0, 0, sw_u, sh_u];
    }
    let rand = f64::from(EXPORT_TILE_BORDER) + 1.0;
    let klemme = |p: f64, max: u32| -> u32 { p.clamp(0.0, f64::from(max)) as u32 };
    // Mindestens 1 Texel breit (nur Absicherung, die geklemmten Lesepunkte
    // liegen immer in der Quelle).
    let ax = klemme((x0 - rand).floor(), sw_u).min(sw_u - 1);
    let ay = klemme((y0 - rand).floor(), sh_u).min(sh_u - 1);
    let bx = klemme((x1 + rand).ceil(), sw_u).max(ax + 1);
    let by = klemme((y1 + rand).ceil(), sh_u).max(ay + 1);
    [ax, ay, bx - ax, by - ay]
}

/// Ausschnitt `f` (x, y, w, h) einer `Rgb16Image` (Kopie der Zeilen).
fn ausschnitt(img: &Rgb16Image, f: [u32; 4]) -> Rgb16Image {
    if f == [0, 0, img.width, img.height] {
        return img.clone();
    }
    let mut data = Vec::with_capacity(f[2] as usize * f[3] as usize * 3);
    let breite = img.width as usize;
    for y in f[1] as usize..(f[1] + f[3]) as usize {
        let s = (y * breite + f[0] as usize) * 3;
        data.extend_from_slice(&img.data[s..s + f[2] as usize * 3]);
    }
    Rgb16Image {
        width: f[2],
        height: f[3],
        data,
    }
}

/// Setzt die Kachel `t` (RGB16) in das Ergebnis der Breite `w`.
fn einsetzen(ziel: &mut [u16], w: u32, t: [u32; 4], kachel: &[u16]) {
    let zeile = t[2] as usize * 3;
    for j in 0..t[3] as usize {
        let d = ((t[1] as usize + j) * w as usize + t[0] as usize) * 3;
        ziel[d..d + zeile].copy_from_slice(&kachel[j * zeile..(j + 1) * zeile]);
    }
}

/// Half -> u16 wie im Export: `(f.clamp(0, 1) * 65535).round()`, NaN = 0.
pub fn half_to_u16(bits: u16) -> u16 {
    let f = half_to_f32(bits);
    if f.is_nan() {
        return 0;
    }
    (f.clamp(0.0, 1.0) * 65535.0).round() as u16
}

/// LUT Half-Bits -> `half_to_u16` (einmal gebaut, 128 KB). Der Readback
/// wandelt je Export ~73 Mio. Werte; einzeln gerechnet kostete das auf
/// einem Zen-3-Kern ~850 ms je 24-MP-Bild.
fn half_u16_lut() -> &'static [u16; 65536] {
    static LUT: OnceLock<Box<[u16; 65536]>> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut lut = Box::new([0u16; 65536]);
        for (bits, slot) in (0..=u16::MAX).zip(lut.iter_mut()) {
            *slot = half_to_u16(bits);
        }
        lut
    })
}

/// Gelesener `Rgba16Float`-Puffer (`h` Zeilen zu `padded` Bytes, je Zeile
/// `w` Texel) -> RGB16 (Alpha und Polsterung fallen weg), Werte wie
/// `half_to_u16`.
fn rgba16f_zu_rgb16(mapped: &[u8], w: u32, h: u32, padded: u32) -> Vec<u16> {
    let lut = half_u16_lut();
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0u16; w * h * 3];
    if w == 0 {
        return out;
    }
    let zeilen = mapped.chunks(padded as usize).take(h);
    for (zeile, ziel) in zeilen.zip(out.chunks_exact_mut(w * 3)) {
        let texel = zeile[..w * 8].as_chunks::<8>().0;
        for (t, d) in texel.iter().zip(ziel.as_chunks_mut::<3>().0) {
            for (c, v) in d.iter_mut().enumerate() {
                *v = lut[usize::from(u16::from_le_bytes([t[2 * c], t[2 * c + 1]]))];
            }
        }
    }
    out
}

/// Kopiert `tex` (`Rgba16Float`) ueber den Scheduler in einen Puffer, liest
/// ihn auf diesem Thread und liefert RGB16 (Alpha faellt weg).
fn lies_rgb16(
    gpu: &Gpu,
    dev: &Developer,
    sched: &GpuScheduler,
    tex: &wgpu::Texture,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<u16>, GpuError> {
    let (w, h) = (tex.width(), tex.height());
    let row = w * 8;
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    // Im OOM-Bereich (Review r1 GPU-2).
    let buffer = dev.anlegen(gpu, || {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("export-readback"),
            size: u64::from(padded) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        })
    })?;
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("export-readback"),
        });
    encoder.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        tex.size(),
    );
    sched
        .submit_background_or_stop(&gpu.device, &gpu.queue, encoder.finish(), KOPIE_MS, stop)
        .map_err(|e| gpu.check_lost().err().unwrap_or(e))?;
    let slice = buffer.slice(..);
    let (stx, srx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = stx.send(r);
    });
    let poll = gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(READBACK_WARTEN),
    });
    crate::pipeline::__warte_auf_abbildung(poll, &srx, READBACK_WARTEN)
        .map_err(|e| gpu.check_lost().err().unwrap_or(e))?;
    let mapped = slice
        .get_mapped_range()
        .map_err(|e| GpuError::Readback(format!("Puffer nicht lesbar: {e}")))?;
    let out = rgba16f_zu_rgb16(&mapped, w, h, padded);
    drop(mapped);
    buffer.unmap();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::adjustments::Adjustments;
    use lumen_core::lens::LensCorrection;
    use lumen_core::transform::CropRect;

    use crate::params::Geometry;

    #[test]
    fn raster_deckt_ausgabe() {
        let r = raster([2500, 1100], 1024);
        assert_eq!(r.len(), 6);
        assert_eq!(r[2], [2048, 0, 452, 1024]);
        assert_eq!(r[5], [2048, 1024, 452, 76]);
        let flaeche: u64 = r.iter().map(|t| u64::from(t[2]) * u64::from(t[3])).sum();
        assert_eq!(flaeche, 2500 * 1100);
    }

    #[test]
    fn halbieren_bis_min() {
        assert_eq!(
            halbieren([0, 0, 1024, 1000]),
            vec![
                [0, 0, 512, 500],
                [512, 0, 512, 500],
                [0, 500, 512, 500],
                [512, 500, 512, 500]
            ]
        );
        assert_eq!(
            halbieren([10, 20, 300, 100]),
            vec![[10, 20, 150, 100], [160, 20, 150, 100]]
        );
        assert_eq!(halbieren([0, 0, 128, 128]), vec![[0, 0, 128, 128]]);
    }

    #[test]
    fn half_auf_u16() {
        assert_eq!(half_to_u16(0x3c00), 65535); // 1.0
        assert_eq!(half_to_u16(0x0000), 0);
        assert_eq!(half_to_u16(0xbc00), 0); // -1.0
        assert_eq!(half_to_u16(0x3800), 32768); // 0.5 -> 32767.5 -> 32768
        assert_eq!(half_to_u16(0x7e00), 0); // NaN
        assert_eq!(half_to_u16(0x4000), 65535); // 2.0
    }

    /// Die Readback-Umwandlung liefert fuer jedes der 65 536 Half-Bitmuster
    /// genau `half_to_u16`, laesst Alpha und die Zeilenpolsterung weg und
    /// haelt die Kanalreihenfolge.
    #[test]
    fn readback_umwandlung_wie_half_to_u16() {
        // 2 * 65 536 Pixel: jedes Bitmuster einmal in R, G und B (versetzt),
        // Alpha und Polsterung mit Muell gefuellt.
        let (w, h) = (512u32, 256u32);
        let row = w as usize * 8;
        let padded = row + 256;
        let mut mapped = vec![0xABu8; padded * h as usize];
        let mut erwartet = Vec::with_capacity(w as usize * h as usize * 3);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = (y * w as usize + x) as u32;
                let kanaele = [i as u16, (i + 21_845) as u16, (i + 43_690) as u16];
                let p = y * padded + x * 8;
                for (c, bits) in kanaele.iter().enumerate() {
                    mapped[p + 2 * c..p + 2 * c + 2].copy_from_slice(&bits.to_le_bytes());
                    erwartet.push(half_to_u16(*bits));
                }
                mapped[p + 6..p + 8].copy_from_slice(&0x7e00u16.to_le_bytes());
            }
        }
        assert_eq!(rgba16f_zu_rgb16(&mapped, w, h, padded as u32), erwartet);
    }

    fn geo_params(angle_deg: f64, distortion: f64, tca: f64, rand: f64) -> DevelopParams {
        DevelopParams::from_adjustments(&Adjustments::new_image()).with_geometry(Geometry {
            crop: CropRect {
                x0: rand,
                y0: rand,
                x1: 1.0 - rand,
                y1: 1.0 - rand,
            },
            straighten_angle: angle_deg.to_radians(),
            lens: LensCorrection {
                distortion,
                vignette: 0.0,
                tca_r: tca,
                tca_b: -tca,
            },
        })
    }

    /// Jeder Lesepunkt jedes Pixelzentrums der Kachel (alle drei Faktoren)
    /// samt bilinearem Nachbar liegt mit `EXPORT_TILE_BORDER` Abstand im
    /// Fenster, soweit die Nachbarn in der Quelle liegen (Lesepunkte
    /// ausserhalb wie der Sampler an die Quelle geklemmt).
    #[test]
    fn fenster_umschliesst_alle_lesepunkte() {
        let src = [3000u32, 2000];
        // Crop 0..1 mit Verzeichnung +1: die Randkacheln lesen ganz
        // ausserhalb der Quelle (Review Task 6, I1); Kante 296 laesst eine
        // 40 px schmale Restkachel (3000 = 10 * 296 + 40).
        for (angle, dist, tca, rand, kante) in [
            (7.0, 0.4, 0.5, 0.1, 300),
            (7.0, -1.0, -1.0, 0.1, 300),
            (-12.0, 1.0, 1.0, 0.1, 300),
            (0.0, 0.0, 0.0, 0.1, 300),
            (0.0, 1.0, 0.0, 0.0, 296),
            (3.0, 1.0, 1.0, 0.0, 296),
        ] {
            let p = geo_params(angle, dist, tca, rand);
            let out = output_size(src[0], src[1], &p);
            let g = &p.geometry;
            let m = uv_transform_matrix_f64(&g.crop, g.straighten_angle, 1.5);
            let lens = clamp_lens(g.lens);
            let kg = lens.distortion * DISTORTION_GAIN;
            let ks = [kg, kg + lens.tca_r * TCA_GAIN, kg + lens.tca_b * TCA_GAIN];
            for t in raster(out, kante) {
                let f = source_window(&p, src, out, t);
                // Der Sampler klemmt an den Kantentexel; jeder gelesene
                // Texel braucht 1 (bilinear) + EXPORT_TILE_BORDER Nachbarn
                // im Fenster, soweit es sie in der Quelle gibt.
                let innen = |px: f64, a: u32, n: u32, ganz: u32| {
                    let ganz = f64::from(ganz);
                    let px = px.clamp(0.0, ganz);
                    let r = 1.0 + f64::from(EXPORT_TILE_BORDER);
                    (px - r).max(0.0) >= f64::from(a) && (px + r).min(ganz) <= f64::from(a + n)
                };
                for y in t[1]..t[1] + t[3] {
                    for x in t[0]..t[0] + t[2] {
                        let (u, v) = apply_uv_f64(
                            &m,
                            (f64::from(x) + 0.5) / f64::from(out[0]),
                            (f64::from(y) + 0.5) / f64::from(out[1]),
                        );
                        let (du, dv) = (u - 0.5, v - 0.5);
                        let r2 = du * du + dv * dv;
                        for k in ks {
                            let px = (du * (1.0 + k * r2) + 0.5) * 3000.0;
                            let py = (dv * (1.0 + k * r2) + 0.5) * 2000.0;
                            assert!(
                                innen(px, f[0], f[2], src[0]) && innen(py, f[1], f[3], src[1]),
                                "Winkel {angle} Linse {dist}/{tca} Kachel {t:?} Pixel \
                                 ({x}, {y}) liest ({px:.2}, {py:.2}) ausserhalb {f:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fenster_ohne_geometrie_ist_kachel_plus_rand() {
        let p = DevelopParams::from_adjustments(&Adjustments::new_image());
        let f = source_window(&p, [2000, 1000], [2000, 1000], [512, 256, 256, 256]);
        assert_eq!(f, [512 - 65, 256 - 65, 256 + 130, 256 + 130]);
        let f = source_window(&p, [2000, 1000], [2000, 1000], [0, 0, 256, 256]);
        assert_eq!(f, [0, 0, 256 + 65, 256 + 65]);
    }
}

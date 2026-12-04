//! Attrappe des Renderers fuer kittest-Tests: keine GPU, zeichnet Aufrufe
//! auf, Ergebnisse (Histogramm, Readback, Aufbereitungsfehler, Verlust,
//! Adapter) gibt der Test ueber `FakeHandle` vor. Die Zielgroessen folgen wie
//! beim `WgpuRenderer` `lumen_gpu::output_size` der gerenderten Parameter;
//! `FakeHandle::script_target_oom` laesst die naechste Neuanlage scheitern.
//!
//! Anlegen im Builder von kittest:
//! `Harness::new_eframe(|cc| { let (r, h) = FakeRenderer::new(&cc.egui_ctx); … })`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use egui::{Color32, ColorImage, TextureHandle, TextureId, TextureOptions};
use lumen_core::histogram::HistogramBins;
use lumen_gpu::{AdapterSummary, DevelopParams, ReadbackData, output_size};

use super::{
    FrameTimings, PrepareJob, PreparedKind, PreparedValue, Preparer, ReadbackRequest, RenderError,
    Renderer, Target,
};

/// Ein aufgezeichneter (gelungener) `render`-Aufruf.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderCall {
    pub target: Target,
    pub params: DevelopParams,
    /// Groesse des beschriebenen Ziels nach der Anpassung (`Drag` ohne
    /// eigene Textur = `out_full`).
    pub size: [u32; 2],
}

/// Aufbereitetes Bild der Attrappe: Art und Groesse, `drag` = Groesse der
/// Drag-Textur (nur Proxy, `None` bei Drag-Kante = Proxy-Kante).
#[derive(Debug, Clone, PartialEq)]
pub struct FakePrepared {
    pub kind: PreparedKind,
    pub generation: u64,
    pub size: [u32; 2],
    pub drag: Option<[u32; 2]>,
}

impl PreparedValue for FakePrepared {
    fn kind(&self) -> PreparedKind {
        self.kind
    }
}

#[derive(Default)]
struct Zustand {
    calls: Vec<RenderCall>,
    installs: Vec<PreparedKind>,
    histogram_requests: Vec<Target>,
    readback_requests: Vec<(Target, ReadbackRequest)>,
    readbacks: VecDeque<Result<ReadbackData, RenderError>>,
    histograms: VecDeque<HistogramBins>,
    prepare_errors: VecDeque<RenderError>,
    /// Ein Histogramm-Lauf ist unterwegs.
    histogramm_offen: bool,
    /// Anfrage waehrend eines Laufs: wird nach dessen Abholung neu gestellt
    /// (wie `WgpuRenderer`).
    histogramm_nachlauf: bool,
    lost: Option<String>,
    adapter: Option<AdapterSummary>,
    timings: FrameTimings,
    /// Aufrufe von `reset_timings`.
    timing_resets: usize,
    /// Die naechste Ziel-Neuanlage scheitert mit `RenderError::oom`.
    target_oom: bool,
}

/// Zugriff des Tests auf die Attrappe, auch nachdem der Renderer in die App
/// gewandert ist.
#[derive(Clone, Default)]
pub struct FakeHandle(Arc<Mutex<Zustand>>);

impl FakeHandle {
    fn z(&self) -> MutexGuard<'_, Zustand> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn calls(&self) -> Vec<RenderCall> {
        self.z().calls.clone()
    }

    pub fn installs(&self) -> Vec<PreparedKind> {
        self.z().installs.clone()
    }

    pub fn histogram_requests(&self) -> Vec<Target> {
        self.z().histogram_requests.clone()
    }

    /// Histogramm-Lauf oder Nachlauf offen (wie `Renderer::histogram_pending`).
    pub fn histogram_pending(&self) -> bool {
        let z = self.z();
        z.histogramm_offen || z.histogramm_nachlauf
    }

    pub fn readback_requests(&self) -> Vec<(Target, ReadbackRequest)> {
        self.z().readback_requests.clone()
    }

    /// Ergebnis fuer den naechsten offenen Readback (der Reihe nach).
    pub fn script_readback(&self, r: Result<ReadbackData, RenderError>) {
        self.z().readbacks.push_back(r);
    }

    /// Ergebnis fuer das naechste `take_histogram` nach einer Anfrage.
    pub fn script_histogram(&self, h: HistogramBins) {
        self.z().histograms.push_back(h);
    }

    /// Der naechste Aufbereitungsauftrag scheitert mit diesem Fehler.
    pub fn script_prepare_error(&self, e: RenderError) {
        self.z().prepare_errors.push_back(e);
    }

    /// Die naechste Neuanlage der Ziele (Groessenwechsel) scheitert mit
    /// `RenderError { oom: true, .. }`; die Ziele bleiben, nichts wird
    /// aufgezeichnet.
    pub fn script_target_oom(&self) {
        self.z().target_oom = true;
    }

    pub fn set_lost(&self, grund: String) {
        self.z().lost = Some(grund);
    }

    pub fn set_adapter(&self, a: AdapterSummary) {
        self.z().adapter = Some(a);
    }

    pub fn set_timings(&self, t: FrameTimings) {
        self.z().timings = t;
    }

    /// Wie oft die App die Messfenster geleert hat (`reset_timings`).
    pub fn timing_resets(&self) -> usize {
        self.z().timing_resets
    }
}

/// Readback-Ergebnis mit einem um `tilt_deg` geneigten Horizont (oben
/// hell, unten dunkel, weiche Kante ueber etwa zwei Pixel) fuer die
/// Auto-Begradigen-Tests.
pub fn tilted_horizon(w: u32, h: u32, tilt_deg: f64) -> ReadbackData {
    let steigung = tilt_deg.to_radians().tan();
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let kante = f64::from(h) / 2.0 + steigung * (f64::from(x) - f64::from(w) / 2.0);
            // 0 oben (hell) .. 1 unten (dunkel), linear ueber +-1 Pixel.
            let t = ((f64::from(y) + 0.5 - kante) / 2.0 + 0.5).clamp(0.0, 1.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let v = (220.0 - 180.0 * t).round() as u8;
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    ReadbackData {
        width: w,
        height: h,
        rgba,
    }
}

/// Standard-Adapter der Attrappe.
pub fn fake_adapter() -> AdapterSummary {
    AdapterSummary {
        name: "Fake".to_string(),
        device_type: wgpu::DeviceType::DiscreteGpu,
        backend: wgpu::Backend::Vulkan,
        software: false,
    }
}

/// Aktuelle Zielgroessen der Attrappe (wie `ProxySatz` im `WgpuRenderer`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ziele {
    full: [u32; 2],
    drag: Option<[u32; 2]>,
    before: [u32; 2],
}

/// Renderer ohne GPU mit festen 1x1-Texturen je Ziel.
pub struct FakeRenderer {
    handle: FakeHandle,
    /// Full, Drag, Before, Vorschau (Handles halten die Texturen am Leben).
    texturen: [TextureHandle; 4],
    proxy: Option<FakePrepared>,
    ziele: Option<Ziele>,
    preview: Option<FakePrepared>,
    readback_offen: bool,
}

impl FakeRenderer {
    pub fn new(ctx: &egui::Context) -> (FakeRenderer, FakeHandle) {
        let handle = FakeHandle::default();
        let farben = [
            Color32::from_rgb(128, 128, 128),
            Color32::from_rgb(96, 96, 96),
            Color32::from_rgb(64, 64, 64),
            Color32::from_rgb(160, 160, 160),
        ];
        let texturen = std::array::from_fn(|i| {
            ctx.load_texture(
                format!("lumen-fake-{i}"),
                ColorImage::filled([1, 1], farben[i]),
                TextureOptions::LINEAR,
            )
        });
        (
            FakeRenderer {
                handle: handle.clone(),
                texturen,
                proxy: None,
                ziele: None,
                preview: None,
                readback_offen: false,
            },
            handle,
        )
    }

    fn id(&self, i: usize) -> TextureId {
        self.texturen[i].id()
    }
}

impl Renderer for FakeRenderer {
    type Prepared = FakePrepared;

    fn preparer(&self) -> Preparer<FakePrepared> {
        let handle = self.handle.clone();
        Arc::new(move |job: PrepareJob| {
            if let Some(e) = handle.z().prepare_errors.pop_front() {
                return Err(e);
            }
            let kind = job.kind();
            let generation = job.generation();
            Ok(match job {
                PrepareJob::Preview { width, height, .. } => FakePrepared {
                    kind,
                    generation,
                    size: [width, height],
                    drag: None,
                },
                PrepareJob::Proxy {
                    proxy, drag_edge, ..
                } => {
                    let (w, h) = (proxy.width, proxy.height);
                    let kante = w.max(h);
                    let drag = (drag_edge > 0 && drag_edge < kante).then(|| {
                        let s = f64::from(drag_edge) / f64::from(kante);
                        [
                            ((f64::from(w) * s).round() as u32).max(1),
                            ((f64::from(h) * s).round() as u32).max(1),
                        ]
                    });
                    FakePrepared {
                        kind,
                        generation,
                        size: [w, h],
                        drag,
                    }
                }
            })
        })
    }

    fn install(&mut self, p: FakePrepared) {
        self.handle.z().installs.push(p.kind);
        match p.kind {
            PreparedKind::Preview => self.preview = Some(p),
            PreparedKind::Proxy => {
                self.ziele = Some(Ziele {
                    full: p.size,
                    drag: p.drag,
                    before: p.size,
                });
                self.proxy = Some(p);
            }
        }
    }

    fn clear(&mut self) {
        self.proxy = None;
        self.ziele = None;
        self.preview = None;
        // Offene Anfragen gehoeren zum alten Bild (wie `WgpuRenderer`).
        self.readback_offen = false;
        let mut z = self.handle.z();
        z.histogramm_offen = false;
        z.histogramm_nachlauf = false;
    }

    fn render(&mut self, t: Target, p: &DevelopParams) -> Result<(), RenderError> {
        let (Some(proxy), Some(alt)) = (self.proxy.as_ref(), self.ziele) else {
            return Err(RenderError::gpu("render ohne Proxy"));
        };
        let voll = output_size(proxy.size[0], proxy.size[1], p);
        let neu = Ziele {
            full: voll,
            drag: proxy.drag.map(|d| output_size(d[0], d[1], p)),
            before: voll,
        };
        let mut z = self.handle.z();
        if neu != alt {
            if std::mem::take(&mut z.target_oom) {
                return Err(RenderError::oom("Attrappe"));
            }
            self.ziele = Some(neu);
        }
        let size = match t {
            Target::Full => neu.full,
            Target::Drag => neu.drag.unwrap_or(neu.full),
            Target::Before => neu.before,
        };
        z.calls.push(RenderCall {
            target: t,
            params: p.clone(),
            size,
        });
        Ok(())
    }

    fn texture(&self, t: Target) -> Option<(TextureId, [u32; 2])> {
        let z = self.ziele.as_ref()?;
        match t {
            Target::Full => Some((self.id(0), z.full)),
            Target::Drag => z.drag.map(|d| (self.id(1), d)),
            Target::Before => Some((self.id(2), z.before)),
        }
    }

    fn preview_texture(&self) -> Option<(TextureId, [u32; 2])> {
        self.preview.as_ref().map(|p| (self.id(3), p.size))
    }

    fn source_size(&self) -> Option<[u32; 2]> {
        self.proxy.as_ref().map(|p| p.size)
    }

    fn request_histogram(&mut self, t: Target) {
        let mut z = self.handle.z();
        z.histogram_requests.push(t);
        if z.histogramm_offen {
            z.histogramm_nachlauf = true;
        } else {
            z.histogramm_offen = true;
        }
    }

    fn take_histogram(&mut self) -> Option<HistogramBins> {
        let mut z = self.handle.z();
        if !z.histogramm_offen {
            return None;
        }
        let h = z.histograms.pop_front();
        if h.is_some() {
            // Der wartende Nachlauf startet jetzt.
            z.histogramm_offen = std::mem::take(&mut z.histogramm_nachlauf);
        }
        h
    }

    fn histogram_pending(&self) -> bool {
        self.handle.histogram_pending()
    }

    fn request_readback(&mut self, t: Target, r: ReadbackRequest) -> bool {
        if self.readback_offen {
            return false;
        }
        self.handle.z().readback_requests.push((t, r));
        self.readback_offen = true;
        true
    }

    fn take_readback(&mut self) -> Option<Result<ReadbackData, RenderError>> {
        if !self.readback_offen {
            return None;
        }
        let r = self.handle.z().readbacks.pop_front();
        if r.is_some() {
            self.readback_offen = false;
        }
        r
    }

    fn poll(&mut self) {}

    fn timings(&self) -> FrameTimings {
        self.handle.z().timings
    }

    /// Zaehlt nur; die Zeiten setzt der Test (`set_timings`).
    fn reset_timings(&mut self) {
        self.handle.z().timing_resets += 1;
    }

    fn lost(&self) -> Option<String> {
        self.handle.z().lost.clone()
    }

    fn adapter(&self) -> AdapterSummary {
        self.handle.z().adapter.clone().unwrap_or_else(fake_adapter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::adjustments::Adjustments;
    use lumen_raw::Rgb16Image;

    fn proxy(w: u32, h: u32) -> PrepareJob {
        PrepareJob::Proxy {
            generation: 3,
            proxy: Rgb16Image {
                width: w,
                height: h,
                data: vec![0; (w * h * 3) as usize],
            },
            drag_edge: 960,
        }
    }

    #[test]
    fn attrappe_zeichnet_auf() {
        let ctx = egui::Context::default();
        let (mut r, h) = FakeRenderer::new(&ctx);
        assert_eq!(r.texture(Target::Full), None);
        assert_eq!(r.adapter(), fake_adapter());
        let prep = r.preparer();
        let p = prep(proxy(1200, 800)).unwrap();
        assert_eq!((p.kind(), p.generation), (PreparedKind::Proxy, 3));
        r.install(p);
        let (full, s) = r.texture(Target::Full).unwrap();
        assert_eq!(s, [1200, 800]);
        assert_eq!(r.texture(Target::Drag).map(|d| d.1), Some([960, 640]));
        let params = DevelopParams::from_adjustments(&Adjustments::new_image());
        r.render(Target::Drag, &params).unwrap();
        assert_eq!(
            h.calls(),
            vec![RenderCall {
                target: Target::Drag,
                params,
                size: [960, 640],
            }]
        );
        assert_eq!(h.installs(), vec![PreparedKind::Proxy]);
        r.install(prep(proxy(900, 600)).unwrap());
        assert_eq!(r.texture(Target::Full), Some((full, [900, 600])));
        assert_eq!(r.texture(Target::Drag), None, "Kante 900 <= 960");
    }

    #[test]
    fn attrappe_skript() {
        let ctx = egui::Context::default();
        let (mut r, h) = FakeRenderer::new(&ctx);
        h.script_prepare_error(RenderError::new("kaputt"));
        let prep = r.preparer();
        assert_eq!(prep(proxy(10, 10)).unwrap_err(), RenderError::new("kaputt"));
        assert!(prep(proxy(10, 10)).is_ok(), "Fehler gilt einmal");

        assert!(r.request_readback(Target::Full, ReadbackRequest::Whole));
        assert!(!r.request_readback(Target::Full, ReadbackRequest::Texel([1, 2])));
        assert_eq!(r.take_readback(), None, "noch kein Ergebnis");
        h.script_readback(Err(RenderError::new("x")));
        assert_eq!(r.take_readback(), Some(Err(RenderError::new("x"))));
        assert_eq!(
            h.readback_requests(),
            vec![(Target::Full, ReadbackRequest::Whole)]
        );

        r.request_histogram(Target::Before);
        assert_eq!(r.take_histogram(), None);
        let bins = HistogramBins {
            r: vec![1],
            g: vec![2],
            b: vec![3],
            max: 3,
        };
        h.script_histogram(bins.clone());
        assert_eq!(r.take_histogram(), Some(bins.clone()));
        assert_eq!(h.histogram_requests(), vec![Target::Before]);

        // Anfrage waehrend eines Laufs: nach Abholung neu gestellt.
        let zweite = HistogramBins {
            r: vec![4],
            g: vec![5],
            b: vec![6],
            max: 6,
        };
        r.request_histogram(Target::Drag);
        r.request_histogram(Target::Full);
        h.script_histogram(bins.clone());
        h.script_histogram(zweite.clone());
        assert!(r.histogram_pending());
        assert_eq!(r.take_histogram(), Some(bins));
        assert!(r.histogram_pending(), "Nachlauf laeuft");
        assert_eq!(r.take_histogram(), Some(zweite));
        assert!(!r.histogram_pending());
        assert_eq!(r.take_histogram(), None);

        h.set_lost("weg".into());
        assert_eq!(r.lost(), Some("weg".into()));
    }

    #[test]
    fn attrappe_zielgroesse_und_oom() {
        let ctx = egui::Context::default();
        let (mut r, h) = FakeRenderer::new(&ctx);
        let prep = r.preparer();
        r.install(prep(proxy(1200, 800)).unwrap());
        let full = r.texture(Target::Full).unwrap().0;
        let crop = lumen_gpu::Geometry {
            crop: lumen_core::transform::CropRect {
                x0: 0.0,
                y0: 0.0,
                x1: 0.5,
                y1: 0.5,
            },
            ..Default::default()
        };
        let p = DevelopParams::from_adjustments(&Adjustments::new_image()).with_geometry(crop);
        h.script_target_oom();
        let e = r.render(Target::Full, &p).unwrap_err();
        assert!(e.oom);
        assert_eq!(
            r.texture(Target::Full),
            Some((full, [1200, 800])),
            "Ziele bleiben"
        );
        assert!(h.calls().is_empty());
        r.render(Target::Full, &p).unwrap();
        assert_eq!(r.texture(Target::Full), Some((full, [600, 400])));
        assert_eq!(r.texture(Target::Drag).map(|d| d.1), Some([480, 320]));
        assert_eq!(r.texture(Target::Before).map(|d| d.1), Some([600, 400]));
        assert_eq!(h.calls()[0].size, [600, 400]);
        // Gleiche Groesse: keine Neuanlage, das OOM-Skript bleibt stehen.
        h.script_target_oom();
        r.render(Target::Drag, &p).unwrap();
        assert_eq!(h.calls()[1].size, [480, 320]);
    }

    #[test]
    fn attrappe_clear_verwirft_offenes() {
        let ctx = egui::Context::default();
        let (mut r, h) = FakeRenderer::new(&ctx);
        assert!(r.request_readback(Target::Full, ReadbackRequest::Whole));
        r.request_histogram(Target::Full);
        r.clear();
        h.script_histogram(HistogramBins {
            r: vec![1],
            g: vec![1],
            b: vec![1],
            max: 1,
        });
        assert_eq!(r.take_histogram(), None, "Histogramm des alten Bildes weg");
        assert_eq!(r.take_readback(), None, "Readback des alten Bildes weg");
        assert!(
            r.request_readback(Target::Full, ReadbackRequest::Texel([0, 0])),
            "neue Anfrage frei"
        );
    }
}

//! Overlay-Mathematik des Editors (N4): Griff-Positionen, Treffertest, Zieh-
//! und Tasten-Rechnung fuer Crop, Verlauf und Radial, Positions-Wertetexte.
//! Rein, ohne egui: Eingang sind das Bildschirm-Rechteck des Bildes
//! (`view::image_rect`), Zeigerpositionen in logischen Pixeln und Crop/Winkel;
//! Ausgang sind Store-Aktionen als Daten (`OverlayEdit`), die die App auf die
//! genannte Maske bzw. den Crop anwendet.
//!
//! Web-Vorlagen: `CropOverlay.tsx`, `LinearMaskOverlay.tsx`,
//! `RadialMaskOverlay.tsx`. Gerechnet wird durchgehend in f64 ueber
//! `uv_transform_matrix_f64` (Ruling 11 N4), nie ueber `UvMat3`.
//!
//! Koordinaten: Ausgabe-UV = UV des angezeigten Bildrechtecks; `forward` bildet
//! Ausgabe-UV auf Quell-UV ab, `inverse` zurueck. Im Crop-Modus zeigt die App
//! das ganze gedrehte Bild (Identitaets-Crop), der Rahmen ist dann
//! `crop_display_rect`. Crop wird nur in Quell-UV gerechnet und geklemmt
//! (Entscheidung des Spec-Autors 25).

use super::LinearPoint;
use super::view::Rect;
use crate::js;
use crate::mask::{
    LinearMask, MaskId, MaskInstance, MaskShape, PointUv, RadialMask, clamp_radius, clamp_uv,
};
use crate::overlay_keys::{NudgeKey, nudge_delta};
use crate::transform::{
    AspectRatio, CropDrag, CropHandle, CropRect, DEFAULT_MIN_CROP_SIZE, UvMat3F64, apply_uv_f64,
    clamp_crop_rect, crop_display_rect, display_delta_to_source, invert_uv_transform_f64,
    update_crop_on_drag, uv_transform_matrix_f64,
};

/// Kantenlaenge der quadratischen Trefferflaeche eines Griffs in Bildschirm-
/// pixeln (konstant bei jedem Zoom, Entscheidung des Spec-Autors 27).
pub const HANDLE_HIT_PX: f64 = 24.0;

/// Punkte des gezeichneten Radial-Umrisses (Spec "Masken", Overlays).
pub const RADIAL_OUTLINE_POINTS: usize = 64;

/// Radien eines Tasten-Nudges. Web (`RadialMaskOverlay.tsx:96-103`) nimmt
/// `max(0,01, r + Delta)` und die Aktion klemmt danach auf [0,02, 1]; das
/// ergab an beiden Grenzen einen leeren Undo-Schritt. Desktop klemmt wie die
/// Aktion (`clamp_radius`) und liefert ohne Aenderung keinen Edit (Review r1
/// CORE-11, r2 CORE-1; Nachtrag Spec N4).
///
/// Punkte und Zentrum: ein Nudge, der nach dem Klemmen am Bildrand nichts
/// aendert, ist ebenfalls kein Edit. Rundungsrest der Hin- und Rueckrechnung
/// (inverse/forward) bis `NUDGE_UNVERAENDERT` gilt als unveraendert.
const NUDGE_UNVERAENDERT: f64 = 1e-9;

/// Alles, was die Overlay-Rechnung ueber das Bild wissen muss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayCtx {
    /// Angezeigtes Bildrechteck auf dem Bildschirm (`view::image_rect`).
    pub image: Rect,
    /// Gespeicherter Crop in Quell-UV.
    pub crop: CropRect,
    /// Begradigungswinkel in Radiant.
    pub angle: f64,
    /// Quell-Breite / Quell-Hoehe.
    pub aspect: f64,
    /// Crop-Modus: Anzeige mit Identitaets-Crop, Crop-Griffe aktiv.
    pub crop_mode: bool,
}

impl OverlayCtx {
    /// Ausgabe-UV -> Quell-UV: `uv_transform_matrix_f64(crop_mode ? IDENTITY : crop, angle, aspect)`.
    pub fn forward(&self) -> UvMat3F64 {
        let crop = if self.crop_mode {
            CropRect::default()
        } else {
            self.crop
        };
        uv_transform_matrix_f64(&crop, self.angle, self.aspect)
    }

    /// Quell-UV -> Ausgabe-UV. Ist `forward` nicht invertierbar (NaN-Winkel),
    /// kommt eine NaN-Matrix: alle Griffe fallen dann weg, nichts wird getroffen.
    pub fn inverse(&self) -> UvMat3F64 {
        invert_uv_transform_f64(&self.forward()).unwrap_or([f64::NAN; 9])
    }

    /// Anzeige-UV -> Quell-UV des Crop-Modus (Identitaets-Crop).
    fn crop_mode_forward(&self) -> UvMat3F64 {
        uv_transform_matrix_f64(&CropRect::default(), self.angle, self.aspect)
    }

    fn screen_of(&self, uv: (f64, f64)) -> (f64, f64) {
        (
            self.image.min[0] + uv.0 * self.image.size[0],
            self.image.min[1] + uv.1 * self.image.size[1],
        )
    }

    /// Bildschirm -> Ausgabe-UV, ungeklemmt; `None` ohne Bildflaeche.
    fn out_uv_of(&self, p: (f64, f64)) -> Option<(f64, f64)> {
        let [w, h] = self.image.size;
        if !(w > 0.0 && h > 0.0) {
            return None;
        }
        Some(((p.0 - self.image.min[0]) / w, (p.1 - self.image.min[1]) / h))
    }

    /// Zeigerweg in Bildschirmpixeln -> Weg in Ausgabe-UV.
    fn delta_uv(&self, from: (f64, f64), to: (f64, f64)) -> Option<(f64, f64)> {
        let [w, h] = self.image.size;
        if !(w > 0.0 && h > 0.0) {
            return None;
        }
        Some(((to.0 - from.0) / w, (to.1 - from.1) / h))
    }
}

/// Ein Griff bzw. eine Flaeche der Overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HandleId {
    Crop(CropHandle),
    CropMove,
    LinearP1,
    LinearP2,
    RadialCenter,
    RadialRx,
    RadialRy,
}

/// Store-Aktion als Daten; die App wendet sie auf den Crop bzw. die Maske `id` an
/// (`set_crop_rect`, `set_linear_mask_point`, `set_radial_mask_center`,
/// `set_radial_mask_radii`). Werte sind noch nicht von der Aktion geklemmt
/// (Radien), der Crop ist bereits `clamp_crop_rect`-fest.
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayEdit {
    Crop(CropRect),
    LinearPoint {
        id: MaskId,
        which: LinearPoint,
        uv: PointUv,
    },
    RadialCenter {
        id: MaskId,
        uv: PointUv,
    },
    RadialRadii {
        id: MaskId,
        rx: f64,
        ry: f64,
    },
}

/// Zustand bei Zug-Beginn: jeder Zug rechnet absolut ab hier (Web `rectAtStart`),
/// fuer Crop und Masken gleich.
#[derive(Clone, Debug, PartialEq)]
pub struct DragStart {
    pub pointer: (f64, f64),
    pub crop: CropRect,
    pub mask: Option<MaskInstance>,
}

/// Position eines Griffs in Prozent der Quelle (AccessKit-Wertetext).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PositionValue {
    Point { x_pct: f64, y_pct: f64 },
    Radius { pct: f64 },
}

fn clamp01(v: f64) -> f64 {
    js::max(0.0, js::min(1.0, v))
}

fn finite(p: (f64, f64)) -> bool {
    p.0.is_finite() && p.1.is_finite()
}

fn linear_of(m: &MaskInstance) -> Option<&LinearMask> {
    match &m.shape {
        MaskShape::Linear(l) => Some(l),
        MaskShape::Radial(_) => None,
    }
}

fn radial_of(m: &MaskInstance) -> Option<&RadialMask> {
    match &m.shape {
        MaskShape::Radial(r) => Some(r),
        MaskShape::Linear(_) => None,
    }
}

/// Punkt eines Crop-Griffs auf einem Rechteck (Ecken exakt, Kanten in der Mitte).
fn handle_point(r: &CropRect, h: CropHandle) -> (f64, f64) {
    let x = if h.has_w() {
        r.x0
    } else if h.has_e() {
        r.x1
    } else {
        (r.x0 + r.x1) / 2.0
    };
    let y = if h.has_n() {
        r.y0
    } else if h.has_s() {
        r.y1
    } else {
        (r.y0 + r.y1) / 2.0
    };
    (x, y)
}

fn mid(r: &CropRect) -> (f64, f64) {
    ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0)
}

/// Ecken nw, ne, se, sw des Crop-Rahmens auf dem Bildschirm (Geometrie des
/// Crop-Modus: `crop_display_rect` auf das Bildrechteck abgebildet). Darf bei
/// Drehung ausserhalb des Bildrechtecks liegen.
pub fn crop_frame(ctx: &OverlayCtx) -> [(f64, f64); 4] {
    let d = crop_display_rect(&ctx.crop, ctx.angle, ctx.aspect);
    [
        ctx.screen_of((d.x0, d.y0)),
        ctx.screen_of((d.x1, d.y0)),
        ctx.screen_of((d.x1, d.y1)),
        ctx.screen_of((d.x0, d.y1)),
    ]
}

/// Die acht Crop-Griffe in `CropHandle::ALL`-Reihenfolge mit Bildschirmposition
/// (Geometrie des Crop-Modus).
pub fn crop_handles(ctx: &OverlayCtx) -> Vec<(HandleId, (f64, f64))> {
    let d = crop_display_rect(&ctx.crop, ctx.angle, ctx.aspect);
    CropHandle::ALL
        .iter()
        .map(|&h| (HandleId::Crop(h), ctx.screen_of(handle_point(&d, h))))
        .filter(|(_, p)| finite(*p))
        .collect()
}

/// Griffe einer Maske mit Bildschirmposition: Verlauf p1, p2; Radial Zentrum,
/// rx bei `inverse(c + (rx, 0))`, ry bei `inverse(c + (0, ry))` (auf der exakt
/// gezeichneten Ellipse, Entscheidung des Spec-Autors 4). Griffe mit nicht
/// endlicher Position fehlen.
pub fn mask_handles(ctx: &OverlayCtx, m: &MaskInstance) -> Vec<(HandleId, (f64, f64))> {
    let inv = ctx.inverse();
    let at = |u: f64, v: f64| ctx.screen_of(apply_uv_f64(&inv, u, v));
    let all = match &m.shape {
        MaskShape::Linear(l) => vec![
            (HandleId::LinearP1, at(l.p1.u, l.p1.v)),
            (HandleId::LinearP2, at(l.p2.u, l.p2.v)),
        ],
        MaskShape::Radial(r) => vec![
            (HandleId::RadialCenter, at(r.center.u, r.center.v)),
            (HandleId::RadialRx, at(r.center.u + r.rx, r.center.v)),
            (HandleId::RadialRy, at(r.center.u, r.center.v + r.ry)),
        ],
    };
    all.into_iter().filter(|(_, p)| finite(*p)).collect()
}

/// Umriss der Radialmaske: `RADIAL_OUTLINE_POINTS` Punkte der Quell-Ellipse
/// `c + (rx cos t, ry sin t)`, `t = 2 pi k / n`, ueber `inverse` auf den
/// Bildschirm (mit Drehung, bewusste Abweichung vom Web). Leer, sobald ein
/// Punkt nicht endlich ist.
pub fn radial_outline(ctx: &OverlayCtx, m: &RadialMask) -> Vec<(f64, f64)> {
    let inv = ctx.inverse();
    let pts: Vec<(f64, f64)> = (0..RADIAL_OUTLINE_POINTS)
        .map(|k| {
            let t = std::f64::consts::TAU * k as f64 / RADIAL_OUTLINE_POINTS as f64;
            let u = m.center.u + m.rx * t.cos();
            let v = m.center.v + m.ry * t.sin();
            ctx.screen_of(apply_uv_f64(&inv, u, v))
        })
        .collect();
    if pts.iter().all(|p| finite(*p)) {
        pts
    } else {
        Vec::new()
    }
}

/// Naechster Griff, dessen quadratische Trefferflaeche den Zeiger enthaelt
/// (Rand inklusive); bei gleichem Abstand gewinnt der erste.
fn nearest(list: &[(HandleId, (f64, f64))], p: (f64, f64)) -> Option<HandleId> {
    let half = HANDLE_HIT_PX / 2.0;
    let mut best: Option<(HandleId, f64)> = None;
    for &(h, q) in list {
        let (dx, dy) = (p.0 - q.0, p.1 - q.1);
        if dx.abs() <= half && dy.abs() <= half {
            let d2 = dx * dx + dy * dy;
            if best.is_none_or(|(_, b)| d2 < b) {
                best = Some((h, d2));
            }
        }
    }
    best.map(|(h, _)| h)
}

/// Treffertest: Griffe der gewaehlten Maske vor Crop-Griffen vor
/// Crop-Verschiebeflaeche (Web: Masken-Overlays liegen ueber dem Crop-Overlay);
/// Crop nur im Crop-Modus.
pub fn hit_test(
    ctx: &OverlayCtx,
    pointer: (f64, f64),
    selected: Option<&MaskInstance>,
) -> Option<HandleId> {
    if let Some(h) = selected.and_then(|m| nearest(&mask_handles(ctx, m), pointer)) {
        return Some(h);
    }
    if !ctx.crop_mode {
        return None;
    }
    if let Some(h) = nearest(&crop_handles(ctx), pointer) {
        return Some(h);
    }
    let [nw, _, se, _] = crop_frame(ctx);
    let inside = (nw.0..=se.0).contains(&pointer.0) && (nw.1..=se.1).contains(&pointer.1);
    inside.then_some(HandleId::CropMove)
}

/// Griff-Zug um `(dx, dy)` in Anzeige-UV (Spec "Crop", Ziehen Schritt 1):
/// `update_crop_on_drag` auf dem Quell-Crop, Groesse von dort, Mitten-
/// Verschiebung ueber `display_delta_to_source`. Gerechnet als Verschiebung des
/// Ergebnisses um `L D - D`, damit es bei 0 Grad bitgleich zum Web ist.
fn crop_handle_step(
    ctx: &OverlayCtx,
    start: &CropRect,
    handle: CropHandle,
    dx: f64,
    dy: f64,
    ratio: AspectRatio,
) -> CropRect {
    let r1 = update_crop_on_drag(&CropDrag {
        current: *start,
        handle,
        dx,
        dy,
        aspect: ratio,
        image_aspect: ctx.aspect,
    });
    let (m1, m0) = (mid(&r1), mid(start));
    let (du, dv) = (m1.0 - m0.0, m1.1 - m0.1);
    let (su, sv) = display_delta_to_source(du, dv, ctx.angle, ctx.aspect);
    let (ou, ov) = (su - du, sv - dv);
    clamp_crop_rect(
        CropRect {
            x0: r1.x0 + ou,
            y0: r1.y0 + ov,
            x1: r1.x1 + ou,
            y1: r1.y1 + ov,
        },
        DEFAULT_MIN_CROP_SIZE,
    )
}

/// Flaechen-Zug um `(dx, dy)` in Anzeige-UV: Quell-Mitte um
/// `display_delta_to_source`, Groesse bleibt, Lage in Quell-UV auf
/// `[0, 1-w]`/`[0, 1-h]` geklemmt (`CropOverlay.tsx:90-97`).
fn crop_move_step(ctx: &OverlayCtx, start: &CropRect, dx: f64, dy: f64) -> CropRect {
    let (su, sv) = display_delta_to_source(dx, dy, ctx.angle, ctx.aspect);
    let w = start.x1 - start.x0;
    let h = start.y1 - start.y0;
    let x0 = js::max(0.0, js::min(1.0 - w, start.x0 + su));
    let y0 = js::max(0.0, js::min(1.0 - h, start.y0 + sv));
    clamp_crop_rect(
        CropRect {
            x0,
            y0,
            x1: x0 + w,
            y1: y0 + h,
        },
        DEFAULT_MIN_CROP_SIZE,
    )
}

/// Ausgabe-UV (wird geklemmt) -> Quell-UV.
fn src_of(ctx: &OverlayCtx, out: (f64, f64)) -> (f64, f64) {
    apply_uv_f64(&ctx.forward(), clamp01(out.0), clamp01(out.1))
}

fn clamped_point(src: (f64, f64)) -> PointUv {
    clamp_uv(PointUv { u: src.0, v: src.1 })
}

/// Zug an Griff `h` von `start` bis `pointer` (absolut ab Zug-Beginn).
///
/// - Crop (nur im Crop-Modus): Zeigerweg / Bildgroesse = `(dx, dy)`, dann
///   `crop_handle_step` bzw. `crop_move_step` auf `start.crop`.
/// - Verlaufspunkt: Zeiger -> Ausgabe-UV geklemmt -> `forward` -> geklemmt (Web).
/// - Zentrum: wie Verlaufspunkt, aber mit Greifversatz (Ausgabe-Lage des
///   Zentrums bei Zug-Beginn + Zeigerweg), damit es beim Greifen nicht springt.
/// - rx/ry: `|src - c|` mit ungeklemmtem `src` (`RadialMaskOverlay.tsx:68-71`),
///   der andere Radius aus `start.mask`.
///
/// `None`, wenn der Griff nicht passt (keine oder andere Maske, Crop ohne
/// Crop-Modus) oder das Bildrechteck keine Flaeche hat.
pub fn drag(
    ctx: &OverlayCtx,
    h: HandleId,
    start: &DragStart,
    pointer: (f64, f64),
    ratio: AspectRatio,
) -> Option<OverlayEdit> {
    let mask = start.mask.as_ref();
    match h {
        HandleId::Crop(handle) => {
            if !ctx.crop_mode {
                return None;
            }
            let (dx, dy) = ctx.delta_uv(start.pointer, pointer)?;
            Some(OverlayEdit::Crop(crop_handle_step(
                ctx,
                &start.crop,
                handle,
                dx,
                dy,
                ratio,
            )))
        }
        HandleId::CropMove => {
            if !ctx.crop_mode {
                return None;
            }
            let (dx, dy) = ctx.delta_uv(start.pointer, pointer)?;
            Some(OverlayEdit::Crop(crop_move_step(ctx, &start.crop, dx, dy)))
        }
        HandleId::LinearP1 | HandleId::LinearP2 => {
            let m = mask?;
            linear_of(m)?;
            let src = src_of(ctx, ctx.out_uv_of(pointer)?);
            let which = if h == HandleId::LinearP1 {
                LinearPoint::P1
            } else {
                LinearPoint::P2
            };
            Some(OverlayEdit::LinearPoint {
                id: m.id.clone(),
                which,
                uv: clamped_point(src),
            })
        }
        HandleId::RadialCenter => {
            let m = mask?;
            let r = radial_of(m)?;
            let (du, dv) = ctx.delta_uv(start.pointer, pointer)?;
            let out0 = apply_uv_f64(&ctx.inverse(), r.center.u, r.center.v);
            let src = src_of(ctx, (out0.0 + du, out0.1 + dv));
            Some(OverlayEdit::RadialCenter {
                id: m.id.clone(),
                uv: clamped_point(src),
            })
        }
        HandleId::RadialRx | HandleId::RadialRy => {
            let m = mask?;
            let r = radial_of(m)?;
            let src = src_of(ctx, ctx.out_uv_of(pointer)?);
            let (rx, ry) = if h == HandleId::RadialRx {
                ((src.0 - r.center.u).abs(), r.ry)
            } else {
                (r.rx, (src.1 - r.center.v).abs())
            };
            Some(OverlayEdit::RadialRadii {
                id: m.id.clone(),
                rx,
                ry,
            })
        }
    }
}

/// Punkt in Quell-UV um ein Anzeige-Delta verschieben: `inverse` -> +Delta ->
/// klemmen -> `forward` -> klemmen (`LinearMaskOverlay.tsx`, Tasten).
fn nudge_point(ctx: &OverlayCtx, p: PointUv, d: (f64, f64)) -> PointUv {
    let out = apply_uv_f64(&ctx.inverse(), p.u, p.v);
    clamped_point(src_of(ctx, (out.0 + d.0, out.1 + d.1)))
}

/// Pfeiltaste auf Griff `h` (Spec "Tasten"): Schritt aus `nudge_delta`
/// (±0,01, Umschalt ±0,05, dy nach unten positiv). Crop wie ein Zug um den
/// Schritt (nur im Crop-Modus); Punkte/Zentrum ueber `nudge_point`; rx: dx, sonst
/// -dy; ry: dy, sonst dx; Radien geklemmt wie `clamp_radius` (0,02 bis 1).
/// Rechnet mit dem aktuellen Crop (`ctx.crop`) bzw. der aktuellen Maske `m`.
/// `None` fuer andere Tasten, unpassende Griffe und Nudges ohne Aenderung
/// (am Rand bzw. an einer Radiusgrenze, Review r2 CORE-1).
pub fn nudge(
    ctx: &OverlayCtx,
    h: HandleId,
    key: &NudgeKey,
    ratio: AspectRatio,
    m: Option<&MaskInstance>,
) -> Option<OverlayEdit> {
    let (dx, dy) = nudge_delta(key)?;
    match h {
        HandleId::Crop(handle) => ctx
            .crop_mode
            .then(|| OverlayEdit::Crop(crop_handle_step(ctx, &ctx.crop, handle, dx, dy, ratio))),
        HandleId::CropMove => ctx
            .crop_mode
            .then(|| OverlayEdit::Crop(crop_move_step(ctx, &ctx.crop, dx, dy))),
        HandleId::LinearP1 | HandleId::LinearP2 => {
            let m = m?;
            let l = linear_of(m)?;
            let (which, p) = if h == HandleId::LinearP1 {
                (LinearPoint::P1, l.p1)
            } else {
                (LinearPoint::P2, l.p2)
            };
            let uv = nudge_point(ctx, p, (dx, dy));
            punkt_geaendert(p, uv).then(|| OverlayEdit::LinearPoint {
                id: m.id.clone(),
                which,
                uv,
            })
        }
        HandleId::RadialCenter => {
            let m = m?;
            let r = radial_of(m)?;
            let uv = nudge_point(ctx, r.center, (dx, dy));
            punkt_geaendert(r.center, uv).then(|| OverlayEdit::RadialCenter {
                id: m.id.clone(),
                uv,
            })
        }
        HandleId::RadialRx => {
            let m = m?;
            let r = radial_of(m)?;
            // Rechts/hoch vergroessert, links/runter verkleinert.
            let delta = if dx != 0.0 { dx } else { -dy };
            let rx = clamp_radius(r.rx + delta);
            (rx != r.rx).then(|| OverlayEdit::RadialRadii {
                id: m.id.clone(),
                rx,
                ry: r.ry,
            })
        }
        HandleId::RadialRy => {
            let m = m?;
            let r = radial_of(m)?;
            // Runter/rechts vergroessert (Griff sitzt unten).
            let delta = if dy != 0.0 { dy } else { dx };
            let ry = clamp_radius(r.ry + delta);
            (ry != r.ry).then(|| OverlayEdit::RadialRadii {
                id: m.id.clone(),
                rx: r.rx,
                ry,
            })
        }
    }
}

/// Hat ein Nudge den Punkt merklich bewegt?
fn punkt_geaendert(alt: PointUv, neu: PointUv) -> bool {
    (neu.u - alt.u).abs() > NUDGE_UNVERAENDERT || (neu.v - alt.v).abs() > NUDGE_UNVERAENDERT
}

fn point_pct(u: f64, v: f64) -> PositionValue {
    PositionValue::Point {
        x_pct: u * 100.0,
        y_pct: v * 100.0,
    }
}

/// Position eines Griffs in Prozent der Quelle: Crop-Griff = sein Quellpunkt
/// (Ecke/Kante der spaeteren Ausgabe), Verschiebeflaeche = Crop-Mitte,
/// Verlaufspunkt/Zentrum = der Punkt, rx/ry = der Radius. `None` fuer einen
/// Maskengriff ohne passende Maske.
pub fn position_value(
    ctx: &OverlayCtx,
    h: HandleId,
    m: Option<&MaskInstance>,
) -> Option<PositionValue> {
    match h {
        HandleId::Crop(handle) => {
            let d = crop_display_rect(&ctx.crop, ctx.angle, ctx.aspect);
            let (x, y) = handle_point(&d, handle);
            let (u, v) = apply_uv_f64(&ctx.crop_mode_forward(), x, y);
            Some(point_pct(u, v))
        }
        HandleId::CropMove => {
            let (u, v) = mid(&ctx.crop);
            Some(point_pct(u, v))
        }
        HandleId::LinearP1 => m.and_then(linear_of).map(|l| point_pct(l.p1.u, l.p1.v)),
        HandleId::LinearP2 => m.and_then(linear_of).map(|l| point_pct(l.p2.u, l.p2.v)),
        HandleId::RadialCenter => m
            .and_then(radial_of)
            .map(|r| point_pct(r.center.u, r.center.v)),
        HandleId::RadialRx => m
            .and_then(radial_of)
            .map(|r| PositionValue::Radius { pct: r.rx * 100.0 }),
        HandleId::RadialRy => m
            .and_then(radial_of)
            .map(|r| PositionValue::Radius { pct: r.ry * 100.0 }),
    }
}

/// Ganze Prozent wie JS `String(Math.round(v))`.
fn pct_text(v: f64) -> String {
    js::fmt_number(js::round(v))
}

/// Wertetext fuer AccessKit: „x 50 %, y 25 %“ bzw. „Radius 25 %“ (Spec
/// "Barrierefreiheit", Leerzeichen wie dort).
pub fn position_text(v: &PositionValue) -> String {
    match v {
        PositionValue::Point { x_pct, y_pct } => {
            format!("x {} %, y {} %", pct_text(*x_pct), pct_text(*y_pct))
        }
        PositionValue::Radius { pct } => format!("Radius {} %", pct_text(*pct)),
    }
}

//! Store-Aktionen (`frontend/src/editor/store.ts`) als `impl EditorState`,
//! Semantik exakt wie dort (Spec N3 "Aktionen"). Zeilenangaben = `store.ts`.
//!
//! "Snapshot" = `capture_before(aktueller Stand, now)` vor der Mutation;
//! "bewacht" = Snapshot erst nach den Fruehausstiegen. Jede Aktion mit `now`
//! ruft vorher `tick(now)` (im Web feuert der Timer, bevor die naechste
//! Aktion laeuft). Geometrie und Masken seit N4 (Spec N4 "Aktionen");
//! N7: `apply_profile_groups` (Preset im Editor anwenden).

use serde_json::Value;

use super::state::EditorState;
use crate::adjustments::{
    AdjustmentKey, Adjustments, HslAdjustments, HslAxisKind, HslChannel, ProcessVersion,
    TONE_CURVE_MAX_POINTS, TONE_CURVE_MIN_POINTS, ToneCurve, ToneCurvePoint, clamp_adjustment,
    explicit_process_version_json, is_hsl_neutral, is_tone_curve_identity,
};
use crate::edit_state::{ImageEditState, MAX_STRAIGHTEN_RADIANS};
use crate::history::Millis;
use crate::js;
use crate::lens::{LensCorrection, clamp_lens};
use crate::mask::{
    LinearMask, LocalAdjKey, LocalAdjustments, MaskId, MaskIdSource, MaskInstance, MaskKind,
    MaskShape, PointUv, RadialMask, clamp_feather, clamp_local_adjustment, clamp_radius, clamp_uv,
    count_by_kind,
};
use crate::mask_serializer::wire_to_masks;
use crate::profile_groups::{GroupSet, merge_groups};
use crate::transform::{CropRect, DEFAULT_MIN_CROP_SIZE, clamp_crop_rect};

/// Teilobjekt von `set_lens_correction` (TS `Partial<LensCorrection>`):
/// `None` = Feld bleibt.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct LensPartial {
    pub distortion: Option<f64>,
    pub vignette: Option<f64>,
    pub tca_r: Option<f64>,
    pub tca_b: Option<f64>,
}

/// Herkunft einer Linsen-Aenderung (TS `LensSource`): `Manual` setzt
/// `manual_lens_override`, `Auto` (Profil-Automatik) laesst es stehen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LensSource {
    Manual,
    Auto,
}

/// Punkt eines Verlaufs (TS `"p1" | "p2"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinearPoint {
    P1,
    P2,
}

/// Eingang von `apply_adjustments` (TS `AdjustmentsInput`, Builder-Ruling 5):
/// fehlender Schluessel = `None`.
#[derive(Clone, Debug, PartialEq)]
pub struct AdjustmentsInput {
    /// Regler in `AdjustmentKey::ALL`-Reihenfolge, noch ungeklemmt.
    pub values: [Option<f64>; 14],
    /// Desktop-Regler (N5) in `AdjustmentKey::DESKTOP`-Reihenfolge, noch ungeklemmt.
    pub desktop: [Option<f64>; 2],
    /// Nur eine explizite Version (1|2) zaehlt; sonst bleibt die des Bildes.
    pub process_version: Option<ProcessVersion>,
    /// `None` = Schluessel fehlt, `Some(None)` = `null`.
    pub hsl: Option<Option<HslAdjustments>>,
    /// `None` = Schluessel fehlt, `Some(None)` = `null`.
    pub tone_curve: Option<Option<ToneCurve>>,
}

/// Zahl wie im Store, wo `Math.min`/`Math.max` den Wert erzwingen:
/// `null` -> 0, `true`/`false` -> 1/0. Andere Typen (Text, Liste, Objekt)
/// gelten als fehlend; TS ergaebe dort NaN oder eine Text-Umwandlung, aber
/// Presets und Begleitdateien liefern nur Zahlen.
fn js_scalar(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Null => Some(0.0),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

impl AdjustmentsInput {
    /// Roher JSON-Eingang (`applyAdjustments(incoming)`, `store.ts:210-233`):
    /// Regler unter ihren camelCase-Namen, `processVersion` ueber
    /// `explicit_process_version_json`, `hsl`/`toneCurve` nur wenn vorhanden.
    /// Ein nicht lesbares `hsl`/`toneCurve` gilt als `null` (TS uebernaehme es roh).
    pub fn from_json(v: &Value) -> AdjustmentsInput {
        let empty = serde_json::Map::new();
        let obj = v.as_object().unwrap_or(&empty);
        AdjustmentsInput {
            values: AdjustmentKey::ALL.map(|k| obj.get(k.wire_name()).and_then(js_scalar)),
            desktop: AdjustmentKey::DESKTOP.map(|k| obj.get(k.wire_name()).and_then(js_scalar)),
            process_version: explicit_process_version_json(
                obj.get("processVersion").unwrap_or(&Value::Null),
            ),
            hsl: obj.get("hsl").map(|h| {
                serde_json::from_value::<Option<HslAdjustments>>(h.clone()).unwrap_or(None)
            }),
            tone_curve: obj
                .get("toneCurve")
                .map(|c| serde_json::from_value::<Option<ToneCurve>>(c.clone()).unwrap_or(None)),
        }
    }
}

impl From<&Adjustments> for AdjustmentsInput {
    /// Alle Schluessel vorhanden (z. B. ein Preset aus einem fertigen Stand).
    fn from(a: &Adjustments) -> Self {
        AdjustmentsInput {
            values: AdjustmentKey::ALL.map(|k| Some(a.get(k))),
            desktop: AdjustmentKey::DESKTOP.map(|k| Some(a.get(k))),
            process_version: a.process_version,
            hsl: Some(a.hsl),
            tone_curve: Some(a.tone_curve.clone()),
        }
    }
}

/// `Math.max(lo, Math.min(hi, isNaN(v) ? 0 : v))`.
fn clamp_nan0(v: f64, lo: f64, hi: f64) -> f64 {
    js::max(lo, js::min(hi, if v.is_nan() { 0.0 } else { v }))
}

impl EditorState {
    /// `tick` vor jeder Aktion; ein dabei committeter Schub wird beim naechsten
    /// oeffentlichen `tick` gemeldet.
    fn tick_before(&mut self, now: Millis) {
        if self.history.tick(now) {
            self.committed = true;
        }
    }

    /// `_snapshotBefore` (`store.ts:168-177`).
    fn snapshot_before(&mut self, now: Millis) {
        let s = self.snapshot();
        self.history.capture_before(&s, now);
    }

    /// `setAdjustment` (200): Snapshot, klemmen, NaN -> Standard.
    pub fn set_adjustment(&mut self, key: AdjustmentKey, v: f64, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.adjustments.set(key, clamp_adjustment(key, v));
    }

    /// `resetAll` (206): Snapshot, `defaultAdjustments()` (PV 2, auch die
    /// verborgenen N5-Regler auf Standard); Masken und Geometrie bleiben.
    pub fn reset_all(&mut self, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.adjustments = Adjustments::new_image();
    }

    /// `applyAdjustments` (210): Snapshot; Start bei Standardwerten, Regler
    /// geklemmt (auch die 2 Desktop-Regler, fehlend = Standard), PV explizit oder die aktuelle, `hsl`/`toneCurve` nur wenn
    /// vorhanden (sonst Standard `None`).
    pub fn apply_adjustments(&mut self, incoming: &AdjustmentsInput, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        let mut merged = Adjustments::new_image();
        let keys = AdjustmentKey::ALL.into_iter().chain(AdjustmentKey::DESKTOP);
        let values = incoming.values.into_iter().chain(incoming.desktop);
        for (key, v) in keys.zip(values) {
            if let Some(v) = v {
                merged.set(key, clamp_adjustment(key, v));
            }
        }
        merged.process_version = incoming
            .process_version
            .or(self.adjustments.process_version);
        if let Some(hsl) = incoming.hsl {
            merged.hsl = hsl;
        }
        if let Some(curve) = &incoming.tone_curve {
            merged.tone_curve = curve.clone();
        }
        self.adjustments = merged;
    }

    /// `setProcessVersion` (235): bewacht, gleiche Version -> nichts.
    pub fn set_process_version(&mut self, v: ProcessVersion, now: Millis) {
        self.tick_before(now);
        if self.adjustments.process_version == Some(v) {
            return;
        }
        self.snapshot_before(now);
        self.adjustments.process_version = Some(v);
    }

    /// `setHslChannel` (242): Snapshot, +-1 (NaN -> 0), fehlendes HSL wird
    /// angelegt, neutral -> `None`.
    pub fn set_hsl_channel(&mut self, axis: HslAxisKind, ch: HslChannel, v: f64, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        let mut next = self.adjustments.hsl.unwrap_or_default();
        next.axis_mut(axis).set(ch, clamp_nan0(v, -1.0, 1.0));
        self.adjustments.hsl = if is_hsl_neutral(Some(&next)) {
            None
        } else {
            Some(next)
        };
    }

    /// `resetHsl` (257).
    pub fn reset_hsl(&mut self, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.adjustments.hsl = None;
    }

    /// `setToneCurvePoint` (261): Snapshot auch bei ungueltigem Index;
    /// Endpunkte x fest, innere x mit 1/255 Abstand zu den Nachbarn, NaN -> 0,
    /// Identitaet -> `None`.
    pub fn set_tone_curve_point(&mut self, i: usize, x: f64, y: f64, now: Millis) {
        self.tick_before(now);
        let mut points = match &self.adjustments.tone_curve {
            Some(c) => c.points.clone(),
            None => ToneCurve::identity().points,
        };
        if i >= points.len() {
            self.snapshot_before(now);
            return;
        }
        let last = points.len() - 1;
        // Abweichung vom TS-Orakel (Review r1 CORE-1, Ruling der
        // Koordination): ein innerer Punkt bleibt immer echt zwischen seinen
        // Nachbarn, mit mindestens 1/255 Abstand zu jeder Seite. Liegen die
        // Nachbarn naeher als 2/255, bewegt sich der Punkt gar nicht (kein
        // Edit, kein Undo-Schritt). TS klemmte hier hinter den Nachfolger
        // (unsortierte Kurve, Begleitdatei danach "defekt").
        if i != 0 && i != last && points[i + 1].x - points[i - 1].x < 2.0 / 255.0 {
            return;
        }
        self.snapshot_before(now);
        let next_y = clamp_nan0(y, 0.0, 1.0);
        let next_x = if i == 0 {
            0.0
        } else if i == last {
            1.0
        } else {
            let x = clamp_nan0(x, 0.0, 1.0);
            let (lo, hi) = (points[i - 1].x + 1.0 / 255.0, points[i + 1].x - 1.0 / 255.0);
            js::max(lo, js::min(hi, x))
        };
        points[i] = ToneCurvePoint {
            x: next_x,
            y: next_y,
        };
        let curve = ToneCurve { points };
        self.adjustments.tone_curve = if is_tone_curve_identity(Some(&curve)) {
            None
        } else {
            Some(curve)
        };
    }

    /// `addToneCurvePoint` (289): bewacht, bei 8 Punkten `None`. Sortiert
    /// einfuegen; ohne groesseres x direkt vor dem letzten Punkt. x/y auf 0..1,
    /// NaN bleibt (wie TS). Gibt den Index des neuen Punkts zurueck.
    pub fn add_tone_curve_point(&mut self, x: f64, y: f64, now: Millis) -> Option<usize> {
        self.tick_before(now);
        let old = match &self.adjustments.tone_curve {
            Some(c) => c.points.clone(),
            None => ToneCurve::identity().points,
        };
        if old.len() >= TONE_CURVE_MAX_POINTS {
            return None;
        }
        let p = ToneCurvePoint {
            x: js::max(0.0, js::min(1.0, x)),
            y: js::max(0.0, js::min(1.0, y)),
        };
        let mut points = Vec::with_capacity(old.len() + 1);
        let mut insert_idx = None;
        for q in &old {
            if insert_idx.is_none() && p.x < q.x {
                insert_idx = Some(points.len());
                points.push(p);
            }
            points.push(*q);
        }
        let idx = match insert_idx {
            Some(i) => i,
            None => {
                let i = points.len().saturating_sub(1);
                points.insert(i, p);
                i
            }
        };
        // Gleiches x wie ein Nachbar bleibt wie in TS moeglich (Vektor
        // `kurve_punkte` fuegt bei x = 1 ein); gueltig, weil `validate` nur
        // Sortierung verlangt, und `set_tone_curve_point` bewegt einen Punkt
        // zwischen gleichen Nachbarn nicht (Review r1 CORE-1).
        self.snapshot_before(now);
        self.adjustments.tone_curve = Some(ToneCurve { points });
        Some(idx)
    }

    /// `removeToneCurvePoint` (319): bewacht, `None`-Kurve, <= 2 Punkte oder
    /// Endpunkt -> nichts; Identitaet -> `None`.
    pub fn remove_tone_curve_point(&mut self, i: usize, now: Millis) {
        self.tick_before(now);
        let Some(curve) = &self.adjustments.tone_curve else {
            return;
        };
        let n = curve.points.len();
        if n <= TONE_CURVE_MIN_POINTS || i == 0 || i == n - 1 {
            return;
        }
        // Index jenseits des Endes: wie `filter` in TS bleibt alles, der
        // Schnappschuss zaehlt trotzdem.
        let points = curve
            .points
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, p)| *p)
            .collect();
        self.snapshot_before(now);
        let next = ToneCurve { points };
        self.adjustments.tone_curve = if is_tone_curve_identity(Some(&next)) {
            None
        } else {
            Some(next)
        };
    }

    /// `resetToneCurve` (335).
    pub fn reset_tone_curve(&mut self, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.adjustments.tone_curve = None;
    }

    /// `setBypass` (339): kein Verlauf.
    pub fn set_bypass(&mut self, b: bool) {
        self.bypass = b;
    }

    /// Die sieben Felder aus einem geladenen Stand (`s.normalized()`, Masken
    /// mit frischen Kennungen); Auswahl leer.
    fn take_edit_state(&mut self, s: ImageEditState) {
        let s = s.normalized();
        self.adjustments = s.adjustments;
        self.masks = wire_to_masks(&s.masks, &mut self.ids);
        self.selected_mask_id = None;
        self.crop_rect = s.crop.unwrap_or_default();
        self.straighten_angle = s.straighten_angle;
        self.lens_correction = s.lens_correction.unwrap_or_default();
        self.lens_profile_id = s.lens_profile_id;
        self.manual_lens_override = s.manual_lens_override;
    }

    /// `applyEditState` (511): laufenden Schub verwerfen, Verlauf leeren,
    /// Stand normalisiert uebernehmen (PV fehlt -> 1, Geometrie geklemmt).
    /// `bypass` bleibt wie im Store.
    pub fn apply_edit_state(&mut self, s: ImageEditState) {
        self.history.clear();
        self.committed = false;
        self.take_edit_state(s);
    }

    /// Fremden Stand der Begleitdatei uebernehmen (Konflikt, Spec N3): ein
    /// Undo-Schritt, der Verlauf bleibt. Nicht im Store.
    pub fn apply_external_edit(&mut self, s: ImageEditState, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.take_edit_state(s);
    }

    /// `applyProfileGroups` (550-580): ein Undo-Schritt (Snapshot auch ohne
    /// Gruppe); Basis = aktueller Stand, `merge_groups`, danach wie beim
    /// Laden: PV normalisiert (alles ausser 2 -> 1), Crop geklemmt (`None` ->
    /// Default), Winkel +-10 Grad, Linse geklemmt (`None` -> Default), Masken
    /// mit frischen Kennungen, Auswahl leer. Regler werden nicht geklemmt.
    pub fn apply_profile_groups(
        &mut self,
        profile: &ImageEditState,
        groups: &GroupSet,
        now: Millis,
    ) {
        self.tick_before(now);
        self.snapshot_before(now);
        let merged = merge_groups(&self.to_edit_state(), profile, groups);
        self.take_edit_state(merged);
    }

    /// `resetForNewImage` (534): Schub verwerfen, alles Standard, Bypass aus,
    /// Auswahl und Verlauf leer. Die Masken-Kennungen zaehlen weiter.
    pub fn reset_for_new_image(&mut self) {
        let ids = std::mem::take(&mut self.ids);
        *self = EditorState::new();
        self.ids = ids;
    }

    /// `setCropRect` (340): Snapshot, auf Mindestgroesse 0,05 geklemmt.
    pub fn set_crop_rect(&mut self, r: CropRect, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.crop_rect = clamp_crop_rect(r, DEFAULT_MIN_CROP_SIZE);
    }

    /// `setStraightenAngle` (344): Snapshot, +-10 Grad; NaN bleibt wie in TS
    /// (Vektoren). `to_edit_state` normalisiert nicht: ein NaN-Stand ist fuer
    /// `Validate` ungueltig (`NotFinite`), wer ihn schreibt, muss vorher
    /// `validate()` pruefen (Review r1 CORE-2).
    pub fn set_straighten_angle(&mut self, a: f64, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.straighten_angle =
            js::max(-MAX_STRAIGHTEN_RADIANS, js::min(MAX_STRAIGHTEN_RADIANS, a));
    }

    /// `setLensCorrection` (353): Snapshot, `partial` ueber den Stand, dann
    /// `clamp_lens`; `Manual` setzt den Override, `Auto` laesst ihn.
    pub fn set_lens_correction(&mut self, partial: LensPartial, source: LensSource, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        let c = self.lens_correction;
        self.lens_correction = clamp_lens(LensCorrection {
            distortion: partial.distortion.unwrap_or(c.distortion),
            vignette: partial.vignette.unwrap_or(c.vignette),
            tca_r: partial.tca_r.unwrap_or(c.tca_r),
            tca_b: partial.tca_b.unwrap_or(c.tca_b),
        });
        match source {
            LensSource::Manual => self.manual_lens_override = true,
            LensSource::Auto => {}
        }
    }

    /// `setLensProfile` (361): Snapshot, Profil setzen, Override aus.
    pub fn set_lens_profile(&mut self, id: Option<String>, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.lens_profile_id = id;
        self.manual_lens_override = false;
    }

    /// `resetGeometry` (365): Snapshot (auch ohne Aenderung), Crop, Winkel,
    /// Linse, Profil und Override auf Standard.
    pub fn reset_geometry(&mut self, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.crop_rect = CropRect::default();
        self.straighten_angle = 0.0;
        self.lens_correction = LensCorrection::default();
        self.lens_profile_id = None;
        self.manual_lens_override = false;
    }

    /// `addLinearMask`/`addRadialMask` (375/389): bewacht, bei voller Art
    /// `None` ohne Verlauf; sonst Standardmaske hinten anhaengen und waehlen.
    pub fn add_mask(&mut self, kind: MaskKind, now: Millis) -> Option<MaskId> {
        self.tick_before(now);
        if count_by_kind(&self.masks, kind) >= kind.max_count() {
            return None;
        }
        self.snapshot_before(now);
        let shape = match kind {
            MaskKind::Linear => MaskShape::Linear(LinearMask::default()),
            MaskKind::Radial => MaskShape::Radial(RadialMask::default()),
        };
        let id = self.ids.next_id();
        self.masks.push(MaskInstance {
            id: id.clone(),
            shape,
            local_adj: LocalAdjustments::default(),
        });
        self.selected_mask_id = Some(id.clone());
        Some(id)
    }

    /// `removeMask` (403): Snapshot auch bei unbekannter ID; die Auswahl wird
    /// nur geleert, wenn es die gewaehlte Maske war.
    pub fn remove_mask(&mut self, id: &MaskId, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.masks.retain(|m| &m.id != id);
        if self.selected_mask_id.as_ref() == Some(id) {
            self.selected_mask_id = None;
        }
    }

    /// `selectMask` (411): kein Verlauf; `None` leert, unbekannte ID aendert nichts.
    pub fn select_mask(&mut self, id: Option<&MaskId>) {
        match id {
            None => self.selected_mask_id = None,
            Some(id) => {
                if self.masks.iter().any(|m| &m.id == id) {
                    self.selected_mask_id = Some(id.clone());
                }
            }
        }
    }

    /// Snapshot, dann `f` auf die Maske mit `id` (falls vorhanden).
    fn edit_mask(&mut self, id: &MaskId, now: Millis, f: impl FnOnce(&mut MaskInstance)) {
        self.tick_before(now);
        self.snapshot_before(now);
        if let Some(m) = self.masks.iter_mut().find(|m| &m.id == id) {
            f(m);
        }
    }

    /// `setLinearMaskPoint` (416): Snapshot; nur an einem Verlauf, `clamp_uv`.
    pub fn set_linear_mask_point(
        &mut self,
        id: &MaskId,
        which: LinearPoint,
        uv: PointUv,
        now: Millis,
    ) {
        self.edit_mask(id, now, |m| match &mut m.shape {
            MaskShape::Linear(l) => match which {
                LinearPoint::P1 => l.p1 = clamp_uv(uv),
                LinearPoint::P2 => l.p2 = clamp_uv(uv),
            },
            MaskShape::Radial(_) => {}
        });
    }

    /// `setRadialMaskCenter` (426): Snapshot; nur radial, `clamp_uv`.
    pub fn set_radial_mask_center(&mut self, id: &MaskId, uv: PointUv, now: Millis) {
        self.edit_mask(id, now, |m| match &mut m.shape {
            MaskShape::Radial(r) => r.center = clamp_uv(uv),
            MaskShape::Linear(_) => {}
        });
    }

    /// `setRadialMaskRadii` (436): Snapshot; nur radial, beide 0,02..1.
    pub fn set_radial_mask_radii(&mut self, id: &MaskId, rx: f64, ry: f64, now: Millis) {
        self.edit_mask(id, now, |m| match &mut m.shape {
            MaskShape::Radial(r) => {
                r.rx = clamp_radius(rx);
                r.ry = clamp_radius(ry);
            }
            MaskShape::Linear(_) => {}
        });
    }

    /// `setMaskFeather` (449): Snapshot; jede Art, 0..1 (NaN bleibt).
    pub fn set_mask_feather(&mut self, id: &MaskId, f: f64, now: Millis) {
        let f = clamp_feather(f);
        self.edit_mask(id, now, |m| match &mut m.shape {
            MaskShape::Linear(l) => l.feather = f,
            MaskShape::Radial(r) => r.feather = f,
        });
    }

    /// `setMaskLocalAdjustment` (462): Snapshot; geklemmt, NaN -> 0.
    pub fn set_mask_local_adjustment(
        &mut self,
        id: &MaskId,
        key: LocalAdjKey,
        v: f64,
        now: Millis,
    ) {
        self.edit_mask(id, now, |m| {
            m.local_adj.set(key, clamp_local_adjustment(key, v));
        });
    }

    /// `removeSelectedMask` (478): bewacht, ohne Auswahl nichts; sonst
    /// Snapshot, entfernen, Auswahl leer. Eine verwaiste Auswahl nimmt wie in
    /// TS den Snapshot und leert sich.
    pub fn remove_selected_mask(&mut self, now: Millis) {
        self.tick_before(now);
        let Some(id) = self.selected_mask_id.take() else {
            return;
        };
        self.snapshot_before(now);
        self.masks.retain(|m| m.id != id);
    }

    /// `clearMasks` (487): Snapshot, alle weg, Auswahl leer.
    pub fn clear_masks(&mut self, now: Millis) {
        self.tick_before(now);
        self.snapshot_before(now);
        self.masks.clear();
        self.selected_mask_id = None;
    }

    /// `undo` (581): flusht, dann zurueck. `false` = nichts zu tun.
    pub fn undo(&mut self, now: Millis) -> bool {
        self.tick_before(now);
        let current = self.snapshot();
        match self.history.undo(current) {
            Some(target) => {
                self.restore(target);
                true
            }
            None => false,
        }
    }

    /// `redo` (610): flusht (ein laufender Schub leert `future`), dann vor.
    pub fn redo(&mut self, now: Millis) -> bool {
        self.tick_before(now);
        let current = self.snapshot();
        match self.history.redo(current) {
            Some(target) => {
                self.restore(target);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lens::LensCorrection;
    use crate::mask::{LinearMask, LocalAdjustments, RadialMask};
    use crate::mask_serializer::PresetMask;
    use crate::transform::CropRect;

    fn t(ms: u64) -> Millis {
        Millis(ms)
    }

    fn stand(exposure: f64, masks: Vec<PresetMask>) -> ImageEditState {
        let mut adjustments = Adjustments::new_image();
        adjustments.exposure = exposure;
        ImageEditState {
            adjustments,
            masks,
            crop: Some(CropRect {
                x0: 0.1,
                y0: 0.1,
                x1: 0.9,
                y1: 0.8,
            }),
            straighten_angle: 0.05,
            lens_correction: Some(LensCorrection {
                distortion: 0.3,
                vignette: -0.2,
                tca_r: 0.0,
                tca_b: 0.0,
            }),
            lens_profile_id: Some("objektiv".to_owned()),
            manual_lens_override: true,
        }
    }

    fn linear() -> PresetMask {
        PresetMask::Linear {
            mask: LinearMask::default(),
            local_adj: LocalAdjustments::default(),
        }
    }

    fn radial() -> PresetMask {
        PresetMask::Radial {
            mask: RadialMask::default(),
            local_adj: LocalAdjustments::default(),
        }
    }

    #[test]
    fn externer_stand_ist_ein_schritt() {
        let mut st = EditorState::new();
        st.apply_edit_state(stand(0.5, vec![linear()]));
        st.set_adjustment(AdjustmentKey::Contrast, 0.4, t(0));
        assert!(st.tick(t(250)));
        assert_eq!(st.past_len(), 1);
        let eigen = st.to_edit_state();
        let eigene_ids: Vec<_> = st.masks.iter().map(|m| m.id.clone()).collect();

        let fremd = stand(-1.0, vec![radial(), linear()]);
        st.apply_external_edit(fremd.clone(), t(1000));
        assert_eq!(st.to_edit_state(), fremd.clone().normalized());
        assert!(st.tick(t(1250)));
        assert_eq!(st.past_len(), 2, "ein Undo-Schritt, Verlauf bleibt");
        assert!(
            st.masks.iter().all(|m| !eigene_ids.contains(&m.id)),
            "frische Masken-Kennungen"
        );
        let ids: std::collections::HashSet<_> = st.masks.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids.len(), 2);

        assert!(st.undo(t(1300)));
        assert_eq!(st.to_edit_state(), eigen, "Undo holt den eigenen Stand");
        assert_eq!(
            st.masks.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
            eigene_ids
        );
        assert!(st.redo(t(1310)));
        assert_eq!(st.to_edit_state(), fremd.normalized());
    }

    #[test]
    fn masken_bleiben_bei_reset_all() {
        let mut st = EditorState::new();
        st.apply_edit_state(stand(1.0, vec![linear(), radial()]));
        let vorher = st.snapshot();
        st.reset_all(t(0));
        assert_eq!(st.adjustments, Adjustments::new_image());
        assert_eq!(st.masks, vorher.masks);
        assert_eq!(st.crop_rect, vorher.crop_rect);
        assert_eq!(st.straighten_angle, vorher.straighten_angle);
        assert_eq!(st.lens_correction, vorher.lens_correction);
        assert_eq!(st.lens_profile_id, vorher.lens_profile_id);
        assert_eq!(st.manual_lens_override, vorher.manual_lens_override);
    }

    #[test]
    fn verborgene_n5_felder_bei_reset_all_standard() {
        let mut s = stand(0.0, Vec::new());
        s.adjustments.sharpness = 0.6;
        s.adjustments.noise_reduction = 0.3;
        s.adjustments.local_contrast = -0.4;
        s.adjustments.highlight_recovery = 0.5;
        s.adjustments.process_version = None;
        let mut st = EditorState::new();
        st.apply_edit_state(s);
        assert_eq!(st.adjustments.process_version, Some(ProcessVersion::V1));
        let vorher = st.adjustments.clone();

        st.reset_all(t(0));
        for k in [
            AdjustmentKey::Sharpness,
            AdjustmentKey::NoiseReduction,
            AdjustmentKey::LocalContrast,
            AdjustmentKey::HighlightRecovery,
        ] {
            assert_eq!(st.adjustments.get(k), 0.0, "{k:?}");
        }
        assert_eq!(st.adjustments.process_version, Some(ProcessVersion::V2));
        assert!(st.tick(t(250)));
        assert_eq!(st.past_len(), 1, "ein Undo-Schritt");
        assert!(st.undo(t(300)));
        assert_eq!(st.adjustments, vorher, "Strg+Z holt die Werte zurueck");
    }

    #[test]
    fn commit_in_aktion_meldet_naechster_tick() {
        let mut st = EditorState::new();
        st.set_adjustment(AdjustmentKey::Exposure, 1.0, t(0));
        // Ohne eigenen Frame-Tick committet erst die naechste Aktion den Schub.
        st.set_adjustment(AdjustmentKey::Exposure, 2.0, t(500));
        assert_eq!(st.past_len(), 1);
        assert!(st.tick(t(510)), "Commit aus der Aktion wird gemeldet");
        assert!(!st.tick(t(520)));
        assert!(st.tick(t(750)));
        assert!(!st.tick(t(1000)));
    }

    #[test]
    fn auswahl_verwaist_ist_keine() {
        let mut st = EditorState::new();
        let id = st.add_mask(MaskKind::Radial, t(0)).expect("Platz frei");
        assert_eq!(st.selected_mask().map(|m| &m.id), Some(&id));
        assert!(st.tick(t(250)));
        // Undo nimmt die Maske weg; die Kennung bleibt stehen, zaehlt aber nicht.
        assert!(st.undo(t(300)));
        assert!(st.masks.is_empty());
        assert_eq!(st.selected_mask_id, Some(id.clone()));
        assert_eq!(st.selected_mask(), None);
        // Redo holt dieselbe Kennung zurueck: die Auswahl gilt wieder.
        assert!(st.redo(t(310)));
        assert_eq!(st.selected_mask().map(|m| &m.id), Some(&id));
    }

    #[test]
    fn auto_quelle_laesst_override() {
        let mut st = EditorState::new();
        let teil = LensPartial {
            distortion: Some(-0.7),
            vignette: Some(0.3),
            ..LensPartial::default()
        };
        st.set_lens_correction(teil, LensSource::Auto, t(0));
        assert!(!st.manual_lens_override, "Auto setzt keinen Override");
        assert_eq!(st.lens_correction.distortion, -0.7);
        assert_eq!(st.lens_correction.vignette, 0.3);
        st.set_lens_correction(teil, LensSource::Manual, t(10));
        assert!(st.manual_lens_override);
        st.set_lens_correction(LensPartial::default(), LensSource::Auto, t(20));
        assert!(
            st.manual_lens_override,
            "Auto laesst einen gesetzten Override stehen"
        );
    }

    #[test]
    fn anwenden_uebernimmt_desktop_felder() {
        let mut st = EditorState::new();
        let mit = serde_json::json!({ "noiseReductionColor": 0.4, "noiseReductionDetail": 0.9 });
        st.apply_adjustments(&AdjustmentsInput::from_json(&mit), t(0));
        assert_eq!(st.adjustments.noise_reduction_color, 0.4);
        assert_eq!(st.adjustments.noise_reduction_detail, 0.9);

        // Fehlend = Standard (Start bei defaultAdjustments wie TS).
        st.apply_adjustments(
            &AdjustmentsInput::from_json(&serde_json::json!({ "exposure": 0.2 })),
            t(300),
        );
        assert_eq!(st.adjustments.noise_reduction_color, 0.0);
        assert_eq!(st.adjustments.noise_reduction_detail, 0.5);

        // Geklemmt wie jeder Regler.
        let zu_gross =
            serde_json::json!({ "noiseReductionColor": 1.7, "noiseReductionDetail": 1.7 });
        st.apply_adjustments(&AdjustmentsInput::from_json(&zu_gross), t(600));
        assert_eq!(st.adjustments.noise_reduction_color, 1.0);
        assert_eq!(st.adjustments.noise_reduction_detail, 1.0);

        // Aus einem fertigen Stand: beide Felder kommen mit.
        let mut a = Adjustments::new_image();
        a.noise_reduction_color = 0.25;
        a.noise_reduction_detail = 0.1;
        let i = AdjustmentsInput::from(&a);
        assert_eq!(i.desktop, [Some(0.25), Some(0.1)]);
        st.apply_adjustments(&i, t(900));
        assert_eq!(st.adjustments, a);
    }

    #[test]
    fn eingang_aus_json() {
        let v = serde_json::json!({
            "exposure": 1.5, "tint": null, "sharpness": true, "contrast": "x",
            "processVersion": 3, "hsl": null
        });
        let i = AdjustmentsInput::from_json(&v);
        let at =
            |k: AdjustmentKey| i.values[AdjustmentKey::ALL.iter().position(|x| *x == k).unwrap()];
        assert_eq!(at(AdjustmentKey::Exposure), Some(1.5));
        assert_eq!(at(AdjustmentKey::Tint), Some(0.0));
        assert_eq!(at(AdjustmentKey::Sharpness), Some(1.0));
        assert_eq!(at(AdjustmentKey::Contrast), None);
        assert_eq!(at(AdjustmentKey::Shadows), None);
        assert_eq!(i.process_version, None);
        assert_eq!(i.hsl, Some(None));
        assert_eq!(i.tone_curve, None);

        let a = stand(0.7, Vec::new()).adjustments;
        let mut st = EditorState::new();
        st.set_process_version(ProcessVersion::V1, t(0));
        st.apply_adjustments(&AdjustmentsInput::from(&a), t(10));
        assert_eq!(st.adjustments, a);
    }
}

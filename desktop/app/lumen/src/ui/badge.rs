//! Stufen-Abzeichen (Spec „Plugin-Nahtstellen“, Plugin-Spec „Abzeichen“):
//! Shader/Sandbox neutral, Nativ bernsteinfarben, Entwickler rot. In N3 ohne
//! Nutzer; Plugin-Manager, Panel-Koepfe und Menueeintraege zeigen es ab N11.

use egui::accesskit::Role;
use egui::{Align2, Color32, FontId, Response, Sense, Ui, WidgetInfo, vec2};

use crate::{strings, theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StageBadge {
    Neutral,
    Amber,
    Red,
}

impl StageBadge {
    pub const ALL: [StageBadge; 3] = [Self::Neutral, Self::Amber, Self::Red];

    /// Fuellfarbe aus dem Thema.
    pub fn fill(self) -> Color32 {
        match self {
            Self::Neutral => theme::STONE_700,
            Self::Amber => theme::AMBER,
            Self::Red => theme::RED_500,
        }
    }

    fn text_color(self) -> Color32 {
        match self {
            Self::Neutral => theme::STONE_200,
            Self::Amber | Self::Red => theme::STONE_950,
        }
    }

    /// Sichtbarer Text, zugleich AccessKit-Label (nennt die Stufe).
    pub fn label(self) -> &'static str {
        match self {
            Self::Neutral => strings::BADGE_SANDBOX,
            Self::Amber => strings::BADGE_NATIVE,
            Self::Red => strings::BADGE_DEVELOPER,
        }
    }

    /// Zeichnet das Abzeichen als kleine Pille.
    pub fn show(self, ui: &mut Ui) -> Response {
        let schrift = FontId::proportional(10.0);
        let galley = ui.painter().layout_no_wrap(
            self.label().to_owned(),
            schrift.clone(),
            self.text_color(),
        );
        let groesse = galley.size() + vec2(12.0, 4.0);
        let (rect, r) = ui.allocate_exact_size(groesse, Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 8, self.fill());
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            self.label(),
            schrift,
            self.text_color(),
        );
        let label = self.label();
        r.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::{ClippedShape, Shape};

    fn hat_fuellung(s: &Shape, c: Color32) -> bool {
        match s {
            Shape::Rect(r) => r.fill == c,
            Shape::Vec(v) => v.iter().any(|x| hat_fuellung(x, c)),
            _ => false,
        }
    }

    #[test]
    fn abzeichen_drei_zustaende() {
        let mut farben = Vec::new();
        for b in StageBadge::ALL {
            let ctx = egui::Context::default();
            crate::app::setup_context(&ctx);
            ctx.enable_accesskit();
            let mut out = None;
            for _ in 0..2 {
                let mut o = ctx.run_ui(egui::RawInput::default(), |ui| {
                    b.show(ui);
                });
                // Schriftatlas-Aenderungen gehen hier an keinen Renderer.
                o.textures_delta.clear();
                out = Some(o);
            }
            let out = out.unwrap();
            let shapes: Vec<&ClippedShape> = out.shapes.iter().collect();
            assert!(
                shapes.iter().any(|s| hat_fuellung(&s.shape, b.fill())),
                "{b:?}: keine Flaeche in {:?}",
                b.fill()
            );
            let update = out.platform_output.accesskit_update.expect("AccessKit");
            assert!(
                update
                    .nodes
                    .iter()
                    .any(|(_, n)| n.value() == Some(b.label()) || n.label() == Some(b.label())),
                "{b:?}: kein Knoten mit {}",
                b.label()
            );
            farben.push(b.fill());
        }
        farben.dedup();
        assert_eq!(farben.len(), 3, "eigene Farbe je Stufe");
        let texte: std::collections::HashSet<&str> =
            StageBadge::ALL.iter().map(|b| b.label()).collect();
        assert_eq!(texte.len(), 3);
    }
}

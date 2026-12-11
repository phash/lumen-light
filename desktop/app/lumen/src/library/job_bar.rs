//! Jobleiste unten (Spec N6 „Bibliothek: Aufbau“): `job-bar` nur mit
//! laufenden Jobs, je Job `job-{id}` (Rolle ProgressBar, Wert/Max, Name =
//! Text) und `job-cancel-{id}` „Abbrechen“. Vorschaubilder und Prüfsummen
//! sind Dauerjobs: kurz als „Vorschaubilder 40 %“, ohne Abbrechen-Knopf.

use egui::accesskit::Role;
use egui::{ProgressBar, RichText, Ui};
use lumen_catalog::{JobId, JobKind, JobProgress};

use super::states::format_count_de;
use crate::ui::{a11y, ids};
use crate::{strings, theme};

/// Hoehe der Leiste.
pub const BAR_H: f32 = 28.0;

/// Dauerjob (zusammengefasst, ohne Abbrechen)?
pub fn is_background(kind: JobKind) -> bool {
    matches!(kind, JobKind::Thumbs | JobKind::Hashes)
}

/// Text einer Zeile: „Import „Fotos“ 312/1 000“ bzw. „Vorschaubilder 40 %“.
pub fn job_text(p: &JobProgress) -> String {
    if is_background(p.kind) && p.total > 0 {
        let prozent = (p.done.min(p.total) * 100) / p.total;
        return format!("{} {prozent} %", p.label);
    }
    if p.total > 0 {
        format!(
            "{} {}{}{}",
            p.label,
            format_count_de(p.done),
            strings::JOB_PROGRESS_SEP,
            format_count_de(p.total)
        )
    } else {
        format!("{}{}", p.label, strings::JOB_PROGRESS_UNKNOWN)
    }
}

/// Zeichnet die Leiste; Ergebnis = abzubrechende Jobs.
pub fn show<'a>(ui: &mut Ui, jobs: impl Iterator<Item = &'a JobProgress>) -> Vec<JobId> {
    let mut out = Vec::new();
    let r = ui.horizontal(|ui| {
        for p in jobs {
            let text = job_text(p);
            let anteil = if p.total > 0 {
                p.done.min(p.total) as f32 / p.total as f32
            } else {
                0.0
            };
            ui.label(RichText::new(&text).small().color(theme::STONE_200));
            let bar = ui.add(ProgressBar::new(anteil).desired_width(120.0));
            let (done, total) = (p.done as f64, p.total.max(p.done) as f64);
            let name = text.clone();
            ui.ctx().accesskit_node_builder(bar.id, |n| {
                n.set_role(Role::ProgressIndicator);
                n.set_label(name);
                n.set_numeric_value(done);
                n.set_min_numeric_value(0.0);
                n.set_max_numeric_value(total);
            });
            a11y::set_test_id(ui.ctx(), bar.id, &ids::job(p.job));
            if p.cancellable && !is_background(p.kind) {
                let k = ui.button(RichText::new(strings::JOB_CANCEL).small());
                a11y::set_test_id(ui.ctx(), k.id, &ids::job_cancel(p.job));
                if k.clicked() {
                    out.push(p.job);
                }
            }
            ui.add_space(16.0);
        }
    });
    a11y::set_group(ui.ctx(), r.response.id, strings::JOB_BAR_LABEL);
    a11y::set_test_id(ui.ctx(), r.response.id, ids::JOB_BAR);
    out
}

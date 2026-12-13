//! Jobleiste unten (Spec N6 „Bibliothek: Aufbau“): `job-bar` nur mit
//! laufenden Jobs, je Job `job-{id}` (Rolle ProgressBar, Wert/Max, Name =
//! Text) und `job-cancel-{id}` „Abbrechen“. Vorschaubilder und Prüfsummen
//! sind Dauerjobs: kurz als „Vorschaubilder 40 %“, ohne Abbrechen-Knopf.
//!
//! N8: Export-Stapel sind App-Jobs (`lumen-export`) und stehen dahinter in
//! derselben Leiste: „Export 5/12“ (`export-job-{n}`) mit „Abbrechen“
//! (`export-job-cancel-{n}`); ein fertiger Stapel als Meldung
//! `export-done` („12 Bilder exportiert“ mit „Ordner öffnen“ bzw.
//! „12 exportiert, 1 Fehler“, Klick zeigt die Liste). Bestaetigte Stapel,
//! die noch auf Vollbild bzw. Katalogstand warten: „Export wartet 0/12“
//! (`export-waiting-{n}`, `export-waiting-cancel-{n}`).

use egui::accesskit::Role;
use egui::{ProgressBar, RichText, Ui};
use lumen_catalog::{JobId, JobKind, JobProgress};

use crate::export_worker::{ExportJob, ExportJobId, ExportProgress};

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

/// „Export 5/12 – wartet auf GPU-Budget“, wenn der Hintergrund seit
/// `thumb_jobs::GPU_WAIT_HINT_MS` kein GPU-Budget bekommt (Review r2
/// GPU-6 App-Teil).
pub fn export_text_with(p: &ExportProgress, gpu_wartet: bool) -> String {
    let t = export_text(p);
    if gpu_wartet {
        format!("{t}{}", strings::EXPORT_GPU_BUDGET_WAIT)
    } else {
        t
    }
}

/// „Export 5/12“ (bearbeitet = exportiert + gescheitert).
pub fn export_text(p: &ExportProgress) -> String {
    format!(
        "{} {}{}{}",
        strings::EXPORT_JOB,
        format_count_de(p.done + p.failed),
        strings::JOB_PROGRESS_SEP,
        format_count_de(p.total)
    )
}

/// „Export wartet 0/12“ (bestaetigt, wartet auf Vollbild bzw.
/// Katalogstand).
pub fn export_waiting_text(total: u64) -> String {
    format!(
        "{} {}{}{}",
        strings::EXPORT_JOB_WAITING,
        format_count_de(0),
        strings::JOB_PROGRESS_SEP,
        format_count_de(total)
    )
}

/// „12 Bilder exportiert“ bzw. „12 exportiert, 1 Fehler“; vorzeitig
/// abgebrochen „Abgebrochen: 3 von 12 exportiert“ (ggf. „, 1 Fehler“). Ein
/// Abbruch nach dem letzten Bild zaehlt nicht als Abbruch.
pub fn export_done_text(done: u64, failed: u64, total: u64, cancelled: bool) -> String {
    if cancelled && done + failed < total {
        let mut t = format!(
            "{}{}{}{}",
            strings::EXPORT_DONE_CANCELLED_PREFIX,
            format_count_de(done),
            strings::EXPORT_DONE_CANCELLED_MID,
            format_count_de(total)
        );
        if failed > 0 {
            t.push_str(strings::EXPORT_DONE_FAILED_MID);
            t.push_str(&format_count_de(failed));
            t.push_str(strings::EXPORT_DONE_FAILED_SUFFIX);
        } else {
            t.push_str(strings::EXPORT_DONE_CANCELLED_SUFFIX);
        }
        return t;
    }
    if failed > 0 {
        format!(
            "{}{}{}{}",
            format_count_de(done),
            strings::EXPORT_DONE_FAILED_MID,
            format_count_de(failed),
            strings::EXPORT_DONE_FAILED_SUFFIX
        )
    } else if done == 1 {
        strings::EXPORT_DONE_ONE.to_owned()
    } else {
        format!("{}{}", format_count_de(done), strings::EXPORT_DONE_SUFFIX)
    }
}

/// Abzubrechende Jobs aus der Leiste.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobBarOut {
    pub catalog: Vec<JobId>,
    pub export: Vec<ExportJobId>,
    /// Wartende Export-Stapel (laufende Nummer).
    pub waiting: Vec<u64>,
}

/// Was die Ende-Meldung eines Exports ausloest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoneAction {
    /// Liste Datei + Grund zeigen (`export-errors`).
    ShowList,
    OpenFolder,
    Close,
}

/// Eine Zeile mit Text, Fortschrittsbalken und ggf. „Abbrechen“; `true`
/// beim Klick auf „Abbrechen“.
fn line(
    ui: &mut Ui,
    text: &str,
    (done, total): (u64, u64),
    bar_id: &str,
    cancel_id: Option<&str>,
) -> bool {
    let anteil = if total > 0 {
        done.min(total) as f32 / total as f32
    } else {
        0.0
    };
    ui.label(RichText::new(text).small().color(theme::STONE_200));
    let bar = ui.add(ProgressBar::new(anteil).desired_width(120.0));
    let (d, t) = (done as f64, total.max(done) as f64);
    let name = text.to_owned();
    ui.ctx().accesskit_node_builder(bar.id, |n| {
        n.set_role(Role::ProgressIndicator);
        n.set_label(name);
        n.set_numeric_value(d);
        n.set_min_numeric_value(0.0);
        n.set_max_numeric_value(t);
    });
    a11y::set_test_id(ui.ctx(), bar.id, bar_id);
    let mut abbruch = false;
    if let Some(id) = cancel_id {
        let k = ui.button(RichText::new(strings::JOB_CANCEL).small());
        a11y::set_test_id(ui.ctx(), k.id, id);
        abbruch = k.clicked();
    }
    ui.add_space(16.0);
    abbruch
}

/// Zeichnet die Leiste: Katalog-Jobs, dann laufende Export-Stapel, dann
/// wartende Export-Stapel (`waiting` = (Nummer, Bilder)), dann hoechstens
/// eine Ende-Meldung eines Exports (`done`). Ergebnis = abzubrechende Jobs
/// und die Aktion der Ende-Meldung.
pub fn show<'a>(
    ui: &mut Ui,
    jobs: impl Iterator<Item = &'a JobProgress>,
    export: &[ExportProgress],
    gpu_wartet: bool,
    waiting: &[(u64, u64)],
    done: Option<&ExportJob>,
) -> (JobBarOut, Option<DoneAction>) {
    let mut out = JobBarOut::default();
    let mut aktion = None;
    let r = ui.horizontal(|ui| {
        for p in jobs {
            let abbrechbar = p.cancellable && !is_background(p.kind);
            let cancel = ids::job_cancel(p.job);
            if line(
                ui,
                &job_text(p),
                (p.done, p.total),
                &ids::job(p.job),
                abbrechbar.then_some(cancel.as_str()),
            ) {
                out.catalog.push(p.job);
            }
        }
        for p in export {
            let cancel = ids::export_job_cancel(p.job);
            if line(
                ui,
                &export_text_with(p, gpu_wartet),
                (p.done + p.failed, p.total),
                &ids::export_job(p.job),
                Some(cancel.as_str()),
            ) {
                out.export.push(p.job);
            }
        }
        for &(n, total) in waiting {
            let cancel = ids::export_waiting_cancel(n);
            if line(
                ui,
                &export_waiting_text(total),
                (0, total),
                &ids::export_waiting(n),
                Some(cancel.as_str()),
            ) {
                out.waiting.push(n);
            }
        }
        if let Some(j) = done {
            aktion = export_done(ui, j);
        }
    });
    a11y::set_group(ui.ctx(), r.response.id, strings::JOB_BAR_LABEL);
    a11y::set_test_id(ui.ctx(), r.response.id, ids::JOB_BAR);
    (out, aktion)
}

/// Ende-Meldung eines Exports: mit Fehlern oder Hinweisen ein Knopf (Klick
/// zeigt die Liste), sonst Text; „Ordner öffnen“ bei genau einem
/// Zielordner; „Schließen“.
fn export_done(ui: &mut Ui, j: &ExportJob) -> Option<DoneAction> {
    let mut out = None;
    let text = export_done_text(
        j.progress.done,
        j.progress.failed,
        j.progress.total,
        j.cancelled,
    );
    let farbe = if j.progress.failed > 0 {
        theme::RED_300
    } else {
        theme::STONE_200
    };
    let liste = !j.failures.is_empty()
        || j.notes
            .iter()
            .any(|n| crate::ui::export_dialog::hint_text(n).is_some());
    let r = if liste {
        ui.button(RichText::new(text).small().color(farbe))
    } else {
        ui.label(RichText::new(text).small().color(farbe))
    };
    a11y::set_test_id(ui.ctx(), r.id, ids::EXPORT_DONE);
    if liste && r.clicked() {
        out = Some(DoneAction::ShowList);
    }
    if j.out_dirs.len() == 1 && j.progress.done > 0 {
        let k = ui.button(RichText::new(strings::EXPORT_OPEN_FOLDER).small());
        a11y::set_test_id(ui.ctx(), k.id, ids::EXPORT_OPEN_FOLDER);
        if k.clicked() {
            out = Some(DoneAction::OpenFolder);
        }
    }
    let k = ui.button(RichText::new(strings::DIALOG_CLOSE).small());
    a11y::set_test_id(ui.ctx(), k.id, ids::EXPORT_DONE_CLOSE);
    if k.clicked() {
        out = Some(DoneAction::Close);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_zeile_zeigt_gpu_wartet() {
        let p = ExportProgress {
            job: crate::export_worker::ExportJobId(1),
            done: 0,
            total: 12,
            failed: 0,
        };
        assert_eq!(export_text_with(&p, false), export_text(&p));
        let t = export_text_with(&p, true);
        assert!(t.starts_with(&export_text(&p)), "{t}");
        assert!(t.ends_with(strings::EXPORT_GPU_BUDGET_WAIT), "{t}");
    }
}

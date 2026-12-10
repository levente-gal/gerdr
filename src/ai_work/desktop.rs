//! What a gerdr with a window adds to `ai_work`.

use super::*;
use crate::Gerdr;

impl Gerdr {
    /// What the AI work's thread came to.
    pub(crate) fn ai_work_done(&mut self, report: Report) {
        match report {
            Report::Worked { at } => crate::problems::clear_at(THREAD_PROBLEM, &at),
            Report::Failed { at, what, why } => {
                crate::problems::report_at(THREAD_PROBLEM, &at, format!("{what}: {why}"));
            }
            Report::Indexed { .. } => self.ai_stats_refresh(),
            Report::Backfilling { done, total } => {
                self.ai_work.busy = Some(Busy::Backfill { done, total });
            }
            Report::Backfilled {
                features,
                gone,
                stopped,
            } => {
                self.ai_work.busy = None;
                self.ai_work.stopping = false;
                if features == 0 && gone == 0 && !stopped {
                    return;
                }
                let text = backfilled_text(features, gone, stopped);
                match gone > 0 {
                    true => self.show_warning(text),
                    false => self.show_success(text),
                }
            }
            Report::NotBrought { title, from, why } => self.show_warning(format!(
                "The AI work of \u{201c}{title}\u{201d} stays on {from}: {why}"
            )),
            Report::Deleted { title, why: None } => {
                self.show_success(format!("Deleted the AI work of \u{201c}{title}\u{201d}"));
                self.ai_stats_refresh();
            }
            Report::Deleted {
                title,
                why: Some(why),
            } => {
                self.show_error(format!(
                    "Couldn't delete the AI work of \u{201c}{title}\u{201d}: {why}"
                ));
                self.ai_stats_refresh();
            }
            Report::PullEnded { project, slug } => {
                self.ai_work.pulls.remove(&(project, slug));
            }
            Report::Rescanning { done, total } => {
                self.ai_work.busy = Some(Busy::Rescan { done, total });
            }
            Report::Rescanned { stopped, .. } => {
                self.ai_work.busy = None;
                self.ai_work.stopping = false;
                if stopped {
                    self.show_warning(
                        "Stopped drawing the AI work's stats again: the rest comes in when gerdr starts again".into(),
                    );
                }
                self.ai_stats_refresh();
            }
        }
    }

    /// Keep the earlier AI work of every feature this machine writes, once:
    /// the thread passes over those kept already.
    pub(crate) fn ai_work_backfill(&mut self) {
        if !self.ai_work.is_on() {
            return;
        }
        let features: Vec<(String, String)> = (self.view.features.all.iter())
            .flat_map(|(project, fs)| {
                (fs.iter().filter(|f| f.writer.is_none()))
                    .map(move |f| (project.clone(), f.slug.clone()))
            })
            .collect();
        if !features.is_empty() {
            self.ai_work.send(thread::Job::Backfill { features });
        }
    }
}

//! What a gerdr with a window adds to `press`: it sees its own panes, and
//! carries a press plan out with its dialogs.

use super::*;
use crate::{Gerdr, ui::confirm::Then};

/// What a desktop sees of feature `slug`.
struct DeskSees<'a> {
    gerdr: &'a Gerdr,
    project: &'a str,
    slug: &'a str,
}

impl Sees for DeskSees<'_> {
    fn live(&self, stage: Stage) -> bool {
        (self.gerdr.feature(self.project, self.slug))
            .and_then(|f| f.runs.get(&stage)?.pane.as_deref())
            .is_some_and(|p| self.gerdr.pane_there(p))
    }

    fn draft_open(&self, file: DocFile) -> bool {
        let is_it = |d: &crate::git::worktrees::diff::DocOf| {
            d.project == self.project && d.slug == self.slug && d.file == file
        };
        (self.gerdr.workspaces.iter().flat_map(|ws| &ws.tabs))
            .filter_map(|tab| tab.review())
            .map(|r| &r.wd)
            .any(|wd| wd.diff.editing.is_some() && wd.doc().is_some_and(is_it))
    }

    fn running(&self) -> Vec<String> {
        self.gerdr.ending_running(self.project, self.slug)
    }

    fn review_held(&self) -> Option<String> {
        let (project, slug) = (self.project, self.slug);
        self.gerdr.code_review_held(project, slug)
    }
}

impl Gerdr {
    /// Press `outcome` on feature `slug`'s page, as its press plan says,
    /// with `text` written for it: whether the plan leaves it to the
    /// caller (`Press::Here`).
    pub(crate) fn press_planned(
        &mut self,
        project: &str,
        slug: &str,
        outcome: &PanelOutcome,
        text: &str,
    ) -> bool {
        let sees = DeskSees {
            gerdr: self,
            project,
            slug,
        };
        let plan = press(
            &self.view,
            &self.projects,
            project,
            slug,
            outcome,
            text,
            &sees,
        );
        if plan.press == Press::Here {
            return true;
        }
        for step in plan.before {
            if !self.here_step(project, slug, step) {
                return false;
            }
        }
        self.carry_out(project, slug, plan.press, plan.after);
        false
    }

    /// Do `press` to feature `slug`, then `after` once its commands were
    /// all done.
    fn carry_out(&mut self, project: &str, slug: &str, press: Press, after: Vec<HereStep>) {
        match press {
            Press::Here => {}
            Press::Refused(why) => self.show_warning(why),
            Press::Acts(acts) => self.acts_then(project, slug, acts, after),
            Press::Ask {
                title,
                body,
                go,
                loses,
                acts,
                first,
            } => {
                if !first.is_empty() && !self.send_acts(project, slug, first) {
                    return;
                }
                let then = Then::Acts {
                    project: project.to_owned(),
                    slug: slug.to_owned(),
                    acts,
                    loses,
                    after,
                };
                self.ask(title, body, go, then);
            }
            // Read off the thread: `press_ci_read` goes on.
            Press::CiFirst { reads, then } => {
                let Some(feature) = self.feature(project, slug) else {
                    return;
                };
                let what = match feature.pull() {
                    Some(pull) => format!("Reading the checks of #{}", pull.number),
                    None => "Reading the checks of its pull requests".to_owned(),
                };
                let busy = Busy {
                    project: project.to_owned(),
                    slug: slug.to_owned(),
                    job: Job::PrHead,
                    repo: None,
                    what,
                };
                let (project, slug) = (project.to_owned(), slug.to_owned());
                self.feature_work(Some(busy), move |_| Done::PressChecked {
                    refusal: crate::feature::pr::ci_refusals(&reads),
                    project,
                    slug,
                    then,
                    after,
                });
            }
            // Its commit message is asked with it when it squashes: git
            // takes it from there.
            Press::Ship {
                title,
                body,
                message,
                asked,
                first,
            } => {
                if !first.is_empty() && !self.send_acts(project, slug, first) {
                    return;
                }
                let key = (project.to_owned(), slug.to_owned());
                self.ui.overlays.feature_tab.keep_asked(key, asked);
                let (project, slug) = (project.to_owned(), slug.to_owned());
                match message {
                    Some(message) => {
                        let ship = crate::features::stages::finding_dialog::Squash::Ship;
                        self.ask_squash_message(&project, &slug, "", title, body, message, ship);
                    }
                    None => self.ask(title, body, "Ship", Then::ShipFeature { project, slug }),
                }
            }
        }
    }

    /// The checks of feature `slug`'s pull requests read for a press:
    /// refused for `refusal`, else `then` goes on.
    pub(crate) fn press_ci_read(
        &mut self,
        project: &str,
        slug: &str,
        then: Press,
        after: Vec<HereStep>,
        refusal: Option<String>,
    ) {
        self.unbusy(project, slug, Job::PrHead);
        match refusal {
            Some(why) => self.show_warning(why),
            None => self.carry_out(project, slug, then, after),
        }
    }

    /// Send `acts` to feature `slug`, then do `after` if all were done.
    pub(crate) fn acts_then(
        &mut self,
        project: &str,
        slug: &str,
        acts: Vec<crate::flow::Act>,
        after: Vec<HereStep>,
    ) {
        if self.send_acts(project, slug, acts) {
            for step in after {
                self.here_step(project, slug, step);
            }
        }
    }

    /// Do `step` of a press of feature `slug`: whether the press goes on.
    fn here_step(&mut self, project: &str, slug: &str, step: HereStep) -> bool {
        match step {
            HereStep::PickedNotice(stage) => {
                let notice = (self.view).picked_notice(&self.projects, project, slug, stage);
                if let Some(text) = notice {
                    self.show_notice(text);
                }
            }
            HereStep::ForgetCodeReview => {
                (self.code_reviews).remove(&(project.to_owned(), slug.to_owned()));
                let open =
                    (self.feature_of()).is_some_and(|fe| fe.project == project && fe.slug == slug);
                if open {
                    self.close_feature_diff(false);
                }
            }
            HereStep::CloseCodeReview => self.close_feature_review(),
            HereStep::SaveReview => return self.feature_save_review(),
            HereStep::SaveDocReview => self.doc_save_review(),
            HereStep::WaitForProbe => {
                let key = (project.to_owned(), slug.to_owned());
                let title = self
                    .feature(project, slug)
                    .map_or(String::new(), |f| f.title.clone());
                if self.desktop.ship_waited.as_ref() == Some(&key) {
                    self.show_warning(format!(
                        "Couldn't check \u{201c}{title}\u{201d}; try again in a moment"
                    ));
                    return false;
                }
                self.desktop.ship_waits.insert(key);
                self.show_notice(format!(
                    "Checking \u{201c}{title}\u{201d}: Ship asks once that is done"
                ));
                self.probe_feature(project, slug);
                return false;
            }
            HereStep::CheckSandboxTools => {
                self.ask_start_sandbox(project, slug);
                return false;
            }
            HereStep::DocDone(file) => self.doc_done(project, slug, file),
            HereStep::CloseDocTabs(file) => self.close_done_doc_tabs(project, slug, |f| f == file),
            HereStep::ShowBuildAgent => self.show_build_agent(project, slug),
            HereStep::NoteCard { decided } => {
                let of = crate::feature::review_items::ItemOf::Finding;
                self.desktop.press_card = match decided {
                    Some(id) => self.after_decided_card(of, &id),
                    None => self.selected_review_card(),
                };
            }
            HereStep::SelectCard { decided } => {
                let next = self.desktop.press_card.take();
                match decided {
                    true => self.go_to_decided_card(next),
                    false => self.reselect_review_card(next),
                }
            }
            HereStep::FindingsChanged => self.feature_findings_changed(project, slug),
            HereStep::FoldCriterion { text, passes } => {
                self.change_folds(project, slug, |folds, _| {
                    let folded = passes && folds.open.remove(&text);
                    folds.see(&text) || folded
                });
            }
            HereStep::OpenWorkspace => {
                return self.ensure_feature_workspace(project, slug).is_some();
            }
            HereStep::Undo { text, act } => {
                let undo = crate::ui::menu::MenuAction::FlowAct {
                    project: project.to_owned(),
                    slug: slug.to_owned(),
                    act,
                };
                let level = crate::ui::toast::Level::Success;
                self.toast_with(text, level, Some(("Undo".to_owned(), undo)));
            }
        }
        true
    }
}

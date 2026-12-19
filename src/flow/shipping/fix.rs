//! The stage flow of `features::shipping::fix`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::shipping::fix::*;
use crate::feature::{self, Stage};
use crate::features::shipping::change::ShipChange;

impl crate::flow::engine::Engine {
    /// Have an agent fix why shipping feature `slug` stopped: plan first
    /// when `planning`, else fix at once. A hook's refusal goes to the Build
    /// agent; the rest to an agent of the feature's own.
    pub(in crate::flow) fn fix_ship_problem(&mut self, project: &str, slug: &str, planning: bool) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        let Some(problem) = feature.shipping.problem.clone() else {
            return self.show_warning(format!(
                "Nothing stopped shipping \u{201c}{title}\u{201d} lately"
            ));
        };
        if problem.on_github {
            return self.show_warning(format!(
                "GitHub won't merge it as it stands: settle that there, or untick the merge ({})",
                problem.why
            ));
        }
        if feature.posts_review() {
            return self.show_warning(
                "On someone else's pull request, nothing goes to an agent: fix it here first"
                    .into(),
            );
        }
        let log = crate::state_dir().join("git.log").display().to_string();
        if by_hook(&problem.why) {
            return self.ship_problem_to_build(project, slug, planning, &problem.why, &log);
        }
        let check = self.last_probe(project, slug).and_then(|p| p.ship.as_ref());
        let bases = bases(&feature, check);
        let (_, command) = match self.view.picked_cli(&self.projects, &feature, Stage::Build) {
            Ok(picked) => picked,
            Err(why) => return self.show_warning(why),
        };
        let plan = if planning { "yes" } else { "" };
        let vars = [
            ("ship.why", problem.why),
            ("ship.log", log),
            ("ship.bases", bases),
            ("ship.plan", plan.to_owned()),
        ];
        let task = crate::features::stages::agents::OwnTask {
            template: "ship-fix".into(),
            dirs: Vec::new(),
            vars: vars.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            called: "Ship fix agent".into(),
            picked: "fix agent".into(),
            behind: false,
        };
        // Its tab opens in front, the feature's log saying so.
        self.start_own_agent(project, slug, &command, Some(task));
    }

    /// Send the hook's refusal `why` of feature `slug` to its Build agent as
    /// a fix round asked by Ship, planned first when `planning`. A shipped
    /// feature opens again at Ship for it.
    fn ship_problem_to_build(
        &mut self,
        project: &str,
        slug: &str,
        planning: bool,
        why: &str,
        log: &str,
    ) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        // Refused before it opens, so a refusal changes nothing.
        let change = ShipChange::OpenForFix {
            log: "A hook refused shipping: Ship to do again once fixed".into(),
        };
        if !self.shipped_change::<bool>(project, slug, change) {
            return;
        }
        let text = hook_text(&title, why, log);
        let again = Some(crate::features::stages::fix::FixStart::ShipProblem { planning });
        let started = match planning {
            true => self.send_to_build(project, slug, Stage::Ship, WHAT, text, again),
            false => {
                let mut plan = feature::fix_round::header(
                    &title,
                    "a git hook refusing to ship it: the user wrote nothing of their own, so no plan was asked for. Run what the hook runs before you change code.",
                );
                plan.push_str(&format!("\n### {why}\n"));
                (self.fix_input(project, slug, WHAT, &text, again)).is_some_and(|input| {
                    self.start_unplanned_fix_round(project, slug, Stage::Ship, WHAT, input, &plan)
                })
            }
        };
        if !started {
            return;
        }
        tracing::info!("feature {project}/{slug}: Ship problem sent to Build");
        // Not sent: its plan waits on the page.
        if planning || self.make_unplanned_fixes(project, slug) {
            self.show_build_agent(project, slug);
        }
    }
}

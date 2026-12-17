//! What a gerdr with a window adds to `conflicts`.

use super::*;
use crate::{
    Gerdr,
    features::stages::doc_review::{CONFLICT_PLAN_PAST, DocFile},
};

impl Gerdr {
    /// Ask before stopping the conflicts feature `slug`'s agent takes on,
    /// as its press plan says.
    pub(crate) fn ask_stop_resolving(&mut self, project: &str, slug: &str) {
        let stop = crate::features::PanelOutcome::StopResolving(String::new());
        self.press_planned(project, slug, &stop, "");
    }

    /// Open feature `slug`'s plan of its conflicts' resolution, to review.
    pub(crate) fn review_conflict_plan(&mut self, project: &str, slug: &str) {
        let Some(resolving) = self
            .feature(project, slug)
            .and_then(|f| f.shipping.resolving.clone())
        else {
            return;
        };
        let data = store::dir(None, project, slug);
        if !resolving.plan(&data).exists() {
            return self.show_warning("The plan isn't written yet".to_owned());
        }
        // Reviewed as a stage's file is: Approve resolves as planned.
        self.open_doc_tab(project, slug, DocFile::ConflictPlan(resolving.n));
    }

    /// The plan of conflicts `file` shows is approved: they are resolved as
    /// planned, its review done.
    pub(crate) fn approve_conflict_plan(&mut self, project: &str, slug: &str, file: DocFile) {
        let open = (self.feature(project, slug))
            .and_then(|f| f.shipping.resolving.as_ref())
            .is_some_and(|r| r.planning && DocFile::ConflictPlan(r.n) == file);
        if !open {
            return self.show_warning(CONFLICT_PLAN_PAST.into());
        }
        self.doc_done(project, slug, file);
        let run = super::super::run::ShipRun::ResolveConflicts {
            planning: false,
            only: None,
        };
        self.ship_run(project, slug, run);
    }

    /// Send the plan of conflicts `file` shows back to its agent with
    /// `comments` (Markdown), kept beside it: it writes the plan again.
    pub(crate) fn send_back_conflict_plan(
        &mut self,
        project: &str,
        slug: &str,
        file: DocFile,
        comments: String,
    ) {
        let Some(r) = (self.feature(project, slug))
            .and_then(|f| f.shipping.resolving.clone())
            .filter(|r| r.planning && DocFile::ConflictPlan(r.n) == file)
        else {
            return self.show_warning(CONFLICT_PLAN_PAST.into());
        };
        let data = store::dir(None, project, slug);
        let sent = data.join(format!("conflicts-{}-comments.md", r.n));
        if let Err(err) = crate::projects::write_atomic(&sent, comments.as_bytes()) {
            tracing::warn!("writing {}: {err}", sent.display());
            return self.show_error(format!("Couldn't keep the comments: {err}"));
        }
        let line = format!(
            "The user sent your plan back: read their comments in {} and write the plan at {} again.",
            sent.display(),
            r.plan(&data).display()
        );
        // A pane back at its shell would run the line as a command.
        let step = match (r.pane.as_deref(), self.session.herdr.as_mut()) {
            (Some(pane), Some(herdr)) => Ok(crate::panes::prepare::step(&herdr.process_info(pane))),
            (None, _) => Err("its agent's tab is gone".to_owned()),
            (_, None) => Err("herdr isn't connected".to_owned()),
        };
        // Said once typed: typing can still fail.
        let then = crate::chat::LineFor::Said {
            log: Some((project.to_owned(), slug.to_owned())),
            done: format!("Conflicts plan of {} sent back", r.names()),
            failed: format!("Conflicts plan of {} couldn't be sent back", r.names()),
            success: Some(format!("Sent the plan back to {}", r.agent)),
            doc: Some(file),
        };
        let told = step.and_then(|step| match (step, r.pane.as_deref()) {
            (crate::panes::prepare::Step::Busy, Some(pane)) => {
                self.type_to_agent(pane, &line, then)
            }
            _ => Err(crate::features::stages::build::AGENT_QUIT.to_owned()),
        });
        if let Err(why) = told {
            tracing::warn!("sending the conflicts plan of {project}/{slug} back: {why}");
            self.show_error(format!("Couldn't send the plan back: {why}"));
        }
    }
}

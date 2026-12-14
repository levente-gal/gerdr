//! What a gerdr with a window adds to `agents`.

use super::*;
use crate::Gerdr;

impl Gerdr {}

impl Gerdr {
    /// The chips on `stage`'s page of feature `slug` (see `stage_chips`).
    pub(crate) fn chips_of(&self, project: &str, slug: &str, stage: Stage) -> Vec<AgentChip> {
        let workflow = self.projects.project(project).map(|p| &p.workflow);
        self.feature(project, slug).map_or_else(Vec::new, |f| {
            stage_chips(f, stage, workflow, &self.launcher.cli_agents)
        })
    }

    /// Run `stage` of feature `slug` with the agent `name`, from its next
    /// start on (`picked_now`). The one it gets anyway (`unpicked`) needs no
    /// pick, so the project's file and the builder stay what it follows.
    pub(crate) fn pick_stage_agent(&mut self, project: &str, slug: &str, stage: Stage, name: &str) {
        let Some(act) = (self.view).pick_agent_act(&self.projects, project, slug, stage, name)
        else {
            return;
        };
        self.flow_act::<()>(project, slug, act);
        self.picked_now(project, slug, stage);
    }

    /// What a new pick of `stage`'s agent or model does to the one open:
    /// AI review's reviews again with the pick (asked first if at work);
    /// fixes after Build go to a fresh agent from the next round, the open
    /// one keeping its tab; any other goes on, and is said to.
    fn picked_now(&mut self, project: &str, slug: &str, stage: Stage) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let restarts = stage == Stage::AiReview && !feature.is_done(stage);
        if restarts && self.view.stage_agent_moved(&self.projects, feature, stage) {
            return self.start_stage_agent(project, slug, stage, true);
        }
        if let Some(text) = self
            .view
            .picked_notice(&self.projects, project, slug, stage)
        {
            self.show_notice(text);
        }
    }

    /// `stage`'s `ModelSlot` of `kind` for feature `slug` (see
    /// `stage_slot`).
    pub(crate) fn slot_of(
        &self,
        project: &str,
        slug: &str,
        stage: Stage,
        kind: PickKind,
    ) -> Option<ModelSlot> {
        let workflow = self.projects.project(project).map(|p| &p.workflow);
        let feature = self.feature(project, slug)?;
        stage_slot(feature, stage, workflow, &self.launcher.cli_agents, kind)
    }

    /// Open the picker of `stage`'s model (its card's button, Alt+Shift+A).
    /// An agent gerdr can't tell a model is said so: the key does nothing
    /// else there.
    pub(crate) fn pick_stage_model(&mut self, project: &str, slug: &str, stage: Stage) {
        if let Some(slot) = self.slot_of(project, slug, stage, PickKind::Model) {
            let of = crate::nav::switcher::ModelFor::Stage {
                project: project.to_owned(),
                slug: slug.to_owned(),
                stage,
            };
            return self.open_model_picker(of, slot);
        }
        let chips = self.chips_of(project, slug, stage);
        if let Some(chip) = chips.iter().find(|c| c.lit) {
            self.show_warning(format!(
                "gerdr can't start {} on a model: pick it in its tab",
                chip.name
            ));
        }
    }

    /// Open the picker of `stage`'s effort (its card's button,
    /// Alt+Shift+E). An agent gerdr can't start on one is said so.
    pub(crate) fn pick_stage_effort(&mut self, project: &str, slug: &str, stage: Stage) {
        if let Some(slot) = self.slot_of(project, slug, stage, PickKind::Effort) {
            let of = crate::nav::switcher::ModelFor::StageEffort {
                project: project.to_owned(),
                slug: slug.to_owned(),
                stage,
            };
            return self.open_model_picker(of, slot);
        }
        let chips = self.chips_of(project, slug, stage);
        let Some(chip) = chips.iter().find(|c| c.lit) else {
            return;
        };
        // Cursor's models carry it in their names.
        let in_model = self
            .slot_of(project, slug, stage, PickKind::Model)
            .is_some();
        let why = match in_model {
            true => format!("{} takes its effort with its model: pick that", chip.name),
            false => format!(
                "gerdr can't start {} on an effort: pick it in its tab",
                chip.name
            ),
        };
        self.show_warning(why);
    }

    /// Start `stage`'s `agent` on `value` of `kind` (none: its own
    /// default), from its next start on: one that runs now goes on, and is
    /// said to.
    pub(crate) fn set_stage_pick(
        &mut self,
        project: &str,
        slug: &str,
        stage: Stage,
        agent: &str,
        kind: PickKind,
        value: Option<String>,
    ) {
        let agent = agent.to_owned();
        let act = crate::flow::Act::StagePick {
            stage,
            agent,
            kind,
            value,
        };
        self.flow_act::<()>(project, slug, act);
        self.picked_now(project, slug, stage);
    }

    /// Pick the next agent `stage`'s chips offer (Ctrl+Shift+A).
    pub(crate) fn cycle_stage_agent(&mut self, project: &str, slug: &str, stage: Stage) {
        let chips = self.chips_of(project, slug, stage);
        if let Some(next) = next_chip(&chips) {
            self.pick_stage_agent(project, slug, stage, &next.name);
            // Only its chip's tooltip names it: the key says which it lit.
            let built = self
                .feature(project, slug)
                .is_some_and(|f| f.is_done(Stage::Build));
            self.show_success(match stage == Stage::Build && built {
                true => format!("Fixes go to {}", next.name),
                false => format!("Next {} agent: {}", stage.label(), next.name),
            });
        }
    }

    /// Start `stage`'s agent for feature `slug` (`fresh`: a new one even
    /// when its last run's pane is still there).
    pub fn start_stage_agent(&mut self, project: &str, slug: &str, stage: Stage, fresh: bool) {
        if fresh && self.asks_before_fresh(project, slug, stage) {
            return;
        }
        self.flow_act::<()>(project, slug, crate::flow::Act::Start { stage, fresh });
    }

    /// The feature and stage of the active project whose agent waits for
    /// its prompt in herdr pane `pane`. Panes are named per project's
    /// session, so only the active project's can be it.
    pub(crate) fn waiting_stage(&self, pane: &str) -> Option<(String, Stage)> {
        let all = self.view.features.all.get(self.project.as_ref()?)?;
        all.iter()
            .filter(|f| f.status == Status::Open)
            .find_map(|f| {
                let (stage, _) = (f.runs.iter())
                    .find(|(_, r)| r.waits_to_send() && r.pane.as_deref() == Some(pane))?;
                Some((f.slug.clone(), *stage))
            })
    }

    /// Look at every running stage agent: done with a good file makes its
    /// gate wait (a Build agent's code is read, see `feature_build`); a
    /// Build agent done after a milestone waits at the milestone gate;
    /// done without a good file is nudged once. Called after each read of
    /// herdr's agents.
    pub fn stage_agents_tick(&mut self) {
        self.select_tick();
        if self.project.is_none() {
            return;
        }
        self.agent_lines_tick();
        self.machine_work_tick();
        // The daemon runs the flow, with what this desktop knows of the panes.
        self.flow_facts();
    }

    /// Notify `summary` of feature `slug`, unless its agent's tab (`pane`)
    /// is in sight.
    pub(crate) fn notify_feature(
        &mut self,
        project: &str,
        slug: &str,
        pane: Option<String>,
        summary: &str,
    ) {
        let in_sight = self.notices.host_focused
            && !self.away()
            && pane
                .as_deref()
                .and_then(|p| self.herdr_pane_place(p))
                .is_some_and(|(w, t)| self.is_visible(w, t));
        let body = self
            .projects
            .project(project)
            .map_or_else(String::new, |p| p.name.clone());
        if !in_sight
            && let Some(notifier) = self
                .notices
                .notifier
                .as_mut()
                .filter(|_| self.settings.notify)
        {
            let key = pane.map_or_else(
                || format!("feature:{project}/{slug}"),
                |p| agents::AgentKey::Herdr(p).to_string(),
            );
            notifier.send(&key, summary, &body);
        }
        let note = crate::phone::web_push::Note {
            title: summary.to_owned(),
            body,
            tag: format!("feature:{project}/{slug}"),
            url: format!("/go?p={}&s={}", crate::phone::encode(project), crate::phone::encode(slug)),
        };
        self.push_phone(note, false);
    }

    /// The gates waiting for the user, oldest first, over every project.
    pub fn waiting_gates(&self) -> Vec<Gate> {
        let manual = |f: &Feature| {
            let n = self.manual_counts(f)?;
            let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            // Criteria, as the gate says: the comments are on the page.
            let passed = n.passed - n.comments_done;
            Some((count(passed), count(n.total() - n.comments())))
        };
        gates(&self.view.features.all, manual)
    }
}

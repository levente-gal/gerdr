//! A feature's page state built from the flow view alone (ADR 0016): the
//! desktop and a web client build the same pages through it.

use super::*;
use crate::features::stages::agents::{self as stage_agents, PickKind};

/// What one client alone has of a feature's page: its own choices and its
/// own reads. A client with no herdr and no diff of its own (the web) leaves
/// it default.
#[derive(Default)]
pub(crate) struct ClientPage<'a> {
    /// The last lines of the current stage agent's pane, as this client read
    /// them (ADR 0016: tails are a client's own).
    pub(crate) tail: &'a [String],
    /// The same of Verify's running checks.
    pub(crate) check_tails: Option<&'a HashMap<String, AgentTail>>,
    /// Code review's line and figures: of the diff a desktop has open, of
    /// the flow daemon's read of it (`DiffOf`) on the web.
    pub(crate) code_review: Option<String>,
    pub(crate) code_counts: Option<crate::features::stages::code_review::Counts>,
    /// The comments of the diff this client has open, maybe not saved yet.
    pub(crate) open_comments: usize,
    /// The earlier AI reviews and fix rounds shown other than by default.
    pub(crate) rounds_open: BTreeSet<u32>,
    pub(crate) fix_rounds_flipped: BTreeSet<u32>,
    /// The ports of another machine's sandbox this client relays here, and
    /// those it can't have.
    pub(crate) sandbox_ports: (Vec<u16>, Vec<u16>),
    /// How the sandbox stands open to the network from this client.
    pub(crate) sandbox_lan: Option<crate::phone::sandbox_lan::LanSeen>,
}

/// The checks `feature`'s Verify page lists (see `verify::plan_cards`).
pub(super) fn planned_checks(
    projects: &crate::projects::Store,
    feature: &Feature,
) -> Vec<PlannedCheck> {
    let config = projects.workflows(feature, |w| w.verify.clone());
    let from_file = projects.checks_from_file(feature);
    let mut plan = feature::verify::plan_cards(feature, &config);
    for p in plan.iter_mut().filter(|p| !p.own) {
        let (set, name) = match feature.repo(&p.repo) {
            Some(repo) => (from_file.of(repo), repo.name.as_str()),
            None => (Some(&from_file.home), p.repo.as_str()),
        };
        p.shared = set.is_some_and(|s| s.contains(name));
    }
    plan
}

impl crate::flow::view::View {
    /// What `stage`'s `StageRun::next` of `feature` is asked with, the page's
    /// and the press's alike (ADR 0004): its agent's presence by the live
    /// pane lists, and its chat's lock by the files the latest probe found.
    pub(crate) fn next_in(&self, feature: &Feature, stage: Stage) -> crate::feature::run::NextIn {
        let (project, slug) = (&feature.project, &feature.slug);
        let key = (project.clone(), slug.clone());
        let docs = (self.features.probes.get(&key))
            .and_then(|p| p.last.as_ref())
            .map(|p| &p.docs);
        let written = |s| docs.is_some_and(|d| d.written.contains(&s));
        let dirty =
            (self.features.feature_reading(project, slug)).is_some_and(|r| !r.dirty.is_empty());
        crate::feature::run::NextIn {
            agent: (feature.runs.get(&stage)).map_or(crate::feature::run::Agent::Gone, |run| {
                self.stage_agent(project, run)
            }),
            locked: crate::features::stages::lock::chat_locked(feature, stage, written, dirty),
        }
    }

    /// Whether `run`'s agent is there, as the live pane lists say. Its
    /// project's not listed yet (as just after a start), a tab here stays
    /// as recorded, as one on another machine does: a press then never
    /// starts a second agent beside it.
    fn stage_agent(
        &self,
        project: &str,
        run: &crate::feature::agents::StageRun,
    ) -> crate::feature::run::Agent {
        use crate::feature::run::Agent;
        let pane = run.pane.as_deref();
        if pane.is_some_and(|p| self.pane_out_of_reach(p)) {
            return Agent::Unreachable;
        }
        let unlisted = |p: &str| {
            !self.mirror.panes.contains_key(project)
                && crate::machines::work::split_pane(p).is_none()
        };
        match pane.is_some_and(|p| self.pane_there(project, p) || unlisted(p)) {
            true => Agent::Here,
            false if run.starting.is_some() => Agent::Starting,
            false => Agent::Gone,
        }
    }

    /// What the panel's rows need of `feature` besides it, with the comments
    /// of the diff a client has open, and whether it opened the sandbox to
    /// the network.
    pub(crate) fn row_ctx(
        &self,
        projects: &crate::projects::Store,
        feature: &Feature,
        open_comments: usize,
        lan_open: bool,
    ) -> RowCtx {
        let config = projects.workflows(feature, |w| w.verify.clone());
        let checks = !feature::verify::checks(feature, &config).is_empty();
        let all_skipped = !checks && !feature::verify::skipped(feature, &config).is_empty();
        let criteria = self.criteria_of(&feature.project, &feature.slug).len();
        let manual = self.manual_counts(feature).unwrap_or_default();
        let key = (feature.project.clone(), feature.slug.clone());
        let last = (self.features.probes.get(&key)).and_then(|p| p.last.as_ref());
        let docs = last.map(|p| &p.docs);
        let written = Stage::ALL.map(|stage| docs.is_some_and(|d| d.written.contains(&stage)));
        let comments = (docs.map_or(0, |d| d.comments)).max(open_comments);
        RowCtx {
            checks,
            criteria,
            manual,
            written,
            next_in: Stage::ALL.map(|stage| self.next_in(feature, stage)),
            fixing: self.build_agent_fixing(feature),
            sandbox_busy: (self.mirror.sandbox_stops).contains(&key)
                || (feature.writer.is_some()
                    && (feature.sandbox.as_ref()).is_some_and(|run| {
                        run.finished.is_none() && run.failed.is_none() && !run.stopped
                    })),
            all_skipped,
            ship_nothing: ship_planned(feature, last).is_some_and(|planned| planned.nothing),
            ship_left: ship_planned(feature, last).map_or(0, |planned| planned.steps()),
            ship_read: last
                .and_then(|p| p.ship.as_ref())
                .is_some_and(|c| !c.unread),
            // Anything holding it up, an agent's work on its conflicts too:
            // then the card's way out is the one primary.
            ship_blocked: ship_planned(feature, last).is_some_and(|p| !p.blockers.is_empty())
                || feature.shipping.resolving.is_some()
                || last.is_some_and(|p| p.bases.values().any(|b| !b.conflicts.is_empty())),
            checks_busy: self.checks_busy(&feature.project, &feature.slug),
            setting_up: self.setting_up(&feature.project, &feature.slug),
            feature_busy: self.feature_busy(&feature.project, &feature.slug),
            comments,
            lan_open,
            on_head: on_head(feature, last.map(|p| &p.reading)),
            decisions: docs.map_or(0, |d| d.decisions),
            no_repository: self.mirror.no_repository.contains(&key),
            dirty: (self
                .features
                .feature_reading(&feature.project, &feature.slug))
            .is_some_and(|r| !r.dirty.is_empty()),
            skills_missing: last.is_some_and(|p| !p.skills.missing.is_empty()),
            retro_offered: projects.retro_setting(feature) != crate::projects::Retro::Off,
            retro_written: docs.is_some_and(|d| d.retro.is_some()),
            retro_agent: self.retro_agent(feature),
        }
    }

    /// The buttons of `stage`'s page of `feature`, in the order the page
    /// lays them out, with what each asks; a client adds its own editing
    /// ones (`editing_actions`).
    pub(crate) fn page_buttons(
        &self,
        projects: &crate::projects::Store,
        feature: &Feature,
        stage: Stage,
        ctx: RowCtx,
    ) -> Vec<(PageButton, PanelOutcome)> {
        let plan = planned_checks(projects, feature);
        let rows = self.criterion_rows(projects, feature);
        let key = (feature.project.clone(), feature.slug.clone());
        let probe = (self.features.probes.get(&key)).and_then(|p| p.last.as_ref());
        let notes = notes_of(probe);
        let mut actions = stage_actions(feature, stage, ctx, &plan, &rows, notes);
        actions.retain(|(_, o)| !undoes_merged(o, probe));
        actions.extend(round_plan_actions(feature, stage, probe));
        let place = self.place_label(projects, feature, stage);
        let fix_place = self.place_label(projects, feature, Stage::Build);
        actions.extend(agent_card_actions(
            feature,
            stage,
            ctx,
            place.as_deref(),
            fix_place.as_deref(),
        ));
        with_pull_actions(&mut actions, feature, stage, ctx, probe);
        actions
    }

    /// What `feature`'s page of `stage` shows besides the feature: the flow's
    /// facts from this view, and `client`'s own.
    pub(super) fn panel_state<'a>(
        &'a self,
        projects: &crate::projects::Store,
        feature: &'a Feature,
        stage: Stage,
        client: ClientPage<'a>,
        now: u64,
    ) -> PanelState<'a> {
        let (project, slug) = (&feature.project, &feature.slug);
        let mine = || (self.all_busy()).filter(|b| b.project == *project && b.slug == *slug);
        let doing = |job: Job| mine().find(|b| b.job == job).map(|b| b.what.as_str());
        let key = (project.clone(), slug.clone());
        let current = feature.current().filter(|s| needs(*s).is_some());
        let run = current.and_then(|stage| Some((stage, feature.runs.get(&stage)?)));
        let agent_status = run.and_then(|(_, run)| self.stage_run_state(project, run).0);
        let mut agent_read = false;
        let agent = run.map(|(stage, run)| {
            let watch = self.watch_view(&(project.clone(), slug.clone(), stage));
            let run = stage_agents::as_read(feature, stage, run);
            agent_read = stage_agents::gerdr_reads(watch.as_ref(), &run);
            stage_agents::agent_line(&run, stage, agent_status, watch.as_ref(), now)
        });
        let herdr_state = |pane: &Option<String>| {
            let key = crate::agents::AgentKey::Herdr(pane.clone()?);
            Some(self.agent_key_state(project, &key))
        };
        let workflow = projects.project(project).map(|p| &p.workflow);
        let chips = |stage| stage_agents::stage_chips(feature, stage, workflow, &self.cli_agents);
        let slot = |stage, kind| {
            stage_agents::stage_slot(feature, stage, workflow, &self.cli_agents, kind)
        };
        let fix_page = keys::fix_page(feature, stage);
        let fix_slot = |kind| slot(Stage::Build, kind).filter(|_| fix_page);
        let manual_counts = self.manual_counts(feature);
        let (here, taken) = client.sandbox_ports;
        let sandbox_on = match feature.sandbox.as_ref() {
            Some(run) => run.machine.as_deref(),
            None => feature.writer.as_deref(),
        };
        PanelState {
            seen_note: self.seen_note(feature),
            busy: mine().filter_map(|b| b.repo.as_deref()).collect(),
            names: projects.names(feature),
            probe: (self.features.probes.get(&key)).and_then(|p| p.last.as_ref()),
            shipping: mine().any(|b| b.job == Job::Ship),
            agent,
            agent_status,
            agent_standing: self.agent_standing_of(feature),
            agent_read,
            own_status: (feature.own_agents.iter())
                .filter_map(|a| Some((a.n, herdr_state(&a.pane)?.0)))
                .collect(),
            research_status: (feature.research.iter())
                .filter_map(|r| Some((r.id, herdr_state(&r.pane)?.0)))
                .collect(),
            resolving_status: (feature.shipping.resolving.as_ref())
                .and_then(|r| herdr_state(&r.pane))
                .unwrap_or((None, false)),
            tail: client.tail,
            ctx: self.row_ctx(
                projects,
                feature,
                client.open_comments,
                client.sandbox_lan.is_some(),
            ),
            setup: doing(Job::Setup),
            sandbox: doing(Job::Sandbox),
            verify: doing(Job::Verify),
            plan: planned_checks(projects, feature),
            check_tails: client.check_tails,
            code_review: client.code_review,
            code_counts: client.code_counts,
            manual: manual_counts.map(crate::features::stages::manual_test::counts_text),
            manual_gate: manual_counts.map(manual_gate),
            criteria: self.criterion_rows(projects, feature),
            rounds_open: client.rounds_open,
            fix_rounds_flipped: client.fix_rounds_flipped,
            picks: chips(stage),
            model: slot(stage, PickKind::Model).map(|s| model_label(s.picked.as_deref())),
            effort: slot(stage, PickKind::Effort).map(|s| effort_label(s.picked.as_deref())),
            fix_picks: match fix_page {
                true => chips(Stage::Build),
                false => Vec::new(),
            },
            fix_model: fix_slot(PickKind::Model).map(|s| model_label(s.picked.as_deref())),
            fix_effort: fix_slot(PickKind::Effort).map(|s| effort_label(s.picked.as_deref())),
            fixes: self.fixes,
            place: self.place_label(projects, feature, stage),
            machine_line: self.machine_line(feature, stage),
            fix_place: self.place_label(projects, feature, Stage::Build),
            fix_machine_line: self.machine_line(feature, Stage::Build),
            setup_on: (feature.setup.as_ref())
                .and_then(|s| s.machine.as_deref())
                .map(|id| self.machine_name(id)),
            sandbox_seen: sandbox_on.map(|id| crate::machines::remote_sandbox::SandboxSeen {
                name: self.machine_name(id),
                here,
                taken,
            }),
            sandbox_lan: client.sandbox_lan,
        }
    }

    /// The slugs of the features the panel lists for `project`.
    pub(crate) fn listed_slugs(&self, project: &str) -> Vec<String> {
        let own = self.features.all.get(project).map(|all| listed(all));
        let viewed = listed(self.viewed_of(project));
        (own.unwrap_or_default().into_iter().chain(viewed))
            .map(|f| f.slug.clone())
            .collect()
    }

    /// The feature tab `panel` would show, with `client`'s own: a feature
    /// being made shows its start.
    pub(crate) fn tab_view_of(
        &self,
        projects: &crate::projects::Store,
        panel: &FeaturePanel,
        client: ClientPage,
        now: u64,
    ) -> Option<chrome::FeatureTabView> {
        let Some(feature) = self.feature(&panel.project, &panel.slug) else {
            let starting = self.starting(&panel.project, &panel.slug)?;
            return Some(starting.view(std::time::Instant::now()));
        };
        let slugs = self.listed_slugs(&panel.project);
        let stage = panel.page_stage(feature);
        let state = self.panel_state(projects, feature, stage, client, now);
        let mut view = tab_view(panel, feature, &slugs, &state, now);
        let (running, more) = self.running_of(&panel.project, &panel.slug, &feature.title);
        view.running = running.into_iter().map(|(row, _)| row).collect();
        view.running_more = more;
        Some(view)
    }

    /// What `f`'s card says, on its row or its workspace's header, its row
    /// context being `ctx` and its open code review's figures `code_counts`
    /// (a client's own).
    pub(crate) fn feature_card(
        &self,
        f: &Feature,
        ctx: RowCtx,
        code_counts: Option<crate::features::stages::code_review::Counts>,
    ) -> chrome::FeatureCard {
        let mine = || {
            let busy = self.all_busy();
            busy.filter(|b| b.project == f.project && b.slug == f.slug)
        };
        let doing = |job: Job| mine().find(|b| b.job == job).map(|b| b.what.as_str());
        let key = (f.project.clone(), f.slug.clone());
        let manual = self.manual_counts(f).map(manual_gate);
        let machine = f.current().and_then(|stage| self.machine_line(f, stage));
        let line = LineState {
            machine,
            probe: (self.features.probes.get(&key)).and_then(|p| p.last.as_ref()),
            shipping: mine().any(|b| b.job == Job::Ship),
            checks: ctx.checks,
            setup: doing(Job::Setup),
            verify: doing(Job::Verify),
            manual_gate: manual,
            code_counts,
            agent: self.agent_standing_of(f),
        };
        let gate = crate::features::stages::agents::gate_of(f, |_| manual).is_some();
        let busy = mine().next().is_some();
        let hold = CardHold { gate, busy };
        let back = rework(f, ctx);
        let (stage, text, tone) = card_status(f, &line, hold, back, feature::now());
        // What another machine writes says which, first as the end may not fit.
        let text = match f.writer.as_deref() {
            Some(id) => format!("{}: {text}", self.machine_name(id)),
            None => text,
        };
        // A review's CI is its Verify: its failing says so first.
        let text = match crate::features::status_lines::pr_ci_failed(f) {
            true => format!("CI failed \u{b7} {text}"),
            false => text,
        };
        chrome::FeatureCard {
            marks: (Stage::ALL.iter())
                .map(|s| node_mark(f, *s, ctx, &line))
                .collect(),
            stage,
            line: text,
            tone,
            gate,
            repos: f.repos.len(),
        }
    }
}

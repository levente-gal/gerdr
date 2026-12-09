//! What the phone view may do to a feature (see `phone` and
//! `phone_control`): press the buttons of a stage's page as the desktop
//! shows them, each by what it does, on the card that holds it; pick its
//! agents and models; write what a card's field takes; and send a stage's
//! file back to its agent.
//!
//! Only buttons that act without a desk: none that shows or opens
//! something here. One whose desktop opens a field to write in (a reason,
//! an answer, a comment) asks for the text on the phone, and gets it with
//! the press. What gerdr says while it acts (its toasts) goes back as the
//! answer. A confirm it asks is put to the phone: cancelled here, and
//! pressed again with `confirm` it is answered Go (or its other button), so
//! no dialog waits on an empty desk.

use serde_json::{Value, json};

use super::{outcome_facts::Phone, *};
use crate::features::stages::agents::PickKind;
use crate::{
    features::stages::doc_review::DocFile, features::stages::manual_test::Outcome as Manual,
    features::stages::review_cards::ItemAct, ui::confirm::Outcome, ui::toast::Level,
};

/// A button as the phone has it: what it says and does, how it stands, and
/// what it asks first, if anything, with the text to start from.
#[derive(Clone, Debug)]
struct PhoneButton {
    label: String,
    outcome: PanelOutcome,
    primary: bool,
    off: bool,
    /// Why it is off, as its desktop tooltip says: pressed all the same,
    /// gerdr says what is left (Mark passed).
    why: Option<String>,
    /// How a pair's chosen one shows: `passed`, `failed`.
    tone: Option<&'static str>,
    asks: Option<&'static str>,
    value: String,
}

impl PhoneButton {
    fn new(label: &str, outcome: PanelOutcome, primary: bool) -> Self {
        Self {
            label: label.to_owned(),
            asks: outcome.facts().phone.asks(),
            outcome,
            primary,
            off: false,
            why: None,
            tone: None,
            value: String::new(),
        }
    }

    /// How the phone names it, to press it: what it does, so two of one
    /// label ("Run again" on each check) are told apart.
    fn id(&self) -> String {
        format!("{:?}", self.outcome)
    }

    fn json(&self) -> Value {
        json!({
            "label": self.label,
            "id": self.id(),
            "primary": self.primary,
            "off": self.off,
            "why": self.why,
            "tone": self.tone,
            "quick": self.outcome.facts().phone.quick(),
            "asks": self.asks,
            "value": self.value,
        })
    }
}

/// A stage's page as the phone shows it: the desktop's, with the buttons
/// the phone may press, by their place in the page's buttons, and those
/// it adds, by the place of the section they go on (agent picks, a model,
/// Build's choice), or on none (Approve); and the pane of each agent card's
/// agent, by the card's place, where the phone can show it.
struct PhonePage {
    shown: Stage,
    view: chrome::FeatureTabView,
    buttons: Vec<Option<PhoneButton>>,
    extra: Vec<(Option<usize>, PhoneButton)>,
    panes: Vec<(usize, String)>,
}

impl PhonePage {
    fn at(&self, indices: &[usize]) -> Vec<Value> {
        (indices.iter())
            .filter_map(|i| self.buttons.get(*i)?.as_ref())
            .map(PhoneButton::json)
            .collect()
    }

    /// Every button the phone may press here.
    fn all(&self) -> impl Iterator<Item = &PhoneButton> {
        (self.buttons.iter().flatten()).chain(self.extra.iter().map(|(_, b)| b))
    }

    /// The buttons it adds to section `i`.
    fn added(&self, i: usize) -> impl Iterator<Item = &PhoneButton> {
        (self.extra.iter())
            .filter(move |(at, _)| *at == Some(i))
            .map(|(_, b)| b)
    }

    /// The page's rare buttons, in the `⋯` menu at its top right as on the
    /// desktop: starting over, setting up again.
    fn menu(&self) -> Vec<Value> {
        self.at(&self.view.page.menu)
    }

    /// The page's buttons no section or the menu holds, for the row under
    /// its agents: Approve first.
    fn loose(&self) -> Vec<Value> {
        use chrome::PageSection as S;
        let mut held = Vec::new();
        for section in &self.view.page.sections {
            match section {
                S::Agent { buttons, .. }
                | S::File { buttons, .. }
                | S::Milestones { buttons, .. } => held.extend(buttons),
                S::Finding(c) => held.extend(c.buttons.iter().chain(&c.comment_buttons)),
                S::Round(r) => held.extend(&r.buttons),
                _ => {}
            }
        }
        held.extend(&self.view.page.menu);
        let approve = (self.extra.iter())
            .filter(|(at, _)| at.is_none())
            .map(|(_, b)| b);
        let rest = (self.buttons.iter().enumerate())
            .filter(|(i, _)| !held.contains(&i))
            .filter_map(|(_, b)| b.as_ref());
        approve.chain(rest).map(PhoneButton::json).collect()
    }

    /// Section `i` as the phone shows it, with its buttons.
    fn section(&self, i: usize, section: &chrome::PageSection) -> Option<Value> {
        use chrome::PageSection as S;
        let mut value = section_json(section)?;
        match section {
            S::Agent { buttons, .. } => {
                let (models, picks): (Vec<&PhoneButton>, Vec<&PhoneButton>) = (self.added(i))
                    .partition(|b| {
                        matches!(
                            b.outcome,
                            PanelOutcome::PickModel(_) | PanelOutcome::PickEffort(_)
                        )
                    });
                let (models, efforts): (Vec<&PhoneButton>, Vec<&PhoneButton>) = (models
                    .into_iter())
                .partition(|b| matches!(b.outcome, PanelOutcome::PickModel(_)));
                value["buttons"] = self.at(buttons).into();
                value["picks"] = picks
                    .into_iter()
                    .map(PhoneButton::json)
                    .collect::<Vec<_>>()
                    .into();
                value["model"] = models.first().map(|b| b.json()).into();
                value["effort"] = efforts.first().map(|b| b.json()).into();
                let pane = self.panes.iter().find(|(at, _)| *at == i);
                value["pane"] = pane.map(|(_, pane)| pane.as_str()).into();
            }
            S::File { buttons, .. } | S::Milestones { buttons, .. } => {
                value["buttons"] = self.at(buttons).into();
            }
            S::Finding(c) => {
                value["buttons"] = self.at(&c.buttons).into();
                value["commentButtons"] = self.at(&c.comment_buttons).into();
            }
            S::Round(r) => value["buttons"] = self.at(&r.buttons).into(),
            S::MilestoneMode { .. } => {
                value["buttons"] = self
                    .added(i)
                    .map(PhoneButton::json)
                    .collect::<Vec<_>>()
                    .into();
            }
            _ => {}
        }
        Some(value)
    }
}

/// A stage's mark as the phone's styles name it: `done`, `current`,
/// `waiting`.
fn mark_word(mark: NodeMark) -> String {
    format!("{mark:?}").to_lowercase()
}

/// A page's line as the phone shows it: its words and their tone.
fn check_json(line: &chrome::CheckLine) -> Value {
    let tone = match line.tone {
        chrome::CheckTone::Blocker => "blocker",
        chrome::CheckTone::Ready => "ready",
        chrome::CheckTone::Note => "note",
        chrome::CheckTone::Failed => "failed",
    };
    json!({ "text": line.text, "tone": tone })
}

/// A dot as the phone's styles name it: `working`, `done`, `failed`.
fn dot_word(dot: chrome::Dot) -> String {
    format!("{dot:?}").to_lowercase()
}

/// A page's section as the phone shows it: what it says, not its buttons
/// or where it goes. None for a row of buttons alone.
fn section_json(section: &chrome::PageSection) -> Option<Value> {
    use chrome::PageSection as S;
    let checks = |lines: &[chrome::CheckLine]| lines.iter().map(check_json).collect::<Vec<_>>();
    Some(match section {
        S::Agent {
            name,
            dot,
            status,
            tail,
            waits,
            ..
        } => json!({
            "kind": "agent",
            "name": name,
            "dot": dot_word(*dot),
            "status": status,
            "waits": waits,
            "tail": tail,
        }),
        S::File { name, state, .. } => {
            json!({ "kind": "file", "name": name, "state": check_json(state) })
        }
        S::Finding(c) => json!({
            "kind": "finding",
            "tag": c.tag.word(),
            "dot": c.tag.dot().map(dot_word),
            "title": c.title,
            "state": c.state,
            "clock": c.clock,
            "place": c.place,
            "body": c.body,
            "preview": c.preview,
            "fix": c.fix,
            "note": c.note,
            "comment": c.comment,
            "steps": c.sheet.as_ref().map(|s| &s.steps),
            "made": c.made,
            "faded": c.faded,
        }),
        S::Round(r) => json!({
            "kind": "round",
            "label": r.label,
            "dot": dot_word(r.dot),
            "state": check_json(&r.state),
            "meta": r.meta,
            "askedCaption": r.asked_caption,
            "asked": (r.asked.iter())
                .map(|a| json!({ "id": a.id, "title": a.title, "note": a.note, "now": a.now.as_ref().map(check_json) }))
                .collect::<Vec<_>>(),
            "fixes": r.fixes,
            "running": r.running,
            "changed": r.changed,
        }),
        // Folded away on the desktop too, until its row shows it.
        S::Toolbar { .. } | S::Folded(_) => return None,
        S::Lines { label, lines } => {
            json!({ "kind": "lines", "label": label, "lines": checks(lines) })
        }
        S::Doc { name, .. } => json!({ "kind": "doc", "name": name }),
        S::MilestoneMode { fresh, fixes } => {
            let (label, text) = match (fixes, fresh) {
                (false, true) => ("Agents", "a fresh agent for each milestone"),
                (false, false) => ("Agents", "one agent through all milestones"),
                (true, true) => ("Fixes", "a fresh Build agent each round"),
                (true, false) => ("Fixes", "the Build agent open, its chat kept"),
            };
            json!({ "kind": "lines", "label": label, "lines": [{ "text": text, "tone": "note" }] })
        }
        S::ShipGroup(g) => json!({
            "kind": "ship",
            "head": g.head,
            "card": g.card.as_ref().map(|c| json!({
                "dot": dot_word(c.dot),
                "state": check_json(&c.state),
                "meta": c.meta,
                "base": c.base.as_ref().map(check_json),
                "ci": c.ci.as_ref().map(check_json),
            })),
            "note": g.note,
            "steps": (g.steps.iter())
                .map(|s| json!({ "label": s.label, "detail": s.detail.as_ref().map(check_json), "ticked": s.ticked, "done": s.done, "off": s.off }))
                .collect::<Vec<_>>(),
        }),
        S::Recap(r) => json!({
            "kind": "recap",
            "summary": r.summary,
            "summaryNote": r.summary_note,
            "figures": r.figures,
            "stages": r.stages,
            "lines": checks(&r.lines),
        }),
        S::Milestones {
            label,
            state,
            done,
            total,
            items,
            running,
            ..
        } => json!({
            "kind": "milestones",
            "label": label,
            "state": state.as_ref().map(check_json),
            "done": done,
            "total": total,
            "items": items,
            "running": running,
        }),
        S::Review(r) => json!({
            "kind": "review",
            "label": r.label,
            "words": r.words,
            "decided": r.decided,
            "refused": r.refused,
            // A pill per tag: what is left of it to decide, of how many.
            "counts": (r.counts.iter().zip(&r.open))
                .filter_map(|((tag, n), open)| Some(json!([tag.word()?, n, open])))
                .collect::<Vec<_>>(),
            "total": r.total,
            "notes": checks(&r.notes),
        }),
        S::Heading(text) => json!({ "kind": "heading", "text": text }),
    })
}

/// The stage whose file waits for the user's review: the brief or a plan
/// its agent finished.
fn doc_waiting(feature: &Feature) -> Option<Stage> {
    let stage = feature.current()?;
    (feature.status == Status::Open
        && matches!(stage, Stage::Discover | Stage::Plan | Stage::PlanReview)
        && feature
            .runs
            .get(&stage)
            .is_some_and(|r| r.ready().is_some()))
    .then_some(stage)
}

/// What the phone asked to start: the repositories it named of `root`, as
/// `layout::create` takes them. A single repository is always in, a root
/// of several needs one named. A home repository is always in too, so its
/// name (a retro of a feature that touched it names it) is dropped.
fn phone_touched(root: &layout::Root, named: &[String]) -> Result<Vec<String>, String> {
    if !root.multi {
        return Ok(Vec::new());
    }
    if named.is_empty() {
        return Err("Pick a repository it changes".into());
    }
    let home = root.home.as_ref().map(|h| h.name.as_str());
    let named: Vec<String> = (named.iter())
        .filter(|n| Some(n.as_str()) != home)
        .cloned()
        .collect();
    match named
        .iter()
        .find(|n| !root.repos.iter().any(|r| &r.name == *n))
    {
        Some(name) => Err(format!("{} has no repository {name}", root.path.display())),
        None => Ok(named),
    }
}

/// Feature `slug`'s root as the new feature dialog finds it from `from`,
/// with each base origin says where the project's settings set none, and
/// the repositories the phone named of it.
pub(super) fn phone_root(
    from: &Path,
    search: &(Vec<PathBuf>, Vec<String>, Vec<(String, String)>),
    others: &[PathBuf],
    named: &[String],
) -> Result<(layout::Root, Vec<String>), String> {
    let (dirs, ignore, bases) = search;
    let mut root = layout::find_project_root(from, dirs, others, ignore, bases)?;
    for found in &mut root.repos {
        if bases.iter().any(|(name, _)| *name == found.name) {
            continue;
        }
        // Offline, what git has here stands, as in the dialog.
        let branch = match crate::git::runner::remote_default(&found.main) {
            Ok(Some(branch)) => branch,
            Ok(None) => continue,
            Err(why) => {
                tracing::warn!("asking origin for the default of {}: {why}", found.name);
                continue;
            }
        };
        if layout::branches_of(&found.main).is_ok_and(|all| all.contains(&branch)) {
            found.base = branch;
        }
    }
    let touched = phone_touched(&root, named)?;
    Ok((root, touched))
}

/// Like `phone_root`, for a linked project: the repositories it gets are
/// named, its one too, as a linked project takes only those named.
pub(super) fn link_root(
    from: &Path,
    search: &(Vec<PathBuf>, Vec<String>, Vec<(String, String)>),
    others: &[PathBuf],
    named: &[String],
) -> Result<(layout::Root, Vec<String>), String> {
    let (root, touched) = phone_root(from, search, others, named)?;
    let touched = if root.multi { touched } else { named.to_vec() };
    Ok((root, touched))
}

/// The file of `feature` waiting for the user's review: a stage's (see
/// `doc_waiting`), or the fix plan its Build agent wrote.
fn review_waiting(feature: &Feature) -> Option<DocFile> {
    if let Some(stage) = doc_waiting(feature) {
        return Some(DocFile::Stage(stage));
    }
    let round = feature.fix_round.as_ref()?;
    (feature.status == Status::Open
        && !round.fixes_stopped()
        && round.phase == FixPhase::Ready
        && round.ready.is_some())
    .then_some(DocFile::FixPlan)
}

/// The line comments on a file to review, as the phone lists them.
fn comments_json(review: &crate::git::repos::review::Review) -> Vec<Value> {
    (review.comments.iter())
        .filter(|c| c.flag.is_none())
        .map(|c| {
            let line = c.lines.first();
            json!({
                "line": line.map(|q| q.number),
                "quote": line.map(|q| q.text.trim()),
                "text": c.text,
            })
        })
        .collect()
}

/// What the phone shows of a feature being made: its start's steps and
/// the buttons it offers, pressed by their labels (see `starting_press`).
fn starting_offer(s: &starting::Starting, now: std::time::Instant) -> Value {
    json!({ "starting": s.phone_json(now) })
}

/// The act of a Starting page's button `id`, if it offers it now: a
/// Retry pressed twice would run the work twice.
pub(crate) fn starting_press(s: &starting::Starting, id: &str) -> Option<starting::Act> {
    s.acts().into_iter().find(|a| a.label() == id)
}

/// The phone's answer as a feature it asked for begins: it opens the
/// feature's page at once, which shows the start's steps until it is made.
pub(crate) fn begun(project: &str, slug: &str) -> Value {
    json!({ "slug": slug, "project": project, "starting": true })
}

/// What the phone asks a feature: its page's buttons, or a press.
#[derive(Debug, PartialEq)]
pub(crate) enum PhoneAct {
    /// Press button `id` (see `PhoneButton::id`) of the page of stage
    /// `stage` (its place in `Stage::ALL`; none: the one the desktop
    /// shows), with the text it asked for, if it asks.
    Press {
        stage: Option<usize>,
        id: String,
        text: Option<String>,
    },
    /// Send the current stage's file back to its agent, with these words.
    SendBack(String),
}

impl crate::flow::view::View {
    /// What a new feature of each of `projects` may start on: the agents
    /// Discover may run on, and the one it runs unless another is picked.
    pub(crate) fn phone_new_offer(
        &self,
        store: &crate::projects::Store,
        projects: &[String],
    ) -> Value {
        let agents: serde_json::Map<String, Value> = (projects.iter())
            .map(|id| {
                let workflow = store.project(id).map(|p| &p.workflow);
                let (names, default) = crate::features::stages::agents::new_discover_agents(
                    workflow,
                    &self.cli_agents,
                );
                (id.clone(), json!({ "agents": names, "default": default }))
            })
            .collect();
        json!({ "agents": agents })
    }

    /// The command that starts feature `title` of `project` for the phone,
    /// on the repositories it `named`: its worktrees made off the thread,
    /// then its Discover agent started on `idea` (`agent`, if picked). Its
    /// Starting page opens behind on a desktop; the phone shows the start's
    /// steps itself. Sent with no slug; it answers the slug.
    pub(crate) fn phone_make(
        &self,
        store: &crate::projects::Store,
        project: &str,
        title: &str,
        named: Vec<String>,
        idea: String,
        agent: Option<String>,
    ) -> Result<crate::flow::Act, String> {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Err("Give it a title".into());
        }
        let Some(p) = store.project(project) else {
            return Err("gerdr has no such project".into());
        };
        let Some(from) = p.workspaces.first().map(|w| w.dir.clone()) else {
            return Err(format!("Add a workspace with a folder to {} first", p.name));
        };
        let agent = agent.filter(|a| !a.trim().is_empty());
        if let Some(name) = &agent {
            let (names, _) = crate::features::stages::agents::new_discover_agents(
                Some(&p.workflow),
                &self.cli_agents,
            );
            if !names.contains(name) {
                return Err(format!("{name} can't run Discover here"));
            }
        }
        let work = starting::Work::Named {
            from,
            search: root_search(p),
            others: store.other_projects_dirs(project),
            named,
            links: Vec::new(),
        };
        Ok(crate::flow::Act::MakeFeature {
            title,
            then: starting::Then::Phone { idea, agent },
            focus: false,
            work: Box::new(work),
            was: None,
        })
    }

    /// The page of `stage` (by its place in `Stage::ALL`; none: the one the
    /// feature is at) of feature `slug`, as the phone shows it, with
    /// `client`'s own.
    fn phone_page(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        stage: Option<usize>,
        client: super::page_state::ClientPage,
    ) -> Option<PhonePage> {
        let feature = self.feature(project, slug)?;
        let panel = FeaturePanel {
            project: project.to_owned(),
            slug: slug.to_owned(),
            stage: stage.and_then(|i| Stage::ALL.get(i).copied()),
            picked_at: feature.current(),
            ..FeaturePanel::default()
        };
        let shown = panel.page_stage(feature);
        let lan = client.sandbox_lan.is_some();
        let ctx = self.row_ctx(projects, feature, client.open_comments, lan);
        let view = self.tab_view_of(projects, &panel, client, feature::now())?;
        let mut actions = self.page_buttons(projects, feature, shown, ctx);
        actions.extend(editing_actions(false));
        let workflow = projects.project(project).map(|p| &p.workflow);
        let slot = |stage, kind| {
            crate::features::stages::agents::stage_slot(
                feature,
                stage,
                workflow,
                &self.cli_agents,
                kind,
            )
        };
        // The pane of the agent a card's Show agent goes to.
        let pane_of = |buttons: &[usize]| {
            buttons.iter().find_map(|i| match &actions.get(*i)?.1 {
                PanelOutcome::ShowAgent(s) => feature.runs.get(s)?.pane.clone(),
                PanelOutcome::ShowOwnAgent(n) => (feature.own_agents.iter())
                    .find(|a| a.n == *n)?
                    .pane
                    .clone(),
                PanelOutcome::ShowResearch(id) => (feature.research.iter())
                    .find(|r| r.id == *id)?
                    .pane
                    .clone(),
                _ => None,
            })
        };
        let panes: Vec<(usize, String)> = (view.page.sections.iter().enumerate())
            .filter_map(|(i, s)| match s {
                // Build's card on a later page has no Show agent: its run's.
                chrome::PageSection::Agent {
                    buttons,
                    stage,
                    name,
                    ..
                } => {
                    let run = (feature.runs.get(stage)).filter(|r| r.agent == *name);
                    Some((i, pane_of(buttons).or_else(|| run?.pane.clone())?))
                }
                _ => None,
            })
            .collect();
        let criteria = self.features.criteria(project, slug);
        let buttons: Vec<Option<PhoneButton>> = (actions.into_iter().enumerate())
            .map(|(i, (b, outcome))| {
                let mut button = PhoneButton::new(
                    &b.label,
                    outcome,
                    b.style == ButtonStyle::Primary || view.page.primary == Some(i),
                );
                button.off = b.style == ButtonStyle::Off;
                button.why = mark_tip(&view.page, i);
                button.tone = match b.style {
                    ButtonStyle::Passed => Some("passed"),
                    ButtonStyle::Failed => Some("failed"),
                    _ => None,
                };
                // What went wrong is edited from what was written.
                if let PanelOutcome::Manual(Manual::Write(i)) = &button.outcome
                    && let Some(c) = criteria.get(*i)
                    && let Some(check) = crate::feature::manual::check(feature.manual.as_ref(), c)
                {
                    button.value.clone_from(&check.note);
                }
                // A question is accepted by answering it: the desk opens its field.
                if let PanelOutcome::OnSuggestion(id, ItemAct::Decide(_)) = &button.outcome
                    && (feature.plan_review.as_ref())
                        .and_then(|r| r.suggestion(id))
                        .is_some_and(|s| s.unanswered())
                {
                    button.asks = Some("Your answer");
                }
                (button.outcome.facts().phone != Phone::Hidden).then_some(button)
            })
            .collect();
        let mut extra = Vec::new();
        for (i, section) in view.page.sections.iter().enumerate() {
            // Build's choice is two segments to press on the desktop.
            if let chrome::PageSection::MilestoneMode { fresh, fixes } = section {
                let picks = match fixes {
                    true => [("Same agent", false), ("Fresh agent", true)],
                    false => [("One agent", false), ("Fresh each milestone", true)],
                };
                for (label, to) in picks {
                    let outcome = match fixes {
                        true => PanelOutcome::FreshFixes(to),
                        false => PanelOutcome::FreshMilestones(to),
                    };
                    let mut pick = PhoneButton::new(label, outcome, *fresh == to);
                    pick.off = *fresh == to;
                    extra.push((Some(i), pick));
                }
                continue;
            }
            let chrome::PageSection::Agent {
                stage,
                picks,
                model,
                effort,
                name,
                dot,
                ..
            } = section
            else {
                continue;
            };
            // An agent at work or done is no pick to make, but where the
            // next fixes go is.
            let next_fixes = *stage == Stage::Build
                && shown != Stage::Build
                && !shows_build_card(feature, shown, ctx);
            let ran = !name.is_empty()
                && matches!(
                    dot,
                    chrome::Dot::Working
                        | chrome::Dot::Blocked
                        | chrome::Dot::Idle
                        | chrome::Dot::Done
                );
            if ran && !next_fixes {
                continue;
            }
            for chip in picks {
                let mut pick = PhoneButton::new(
                    &chip.name,
                    PanelOutcome::PickAgent(*stage, chip.name.clone()),
                    chip.lit,
                );
                // The one it runs already is no pick to make.
                pick.off = chip.off || chip.lit;
                extra.push((Some(i), pick));
            }
            if let Some(label) = model {
                let mut pick = PhoneButton::new(label, PanelOutcome::PickModel(*stage), false);
                pick.value = (slot(*stage, PickKind::Model))
                    .and_then(|s| s.picked)
                    .unwrap_or_default();
                extra.push((Some(i), pick));
            }
            if let Some(label) = effort {
                let mut pick = PhoneButton::new(label, PanelOutcome::PickEffort(*stage), false);
                pick.value = (slot(*stage, PickKind::Effort))
                    .and_then(|s| s.picked)
                    .unwrap_or_default();
                extra.push((Some(i), pick));
            }
        }
        // The desktop approves a file in its review tab; the phone, here.
        if let Some(stage) = doc_waiting(feature).filter(|s| *s == shown) {
            let approve = PanelOutcome::ApproveDoc(stage);
            let has = |b: &Option<PhoneButton>| b.as_ref().is_some_and(|b| b.outcome == approve);
            if !buttons.iter().any(has) {
                extra.push((None, PhoneButton::new("Approve", approve, true)));
            }
        }
        Some(PhonePage {
            shown,
            view,
            buttons,
            extra,
            panes,
        })
    }

    /// What the phone may do to feature `slug`, for its page, with its
    /// rail and the page of `stage` (by its place in `Stage::ALL`), the
    /// one the feature is at when none is asked; with `client`'s own.
    pub(crate) fn phone_offer(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        stage: Option<usize>,
        client: super::page_state::ClientPage,
    ) -> Value {
        if self.feature(project, slug).is_none()
            && let Some(s) = self.starting(project, slug)
        {
            return starting_offer(s, std::time::Instant::now());
        }
        let (Some(feature), Some(page)) = (
            self.feature(project, slug),
            self.phone_page(projects, project, slug, stage, client),
        ) else {
            return json!({ "error": "gerdr has no such feature" });
        };
        let elsewhere = feature.writer.clone();
        // The file to send back, with the line comments that go with it.
        let send_back = (review_waiting(feature))
            .filter(|_| page.shown == own_page(feature) && elsewhere.is_none())
            .map(|file| {
                let review = doc_comments(project, slug, file);
                json!({
                    "name": file.name(),
                    "comments": comments_json(&review),
                    "error": Value::Null,
                })
            });
        let view = &page.view;
        let nodes: Vec<Value> = (view.rail.iter())
            .map(|n| {
                json!({
                    "label": n.label,
                    "line": n.line,
                    "mark": mark_word(n.mark),
                    "word": n.mark.word(),
                    "agent": n.agent.as_ref().map(|(_, what)| what),
                })
            })
            .collect();
        let rail = json!({
            "nodes": nodes,
            "back": view.back.as_ref().map(|b| json!({ "from": b.from, "to": b.to })),
        });
        let shown = page.shown;
        let p = &view.page;
        let sections: Vec<Value> = (p.sections.iter().enumerate())
            .filter_map(|(i, s)| page.section(i, s))
            .collect();
        let page_json = json!({
            "stage": Stage::ALL.iter().position(|s| *s == shown),
            "label": shown.label(),
            "own": shown == own_page(feature),
            "title": p.title,
            "about": p.about,
            "status": p.status.as_ref().map(check_json),
            "sections": sections,
        });
        json!({
            "buttons": page.loose(),
            "menu": page.menu(),
            "sendBack": send_back,
            "elsewhere": elsewhere,
            "rail": rail,
            "page": page_json,
        })
    }

    /// The sidebar cards of the features asked for, by `project/slug`:
    /// each stage's mark, the line, the tone, and the stage dot that is
    /// big and whether it blinks.
    pub(crate) fn phone_cards(
        &self,
        projects: &crate::projects::Store,
        features: &[(String, String)],
    ) -> Value {
        let cards: serde_json::Map<String, Value> = (features.iter())
            .filter_map(|(project, slug)| {
                let f = self.feature(project, slug)?;
                let card = self.feature_card(f, self.row_ctx(projects, f, 0, false), None);
                let tone = match card.tone {
                    chrome::CardTone::Idle => "idle",
                    chrome::CardTone::Working => "working",
                    chrome::CardTone::Waits => "waits",
                    chrome::CardTone::Failed => "failed",
                };
                let marks: Vec<String> = card.marks.iter().map(|m| mark_word(*m)).collect();
                let value = json!({
                    "line": card.line,
                    "tone": tone,
                    "marks": marks,
                    "big": card.big_dot(),
                    "running": card.running_dot().is_some(),
                });
                Some((format!("{project}/{slug}"), value))
            })
            .collect();
        json!({ "cards": cards })
    }
}

/// What a web client does for a press of the phone's (see `View::web_press`).
#[derive(Debug, PartialEq)]
pub(crate) enum WebPress {
    /// Send these commands, in turn, the next only if the one before was done.
    Acts(Vec<crate::flow::Act>),
    /// Say this, and do nothing.
    Refused(String),
    /// Only a desktop does it: what it reads or asks first is a desktop's.
    Desk,
}

impl crate::flow::view::View {
    /// The button `id` of the page of `stage` of feature `slug` (see
    /// `PhoneButton::id`), if the phone may press it now: what it does,
    /// what it asks for first, and the page it is on.
    pub(crate) fn phone_button(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        stage: Option<usize>,
        id: &str,
    ) -> Result<(PanelOutcome, Option<&'static str>, Stage), String> {
        let client = super::page_state::ClientPage::default();
        let Some(page) = self.phone_page(projects, project, slug, stage, client) else {
            return Err("gerdr has no such feature".into());
        };
        // Off with a reason, it presses all the same: gerdr says why.
        let pressable = |b: &&PhoneButton| !b.off || b.why.is_some();
        match page.all().filter(pressable).find(|b| b.id() == id) {
            Some(b) => Ok((b.outcome.clone(), b.asks, page.shown)),
            None => Err("That button isn't on its page any more".into()),
        }
    }

    /// What a web client does for `outcome` pressed on feature `slug`'s
    /// page: the commands a desktop sends for it, when it sends only those
    /// and asks nothing a desktop alone can read.
    pub(crate) fn web_press(&self, project: &str, slug: &str, outcome: &PanelOutcome) -> WebPress {
        use crate::flow::Act;
        let Some(feature) = self.feature(project, slug) else {
            return WebPress::Refused("gerdr has no such feature".into());
        };
        if let Some(act) = outcome.plain_act() {
            return WebPress::Acts(vec![act]);
        }
        let acts = match outcome {
            PanelOutcome::Tick => match feature.tick_step() {
                Some(TickStep::ReadAndTick(stage)) => vec![Act::ReadAndTick { stage }],
                Some(TickStep::Approve(stage)) => vec![Act::Approve { stage }],
                Some(TickStep::Tick) => vec![
                    Act::Tick {
                        patch: None,
                        by: "you".into(),
                    },
                    Act::Probe {
                        prs: false,
                        fetch: false,
                    },
                ],
                None => return WebPress::Refused("Nothing left to mark done".into()),
            },
            PanelOutcome::StartAgent(stage, false) => vec![Act::Start {
                stage: *stage,
                fresh: false,
            }],
            PanelOutcome::RunChecks if self.checks_busy(project, slug) => {
                let text = format!(
                    "The checks of \u{201c}{}\u{201d} run already",
                    feature.title
                );
                return WebPress::Refused(text);
            }
            PanelOutcome::RunChecks => vec![Act::RunVerify],
            PanelOutcome::SendFixes => vec![Act::FindingsGo { unplanned: false }],
            PanelOutcome::MakeFindingFixes => vec![Act::FindingsGo { unplanned: true }],
            PanelOutcome::ResendFixes => vec![Act::FixesGo {
                go: crate::features::stages::fix::Go::Again,
            }],
            PanelOutcome::MakeFixes => match self.fixes_refusal(project, slug) {
                Some(why) => return WebPress::Refused(why),
                None => vec![Act::MakeFixes],
            },
            PanelOutcome::NotYet(first) => {
                return WebPress::Refused(format!("Mark {} done first", first.label()));
            }
            PanelOutcome::ApproveDoc(stage) => {
                if let Some(why) = self.approve_refusal(project, slug, *stage) {
                    return WebPress::Refused(why);
                }
                // Comments not sent are asked about on the desk.
                let file = DocFile::Stage(*stage);
                if !doc_comments(project, slug, file).comments.is_empty() {
                    return WebPress::Desk;
                }
                vec![Act::Approve { stage: *stage }]
            }
            // shortcut: picks, a fresh agent, the findings' and criteria's
            // marks, plan review's suggestions, research, start over, the
            // sandbox's fix and Ship's fixes read or ask on the desk first:
            // they go through a desktop until W6 moves them.
            _ => return WebPress::Desk,
        };
        WebPress::Acts(acts)
    }
}

/// The line comments saved on feature `slug`'s `file` to review.
fn doc_comments(project: &str, slug: &str, file: DocFile) -> crate::git::repos::review::Review {
    let dir = crate::feature::store::dir(None, project, slug);
    crate::git::repos::review::load_file(&file.comments(&dir))
}

impl Gerdr {
    /// Do `act` to feature `slug`, for the phone. `confirm`: answer a
    /// confirm it asks so (Go, or its other button), as the phone asked the
    /// user first.
    pub(crate) fn phone_act(
        &mut self,
        project: &str,
        slug: &str,
        act: PhoneAct,
        confirm: Option<Outcome>,
    ) -> Value {
        if let Some(machine) = self.feature_writer(project, slug) {
            let why = format!("{machine} writes it: act there, or take it over on the desktop");
            return json!({ "error": why });
        }
        // Its answer would be taken for the one this asks.
        if self.ui.overlays.confirm.is_some() {
            return json!({ "error": "A dialog is open on the desktop: answer it there first" });
        }
        let (project, slug) = (project.to_owned(), slug.to_owned());
        match act {
            PhoneAct::Press { stage, id, text } => {
                if self.feature(&project, &slug).is_none()
                    && let Some(s) = self.view.starting(&project, &slug)
                {
                    let Some(act) = starting_press(s, &id) else {
                        return json!({ "error": "That button isn't on its page any more" });
                    };
                    // Stop and Discard ask on the desk: put to the phone, as
                    // other confirms are.
                    return self.phone_said(confirm, move |g| g.starting_act(&project, &slug, act));
                }
                let Some(page) = self.desk_phone_page(&project, &slug, stage) else {
                    return json!({ "error": "gerdr has no such feature" });
                };
                // Off with a reason, it presses all the same: gerdr says why.
                let pressable = |b: &&PhoneButton| !b.off || b.why.is_some();
                let Some(button) = page.all().filter(pressable).find(|b| b.id() == id).cloned()
                else {
                    return json!({ "error": "That button isn't on its page any more" });
                };
                let shown = page.shown;
                match (button.asks, text) {
                    (None, _) => self.phone_said(confirm, move |g| {
                        g.apply_feature_outcome(project, slug, button.outcome);
                    }),
                    (Some(_), Some(text))
                        if !text.trim().is_empty()
                            || matches!(
                                button.outcome,
                                PanelOutcome::PickModel(_) | PanelOutcome::PickEffort(_)
                            ) =>
                    {
                        self.phone_said(confirm, move |g| {
                            g.phone_wrote(&project, &slug, shown, button.outcome, text.trim());
                        })
                    }
                    (Some(_), _) => json!({ "error": "Write what it asks for first" }),
                }
            }
            PhoneAct::SendBack(text) => {
                let Some(file) = self.feature(&project, &slug).and_then(review_waiting) else {
                    return json!({ "error": "None of its files waits for review now" });
                };
                let review = match self.doc_comments(&project, &slug, file) {
                    Ok(review) => review,
                    Err(why) => return json!({ "error": why }),
                };
                // The line comments go after what was typed, as the desk sends them.
                let name = file.name().unwrap_or("its file");
                // shortcut: none counts as outdated (the desk checks each
                // against the file's diff); their quoted lines go with them.
                let lines = (!review.comments.is_empty())
                    .then(|| crate::git::repos::review::doc_markdown(&review, name, |_| false));
                let all: Vec<&str> = [Some(text.trim()), lines.as_deref()]
                    .into_iter()
                    .flatten()
                    .filter(|t| !t.is_empty())
                    .collect();
                if all.is_empty() {
                    return json!({ "error": "Say what should change" });
                }
                let comments = all.join("\n\n");
                let sent = crate::features::stages::doc_review::drafts_comments(&review);
                self.phone_said(confirm, move |g| {
                    g.send_back_doc(&project, &slug, file, comments, sent);
                })
            }
        }
    }

    /// The phone's page of feature `slug` as this desktop has it.
    fn desk_phone_page(
        &self,
        project: &str,
        slug: &str,
        stage: Option<usize>,
    ) -> Option<PhonePage> {
        let feature = self.feature(project, slug)?;
        let panel = FeaturePanel {
            project: project.to_owned(),
            slug: slug.to_owned(),
            ..FeaturePanel::default()
        };
        let client = self.client_page(&panel, feature);
        (self.view).phone_page(&self.projects, project, slug, stage, client)
    }

    /// Do what the field `outcome` opens on the desktop does once `text` is
    /// written in it, on page `shown` of feature `slug`.
    fn phone_wrote(
        &mut self,
        project: &str,
        slug: &str,
        shown: Stage,
        outcome: PanelOutcome,
        text: &str,
    ) {
        use PanelOutcome as O;
        match outcome {
            O::OnSuggestion(id, ItemAct::AskRefuse) => {
                self.reject_suggestion(project, slug, &id, text);
            }
            O::OnSuggestion(id, ItemAct::Comment) => {
                self.keep_suggestion_note(project, slug, &id, text, false);
            }
            O::OnSuggestion(id, ItemAct::Answer | ItemAct::Decide(_)) => {
                self.keep_suggestion_note(project, slug, &id, text, true);
            }
            O::AskDismiss(id) => {
                let why = Decision::Dismiss(text.to_owned());
                self.decide_finding(project, slug, &id, why);
                self.feature_findings_changed(project, slug);
            }
            O::CommentFinding(id) => {
                self.note_finding(project, slug, &id, text);
            }
            O::AddComment => match self.feature(project, slug).and_then(Feature::current) {
                Some(Stage::PlanReview) => {
                    self.add_suggestion(project, slug, text);
                }
                Some(Stage::ManualTest) => {
                    self.add_manual_comment(project, slug, text);
                }
                _ => self.add_finding_comment(project, slug, text),
            },
            O::Manual(Manual::Write(i)) => {
                self.apply_manual_test_on(project, slug, Manual::Fail(i, text.to_owned()));
            }
            O::PickModel(stage) => {
                let Some(slot) = self.slot_of(project, slug, stage, PickKind::Model) else {
                    return self.show_warning(format!(
                        "gerdr can't start {}'s agent on a model",
                        stage.label()
                    ));
                };
                let model = (!text.is_empty()).then(|| text.to_owned());
                self.set_stage_pick(project, slug, stage, &slot.agent, PickKind::Model, model);
            }
            O::PickEffort(stage) => {
                let Some(slot) = self.slot_of(project, slug, stage, PickKind::Effort) else {
                    return self.show_warning(format!(
                        "gerdr can't start {}'s agent on an effort",
                        stage.label()
                    ));
                };
                let model = self.slot_of(project, slug, stage, PickKind::Model);
                let model = model.as_ref().and_then(|m| m.picked.as_deref());
                let levels = crate::agents::integrations::by_command(&slot.base).efforts(model);
                let effort = text.to_lowercase();
                if !effort.is_empty() && !levels.contains(&effort.as_str()) {
                    return self.show_warning(format!(
                        "{} takes none of that: {}",
                        slot.agent,
                        levels.join(", ")
                    ));
                }
                let effort = (!effort.is_empty()).then_some(effort);
                self.set_stage_pick(project, slug, stage, &slot.agent, PickKind::Effort, effort);
            }
            other => tracing::warn!("the phone wrote for {other:?} on {}", shown.label()),
        }
    }

    /// Run `act`, and say what gerdr said while it did: its toasts, and
    /// the confirm it asked, answered `confirm` if given, else cancelled and
    /// put to the phone.
    fn phone_said(&mut self, confirm: Option<Outcome>, act: impl FnOnce(&mut Self)) -> Value {
        let last = self.ui.toasts.iter().map(|t| t.id).max().unwrap_or(0);
        let asking = self.ui.overlays.confirm.is_some();
        act(self);
        let mut asks = Value::Null;
        // One open before was the desk's own, not this act's.
        let asked = (self.ui.overlays.confirm.as_ref())
            .filter(|_| !asking)
            .map(|d| {
                let other = d.other.as_ref().map(|(label, _)| *label);
                json!({ "title": d.title, "body": d.body, "go": d.go, "other": other })
            });
        if let Some(question) = asked {
            match confirm {
                Some(outcome) => self.apply_confirm(outcome),
                None => {
                    asks = question;
                    self.apply_confirm(Outcome::Cancel);
                }
            }
        }
        let said: Vec<Value> = (self.ui.toasts.iter())
            .filter(|t| t.id > last)
            .map(|t| {
                let level = match t.level {
                    Level::Info => "info",
                    Level::Success => "success",
                    Level::Warning => "warning",
                    Level::Error => "error",
                };
                json!({ "text": t.text, "level": level })
            })
            .collect();
        json!({ "said": said, "asks": asks })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone_may(outcome: &PanelOutcome) -> bool {
        outcome.facts().phone != Phone::Hidden && outcome.facts().phone.asks().is_none()
    }

    fn phone_quick(outcome: &PanelOutcome) -> bool {
        outcome.facts().phone.quick()
    }

    fn phone_asks(outcome: &PanelOutcome) -> Option<&'static str> {
        outcome.facts().phone.asks()
    }

    #[test]
    fn a_linked_project_of_one_repository_names_it() {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("gerdr-link-root-{}-{n}", std::process::id()));
        let dir = base.join("tools");
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a"), "a").unwrap();
        git(&["add", "a"]);
        git(&["commit", "-q", "-m", "a"]);
        let dir = dir.canonicalize().unwrap();
        let search = (vec![dir.clone()], Vec::new(), Vec::new());
        let named = vec!["tools".to_owned()];
        // The home project takes its one repository unnamed ...
        let (root, home) = phone_root(&dir, &search, &[], &named).unwrap();
        assert!(!root.multi && home.is_empty());
        // ... a linked one gets it named, as only what is named comes along.
        let (root, linked) = link_root(&dir, &search, &[], &named).unwrap();
        assert_eq!(linked, named);
        assert_eq!(
            root.repos
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["tools"]
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_phone_presses_only_what_needs_no_desk() {
        assert!(phone_may(&PanelOutcome::ApproveDoc(Stage::Plan)));
        assert!(phone_may(&PanelOutcome::Continue(Stage::Build)));
        assert!(phone_may(&PanelOutcome::PlanFixes));
        assert!(!phone_may(&PanelOutcome::OpenDoc(Stage::Plan)));
        assert!(!phone_may(&PanelOutcome::ShowAgent(Stage::Build)));
        assert!(!phone_may(&PanelOutcome::Ship));
        assert!(!phone_may(&PanelOutcome::TakeOver));
        assert!(!phone_may(&PanelOutcome::Remove));
        assert!(!phone_may(&PanelOutcome::EditCommands(Default::default())));
        assert!(phone_may(&PanelOutcome::PickAgent(
            Stage::Plan,
            "Codex".into()
        )));
        assert!(phone_may(&PanelOutcome::FreshMilestones(true)));
        let accept = PanelOutcome::OnSuggestion("s1-1".into(), ItemAct::Decide(Decision::Fix));
        assert!(phone_may(&accept));
        assert!(!phone_may(&PanelOutcome::OnSuggestion(
            "s1-1".into(),
            ItemAct::OpenCode
        )));
        // Criteria are marked from the phone, at once; what went wrong is asked.
        let pass = PanelOutcome::Manual(Manual::Toggle(0));
        assert!(phone_may(&pass) && phone_quick(&pass));
        assert!(phone_may(&PanelOutcome::Manual(Manual::MarkPassed)));
        assert!(!phone_quick(&PanelOutcome::Manual(Manual::MarkPassed)));
        assert!(!phone_may(&PanelOutcome::Manual(Manual::EditComment(0))));
        assert!(phone_asks(&PanelOutcome::Manual(Manual::Write(0))).is_some());
        // Picks press at once; Start over is confirmed by gerdr alone.
        assert!(phone_quick(&PanelOutcome::PickAgent(
            Stage::Plan,
            "Codex".into()
        )));
        assert!(phone_quick(&PanelOutcome::StartOver(Stage::Build)));
        assert!(!phone_quick(&PanelOutcome::RunChecks));
    }

    #[test]
    fn a_field_the_desk_opens_is_asked_on_the_phone() {
        let reject = PanelOutcome::OnSuggestion("s1-1".into(), ItemAct::AskRefuse);
        assert!(phone_asks(&reject).is_some());
        assert!(phone_asks(&PanelOutcome::AskDismiss("r1-1".into())).is_some());
        assert!(phone_asks(&PanelOutcome::PickModel(Stage::Build)).is_some());
        assert!(phone_asks(&PanelOutcome::RunChecks).is_none());
        assert!(!phone_may(&reject));
    }

    #[test]
    fn buttons_of_one_label_are_told_apart_by_what_they_do() {
        let first = PhoneButton::new("Run again", PanelOutcome::RerunCheck(0), false);
        let second = PhoneButton::new("Run again", PanelOutcome::RerunCheck(1), false);
        assert_ne!(first.id(), second.id());
        assert_eq!(second.json()["id"], "RerunCheck(1)");
    }

    #[test]
    fn the_phone_opens_a_feature_at_once_and_sees_its_start() {
        let answer = begun("p", "dark-mode");
        assert_eq!(answer["slug"], "dark-mode");
        assert_eq!(answer["starting"], true);
        let t = std::time::Instant::now();
        let steps = [starting::Step::Worktrees];
        let mut s = starting::Starting::new("Dark mode".into(), &steps, starting::Then::Plain, t);
        let page = starting_offer(&s, t);
        assert_eq!(page["starting"]["title"], "Dark mode");
        assert_eq!(page["starting"]["steps"][0]["mark"], "running");
        assert_eq!(page["starting"]["acts"], json!(["Stop"]));
        // Only what it offers presses: Retry once it failed.
        assert_eq!(starting_press(&s, "Stop"), Some(starting::Act::Stop));
        assert_eq!(starting_press(&s, "Retry"), None);
        s.fail("no network".into());
        assert_eq!(starting_press(&s, "Retry"), Some(starting::Act::Retry));
        assert_eq!(starting_press(&s, "Stop"), None);
    }

    #[test]
    fn a_new_feature_of_several_repositories_names_those_it_changes() {
        let repo = |name: &str| layout::Found {
            name: name.into(),
            main: PathBuf::from(format!("/w/{name}")),
            base: "main".into(),
        };
        let single = layout::Root {
            path: "/w/gerdr".into(),
            multi: false,
            repos: vec![repo("gerdr")],
            home: None,
        };
        assert_eq!(phone_touched(&single, &[]), Ok(Vec::new()));
        let multi = layout::Root {
            path: "/w".into(),
            multi: true,
            repos: vec![repo("api"), repo("web")],
            home: None,
        };
        assert!(phone_touched(&multi, &[]).is_err());
        assert!(phone_touched(&multi, &["nope".into()]).is_err());
        assert_eq!(
            phone_touched(&multi, &["web".into()]),
            Ok(vec!["web".into()])
        );
        let homed = layout::Root {
            home: Some(repo("w")),
            ..multi
        };
        assert_eq!(
            phone_touched(&homed, &["w".into(), "web".into()]),
            Ok(vec!["web".into()])
        );
        assert_eq!(phone_touched(&homed, &["w".into()]), Ok(Vec::new()));
    }
}

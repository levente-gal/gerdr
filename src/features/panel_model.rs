//! What the feature panel decides on its own data, for `gerdr_panel.rs` to
//! carry out: which panel shows for the shown tab, what a key moved, the
//! step that marks the current stage done, and when an outcome takes the
//! feature over first (ADR 0009).

use super::*;

/// What making the panel the shown tab's came to (`FeatureTab::sync`).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Synced {
    /// The panel was the shown tab's already.
    Same,
    /// The shown tab is no feature's: the panel was parked.
    Left,
    /// Feature `slug` of `project` shows now; `fresh` when its panel is
    /// new, with no repositories to offer read yet.
    Shown {
        project: String,
        slug: String,
        fresh: bool,
    },
}

impl FeatureTab {
    /// Make the panel feature `shown`'s (project, slug), or none: the panel
    /// left is parked, to show as it was when its tab shows again.
    pub(crate) fn sync(&mut self, features: &Features, shown: Option<(String, String)>) -> Synced {
        let open = (self.panel.as_ref()).map(|p| (p.project.clone(), p.slug.clone()));
        if open == shown {
            return Synced::Same;
        }
        if let Some(panel) = self.panel.take() {
            self.parked
                .insert((panel.project.clone(), panel.slug.clone()), panel);
        }
        let Some((project, slug)) = shown else {
            return Synced::Left;
        };
        let key = (project.clone(), slug.clone());
        let mut panel = self.parked.remove(&key).unwrap_or(FeaturePanel {
            project: project.clone(),
            slug: slug.clone(),
            ..FeaturePanel::default()
        });
        let fresh = panel.sources.is_empty();
        // Coming to show, its review has the keys.
        panel.rail_keys = false;
        self.panel = Some(panel);
        self.shown.insert(project.clone(), slug.clone());
        self.sync_feature_page(features);
        Synced::Shown {
            project,
            slug,
            fresh,
        }
    }
}

/// Where the panel's keyboard stood before a key (`FeaturePanel::before_key`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyBefore {
    focus: TabArea,
    repo: usize,
    expanded: bool,
    stage: Option<Stage>,
    finding: usize,
}

/// What the shell does once a key moved the panel, in this order.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum KeyEffect {
    /// Scroll the repositories' column to the one with the keyboard.
    RevealRepo,
    /// Step off a criterion the search hides, `back` the way the key went.
    SettleCriteria { back: bool },
    /// Scroll the page to the card with the keyboard.
    RevealFinding,
    /// Read again what repositories can be offered: they unfolded.
    FindSources,
}

impl FeaturePanel {
    /// The repositories of `source` were found, or not: new rows may come
    /// before the selected one, and it stays selected. A source the panel
    /// doesn't look in is dropped.
    pub(crate) fn found_repos(
        &mut self,
        feature: &Feature,
        source: &Option<String>,
        found: Finding,
    ) {
        let Some(at) = self.sources.iter().position(|s| &s.project == source) else {
            return;
        };
        let entries = repo_entries(feature, &self.sources, self.expanded);
        let held = (entries.get(self.repo)).and_then(|e| entry_key(feature, &self.sources, *e));
        let pick = self.repo_pick;
        self.sources[at].finding = found;
        if let Some(key) = held {
            self.select_repo_keeping(feature, &key, pick);
        }
    }

    pub(crate) fn before_key(&self) -> KeyBefore {
        KeyBefore {
            focus: self.focus,
            repo: self.repo,
            expanded: self.expanded,
            stage: self.stage,
            finding: self.finding,
        }
    }

    /// What a key that moved the panel from `before` asks of the shell.
    /// Walking the rail, a stop at the review's page doesn't take the keys.
    /// The card is compared before the search settles it: one settled back
    /// where it was only reveals again what shows.
    pub(crate) fn after_key(&mut self, before: KeyBefore) -> Vec<KeyEffect> {
        let mut effects = Vec::new();
        let moved =
            (self.focus, self.repo, self.expanded) != (before.focus, before.repo, before.expanded);
        if self.focus == TabArea::Repos && moved {
            effects.push(KeyEffect::RevealRepo);
        }
        if self.focus == TabArea::Findings {
            effects.push(KeyEffect::SettleCriteria {
                back: self.finding < before.finding,
            });
            if self.focus != before.focus || self.finding != before.finding {
                effects.push(KeyEffect::RevealFinding);
            }
        }
        if self.expanded && !before.expanded {
            effects.push(KeyEffect::FindSources);
        }
        if self.stage != before.stage {
            self.rail_keys = true;
        }
        effects
    }
}

/// How the current stage is marked done (`Feature::tick_step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TickStep {
    /// Read what the stage made, then mark it.
    ReadAndTick(Stage),
    /// Approve its file.
    Approve(Stage),
    /// Mark it done as it is.
    Tick,
}

impl Feature {
    /// How its page's Ctrl+Enter marks the current stage done: a file
    /// approved, a stage bound to its output read first. None: all are.
    pub(crate) fn tick_step(&self) -> Option<TickStep> {
        Some(match self.current()? {
            // Done by its findings, not by a file to approve.
            Stage::AiReview => TickStep::ReadAndTick(Stage::AiReview),
            stage if needs(stage).is_some() => TickStep::Approve(stage),
            stage if stage.bound() => TickStep::ReadAndTick(stage),
            _ => TickStep::Tick,
        })
    }
}

/// Whether an outcome runs here, or takes the feature over first.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Guarded {
    Run(PanelOutcome),
    /// Take it over, then press this (none: taking over was what was asked).
    TakeFirst(Option<PanelOutcome>),
}

impl PanelOutcome {
    /// On a feature another machine writes (`elsewhere`), what changes it
    /// takes it over first; what only shows, or acts on its sandbox, runs.
    pub(crate) fn guard(self, elsewhere: bool) -> Guarded {
        if elsewhere && !self.reads_only() && !self.acts_on_sandbox() {
            return Guarded::TakeFirst((self != PanelOutcome::TakeOver).then_some(self));
        }
        Guarded::Run(self)
    }
}

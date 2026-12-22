//! What a click and a hover on the feature tab come to, decided on the
//! panel's data for `gerdr_tab.rs` to carry out (ADR 0009): the outcome a
//! click asks and what the shell does around it, whether a click is the
//! note's own, and a hover's tooltip text.

use super::*;

/// What a click needs to know that the panel doesn't hold, read by the
/// shell for the hit clicked (`Gerdr::click_facts`); the rest stay empty.
#[derive(Debug, Default)]
pub(crate) struct ClickFacts {
    /// The page's finding cards, as the last frame drew them.
    pub cards: Vec<chrome::FindingCard>,
    /// Whether each criterion's row is open.
    pub rows_open: Vec<bool>,
    /// The comments the feature's diff holds.
    pub notes: Vec<Comment>,
    /// The project's features, as the sidebar lists them.
    pub slugs: Vec<String>,
    /// The names of the agents on the clicked stage's card.
    pub chips: Vec<String>,
    /// What runs on the feature: the rail's node of each, and its job.
    pub running: Vec<(Option<usize>, Job)>,
    /// The Ship page's rows.
    pub ship: Vec<ShipRow>,
    /// What each of the page's buttons asks.
    pub actions: Vec<PanelOutcome>,
}

/// What the shell does for a click, besides its outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TabEffect {
    /// A part of the criteria's search was pressed.
    Search(chrome::SearchPart),
    /// Code review's button `i` on its line, pressed as in the popup; the
    /// click ends there.
    ReviewButton(usize),
    /// Copy code block `k`'s lines.
    Copy(usize),
    /// Press the keys of hint `i`.
    PressHint(usize),
    /// Open the header's `⋯` menu; the click ends there.
    OpenMenu,
    /// The repositories unfolded: read what they can offer.
    FindSources,
    /// The selected card shows, its page in step first.
    RevealFinding,
}

impl TabEffect {
    /// The click ends with it: no outcome, no note kept.
    pub(crate) fn ends(&self) -> bool {
        matches!(self, Self::ReviewButton(_) | Self::OpenMenu)
    }
}

impl FeaturePanel {
    /// A click on `hit` of `feature`'s tab: what it moves on the panel, the
    /// outcome it asks, and what the shell does around it.
    pub(crate) fn click(
        &mut self,
        hit: FeatureTabHit,
        feature: &Feature,
        facts: ClickFacts,
    ) -> (Option<PanelOutcome>, Vec<TabEffect>) {
        let mut effects = Vec::new();
        // A press off page search gives the keys back to the page.
        if !matches!(hit, FeatureTabHit::Search(_))
            && let Some(search) = self.search.as_mut()
        {
            search.typing = false;
        }
        let ClickFacts {
            cards,
            rows_open,
            notes,
            slugs,
            mut chips,
            running,
            ship,
            mut actions,
        } = facts;
        let stage = self.page_stage(feature);
        let outcome = match hit {
            FeatureTabHit::Tab | FeatureTabHit::Column(_) | FeatureTabHit::AgentPickOff(..) => None,
            // Build's page has the milestones' choice, a fix page the fixes'.
            FeatureTabHit::MilestoneMode(i) => Some(match stage == Stage::Build {
                true => PanelOutcome::FreshMilestones(i == 1),
                false => PanelOutcome::FreshFixes(i == 1),
            }),
            FeatureTabHit::Shot(i, n) => Some(PanelOutcome::ShowShot(i, n)),
            FeatureTabHit::ShotDelete(i, n) => Some(PanelOutcome::DeleteShot(i, n)),
            FeatureTabHit::Fold(i) => match cards.get(i) {
                Some(card) if card.sheet.is_none() => {
                    Some(PanelOutcome::FoldCard(i, card.collapsed))
                }
                _ => (rows_open.get(i)).map(|open| PanelOutcome::FoldCriterion(i, !open)),
            },
            FeatureTabHit::Search(part) => {
                effects.push(TabEffect::Search(part));
                None
            }
            FeatureTabHit::ReviewButton(i) => {
                effects.push(TabEffect::ReviewButton(i));
                None
            }
            FeatureTabHit::ReviewView(i) => Some(PanelOutcome::ReviewView(match i {
                0 => chrome::ReviewView::Code,
                _ => chrome::ReviewView::Fixes,
            })),
            // A row of the Ship page takes the keyboard too.
            FeatureTabHit::ShipRoute(row, _) | FeatureTabHit::ShipRow(row) if row < ship.len() => {
                self.focus = TabArea::Findings;
                self.finding = row;
                match (&ship[row], hit) {
                    (ShipRow::Route { repo, .. }, FeatureTabHit::ShipRoute(_, segment)) => {
                        (Route::ALL.get(segment)).map(|r| PanelOutcome::ShipRoute(repo.clone(), *r))
                    }
                    (ShipRow::Route { .. }, _) | (_, FeatureTabHit::ShipRoute(..)) => None,
                    (at, _) => Some(at.outcome()),
                }
            }
            FeatureTabHit::ShipRoute(..) | FeatureTabHit::ShipRow(_) => None,
            FeatureTabHit::CopyCode(k) => {
                effects.push(TabEffect::Copy(k));
                None
            }
            // A summary's pill: its tag's first card takes the keys, in view.
            FeatureTabHit::Jump(tag) => {
                let cards = review_cards(feature, stage, &notes);
                if let Some(i) = cards.iter().position(|c| card_tag(*c) == tag) {
                    self.focus = TabArea::Findings;
                    self.finding = i;
                }
                effects.push(TabEffect::RevealFinding);
                None
            }
            FeatureTabHit::Finding(i) => {
                // An earlier review's card is a record: no keys to give it.
                let has_records = matches!(stage, Stage::AiReview | Stage::CodeReview);
                if !has_records || i < review_cards(feature, stage, &notes).len() {
                    self.focus = TabArea::Findings;
                    self.finding = i;
                }
                None
            }
            FeatureTabHit::AgentPick(stage, i) => (!self.keys && i < chips.len())
                .then(|| PanelOutcome::PickAgent(stage, chips.swap_remove(i))),
            FeatureTabHit::AgentModel(stage) => {
                (!self.keys).then_some(PanelOutcome::PickModel(stage))
            }
            FeatureTabHit::AgentEffort(stage) => {
                (!self.keys).then_some(PanelOutcome::PickEffort(stage))
            }
            FeatureTabHit::Hint(i) => {
                effects.push(TabEffect::PressHint(i));
                None
            }
            FeatureTabHit::Prev | FeatureTabHit::Next => {
                switch(&slugs, &feature.slug, hit == FeatureTabHit::Prev).map(PanelOutcome::Show)
            }
            FeatureTabHit::Node(i) => {
                if let Some(stage) = Stage::ALL.get(i) {
                    self.show_stage(feature, *stage);
                }
                None
            }
            FeatureTabHit::ToggleRepos => {
                self.toggle_repos();
                if self.expanded {
                    effects.push(TabEffect::FindSources);
                }
                None
            }
            // Work running goes to its stage's page.
            FeatureTabHit::Running(i) => {
                let stage = (running.get(i)).and_then(|(node, _)| Stage::ALL.get((*node)?));
                if let Some(stage) = stage {
                    self.show_stage(feature, *stage);
                }
                None
            }
            FeatureTabHit::RunningButton(i, b) => running.get(i).and_then(|(_, job)| {
                let mut buttons = running_buttons(*job);
                (b < buttons.len()).then(|| buttons.swap_remove(b).1)
            }),
            // A chip unfolds the rows, on its own.
            FeatureTabHit::Repo(i) => {
                if !self.expanded {
                    self.toggle_repos();
                    effects.push(TabEffect::FindSources);
                }
                self.select_row(i);
                None
            }
            FeatureTabHit::MoreRepos(i) => {
                self.select_row(i);
                None
            }
            // Its row takes the keyboard too.
            FeatureTabHit::RepoButton(i, b) => {
                self.select_row(i);
                self.repo_pick = Some(b);
                let entries = repo_entries(feature, &self.sources, self.expanded);
                entries.get(i).and_then(|entry| {
                    let mut buttons = entry_buttons(feature, &self.sources, *entry);
                    (b < buttons.len()).then(|| buttons.swap_remove(b).1)
                })
            }
            FeatureTabHit::RepoRemove(i) => {
                self.select_row(i);
                let entries = repo_entries(feature, &self.sources, self.expanded);
                match entries.get(i) {
                    Some(RepoEntry::Held(i)) => {
                        (feature.repos.get(*i)).map(|r| PanelOutcome::RemoveRepo(r.key()))
                    }
                    Some(RepoEntry::Context(i)) => {
                        (feature.context.get(*i)).map(|c| PanelOutcome::DropContext(c.key()))
                    }
                    _ => None,
                }
            }
            FeatureTabHit::PageButton(i) => {
                // A button on a card selects that card first: the keys and
                // the footer then aim at what was pressed.
                let card = (cards.iter())
                    .position(|c| c.buttons.contains(&i) || c.comment_buttons.contains(&i));
                if let Some(at) = card {
                    self.focus = TabArea::Findings;
                    self.finding = at;
                }
                (!self.keys && i < actions.len()).then(|| actions.swap_remove(i))
            }
            FeatureTabHit::Button(_) => {
                effects.push(TabEffect::OpenMenu);
                None
            }
        };
        (outcome, effects)
    }

    /// `stage`'s page shows, the rail having the keyboard.
    pub(crate) fn show_stage(&mut self, feature: &Feature, stage: Stage) {
        self.focus = TabArea::Stages;
        self.keys = false;
        self.pick(feature, stage);
    }

    /// The tooltip over `hit` of `feature`'s tab, drawn as `view`: `rows`
    /// are its criteria's rows, read for a screenshot's or a fold's, and
    /// `ship` what Ship's page button there does and its key.
    pub(crate) fn tip(
        &self,
        hit: FeatureTabHit,
        feature: &Feature,
        view: &chrome::FeatureTabView,
        rows: &[Row],
        ship: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        let page = self.page_stage(feature);
        let text = match hit {
            FeatureTabHit::Node(i) => {
                let stage = Stage::ALL.get(i)?;
                match feature.marks.get(stage) {
                    Some(mark) => mark_detail(mark, feature::now()),
                    None => stage.about().to_owned(),
                }
            }
            // An icon alone: what it opens.
            FeatureTabHit::Button(_) => chrome::MORE_ACTIONS.to_owned(),
            FeatureTabHit::Jump(tag) => {
                let w = words(page.facts().items);
                match tag.word()? {
                    "yours" => format!("Go to your first {}", w.item),
                    word => format!("Go to the first {word} {}", w.item),
                }
            }
            FeatureTabHit::ShotDelete(..) => "Delete this screenshot".to_owned(),
            FeatureTabHit::Shot(i, n) => {
                let shot = rows.get(i)?.shots.get(n)?;
                match crate::features::stages::shot_images::size(shot) {
                    None => "This screenshot's file is gone",
                    Some(_) => "Show it full screen (Alt+I: its first)",
                }
                .to_owned()
            }
            FeatureTabHit::Fold(i) => match rows.get(i)?.open {
                true => "Fold it to its line (Left)",
                false => "Open it to its steps (Right)",
            }
            .to_owned(),
            FeatureTabHit::Search(part) => match part {
                chrome::SearchPart::Close => "Close the search (Esc)",
                chrome::SearchPart::Field => return None,
                chrome::SearchPart::Prev => "Previous match (Shift+Enter, Shift+N)",
                chrome::SearchPart::Next => "Next match (Enter, n)",
                chrome::SearchPart::Open => "Search the page (/ or Ctrl+F)",
            }
            .to_owned(),
            // The fold buttons over the criteria: what they fold, and the key.
            FeatureTabHit::PageButton(i) => fold_tip(&view.page, i)
                .or_else(|| mark_tip(&view.page, i))
                .or_else(ship)
                .or_else(|| pull_tip(feature, page, &view.page, i))?,
            FeatureTabHit::ToggleRepos => match view.expanded {
                true => "Hide the repositories (Ctrl+Shift+L)",
                false => "Show all repositories (Ctrl+Shift+L)",
            }
            .to_owned(),
            // What joining or leaving makes of the repository.
            FeatureTabHit::RepoButton(i, b) => {
                let entries = repo_entries(feature, &self.sources, self.expanded);
                let buttons = entry_buttons(feature, &self.sources, *entries.get(i)?);
                repo_button_tip(feature, &buttons.get(b)?.1)?
            }
            // Logos alone: their names.
            FeatureTabHit::AgentPick(stage, i) | FeatureTabHit::AgentPickOff(stage, i) => {
                let chip = view.agent_chip(stage, i)?;
                match chip.off {
                    true => format!("{} built the code, so it can't review it", chip.name),
                    false => chip.name.clone(),
                }
            }
            // Its key acts on this card, or on it from the findings.
            FeatureTabHit::AgentModel(stage) | FeatureTabHit::AgentEffort(stage) => {
                let model = matches!(hit, FeatureTabHit::AgentModel(_));
                let chord = if model { MODEL_KEY } else { EFFORT_KEY };
                let keyed = |findings| keys::keyed_stage(feature, page, findings) == Some(stage);
                let key = match (keyed(false), keyed(true)) {
                    (true, _) => format!(" ({chord})"),
                    (false, true) => format!(" ({chord} from the findings)"),
                    _ => String::new(),
                };
                let whose = match stage == Stage::Build && page != Stage::Build {
                    true => "the next fixes start on",
                    false => "its next start uses",
                };
                match model {
                    true => format!(
                        "The model {whose}; an agent already open keeps its own{key}"
                    ),
                    false => format!(
                        "The effort {whose}, for that session only; an agent already open keeps its own{key}"
                    ),
                }
            }
            FeatureTabHit::ReviewView(i) => match i {
                0 => "The code and its comments (Alt+1)",
                _ => "The fixes the comments asked for, and their plan (Alt+2)",
            }
            .to_owned(),
            // What holds it up, else what it does and its key.
            FeatureTabHit::ReviewButton(i) => {
                let b = view.review_switch.as_ref()?.buttons.get(i)?;
                match (&b.disabled, b.key.is_empty()) {
                    (Some(why), _) => why.clone(),
                    (None, true) => b.label.clone(),
                    (None, false) => format!("{} ({})", b.label, b.key),
                }
            }
            FeatureTabHit::MilestoneMode(i) => match (page == Stage::Build, i) {
                (true, 0) => "One agent keeps its chat through all milestones",
                (true, _) => "A fresh agent builds each milestone, reading the build log and plan",
                (false, 0) => {
                    "One agent makes every fix group: the Build agent open, its chat kept; a fresh one if its tab is closed or another agent is picked"
                }
                (false, _) => {
                    "A fresh Build agent makes each fix group; asked first when the one there is small enough to keep"
                }
            }
            .to_owned(),
            FeatureTabHit::ShipRoute(_, segment) => match segment {
                0 => "Through origin, for a review",
                1 => "Into the base where it is checked out; nothing leaves it unless ticked",
                _ => "It stays as it is",
            }
            .to_owned(),
            FeatureTabHit::Prev => "Previous feature (Ctrl+PgUp)".to_owned(),
            FeatureTabHit::Next => "Next feature (Ctrl+PgDn)".to_owned(),
            _ => return None,
        };
        Some(text)
    }
}

/// Whether a click asking `outcome` is on the card of the note being
/// written, `note`: it goes on writing it.
pub(crate) fn note_owns(outcome: &PanelOutcome, note: &CardNote) -> bool {
    use crate::features::stages::manual_test::Outcome;
    match (outcome, note) {
        (PanelOutcome::Manual(Outcome::Write(i)), CardNote::Criterion(at)) => i == at,
        (
            PanelOutcome::CommentFinding(id),
            CardNote::Item {
                of: ItemOf::Finding,
                id: at,
                ..
            },
        ) => id == at,
        (
            PanelOutcome::OnSuggestion(id, ItemAct::Comment | ItemAct::Answer),
            CardNote::Item {
                of: ItemOf::Suggestion,
                id: at,
                ..
            },
        ) => id == at,
        _ => false,
    }
}

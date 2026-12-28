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
use crate::flow::acted;
use crate::{
    features::stages::doc_review::DocFile, features::stages::manual_test::Outcome as Manual,
    features::stages::review_cards::ItemAct,
};

/// A button as the phone has it: what it says and does, how it stands, and
/// what it asks first, if anything, with the text to start from.
#[derive(Clone, Debug)]
pub(crate) struct PhoneButton {
    pub(crate) label: String,
    outcome: PanelOutcome,
    pub(crate) primary: bool,
    pub(crate) off: bool,
    /// Why it is off, as its desktop tooltip says: pressed all the same,
    /// gerdr says what is left (Mark passed).
    pub(crate) why: Option<String>,
    /// How a pair's chosen one shows: `passed`, `failed`.
    pub(crate) tone: Option<&'static str>,
    pub(crate) asks: Option<&'static str>,
    pub(crate) value: String,
    /// The feature tab's key pressing it now, as its table writes it.
    pub(crate) key: Option<&'static str>,
    /// One of a choice drawn as segments on the desktop (Same or Fresh
    /// agent): the one taken is primary and off.
    pub(crate) pick: bool,
}

impl PhoneButton {
    pub(crate) fn new(label: &str, outcome: PanelOutcome, primary: bool) -> Self {
        Self {
            label: label.to_owned(),
            asks: outcome.facts().phone.asks(),
            outcome,
            primary,
            off: false,
            why: None,
            tone: None,
            value: String::new(),
            key: None,
            pick: false,
        }
    }

    /// Button `b` of Code review's page as a browser presses it, the feature
    /// at `stage` with `comments` of the user's: none for one that is a link
    /// there, or the desktop's alone.
    pub(crate) fn of_diff(
        b: &crate::features::stages::code_review_flow::DiffButton,
        stage: Option<Stage>,
        comments: usize,
    ) -> Option<Self> {
        use crate::features::stages::code_review::{key_of, outcome_of, stands_out};
        let next = b.refusal.is_none() && stands_out(b.button, comments);
        Some(Self {
            off: b.refusal.is_some(),
            why: b.refusal.clone(),
            key: Some(key_of(b.button, stage == Some(Stage::CodeReview))),
            ..Self::new(&b.label, outcome_of(b.button, stage)?, next)
        })
    }

    /// What pressing it does.
    pub(crate) fn outcome(&self) -> &PanelOutcome {
        &self.outcome
    }

    /// How the phone names it, to press it: what it does, so two of one
    /// label ("Run again" on each check) are told apart.
    pub(crate) fn id(&self) -> String {
        format!("{:?}", self.outcome)
    }
}

/// A stage's page as a browser draws it: the desktop's, its rail, the
/// buttons a browser may press where they go, and what it adds.
pub(crate) struct WebPage {
    /// The stage shown, by its place in `Stage::ALL`.
    pub(crate) stage: usize,
    pub(crate) label: &'static str,
    /// It is the page of the stage the feature is at.
    pub(crate) own: bool,
    pub(crate) about: String,
    pub(crate) status: Option<chrome::CheckLine>,
    pub(crate) sections: Vec<WebSection>,
    pub(crate) sandbox: Option<WebSandbox>,
    /// The page's buttons no section or the menu holds, under its agents:
    /// Approve first.
    pub(crate) buttons: Vec<PhoneButton>,
    /// Its rare buttons, in its `⋯` menu.
    pub(crate) menu: Vec<PhoneButton>,
    pub(crate) send_back: Option<SendBack>,
    /// The machine that writes the feature, when not this one: act there.
    pub(crate) elsewhere: Option<String>,
    pub(crate) rail: Vec<chrome::RailNode>,
    pub(crate) back: Option<chrome::RailBack>,
    /// Code review's page opens its code, once there is some.
    pub(crate) review_code: bool,
    /// The stage's other files, under Latest files (the web reads them).
    pub(crate) files: Vec<WebDoc>,
    /// What the feature asks of the user wherever its page is opened: who
    /// makes its fix round's next fix group.
    pub(crate) asks: Option<WebAsk>,
}

/// A question a feature's page asks as it opens, until it is answered:
/// closed, it asks again the next time the page is opened.
pub(crate) struct WebAsk {
    /// Tells this question from an earlier one: one closed stays closed.
    pub(crate) key: String,
    pub(crate) title: String,
    pub(crate) body: String,
    /// The answers, the first the one to go.
    pub(crate) buttons: Vec<PhoneButton>,
    /// Unanswered, who goes on and at what unix seconds: "A fresh agent".
    pub(crate) wait: Option<(u64, String)>,
    /// What closing it (Later, Escape) presses too: the ask waits for the
    /// user then, never going on alone.
    pub(crate) hold: Option<PhoneButton>,
}

/// A section of a stage's page as a browser draws it: the desktop's, with
/// the buttons it holds and what the web adds to it.
pub(crate) struct WebSection {
    pub(crate) section: chrome::PageSection,
    pub(crate) buttons: Vec<PhoneButton>,
    /// A finding's buttons on its comment.
    pub(crate) comment_buttons: Vec<PhoneButton>,
    /// An agent card's agents to pick, Ship's ways.
    pub(crate) picks: Vec<PhoneButton>,
    pub(crate) model: Option<PhoneButton>,
    pub(crate) effort: Option<PhoneButton>,
    /// The pane of an agent card's agent, where the web can show it.
    pub(crate) pane: Option<String>,
    /// A research card's why, and its answer, to read on its own page.
    pub(crate) why: Option<String>,
    pub(crate) answer: Option<String>,
    /// A review item's card: its id, and what it shows past the desktop's.
    pub(crate) item: Option<(String, ItemDetail)>,
    /// Ship's steps, each by its place: what pressing its tick box does,
    /// where it has one, and its button.
    pub(crate) steps: Vec<(Option<String>, Option<PhoneButton>)>,
    /// A doc section's file, read (the web reads it).
    pub(crate) doc: Option<WebDoc>,
}

impl WebSection {
    pub(crate) fn of(section: chrome::PageSection) -> Self {
        Self {
            section,
            buttons: Vec::new(),
            comment_buttons: Vec::new(),
            picks: Vec::new(),
            model: None,
            effort: None,
            pane: None,
            why: None,
            answer: None,
            item: None,
            steps: Vec::new(),
            doc: None,
        }
    }

    /// Whether it is a doc section, by the name of its file.
    pub(crate) fn doc_name(&self) -> Option<&str> {
        match &self.section {
            chrome::PageSection::Doc { name, .. } => Some(name),
            _ => None,
        }
    }
}

/// A file of a feature's folder as a page shows it.
#[derive(Clone, Debug, Default)]
pub(crate) struct WebDoc {
    pub(crate) name: String,
    /// Its HTML, or why it couldn't be read; none for a file only named,
    /// to open.
    pub(crate) read: Option<Result<String, String>>,
    /// Its line comments, while it waits for review.
    pub(crate) review: Option<DocReview>,
    /// It shows open: the fix plan, while it waits.
    pub(crate) open: bool,
}

/// What a browser's card of a review item shows past the desktop card's
/// words (`item_detail`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ItemDetail {
    /// The review round that raised it last.
    pub(crate) round: u32,
    pub(crate) evidence: Vec<WebEvidence>,
    /// The plan line a suggestion quotes.
    pub(crate) plan_quote: Option<String>,
}

/// A quote a suggestion gives as its evidence.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WebEvidence {
    /// "api/src/cache.rs:40".
    pub(crate) at: String,
    pub(crate) found: Option<bool>,
    /// The quote, coloured as code of its file.
    pub(crate) html: String,
}

/// A stage's file to send back, with the line comments that go with it.
pub(crate) struct SendBack {
    pub(crate) name: Option<&'static str>,
    pub(crate) comments: Vec<SentComment>,
}

/// A line comment as Send back lists it.
pub(crate) struct SentComment {
    pub(crate) line: Option<usize>,
    pub(crate) quote: Option<String>,
    pub(crate) text: String,
}

/// What the web shows of a feature's sandbox on a page (`web_sandbox`).
pub(crate) struct WebSandbox {
    /// Its app's pages here, by name, each a `localhost` address.
    pub(crate) pages: Vec<(String, String)>,
    /// Its failed step's log shows.
    pub(crate) log: bool,
}

/// The line comments on a file waiting for review, for a browser
/// (`View::web_doc_review`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DocReview {
    pub(crate) comments: Vec<LineComment>,
    /// How many are the user's own.
    pub(crate) own: usize,
    /// What Clear review asks first.
    pub(crate) clear_ask: String,
}

/// A line comment on a file, by its place in those saved (`at`) and the
/// lines it is on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LineComment {
    pub(crate) at: usize,
    pub(crate) first: Option<usize>,
    pub(crate) last: Option<usize>,
    /// The blocks it goes under, innermost first: its own line's.
    pub(crate) under: Vec<String>,
    pub(crate) quote: Option<String>,
    pub(crate) text: String,
}

/// The words of a browser's review of a file, as the desktop's comment
/// buttons and review tab say them.
pub(crate) mod review_words {
    pub(crate) const ADD: &str = "Comment";
    pub(crate) const EDIT: &str = "Edit comment";
    pub(crate) const DELETE: &str = "Delete";
    pub(crate) const FIELD: &str = "Your comment";
    pub(crate) const DELETE_ASK: &str = "Delete this comment?";
    pub(crate) const APPROVE: &str = "Approve";
    pub(crate) const SEND_BACK: &str = "Send back";
    pub(crate) const SEND_BACK_FIELD: &str = "What should change";
    pub(crate) const FILE: &str = "Comment on file";
    pub(crate) const CLEAR: &str = "Clear review";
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
    /// The Ship page's rows, by their place (`ShipStepRow::row`).
    ship_rows: Vec<ShipRow>,
}

impl PhonePage {
    fn at(&self, indices: &[usize]) -> Vec<PhoneButton> {
        (indices.iter())
            .filter_map(|i| self.buttons.get(*i)?.clone())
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
    fn menu(&self) -> Vec<PhoneButton> {
        self.at(&self.view.page.menu)
    }

    /// The page's buttons no section or the menu holds, for the row under
    /// its agents: Approve first.
    fn loose(&self) -> Vec<PhoneButton> {
        use chrome::PageSection as S;
        let mut held = Vec::new();
        for section in &self.view.page.sections {
            match section {
                S::Agent { buttons, .. }
                | S::File { buttons, .. }
                | S::Milestones { buttons, .. } => held.extend(buttons),
                S::Finding(c) => held.extend(c.buttons.iter().chain(&c.comment_buttons)),
                S::Round(r) => held.extend(&r.buttons),
                S::ShipGroup(g) => held.extend(g.buttons()),
                _ => {}
            }
        }
        held.extend(&self.view.page.menu);
        let approve = (self.extra.iter())
            .filter(|(at, _)| at.is_none())
            .map(|(_, b)| b);
        let rest = (self.buttons.iter().enumerate())
            .filter(|(i, _)| !held.contains(i))
            .filter_map(|(_, b)| b.as_ref());
        approve.chain(rest).cloned().collect()
    }

    /// Section `i` as the phone shows it, with its buttons. None for a row
    /// of buttons alone, or one folded away on the desktop too, until its
    /// row shows it.
    fn section(&self, i: usize, section: &chrome::PageSection) -> Option<WebSection> {
        use chrome::PageSection as S;
        if matches!(section, S::Toolbar { .. } | S::Folded(_)) {
            return None;
        }
        let mut web = WebSection::of(section.clone());
        match section {
            S::Agent { buttons, .. } => {
                // Stopping research acts on its agent, as the card's own do.
                let stops = |b: &&PhoneButton| matches!(b.outcome, PanelOutcome::StopResearch(_));
                web.buttons = self.at(buttons);
                web.buttons.extend(self.added(i).filter(stops).cloned());
                let pick = |b: &&PhoneButton| !stops(b);
                let is = |b: &PhoneButton, model: bool| match model {
                    true => matches!(b.outcome, PanelOutcome::PickModel(_)),
                    false => matches!(b.outcome, PanelOutcome::PickEffort(_)),
                };
                web.picks = (self.added(i).filter(pick))
                    .filter(|b| !is(b, true) && !is(b, false))
                    .cloned()
                    .collect();
                web.model = self.added(i).filter(pick).find(|b| is(b, true)).cloned();
                web.effort = self.added(i).filter(pick).find(|b| is(b, false)).cloned();
                let pane = self.panes.iter().find(|(at, _)| *at == i);
                web.pane = pane.map(|(_, pane)| pane.clone());
            }
            S::File { buttons, .. } | S::Milestones { buttons, .. } => {
                web.buttons = self.at(buttons);
            }
            S::Finding(c) => {
                web.buttons = self.at(&c.buttons);
                web.comment_buttons = self.at(&c.comment_buttons);
            }
            // Each tick box and the way presses as its row does on the desktop.
            S::ShipGroup(g) => {
                let id =
                    |row: usize| (self.ship_rows.get(row)).map(|r| format!("{:?}", r.outcome()));
                web.steps = (g.steps.iter())
                    .map(|step| {
                        let id = (!step.done && !step.bare).then(|| id(step.row)).flatten();
                        (id, (step.button).and_then(|b| self.at(&[b]).pop()))
                    })
                    .collect();
                let routes = |b: &&PhoneButton| matches!(b.outcome, PanelOutcome::ShipRoute(..));
                web.picks = self.added(i).filter(routes).cloned().collect();
                let card = g.card.as_ref().map_or(&[][..], |c| c.buttons.as_slice());
                web.buttons = self.at(card);
            }
            S::Round(r) => web.buttons = self.at(&r.buttons),
            S::MilestoneMode { .. } => web.buttons = self.added(i).cloned().collect(),
            _ => {}
        }
        Some(web)
    }
}

/// A stage's mark as the phone's styles name it: `done`, `current`,
/// `waiting`.
pub(crate) fn mark_word(mark: NodeMark) -> String {
    format!("{mark:?}").to_lowercase()
}

/// A line's tone as the browser's styles name it: `t-ready`.
pub(crate) fn tone_word(tone: chrome::CheckTone) -> &'static str {
    match tone {
        chrome::CheckTone::Blocker => "blocker",
        chrome::CheckTone::Ready => "ready",
        chrome::CheckTone::Note => "note",
        chrome::CheckTone::Failed => "failed",
    }
}

/// A dot as the phone's styles name it: `working`, `done`, `failed`.
pub(crate) fn dot_word(dot: chrome::Dot) -> String {
    format!("{dot:?}").to_lowercase()
}

/// A card's stripe as the browser's styles name it: `to-fix`, `sent`.
pub(crate) fn stripe_word(stripe: chrome::CardStripe) -> &'static str {
    match stripe {
        chrome::CardStripe::ToDecide => "to-decide",
        chrome::CardStripe::ToFix => "to-fix",
        chrome::CardStripe::Sent => "sent",
        chrome::CardStripe::Dismissed => "dismissed",
    }
}

/// What a browser's card of review item `id` shows past the desktop card's
/// words: the review round that raised it last, and a suggestion's
/// evidence, each quote coloured as code of its file from its line, with
/// the plan line it quotes. None for a card of no item (a check, a
/// criterion).
fn item_detail(feature: &Feature, id: &str) -> Option<ItemDetail> {
    let found = (feature.review.as_ref()).and_then(|r| r.findings.iter().find(|f| f.id == id));
    if let Some(f) = found {
        return Some(ItemDetail {
            round: f.run,
            evidence: Vec::new(),
            plan_quote: None,
        });
    }
    let s = feature.plan_review.as_ref()?.suggestion(id)?;
    let evidence = (s.evidence.iter())
        .map(|e| WebEvidence {
            at: match e.repo.is_empty() {
                true => format!("{}:{}", e.file, e.line),
                false => format!("{}/{}:{}", e.repo, e.file, e.line),
            },
            found: e.found,
            html: crate::text::markdown_html::code_html(&e.file, &e.quote, e.line),
        })
        .collect();
    Some(ItemDetail {
        round: s.run,
        evidence,
        plan_quote: (!s.plan_quote.is_empty()).then(|| s.plan_quote.clone()),
    })
}

/// The file of `feature` named `name` that takes line comments now: the one
/// waiting for the user's review (`review_waiting`), as before Approve or
/// Send back; none while another machine writes it.
fn commented_file(feature: &Feature, name: &str) -> Option<DocFile> {
    (review_waiting(feature))
        .filter(|f| f.name() == Some(name))
        .filter(|_| feature.writer.is_none())
}

impl crate::flow::view::View {
    /// Why the web can't act on feature `slug` of `project`: another
    /// machine writes it.
    pub(crate) fn writer_refusal(&self, project: &str, slug: &str) -> Option<String> {
        let machine = self.feature(project, slug)?.writer.as_ref()?;
        Some(format!("{machine} writes it: act there, or take it over on the desktop"))
    }

    /// The line comments on file `name` of feature `slug`, for a browser,
    /// each by its place in those saved (`at`) and the lines it is on, in
    /// the words of the desktop's buttons. None for a file that takes none
    /// now (`commented_file`).
    pub(crate) fn web_doc_review(
        &self,
        project: &str,
        slug: &str,
        name: &str,
    ) -> Option<DocReview> {
        let file = commented_file(self.feature(project, slug)?, name)?;
        let review = doc_comments(project, slug, file);
        let dir = crate::feature::store::dir(None, project, slug);
        let text = (file.path(&dir)).and_then(|p| std::fs::read_to_string(p).ok());
        let comments = (review.comments.iter().enumerate())
            .filter(|(_, c)| c.flag.is_none())
            .map(|(at, c)| {
                let last = c.lines.last().map(|q| q.number);
                LineComment {
                    at,
                    first: c.lines.first().map(|q| q.number),
                    last,
                    under: (text.as_deref().zip(last))
                        .map(|(text, n)| crate::text::markdown_html::blocks_at(text, n))
                        .unwrap_or_default(),
                    quote: c.lines.first().map(|q| q.text.trim().to_owned()),
                    text: c.text.clone(),
                }
            })
            .collect();
        let own = review.own();
        Some(DocReview {
            comments,
            own,
            clear_ask: clear_ask(own),
        })
    }

    /// What a browser's Approve on file `name` of feature `slug` (waiting
    /// for review) sends, asked first as the desktop's review asks: a stage's
    /// file approved, the fix plan's fixes made.
    pub(crate) fn web_doc_approve(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        name: &str,
    ) -> Press {
        let Some(feature) = self.feature(project, slug) else {
            return Press::Refused("gerdr has no such feature".into());
        };
        let Some(file) = commented_file(feature, name) else {
            return Press::Refused(format!("{name} doesn't wait for your review now"));
        };
        let stage = match file {
            DocFile::Stage(stage) => stage,
            DocFile::FixPlan => {
                if let Some(why) = self.fixes_refusal(project, slug) {
                    return Press::Refused(why);
                }
                let clear = crate::flow::Act::DocComment {
                    file,
                    change: crate::features::stages::doc_review::DocCommentChange::Clear,
                };
                let acts = vec![crate::flow::Act::MakeFixes, clear];
                let count = doc_comments(project, slug, file).comments.len();
                if count == 0 {
                    return Press::Acts(acts);
                }
                let (title, body) = crate::ui::confirm::make_fixes_unsent_words(count, true);
                return Press::Ask {
                    title,
                    body,
                    go: "Make fixes".into(),
                    loses: false,
                    acts,
                    first: Vec::new(),
                };
            }
            _ => return Press::Refused(format!("Approve {name} on the desktop")),
        };
        self.web_press(
            projects,
            project,
            slug,
            &PanelOutcome::ApproveDoc(stage),
            "",
        )
    }

    /// The command for a browser's `change` to the line comments on file
    /// `name` of feature `slug`, or why it can't be made.
    pub(crate) fn web_doc_comment(
        &self,
        project: &str,
        slug: &str,
        name: &str,
        change: crate::features::stages::doc_review::DocCommentChange,
    ) -> Result<crate::flow::Act, String> {
        let feature = self
            .feature(project, slug)
            .ok_or("gerdr has no such feature")?;
        if let Some(why) = self.writer_refusal(project, slug) {
            return Err(why);
        }
        let file = commented_file(feature, name).ok_or_else(|| {
            format!("{name} takes no comments now: only a file waiting for your review does")
        })?;
        Ok(crate::flow::Act::DocComment { file, change })
    }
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
    if named.is_empty() && !root.none_yet() {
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
    (feature.status == Status::Open && round.phase() == FixPhase::Ready).then_some(DocFile::FixPlan)
}

/// The line comments on a file to review, as Send back lists them.
fn sent_comments(review: &crate::git::repos::review::Review) -> Vec<SentComment> {
    (review.comments.iter())
        .filter(|c| c.flag.is_none())
        .map(|c| {
            let line = c.lines.first();
            SentComment {
                line: line.map(|q| q.number),
                quote: line.map(|q| q.text.trim().to_owned()),
                text: c.text.clone(),
            }
        })
        .collect()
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

/// The command a web client's form for a new feature comes to
/// (`View::phone_make`): each answers the new feature's slug.
#[derive(Debug)]
pub(crate) enum WebBegin {
    /// Start it from an issue.
    Issue(acted::StartFromIssue),
    /// Make it as the form says.
    New(acted::MakeFeature),
}

/// A new feature as a web client's form asks for it (`View::phone_make`).
#[derive(Debug, Default, serde::Deserialize)]
pub(crate) struct WebNew {
    #[serde(default)]
    pub title: String,
    /// The repositories of the project it changes, by name.
    #[serde(default)]
    pub repos: Vec<String>,
    /// What it is for, Discover's agent starting from it.
    #[serde(default)]
    pub idea: String,
    #[serde(default)]
    pub agent: Option<String>,
    /// The base picked for repositories of the project, by name: the rest
    /// start where the new feature dialog would.
    #[serde(default)]
    pub bases: std::collections::BTreeMap<String, String>,
    /// The repositories of linked projects it changes too, by project id.
    #[serde(default)]
    pub links: std::collections::BTreeMap<String, Vec<String>>,
    /// The tracker issue it starts from: its title and text are read, and
    /// the issue taken, before its worktrees are made.
    #[serde(default)]
    pub issue: Option<crate::inbox::issues::Issue>,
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
                let (chips, reviewer) =
                    crate::features::stages::agents::new_review_chips(workflow, &self.cli_agents);
                let reviewers: Vec<&str> = (chips.iter())
                    .filter(|c| !c.off)
                    .map(|c| c.name.as_str())
                    .collect();
                let reviewers = json!({ "agents": reviewers, "default": reviewer });
                let entry = json!({ "agents": names, "default": default, "reviewers": reviewers });
                (id.clone(), entry)
            })
            .collect();
        json!({ "agents": agents })
    }

    /// The command that starts the feature `ask` says of `project` for a
    /// web client, on the repositories it names (with the bases picked, and
    /// linked projects' too): its worktrees made off the thread, then its
    /// Discover agent started on what it is for (`agent`, if picked). One
    /// from an issue reads it first, takes it, and starts on its text. Its
    /// Starting page opens behind on a desktop; the web shows the start's
    /// steps itself. Sent with no slug; it answers the slug.
    pub(crate) fn phone_make(
        &self,
        store: &crate::projects::Store,
        project: &str,
        ask: WebNew,
    ) -> Result<WebBegin, String> {
        let title = ask.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() && ask.issue.is_none() {
            return Err("Give it a title".into());
        }
        let Some(p) = store.project(project) else {
            return Err("gerdr has no such project".into());
        };
        let from_of = |p: &crate::projects::Project| {
            let from = p.workspaces.first().map(|w| w.dir.clone());
            from.ok_or_else(|| format!("Add a workspace with a folder to {} first", p.name))
        };
        let from = from_of(p)?;
        let agent = ask.agent.filter(|a| !a.trim().is_empty());
        if let Some(name) = &agent {
            let (names, _) = crate::features::stages::agents::new_discover_agents(
                Some(&p.workflow),
                &self.cli_agents,
            );
            if !names.contains(name) {
                return Err(format!("{name} can't run Discover here"));
            }
        }
        // A base picked stands as one the project's settings set.
        let mut search = root_search(p);
        let picked: Vec<(String, String)> = (ask.bases.into_iter())
            .map(|(repo, base)| (repo, base.trim().to_owned()))
            .filter(|(_, base)| !base.is_empty())
            .collect();
        search
            .2
            .retain(|(repo, _)| !picked.iter().any(|(r, _)| r == repo));
        search.2.extend(picked);
        let mut links = Vec::new();
        for (id, named) in ask.links.into_iter().filter(|(_, n)| !n.is_empty()) {
            let Some(lp) = store.project(&id).filter(|_| id != project) else {
                return Err(format!("gerdr has no other project {id}"));
            };
            links.push(starting::NamedLink {
                project: id.clone(),
                name: lp.name.clone(),
                root: from_of(lp)?,
                search: root_search(lp),
                others: store.other_projects_dirs(&id),
                named,
            });
        }
        let work = starting::Work::Named {
            from,
            search,
            others: store.other_projects_dirs(project),
            named: ask.repos,
            links,
        };
        if let Some(issue) = ask.issue {
            let home = crate::projects::home::of(p);
            return Ok(WebBegin::Issue(acted::StartFromIssue {
                from: home.map(|h| crate::projects::home::team_dir(&h)),
                issue: Box::new(issue),
                web: Some(Box::new(starting::WebIssue { work, agent })),
            }));
        }
        Ok(WebBegin::New(acted::MakeFeature {
            title,
            then: starting::Then::Phone {
                idea: ask.idea,
                agent,
                issue: None,
            },
            focus: false,
            work: Box::new(work),
            was: None,
        }))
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
        let criteria = self.criteria_of(project, slug);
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
                // An issue is edited from what it says.
                if let PanelOutcome::Manual(Manual::EditComment(i)) = &button.outcome
                    && let Some(c) = criteria.get(*i)
                {
                    button.value.clone_from(&c.text);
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
        let probe = self.features.last_probe(project, slug);
        let ship_rows = ship_rows(feature, probe);
        for (i, section) in view.page.sections.iter().enumerate() {
            // Each of the Ship page's ticks and ways is pressed as its row.
            if let chrome::PageSection::ShipGroup(g) = section {
                for step in g.steps.iter().filter(|s| !s.done && !s.bare) {
                    if let Some(row) = ship_rows.get(step.row) {
                        extra.push((Some(i), PhoneButton::new(&step.label, row.outcome(), false)));
                    }
                }
                if let Some(route) = &g.route
                    && let Some(ShipRow::Route { repo, .. }) = ship_rows.get(route.row)
                {
                    for (k, way) in Route::ALL.iter().enumerate() {
                        let outcome = PanelOutcome::ShipRoute(repo.clone(), *way);
                        let mut pick =
                            PhoneButton::new(chrome::SHIP_ROUTES[k], outcome, k == route.on);
                        pick.off = k == route.on;
                        pick.pick = true;
                        extra.push((Some(i), pick));
                    }
                }
                continue;
            }
            // Build's choice is two segments to press on the desktop.
            if let chrome::PageSection::MilestoneMode { fresh, fixes } = section {
                let picks = match fixes {
                    true => [("One agent", false), ("Agent per group", true)],
                    false => [("One agent", false), ("Fresh each milestone", true)],
                };
                for (label, to) in picks {
                    let outcome = match fixes {
                        true => PanelOutcome::FreshFixes(to),
                        false => PanelOutcome::FreshMilestones(to),
                    };
                    let mut pick = PhoneButton::new(label, outcome, *fresh == to);
                    pick.off = *fresh == to;
                    pick.pick = true;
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
            // A browser can't close a research agent's tab: it stops it.
            let research = (feature.research.iter())
                .find(|r| *stage == Stage::Discover && *name == format!("Research R{}", r.id));
            if let Some(r) = research {
                if r.running() && r.pane.is_some() {
                    let stop = PanelOutcome::StopResearch(r.id);
                    extra.push((Some(i), PhoneButton::new("Stop", stop, false)));
                }
                continue;
            }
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
        // Each button's key, as the desktop's `⋯` menu finds a row's.
        let mut buttons = buttons;
        {
            let slugs = self.listed_slugs(project);
            let plan = super::page_state::planned_checks(projects, feature);
            let notes = super::rows::notes_of(probe);
            let tab = super::keys::TabCtx::new(
                &panel, feature, shown, &slugs, ctx, &plan, &ship_rows, notes, None,
            )
            .on_rail();
            let all = (buttons.iter_mut().flatten()).chain(extra.iter_mut().map(|(_, b)| b));
            for b in all {
                b.key = tab.chord_of(&b.outcome);
            }
        }
        Some(PhonePage {
            shown,
            view,
            buttons,
            extra,
            panes,
            ship_rows,
        })
    }

    /// Feature `slug`'s page of `stage` (by its place in `Stage::ALL`, the
    /// one the feature is at when none is asked) as a browser draws it, with
    /// its rail and what a browser may press, with `client`'s own. None for
    /// a feature gerdr has not.
    pub(crate) fn web_page(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        stage: Option<usize>,
        client: super::page_state::ClientPage,
    ) -> Option<WebPage> {
        let feature = self.feature(project, slug)?;
        let page = self.phone_page(projects, project, slug, stage, client)?;
        let elsewhere = feature.writer.clone();
        // The file to send back, with the line comments that go with it.
        let send_back = (review_waiting(feature))
            .filter(|_| page.shown == own_page(feature) && elsewhere.is_none())
            .map(|file| SendBack {
                name: file.name(),
                comments: sent_comments(&doc_comments(project, slug, file)),
            });
        let shown = page.shown;
        let p = &page.view.page;
        let mut sections: Vec<WebSection> = (p.sections.iter().enumerate())
            .filter_map(|(i, s)| page.section(i, s))
            .collect();
        for s in &mut sections {
            match &s.section {
                // A review item's card starts its place with its id.
                chrome::PageSection::Finding(c) => {
                    let id = c.place.split(" \u{b7} ").next().unwrap_or_default();
                    s.item = item_detail(feature, id).map(|detail| (id.to_owned(), detail));
                }
                // A research card's why, and its answer to read on its own page.
                chrome::PageSection::Agent { name, .. } => {
                    let run =
                        (feature.research.iter()).find(|r| *name == format!("Research R{}", r.id));
                    s.why = run.and_then(|r| r.why.clone());
                    s.answer = run.filter(|r| r.done.is_some()).map(|r| {
                        let path = crate::feature::artifacts::research_path("".as_ref(), r.id);
                        path.to_string_lossy().into_owned()
                    });
                }
                _ => {}
            }
        }
        Some(WebPage {
            stage: Stage::ALL
                .iter()
                .position(|s| *s == shown)
                .unwrap_or_default(),
            label: shown.label(),
            own: shown == own_page(feature),
            about: p.about.clone(),
            status: p.status.clone(),
            sections,
            sandbox: self.web_sandbox(projects, feature, shown),
            buttons: page.loose(),
            menu: page.menu(),
            send_back,
            elsewhere,
            rail: page.view.rail.clone(),
            back: page.view.back,
            review_code: false,
            files: Vec::new(),
            asks: self.group_ask(feature),
        })
    }

    /// The ask for who makes the next fix group of `feature`'s round
    /// (`FixRound::asking`), while the feature is written here.
    fn group_ask(&self, feature: &crate::feature::Feature) -> Option<WebAsk> {
        use crate::features::page_actions::{FRESH_AGENT, KEEP_AGENT};
        let round = feature.fix_round.as_ref()?;
        let ask = round.asking()?;
        if feature.writer.is_some() {
            return None;
        }
        let (title, body) =
            crate::features::stages::fix::group_ask_words(feature, round, &ask, self.fixes);
        Some(WebAsk {
            key: format!("{}-{}-{}", feature.slug, round.n, ask.at),
            title,
            body,
            buttons: vec![
                PhoneButton::new(FRESH_AGENT, PanelOutcome::FixGroup { fresh: true }, true),
                PhoneButton::new(KEEP_AGENT, PanelOutcome::FixGroup { fresh: false }, false),
            ],
            wait: ask.due(self.fixes).map(|due| {
                let what = crate::feature::fix_round::fallback_said(feature.next_group_fresh());
                (due, what.to_owned())
            }),
            hold: (!ask.held).then(|| PhoneButton::new("Later", PanelOutcome::HoldFixGroup, false)),
        })
    }

    /// Feature `slug`'s sidebar card as gerdr draws it: each stage's mark,
    /// the line, the tone, and the stage dot that is big and whether it
    /// blinks.
    pub(crate) fn web_card(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
    ) -> Option<WebCard> {
        let f = self.feature(project, slug)?;
        let card = self.feature_card(f, self.row_ctx(projects, f, 0, false), None);
        Some(WebCard {
            line: card.line.clone(),
            tone: card.tone,
            marks: card.marks.clone(),
            big: card.big_dot(),
            running: card.running_dot().is_some(),
        })
    }
}

/// A feature's sidebar card, as a browser draws it (`View::web_card`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WebCard {
    pub(crate) line: String,
    pub(crate) tone: chrome::CardTone,
    pub(crate) marks: Vec<NodeMark>,
    /// The stage whose dot is big.
    pub(crate) big: Option<usize>,
    /// That dot blinks: an agent is at work.
    pub(crate) running: bool,
}

/// A card's tone as the browser's styles name it: `waits`, `failed`.
pub(crate) fn card_tone_word(tone: chrome::CardTone) -> &'static str {
    match tone {
        chrome::CardTone::Idle => "idle",
        chrome::CardTone::Working => "working",
        chrome::CardTone::Waits => "waits",
        chrome::CardTone::Failed => "failed",
    }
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
        if let Some(b) = page.all().filter(pressable).find(|b| b.id() == id) {
            return Ok((b.outcome.clone(), b.asks, page.shown));
        }
        // The ask its page opens with, wherever it is opened.
        let ask = (self.feature(project, slug)).and_then(|f| self.group_ask(f));
        let asked = ask.iter().flat_map(|a| a.buttons.iter().chain(&a.hold));
        match asked.into_iter().find(|b| b.id() == id) {
            Some(b) => Ok((b.outcome.clone(), b.asks, page.shown)),
            None => Err("That button isn't on its page any more".into()),
        }
    }

    /// What a web client does for `outcome` pressed on feature `slug`'s
    /// page, `text` written for it if it asks (`PhoneButton::asks`): its
    /// press plan, as a browser sees the feature. Approving Code review is
    /// `web_press_read`'s: refused here, its diff not read.
    pub(crate) fn web_press(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        outcome: &PanelOutcome,
        text: &str,
    ) -> Press {
        let held = Some("Approve it on its Code review page".into());
        self.web_press_read(projects, project, slug, outcome, text, held)
    }

    /// `web_press`, for a button of Code review's page: `held` says what
    /// holds up approving it, by its diff just read.
    pub(crate) fn web_press_read(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        outcome: &PanelOutcome,
        text: &str,
        held: Option<String>,
    ) -> Press {
        let sees = WebSees {
            view: self,
            project,
            slug,
            held,
        };
        press(self, projects, project, slug, outcome, text, &sees).press
    }

    /// What a web client sends to send feature `slug`'s file waiting for
    /// review back to its agent, with `text` and the line comments saved
    /// on it; why not.
    pub(crate) fn web_send_back(
        &self,
        project: &str,
        slug: &str,
        text: &str,
    ) -> Result<Vec<crate::flow::Act>, String> {
        use crate::flow::Act;
        let file = (self.feature(project, slug))
            .and_then(review_waiting)
            .ok_or("None of its files waits for review now")?;
        let review = doc_comments(project, slug, file);
        // The line comments go after what was typed, as the desk sends them.
        let name = file.name().unwrap_or("its file");
        // shortcut: none counts as outdated (the desk checks each against
        // the file's diff); their quoted lines go with them.
        let lines = (!review.comments.is_empty())
            .then(|| crate::git::repos::review::doc_markdown(&review, name, |_| false));
        let all: Vec<&str> = [Some(text.trim()), lines.as_deref()]
            .into_iter()
            .flatten()
            .filter(|t| !t.is_empty())
            .collect();
        if all.is_empty() {
            return Err("Say what should change".into());
        }
        let comments = all.join("\n\n");
        Ok(match file {
            DocFile::FixPlan => vec![Act::FixPlanSendBack { comments }],
            file => {
                let stage = file.stage();
                let sent = crate::features::stages::doc_review::drafts_comments(&review);
                vec![
                    Act::SendBack { stage, comments },
                    Act::SentBackComments { stage, sent },
                ]
            }
        })
    }
}

impl crate::flow::view::View {
    /// The command a web client's Ship sheet sends for feature `slug`, once
    /// the user said Ship: what the sheet showed (`asked`) if Ship still
    /// does that, the squash committed with `message` (its title and summary
    /// with none asked); else why not.
    pub(crate) fn web_ship_go(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        asked: &Asked,
        message: &str,
    ) -> Result<crate::flow::Act, String> {
        use crate::features::shipping::run::ShipRun;
        let feature = self
            .feature(project, slug)
            .ok_or("gerdr has no such feature")?;
        if let Some(why) = self.writer_refusal(project, slug) {
            return Err(why);
        }
        let sees = WebSees {
            view: self,
            project,
            slug,
            held: None,
        };
        let message = match super::press::ship_press(self, projects, feature, Vec::new(), &sees) {
            Press::Ship {
                asked: now,
                message: wanted,
                ..
            } if now == *asked => match wanted {
                Some(_) if message.trim().is_empty() => {
                    return Err("Write the commit message first".into());
                }
                Some(_) => message.trim().to_owned(),
                None => ship::squash_message(feature),
            },
            Press::Refused(why) => return Err(why),
            _ => return Err("What Ship does changed since it asked: press Ship again".into()),
        };
        let run = ShipRun::Ship {
            asked: asked.clone(),
            message,
        };
        Ok(crate::flow::Act::ShipRun { run: Box::new(run) })
    }

    /// Where the log of feature `slug`'s sandbox's failed Prepare step is,
    /// and the line that ran it, as the desktop's Show log reads it: only in
    /// its own sandbox folder here, never a path the record names elsewhere.
    pub(crate) fn web_sandbox_log(
        &self,
        project: &str,
        slug: &str,
    ) -> Result<(std::path::PathBuf, String), String> {
        let feature = self
            .feature(project, slug)
            .ok_or("gerdr has no such feature")?;
        let run = feature
            .sandbox
            .as_ref()
            .filter(|_| !sandbox_elsewhere(feature));
        let step = (run.and_then(|r| r.failed_step.as_deref()))
            .ok_or("The sandbox has no failed step to show")?;
        let dir = crate::features::stages::gerdr_sandbox::sandbox_dir(project, slug);
        let log = crate::feature::sandbox_run::prepare_log(&dir);
        if step.log != log {
            tracing::warn!(
                "web: a sandbox log outside its folder: {}",
                step.log.display()
            );
            return Err("Its log isn't in the sandbox's folder: show it on the desktop".into());
        }
        Ok((log, step.line.clone()))
    }

    /// What the web shows of `feature`'s sandbox on `stage`'s page beside its
    /// lines: its app's pages here as links (each a `localhost` address),
    /// whether its failed step's log shows, and that its terminals and
    /// windows are the desktop's. None where the page offers no sandbox.
    fn web_sandbox(
        &self,
        projects: &crate::projects::Store,
        feature: &Feature,
        stage: Stage,
    ) -> Option<WebSandbox> {
        if !offers_sandbox(feature, stage) {
            return None;
        }
        let run = feature.sandbox.as_ref();
        let here = !sandbox_elsewhere(feature);
        // shortcut: another machine's pages are relayed by a desktop only.
        let pages: Vec<(String, String)> = match run.filter(|r| here && r.alive()) {
            Some(run) => {
                let ports = run.listening();
                let set = (projects.project(&feature.project))
                    .and_then(|p| p.workflow.sandbox_url.as_deref());
                (run.pages.iter().enumerate())
                    .filter_map(|(i, page)| {
                        let url = crate::features::stages::gerdr_sandbox::sandbox_url(
                            run, i, &ports, set,
                        )?;
                        let name = if i == 0 {
                            "Open app"
                        } else {
                            page.name.as_str()
                        };
                        Some((name.to_owned(), url))
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        Some(WebSandbox {
            pages,
            log: here && sandbox_step_failed(feature),
        })
    }
}

/// The name the web's doc page gives a sandbox's failed step's log.
pub(crate) const SANDBOX_LOG: &str = "sandbox-prepare.log";

/// What Ship on feature `title` says with no Ship check to go by, as a
/// desktop's says once it waited for one.
pub(super) fn checking_text(title: &str) -> String {
    format!("Couldn't check \u{201c}{title}\u{201d}; try again in a moment")
}

/// What a feature `title` that has work running says to a change of Ship.
pub(super) fn busy_text(title: &str) -> String {
    format!("\u{201c}{title}\u{201d} is busy; try again once it is done")
}

/// The commands `feature`'s sandbox runs, as its start asks: those picked
/// on, Prepare's first.
pub(super) fn sandbox_runs(projects: &crate::projects::Store, feature: &Feature) -> String {
    use crate::features::stages::gerdr_sandbox::lines_of;
    let prepares = projects.workflows(feature, |w| w.prepare.clone());
    let runs = projects.workflows(feature, |w| w.run.clone());
    let mut lines = lines_of(feature, &prepares, true);
    lines.extend(lines_of(feature, &runs, false));
    let on: Vec<String> = (lines.iter())
        .filter(|l| l.on)
        .map(|l| format!("{}: {}", l.name, l.words))
        .collect();
    format!(
        "It runs, on a copy of the containers and data:\n{}\nWhat it runs is picked on the desktop",
        on.join("\n")
    )
}

/// What Clear review asks before it deletes `n` comments, as the desktop's.
pub(crate) fn clear_ask(n: usize) -> String {
    format!("Delete the review's {} for good?", plural(n, "comment"))
}

/// The line comments saved on feature `slug`'s `file` to review.
pub(super) fn doc_comments(
    project: &str,
    slug: &str,
    file: DocFile,
) -> crate::git::repos::review::Review {
    let dir = crate::feature::store::dir(None, project, slug);
    crate::git::repos::review::load_file(&file.comments(&dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone_may(outcome: &PanelOutcome) -> bool {
        outcome.facts().phone != Phone::Hidden && outcome.facts().phone.asks().is_none()
    }

    fn phone_asks(outcome: &PanelOutcome) -> Option<&'static str> {
        outcome.facts().phone.asks()
    }

    #[test]
    fn a_suggestions_card_has_its_evidence_as_code_and_its_round() {
        use crate::feature::plan_review::{Evidence, PlanReview, Suggestion};
        let s = Suggestion {
            id: "r2-1".into(),
            run: 2,
            plan_quote: "- Store it in Redis".into(),
            evidence: vec![Evidence {
                repo: "api".into(),
                file: "src/cache.rs".into(),
                line: 40,
                quote: "fn put(k: &str) {}".into(),
                found: Some(false),
            }],
            ..Suggestion::default()
        };
        let feature = Feature {
            plan_review: Some(PlanReview {
                suggestions: vec![s],
                ..PlanReview::default()
            }),
            ..Feature::default()
        };
        let detail = item_detail(&feature, "r2-1").expect("an item's card");
        assert_eq!(detail.round, 2);
        assert_eq!(detail.plan_quote.as_deref(), Some("- Store it in Redis"));
        let ev = &detail.evidence[0];
        assert_eq!(
            (ev.at.as_str(), ev.found),
            ("api/src/cache.rs:40", Some(false))
        );
        let html = &ev.html;
        assert!(html.contains("data-line=\"40\""), "{html}");
        assert!(
            html.contains("<span class=\"c-keyword\">fn</span>"),
            "{html}"
        );
        assert!(html.contains("&amp;"), "{html}");
        // A check's or a criterion's card is no item's.
        assert_eq!(item_detail(&feature, "npm test"), None);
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
        let dir = crate::sys::fs::canonical(&dir).unwrap();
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
        assert!(!phone_may(&PanelOutcome::TakeOver));
        assert!(!phone_may(&PanelOutcome::Remove));
        assert!(!phone_may(&PanelOutcome::OwnChecks));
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
        // Criteria are marked from the phone; what went wrong is asked.
        assert!(phone_may(&PanelOutcome::Manual(Manual::Toggle(0))));
        assert!(phone_may(&PanelOutcome::Manual(Manual::MarkPassed)));
        assert!(phone_asks(&PanelOutcome::Manual(Manual::EditComment(0))).is_some());
        assert!(phone_asks(&PanelOutcome::Manual(Manual::Write(0))).is_some());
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
        assert_eq!(second.id(), "RerunCheck(1)");
    }

    #[test]
    fn the_phone_opens_a_feature_at_once_and_sees_its_start() {
        let answer = begun("p", "dark-mode");
        assert_eq!(answer["slug"], "dark-mode");
        assert_eq!(answer["starting"], true);
        let t = std::time::Instant::now();
        let steps = [starting::Step::Worktrees];
        let mut s = starting::Starting::new("Dark mode".into(), &steps, starting::Then::Plain, t);
        let page = s.web_page(t);
        assert_eq!(page.title, "Dark mode");
        assert_eq!(page.steps[0].1, starting::StepMark::Running);
        assert_eq!(page.acts, [starting::Act::Stop]);
        // Only what it offers presses: Retry once it failed.
        assert_eq!(starting_press(&s, "Stop"), Some(starting::Act::Stop));
        assert_eq!(starting_press(&s, "Retry"), None);
        s.fail("no network".into());
        assert_eq!(starting_press(&s, "Retry"), Some(starting::Act::Retry));
        assert_eq!(starting_press(&s, "Stop"), None);
    }

    #[test]
    fn a_web_start_takes_its_bases_linked_projects_and_issue() {
        let project = |id: &str| {
            let workspace = json!({ "label": "w", "kind": "project", "dir": format!("/w/{id}") });
            serde_json::from_value::<crate::projects::Project>(json!({
                "id": id, "name": id.to_uppercase(), "session": id, "created": 0, "last_used": 0,
                "state": "kept", "workspaces": [workspace],
            }))
            .unwrap()
        };
        let mut store = crate::projects::Store::default();
        store.projects = vec![project("p"), project("q")];
        let view = crate::flow::view::View::default();
        let ask = |v: Value| serde_json::from_value::<WebNew>(v).unwrap();
        assert!(
            view.phone_make(&store, "p", ask(json!({}))).is_err(),
            "no title"
        );
        let made = view.phone_make(
            &store,
            "p",
            ask(json!({ "title": " Dark  mode ", "repos": ["api"], "bases": { "api": "dev", "web": " " },
                "links": { "q": ["lib"], "p": [] }, "idea": "for night" })),
        );
        let Ok(WebBegin::New(acted::MakeFeature {
            title, then, work, ..
        })) = made
        else {
            panic!("{made:?}");
        };
        assert_eq!(title, "Dark mode");
        assert!(
            matches!(then, starting::Then::Phone { idea, issue: None, .. } if idea == "for night")
        );
        let starting::Work::Named {
            search,
            named,
            links,
            ..
        } = *work
        else {
            panic!();
        };
        assert_eq!(named, ["api"]);
        assert!(
            search.2.contains(&("api".into(), "dev".into())),
            "{:?}",
            search.2
        );
        assert!(
            !search.2.iter().any(|(r, _)| r == "web"),
            "an empty pick is none"
        );
        assert_eq!(links.len(), 1);
        assert_eq!(
            (links[0].project.as_str(), &links[0].named[..]),
            ("q", &["lib".to_owned()][..])
        );
        let no_link = ask(json!({ "title": "x", "links": { "nope": ["a"] } }));
        assert!(view.phone_make(&store, "p", no_link).is_err());
        // From an issue: no title needed, read first, then made at once.
        let issue = json!({ "source": "GitHub", "id": "github.com/o/r#3", "key": "#3", "title": "Fix it",
            "url": "https://github.com/o/r/issues/3", "state": "open", "labels": [], "updated": "", "place": "o/r" });
        let made = view.phone_make(
            &store,
            "p",
            ask(json!({ "issue": issue, "repos": ["api"] })),
        );
        let Ok(WebBegin::Issue(acted::StartFromIssue {
            issue,
            web: Some(web),
            ..
        })) = made
        else {
            panic!("{made:?}");
        };
        assert_eq!(issue.key, "#3");
        assert!(matches!(web.work, starting::Work::Named { ref named, .. } if named == &["api"]));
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
        let none = layout::Root {
            repos: Vec::new(),
            ..homed
        };
        assert_eq!(phone_touched(&none, &[]), Ok(Vec::new()));
    }
}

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
use crate::features::stages::{agents::PickKind, manual_test::ManualChange};
use crate::{
    features::stages::doc_review::DocFile, features::stages::manual_test::Outcome as Manual,
    features::stages::review_cards::ItemAct,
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
    /// The feature tab's key pressing it now, as its table writes it.
    key: Option<&'static str>,
    /// One of a choice drawn as segments on the desktop (Same or Fresh
    /// agent): the one taken is primary and off.
    pick: bool,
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
            key: None,
            pick: false,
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
            "key": self.key.and_then(crate::keys::web_chord),
            "pick": self.pick,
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
    /// The Ship page's rows, by their place (`ShipStepRow::row`).
    ship_rows: Vec<ShipRow>,
    /// The screenshots of each criterion's card, by the card's place: their
    /// paths in the feature's folder.
    shots: Vec<(usize, Vec<String>)>,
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
        approve.chain(rest).map(PhoneButton::json).collect()
    }

    /// Section `i` as the phone shows it, with its buttons.
    fn section(&self, i: usize, section: &chrome::PageSection) -> Option<Value> {
        use chrome::PageSection as S;
        let mut value = section_json(section)?;
        match section {
            S::Agent { buttons, .. } => {
                // Stopping research acts on its agent, as the card's own do.
                let stops = |b: &&PhoneButton| matches!(b.outcome, PanelOutcome::StopResearch(_));
                let mut own = self.at(buttons);
                own.extend(self.added(i).filter(stops).map(PhoneButton::json));
                let (models, picks): (Vec<&PhoneButton>, Vec<&PhoneButton>) =
                    (self.added(i)).filter(|b| !stops(b)).partition(|b| {
                        matches!(
                            b.outcome,
                            PanelOutcome::PickModel(_) | PanelOutcome::PickEffort(_)
                        )
                    });
                let (models, efforts): (Vec<&PhoneButton>, Vec<&PhoneButton>) = (models
                    .into_iter())
                .partition(|b| matches!(b.outcome, PanelOutcome::PickModel(_)));
                value["buttons"] = own.into();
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
                if let Some((_, shots)) = self.shots.iter().find(|(at, _)| *at == i) {
                    value["shots"] = shots.clone().into();
                }
            }
            // Each tick box and the way presses as its row does on the desktop.
            S::ShipGroup(g) => {
                let id =
                    |row: usize| (self.ship_rows.get(row)).map(|r| format!("{:?}", r.outcome()));
                for (step, row) in (g.steps.iter()).zip(value["steps"].as_array_mut()?) {
                    if !step.done && !step.bare {
                        row["id"] = id(step.row).into();
                    }
                    row["button"] = (step.button).and_then(|b| self.at(&[b]).pop()).into();
                }
                let routes = |b: &&PhoneButton| matches!(b.outcome, PanelOutcome::ShipRoute(..));
                value["routes"] = (self.added(i).filter(routes).map(PhoneButton::json))
                    .collect::<Vec<_>>()
                    .into();
                let card = g.card.as_ref().map_or(&[][..], |c| c.buttons.as_slice());
                value["buttons"] = self.at(card).into();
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
            "collapsed": c.collapsed,
            "stripe": c.stripe.map(stripe_word),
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

/// A card's stripe as the browser's styles name it: `to-fix`, `sent`.
fn stripe_word(stripe: chrome::CardStripe) -> &'static str {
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
fn item_detail(feature: &Feature, id: &str) -> Option<Value> {
    let found = (feature.review.as_ref()).and_then(|r| r.findings.iter().find(|f| f.id == id));
    if let Some(f) = found {
        return Some(json!({ "round": f.run }));
    }
    let s = feature.plan_review.as_ref()?.suggestion(id)?;
    let evidence: Vec<Value> = (s.evidence.iter())
        .map(|e| {
            let at = match e.repo.is_empty() {
                true => format!("{}:{}", e.file, e.line),
                false => format!("{}/{}:{}", e.repo, e.file, e.line),
            };
            json!({
                "at": at,
                "found": e.found,
                "html": crate::text::markdown_html::code_html(&e.file, &e.quote, e.line),
            })
        })
        .collect();
    Some(json!({
        "round": s.run,
        "evidence": evidence,
        "planQuote": (!s.plan_quote.is_empty()).then_some(&s.plan_quote),
    }))
}

/// The words of a browser's line comments on a file, as the desktop's
/// comment buttons say them.
const LINE_COMMENT_WORDS: [(&str, &str); 5] = [
    ("add", "Comment"),
    ("edit", "Edit comment"),
    ("delete", "Delete"),
    ("field", "Your comment"),
    ("deleteAsk", "Delete this comment?"),
];

/// The file of `feature` named `name` that takes line comments now: the one
/// waiting for the user's review (`review_waiting`), as before Approve or
/// Send back; none while another machine writes it.
fn commented_file(feature: &Feature, name: &str) -> Option<DocFile> {
    (review_waiting(feature))
        .filter(|f| f.name() == Some(name))
        .filter(|_| feature.writer.is_none())
}

impl crate::flow::view::View {
    /// The line comments on file `name` of feature `slug`, for a browser,
    /// each by its place in those saved (`at`) and the lines it is on, in
    /// the words of the desktop's buttons. None for a file that takes none
    /// now (`commented_file`).
    pub(crate) fn web_doc_review(&self, project: &str, slug: &str, name: &str) -> Option<Value> {
        let file = commented_file(self.feature(project, slug)?, name)?;
        let review = doc_comments(project, slug, file);
        let dir = crate::feature::store::dir(None, project, slug);
        let text = (file.path(&dir)).and_then(|p| std::fs::read_to_string(p).ok());
        let comments: Vec<Value> = (review.comments.iter().enumerate())
            .filter(|(_, c)| c.flag.is_none())
            .map(|(at, c)| {
                let last = c.lines.last().map(|q| q.number);
                // The blocks it goes under, innermost first: its own line's.
                let under = (text.as_deref().zip(last))
                    .map(|(text, n)| crate::text::markdown_html::blocks_at(text, n))
                    .unwrap_or_default();
                json!({
                    "at": at,
                    "first": c.lines.first().map(|q| q.number),
                    "last": last,
                    "under": under,
                    "quote": c.lines.first().map(|q| q.text.trim()),
                    "text": c.text,
                })
            })
            .collect();
        let mut words: serde_json::Map<String, Value> = (LINE_COMMENT_WORDS.iter())
            .map(|(k, v)| ((*k).to_owned(), (*v).into()))
            .collect();
        // The file's own actions, in its review tab's words.
        let own = review.own();
        for (k, v) in [
            ("approve", "Approve".to_owned()),
            ("sendBack", "Send back".to_owned()),
            ("sendBackField", "What should change".to_owned()),
            ("file", "Comment on file".to_owned()),
            ("clear", "Clear review".to_owned()),
            ("clearAsk", clear_ask(own)),
        ] {
            words.insert(k.to_owned(), v.into());
        }
        Some(json!({ "comments": comments, "words": words, "own": own }))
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
    ) -> WebPress {
        let Some(feature) = self.feature(project, slug) else {
            return WebPress::Refused("gerdr has no such feature".into());
        };
        let Some(file) = commented_file(feature, name) else {
            return WebPress::Refused(format!("{name} doesn't wait for your review now"));
        };
        let stage = match file {
            DocFile::Stage(stage) => stage,
            DocFile::FixPlan => {
                if let Some(why) = self.fixes_refusal(project, slug) {
                    return WebPress::Refused(why);
                }
                let clear = crate::flow::Act::DocComment {
                    file,
                    change: crate::features::stages::doc_review::DocCommentChange::Clear,
                };
                let acts = vec![crate::flow::Act::MakeFixes, clear];
                let count = doc_comments(project, slug, file).comments.len();
                if count == 0 {
                    return WebPress::Acts(acts);
                }
                let (title, body) = crate::ui::confirm::make_fixes_unsent_words(count, true);
                return WebPress::Asks {
                    title,
                    body,
                    go: "Make fixes".into(),
                    acts,
                    first: Vec::new(),
                };
            }
            _ => return WebPress::Refused(format!("Approve {name} on the desktop")),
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
        if let Some(machine) = &feature.writer {
            return Err(format!(
                "{machine} writes it: act there, or take it over on the desktop"
            ));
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
    ) -> Result<crate::flow::Act, String> {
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
            return Ok(crate::flow::Act::StartFromIssue {
                from: home.map(|h| crate::projects::home::team_dir(&h)),
                issue: Box::new(issue),
                web: Some(Box::new(starting::WebIssue { work, agent })),
            });
        }
        Ok(crate::flow::Act::MakeFeature {
            title,
            then: starting::Then::Phone {
                idea: ask.idea,
                agent,
                issue: None,
            },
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
        let mut shots = Vec::new();
        for (i, section) in view.page.sections.iter().enumerate() {
            // A criterion's screenshots, as its card shows them on the desktop.
            if let chrome::PageSection::Finding(c) = section {
                let of =
                    (c.buttons.iter()).find_map(|b| match &buttons.get(*b)?.as_ref()?.outcome {
                        PanelOutcome::Manual(Manual::Toggle(n) | Manual::Write(n)) => {
                            criteria.get(*n)
                        }
                        _ => None,
                    });
                let check =
                    of.and_then(|c| crate::feature::manual::check(feature.manual.as_ref(), c));
                let paths: Vec<String> = (check.iter().flat_map(|k| &k.shots))
                    .map(|name| format!("{}/{name}", crate::feature::manual::SHOTS_DIR))
                    .collect();
                if !paths.is_empty() {
                    shots.push((i, paths));
                }
                continue;
            }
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
            shots,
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
        let mut sections: Vec<Value> = (p.sections.iter().enumerate())
            .filter_map(|(i, s)| page.section(i, s))
            .collect();
        for s in &mut sections {
            match s["kind"].as_str() {
                // A review item's card starts its place with its id.
                Some("finding") => {
                    let place = s["place"].as_str().unwrap_or_default();
                    let id = place
                        .split(" \u{b7} ")
                        .next()
                        .unwrap_or_default()
                        .to_owned();
                    if let Some(detail) = item_detail(feature, &id) {
                        s["id"] = id.into();
                        s["detail"] = detail;
                    }
                }
                // A research card's why, and its answer to read on its own page.
                Some("agent") => {
                    let name = s["name"].as_str().unwrap_or_default();
                    let run =
                        (feature.research.iter()).find(|r| name == format!("Research R{}", r.id));
                    if let Some(r) = run {
                        s["why"] = r.why.clone().into();
                    }
                    if let Some(r) = run.filter(|r| r.done.is_some()) {
                        let path = crate::feature::artifacts::research_path("".as_ref(), r.id);
                        s["answer"] = path.to_string_lossy().into_owned().into();
                    }
                }
                _ => {}
            }
        }
        let page_json = json!({
            "stage": Stage::ALL.iter().position(|s| *s == shown),
            "label": shown.label(),
            "own": shown == own_page(feature),
            "title": p.title,
            "about": p.about,
            "status": p.status.as_ref().map(check_json),
            "sections": sections,
            "sandbox": self.web_sandbox(projects, feature, shown),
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
    /// Ask first, as a desktop's confirm does: `title`, `body`, and its `go`
    /// button, which sends `acts`. `first` is sent before it asks: a pick
    /// stays when the restart it asks about is cancelled, as on the desktop.
    Asks {
        title: String,
        body: String,
        go: String,
        acts: Vec<crate::flow::Act>,
        first: Vec<crate::flow::Act>,
    },
    /// Ask with the Ship sheet: `title`, `body` (the steps), the squash's
    /// commit `message` to edit when one is among them, and what it asked
    /// (`asked`, the client's to send back with Ship). `first` is sent
    /// before it asks (a tick Push base makes).
    Ship {
        title: String,
        body: String,
        message: Option<String>,
        asked: Asked,
        first: Vec<crate::flow::Act>,
    },
    /// Say this, and do nothing.
    Refused(String),
    /// Read the checks of these pull requests (`pr::ci_reads`) first, as a
    /// desktop does off its thread: failing, refused (`pr::ci_refusals`);
    /// else `then`.
    CiFirst {
        reads: Vec<(std::path::PathBuf, String, u64)>,
        then: Box<WebPress>,
    },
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
    /// page, `text` written for it if it asks (`PhoneButton::asks`): the
    /// commands a desktop sends for it, what a desktop's confirm asks first.
    pub(crate) fn web_press(
        &self,
        projects: &crate::projects::Store,
        project: &str,
        slug: &str,
        outcome: &PanelOutcome,
        text: &str,
    ) -> WebPress {
        use crate::{
            features::{
                shipping::{change::ShipChange, run::ShipRun},
                stages::{
                    gerdr_sandbox::{SandboxAct, StopFor},
                    review::ReviewChange,
                },
            },
            flow::Act,
        };
        let Some(feature) = self.feature(project, slug) else {
            return WebPress::Refused("gerdr has no such feature".into());
        };
        if let Some(act) = outcome.plain_act() {
            return WebPress::Acts(vec![act]);
        }
        let review = |change| Act::Review { change };
        let ship = |run| Act::ShipRun { run: Box::new(run) };
        // A decision on a finding, then what comes of it, `done` saying which.
        let decided = |id: &str, decision: Decision, done: String| {
            let id = id.to_owned();
            vec![
                review(ReviewChange::Decide { id, decision }),
                Act::AfterDecision { done },
            ]
        };
        // Whose tab is there, as the flow daemon last saw it.
        let live = |stage: &Stage| {
            (feature.runs.get(stage)).is_some_and(|r| self.stage_run_state(project, r).1)
        };
        // A pick, then what it does to the agent open, asked first as a
        // fresh start is.
        let picked = |act: Act| {
            let Some(after) = self.after_pick(projects, project, slug, &act) else {
                return WebPress::Acts(vec![act]);
            };
            let stage = Stage::AiReview;
            match self.fresh_ask(projects, project, slug, stage, live(&stage)) {
                Some((title, body)) => WebPress::Asks {
                    title,
                    body,
                    go: "Start fresh".into(),
                    acts: vec![after],
                    first: vec![act],
                },
                None => WebPress::Acts(vec![act, after]),
            }
        };
        let marks = || match crate::features::marks_criteria(feature, Stage::ManualTest) {
            true => None,
            false => {
                let why = match feature.status {
                    Status::Open => "hasn't got to Manual test yet",
                    _ => "isn't open",
                };
                Some(format!("\u{201c}{}\u{201d} {why}", feature.title))
            }
        };
        let criterion = |i: &usize| self.criteria_of(project, slug).get(*i).cloned();
        let mark = |change| match marks() {
            Some(why) => WebPress::Refused(why),
            None => WebPress::Acts(vec![Act::Manual { change }]),
        };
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
            PanelOutcome::StartAgent(stage, fresh) => {
                let act = Act::Start {
                    stage: *stage,
                    fresh: *fresh,
                };
                let asked = (*fresh)
                    .then(|| self.fresh_ask(projects, project, slug, *stage, live(stage)))
                    .flatten();
                return match asked {
                    Some((title, body)) => WebPress::Asks {
                        title,
                        body,
                        go: "Start fresh".into(),
                        acts: vec![act],
                        first: Vec::new(),
                    },
                    None => WebPress::Acts(vec![act]),
                };
            }
            // shortcut: the form is the desktop's only, until the web view has one.
            PanelOutcome::AddRepository => {
                return WebPress::Refused(layout::NO_REPOSITORY.into());
            }
            PanelOutcome::PickAgent(stage, name) => {
                return match self.pick_agent_act(projects, project, slug, *stage, name) {
                    Some(act) => picked(act),
                    None => WebPress::Refused(format!("{name} isn't offered there now")),
                };
            }
            PanelOutcome::PickModel(stage) | PanelOutcome::PickEffort(stage) => {
                let kind = match outcome {
                    PanelOutcome::PickModel(_) => PickKind::Model,
                    _ => PickKind::Effort,
                };
                return match self.stage_pick_act(projects, project, slug, *stage, kind, text) {
                    Ok(act) => picked(act),
                    Err(why) => WebPress::Refused(why),
                };
            }
            PanelOutcome::CycleMachine(stage) => {
                if let Some(why) = self.next_place_refusal(projects, feature, *stage) {
                    return WebPress::Refused(why);
                }
                vec![Act::NextPlace { stage: *stage }]
            }
            PanelOutcome::StopOnMachine(stage) => {
                let run = feature.runs.get(stage);
                if !run.is_some_and(|r| r.machine.is_some() && r.pane.is_some()) {
                    let why = format!("{} has no agent on another machine", stage.label());
                    return WebPress::Refused(why);
                }
                vec![Act::StopOnMachine { stage: *stage }]
            }
            PanelOutcome::RunChecks if self.checks_busy(project, slug) => {
                let text = format!(
                    "The checks of \u{201c}{}\u{201d} run already",
                    feature.title
                );
                return WebPress::Refused(text);
            }
            PanelOutcome::RunChecks => vec![Act::RunVerify],
            PanelOutcome::SkipCheck {
                repo,
                command,
                skip,
            } => {
                let change =
                    crate::features::own_checks::skip_change(feature, repo, command, *skip);
                vec![Act::Record { change }]
            }
            PanelOutcome::SendFixes => vec![Act::FindingsGo { unplanned: false }],
            PanelOutcome::MakeFindingFixes => vec![Act::FindingsGo { unplanned: true }],
            PanelOutcome::ResendFixes => vec![Act::FixesGo {
                go: crate::features::stages::fix::Go::Again,
                fresh: None,
            }],
            PanelOutcome::MakeFixes => match self.fixes_refusal(project, slug) {
                Some(why) => return WebPress::Refused(why),
                None => vec![Act::MakeFixes],
            },
            PanelOutcome::DropFixPlan => vec![Act::DropFixPlan],
            PanelOutcome::NotYet(first) => {
                return WebPress::Refused(format!("Mark {} done first", first.label()));
            }
            PanelOutcome::ApproveDoc(stage) => {
                if let Some(why) = self.approve_refusal(project, slug, *stage) {
                    return WebPress::Refused(why);
                }
                let acts = vec![Act::Approve { stage: *stage }];
                // Comments not sent are deleted: asked first.
                let count = doc_comments(project, slug, DocFile::Stage(*stage))
                    .comments
                    .len();
                if count > 0 {
                    let name = crate::feature::artifacts::name(*stage).unwrap_or("its file");
                    let (title, body) = crate::ui::confirm::approve_unsent_words(name, count);
                    let go = "Approve".into();
                    return WebPress::Asks {
                        title,
                        body,
                        go,
                        acts,
                        first: Vec::new(),
                    };
                }
                acts
            }
            PanelOutcome::StartOver(stage) => {
                return match self.start_over_ask(project, slug, *stage, live(stage)) {
                    Ok((title, body)) => WebPress::Asks {
                        title,
                        body,
                        go: "Start over".into(),
                        acts: vec![Act::StartOver { stage: *stage }],
                        first: Vec::new(),
                    },
                    Err(why) => WebPress::Refused(why),
                };
            }
            PanelOutcome::RerunResearch(id) => {
                let change =
                    crate::features::stages::research_change::ResearchChange::Rerun { id: *id };
                vec![Act::Research { change }]
            }
            PanelOutcome::StopResearch(id) => {
                return WebPress::Asks {
                    title: format!("Stop research R{id}?"),
                    body: "Its agent's tab closes, and the question shows as stopped: \
                           Run again researches it anew."
                        .into(),
                    go: "Stop".into(),
                    acts: vec![Act::StopResearch { id: *id }],
                    first: Vec::new(),
                };
            }
            PanelOutcome::FixSandbox => vec![Act::SandboxRun {
                run: SandboxAct::Fix,
                by_agent: false,
            }],
            PanelOutcome::StartSandbox => {
                let stopping =
                    (self.mirror.sandbox_stops).contains(&(project.to_owned(), slug.to_owned()));
                let runs = projects.workflows(feature, |w| w.run.clone());
                let has = crate::features::stages::gerdr_sandbox::has_commands(&runs);
                use crate::features::stages::sandbox_model::{StartRefusal, sandbox_start_refusal};
                return match sandbox_start_refusal(feature, stopping, has) {
                    Some(StartRefusal::NoCommands) => WebPress::Refused(
                        "Say what the sandbox runs: set its commands in the project's settings"
                            .into(),
                    ),
                    Some(why) => WebPress::Refused(
                        crate::features::stages::gerdr_sandbox::start_refusal_text(
                            why,
                            &feature.title,
                        ),
                    ),
                    None => WebPress::Asks {
                        title: format!("Start the sandbox of \u{201c}{}\u{201d}?", feature.title),
                        body: sandbox_runs(projects, feature),
                        go: "Start".into(),
                        acts: vec![Act::SandboxRun {
                            run: SandboxAct::Start,
                            by_agent: false,
                        }],
                        first: Vec::new(),
                    },
                };
            }
            PanelOutcome::RestartSandbox => vec![Act::SandboxRun {
                run: SandboxAct::Stop {
                    what: StopFor::Restart,
                },
                by_agent: false,
            }],
            PanelOutcome::StopSandbox
            | PanelOutcome::ResetSandbox
            | PanelOutcome::RemoveSandbox => {
                let what = match outcome {
                    PanelOutcome::ResetSandbox => StopFor::Reset,
                    PanelOutcome::RemoveSandbox => StopFor::Remove,
                    _ => StopFor::Stop,
                };
                let act = Act::SandboxRun {
                    run: SandboxAct::Stop { what },
                    by_agent: false,
                };
                // What is still starting stops at once, as on the desktop.
                let starting =
                    (self.mirror.sandbox_stops).contains(&(project.to_owned(), slug.to_owned()));
                if what == StopFor::Stop && starting {
                    return WebPress::Acts(vec![act]);
                }
                let (title, body, go) =
                    crate::features::stages::gerdr_sandbox::stop_words(what, &feature.title);
                return WebPress::Asks {
                    title,
                    body,
                    go: go.into(),
                    acts: vec![act],
                    first: Vec::new(),
                };
            }

            // AI review's findings.
            PanelOutcome::DecideFinding(id, decision) => {
                let word = match decision {
                    Decision::Fix if feature.posts_review() => "marked to comment on GitHub",
                    Decision::Fix => "marked to fix",
                    Decision::Dismiss(_) => "dismissed",
                    Decision::Reopen => "reopened",
                };
                decided(id, decision.clone(), format!("Finding {id} {word}"))
            }
            PanelOutcome::AskDismiss(id) => {
                let why = Decision::Dismiss(text.to_owned());
                decided(id, why, format!("Finding {id} dismissed"))
            }
            PanelOutcome::FixAllFindings => vec![
                review(ReviewChange::FixAll),
                Act::AfterDecision {
                    done: "Open findings marked to fix".into(),
                },
            ],
            PanelOutcome::CommentFinding(id) => vec![review(ReviewChange::Note {
                id: id.clone(),
                note: text.to_owned(),
            })],
            PanelOutcome::DeleteFindingComment(id) => vec![review(ReviewChange::Note {
                id: id.clone(),
                note: String::new(),
            })],
            PanelOutcome::DeleteOwnFinding(id) => vec![
                review(ReviewChange::DeleteOwn { id: id.clone() }),
                Act::AfterDecision {
                    done: format!("Comment {id} deleted"),
                },
            ],
            PanelOutcome::AddComment => match feature.current() {
                Some(Stage::PlanReview) => {
                    let change = crate::features::stages::plan_review::PlanChange::Add {
                        text: text.to_owned(),
                    };
                    vec![Act::PlanReview { change }]
                }
                Some(Stage::ManualTest) => {
                    return mark(ManualChange::AddComment {
                        text: text.to_owned(),
                        patch: String::new(),
                    });
                }
                // A comment on the change as a whole, the flow daemon's to
                // keep with the others (ADR 0020).
                Some(Stage::CodeReview) => {
                    let Some(root) = feature.touched().next().map(|r| r.worktree.clone()) else {
                        return WebPress::Refused("Nothing was changed yet to comment on".into());
                    };
                    let comment = crate::git::repos::review::Comment {
                        root,
                        text: text.trim().to_owned(),
                        ..Default::default()
                    };
                    let change =
                        crate::features::stages::doc_review::DocCommentChange::Insert { comment };
                    vec![Act::CodeComment { change }]
                }
                _ => vec![review(ReviewChange::Add {
                    text: text.to_owned(),
                })],
            },

            // Plan review's suggestions.
            PanelOutcome::OnSuggestion(id, act) => {
                match self.suggestion_acts(project, slug, id, act.clone(), text) {
                    Ok(acts) => acts,
                    Err(why) => return WebPress::Refused(why),
                }
            }
            PanelOutcome::AcceptAllSuggestions => vec![Act::PlanReview {
                change: crate::features::stages::plan_review::PlanChange::AcceptAll,
            }],
            PanelOutcome::SkipPlanReview => vec![Act::SkipPlanReview],
            PanelOutcome::ChangeDecisions => vec![Act::ChangeDecisions],

            // Manual test's criteria.
            PanelOutcome::Manual(m) => match m {
                Manual::Toggle(i) | Manual::Fail(i, _) | Manual::Write(i) => {
                    let Some(c) = criterion(i) else {
                        return WebPress::Refused("That criterion changed: try again".into());
                    };
                    let note = match m {
                        Manual::Fail(_, note) => Some(note.clone()),
                        Manual::Write(_) => Some(text.to_owned()),
                        _ => None,
                    };
                    return mark(ManualChange::Mark {
                        id: c.id,
                        patch: String::new(),
                        note,
                    });
                }
                Manual::Clear(i) => match criterion(i) {
                    Some(c) => vec![Act::Manual {
                        change: ManualChange::Clear { id: c.id },
                    }],
                    None => return WebPress::Refused("That criterion changed: try again".into()),
                },
                Manual::DeleteComment(i) => match criterion(i).filter(|c| c.comment) {
                    Some(c) => vec![Act::Manual {
                        change: ManualChange::DeleteComment { id: c.id },
                    }],
                    None => return WebPress::Refused("That comment is gone already".into()),
                },
                Manual::MarkPassed => vec![Act::ManualPassed],
                Manual::SendFailures => vec![Act::ManualFixesGo { unplanned: false }],
                Manual::MakeFixes => vec![Act::ManualFixesGo { unplanned: true }],
                Manual::EditComment(i) => match criterion(i).filter(|c| c.comment) {
                    Some(c) => {
                        return mark(ManualChange::EditComment {
                            id: c.id,
                            text: text.to_owned(),
                            patch: String::new(),
                        });
                    }
                    None => return WebPress::Refused("That issue is gone already".into()),
                },
            },

            // Ship.
            PanelOutcome::Ship | PanelOutcome::Finish => {
                return self.web_ship(projects, feature, Vec::new());
            }
            PanelOutcome::PushBase(repo) => {
                let ticked = (feature.ship_plan.repos.get(repo))
                    .is_some_and(|plan| plan.ticked(ShipStep::PushBase));
                if ticked {
                    return self.web_ship(projects, feature, Vec::new());
                }
                // The sheet shows what Ship does once it is ticked, as the
                // daemon ticks it (`ship_repo_plan`).
                let check = (self.features.last_probe(project, slug)).and_then(|p| p.ship.as_ref());
                let Some(default) = (check.into_iter().flat_map(|c| &c.repos))
                    .find(|r| r.key == *repo)
                    .map(ship::RepoCheck::plan)
                else {
                    return WebPress::Refused(checking_text(&feature.title));
                };
                let mut ticked = feature.clone();
                let plans = &mut ticked.ship_plan.repos;
                plans
                    .entry(repo.clone())
                    .or_insert(default)
                    .toggle(ShipStep::PushBase);
                let change = ShipChange::Step {
                    repo: repo.clone(),
                    step: ShipStep::PushBase,
                };
                let tick = Act::Ship {
                    change: Box::new(change),
                };
                return self.web_ship(projects, &ticked, vec![tick]);
            }
            PanelOutcome::ShipRoute(..)
            | PanelOutcome::ShipTick(..)
            | PanelOutcome::ShipAfter(_)
                if self.feature_busy(project, slug) =>
            {
                return WebPress::Refused(busy_text(&feature.title));
            }
            PanelOutcome::ShipRoute(repo, route) => vec![Act::Ship {
                change: Box::new(ShipChange::Route {
                    repo: repo.clone(),
                    route: *route,
                }),
            }],
            PanelOutcome::ShipTick(repo, step) => vec![Act::Ship {
                change: Box::new(ShipChange::Step {
                    repo: repo.clone(),
                    step: *step,
                }),
            }],
            PanelOutcome::ShipAfter(after) => vec![Act::Ship {
                change: Box::new(ShipChange::After { after: *after }),
            }],
            PanelOutcome::Untick(stage) => {
                if !feature.is_done(*stage) {
                    return WebPress::Refused(format!("{} isn't done", stage.label()));
                }
                if let Some(why) = self.stage_lock_warning(project, slug, *stage) {
                    return WebPress::Refused(why);
                }
                let act = Act::Reopen { stage: *stage };
                let then = match stage.next().filter(|next| live(next)) {
                    Some(next) => {
                        let (title, body) =
                            crate::features::stages::lock::reopen_words(*stage, next);
                        WebPress::Asks {
                            title,
                            body,
                            go: "Reopen".into(),
                            acts: vec![act],
                            first: Vec::new(),
                        }
                    }
                    None => WebPress::Acts(vec![act]),
                };
                // A review reopened reads its pull requests' CI first (ADR 0012).
                return match *stage == Stage::Ship && feature.pull().is_some() {
                    true => WebPress::CiFirst {
                        reads: crate::feature::pr::ci_reads(feature),
                        then: Box::new(then),
                    },
                    false => then,
                };
            }
            PanelOutcome::UpdateAllBases => vec![ship(ShipRun::UpdateBase {
                repos: Vec::new(),
                way: crate::feature::UpdateWay::Merge,
            })],
            PanelOutcome::StopResolving(_) => vec![ship(ShipRun::StopResolving)],
            PanelOutcome::FixShipProblem(planning) => {
                vec![ship(ShipRun::FixProblem {
                    planning: *planning,
                })]
            }
            // A pull request's review posts, pushes and finishes as the
            // desktop's confirm does, asked the same.
            PanelOutcome::SubmitReview(event) => {
                return match self.submit_ask(projects, project, slug, *event) {
                    Err(why) => WebPress::Refused(why),
                    Ok((title, body)) => WebPress::Asks {
                        title,
                        body,
                        go: "Submit".into(),
                        acts: vec![ship(ShipRun::SubmitReview { event: *event })],
                        first: Vec::new(),
                    },
                };
            }
            PanelOutcome::PushPr(only) => {
                return match self.push_ask(project, slug, only.as_deref()) {
                    Err(why) => WebPress::Refused(why),
                    Ok((title, body)) => WebPress::Asks {
                        title,
                        body,
                        go: "Push".into(),
                        acts: vec![ship(ShipRun::PushPr { only: only.clone() })],
                        first: Vec::new(),
                    },
                };
            }
            PanelOutcome::FinishReview => {
                // Its other tabs are a desktop's: the web says what the flow ends.
                let ending = (self.retro_due(projects, project, slug)).then(|| {
                    super::workspace::capitalized(&super::workspace::ending_text(true, &[]))
                });
                return match self.finish_review_ask(project, slug, ending) {
                    Err(why) => WebPress::Refused(why),
                    Ok((title, body)) => WebPress::Asks {
                        title,
                        body,
                        go: "Finish".into(),
                        acts: vec![Act::FinishReview],
                        first: Vec::new(),
                    },
                };
            }
            // What shows or opens something is the desk's (`Phone::Hidden`).
            _ => return WebPress::Refused("Only gerdr on the desktop shows that".into()),
        };
        WebPress::Acts(acts)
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
    /// What a web client's Ship (or Finish, or Push base) on `feature` does,
    /// as a desktop's `ask_ship_checked` asks it from the latest Ship check:
    /// the Ship sheet with its steps and, for a squash, its commit message to
    /// edit; or what finishing asks; or why not. `first` goes before it asks.
    fn web_ship(
        &self,
        projects: &crate::projects::Store,
        feature: &Feature,
        first: Vec<crate::flow::Act>,
    ) -> WebPress {
        use crate::{features::shipping::run::ShipRun, flow::Act};
        let (project, slug) = (feature.project.as_str(), feature.slug.as_str());
        let (title, branch) = (feature.title.as_str(), feature.branch());
        if self.feature_busy(project, slug) {
            return WebPress::Refused(busy_text(title));
        }
        let ship = |run| Act::ShipRun { run: Box::new(run) };
        let with_first = |act| first.iter().cloned().chain([act]).collect::<Vec<_>>();
        let probe = self.features.last_probe(project, slug);
        let check = probe.and_then(|p| p.ship.as_ref());
        match ship_ask(feature, probe) {
            ShipAsk::Checking => WebPress::Refused(checking_text(title)),
            ShipAsk::Blocked(why) => match pull_first_of(feature, probe) {
                Some((repo, base, said)) => {
                    let (question, body) = pull_first_words(&repo, &base, &said);
                    WebPress::Asks {
                        title: question,
                        body,
                        go: "Pull".into(),
                        acts: vec![ship(ShipRun::PullBase { repo })],
                        first,
                    }
                }
                None => WebPress::Refused(why),
            },
            ShipAsk::Finish(dirty) => {
                let removing = feature.ship_plan.remove_worktrees
                    && check.is_some_and(|c| ship::removable(feature, c));
                let worktrees = (feature.repos.len(), removing);
                let (question, body) =
                    crate::ui::confirm::finish_question(title, &branch, worktrees, &dirty);
                WebPress::Asks {
                    title: question,
                    body,
                    go: "Finish".into(),
                    acts: vec![ship(ShipRun::Finish { unshipped: true })],
                    first,
                }
            }
            ShipAsk::AllRan if feature.status == Status::Done => WebPress::Refused(format!(
                "Every step ticked of \u{201c}{title}\u{201d} ran already"
            )),
            ShipAsk::AllRan => {
                WebPress::Acts(with_first(ship(ShipRun::Finish { unshipped: false })))
            }
            ShipAsk::Ready(asked) => {
                // What stops in its workspace is a desktop's to read: none here.
                let retro_on = projects.retro_setting(feature) != crate::projects::Retro::Off;
                let (steps, squashes) = ship_steps(feature, &asked, check, None, retro_on);
                let (question, body) = crate::ui::confirm::ship_question(title, &branch, &steps);
                WebPress::Ship {
                    title: question,
                    body,
                    message: squashes.then(|| ship::squash_message(feature)),
                    asked,
                    first,
                }
            }
        }
    }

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
        if let Some(machine) = &feature.writer {
            return Err(format!(
                "{machine} writes it: act there, or take it over on the desktop"
            ));
        }
        let message = match self.web_ship(projects, feature, Vec::new()) {
            WebPress::Ship {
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
            WebPress::Refused(why) => return Err(why),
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
    ) -> Option<Value> {
        if !offers_sandbox(feature, stage) {
            return None;
        }
        let run = feature.sandbox.as_ref();
        let here = !sandbox_elsewhere(feature);
        // shortcut: another machine's pages are relayed by a desktop only.
        let pages: Vec<Value> = match run.filter(|r| here && r.alive()) {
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
                        Some(json!({ "name": name, "url": url }))
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        Some(json!({
            "pages": pages,
            "log": here && sandbox_step_failed(feature),
            "logName": SANDBOX_LOG,
        }))
    }
}

/// The name the web's doc page gives a sandbox's failed step's log.
pub(crate) const SANDBOX_LOG: &str = "sandbox-prepare.log";

/// What Ship on feature `title` says with no Ship check to go by, as a
/// desktop's says once it waited for one.
fn checking_text(title: &str) -> String {
    format!("Couldn't check \u{201c}{title}\u{201d}; try again in a moment")
}

/// What a feature `title` that has work running says to a change of Ship.
fn busy_text(title: &str) -> String {
    format!("\u{201c}{title}\u{201d} is busy; try again once it is done")
}

/// The commands `feature`'s sandbox runs, as its start asks: those picked
/// on, Prepare's first.
fn sandbox_runs(projects: &crate::projects::Store, feature: &Feature) -> String {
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
fn doc_comments(project: &str, slug: &str, file: DocFile) -> crate::git::repos::review::Review {
    let dir = crate::feature::store::dir(None, project, slug);
    crate::git::repos::review::load_file(&file.comments(&dir))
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
        assert_eq!(detail["round"], 2);
        assert_eq!(detail["planQuote"], "- Store it in Redis");
        let ev = &detail["evidence"][0];
        assert_eq!(
            (ev["at"].as_str(), ev["found"].as_bool()),
            (Some("api/src/cache.rs:40"), Some(false))
        );
        let html = ev["html"].as_str().unwrap_or_default();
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
    fn a_running_research_is_stopped_after_asking() {
        assert!(phone_quick(&PanelOutcome::StopResearch(1)));
        assert_eq!(phone_asks(&PanelOutcome::StopResearch(1)), None);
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
        // Ship asks with the web view's own sheet, at once.
        assert!(phone_quick(&PanelOutcome::Ship));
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
        // Criteria are marked from the phone, at once; what went wrong is asked.
        let pass = PanelOutcome::Manual(Manual::Toggle(0));
        assert!(phone_may(&pass) && phone_quick(&pass));
        assert!(phone_may(&PanelOutcome::Manual(Manual::MarkPassed)));
        assert!(!phone_quick(&PanelOutcome::Manual(Manual::MarkPassed)));
        assert!(phone_asks(&PanelOutcome::Manual(Manual::EditComment(0))).is_some());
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
    fn a_web_start_takes_its_bases_linked_projects_and_issue() {
        use crate::flow::Act;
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
        let Ok(Act::MakeFeature {
            title, then, work, ..
        }) = made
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
        let Ok(Act::StartFromIssue {
            issue,
            web: Some(web),
            ..
        }) = made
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

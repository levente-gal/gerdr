//! A feature's tab in the wide shell: its rail, the page of the stage it
//! shows, as the desktop's feature tab has them, and its history, drawn
//! with maud from what `feature_tab` built. Its buttons are pressed by
//! `feature.js`, which asks what they ask.

use maud::{Markup, PreEscaped, html};
use serde_json::Value;

use super::feature_tab::{DocPage, FeatureCard, FeatureTab, TabPage};
use super::shell::{Look, Place, Tab};
use super::{encode, parse_query};
use crate::chrome::{CheckLine, Dot, PageSection as S, RoundOf, Settled};
use crate::feature::Event;
use crate::features::phone_page::{
    PhoneButton, WebDoc, WebPage, WebSection, dot_word, mark_word, review_words as words,
    stripe_word, tone_word,
};
use crate::features::starting::{StartingPage, StepMark};
use crate::git::worktrees::diff;
use crate::sys::clock::ago;

/// The width of a rail node, as the old page and its CSS have it.
const NODE_W: i64 = 82;
/// The most history lines drawn: hundreds would be drawn again each push.
const HISTORY_SHOWN: usize = 50;

/// Where a feature tab's links go: an agent's tab, a file of its folder.
pub(super) struct Links<'a> {
    pub(super) agent: &'a dyn Fn(&str) -> String,
    pub(super) doc: &'a dyn Fn(&str) -> String,
    pub(super) project: &'a str,
    pub(super) slug: &'a str,
    /// Its Code review's path.
    pub(super) review: String,
}

/// The body of feature `slug`'s tab at `place`.
pub(super) fn tab(place: &Place, slug: &str) -> Markup {
    let f = super::feature_tab::feature_tab(&place.project, slug, place.look.stage);
    tab_of(place, slug, &f, &|name| super::feature_tab::doc(&place.project, slug, name))
}

/// The body of feature `slug`'s tab at `place`, from `f`; `read_doc`
/// reads a file of its folder.
pub(super) fn tab_of(
    place: &Place,
    slug: &str,
    f: &FeatureTab,
    read_doc: &dyn Fn(&str) -> Result<DocPage, String>,
) -> Markup {
    if let FeatureTab::Missing(why) = f {
        return html! { p.error { "Couldn't read the feature: " (why) } };
    }
    let to = |look: Look| {
        let mut p = place.with(Some(Tab::Feature(slug.to_owned())));
        p.look = look;
        format!("{}{}", p.path(), p.look.query())
    };
    let at = |stage: Option<usize>| to(Look { stage, ..Look::default() });
    let agent = |pane: &str| place.with(Some(Tab::Agent(pane.to_owned()))).path();
    let doc = |name: &str| to(Look { stage: place.look.stage, doc: Some(name.to_owned()), ..Look::default() });
    let code = |file: Option<&str>| {
        to(Look { stage: place.look.stage, code: true, file: file.map(str::to_owned), ..Look::default() })
    };
    let links = Links { agent: &agent, doc: &doc, project: &place.project, slug, review: code(None) };
    if place.look.code {
        let back = at(place.look.stage);
        return html! {
            div.feature data-project=(place.project) data-slug=(slug) {
                (super::shell_review::page(&links, place.look.file.as_deref(), &back, &at(None), &code))
            }
        };
    }
    if let Some(name) = &place.look.doc {
        let label = match f {
            FeatureTab::Page(p) => p.web.as_ref().map_or("Back", |w| w.label),
            _ => "Back",
        };
        return html! {
            div.feature data-project=(place.project) data-slug=(slug) {
                (doc_page(label, name, &read_doc(name), &at(place.look.stage), &links))
            }
        };
    }
    let body = match f {
        FeatureTab::Starting(st) => starting(st),
        FeatureTab::Page(p) => page(p, &at, &links),
        FeatureTab::Missing(_) => html! {},
    };
    html! {
        div.feature data-project=(place.project) data-slug=(slug)
            data-stage=[place.look.stage] {
            (body)
        }
    }
}

/// A feature being made: its start's steps, and its Stop, or Retry and
/// Discard once a step failed.
fn starting(st: &StartingPage) -> Markup {
    let step = |mark: StepMark| match mark {
        StepMark::Done => ("done", "✓", "done"),
        StepMark::Running => ("at", "●", "running"),
        StepMark::Failed => ("failed", "✗", "failed"),
        StepMark::Todo => ("todo", "·", "to do"),
    };
    html! {
        div.page-head {
            h2 { (st.title) }
            div.quiet.small { (st.sub) }
        }
        ul.ticks {
            @for (line, mark) in &st.steps {
                @let (cls, sign, word) = step(*mark);
                li class=(cls) {
                    span.tick.blink[*mark == StepMark::Running] role="img" aria-label=(word) { (sign) }
                    span { (line) }
                }
            }
        }
        @if let Some(state) = &st.state {
            p.small.error[st.failed].quiet[!st.failed] { (state) }
        }
        div.buttons {
            @for a in &st.acts {
                @let a = a.label();
                button.primary[a == "Retry" || a == "Continue"] data-press=(a) { (a) }
            }
        }
    }
}

/// The feature's page: its rail, what it waits for, the stage's page, its
/// other agents and its history.
fn page(p: &TabPage, at: &dyn Fn(Option<usize>) -> String, links: &Links) -> Markup {
    let web = p.web.as_ref().ok();
    let elsewhere = web.and_then(|w| w.elsewhere.as_deref());
    let sections = web.map_or(&[][..], |w| &w.sections);
    let on_page: Vec<&str> = (sections.iter())
        .filter(|x| matches!(x.section, S::Agent { .. }))
        .map(|x| x.pane.as_deref().unwrap_or_default())
        .collect();
    let agents = &p.card.agents;
    let others: Vec<_> = agents.iter().filter(|a| !on_page.contains(&a.pane.as_str())).collect();
    let agent_path = links.agent;
    html! {
        div.page-top {
            (rail_of(p, at))
            @if elsewhere.is_none() { (stage_menu(p)) }
        }
        (waits(p, at))
        @if let Some(ask) = web.and_then(|w| w.asks.as_ref()) { (feature_ask(ask)) }
        (stage_page(p, at, links))
        @if !others.is_empty() {
            h2 { (if on_page.is_empty() { "Agents" } else { "Other agents" }) " " span.count { (others.len()) } }
            div.group {
                @for a in &others {
                    a.row href=(agent_path(&a.pane)) {
                        span { (a.label) }
                        span.chip { (a.status) }
                    }
                }
            }
        } @else if agents.is_empty() && on_page.is_empty() {
            h2 { "Agents" }
            p.quiet.small { "No agent running for it here." }
        }
        (history(&p.history, p.now))
    }
}

/// What the feature asks as its page opens, over it: its answers press as
/// the page's buttons do. Esc or Later closes it for this question until the
/// page is opened anew; the round's card keeps the same answers.
fn feature_ask(ask: &crate::features::phone_page::WebAsk) -> Markup {
    let shut = format!("$askshut = '{}'", ask.key);
    html! {
        div #feature-ask data-signals:askshut__ifmissing="''"
            data-show=(format!("$askshut !== '{}'", ask.key)) {
            div.ask role="dialog" aria-modal="true" aria-labelledby="feature-ask-title"
                data-on:keydown__window=(format!("evt.key === 'Escape' && (document.querySelector('#feature-ask [data-hold]')?.click(), {shut})")) {
                h2 #feature-ask-title { (ask.title) }
                p.ask-body { (ask.body) }
                // Counted down by feature.js: what goes on unanswered.
                @if let Some((due, what)) = &ask.wait {
                    p.ask-wait data-due=(due) data-what=(what) {}
                }
                div.buttons {
                    @match &ask.hold {
                        // Put off, it waits for the user (Escape too).
                        Some(h) => button type="button" data-press=(h.id()) data-hold
                            data-on:click=(shut) { "Later" },
                        None => button type="button" data-on:click=(shut) { "Later" },
                    }
                    @for b in ask.buttons.iter().rev() { (button(b, "")) }
                }
            }
        }
    }
}

/// Each stage's mark, as gerdr's rail reads it; from the stages alone when
/// gerdr couldn't be asked.
fn marks(c: &FeatureCard) -> Vec<String> {
    match &c.card {
        Some(card) => card.marks.iter().map(|m| mark_word(*m)).collect(),
        None => (c.stages.iter())
            .map(|s| match (s.done, s.now) {
                (true, _) => "done",
                (_, true) => "current",
                _ => "later",
            })
            .map(str::to_owned)
            .collect(),
    }
}

/// A node of the rail: its stage, its line, its mark and what that says,
/// and the agent that ran it.
struct Node<'a> {
    label: &'a str,
    line: &'a str,
    mark: String,
    word: Option<&'static str>,
    agent: &'a str,
}

/// The feature's rail, as gerdr's page has it, else from its stages.
fn rail_of(p: &TabPage, at: &dyn Fn(Option<usize>) -> String) -> Markup {
    match &p.web {
        Ok(web) => {
            let nodes: Vec<Node> = (web.rail.iter())
                .map(|n| Node {
                    label: &n.label,
                    line: &n.line,
                    mark: mark_word(n.mark),
                    word: Some(n.mark.word()),
                    agent: n.agent.as_ref().map_or("", |(_, what)| what),
                })
                .collect();
            let back = web.back.as_ref().map(|b| (b.to as i64, b.from as i64));
            rail(&nodes, back, Some(web.stage as i64), at)
        }
        Err(_) => {
            let m = marks(&p.card);
            let nodes: Vec<Node> = (p.card.stages.iter().enumerate())
                .map(|(i, s)| Node {
                    label: s.label,
                    line: "",
                    mark: m.get(i).cloned().unwrap_or_default(),
                    word: None,
                    agent: "",
                })
                .collect();
            rail(&nodes, None, None, at)
        }
    }
}

/// The rail: numbered nodes joined as the desktop joins them, the arch
/// `back` (to, from) to Build, and each stage's short line and agent;
/// `selected` the stage shown.
fn rail(nodes: &[Node], back: Option<(i64, i64)>, selected: Option<i64>, at: &dyn Fn(Option<usize>) -> String) -> Markup {
    let mark = |i: i64| usize::try_from(i).ok().and_then(|i| nodes.get(i)).map_or("", |n| n.mark.as_str());
    let ran = |i: i64| matches!(mark(i), "ran" | "paused");
    let fixing = (0..nodes.len() as i64).find(|&i| mark(i) == "fixing");
    let pulse = fixing.or_else(|| (0..nodes.len() as i64).find(|&i| mark(i) == "current"));
    let joins = (0..nodes.len().saturating_sub(1) as i64).map(|i| {
        // A stage with work sent back to it was passed all the same.
        let done = matches!(mark(i), "done" | "stale") || !matches!(mark(i + 1), "later" | "");
        let once = back.is_some_and(|(to, _)| i >= to)
            || ran(i)
            || (ran(i + 1) && back.is_none_or(|(to, _)| i + 1 != to));
        let cls = if !done { "" } else if once { "once" } else { "done" };
        let left = 12 + i * NODE_W + NODE_W / 2 + 18;
        (cls, format!("left:{left}px;width:{}px", NODE_W - 36))
    });
    html! {
        div.rail-wrap {
            div.rail {
                @for (cls, style) in joins { span class=(format!("join {cls}")) style=(style) {} }
                @if let Some((to, from)) = back {
                    @let held = [to, from].iter().any(|&i| mark(i) == "waiting") && mark(to) != "fixing";
                    span.back.held[held] style=(format!("left:{}px;width:{}px", 12 + to * NODE_W + NODE_W / 2, (from - to) * NODE_W)) {}
                }
                @for (i, x) in nodes.iter().enumerate() {
                    @let m = x.mark.as_str();
                    @let disc = if matches!(m, "done" | "stale" | "ran") { "✓".to_owned() } else { (i + 1).to_string() };
                    @let i = i as i64;
                    @let cls = format!("node {m}{}{}", if Some(i) == pulse { " pulse" } else { "" }, if Some(i) == selected { " selected" } else { "" });
                    a class=(cls) title=(x.word.unwrap_or(m)) href=(at(Some(i as usize))) {
                        div.disc { (disc) }
                        div.label { (x.label) }
                        @if !x.line.is_empty() { div.nline { (x.line) } }
                        @if !x.agent.is_empty() { div.agent { (x.agent) } }
                    }
                }
            }
        }
    }
}

/// What it waits for, from another stage's page: that stage, what to do
/// and since when, a click away.
fn waits(p: &TabPage, at: &dyn Fn(Option<usize>) -> String) -> Markup {
    let Some(w) = &p.card.waits else {
        return html! {};
    };
    let Some(i) = p.card.at_stage() else {
        return html! {};
    };
    if p.web.as_ref().is_ok_and(|web| web.stage == i) {
        return html! {};
    }
    let since = ago(p.now, w.since);
    html! {
        a.waits href=(at(Some(i))) {
            span { b { (stage_label(&p.card, i)) " waits" } " · " (w.next) " · " (since) }
            span.chev { "›" }
        }
    }
}

/// The name of stage `i`, as the feature's stages have it.
fn stage_label(c: &FeatureCard, i: usize) -> &str {
    c.stages.get(i).map_or("", |s| s.label)
}

/// The stage's rare buttons, in a ⋯ menu: its own, its worktrees' Restore
/// and Remove.
fn stage_menu(p: &TabPage) -> Markup {
    let menu = p.web.as_ref().map_or(&[][..], |w| &w.menu);
    let removal = &p.removal;
    if menu.is_empty() && !removal.restore && removal.remove.is_none() {
        return html! {};
    }
    html! {
        details.menu {
            summary aria-label="More" { "⋯" }
            div.menu-list {
                @for b in menu { (button(b, "")) }
                @if removal.restore { button data-removal="restore" { "Restore worktrees" } }
                @if let Some(remove) = removal.remove {
                    button.danger data-removal="remove" { (remove) "…" }
                }
            }
        }
    }
}

/// A button of gerdr's page, pressed by what it does (`feature.js`). One
/// that asks for text opens a field first; any other asks only what its
/// press plan asks. One off with a reason looks off but presses, as on the
/// desktop: gerdr says what is left.
pub(super) fn button(b: &PhoneButton, cls: &str) -> Markup {
    let label = &b.label;
    let asks = b.asks;
    let dots = if asks.is_some() && !label.ends_with('…') { "…" } else { "" };
    let held = b.off && b.why.is_some();
    let classes = [
        b.primary.then_some("primary"),
        b.tone,
        held.then_some("held"),
        (!cls.is_empty()).then_some(cls),
    ];
    let classes: Vec<&str> = classes.into_iter().flatten().collect();
    // Its key on hover only, never on it (checklist K7).
    let chord = b.key.and_then(crate::keys::web_chord);
    let key = chord.as_ref().and_then(|c| c["label"].as_str());
    let tip = match (b.why.as_deref().filter(|_| held), key) {
        (Some(why), Some(k)) => Some(format!("{why} ({k})")),
        (why, k) => why.or(k).map(str::to_owned),
    };
    html! {
        button class=(classes.join(" ")) data-press=(b.id())
            data-asks=[asks] data-value=[asks.map(|_| &b.value)]
            data-chord=[key.and(chord.as_ref()).map(Value::to_string)]
            title=[tip] aria-disabled=[held.then_some("true")]
            disabled[b.off && !held] {
            (label) (dots)
        }
    }
}

/// A pick among others: the one taken lit, none of them primary.
fn pick(b: &PhoneButton) -> Markup {
    let lit = b.primary;
    let mut b = b.clone();
    b.primary = false;
    button(&b, if lit { "pick lit" } else { "pick" })
}

fn row(bs: &[PhoneButton]) -> Markup {
    // A choice (One agent, or a fresh one each) is a row of picks, the taken one lit.
    let picks = bs.iter().any(|b| b.pick);
    html! {
        @if picks {
            div.buttons.picks { @for b in bs { (pick(b)) } }
        } @else if !bs.is_empty() {
            div.buttons { @for b in bs { (button(b, "")) } }
        }
    }
}

/// A line in its tone.
fn toned(l: &CheckLine) -> Markup {
    html! { span class=(format!("t-{}", tone_word(l.tone))) { (l.text) } }
}

/// A dot for a state, its word for those who don't see its colour.
fn dot(d: Dot) -> Markup {
    let d = dot_word(d);
    let word = match d.as_str() {
        "blocked" => "waiting",
        other => other,
    };
    let blink = if d == "working" { " blink" } else { "" };
    html! { span class=(format!("sdot d-{d}{blink}")) role="img" aria-label=(word) {} }
}

/// Things to do, ticked as they are done; those at work blink.
fn ticks(items: &[(bool, String)], running: &[usize]) -> Markup {
    let runs = |i: usize| running.contains(&i);
    html! {
        ul.ticks {
            @for (i, (done, what)) in items.iter().enumerate() {
                li.done[*done].at[runs(i)] {
                    span.tick.blink[runs(i)] { @if *done { "✓" } }
                    span { (what) }
                }
            }
        }
    }
}

fn meter(done: u64, total: u64, cls: &str) -> Markup {
    html! {
        @if total > 0 {
            div class=(format!("meter {cls}")) { span style=(format!("width:{}%", 100 * done / total)) {} }
        }
    }
}

/// `text` with terminal escapes taken out.
fn plain(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A doc as gerdr renders it (its HTML is gerdr's own); one that takes
/// line comments with them among its blocks, each with Edit and Delete.
fn doc(d: &WebDoc, cls: &str, links: &Links) -> Markup {
    let h = match &d.read {
        Some(Ok(h)) => h,
        Some(Err(why)) => return html! { p.error.small { (why) } },
        None => return html! { p.error.small {} },
    };
    let Some(r) = &d.review else {
        return html! { article class=(cls) { (PreEscaped(h)) } };
    };
    let boxes: Vec<_> = (r.comments.iter())
        .map(|c| crate::text::markdown_html::Boxed {
            under: c.under.clone(),
            last: c.last,
            html: line_comment(c).into_string(),
        })
        .collect();
    let placed = super::doc_boxed(links.project, links.slug, &d.name, &boxes);
    html! {
        article class=(format!("{cls} takes")) data-doc=(d.name) data-add=(words::ADD)
            data-field=(words::FIELD) data-delete-ask=(words::DELETE_ASK) data-delete=(words::DELETE) {
            (PreEscaped(placed.as_deref().unwrap_or(h)))
        }
    }
}

/// A line comment on a doc: where it is, what it says, Edit and Delete.
fn line_comment(c: &crate::features::phone_page::LineComment) -> Markup {
    let lines = match (c.first, c.last) {
        (Some(a), Some(b)) if a == b => format!("line {a}"),
        (Some(a), Some(b)) => format!("lines {a}–{b}"),
        _ => "on the file".to_owned(),
    };
    html! {
        div.line-comment data-was=(c.text) {
            div.where { (lines) @if let Some(q) = c.quote.as_deref().filter(|q| !q.is_empty()) { " · " (q) } }
            div { (c.text) }
            div.buttons {
                button data-comment-edit=(c.at) { (words::EDIT) "…" }
                button data-comment-delete=(c.at) { (words::DELETE) }
            }
        }
    }
}

/// File `name` of the feature's folder, as its own page, back to the page
/// called `back_label`: when it waits for review, its review's buttons
/// over it.
fn doc_page(back_label: &str, name: &str, read: &Result<DocPage, String>, back: &str, links: &Links) -> Markup {
    html! {
        div.page-head {
            a.back-link href=(back) { "‹ " (back_label) }
            h2 { (name) }
        }
        @match read {
            Err(why) => p.error { (why) },
            Ok(d) => {
                @if let Some(why) = &d.review_error { p.error.small { (why) } }
                @if let Some(review) = &d.doc.review {
                    // The keys of the desktop's review of a file.
                    @let k = |hint| super::shell::keyed(hint, None);
                    div.buttons.doc-acts data-doc=(name) {
                        @let (key, tip) = k(diff::APPROVE_KEY);
                        button.primary data-docact="approve" data-chord=[key] title=[tip] { (words::APPROVE) }
                        @let (key, tip) = k(diff::SEND_BACK_KEY);
                        button data-docact="back" data-field=(words::SEND_BACK_FIELD) data-chord=[key] title=[tip] { (words::SEND_BACK) "…" }
                        @let (key, tip) = k(crate::git::diff_view::button_chord(crate::chrome::ReposButton::CommentFile));
                        button data-docact="file" data-field=(words::FIELD) data-chord=[key] title=[tip] { (words::FILE) "…" }
                        @if review.own > 0 {
                            @let (key, tip) = k(crate::git::repos::CLEAR_REVIEW_KEY);
                            button data-docact="clear" data-ask=(review.clear_ask) data-chord=[key] title=[tip] { (words::CLEAR) "…" }
                        }
                    }
                }
                (doc(&d.doc, "doc", links))
            }
        }
    }
}

/// What a section is, as the page's styles and its folding name it.
fn kind(x: &WebSection) -> &'static str {
    match &x.section {
        S::Agent { .. } => "agent",
        S::File { .. } => "file",
        S::Doc { .. } => "doc",
        S::Lines { .. } | S::History | S::AgentChoice { .. } => "lines",
        S::Heading(_) => "heading",
        S::Milestones { .. } => "milestones",
        S::Round(_) => "round",
        S::Finding(_) => "finding",
        S::Review(_) => "review",
        S::ShipGroup(_) => "ship",
        S::Recap(_) => "recap",
        S::Toolbar { .. } | S::Folded(_) => "",
    }
}

/// A section of a stage's page, as the desktop has it.
fn section(x: &WebSection, links: &Links) -> Markup {
    let agent_path = links.agent;
    match &x.section {
        S::Agent { name, dot: d, status, tail, waits, .. } => {
            let pane = x.pane.as_deref().filter(|p| !p.is_empty());
            let head = html! {
                div.top {
                    (dot(*d))
                    span.name { (name) }
                    @if pane.is_some() { span.chev { "›" } }
                }
                div.meta { (status) }
                @if let Some(why) = &x.why { div.meta { (why) } }
                @if !tail.is_empty() {
                    @let last = tail[tail.len().saturating_sub(4)..].join("\n");
                    pre.tail { (plain(&last)) }
                }
            };
            let tone = if *waits {
                " tone-waits"
            } else if *d == Dot::Working {
                " tone-working"
            } else {
                ""
            };
            html! {
                div class=(format!("card agent{tone}")) {
                    @match (pane, x.answer.as_deref()) {
                        (Some(p), _) => a.open href=(agent_path(p)) { (head) },
                        (None, Some(doc)) => a.open href=((links.doc)(doc)) { (head) },
                        (None, None) => (head),
                    }
                    (row(&x.buttons))
                    @if !x.picks.is_empty() || x.model.is_some() || x.effort.is_some() {
                        div.buttons.picks {
                            @for b in &x.picks { (pick(b)) }
                            @if let Some(b) = &x.model { (button(b, "pick")) }
                            @if let Some(b) = &x.effort { (button(b, "pick")) }
                        }
                    }
                }
            }
        }
        S::File { name, state, .. } => html! {
            div.fileline.small { b { (name) } " · " (toned(state)) }
            (row(&x.buttons))
        },
        S::Doc { name, .. } => {
            let unread = WebDoc { name: name.clone(), ..WebDoc::default() };
            html! {
                details.fold.doc-fold open data-preserve-attr="open" {
                    summary { h2 { (name) } }
                    (doc(x.doc.as_ref().unwrap_or(&unread), "doc card", links))
                }
            }
        }
        S::Lines { label, lines } => html! {
            h3 { (label) }
            ul.lines { @for l in lines { li { (toned(l)) } } }
            (row(&x.buttons))
        },
        S::AgentChoice { of, fresh } => html! {
            h3 { (of.name()) }
            ul.lines { li { span class="t-note" { (of.says(*fresh)) } } }
            (row(&x.buttons))
        },
        S::History => html! { h3 { "History" } },
        S::Heading(text) => html! { h3 { (text) } },
        S::Milestones { label, state, done, total, items, running, .. } => {
            let (done, total) = (*done as u64, *total as u64);
            let head = html! {
                div.top { span.name { (label) } span.count { (done) " of " (total) } }
                (meter(done, total, if done == total { "full" } else { "" }))
                @if let Some(state) = state { div.meta { (toned(state)) } }
            };
            html! {
                @if items.is_empty() {
                    div.card.milestones { (head) }
                } @else {
                    details.card.milestones data-preserve-attr="open" {
                        summary { (head) }
                        (ticks(items, running))
                    }
                }
                (row(&x.buttons))
            }
        }
        S::Round(r) => {
            let made = r.fixes.iter().filter(|(made, _)| *made).count() as u64;
            html! {
                details.card.round data-preserve-attr="open" {
                    summary {
                        div.top { (dot(r.dot)) span.name { (r.label) } (toned(&r.state)) }
                        div.meta { (r.meta) }
                    }
                    @if !r.asked.is_empty() {
                        h3 { (r.of.asked()) }
                        ul.lines {
                            @for a in &r.asked {
                                li {
                                    b { (a.id) } " " (a.title)
                                    @if let Some(now) = &a.now { " · " (toned(now)) }
                                    div.quiet.small { (a.note) }
                                }
                            }
                        }
                    }
                    @if !r.fixes.is_empty() {
                        h3 { "Fixes " span.count { (made) " of " (r.fixes.len()) } }
                        (meter(made, r.fixes.len() as u64, ""))
                        (ticks(&r.fixes, &r.running))
                    }
                    @if !r.groups.is_empty() {
                        h3 { "Fix groups" }
                        ul.lines { @for g in &r.groups { li { (g) } } }
                    }
                    @if !r.changed.is_empty() {
                        h3 { "Changed" }
                        ul.lines.quiet { @for c in &r.changed { li { (c) } } }
                    }
                }
                (row(&x.buttons))
            }
        }
        S::Finding(c) => finding(x, c),
        S::Review(r) => {
            let total = r.total as u64;
            let pct = |n: u64| (100 * n.min(total)).checked_div(total).unwrap_or(0);
            let (decided, refused) = (r.decided as u64, r.refused as u64);
            // A pill per tag: what is left of it to decide.
            let counts: Vec<(&str, usize)> = (r.counts.iter().zip(&r.open))
                .filter_map(|((tag, _), open)| Some((tag.word()?, *open)))
                .collect();
            html! {
                div.card {
                    div.top { span.name { (r.label) } }
                    @if !counts.is_empty() {
                        div.pills {
                            @for (word, open) in counts {
                                span class=(format!("pill {word}{}", if open == 0 { " faded" } else { "" })) {
                                    @if open > 0 { (open) " " (word) } @else { (word) " ✓" }
                                }
                            }
                        }
                    }
                    @if total > 0 {
                        div.meter {
                            span.wanted style=(format!("width:{}%", pct(decided.saturating_sub(refused)))) {}
                            span.refused style=(format!("width:{}%", pct(refused))) {}
                        }
                    }
                    div.meta { (r.words) }
                    @for l in &r.notes { div.small { (toned(l)) } }
                }
            }
        }
        S::ShipGroup(g) => ship(x, g),
        S::Recap(r) => html! {
            div.card.recap {
                @if !r.figures.is_empty() {
                    div.figures { @for (fig, what) in &r.figures { div { b { (fig) } span { (what) } } } }
                }
                @for t in &r.summary { p { (t) } }
                @if let Some(n) = &r.summary_note { div.meta { (n) } }
                @if !r.stages.is_empty() {
                    ul.lines { @for (stage, said) in &r.stages { li { b { (stage) } " · " (said) } } }
                }
                @for l in &r.lines { div.small { (toned(l)) } }
            }
        },
        S::Toolbar { .. } | S::Folded(_) => html! {},
    }
}

/// A finding: an issue, a criterion, a suggestion, with what it says
/// folded under its title while it has more.
fn finding(x: &WebSection, c: &crate::chrome::FindingCard) -> Markup {
    let steps = c.sheet.as_ref().map_or(&[][..], |s| &s.steps);
    let place = c.place.as_str();
    let path = if place.contains('/') { place } else { "" };
    let detail = x.item.as_ref().map(|(_, d)| d);
    let cites = detail.map_or(&[][..], |d| &d.evidence);
    let body = match cites.is_empty() {
        true => c.body.clone(),
        false => c.body.lines().filter(|l| !l.starts_with("Cited: ")).collect::<Vec<_>>().join("\n"),
    };
    let more = html! {
        @if !path.is_empty() { p.quiet.small { (path) } }
        @if !steps.is_empty() {
            dl.steps {
                @for (word, said) in steps {
                    div { dt { (word) } dd { (said) } }
                }
            }
        }
        @if let Some(q) = detail.and_then(|d| d.plan_quote.as_deref()) { blockquote.small { (q) } }
        @if !body.is_empty() { p { (body) } }
        @for ev in cites {
            div.evidence {
                div.where { (ev.at) @if ev.found == Some(false) { " · not found in the code" } }
                pre { code { (PreEscaped(&ev.html)) } }
            }
        }
        @if !c.fix.is_empty() { p { (c.fix) } }
        @if !c.note.is_empty() { p.quiet { (c.note) } }
        @if !c.comment.is_empty() { p { b { "Your comment:" } " " (c.comment) } }
        @if !c.preview.is_empty() {
            pre.tail { (plain(&c.preview.join("\n"))) }
        }
    };
    let has_more = !path.is_empty()
        || !steps.is_empty()
        || detail.is_some_and(|d| d.plan_quote.is_some())
        || !body.is_empty()
        || !cites.is_empty()
        || [&c.fix, &c.note, &c.comment].iter().any(|t| !t.is_empty())
        || !c.preview.is_empty();
    let lead = match (c.tag.dot(), c.tag.word()) {
        (Some(d), _) => dot(d),
        (None, Some(tag)) => html! { span class=(format!("sev {tag}")) { (tag) } },
        _ => html! {},
    };
    let round = detail.map(|d| format!("round {}", d.round));
    let short_place = if path.is_empty() { place.to_owned() } else { path.rsplit('/').next().unwrap_or(path).to_owned() };
    let meta: Vec<String> = [Some(short_place), Some(c.state.clone()), round, Some(c.clock.clone())]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect();
    let head = html! {
        div.top { (lead) span.name { (c.title) } @if c.made { span.t-ready.small { "made" } } }
        @if !meta.is_empty() { div.meta { (meta.join(" · ")) } }
    };
    // A comment's buttons edit what it says: they start from that.
    let said: Vec<PhoneButton> = (x.comment_buttons.iter())
        .map(|b| {
            let mut b = b.clone();
            if b.value.is_empty() {
                b.value.clone_from(&c.comment);
            }
            b
        })
        .collect();
    let mut cls = "card finding".to_owned();
    if c.settled.is_some() {
        cls.push_str(" faded");
    }
    if let Some(stripe) = c.stripe {
        cls.push_str(&format!(" stripe-{}", stripe_word(stripe)));
    }
    let open = !c.collapsed && detail.is_some();
    let id = x.item.as_ref().map(|(id, _)| id);
    html! {
        div class=(cls) {
            @if has_more {
                // Its id keeps how this browser folded it across pushes.
                details.in id=[id.map(|i| format!("card-{i}"))] open[open] data-preserve-attr="open" {
                    summary { (head) }
                    (more)
                }
            } @else {
                (head)
            }
            (row(&x.buttons))
            (row(&said))
        }
    }
}

/// Ship: its card, its way (Pull request, Merge only or Nothing, the one
/// taken lit), its steps with their tick boxes and Undo, and its buttons.
fn ship(x: &WebSection, g: &crate::chrome::ShipGroup) -> Markup {
    let inner = html! {
        @if let Some(note) = &g.note { div.meta { (note) } }
        @if !x.picks.is_empty() {
            div.buttons.picks {
                @for b in &x.picks { (pick(b)) }
            }
        }
        @if !g.steps.is_empty() {
            ul.ticks {
                @for (st, (id, own)) in g.steps.iter().zip(&x.steps) {
                    li.done[st.done].off[st.off] {
                        @if let Some(id) = id {
                            button.tick.box data-press=(id) role="checkbox"
                                aria-checked=(if st.ticked { "true" } else { "false" })
                                aria-label=(st.label) { @if st.ticked { "✓" } }
                        } @else {
                            span.tick.box[!st.done] { @if st.done || st.ticked { "✓" } }
                        }
                        span {
                            (st.label)
                            @if let Some(detail) = &st.detail { div.small { (toned(detail)) } }
                            @if let Some(b) = own { (row(std::slice::from_ref(b))) }
                        }
                    }
                }
            }
        }
        (row(&x.buttons))
    };
    html! {
        @if let Some(c) = &g.card {
            div.card {
                div.top { (dot(c.dot)) span.name { (g.head) } (toned(&c.state)) }
                div.meta { (c.meta) }
                @for l in [&c.base, &c.ci].into_iter().flatten() { div.small { (toned(l)) } }
                (inner)
            }
        } @else {
            h3 { (g.head) }
            (inner)
        }
    }
}

/// What the cards that settled are: "Passed or done".
fn settled_word(xs: &[&WebSection]) -> String {
    let mut words: Vec<&str> = Vec::new();
    for x in xs {
        if let S::Finding(c) = &x.section
            && let Some(word) = c.settled.map(Settled::word)
            && !words.contains(&word)
        {
            words.push(word);
        }
    }
    (words.iter().enumerate())
        .map(|(i, w)| if i > 0 { w.to_lowercase() } else { (*w).to_owned() })
        .collect::<Vec<_>>()
        .join(" or ")
}

fn fold(label: &str, n: usize, inner: Markup) -> Markup {
    html! {
        details.fold data-preserve-attr="open" {
            summary { h3 { (label) " " span.count { (n) } } }
            (inner)
        }
    }
}

/// Whether section `x` lists steps: a finding's sheet, Ship's.
fn has_steps(x: &WebSection) -> bool {
    match &x.section {
        S::Finding(c) => c.sheet.is_some(),
        S::ShipGroup(_) => true,
        _ => false,
    }
}

/// A stage's page: what it is for, how it stands, its agents, its buttons,
/// its sections as the desktop's page has them (settled findings and
/// earlier rounds folded), its sandbox's pages and its latest files.
fn stage_page(p: &TabPage, at: &dyn Fn(Option<usize>) -> String, links: &Links) -> Markup {
    let web: Option<&WebPage> = p.web.as_ref().ok();
    let sections = web.map_or(&[][..], |w| &w.sections);
    let (agents, rest): (Vec<&WebSection>, Vec<&WebSection>) = sections.iter().partition(|x| kind(x) == "agent");
    // Adding an issue goes under the criteria it joins.
    let last = rest.iter().rposition(|x| has_steps(x));
    let adds = |b: &PhoneButton| last.is_some() && b.id() == "AddComment";
    let loose = web.map_or(&[][..], |w| &w.buttons);
    let (add_here, buttons): (Vec<PhoneButton>, Vec<PhoneButton>) = loose.iter().cloned().partition(|b| adds(b));
    let here = p.card.at_stage();
    let own = web.is_some_and(|w| w.own);
    // A heading is a lines section with no lines: one over nothing is left out.
    let heading = |x: Option<&&WebSection>| {
        x.is_some_and(|x| match &x.section {
            S::History => true,
            S::Lines { lines, .. } => lines.is_empty() && x.buttons.is_empty(),
            _ => false,
        })
    };
    let faded = |x: &WebSection| matches!(&x.section, S::Finding(c) if c.settled.is_some());
    let bare = |i: usize| {
        heading(rest.get(i)) && rest.get(i + 1).is_none_or(|n| matches!(kind(n), "lines" | "heading"))
    };
    let mut body = Vec::new();
    let (mut settled, mut rounds, mut add_now): (Vec<&WebSection>, Vec<(&WebSection, RoundOf)>, bool) = (Vec::new(), Vec::new(), false);
    for (i, x) in rest.iter().enumerate() {
        if bare(i) {
            continue;
        }
        if matches!(x.section, S::History) && rest.get(i + 1).is_some_and(|n| kind(n) == "round") {
            body.push(html! { h3 { "Fix rounds" } });
        } else if kind(x) == "finding" && faded(x) {
            settled.push(x);
        } else if let S::Round(r) = &x.section
            && i > 0
            && kind(rest[i - 1]) == "round"
        {
            rounds.push((x, r.of));
        } else {
            body.push(section(x, links));
        }
        if Some(i) == last {
            add_now = true;
        }
        if rest.get(i + 1).is_none_or(|n| kind(n) != kind(x)) {
            if !settled.is_empty() {
                let inner = html! { @for s in &settled { (section(s, links)) } };
                body.push(fold(&settled_word(&settled), settled.len(), inner));
            }
            if !rounds.is_empty() {
                let inner = html! { @for (r, _) in &rounds { (section(r, links)) } };
                body.push(fold(rounds[0].1.earlier(), rounds.len(), inner));
            }
            if add_now {
                body.push(row(&add_here));
            }
            (settled, rounds, add_now) = (Vec::new(), Vec::new(), false);
        }
    }
    let sb = web.and_then(|w| w.sandbox.as_ref());
    let files = web.map_or(&[][..], |w| &w.files);
    html! {
        div.page-head {
            h2 { (web.map_or("", |w| w.label)) }
            @if !own && let Some(i) = here {
                div.quiet.small { "The feature is at " a href=(at(Some(i))) { (stage_label(&p.card, i)) } }
            }
            @if let Some(w) = web { div.quiet.small { (w.about) } }
            @if let Some(status) = web.and_then(|w| w.status.as_ref()) { div.pstatus { (toned(status)) } }
        }
        @for x in &agents { (section(x, links)) }
        (actions(p, &buttons))
        @if web.is_some_and(|w| w.review_code) {
            div.buttons { a.button.primary href=(links.review) { "Review code" } }
        }
        @for b in body { (b) }
        @if let Some(sb) = sb.filter(|sb| !sb.pages.is_empty() || sb.log) {
            div.buttons {
                @for (name, url) in &sb.pages {
                    a.button href=(url) target="_blank" rel="noopener" { (name) }
                }
                @if sb.log {
                    a.button href=((links.doc)(crate::features::SANDBOX_LOG)) { "Show log" }
                }
            }
            @if !sb.pages.is_empty() {
                p.quiet.small { "Pages are on this machine's addresses: from another device, put each port on your tailnet with " code { "tailscale serve" } ". Terminals and app windows open on the desktop." }
            }
        }
        @if !files.is_empty() {
            h2 { "Latest files" }
            div.group {
                @for d in files {
                    @if d.read.is_some() {
                        details.file-row id=(format!("file-{}", encode(&d.name))) open[d.open] data-preserve-attr="open" {
                            summary.row { span { (d.name) } span.mark {} }
                            (doc(d, "doc", links))
                        }
                    } @else {
                        a.row href=((links.doc)(&d.name)) { span { (d.name) } span.chev { "›" } }
                    }
                }
            }
        }
    }
}

/// The stage's buttons, and its Send back with a comment.
fn actions(p: &TabPage, buttons: &[PhoneButton]) -> Markup {
    let web = match &p.web {
        Ok(web) => web,
        Err(why) => return html! { p.quiet.small { "Actions need gerdr: " (why) } },
    };
    if let Some(who) = &web.elsewhere {
        return html! { p.quiet.small { (who) " writes it: act there." } };
    }
    let back = web.send_back.as_ref();
    let lines = back.map_or(&[][..], |b| &b.comments);
    html! {
        (row(buttons))
        @if let Some(back) = back {
            details.sendback open[!lines.is_empty()] data-preserve-attr="open" id="sendback" {
                summary { "Send " (back.name.unwrap_or("it")) " back with a comment" }
                @if !lines.is_empty() {
                    div.small.quiet { (lines.len()) " line comment" (if lines.len() > 1 { "s go" } else { " goes" }) " with it:" }
                    ul.lines.small {
                        @for c in lines {
                            li {
                                @if let Some(line) = c.line { b { "line " (line) } " " span.quiet { (c.quote.as_deref().unwrap_or_default()) } br; }
                                (c.text)
                            }
                        }
                    }
                }
                textarea #backText rows="1" aria-label="What should change" placeholder="What should change" data-ignore-morph {}
                button data-sendback data-lines=(lines.len()) { "Send back" }
            }
        }
    }
}

/// A feature's history, folded: its last event in sight, the rest behind it.
fn history(list: &[Event], now: u64) -> Markup {
    let Some(first) = list.first() else {
        return html! { h2 { "History" } p.quiet.small { "Nothing yet." } };
    };
    let when = |e: &Event| ago(now, e.at);
    let earlier = list.len().saturating_sub(HISTORY_SHOWN);
    html! {
        details.fold.history-fold id="history" data-preserve-attr="open" {
            summary {
                h2 { "History " span.count { (list.len()) } }
                div.last.small { span.quiet { (when(first)) } " · " (first.what) }
            }
            ul.history {
                @for e in list.iter().take(HISTORY_SHOWN) { li { time { (when(e)) } (e.what) } }
            }
            @if earlier > 0 { p.quiet.small { (earlier) " earlier not shown here" } }
        }
    }
}

/// `POST /p/<project>/feature?do=<what>`: feature.js's press, ship, send
/// back, remove, restore or toast button, its JSON body with the feature's
/// `s`, passed to the old page's handler with the project.
pub(super) fn act(project: &str, query: &str, body: &[u8]) -> super::Reply {
    use super::removal;
    let what = parse_query(query).remove("do").unwrap_or_default();
    let (Some(does), Some(mut args)) = (Does::of(&what), super::Args::of(body)) else {
        return super::Reply::error(400, "Bad request");
    };
    let slug = args.text("s");
    let reply = match does {
        Does::Press => super::press(project, &slug, &args.rest()),
        Does::Ship => super::ship_press(project, &slug, args),
        Does::SendBack => super::send_back(project, &slug, &args.text("text")),
        Does::Remove => removal::remove(project, &slug, args.flag("confirm"), args.flag("force")),
        Does::Restore => removal::restore(project, &slug),
        Does::Button => super::toast_button(&args),
        Does::DocComment => super::doc_comment(project, &slug, &args.rest()),
        Does::DocApprove => {
            let name = args.text("f");
            super::doc_approve(project, &slug, &name, args.flag("confirm"))
        }
        Does::CodeReview => super::code_review(project, &slug, &args.rest()),
    };
    // A comment or a tick is no news of the flow's: its pages are drawn again now.
    super::flow_link::CHANGES.bump();
    reply
}

/// What a press of the feature tab does (`do=`).
enum Does {
    Press,
    Ship,
    SendBack,
    Remove,
    Restore,
    Button,
    DocComment,
    DocApprove,
    CodeReview,
}

impl Does {
    fn of(what: &str) -> Option<Self> {
        Some(match what {
            "press" => Self::Press,
            "ship" => Self::Ship,
            "send-back" => Self::SendBack,
            "remove" => Self::Remove,
            "restore" => Self::Restore,
            "button" => Self::Button,
            "doc-comment" => Self::DocComment,
            "doc-approve" => Self::DocApprove,
            "code-review" => Self::CodeReview,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::{ChoiceOf, FindingCard, FindingTag};
    use crate::features::PanelOutcome;
    use crate::features::phone_page::{DocReview, LineComment};

    fn pressed(label: &str, outcome: PanelOutcome, primary: bool) -> PhoneButton {
        PhoneButton::new(label, outcome, primary)
    }

    #[test]
    fn a_choice_shows_as_picks_the_taken_one_lit_not_primary() {
        let mut same = pressed("One agent", PanelOutcome::FreshFixes(false), true);
        (same.off, same.pick) = (true, true);
        let mut fresh = pressed("Agent per group", PanelOutcome::FreshFixes(true), false);
        fresh.pick = true;
        let html = row(&[same, fresh]).into_string();
        assert!(html.starts_with(r#"<div class="buttons picks">"#), "{html}");
        assert!(html.contains(r#"class="pick lit""#) && !html.contains("primary"), "{html}");
        // Plain buttons stay a plain row.
        let plain = row(&[pressed("Fix all open", PanelOutcome::Ship, true)]).into_string();
        assert!(plain.starts_with(r#"<div class="buttons"><button class="primary""#), "{plain}");
    }

    fn agent_path(p: &str) -> String {
        format!("/agent/{p}")
    }

    fn doc_path(d: &str) -> String {
        format!("/doc/{d}")
    }

    fn links() -> Links<'static> {
        Links { agent: &agent_path, doc: &doc_path, project: "p", slug: "s", review: "/review".into() }
    }

    fn node<'a>(label: &'a str, mark: &str, line: &'a str) -> Node<'a> {
        Node { label, line, mark: mark.into(), word: None, agent: "" }
    }

    #[test]
    fn its_rail_lights_the_stage_shown_and_links_each_stage() {
        let nodes = [node("Discover", "done", ""), node("Plan <x>", "current", "writing")];
        let html = rail(&nodes, None, Some(1), &|s| format!("/f?stage={}", s.unwrap())).into_string();
        assert!(html.contains(r#"class="node done" title="done" href="/f?stage=0""#), "{html}");
        assert!(html.contains(r#"class="node current pulse selected""#), "{html}");
        assert!(html.contains("Plan &lt;x&gt;"), "{html}");
        assert!(html.contains(r#"<div class="disc">✓</div>"#), "{html}");
        assert!(html.contains(r#"<div class="disc">2</div>"#), "{html}");
        assert_eq!(html.matches("class=\"join").count(), 1);
    }

    #[test]
    fn a_button_says_what_it_asks_and_why_it_is_held() {
        let mut asks = pressed("Send back", PanelOutcome::Ship, false);
        asks.asks = Some("What should change?");
        let asks = button(&asks, "").into_string();
        assert!(asks.contains(r#"data-press="Ship""#), "{asks}");
        assert!(asks.contains(r#"data-asks="What should change?" data-value="""#), "{asks}");
        assert!(asks.contains("Send back…"), "{asks}");
        let mut held = pressed("Mark passed", PanelOutcome::Ship, false);
        (held.off, held.why) = (true, Some("2 left".into()));
        let held_html = button(&held, "").into_string();
        assert!(held_html.contains(r#"class="held""#), "{held_html}");
        assert!(held_html.contains(r#"title="2 left" aria-disabled="true""#), "{held_html}");
        assert!(!held_html.contains("disabled>"), "{held_html}");
        let mut off = pressed("X", PanelOutcome::Ship, false);
        off.off = true;
        assert!(button(&off, "").into_string().contains(" disabled"));
        // Its key in its tooltip and for keys.js, never in its label.
        let mut keyed = pressed("Approve", PanelOutcome::Ship, false);
        keyed.key = Some("Ctrl+Enter");
        let keyed = button(&keyed, "").into_string();
        assert!(keyed.contains(r#"title="Ctrl+Enter""#) && keyed.contains("data-chord=\"{&quot;"), "{keyed}");
        assert!(keyed.contains(">Approve</button>"), "{keyed}");
        held.key = Some("Ctrl+Enter");
        assert!(button(&held, "").into_string().contains(r#"title="2 left (Ctrl+Enter)""#));
    }

    fn finding(title: &str, settled: Option<Settled>) -> S {
        S::Finding(FindingCard {
            tag: FindingTag::Passed,
            title: title.into(),
            state: String::new(),
            clock: String::new(),
            item: None,
            place: String::new(),
            body: String::new(),
            preview: Vec::new(),
            fix: String::new(),
            note: String::new(),
            comment: String::new(),
            comment_buttons: Vec::new(),
            head: 0,
            made: false,
            settled,
            collapsed: false,
            folds: false,
            stripe: None,
            field: None,
            field_hint: "",
            selected: false,
            buttons: Vec::new(),
            sheet: None,
        })
    }

    /// A feature's page of Verify holding `sections`.
    fn verify(sections: Vec<WebSection>) -> TabPage {
        let card = FeatureCard {
            project: "p".into(),
            project_name: "P".into(),
            slug: "s".into(),
            title: "S".into(),
            stage: "Verify",
            stages: vec![super::super::feature_tab::StageDot { label: "Verify", done: false, now: true }],
            waits: None,
            agents: Vec::new(),
            updated: 0,
            card: None,
        };
        let web = WebPage {
            stage: 0,
            label: "Verify",
            own: true,
            about: String::new(),
            status: None,
            sections,
            sandbox: None,
            buttons: Vec::new(),
            menu: Vec::new(),
            send_back: None,
            elsewhere: None,
            rail: Vec::new(),
            back: None,
            review_code: false,
            files: Vec::new(),
            asks: None,
        };
        TabPage::of(card, web)
    }

    #[test]
    fn settled_findings_fold_under_the_open_ones() {
        let passed = WebSection::of(finding("Passed one", Some(Settled::Passed)));
        let p = verify(vec![WebSection::of(finding("Open one", None)), passed]);
        let html = stage_page(&p, &|_| String::new(), &links()).into_string();
        let open = html.find("Open one").unwrap();
        let fold = html.find("Passed <span class=\"count\">1</span>").expect(&html);
        assert!(open < fold && fold < html.find("Passed one").unwrap(), "{html}");
    }

    #[test]
    fn skipped_checks_fold_as_skipped() {
        let skipped = finding("npm test", Some(Settled::Skipped));
        let html = stage_page(&verify(vec![WebSection::of(skipped)]), &|_| String::new(), &links()).into_string();
        assert!(html.contains("Skipped <span class=\"count\">1</span>"), "{html}");
    }

    #[test]
    fn earlier_rounds_fold_under_what_they_are() {
        let round = |of, label: &str| {
            WebSection::of(S::Round(crate::chrome::RoundCard {
                of,
                label: label.into(),
                dot: Dot::Done,
                state: CheckLine { text: String::new(), tone: crate::chrome::CheckTone::Note },
                meta: String::new(),
                asked: Vec::new(),
                fixes: Vec::new(),
                running: Vec::new(),
                changed: Vec::new(),
                groups: Vec::new(),
                open: false,
                nested: false,
                buttons: Vec::new(),
            }))
        };
        for (of, word) in [(RoundOf::Fixes, "Earlier fix rounds"), (RoundOf::Draft, "Earlier drafts")] {
            // Named by its kind, whatever its label says.
            let p = verify(vec![round(of, "Newest"), round(of, "Older")]);
            let html = stage_page(&p, &|_| String::new(), &links()).into_string();
            let fold = html.find(&format!("{word} <span class=\"count\">1</span>")).expect(&html);
            assert!(html.find("Newest").unwrap() < fold && fold < html.find("Older").unwrap(), "{html}");
        }
    }

    #[test]
    fn the_fixes_choice_says_an_agent_makes_each_group() {
        let html = section(&WebSection::of(S::AgentChoice { of: ChoiceOf::Fixes, fresh: true }), &links()).into_string();
        assert!(html.contains("makes each fix group") && !html.contains("each round"), "{html}");
    }

    fn agent(name: &str, status: &str, dot: Dot, tail: &[&str]) -> WebSection {
        WebSection::of(S::Agent {
            research: None,
            stage: crate::feature::Stage::Build,
            icon: crate::agents::icons::AgentIcon::Claude,
            name: name.into(),
            dot,
            status: status.into(),
            tail: tail.iter().map(|t| (*t).to_owned()).collect(),
            buttons: Vec::new(),
            picks: Vec::new(),
            model: None,
            effort: None,
            waits: false,
        })
    }

    #[test]
    fn an_agent_card_opens_its_agent_tab_and_shows_its_tail_plain() {
        let mut x = agent("Builder", "working", Dot::Working, &["a", "\u{1b}[31mred\u{1b}[0m <b>"]);
        x.pane = Some("w1:p2".into());
        let html = section(&x, &links()).into_string();
        assert!(html.contains(r#"<a class="open" href="/agent/w1:p2">"#), "{html}");
        assert!(html.contains("red &lt;b&gt;"), "{html}");
        assert!(html.contains("card agent tone-working"), "{html}");
    }

    #[test]
    fn a_doc_waiting_for_review_takes_comments_and_an_answer_links_its_doc() {
        let comment = LineComment {
            at: 2,
            first: Some(1),
            last: Some(1),
            under: vec!["1:1-1:3".into()],
            quote: Some("Hi".into()),
            text: "why <so>?".into(),
        };
        let d = WebDoc {
            name: "plan.md".into(),
            read: Some(Ok("<p data-sourcepos=\"1:1-1:3\">Hi</p>".into())),
            review: Some(DocReview { comments: vec![comment.clone()], own: 1, clear_ask: String::new() }),
            open: false,
        };
        // No file to read in a test: its HTML as sent, marked to take comments.
        let html = doc(&d, "doc", &links()).into_string();
        assert!(html.contains(r#"<article class="doc takes" data-doc="plan.md" data-add="Comment""#), "{html}");
        let c = line_comment(&comment).into_string();
        assert!(c.contains(r#"data-was="why &lt;so&gt;?""#), "{c}");
        assert!(c.contains("line 1 · Hi"), "{c}");
        assert!(c.contains(r#"<button data-comment-edit="2">Edit comment…</button>"#), "{c}");
        let mut x = agent("Planner", "done", Dot::Done, &[]);
        x.answer = Some("plan.md".into());
        let card = section(&x, &links()).into_string();
        assert!(card.contains(r#"<a class="open" href="/doc/plan.md">"#), "{card}");
    }

    #[test]
    fn a_finding_folds_only_what_it_has_and_clear_shows_with_comments() {
        let bare = WebSection::of(finding("Bare", None));
        let html = section(&bare, &links()).into_string();
        assert!(!html.contains("<details") && !html.contains("Your comment"), "{html}");
        assert!(!html.contains("<p></p>") && !html.contains(r#"<p class="quiet"></p>"#), "{html}");
        let mut said = finding("Said", None);
        if let S::Finding(c) = &mut said {
            c.comment = "Fix <it>".into();
        }
        let html = section(&WebSection::of(said), &links()).into_string();
        assert!(html.contains("<details") && html.contains("Your comment:</b> Fix &lt;it&gt;"), "{html}");
        let review = |own| DocReview { comments: Vec::new(), own, clear_ask: "Delete them?".into() };
        let page = |own| {
            let doc = WebDoc { name: "plan.md".into(), read: Some(Ok(String::new())), review: Some(review(own)), open: false };
            doc_page("Plan", "plan.md", &Ok(DocPage { doc, review_error: None }), "/back", &links()).into_string()
        };
        assert!(page(2).contains(r#"data-docact="clear" data-ask="Delete them?""#), "{}", page(2));
        assert!(!page(0).contains("data-docact=\"clear\""), "{}", page(0));
    }

    #[test]
    fn history_shows_its_last_event_folded_over_the_rest() {
        let e = |at, what: &str| Event { at, what: what.into() };
        let html = history(&[e(99, "Built <it>"), e(10, "Planned")], 100).into_string();
        assert!(html.contains("History <span class=\"count\">2</span>"), "{html}");
        assert!(html.contains("just now</span> · Built &lt;it&gt;"), "{html}");
        assert_eq!(history(&[], 0).into_string(), "<h2>History</h2><p class=\"quiet small\">Nothing yet.</p>");
    }

    #[test]
    fn only_its_own_acts_go_through() {
        assert_eq!(act("p", "do=settings", b"{}").status, 400);
        assert_eq!(act("p", "do=press", b"nope").status, 400);
    }
}

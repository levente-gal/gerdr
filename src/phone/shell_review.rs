//! A feature's Code review in its tab (`?code=1`): its files, each ticked
//! viewed or not, as gerdr's diff has them (`Request::DiffOf`, read by the
//! flow daemon); the file open (`&file=<key>`) shows its diff, long unchanged
//! runs folded, with the comments and findings at their lines. Its buttons
//! are the desktop review's. `feature.js` presses them, and comments on a
//! line pressed or a selection across lines.

use maud::{Markup, PreEscaped, html};

use super::flow_link;
use super::shell::keyed;
use super::shell_feature::{Links, button};
use crate::chrome::ReposButton;
use crate::feature::{Stage, viewed::Tick};
use crate::features::phone_page::PhoneButton;
use crate::features::stages::code_review::{key_of, stands_out};
use crate::features::stages::code_review_flow::{DiffPage, FileOpen, FindingOf, LineComment, Mark};

/// A run of unchanged lines this long folds, but its first and last few.
const FOLD_RUN: usize = 8;
const FOLD_KEEP: usize = 3;

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// The Code review of the feature `links` are of: `back` the stage page's
/// path, `now` that of the stage it is at, `to` the path with a file open
/// (none, all folded).
pub(super) fn page(
    links: &Links,
    open: Option<&str>,
    back: &str,
    now: &str,
    to: &dyn Fn(Option<&str>) -> String,
) -> Markup {
    let (project, slug) = (links.project, links.slug);
    let mut d = match flow_link::ask(crate::flow::ask::DiffOf {
        project: project.to_owned(),
        slug: slug.to_owned(),
        repo: None,
        file: None,
    })
    .map_err(String::from)
    {
        Ok(d) => d,
        Err(why) => return html! { a.back-link href=(back) { "‹ Back" } p.error { (why) } },
    };
    // The file open, with its hunks.
    let found = open.and_then(|key| {
        (d.repos.iter()).find_map(|r| {
            r.files.iter().find(|f| f.key == key).map(|f| (r.name.as_str(), f.path.as_str()))
        })
    });
    let hunks = found.and_then(|(repo, path)| {
        let x = flow_link::ask(crate::flow::ask::DiffOf { project: project.to_owned(), slug: slug.to_owned(), repo: Some(repo.to_owned()), file: Some(path.to_owned()) }).map_err(String::from).ok()?;
        let f = (x.repos.into_iter())
            .find(|r| r.name == repo)
            .and_then(|r| r.files.into_iter().find(|f| f.path == path))?;
        Some((f.binary, f.open?))
    });
    let comments = d.counts.comments;
    let free = d.locked.is_none();
    let fixes = d.buttons.iter().any(|b| b.button == ReposButton::PlanFixes);
    // Reopen waits on a stage gone on after it, as a desktop's says.
    if let Some(reopen) = d
        .buttons
        .iter_mut()
        .find(|b| b.button == ReposButton::Reopen)
    {
        let kept = flow_link::with_view(|v| v.stage_lock_warning(project, slug, Stage::CodeReview));
        reopen.refusal = kept.ok().flatten();
    }
    let many = d.repos.len() > 1;
    let pick = |fresh: bool, label: &str| {
        let lit = d.fresh_fixes == fresh;
        html! { button.lit[lit] data-rc-agent=(if fresh { "1" } else { "" }) disabled[lit] { (label) } }
    };
    html! {
        div.page-head {
            a.back-link href=(back) { "‹ " (d.title) }
            h2 { "Code review" }
            div.quiet.small { (d.state) }
            div.pstatus { (d.next) }
        }
        div.buttons.review-acts data-clear-ask=(crate::features::clear_ask(comments)) data-field="Your comment"
            data-add="Comment" data-delete-ask="Delete this comment?" data-delete="Delete"
            data-locked=[d.locked.as_deref()] {
            (buttons(&d, now, &(links.doc)(crate::feature::fix_round::FILE)))
            @if comments > 0 && free {
                @let (key, tip) = keyed(crate::git::repos::CLEAR_REVIEW_KEY, None);
                button data-rc="clear" data-chord=[key] title=[tip] { "Clear review" "…" }
            }
        }
        @if fixes {
            div.small.quiet { "Fixes go to" }
            div.buttons.picks { (pick(false, "One agent")) (pick(true, "Agent per group")) }
        }
        @if !d.general.is_empty() || !d.general_findings.is_empty() {
            h3 { "General comments" }
            @for x in &d.general { (comment(x, html! {}, free)) }
            @for x in &d.general_findings { (finding(x)) }
        }
        @if !d.off_diff.is_empty() {
            h3 { (crate::git::diff_view::OFF_DIFF) }
            @for (place, x) in &d.off_diff { div.where { (place) } (finding(x)) }
        }
        h3 { "Files " span.count { (d.counts.viewed) " of " (d.counts.files) " files viewed" } }
        div.group.review-files {
            @for r in &d.repos {
                @if many { h3 { (r.label) } }
                @if let Some(why) = &r.error { p.error.small { (why) } }
                @for f in &r.files {
                    @let key = f.key.as_str();
                    @let is_open = open == Some(key);
                    div.rfile.open[is_open] data-id=(key) data-repo=(r.name) data-path=(f.path) {
                        div.row {
                            input.viewed type="checkbox" data-key=(key) data-blob=(f.blob.as_deref().unwrap_or_default())
                                data-dirty=[f.dirty.then_some("1")] checked[f.tick == Tick::Yes]
                                title=[d.locked.as_deref().or(f.note.as_deref())] aria-label="Viewed" disabled[!free];
                            a.path href=(to((!is_open).then_some(key))) aria-expanded=(is_open) {
                                @match &f.orig {
                                    Some(o) => { (o) " → " (f.path) },
                                    None => (f.path),
                                }
                            }
                            span.small {
                                span.t-success { "+" (f.added) } " " span.t-error { "−" (f.removed) }
                                @if f.comments > 0 { " · " (plural(f.comments, "comment")) }
                                @if f.findings > 0 { " · " (plural(f.findings, "finding")) }
                                @if let Some(note) = &f.note { " · " span.t-warning { (note) } }
                            }
                        }
                        @if is_open {
                            @match &hunks {
                                Some((binary, x)) => (file_body(key, *binary, x, free)),
                                None => p.quiet.small { "Couldn't read its diff." },
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The buttons of diff `d`, those of a desktop's: the one to press next
/// first. Going to the stage it is at (`now`) and reading its fix plan
/// (`plan`) are links.
fn buttons(d: &DiffPage, now: &str, plan: &str) -> Markup {
    let comments = d.counts.comments;
    let mut all: Vec<_> = d.buttons.iter().collect();
    all.sort_by_key(|b| b.refusal.is_some() || !stands_out(b.button, comments));
    let review = d.stage == Some(Stage::CodeReview);
    html! {
        @for b in all {
            @if let ReposButton::GoOn | ReposButton::ReviewFixPlan = b.button {
                @let (key, tip) = keyed(key_of(b.button, review), None);
                a.button.primary href=(if b.button == ReposButton::GoOn { now } else { plan }) data-chord=[key] title=[tip] { (b.label) }
            } @else if let Some(b) = PhoneButton::of_diff(b, d.stage, comments) {
                (button(&b, ""))
            }
        }
    }
}

/// A comment of the review, with Edit and Delete while it takes them
/// (`free`); `extra` over its words.
fn comment(x: &LineComment, extra: Markup, free: bool) -> Markup {
    html! {
        div.line-comment data-was=(x.text) {
            (extra)
            div { (x.text) }
            @if free {
                div.buttons {
                    button data-rc-edit=(x.at) { "Edit comment" "…" }
                    button data-rc-delete=(x.at) { "Delete" }
                }
            }
        }
    }
}

/// A finding an agent made, at its place.
fn finding(x: &FindingOf) -> Markup {
    html! {
        div class=(format!("line-comment finding sev-{}", x.severity.label())) {
            div.where {
                b { (x.who) } " "
                @if x.yours { (x.id) }
                @else { (x.severity.label()) " · " (x.state.label()) " · " (x.id) }
            }
            div { (x.text) }
            @if let Some(note) = &x.note { div.quiet.small { "Your comment: " (note) } }
        }
    }
}

/// Where a comment is: its lines, and the first's words.
fn where_(x: &LineComment) -> Markup {
    let (Some(a), Some(b)) = (x.first, x.last) else {
        return html! {};
    };
    html! {
        div.where {
            @if a == b { "line " (a) } @else { "lines " (a) "–" (b) }
            @if let Some(q) = x.quote.as_deref().filter(|q| !q.is_empty()) { " · " (q) }
        }
    }
}

/// A file's diff (`binary`: not shown): its comments on the file, its hunks
/// with their lines (gerdr's coloured HTML), what is said at each line under
/// it; no comment button once it takes none (not `free`).
fn file_body(key: &str, binary: bool, x: &FileOpen, free: bool) -> Markup {
    let off: Vec<&LineComment> = x.comments.iter().filter(|y| y.on.is_none()).collect();
    html! {
        @if free { div.buttons { button data-rc-file { "Comment on file" "…" } } }
        @for y in off {
            @let place = if y.lines { "on lines no longer in the diff" } else { "on the file" };
            (comment(y, html! { div.where { (place) @if let Some(q) = y.quote.as_deref().filter(|q| !q.is_empty()) { " · " (q) } } }, free))
        }
        @if binary {
            p.quiet.small { "Binary file: not shown" }
        } @else if x.too_big {
            p.quiet.small { "Too big to show here: " (x.lines) " lines" }
        } @else {
            table.diff {
                @for (hi, h) in x.hunks.iter().enumerate() {
                    tr.hunk { td colspan="3" { "@@ " (h.context) } }
                    @let lines = &h.lines;
                    @let said = |li: usize| x.comments.iter().any(|y| y.on == Some((hi, li))) || x.findings.iter().any(|y| y.on == Some((hi, li)));
                    @let runs = folds(lines.iter().map(|l| l.mark == Mark::Context).collect(), &said);
                    @for (li, l) in lines.iter().enumerate() {
                        @if let Some((start, n)) = runs.iter().find(|(s, _)| *s == li) {
                            @let id = format!("{key}|{hi}|{start}");
                            tr.fold-row data-preserve-attr="hidden" data-fold=(id) {
                                td colspan="3" { button data-unfold=(id) { "⋯ " (n) " unchanged line" (if *n == 1 { "" } else { "s" }) } }
                            }
                        }
                        @let hidden = runs.iter().find(|(s, n)| (*s..s + n).contains(&li));
                        @let (k, sign) = match l.mark { Mark::Added => ("a", "+"), Mark::Removed => ("r", "−"), Mark::Context => ("c", " ") };
                        tr class=(format!("dl {k}")) data-k=(k) data-number=(l.number) data-t=(l.text)
                            hidden[hidden.is_some()] data-run=[hidden.map(|(s, _)| format!("{key}|{hi}|{s}"))]
                            data-preserve-attr=[hidden.map(|_| "hidden")] {
                            td.ln { (l.old.map(|n| n.to_string()).unwrap_or_default()) }
                            td.ln { (l.new.map(|n| n.to_string()).unwrap_or_default()) }
                            td.code { span.sign { (sign) } (PreEscaped(&l.html)) }
                        }
                        @let here: Vec<&LineComment> = x.comments.iter().filter(|y| y.on == Some((hi, li))).collect();
                        @let found: Vec<&FindingOf> = x.findings.iter().filter(|y| y.on == Some((hi, li))).collect();
                        @if !here.is_empty() || !found.is_empty() {
                            tr.said { td colspan="3" {
                                @for y in &here { (comment(y, where_(y), free)) }
                                @for y in &found { (finding(y)) }
                            } }
                        }
                    }
                }
            }
        }
    }
}

/// The runs of a hunk's lines hidden as folded (their first line and how
/// many): unchanged lines (`plain`), `FOLD_RUN` or more in a row with
/// nothing `said` at them, but their first and last `FOLD_KEEP`.
fn folds(plain: Vec<bool>, said: &dyn Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < plain.len() {
        let mut j = i;
        while j < plain.len() && plain[j] && !said(j) {
            j += 1;
        }
        if j - i >= FOLD_RUN {
            out.push((i + FOLD_KEEP, j - i - 2 * FOLD_KEEP));
        }
        i = if j > i { j } else { i + 1 };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_unchanged_runs_fold_but_where_something_is_said() {
        let plain = |n: usize| vec![true; n];
        assert_eq!(folds(plain(10), &|_| false), vec![(3, 4)]);
        assert_eq!(folds(plain(7), &|_| false), vec![]);
        // A comment at line 5 splits the run: neither half is long enough.
        assert_eq!(folds(plain(10), &|l| l == 5), vec![]);
        let mut mixed = plain(9);
        mixed[0] = false;
        assert_eq!(folds(mixed, &|_| false), vec![(4, 2)]);
    }

    /// The page's buttons are the desktop diff's, wherever the feature is.
    #[test]
    fn its_buttons_are_the_desktops_at_every_stage() {
        use crate::features::stages::code_review::{FeatureOf, RepoOf};
        use crate::features::stages::code_review_flow::diff_page;
        use crate::git::repos::review::{Comment, Review};
        let shown = |stage: Stage, ready: bool, posts: bool, own: usize| {
            let fe = FeatureOf {
                stage: Some(stage),
                ready,
                posts,
                repos: vec![RepoOf::default()],
                ..FeatureOf::default()
            };
            let comments = vec![
                Comment {
                    text: "Name it".into(),
                    ..Comment::default()
                };
                own
            ];
            let d = diff_page(
                &fe,
                &Review {
                    comments,
                    ..Review::default()
                },
                None,
            );
            let html = buttons(&d, "/now", "/plan").into_string();
            let words = (html.split('<').skip(1))
                .filter_map(|x| x.split_once('>'))
                .filter(|(tag, _)| !tag.starts_with('/'))
                .map(|(tag, word)| match tag {
                    t if t.contains("held") => format!("({word})"),
                    t if t.contains("primary") => format!("*{word}*"),
                    _ => word.to_owned(),
                })
                .collect::<Vec<_>>();
            (words.join(" "), html)
        };
        let words = |stage, ready, posts, own| shown(stage, ready, posts, own).0;
        assert_eq!(words(Stage::Build, false, false, 0), "");
        assert_eq!(words(Stage::AiReview, false, false, 0), "");
        assert_eq!(words(Stage::AiReview, true, false, 0), "Add comment…");
        let review = Stage::CodeReview;
        assert_eq!(
            words(review, true, false, 0),
            "*Approve* Add comment… (Make fixes) (Plan fixes)"
        );
        assert_eq!(
            words(review, true, false, 1),
            "*Plan fixes* Add comment… Make fixes (Approve)"
        );
        assert_eq!(words(review, true, true, 1), "*Approve* Add comment…");
        let (done, html) = shown(Stage::ManualTest, true, false, 0);
        assert_eq!(done, "*Go to Manual test* Reopen");
        assert!(html.contains(r#"href="/now""#), "{html}");
        // A fix round's plan waiting: only that, and no word of Approve.
        let round = FeatureOf {
            stage: Some(review),
            round: Some((
                crate::feature::fix_round::FixPhase::Ready,
                "Fix round 1".into(),
            )),
            ..FeatureOf::default()
        };
        let d = diff_page(&round, &Review::default(), None);
        let html = buttons(&d, "/now", "/plan").into_string();
        assert!(
            html.contains(r#"href="/plan""#) && html.ends_with("Review fix plan</a>"),
            "{html}"
        );
        assert!(d.next.starts_with("A fix plan is open"), "{}", d.next);
        // Greyed, it says why, and its press goes: gerdr answers.
        let (_, html) = shown(review, true, false, 0);
        assert!(
            html.contains("Add a comment first (") && !html.contains("disabled "),
            "{html}"
        );
    }

    #[test]
    fn a_file_shows_its_lines_and_what_is_said_at_them() {
        use crate::features::stages::code_review_flow::{Hunk, HunkLine};
        let lines: Vec<HunkLine> = (0..10)
            .map(|i| HunkLine {
                mark: if i == 9 { Mark::Added } else { Mark::Context },
                old: Some(i + 1),
                new: Some(i + 1),
                number: i + 1,
                text: "x".into(),
                html: "<span class=\"c-keyword\">fn</span>".into(),
            })
            .collect();
        let x = FileOpen {
            hunks: vec![Hunk { context: "fn main()".into(), lines }],
            comments: vec![LineComment {
                at: 4,
                on: Some((0, 9)),
                first: Some(10),
                last: Some(10),
                lines: true,
                quote: Some("x".into()),
                text: "why <this>?".into(),
            }],
            ..FileOpen::default()
        };
        let html = file_body("r/a.rs", false, &x, true).into_string();
        assert!(
            html.contains(r#"<button data-unfold="r/a.rs|0|3">⋯ 3 unchanged lines</button>"#),
            "{html}"
        );
        assert!(
            html.contains(r#"hidden data-run="r/a.rs|0|3" data-preserve-attr="hidden""#),
            "{html}"
        );
        assert!(
            html.contains(r#"<span class="c-keyword">fn</span>"#),
            "{html}"
        );
        assert!(html.contains("why &lt;this&gt;?"), "{html}");
        assert!(html.contains(r#"<button data-rc-edit="4">Edit comment…</button>"#), "{html}");
        assert!(html.contains("line 10 · x"), "{html}");
        // Once it takes no comments, they only read.
        let html = file_body("r/a.rs", false, &x, false).into_string();
        assert!(
            html.contains("why &lt;this&gt;?") && !html.contains("omment…"),
            "{html}"
        );
    }
}

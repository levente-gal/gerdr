//! A feature's Code review in its tab (`?code=1`): its files, each ticked
//! viewed or not, as gerdr's diff has them (`Request::DiffOf`, read by the
//! flow daemon); the file open (`&file=<key>`) shows its diff, long unchanged
//! runs folded, with the comments and findings at their lines. Its buttons
//! are the desktop review's. `feature.js` presses them, and comments on a
//! line pressed or a selection across lines.

use maud::{Markup, PreEscaped, html};

use super::flow_link;
use super::shell::keyed;
use crate::feature::viewed::Tick;
use crate::features::stages::code_review_flow::{FileOpen, FindingOf, LineComment, Mark};
use crate::git::worktrees::diff;

/// A run of unchanged lines this long folds, but its first and last few.
const FOLD_RUN: usize = 8;
const FOLD_KEEP: usize = 3;

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// The Code review of feature `slug`: `back` the stage page's path, `to`
/// the path with a file open (none, all folded).
pub(super) fn page(project: &str, slug: &str, open: Option<&str>, back: &str, to: &dyn Fn(Option<&str>) -> String) -> Markup {
    let d = match flow_link::ask(crate::flow::ask::DiffOf { project: project.to_owned(), slug: slug.to_owned(), repo: None, file: None }).map_err(String::from) {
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
    let fixes = comments > 0 && !d.posts;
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
            data-add="Comment" data-general-field="What should change?"
            data-delete-ask="Delete this comment?" data-delete="Delete" {
            // The keys of the desktop's code review.
            @let (key, tip) = keyed(diff::APPROVE_KEY, d.refusal.as_deref());
            button.primary[d.approve].held[!d.approve] data-rc="approve" data-chord=[key] title=[tip] { "Approve" }
            @if fixes {
                @let (key, tip) = keyed(diff::SEND_BACK_KEY, None);
                button data-rc="plan" data-chord=[key] title=[tip] { "Plan fixes" }
                @let (key, tip) = keyed(diff::MAKE_COMMENT_FIXES_KEY, None);
                button data-rc="make" data-chord=[key] title=[tip] { "Make fixes" }
            }
            @let (key, tip) = keyed(crate::git::diff_view::button_chord(crate::chrome::ReposButton::CommentFile), None);
            button data-rc="general" data-chord=[key] title=[tip] { "Add comment" "…" }
            @if comments > 0 {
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
            @for x in &d.general { (comment(x, html! {})) }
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
                                title=[f.note.as_deref()] aria-label="Viewed";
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
                                Some((binary, x)) => (file_body(key, *binary, x)),
                                None => p.quiet.small { "Couldn't read its diff." },
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A comment of the review, with Edit and Delete; `extra` over its words.
fn comment(x: &LineComment, extra: Markup) -> Markup {
    html! {
        div.line-comment data-was=(x.text) {
            (extra)
            div { (x.text) }
            div.buttons {
                button data-rc-edit=(x.at) { "Edit comment" "…" }
                button data-rc-delete=(x.at) { "Delete" }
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
/// with their lines (gerdr's coloured HTML), what is said at each line under it.
fn file_body(key: &str, binary: bool, x: &FileOpen) -> Markup {
    let off: Vec<&LineComment> = x.comments.iter().filter(|y| y.on.is_none()).collect();
    html! {
        div.buttons { button data-rc-file { "Comment on file" "…" } }
        @for y in off {
            @let place = if y.lines { "on lines no longer in the diff" } else { "on the file" };
            (comment(y, html! { div.where { (place) @if let Some(q) = y.quote.as_deref().filter(|q| !q.is_empty()) { " · " (q) } } }))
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
                                @for y in &here { (comment(y, where_(y))) }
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
        let html = file_body("r/a.rs", false, &x).into_string();
        assert!(html.contains(r#"<button data-unfold="r/a.rs|0|3">⋯ 3 unchanged lines</button>"#), "{html}");
        assert!(html.contains(r#"hidden data-run="r/a.rs|0|3" data-preserve-attr="hidden""#), "{html}");
        assert!(html.contains(r#"<span class="c-keyword">fn</span>"#), "{html}");
        assert!(html.contains("why &lt;this&gt;?"), "{html}");
        assert!(html.contains(r#"<button data-rc-edit="4">Edit comment…</button>"#), "{html}");
        assert!(html.contains("line 10 · x"), "{html}");
    }
}

//! A feature's Code review in its tab (`?code=1`): its files, each ticked
//! viewed or not, as gerdr's diff has them (`/api/diff`, read by the flow
//! daemon); the file open (`&file=<key>`) shows its diff, long unchanged
//! runs folded, with the comments and findings at their lines. Its buttons
//! are the desktop review's. `feature.js` presses them, and comments on a
//! line pressed or a selection across lines.

use maud::{Markup, PreEscaped, html};
use serde_json::Value;

use super::shell::{keyed, text};
use crate::git::worktrees::diff;

/// A run of unchanged lines this long folds, but its first and last few.
const FOLD_RUN: usize = 8;
const FOLD_KEEP: usize = 3;

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn plural(n: u64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// The Code review of feature `slug`: `back` the stage page's path, `to`
/// the path with a file open (none, all folded).
pub(super) fn page(project: &str, slug: &str, open: Option<&str>, back: &str, to: &dyn Fn(Option<&str>) -> String) -> Markup {
    let reply = super::diff(project, slug, "", "");
    let d: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    if reply.status != 200 {
        return html! { a.back-link href=(back) { "‹ Back" } p.error { (text(&d["error"])) } };
    }
    // The file open, with its hunks.
    let found = open.and_then(|key| {
        (list(&d["repos"]).iter()).find_map(|r| {
            list(&r["files"]).iter().find(|f| f["key"] == key).map(|f| (text(&r["name"]), text(&f["path"])))
        })
    });
    let hunks = found.and_then(|(repo, path)| {
        let reply = super::diff(project, slug, repo, path);
        let x: Value = serde_json::from_slice(&reply.body).ok()?;
        (list(&x["repos"]).iter())
            .find(|r| r["name"] == repo)
            .and_then(|r| list(&r["files"]).iter().find(|f| f["path"] == path).cloned())
    });
    let w = &d["words"];
    let c = &d["counts"];
    let comments = c["comments"].as_u64().unwrap_or(0);
    let fixes = comments > 0 && d["posts"] != true;
    let many = list(&d["repos"]).len() > 1;
    let pick = |fresh: bool, label: &str| {
        let lit = d["fresh_fixes"] == fresh;
        html! { button.lit[lit] data-rc-agent=(if fresh { "1" } else { "" }) disabled[lit] { (label) } }
    };
    html! {
        div.page-head {
            a.back-link href=(back) { "‹ " (text(&d["title"])) }
            h2 { "Code review" }
            div.quiet.small { (text(&d["state"])) }
            div.pstatus { (text(&d["next"])) }
        }
        div.buttons.review-acts data-clear-ask=(text(&w["clearAsk"])) data-field=(text(&w["field"]))
            data-add=(text(&w["add"])) data-general-field=(text(&w["generalField"]))
            data-delete-ask=(text(&w["deleteAsk"])) data-delete=(text(&w["delete"])) {
            // The keys of the desktop's code review.
            @let (key, tip) = keyed(diff::APPROVE_KEY, d["refusal"].as_str());
            button.primary[d["approve"] == true].held[d["approve"] != true] data-rc="approve" data-chord=[key] title=[tip] { "Approve" }
            @if fixes {
                @let (key, tip) = keyed(diff::SEND_BACK_KEY, None);
                button data-rc="plan" data-chord=[key] title=[tip] { "Plan fixes" }
                @let (key, tip) = keyed(diff::MAKE_COMMENT_FIXES_KEY, None);
                button data-rc="make" data-chord=[key] title=[tip] { "Make fixes" }
            }
            @let (key, tip) = keyed(crate::git::diff_view::button_chord(crate::chrome::ReposButton::CommentFile), None);
            button data-rc="general" data-chord=[key] title=[tip] { (text(&w["general"])) "…" }
            @if comments > 0 {
                @let (key, tip) = keyed(crate::git::repos::CLEAR_REVIEW_KEY, None);
                button data-rc="clear" data-chord=[key] title=[tip] { (text(&w["clear"])) "…" }
            }
        }
        @if fixes {
            div.small.quiet { "Fixes go to" }
            div.buttons.picks { (pick(false, "Same agent")) (pick(true, "Fresh agent")) }
        }
        @if !list(&d["general"]).is_empty() || !list(&d["general_findings"]).is_empty() {
            h3 { "General comments" }
            @for x in list(&d["general"]) { (comment(x, w, html! {})) }
            @for x in list(&d["general_findings"]) { (finding(x)) }
        }
        @if !list(&d["off_diff"]).is_empty() {
            h3 { (text(&d["off_diff_head"])) }
            @for x in list(&d["off_diff"]) { div.where { (text(&x["place"])) } (finding(x)) }
        }
        h3 { "Files " span.count { (c["viewed"].as_u64().unwrap_or(0)) " of " (c["files"].as_u64().unwrap_or(0)) " files viewed" } }
        div.group.review-files {
            @for r in list(&d["repos"]) {
                @if many { h3 { (text(&r["label"])) } }
                @if let Some(why) = r["error"].as_str() { p.error.small { (why) } }
                @for f in list(&r["files"]) {
                    @let key = text(&f["key"]);
                    @let is_open = open == Some(key);
                    div.rfile.open[is_open] data-id=(key) data-repo=(text(&r["name"])) data-path=(text(&f["path"])) {
                        div.row {
                            input.viewed type="checkbox" data-key=(key) data-blob=(text(&f["blob"]))
                                data-dirty=[(f["dirty"] == true).then_some("1")] checked[f["tick"] == "yes"]
                                title=[f["note"].as_str()] aria-label="Viewed";
                            a.path href=(to((!is_open).then_some(key))) aria-expanded=(is_open) {
                                @match f["orig"].as_str() {
                                    Some(o) => { (o) " → " (text(&f["path"])) },
                                    None => (text(&f["path"])),
                                }
                            }
                            span.small {
                                span.t-success { "+" (f["added"]) } " " span.t-error { "−" (f["removed"]) }
                                @if let Some(n) = f["comments"].as_u64().filter(|n| *n > 0) { " · " (plural(n, "comment")) }
                                @if let Some(n) = f["findings"].as_u64().filter(|n| *n > 0) { " · " (plural(n, "finding")) }
                                @if let Some(note) = f["note"].as_str() { " · " span.t-warning { (note) } }
                            }
                        }
                        @if is_open {
                            @match &hunks {
                                Some(x) => (file_body(key, x, w)),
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
fn comment(x: &Value, w: &Value, extra: Markup) -> Markup {
    html! {
        div.line-comment data-was=(text(&x["text"])) {
            (extra)
            div { (text(&x["text"])) }
            div.buttons {
                button data-rc-edit=(x["at"]) { (text(&w["edit"])) "…" }
                button data-rc-delete=(x["at"]) { (text(&w["delete"])) }
            }
        }
    }
}

/// A finding an agent made, at its place.
fn finding(x: &Value) -> Markup {
    html! {
        div class=(format!("line-comment finding sev-{}", text(&x["severity"]))) {
            div.where {
                b { (text(&x["who"])) } " "
                @if x["yours"] == true { (text(&x["id"])) }
                @else { (text(&x["severity"])) " · " (text(&x["state"])) " · " (text(&x["id"])) }
            }
            div { (text(&x["text"])) }
            @if let Some(note) = x["note"].as_str() { div.quiet.small { "Your comment: " (note) } }
        }
    }
}

/// Where a comment is: its lines, and the first's words.
fn where_(x: &Value) -> Markup {
    let (Some(a), Some(b)) = (x["first"].as_u64(), x["last"].as_u64()) else {
        return html! {};
    };
    html! {
        div.where {
            @if a == b { "line " (a) } @else { "lines " (a) "–" (b) }
            @if let Some(q) = x["quote"].as_str().filter(|q| !q.is_empty()) { " · " (q) }
        }
    }
}

/// A file's diff: its comments on the file, its hunks with their lines
/// (gerdr's coloured HTML), what is said at each line under it.
fn file_body(key: &str, x: &Value, w: &Value) -> Markup {
    let at = |y: &Value, h: usize, l: usize| y["on"]["hunk"] == h && y["on"]["line"] == l;
    let off: Vec<&Value> = list(&x["comments"]).iter().filter(|y| y["on"].is_null()).collect();
    html! {
        div.buttons { button data-rc-file { (text(&w["file"])) "…" } }
        @for y in off {
            @let place = if y["lines"].as_array().is_some_and(|l| !l.is_empty()) { "on lines no longer in the diff" } else { "on the file" };
            (comment(y, w, html! { div.where { (place) @if let Some(q) = y["quote"].as_str().filter(|q| !q.is_empty()) { " · " (q) } } }))
        }
        @if x["binary"] == true {
            p.quiet.small { "Binary file: not shown" }
        } @else if x["too_big"] == true {
            p.quiet.small { "Too big to show here: " (x["lines"]) " lines" }
        } @else {
            table.diff {
                @for (hi, h) in list(&x["hunks"]).iter().enumerate() {
                    tr.hunk { td colspan="3" { "@@ " (text(&h["context"])) } }
                    @let lines = list(&h["lines"]);
                    @let said = |li: usize| list(&x["comments"]).iter().chain(list(&x["findings"])).any(|y| at(y, hi, li));
                    @let runs = folds(lines.iter().map(|l| l["k"] == "c").collect(), &said);
                    @for (li, l) in lines.iter().enumerate() {
                        @if let Some((start, n)) = runs.iter().find(|(s, _)| *s == li) {
                            @let id = format!("{key}|{hi}|{start}");
                            tr.fold-row data-preserve-attr="hidden" data-fold=(id) {
                                td colspan="3" { button data-unfold=(id) { "⋯ " (n) " unchanged line" (if *n == 1 { "" } else { "s" }) } }
                            }
                        }
                        @let hidden = runs.iter().find(|(s, n)| (*s..s + n).contains(&li));
                        @let k = text(&l["k"]);
                        @let sign = match k { "a" => "+", "r" => "−", _ => " " };
                        tr class=(format!("dl {k}")) data-k=(k) data-number=(l["number"]) data-t=(text(&l["t"]))
                            hidden[hidden.is_some()] data-run=[hidden.map(|(s, _)| format!("{key}|{hi}|{s}"))]
                            data-preserve-attr=[hidden.map(|_| "hidden")] {
                            td.ln { (l["o"].as_u64().map(|n| n.to_string()).unwrap_or_default()) }
                            td.ln { (l["n"].as_u64().map(|n| n.to_string()).unwrap_or_default()) }
                            td.code { span.sign { (sign) } (PreEscaped(text(&l["h"]))) }
                        }
                        @let here: Vec<&Value> = list(&x["comments"]).iter().filter(|y| at(y, hi, li)).collect();
                        @let found: Vec<&Value> = list(&x["findings"]).iter().filter(|y| at(y, hi, li)).collect();
                        @if !here.is_empty() || !found.is_empty() {
                            tr.said { td colspan="3" {
                                @for y in &here { (comment(y, w, where_(y))) }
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
    use serde_json::json;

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
        let lines: Vec<Value> = (0..10)
            .map(|i| json!({ "k": if i == 9 { "a" } else { "c" }, "o": i + 1, "n": i + 1, "number": i + 1, "t": "x", "h": "<span class=\"c-keyword\">fn</span>" }))
            .collect();
        let x = json!({ "hunks": [{ "context": "fn main()", "lines": lines }],
            "comments": [{ "on": { "hunk": 0, "line": 9 }, "at": 4, "text": "why <this>?", "first": 10, "last": 10, "quote": "x" }],
            "findings": [] });
        let w = json!({ "edit": "Edit comment", "delete": "Delete", "file": "Comment on file" });
        let html = file_body("r/a.rs", &x, &w).into_string();
        assert!(html.contains(r#"<button data-unfold="r/a.rs|0|3">⋯ 3 unchanged lines</button>"#), "{html}");
        assert!(html.contains(r#"hidden data-run="r/a.rs|0|3" data-preserve-attr="hidden""#), "{html}");
        assert!(html.contains(r#"<span class="c-keyword">fn</span>"#), "{html}");
        assert!(html.contains("why &lt;this&gt;?"), "{html}");
        assert!(html.contains(r#"<button data-rc-edit="4">Edit comment…</button>"#), "{html}");
        assert!(html.contains("line 10 · x"), "{html}");
    }
}

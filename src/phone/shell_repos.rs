//! The phone's git tab: each repository of the project, where it stands,
//! pull, push, a new branch, switching, committing all its changes, and
//! those changes as a read-only diff (`repos`). Lighter than a window's
//! panel (`git_tab`): no tree, keys, stashes or log. Its presses go to
//! `/api/repo` (`git.js`).

use maud::{Markup, PreEscaped, html};
use serde_json::Value;

use super::{encode, repos, shell::text};

/// The tab of project `id`, read now.
// shortcut: every redraw reads each repository's diffs again; a phone page
// with many big repositories wants them read only when opened.
pub(super) fn tab(id: &str) -> Markup {
    match repos::names(id) {
        Err(why) => html! { p.error { "Couldn't find the repositories: " (why) } },
        Ok(names) if names.is_empty() => html! { p.quiet { "No repositories" } },
        Ok(names) => html! {
            div.repos-light data-p=(id) {
                @for name in &names {
                    @match repos::read(id, name, None) {
                        Ok(repo) => (repo_html(id, &repo)),
                        Err(_) => section.card.repo { h3 { (name) } p.error { "Couldn't read it" } },
                    }
                }
                p.quiet.small { "Stash or discard in a gerdr window." }
            }
        },
    }
}

/// Where a repository stands, in a line: its branch, what to push and
/// pull, its changed files, an operation stopped half-way.
fn state(r: &Value) -> String {
    if let Some(e) = r["error"].as_str() {
        return e.to_owned();
    }
    let n = |k: &str| r[k].as_u64().unwrap_or(0);
    let plural = |n: u64, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let branch = r["branch"].as_str();
    [
        Some(branch.map_or("on no branch".to_owned(), |b| format!("on {b}"))),
        r["op"].as_str().map(|op| format!("{op} stopped half-way")),
        (n("ahead") > 0).then(|| format!("{} to push", n("ahead"))),
        (n("behind") > 0).then(|| format!("{} to pull", n("behind"))),
        (r["upstream"].is_null() && branch.is_some()).then(|| "no upstream".to_owned()),
        (n("changes") > 0).then(|| plural(n("changes"), "changed file")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

fn repo_html(id: &str, r: &Value) -> Markup {
    let name = text(&r["name"]);
    let files = r["files"].as_array().cloned().unwrap_or_default();
    let branches = r["branches"].as_array().cloned().unwrap_or_default();
    let key = format!("{}/{}", encode(id), encode(name));
    html! {
        details.card.repo id=(format!("repo-{key}")) data-preserve-attr="open" {
            summary { strong { (name) } " " span.quiet.small { (state(r)) } }
            p.quiet.small { (text(&r["folder"])) }
            div.buttons {
                @if !r["upstream"].is_null() { button type="button" data-repo="pull" data-r=(name) { "Pull" } }
                @if !r["branch"].is_null() && !r["remote"].is_null() {
                    button type="button" data-repo="push" data-r=(name) { "Push…" }
                }
                button type="button" data-repo="create" data-r=(name) { "New branch…" }
            }
            @if !files.is_empty() {
                form.form.commit data-commit=(name) {
                    // What is typed stays while the tab redraws.
                    div id=(format!("msg-{key}")) data-ignore-morph {
                        textarea name="msg" rows="2" placeholder="Commit message" aria-label="Commit message" {}
                    }
                    div.buttons { button.primary { "Commit all" } }
                }
            }
            h4 { "Changes " span.count { (files.len()) } }
            @if files.is_empty() {
                p.quiet { "No uncommitted changes." }
            } @else {
                div.group.review-files {
                    @for f in &files { (file_html(&key, f)) }
                }
            }
            h4 { "Branches " span.count { (branches.len()) } }
            div.group {
                @for b in &branches {
                    div.row {
                        span {
                            (text(&b["name"]))
                            @if b["remote"] == true { " " span.quiet.small { (r["remote"].as_str().unwrap_or("remote")) } }
                        }
                        @if b["here"] == true {
                            span.quiet.small { "checked out" }
                        } @else {
                            button type="button" data-repo="switch" data-r=(name) data-branch=(text(&b["name"])) { "Switch" }
                        }
                    }
                }
            }
        }
    }
}

fn file_html(key: &str, f: &Value) -> Markup {
    let path = text(&f["path"]);
    let shown = match f["orig"].as_str() {
        Some(orig) => format!("{orig} → {path}"),
        None => path.to_owned(),
    };
    html! {
        details.rfile.repo-file id=(format!("file-{key}/{}", encode(path))) data-preserve-attr="open" {
            summary.row {
                span.path { (shown) }
                span.small {
                    (text(&f["code"])) " "
                    span.t-success { "+" (f["added"]) } " "
                    span.t-error { "−" (f["removed"]) }
                }
            }
            @for note in f["notes"].as_array().into_iter().flatten() {
                p.quiet.small { (text(note)) }
            }
            @if f["binary"] == true {
                p.quiet.small { "Binary file: not shown" }
            } @else if f["too_big"] == true {
                p.quiet.small { "Too big to show here: " (f["lines"]) " lines" }
            } @else {
                table.diff {
                    @for h in f["hunks"].as_array().into_iter().flatten() {
                        tr.hunk { td colspan="3" { "@@ " (text(&h["context"])) } }
                        @for l in h["lines"].as_array().into_iter().flatten() {
                            @let k = text(&l["k"]);
                            @let sign = match k { "a" => "+", "r" => "−", _ => " " };
                            tr class=(format!("dl {k}")) {
                                td.ln { (l["o"].as_u64().map(|n| n.to_string()).unwrap_or_default()) }
                                td.ln { (l["n"].as_u64().map(|n| n.to_string()).unwrap_or_default()) }
                                td.code { span.sign { (sign) } (PreEscaped(text(&l["h"]))) }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_repository_shows_its_state_actions_changes_and_branches() {
        let r = json!({
            "name": "api<1>", "folder": "~/w/api", "branch": "main", "upstream": "origin/main",
            "ahead": 2, "behind": 0, "changes": 1, "op": null, "remote": "origin",
            "files": [{ "path": "a<b>.rs", "orig": null, "code": "M", "added": 1, "removed": 0,
                "binary": false, "too_big": false, "notes": [],
                "hunks": [{ "context": "fn x", "lines": [{ "k": "a", "o": null, "n": 3, "h": "<span>y</span>" }] }] }],
            "branches": [{ "name": "main", "remote": false, "here": true }, { "name": "feat", "remote": true, "here": false }],
        });
        assert_eq!(state(&r), "on main · 2 to push · 1 changed file");
        let html = repo_html("p", &r).into_string();
        assert!(html.contains("<strong>api&lt;1&gt;</strong>"), "{html}");
        assert!(html.contains(r#"data-repo="pull""#) && html.contains(r#"data-repo="push""#), "{html}");
        assert!(html.contains(r#"data-commit="api&lt;1&gt;""#) && html.contains("data-ignore-morph"), "{html}");
        assert!(html.contains("a&lt;b&gt;.rs") && html.contains("<span>y</span>"), "{html}");
        assert!(html.contains(r#"data-branch="feat""#) && html.contains("checked out"), "{html}");
        // Nothing to commit: no form; no upstream: no pull.
        let clean = json!({ "name": "web", "branch": "x", "upstream": null, "remote": null, "files": [], "branches": [] });
        let html = repo_html("p", &clean).into_string();
        assert!(!html.contains("data-commit") && !html.contains(r#"data-repo="pull""#), "{html}");
        assert!(!html.contains(r#"data-repo="push""#) && html.contains("No uncommitted changes."), "{html}");
        assert_eq!(state(&clean), "on x · no upstream");
    }
}

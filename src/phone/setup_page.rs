//! A new project with its home repository, on the web (ADR 0027): the
//! form at `/home-new`, then the setup at `/setup/<id>`: its review to
//! change and start, its steps, a failure to go on from, the files to copy
//! once done. The flow daemon does the work (`home.rs`); the page shows
//! where it stands, read again each beat. home.js posts its presses to
//! `/home?do=…`.

use maud::{Markup, html};
use serde_json::Value;

use super::home_page::{page, read};
use super::shell::{Region, listen, text};
use super::{Reply, encode};

/// `GET /home-new`: what the new project is called, where it goes, and
/// its repositories; nothing is written until Start on the next page.
pub(super) fn new_form() -> Reply {
    let body = html! {
        main.home {
            form #homenf .form.card {
                label { "Name" input name="name" autocomplete="off"; }
                label {
                    "Folder " span.quiet { "(optional)" }
                    input name="folder" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="~/name-ai-setup";
                }
                label {
                    "Repositories " span.quiet { "(a line each: an address or owner/repo to clone, or a name for a new one)" }
                    textarea name="repos" rows="4" autocapitalize="off" spellcheck="false" {}
                }
                div.buttons { button.primary { "Look" } }
            }
            p.quiet.small {
                "The home is a git repository holding the project's repositories, its shared settings \
                 (.gerdr/project.toml) and an AGENTS.md. You review all of it next."
            }
        }
    };
    let html = page("New project", None, Some(("/", "gerdr")), body);
    Reply::ok("text/html; charset=utf-8", html.into_string())
}

/// `GET /setup/<id>`: project `id`'s home setup as it stands, kept so.
pub(super) fn get(id: &str) -> Reply {
    let d = read(super::home::page(id)).unwrap_or_default();
    let back = if d["project"].as_bool() == Some(true) { format!("/p/{}", encode(id)) } else { "/".into() };
    let init = listen(&format!("/events?setup={}", encode(id)));
    let body = html! { (setup(id, &d)) };
    let html = page("Home repository", Some(&init), Some((&back, "Back")), body);
    let mut reply = Reply::ok("text/html; charset=utf-8", html.into_string());
    reply.eval = true;
    reply
}

/// The setup page's one region, read now.
pub(super) fn regions(id: &str) -> Vec<Region> {
    let d = read(super::home::page(id)).unwrap_or_default();
    vec![Region { id: "setup", html: setup(id, &d) }]
}

fn setup(id: &str, d: &Value) -> Markup {
    let state = text(&d["state"]);
    let dismiss = html! { button type="button" data-home="dismiss" { "Dismiss" } };
    html! {
        main #setup .home data-project=(id) {
            // Drawn with the rest: the name comes once the folder is looked at.
            h2 { (text(&d["name"])) }
            @match state {
                "looking" => p.pstatus { "Looking at the folder…" },
                "look_failed" => {
                    p.error { (text(&d["why"])) }
                    div.buttons { a.new-link href="/home-new" { "Back" } (dismiss) }
                }
                "review" => (review(id, &d["review"], dismiss)),
                "working" | "failed" | "done" => (work(d, state, dismiss)),
                _ => p.quiet { "Nothing is being set up." },
            }
        }
    }
}

/// What the setup would do, to change and start. The browser's once
/// drawn: a review of its own id is never drawn again over what was typed.
fn review(id: &str, r: &Value, dismiss: Markup) -> Markup {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let (entries, owners, left_out) = (list(&r["entries"]), list(&r["owners"]), list(&r["left_out"]));
    let owner = r["owner"].as_u64().unwrap_or(0) as usize;
    html! {
        form #(format!("homef-{id}")) .form.card.homef data-ignore-morph {
            p.small { "The home goes in " (text(&r["folder"])) ". Nothing is written until you start." }
            @for n in list(&r["notes"]) { p.quiet.small { (text(&n)) } }
            div.caption { "Repositories" }
            @for x in list(&r["repos"]) { p.small { (text(&x)) } }
            @if list(&r["repos"]).is_empty() { p.quiet.small { "None yet" } }
            label { ".gerdr/project.toml" textarea name="toml" rows="12" .mono spellcheck="false" { (text(&r["toml"])) } }
            label { "AGENTS.md" textarea name="agents" rows="12" spellcheck="false" { (text(&r["agents"])) } }
            @if !entries.is_empty() {
                div.checks {
                    div.caption { "Also in the folder" }
                    p.quiet.small { "Ticked ones are committed. Git ignores the others." }
                    @for x in &entries {
                        @let repo = x["repo"].as_bool() == Some(true);
                        label {
                            input type="checkbox" name="commit" checked[x["commit"].as_bool() == Some(true)] disabled[repo];
                            (text(&x["name"])) @if x["dir"].as_bool() == Some(true) { "/" }
                            @if repo { " " span.quiet.small { "holds a repository, never committed" } }
                        }
                    }
                }
            }
            @if !left_out.is_empty() {
                div.caption { "Left out, not committed" }
                @for x in &left_out { p.quiet.small { (text(x)) } }
            }
            div.caption { "Commit" }
            label { "Author" input name="author_name" autocomplete="off" value=(text(&r["author"]["name"])) placeholder="Your name"; }
            label {
                "Email"
                input name="author_email" autocomplete="off" autocapitalize="off" value=(text(&r["author"]["email"])) placeholder="you@example.com";
            }
            div.checks {
                label { input type="checkbox" name="github" checked[r["github"].as_bool() == Some(true)]; "Private GitHub repository for the home" }
            }
            @if owners.is_empty() {
                p.quiet.small { "gerdr couldn't reach GitHub: the home stays on this machine." }
            } @else {
                label {
                    "GitHub owner"
                    select name="owner" {
                        @for (i, o) in owners.iter().enumerate() { option value=(i) selected[i == owner] { (text(o)) } }
                    }
                }
            }
            label { "GitHub name" input name="github_name" autocomplete="off" autocapitalize="off" value=(text(&r["github_name"])); }
            div.buttons { button.primary { "Start" } (dismiss) }
        }
    }
}

/// The setup's steps, and what comes after: going on from a failure, or
/// the files to copy once done.
fn work(d: &Value, state: &str, dismiss: Markup) -> Markup {
    let steps = d["steps"].as_array().cloned().unwrap_or_default();
    let failed_at = (state == "failed").then(|| steps.iter().position(|x| x["done"].as_bool() != Some(true))).flatten();
    let offer = d["offer"].as_array().cloned().unwrap_or_default();
    html! {
        p.quiet.small { (text(&d["folder"])) }
        div.group {
            @for (i, x) in steps.iter().enumerate() {
                @let done = x["done"].as_bool() == Some(true);
                div.row {
                    span { (text(&x["text"])) }
                    @if done { span.small.t-success { "✓ done" } }
                    @else if failed_at == Some(i) { span.small.t-error { "failed" } }
                    @else { span.small.quiet { "…" } }
                }
            }
        }
        @if state == "working" { p.pstatus { "Setting up…" } }
        @if state == "failed" {
            p.error.small { (text(&d["why"])) }
            @if d["wants_url"].as_bool() == Some(true) {
                form #homeurl .form data-ignore-morph {
                    label {
                        "Or make the repository yourself, and paste its address"
                        input name="url" autocomplete="off" autocapitalize="off" spellcheck="false";
                    }
                }
            }
            div.buttons { button.primary type="button" data-home="continue" { "Go on" } (dismiss) }
        }
        @if state == "done" {
            p.pstatus.t-success { "The home repository is set up." }
            @if offer.is_empty() {
                div.buttons { button.primary type="button" data-home="finish" { "Open the project" } }
            } @else {
                div.form #homecopy data-ignore-morph {
                    div.checks {
                        div.caption { "Copy into the fresh clones?" }
                        p.quiet.small { "Your other checkouts of these repositories have files git doesn't track." }
                        @for f in &offer {
                            label {
                                input type="checkbox" name="copy" checked[f["ticked"].as_bool() == Some(true)];
                                span { (text(&f["to"])) br; span.quiet.small { "from " (text(&f["from"])) } }
                            }
                        }
                    }
                }
                div.buttons {
                    button.primary type="button" data-home="copy" { "Copy" }
                    button type="button" data-home="skip" { "Skip" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_state_draws_its_own() {
        let html = |d: Value| setup("p", &d).into_string();
        assert!(html(json!({ "state": "idle" })).contains("Nothing is being set up."));
        let failed = html(json!({ "state": "look_failed", "why": "No <folder>" }));
        assert!(failed.contains("No &lt;folder&gt;") && failed.contains("data-home=\"dismiss\""));
        let review = html(json!({ "state": "review", "review": {
            "folder": "~/x", "notes": [], "repos": ["api"], "toml": "[a]", "agents": "# A",
            "entries": [{ "name": "notes", "dir": true, "commit": true }, { "name": "web", "dir": true, "repo": true }],
            "left_out": [], "author": { "name": "N", "email": "e@x" }, "github": true,
            "owners": ["me", "org"], "owner": 1, "github_name": "x-home" } }));
        assert!(review.contains("id=\"homef-p\"") && review.contains("data-ignore-morph"));
        assert!(review.contains("<option value=\"1\" selected>org</option>"));
        assert!(review.contains("holds a repository, never committed"));
        let done = html(json!({ "state": "done", "folder": "~/x", "steps": [{ "text": "Clone api", "done": true }], "offer": [] }));
        assert!(done.contains("✓ done") && done.contains("data-home=\"finish\""));
        let failed = html(json!({ "state": "failed", "why": "gh refused", "wants_url": true,
            "steps": [{ "text": "a", "done": true }, { "text": "b", "done": false }] }));
        assert!(failed.contains("t-error") && failed.contains("id=\"homeurl\"") && failed.contains("data-home=\"continue\""));
    }
}

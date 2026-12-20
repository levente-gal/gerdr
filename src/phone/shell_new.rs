//! A project's New feature tab (ADR 0027): the form the old page's New
//! feature showed, for the page's project only. Its title, the
//! repositories it changes, where each starts from, linked projects'
//! repositories, Discover's agent and what it is for are drawn here;
//! new.js reads the issues and pull requests it can start from and posts
//! the start to `/p/<project>/new?do=…`.

use maud::{Markup, html};
use serde_json::Value;

use super::parse_query;
use super::shell::{Place, text};

/// The body of the New feature tab at `place`.
pub(super) fn tab(place: &Place) -> Markup {
    form(&place.project, &super::new_offer_value())
}

/// The form for `id` from `offer`, what `new_offer_value` reads. It is
/// drawn once: what is typed in it stays while the page is drawn again.
fn form(id: &str, offer: &Value) -> Markup {
    let all = offer["projects"].as_array().cloned().unwrap_or_default();
    let ok: Vec<&Value> = all.iter().filter(|x| x["error"].is_null()).collect();
    let error = offer["error"].as_str();
    let Some(x) = ok.iter().find(|x| x["id"] == id) else {
        let why = (all.iter().find(|x| x["id"] == id))
            .map_or("gerdr has no such project", |x| text(&x["error"]));
        return html! {
            div.new-feature { p.quiet { "This project can't take a feature: " (why) } }
        };
    };
    let repos: Vec<&str> = (x["repos"].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
    let bases = x["bases"].as_object().cloned().unwrap_or_default();
    let others: Vec<&&Value> = (ok.iter())
        .filter(|o| o["id"] != id && o["repos"].as_array().is_some_and(|r| !r.is_empty()))
        .collect();
    let agents: Vec<&str> = (x["agents"]["agents"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    let first = x["agents"]["default"].as_str();
    let reviewers: Vec<&str> = (x["agents"]["reviewers"]["agents"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    let first_reviewer = x["agents"]["reviewers"]["default"].as_str();
    html! {
        div.new-feature #new-feature data-ignore-morph data-project=(id) {
            h2.page-title { "New feature" }
            @if let Some(why) = error {
                p.error.small { "Starting a feature needs gerdr's flow: " (why) }
            }
            form #newf .form.card {
                div.issue-pick {
                    button type="button" data-issues { "Start from an issue…" }
                    " "
                    button type="button" data-pulls { "Review pull requests…" }
                    div #issues {}
                }
                // The AI review's agents, for a pull request review.
                @if !reviewers.is_empty() {
                    template #reviewers {
                        label { "AI review runs on"
                            select name="reviewer" {
                                @for a in &reviewers { option selected[Some(*a) == first_reviewer] { (a) } }
                            }
                        }
                    }
                }
                label { "Title"
                    input name="title" autocomplete="off" enterkeyhint="next" placeholder="What the feature is called";
                }
                @if x["multi"] == true && !repos.is_empty() {
                    div.checks {
                        div.caption { "Repositories it changes" }
                        @for r in &repos { label { input type="checkbox" name="repo" value=(r); (r) } }
                    }
                }
                @if !bases.is_empty() {
                    details.checks {
                        summary.caption { "Starts from" }
                        @for (repo, b) in &bases {
                            @let base = text(&b["base"]);
                            @let branches = branches(b);
                            label { (repo)
                                select name="base" data-repo=(repo) data-found=(base) {
                                    @for n in &branches { option selected[*n == base] { (n) } }
                                }
                            }
                        }
                    }
                }
                @if !others.is_empty() {
                    details.checks {
                        summary.caption { "Also changes, in linked projects" }
                        @for o in &others {
                            @for r in o["repos"].as_array().into_iter().flatten() {
                                label {
                                    input type="checkbox" name="link" data-project=(text(&o["id"])) value=(text(r));
                                    (text(&o["name"])) " · " (text(r))
                                }
                            }
                        }
                    }
                }
                @if agents.is_empty() {
                    @if error.is_none() { p.quiet.small { "No agent gerdr can start Discover on is installed." } }
                } @else {
                    label { "Discover runs on"
                        select name="agent" {
                            @for a in &agents { option selected[Some(*a) == first] { (a) } }
                        }
                    }
                }
                label { "What it is for " span.quiet { "(optional)" }
                    textarea name="idea" rows="1" placeholder="Discover's agent starts from this" {}
                }
                div.buttons {
                    button.primary data-start disabled[error.is_some()] { "Start feature" }
                }
            }
        }
    }
}

/// The branches a repository's base can be picked from: the one found
/// first, when it isn't one of them.
fn branches(b: &Value) -> Vec<&str> {
    let base = text(&b["base"]);
    let mut all: Vec<&str> = (b["branches"].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
    if !all.contains(&base) {
        all.insert(0, base);
    }
    all
}

/// A press of the New feature tab: `do` is what it does.
pub(super) fn act(project: &str, query: &str, body: &[u8]) -> super::Reply {
    let what = parse_query(query).remove("do").unwrap_or_default();
    let Some(does) = Does::of(&what) else {
        return super::Reply::error(400, "Bad request");
    };
    let args = || super::Args::of(body).map(super::Args::rest);
    match does {
        Does::Issues => super::issues(project),
        Does::Pulls => super::pulls(project),
        Does::New => args().map_or_else(|| super::Reply::error(400, "Bad request"), |a| super::create(project, a)),
        Does::Review => args().map_or_else(|| super::Reply::error(400, "Bad request"), |a| super::review(project, a)),
    }
}

/// What a press of the New feature tab does (`do=`).
enum Does {
    Issues,
    Pulls,
    New,
    Review,
}

impl Does {
    fn of(what: &str) -> Option<Self> {
        Some(match what {
            "issues" => Self::Issues,
            "pulls" => Self::Pulls,
            "new" => Self::New,
            "review" => Self::Review,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn offer() -> Value {
        json!({ "error": null, "projects": [
            { "id": "p", "name": "P", "multi": true, "repos": ["api", "web<x>"],
              "bases": { "api": { "base": "main", "branches": ["dev"] } },
              "agents": { "agents": ["claude", "grok"], "default": "grok",
                          "reviewers": { "agents": ["codex"], "default": "codex" } } },
            { "id": "q", "name": "Q", "multi": false, "repos": ["lib"], "bases": {}, "agents": null },
            { "id": "r", "name": "R", "error": "It has no workspace folder" },
        ]})
    }

    #[test]
    fn its_project_shows_its_repositories_bases_links_and_agents() {
        let html = form("p", &offer()).into_string();
        assert!(html.contains("data-ignore-morph"), "{html}");
        assert!(html.contains(r#"name="repo" value="web&lt;x&gt;""#), "{html}");
        // The base found is offered with its branches, picked.
        assert!(html.contains(r#"data-repo="api" data-found="main""#), "{html}");
        assert!(html.contains("<option selected>main</option><option>dev</option>"), "{html}");
        assert!(html.contains(r#"data-project="q" value="lib""#), "{html}");
        assert!(!html.contains(r#"data-project="r""#), "{html}");
        assert!(html.contains("<option>claude</option><option selected>grok</option>"), "{html}");
        assert!(html.contains("<option selected>codex</option>"), "{html}");
        assert!(!html.contains("disabled"), "{html}");
    }

    #[test]
    fn one_repository_asks_none_and_no_agent_says_so() {
        let html = form("q", &offer()).into_string();
        assert!(!html.contains(r#"name="repo""#), "{html}");
        assert!(html.contains("No agent gerdr can start Discover on is installed."), "{html}");
        assert!(html.contains(r#"data-project="p" value="api""#), "{html}");
    }

    #[test]
    fn a_project_that_cant_take_one_says_why() {
        let html = form("r", &offer()).into_string();
        assert!(html.contains("can't take a feature: It has no workspace folder"), "{html}");
        assert!(!html.contains("<form"), "{html}");
        let html = form("gone", &offer()).into_string();
        assert!(html.contains("gerdr has no such project"), "{html}");
    }

    #[test]
    fn no_flow_turns_start_off() {
        let mut o = offer();
        o["error"] = "down".into();
        let html = form("p", &o).into_string();
        assert!(html.contains("needs gerdr's flow: down"), "{html}");
        assert!(html.contains("disabled"), "{html}");
    }

    #[test]
    fn only_its_own_presses_are_passed_on() {
        assert_eq!(act("p", "do=settings", b"{}").status, 400);
        assert_eq!(act("p", "", b"{}").status, 400);
        assert_eq!(act("p", "do=new", b"not json").status, 400);
    }
}

//! The team's tracker (`team::Tracker`), shared by every teammate's gerdr:
//! its issues ready for anyone to start, an issue's text, claiming one
//! (assigned to me, marked taken), filing one, and the last umbrella issue
//! a team-wide run filed (`RETRO_LABEL`, `ARCHITECTURE_LABEL`), which says
//! when that run last went.
//!
//! GitHub through `gh` (`ci::gh_json`), Linear through its GraphQL API with
//! the user's own key (`issues::linear_post`). Every call blocks: run them
//! off the UI thread. What builds each call is kept apart from running
//! it, so tests check the calls without a network.

use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    config,
    github::ci,
    inbox::issues::{self, Issue},
    projects::team::Tracker,
};

/// The label of the umbrella issue of a retro across features.
pub const RETRO_LABEL: &str = "gerdr-retro";
/// The label of the umbrella issue of an architecture review.
pub const ARCHITECTURE_LABEL: &str = "gerdr-architecture";

/// A tracker to talk to: where `gh` runs, and the user's Linear key.
#[derive(Clone, Copy)]
pub struct Conn<'a> {
    pub tracker: &'a Tracker,
    pub root: &'a Path,
    pub linear: Option<&'a config::Linear>,
}

/// An issue's text and who holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub title: String,
    pub body: String,
    pub url: String,
    /// Who it is assigned to: GitHub logins, a Linear name.
    pub assignees: Vec<String>,
}

/// How an issue stood before `claim` took it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct Before {
    /// It was mine already: it stays mine.
    pub mine: bool,
    /// It had the taken label already (GitHub): it keeps it.
    pub labelled: bool,
    /// Its state (Linear), to move it back to.
    pub state: Option<String>,
}

/// An issue filed, or the last umbrella found.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct Filed {
    /// As shown: `#12`, `ENG-123`.
    pub key: String,
    pub url: String,
    /// When it was filed (RFC 3339); empty for one just filed.
    pub created: String,
}

impl Conn<'_> {
    /// The open issues no one holds that carry `label`.
    pub fn ready(&self, label: &str) -> Result<Vec<Issue>, String> {
        match self.tracker {
            Tracker::GitHub { host, slug } => {
                let found =
                    ci::gh_json(self.root, &strs(&gh::ready(&gh::repo(host, slug), label)))?;
                Ok(issues::gh_issues(host, slug, found))
            }
            Tracker::Linear { team } => {
                issues::parse_linear_issues(&self.post(&linear::ready(team, label))?)
            }
        }
    }

    /// Issue `issue`'s text.
    pub fn text(&self, issue: &Issue) -> Result<Text, String> {
        match self.tracker {
            Tracker::GitHub { host, slug } => {
                let args = gh::view(&gh::repo(host, slug), number(issue)?);
                Ok(ci::gh_json::<gh::View>(self.root, &strs(&args))?.into())
            }
            Tracker::Linear { .. } => linear::text(&self.post(&linear::view(&issue.id))?),
        }
    }

    /// Take issue `issue`: assigned to me, labelled `taken` (on Linear,
    /// moved to that state, else to the team's first started one).
    /// Refused when someone else holds it, saying who. How it stood
    /// before, to give it back (`unclaim`).
    pub fn claim(&self, issue: &Issue, taken: &str) -> Result<Before, String> {
        match self.tracker {
            Tracker::GitHub { host, slug } => {
                let me = self.me()?;
                let text = self.text(issue)?;
                held_by_others(issue, &text.assignees, &me)?;
                let args = gh::claim(&gh::repo(host, slug), number(issue)?, taken);
                ci::gh_text(self.root, &strs(&args))?;
                Ok(Before {
                    mine: text.assignees.iter().any(|a| me.contains(a)),
                    labelled: issue.labels.iter().any(|l| l == taken),
                    state: None,
                })
            }
            Tracker::Linear { team } => {
                let asked = self.post(&linear::claim_ask(&issue.id, team, taken))?;
                let (me, holder, state, was) = linear::claim_answer(&asked, team, taken)?;
                held_by_others(issue, &holder, &me)?;
                linear::done(
                    &self.post(&linear::claim(&issue.id, &me[0], &state))?,
                    "issueUpdate",
                )?;
                Ok(Before {
                    mine: !holder.is_empty(),
                    labelled: false,
                    state: was,
                })
            }
        }
    }

    /// Give issue `issue` back as it stood `before` it was taken: what
    /// `claim` changed undone.
    pub fn unclaim(&self, issue: &Issue, taken: &str, before: &Before) -> Result<(), String> {
        match self.tracker {
            Tracker::GitHub { host, slug } => {
                let args = gh::unclaim(&gh::repo(host, slug), number(issue)?, taken, before);
                match args {
                    Some(args) => ci::gh_text(self.root, &strs(&args)).map(drop),
                    None => Ok(()),
                }
            }
            Tracker::Linear { .. } => linear::done(
                &self.post(&linear::unclaim(&issue.id, before))?,
                "issueUpdate",
            ),
        }
    }

    /// File an issue `title` with `body` and `labels`, assigned to me when
    /// `mine`: GitHub's labels made first where missing; Linear's must be
    /// there.
    pub fn file(
        &self,
        title: &str,
        body: &str,
        labels: &[&str],
        mine: bool,
    ) -> Result<Filed, String> {
        match self.tracker {
            Tracker::GitHub { host, slug } => {
                let repo = gh::repo(host, slug);
                let have: Vec<gh::Name> = ci::gh_json(self.root, &strs(&gh::labels(&repo)))?;
                for label in labels
                    .iter()
                    .filter(|l| !have.iter().any(|h| h.name == **l))
                {
                    ci::gh_text(self.root, &strs(&gh::label(&repo, label)))?;
                }
                let url = ci::gh_text(
                    self.root,
                    &strs(&gh::file(&repo, title, body, labels, mine)),
                )?;
                let key = url
                    .rsplit('/')
                    .next()
                    .map(|n| format!("#{n}"))
                    .unwrap_or_default();
                Ok(Filed {
                    key,
                    url,
                    created: String::new(),
                })
            }
            Tracker::Linear { team } => {
                let asked = self.post(&linear::file_ask(team, labels))?;
                let (team_id, label_ids, me) = linear::file_answer(&asked, team, labels)?;
                let me = mine.then_some(me.as_str());
                linear::filed(&self.post(&linear::file(&team_id, title, body, &label_ids, me))?)
            }
        }
    }

    /// The newest issue labelled `label`, open or closed: the last
    /// umbrella of a run; `None` before any.
    pub fn last(&self, label: &str) -> Result<Option<Filed>, String> {
        let found = match self.tracker {
            Tracker::GitHub { host, slug } => {
                let args = gh::labelled(&gh::repo(host, slug), label);
                let found: Vec<gh::Listed> = ci::gh_json(self.root, &strs(&args))?;
                (found.into_iter())
                    .map(|i| Filed {
                        key: format!("#{}", i.number),
                        url: i.url,
                        created: i.created_at,
                    })
                    .collect()
            }
            Tracker::Linear { team } => {
                linear::labelled_answer(&self.post(&linear::labelled(team, label))?)?
            }
        };
        Ok(newest(found))
    }

    /// The names that are me on this tracker: my GitHub login; my Linear
    /// name and display name.
    pub fn me(&self) -> Result<Vec<String>, String> {
        match self.tracker {
            Tracker::GitHub { host, .. } => {
                let user: gh::User = ci::gh_json(self.root, &strs(&gh::me(host)))?;
                Ok(vec![user.login])
            }
            Tracker::Linear { .. } => linear::me_answer(&self.post(&linear::me())?),
        }
    }

    fn post(&self, body: &str) -> Result<String, String> {
        let linear = self
            .linear
            .ok_or("The team's tracker is Linear: set linear_api_key or LINEAR_API_KEY")?;
        issues::linear_post(&linear.key, body)
    }
}

/// Refused when `issue` is held by someone who isn't `me`.
fn held_by_others(issue: &Issue, holders: &[String], me: &[String]) -> Result<(), String> {
    let others: Vec<&str> = (holders.iter())
        .filter(|h| !me.contains(h))
        .map(String::as_str)
        .collect();
    if others.is_empty() {
        Ok(())
    } else {
        Err(format!("{} was taken by {}", issue.key, others.join(", ")))
    }
}

/// The newest of `found` by when it was filed.
fn newest(found: Vec<Filed>) -> Option<Filed> {
    found.into_iter().max_by(|a, b| a.created.cmp(&b.created))
}

/// A GitHub issue's number, from its key `#12`.
fn number(issue: &Issue) -> Result<String, String> {
    (issue.key.strip_prefix('#'))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_owned)
        .ok_or_else(|| format!("{} isn't a GitHub issue", issue.key))
}

fn strs(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

/// The `gh` calls, built.
mod gh {
    use super::*;

    /// How `gh --repo` names `slug` on `host`.
    pub fn repo(host: &str, slug: &str) -> String {
        if host == "github.com" {
            slug.to_owned()
        } else {
            ci::key(host, slug)
        }
    }

    fn args(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|&s| s.to_owned()).collect()
    }

    pub fn ready(repo: &str, label: &str) -> Vec<String> {
        args(&[
            "issue",
            "list",
            "--repo",
            repo,
            "--state",
            "open",
            "--label",
            label,
            "--search",
            "no:assignee",
            "-L",
            "50",
            "--json",
            issues::GH_FIELDS,
        ])
    }

    pub fn view(repo: &str, number: String) -> Vec<String> {
        args(&[
            "issue",
            "view",
            &number,
            "--repo",
            repo,
            "--json",
            "title,body,url,assignees",
        ])
    }

    pub fn claim(repo: &str, number: String, taken: &str) -> Vec<String> {
        args(&[
            "issue",
            "edit",
            &number,
            "--repo",
            repo,
            "--add-assignee",
            "@me",
            "--add-label",
            taken,
        ])
    }

    /// What gives back an issue `claim` took, as it stood `before`; none
    /// when it changed nothing.
    pub fn unclaim(
        repo: &str,
        number: String,
        taken: &str,
        before: &Before,
    ) -> Option<Vec<String>> {
        let mut a = vec!["issue", "edit", &number, "--repo", repo];
        if !before.mine {
            a.extend(["--remove-assignee", "@me"]);
        }
        if !before.labelled {
            a.extend(["--remove-label", taken]);
        }
        (a.len() > 5).then(|| args(&a))
    }

    pub fn labels(repo: &str) -> Vec<String> {
        args(&[
            "label", "list", "--repo", repo, "-L", "500", "--json", "name",
        ])
    }

    pub fn label(repo: &str, name: &str) -> Vec<String> {
        args(&["label", "create", name, "--repo", repo])
    }

    pub fn file(repo: &str, title: &str, body: &str, labels: &[&str], mine: bool) -> Vec<String> {
        let mut all = args(&[
            "issue", "create", "--repo", repo, "--title", title, "--body", body,
        ]);
        if mine {
            all.extend(args(&["--assignee", "@me"]));
        }
        for label in labels {
            all.extend(args(&["--label", label]));
        }
        all
    }

    pub fn labelled(repo: &str, label: &str) -> Vec<String> {
        args(&[
            "issue",
            "list",
            "--repo",
            repo,
            "--state",
            "all",
            "--label",
            label,
            "-L",
            "20",
            "--json",
            "number,url,createdAt",
        ])
    }

    pub fn me(host: &str) -> Vec<String> {
        let mut all = args(&["api", "user"]);
        if host != "github.com" {
            all.extend(args(&["--hostname", host]));
        }
        all
    }

    #[derive(Deserialize)]
    pub struct Name {
        pub name: String,
    }

    #[derive(Deserialize)]
    pub struct User {
        pub login: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Listed {
        pub number: u64,
        pub url: String,
        #[serde(default)]
        pub created_at: String,
    }

    #[derive(Deserialize)]
    pub struct View {
        title: String,
        #[serde(default)]
        body: String,
        url: String,
        #[serde(default)]
        assignees: Vec<User>,
    }

    impl From<View> for Text {
        fn from(view: View) -> Self {
            Text {
                title: view.title,
                body: view.body,
                url: view.url,
                assignees: view.assignees.into_iter().map(|u| u.login).collect(),
            }
        }
    }
}

/// The Linear calls, built, and their answers read.
mod linear {
    use super::*;

    const ISSUE_FIELDS: &str =
        "id identifier title url updatedAt state{name} team{key} labels{nodes{name}}";

    fn body(query: &str, variables: Value) -> String {
        json!({ "query": query, "variables": variables }).to_string()
    }

    pub fn ready(team: &str, label: &str) -> String {
        let query = format!(
            "query($team:String!,$label:String!){{issues(first:50,orderBy:updatedAt,filter:{{\
             team:{{key:{{eq:$team}}}},assignee:{{null:true}},labels:{{name:{{eq:$label}}}},\
             state:{{type:{{nin:[\"completed\",\"canceled\"]}}}}}}){{nodes{{{ISSUE_FIELDS}}}}}}}"
        );
        body(&query, json!({ "team": team, "label": label }))
    }

    pub fn view(id: &str) -> String {
        body(
            "query($id:String!){issue(id:$id){title description url assignee{name displayName}}}",
            json!({ "id": id }),
        )
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Person {
        name: String,
        #[serde(default)]
        display_name: String,
    }

    impl Person {
        fn names(self) -> Vec<String> {
            let mut names = vec![self.name];
            if !self.display_name.is_empty() && !names.contains(&self.display_name) {
                names.push(self.display_name);
            }
            names
        }
    }

    pub fn text(json: &str) -> Result<Text, String> {
        #[derive(Deserialize)]
        struct Data {
            issue: Option<Found>,
        }
        #[derive(Deserialize)]
        struct Found {
            title: String,
            #[serde(default)]
            description: Option<String>,
            url: String,
            assignee: Option<Person>,
        }
        let found = (issues::linear_data::<Data>(json)?.issue).ok_or("Linear has no such issue")?;
        Ok(Text {
            title: found.title,
            body: found.description.unwrap_or_default(),
            url: found.url,
            assignees: found.assignee.map(|p| p.name).into_iter().collect(),
        })
    }

    /// Who I am, who holds issue `id`, and the states of `team` it may
    /// move to: named `state`, or the first started one.
    /// My id then my names, the holder's names, the state to move to, and
    /// the one it is in.
    pub type Claim = (Vec<String>, Vec<String>, String, Option<String>);

    pub fn claim_ask(id: &str, team: &str, state: &str) -> String {
        body(
            "query($id:String!,$team:String!,$state:String!){viewer{name displayName id} \
             issue(id:$id){assignee{name displayName} state{id}} \
             named:workflowStates(filter:{team:{key:{eq:$team}},name:{eqIgnoreCase:$state}}){nodes{id}} \
             started:workflowStates(filter:{team:{key:{eq:$team}},type:{eq:\"started\"}}){nodes{id}}}",
            json!({ "id": id, "team": team, "state": state }),
        )
    }

    /// Out of `claim_ask`'s answer: my id then my names, the holder's
    /// names, the state to move to, and the one it is in.
    pub fn claim_answer(json: &str, team: &str, state: &str) -> Result<Claim, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Viewer {
            id: String,
            name: String,
            #[serde(default)]
            display_name: String,
        }
        #[derive(Deserialize)]
        struct Holder {
            assignee: Option<Person>,
            #[serde(default)]
            state: Option<Id>,
        }
        #[derive(Deserialize)]
        struct Data {
            viewer: Viewer,
            issue: Option<Holder>,
            named: issues::Nodes<Id>,
            started: issues::Nodes<Id>,
        }
        let data: Data = issues::linear_data(json)?;
        let issue = data.issue.ok_or("Linear has no such issue")?;
        let was = issue.state.map(|s| s.id);
        let holder = (issue.assignee).map(|p| p.name).into_iter().collect();
        let state = (data.named.nodes.into_iter().chain(data.started.nodes))
            .next()
            .map(|s| s.id)
            .ok_or_else(|| {
                format!("Linear team {team} has no state \"{state}\" nor a started one")
            })?;
        let me = [data.viewer.id, data.viewer.name, data.viewer.display_name]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        Ok((me, holder, state, was))
    }

    pub fn claim(id: &str, me: &str, state: &str) -> String {
        body(
            "mutation($id:String!,$me:String!,$state:String!){issueUpdate(id:$id,\
             input:{assigneeId:$me,stateId:$state}){success}}",
            json!({ "id": id, "me": me, "state": state }),
        )
    }

    /// What gives back an issue `claim` took, as it stood `before`.
    pub fn unclaim(id: &str, before: &Before) -> String {
        let mut input = serde_json::Map::new();
        if !before.mine {
            input.insert("assigneeId".into(), Value::Null);
        }
        if let Some(state) = &before.state {
            input.insert("stateId".into(), state.clone().into());
        }
        body(
            "mutation($id:String!,$input:IssueUpdateInput!){issueUpdate(id:$id,input:$input){success}}",
            json!({ "id": id, "input": input }),
        )
    }

    #[derive(Deserialize)]
    pub struct Id {
        id: String,
    }

    /// Linear said `what` went through.
    pub fn done(json: &str, what: &str) -> Result<(), String> {
        let data: Value = issues::linear_data(json)?;
        match data.get(what).and_then(|d| d.get("success")) {
            Some(Value::Bool(true)) => Ok(()),
            _ => Err(format!("Linear's {what} didn't go through")),
        }
    }

    pub fn file_ask(team: &str, labels: &[&str]) -> String {
        body(
            "query($team:String!,$labels:[String!]){viewer{id} teams(filter:{key:{eq:$team}}){nodes{id}} \
             issueLabels(filter:{name:{in:$labels}}){nodes{id name}}}",
            json!({ "team": team, "labels": labels }),
        )
    }

    /// Out of `file_ask`'s answer: the team's id, the labels' ids, each
    /// label there, and my id.
    pub fn file_answer(
        json: &str,
        team: &str,
        labels: &[&str],
    ) -> Result<(String, Vec<String>, String), String> {
        #[derive(Deserialize)]
        struct Label {
            id: String,
            name: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            viewer: Id,
            teams: issues::Nodes<Id>,
            issue_labels: issues::Nodes<Label>,
        }
        let data: Data = issues::linear_data(json)?;
        let team_id = (data.teams.nodes.into_iter().next())
            .ok_or_else(|| format!("Linear has no team {team}"))?
            .id;
        let mut ids = Vec::new();
        for label in labels {
            let found = data.issue_labels.nodes.iter().find(|l| l.name == *label);
            ids.push(
                found
                    .ok_or_else(|| format!("Linear has no label \"{label}\": add it first"))?
                    .id
                    .clone(),
            );
        }
        Ok((team_id, ids, data.viewer.id))
    }

    pub fn file(
        team_id: &str,
        title: &str,
        body_text: &str,
        labels: &[String],
        assignee: Option<&str>,
    ) -> String {
        body(
            "mutation($team:String!,$title:String!,$body:String!,$labels:[String!],$me:String){\
             issueCreate(input:{teamId:$team,title:$title,description:$body,labelIds:$labels,\
             assigneeId:$me}){issue{identifier url}}}",
            json!({ "team": team_id, "title": title, "body": body_text, "labels": labels,
                    "me": assignee }),
        )
    }

    pub fn filed(json: &str) -> Result<Filed, String> {
        #[derive(Deserialize)]
        struct Made {
            identifier: String,
            url: String,
        }
        #[derive(Deserialize)]
        struct Create {
            issue: Option<Made>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            issue_create: Create,
        }
        let made = (issues::linear_data::<Data>(json)?.issue_create.issue)
            .ok_or("Linear filed no issue")?;
        Ok(Filed {
            key: made.identifier,
            url: made.url,
            created: String::new(),
        })
    }

    pub fn labelled(team: &str, label: &str) -> String {
        body(
            "query($team:String!,$label:String!){issues(first:20,filter:{team:{key:{eq:$team}},\
             labels:{name:{eq:$label}}}){nodes{identifier url createdAt}}}",
            json!({ "team": team, "label": label }),
        )
    }

    pub fn labelled_answer(json: &str) -> Result<Vec<Filed>, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Found {
            identifier: String,
            url: String,
            created_at: String,
        }
        #[derive(Deserialize)]
        struct Data {
            issues: issues::Nodes<Found>,
        }
        let data: Data = issues::linear_data(json)?;
        Ok((data.issues.nodes.into_iter())
            .map(|f| Filed {
                key: f.identifier,
                url: f.url,
                created: f.created_at,
            })
            .collect())
    }

    pub fn me() -> String {
        body("query{viewer{name displayName}}", json!({}))
    }

    pub fn me_answer(json: &str) -> Result<Vec<String>, String> {
        #[derive(Deserialize)]
        struct Data {
            viewer: Person,
        }
        Ok(issues::linear_data::<Data>(json)?.viewer.names())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(key: &str) -> Issue {
        Issue {
            source: issues::IssueSource::GitHub,
            id: format!("github.com/o/r{key}"),
            key: key.into(),
            title: "t".into(),
            url: String::new(),
            state: "open".into(),
            labels: Vec::new(),
            updated: String::new(),
            place: "o/r".into(),
        }
    }

    #[test]
    fn the_gh_calls_name_the_repository_and_what_they_ask() {
        assert_eq!(gh::repo("github.com", "o/r"), "o/r");
        assert_eq!(gh::repo("ghe.x", "o/r"), "ghe.x/o/r");
        let ready = gh::ready("o/r", "ready-for-agent").join(" ");
        assert!(ready.starts_with("issue list --repo o/r --state open --label ready-for-agent"));
        assert!(ready.contains("--search no:assignee"), "{ready}");
        assert_eq!(
            gh::claim("o/r", "12".into(), "in-progress").join(" "),
            "issue edit 12 --repo o/r --add-assignee @me --add-label in-progress"
        );
        // Given back, only what the claim changed is undone.
        let fresh = Before::default();
        assert_eq!(
            gh::unclaim("o/r", "12".into(), "in-progress", &fresh).map(|a| a.join(" ")),
            Some(
                "issue edit 12 --repo o/r --remove-assignee @me --remove-label in-progress".into()
            )
        );
        let mine = Before {
            mine: true,
            labelled: false,
            state: None,
        };
        assert_eq!(
            gh::unclaim("o/r", "12".into(), "in-progress", &mine).map(|a| a.join(" ")),
            Some("issue edit 12 --repo o/r --remove-label in-progress".into())
        );
        let both = Before {
            labelled: true,
            ..mine
        };
        assert_eq!(gh::unclaim("o/r", "12".into(), "in-progress", &both), None);
        let back: Value = serde_json::from_str(&linear::unclaim(
            "i1",
            &Before {
                state: Some("s0".into()),
                ..Before::default()
            },
        ))
        .unwrap();
        assert_eq!(
            back["variables"]["input"],
            json!({ "assigneeId": null, "stateId": "s0" })
        );
        // The body is one argument, however many lines it has.
        let file = gh::file("o/r", "Make X deep", "line 1\nline 2", &["a", "b"], false);
        assert!(file.contains(&"line 1\nline 2".to_owned()));
        assert!(file.ends_with(&["--label".into(), "a".into(), "--label".into(), "b".into()]));
        assert!(!file.contains(&"--assignee".to_owned()));
        // An umbrella is filed assigned to whoever ran it.
        let mine = gh::file("o/r", "Retro", "b", &[], true).join(" ");
        assert!(mine.ends_with("--assignee @me"), "{mine}");
        assert_eq!(gh::me("github.com"), ["api", "user"]);
        assert_eq!(gh::me("ghe.x"), ["api", "user", "--hostname", "ghe.x"]);
        assert!(
            gh::labelled("o/r", RETRO_LABEL)
                .join(" ")
                .contains("--state all --label gerdr-retro")
        );
    }

    #[test]
    fn a_github_issue_is_taken_by_its_number_only() {
        assert_eq!(number(&issue("#12")), Ok("12".into()));
        assert!(number(&issue("ENG-1")).is_err());
        assert!(number(&issue("#")).is_err());
    }

    #[test]
    fn an_issue_held_by_someone_else_is_refused_by_name() {
        let me = vec!["alice".to_owned()];
        assert_eq!(held_by_others(&issue("#3"), &[], &me), Ok(()));
        assert_eq!(held_by_others(&issue("#3"), &me, &me), Ok(()));
        assert_eq!(
            held_by_others(&issue("#3"), &["bob".into(), "alice".into()], &me),
            Err("#3 was taken by bob".into())
        );
    }

    #[test]
    fn the_last_umbrella_is_the_newest_filed() {
        let f = |key: &str, created: &str| Filed {
            key: key.into(),
            url: String::new(),
            created: created.into(),
        };
        assert_eq!(newest(Vec::new()), None);
        let found = vec![
            f("#1", "2026-11-01T00:00:00Z"),
            f("#9", "2026-11-20T00:00:00Z"),
            f("#5", "2026-11-10T00:00:00Z"),
        ];
        assert_eq!(newest(found).map(|f| f.key), Some("#9".into()));
    }

    #[test]
    fn the_linear_calls_carry_their_values_as_variables() {
        let ready: Value = serde_json::from_str(&linear::ready("ENG", "agent")).unwrap();
        assert_eq!(
            ready["variables"],
            json!({ "team": "ENG", "label": "agent" })
        );
        let query = ready["query"].as_str().unwrap();
        assert!(
            query.contains("assignee:{null:true}") && query.contains("identifier"),
            "{query}"
        );
        // A title with quotes stays a value, never part of the query.
        let file: Value =
            serde_json::from_str(&linear::file("t1", "Say \"hi\"", "b", &["l1".into()], None))
                .unwrap();
        assert_eq!(file["variables"]["title"], "Say \"hi\"");
        assert_eq!(file["variables"]["me"], Value::Null);
        let mine: Value =
            serde_json::from_str(&linear::file("t1", "T", "b", &[], Some("u1"))).unwrap();
        assert_eq!(mine["variables"]["me"], "u1");
        assert!(!file["query"].as_str().unwrap().contains("hi"));
    }

    #[test]
    fn linears_answers_are_read_or_say_what_is_missing() {
        let claim = r#"{"data":{"viewer":{"id":"u1","name":"alice","displayName":"Al"},
            "issue":{"assignee":{"name":"bob"}},"named":{"nodes":[]},"started":{"nodes":[{"id":"s2"}]}}}"#;
        let (me, holder, state, was) = linear::claim_answer(claim, "ENG", "in-progress").unwrap();
        assert_eq!(
            (me, holder, state.as_str(), was),
            (
                vec!["u1".into(), "alice".into(), "Al".into()],
                vec!["bob".into()],
                "s2",
                None
            )
        );
        let stood = r#"{"data":{"viewer":{"id":"u1","name":"a"},"issue":{"assignee":null,"state":{"id":"s0"}},"named":{"nodes":[{"id":"s1"}]},"started":{"nodes":[]}}}"#;
        let (.., state, was) = linear::claim_answer(stood, "ENG", "x").unwrap();
        assert_eq!((state.as_str(), was.as_deref()), ("s1", Some("s0")));
        let none = r#"{"data":{"viewer":{"id":"u1","name":"a"},"issue":{"assignee":null},"named":{"nodes":[]},"started":{"nodes":[]}}}"#;
        assert!(
            linear::claim_answer(none, "ENG", "x")
                .unwrap_err()
                .contains("ENG")
        );
        let ask = r#"{"data":{"viewer":{"id":"u1"},"teams":{"nodes":[{"id":"t1"}]},"issueLabels":{"nodes":[{"id":"l1","name":"a"}]}}}"#;
        assert_eq!(
            linear::file_answer(ask, "ENG", &["a"]),
            Ok(("t1".into(), vec!["l1".into()], "u1".into()))
        );
        assert!(
            linear::file_answer(ask, "ENG", &["a", "b"])
                .unwrap_err()
                .contains("\"b\"")
        );
        let made = r#"{"data":{"issueCreate":{"issue":{"identifier":"ENG-7","url":"u"}}}}"#;
        assert_eq!(linear::filed(made).map(|f| f.key), Ok("ENG-7".into()));
        assert_eq!(
            linear::done(
                r#"{"data":{"issueUpdate":{"success":true}}}"#,
                "issueUpdate"
            ),
            Ok(())
        );
        assert!(
            linear::done(r#"{"errors":[{"message":"nope"}]}"#, "issueUpdate")
                .unwrap_err()
                .contains("nope")
        );
        let text =
            r#"{"data":{"issue":{"title":"T","description":null,"url":"u","assignee":null}}}"#;
        assert_eq!(
            linear::text(text).map(|t| (t.body, t.assignees)),
            Ok((String::new(), Vec::new()))
        );
        let me = r#"{"data":{"viewer":{"name":"alice","displayName":"alice"}}}"#;
        assert_eq!(linear::me_answer(me), Ok(vec!["alice".into()]));
    }
}

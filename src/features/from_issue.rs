//! A feature started from an issue or a todo of the inbox: the issue's text
//! read and, on the team's tracker (`team`), the issue taken (assigned to
//! the user, marked taken), off the thread; then the new feature dialog
//! opens seeded with it (`Seed`). Once created, the feature keeps the issue
//! (`Feature::issue`) and its Discover agent starts on the issue's text.

#[cfg(feature = "desktop")]
mod desktop;

use super::*;
use crate::{
    inbox::{
        issues::{Issue, IssueSource},
        tracker::{Conn, Text},
    },
    projects::team::Tracker,
};

impl crate::flow::engine::Engine {
    /// Issue `issue`'s text was read and the issue taken, or not, for the
    /// Starting page of `slug`: a desktop opens the new feature dialog
    /// seeded with it, or the page says why not.
    pub(super) fn issue_taken(
        &mut self,
        project: &str,
        slug: &str,
        from: Option<PathBuf>,
        issue: Issue,
        result: Result<(Text, Option<crate::inbox::tracker::Before>), String>,
    ) {
        let (text, before) = match result {
            Ok(read) => read,
            Err(why) => {
                tracing::warn!("reading {}: {why}", issue.key);
                self.starting_read(project, slug, &issue.key, None, Some(why));
                return;
            }
        };
        let claimed = (before.zip(from.clone())).map(|(before, home)| starting::Claimed {
            home,
            issue: issue.clone(),
            before,
        });
        if !self.starting_read(project, slug, &text.title, claimed, None) {
            return;
        }
        let seed = Seed {
            from: issue.key.clone(),
            idea: idea(&issue.key, &text),
            issue: Some(feature::IssueRef {
                key: issue.key.clone(),
                url: text.url.clone(),
                closes: closes(&issue),
            }),
            brief: None,
            run: None,
        };
        // A web client's start goes on at once, as it said to.
        let web = (self.starting_mut(project, slug)).and_then(|s| s.web.take());
        if let Some(web) = web {
            let then = starting::Then::Phone {
                idea: seed.idea,
                agent: web.agent,
                issue: seed.issue,
            };
            self.make_feature(project, &text.title, (then, false), web.work, Some(slug));
            return;
        }
        self.out.push(crate::flow::engine::Effect::IssueRead {
            project: project.to_owned(),
            slug: slug.to_owned(),
            from,
            title: text.title,
            seed,
        });
    }
}

/// The inbox item id of `issue` (see `inbox_sources::issue_item`).
fn item_id(issue: &Issue) -> String {
    match issue.source {
        IssueSource::GitHub => format!("gh:{}", issue.id),
        IssueSource::Linear => format!("linear:{}", issue.id),
    }
}

/// The tracker `issue` is on, from where it was read.
fn tracker_of(issue: &Issue) -> Option<Tracker> {
    match issue.source {
        IssueSource::GitHub => {
            let (repo, _) = issue.id.rsplit_once('#')?;
            let (host, slug) = repo.split_once('/')?;
            Some(Tracker::GitHub {
                host: host.into(),
                slug: slug.into(),
            })
        }
        IssueSource::Linear => Some(Tracker::Linear {
            team: issue.place.clone(),
        }),
    }
}

/// `owner/repo#12` of a GitHub issue, which merging closes; none on
/// Linear.
fn closes(issue: &Issue) -> Option<String> {
    match tracker_of(issue)? {
        Tracker::GitHub { slug, .. } => Some(format!("{slug}{}", issue.key)),
        Tracker::Linear { .. } => None,
    }
}

/// Read `issue`'s text and, when it is on the tracker of the team of
/// project home `home`, take it: refused when someone else holds it.
/// How it stood before, when it was taken. Blocks.
pub(super) fn take(
    home: &Path,
    issue: &Issue,
    linear: Option<&crate::config::Linear>,
) -> Result<(Text, Option<crate::inbox::tracker::Before>), String> {
    let on = tracker_of(issue).ok_or_else(|| format!("{} names no tracker", issue.key))?;
    let conn = Conn {
        tracker: &on,
        root: home,
        linear,
    };
    let text = conn.text(issue)?;
    if let Some(team) = crate::projects::team::read(home)?
        && same_tracker(&team.tracker, &on)
    {
        let before = conn.claim(issue, &team.taken_label)?;
        return Ok((text, Some(before)));
    }
    Ok((text, None))
}

/// Give back issue `c.issue` a start took, as it stood before. Blocks.
pub(super) fn give_back(
    c: &starting::Claimed,
    linear: Option<&crate::config::Linear>,
) -> Result<(), String> {
    let on = tracker_of(&c.issue).ok_or_else(|| format!("{} names no tracker", c.issue.key))?;
    let team = crate::projects::team::read(&c.home)?.ok_or("the team's settings are gone")?;
    let conn = Conn {
        tracker: &on,
        root: &c.home,
        linear,
    };
    conn.unclaim(&c.issue, &team.taken_label, &c.before)
}

/// Whether `a` and `b` are one tracker: a Linear team's issues are taken
/// whatever their team, as the key reads only the user's own workspace.
fn same_tracker(a: &Tracker, b: &Tracker) -> bool {
    match (a, b) {
        (Tracker::GitHub { host, slug }, Tracker::GitHub { host: h, slug: s }) => {
            host == h && slug.eq_ignore_ascii_case(s)
        }
        (Tracker::Linear { .. }, Tracker::Linear { .. }) => true,
        _ => false,
    }
}

/// What a feature from issue `key` is for, given to its Discover agent:
/// the issue's title, link and text, said to be the issue's.
fn idea(key: &str, text: &Text) -> String {
    let body = text.body.trim();
    let mut idea = format!(
        "Issue {key} of the team's tracker: {}\n{}",
        text.title.trim(),
        text.url
    );
    if !body.is_empty() {
        idea.push_str("\n\nIts text, as written there:\n\n");
        idea.push_str(body);
    }
    idea
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(source: IssueSource, id: &str, key: &str, place: &str) -> Issue {
        Issue {
            source,
            id: id.into(),
            key: key.into(),
            title: "Dark mode".into(),
            url: "u".into(),
            state: "open".into(),
            labels: Vec::new(),
            updated: String::new(),
            place: place.into(),
        }
    }

    #[test]
    fn a_web_clients_issue_start_is_made_once_read_with_no_dialog() {
        use crate::flow::engine::{Effect, Engine, Fake};
        let mut engine = Engine::new(Box::new(Fake::default()));
        let gh = issue(IssueSource::GitHub, "github.com/o/shop#12", "#12", "o/shop");
        let work = starting::Work::Named {
            from: "/w/shop".into(),
            search: Default::default(),
            others: Vec::new(),
            named: Vec::new(),
            links: Vec::new(),
        };
        let web = starting::WebIssue {
            work,
            agent: Some("Claude Code".into()),
        };
        let slug = engine.start_from_issue(
            "p".into(),
            Some("/w".into()),
            gh.clone(),
            Some(Box::new(web)),
        );
        let text = Text {
            title: "Dark mode".into(),
            body: "Make it dark".into(),
            url: "https://github.com/o/shop/issues/12".into(),
            assignees: Vec::new(),
        };
        engine.out.clear();
        engine.issue_taken("p", &slug, Some("/w".into()), gh, Ok((text, None)));
        assert!(
            !engine
                .out
                .iter()
                .any(|e| matches!(e, Effect::IssueRead { .. })),
            "no dialog: {:?}",
            engine.out
        );
        let made = engine
            .jobs
            .starting
            .iter()
            .find(|((_, s), _)| s == "dark-mode");
        let Some((_, made)) = made else {
            panic!("{:?}", engine.jobs.starting.keys().collect::<Vec<_>>());
        };
        let starting::Then::Phone { idea, agent, issue } = &made.then else {
            panic!("{:?}", made.then);
        };
        assert!(idea.contains("Make it dark"), "{idea}");
        assert_eq!(agent.as_deref(), Some("Claude Code"));
        assert_eq!(issue.as_ref().map(|i| i.key.as_str()), Some("#12"));
    }

    #[test]
    fn an_issue_knows_its_tracker_and_what_merging_closes() {
        let gh = issue(IssueSource::GitHub, "github.com/o/shop#12", "#12", "o/shop");
        assert_eq!(item_id(&gh), "gh:github.com/o/shop#12");
        assert_eq!(
            tracker_of(&gh),
            Some(Tracker::GitHub {
                host: "github.com".into(),
                slug: "o/shop".into()
            })
        );
        assert_eq!(closes(&gh), Some("o/shop#12".into()));
        let lin = issue(IssueSource::Linear, "uuid", "ENG-3", "ENG");
        assert_eq!(item_id(&lin), "linear:uuid");
        assert_eq!(
            tracker_of(&lin),
            Some(Tracker::Linear { team: "ENG".into() })
        );
        assert_eq!(closes(&lin), None);
    }

    #[test]
    fn only_the_teams_own_tracker_is_claimed_on() {
        let shop = Tracker::GitHub {
            host: "github.com".into(),
            slug: "o/shop".into(),
        };
        let other = Tracker::GitHub {
            host: "github.com".into(),
            slug: "o/blog".into(),
        };
        let upper = Tracker::GitHub {
            host: "github.com".into(),
            slug: "O/Shop".into(),
        };
        assert!(same_tracker(&shop, &upper));
        assert!(!same_tracker(&shop, &other));
        assert!(!same_tracker(
            &shop,
            &Tracker::Linear { team: "ENG".into() }
        ));
    }

    #[test]
    fn the_idea_is_the_issue_said_as_the_issues() {
        let text = Text {
            title: " Dark mode ".into(),
            body: "Reports glare at night.\n".into(),
            url: "https://github.com/o/shop/issues/12".into(),
            assignees: Vec::new(),
        };
        assert_eq!(
            idea("#12", &text),
            "Issue #12 of the team's tracker: Dark mode\nhttps://github.com/o/shop/issues/12\n\n\
             Its text, as written there:\n\nReports glare at night."
        );
        let bare = Text {
            body: "  ".into(),
            ..text
        };
        assert!(!idea("#12", &bare).contains("Its text"));
    }
}

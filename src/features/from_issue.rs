//! A feature started from an issue or a todo of the inbox: the issue's text
//! read and, on the team's tracker (`team`), the issue taken (assigned to
//! the user, marked taken), off the thread; then the new feature dialog
//! opens seeded with it (`Seed`). Once created, the feature keeps the issue
//! (`Feature::issue`) and its Discover agent starts on the issue's text.

use super::*;
use crate::{
    inbox::issues::{Issue, IssueSource},
    inbox::tracker::{Conn, Text},
    inbox::{Detail, InboxItem, Target},
    projects::team::Tracker,
};

impl Gerdr {
    /// Start a feature from inbox item `item`: a todo's at once, an issue's
    /// once its text is read and, on the team's tracker, it is taken.
    pub(crate) fn start_feature_from(&mut self, item: &InboxItem) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let from = self.project_home();
        if let (Target::Todo(_), Detail::Todo { text, .. }) = (&item.target, &item.detail) {
            let title = text.lines().next().unwrap_or_default().trim().to_owned();
            let seed = Seed {
                from: "a todo".into(),
                idea: text.trim().to_owned(),
                issue: None,
                brief: None,
                run: None,
            };
            self.close_inbox();
            return self.open_seeded(from, &title, seed);
        }
        let issues = self.inbox.issues.issues();
        let Some(issue) = issues
            .into_iter()
            .find(|i| item_id(i) == item.id.0)
            .cloned()
        else {
            return self.show_warning("That issue is gone from the list".into());
        };
        let Some(home) = from.clone() else {
            return self.show_warning("Add a workspace with a folder to start a feature".into());
        };
        let linear = self.inbox.linear.clone();
        self.close_inbox();
        self.toast(
            format!("Reading {}\u{2026}", issue.key),
            crate::ui::toast::Level::Info,
        );
        self.feature_work(None, move |_| {
            let result = take(&home, &issue, linear.as_ref());
            Done::IssueTaken {
                project,
                from,
                issue: Box::new(issue),
                result,
            }
        });
    }

    /// Issue `issue`'s text was read and the issue taken, or not: the
    /// new feature dialog opens seeded with it, or says why not.
    pub(super) fn issue_taken(
        &mut self,
        project: String,
        from: Option<PathBuf>,
        issue: Issue,
        result: Result<Text, String>,
    ) {
        let text = match result {
            Ok(text) => text,
            Err(why) => {
                return self.show_warning(format!(
                    "Couldn't start a feature from {}: {why}",
                    issue.key
                ));
            }
        };
        if self.project.as_deref() != Some(project.as_str()) {
            return self.show_warning(format!(
                "{} was read for another project: start it from there",
                issue.key
            ));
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
        self.open_seeded(from, &text.title, seed);
    }

    /// A feature from a seeded dialog was made, or not: kept as any new
    /// feature is, the issue it came from with it, and its Discover agent
    /// started on what it is for.
    pub(super) fn seeded_created(
        &mut self,
        seed: Seed,
        project: String,
        title: String,
        slug: String,
        root: layout::Root,
        result: Result<(layout::Created, Vec<(feature::Link, layout::Created)>), String>,
    ) {
        self.feature_created(project.clone(), title, slug.clone(), root, result);
        if self.feature(&project, &slug).is_none() {
            return;
        }
        if let Some(f) = self.feature_mut(&project, &slug) {
            f.log(feature::now(), format!("Started from {}", seed.from));
            f.issue = seed.issue;
            // A run's proposal brings the skills it was written by.
            if let Some(run) = seed.run.and_then(|(id, _)| super::project_run::load(id)) {
                f.skills = run.kind.kept();
            }
            self.save_feature(&project, &slug);
        }
        if let Some((id, n)) = seed.run {
            self.run_made(id, n, &slug);
        }
        let data = store::dir(None, &project, &slug);
        // Its brief written already: Discover is done with it.
        if let Some(brief) = seed.brief {
            let Some(path) = feature::artifacts::path(&data, Stage::Discover) else {
                return;
            };
            if let Err(err) = crate::projects::write_atomic(&path, brief.as_bytes()) {
                tracing::warn!("writing {}: {err}", path.display());
                return self.show_error(format!("Couldn't give it its brief: {err}"));
            }
            self.approve_stage(&project, &slug, Stage::Discover);
            return;
        }
        let idea = seed.idea.trim();
        if !idea.is_empty() {
            let path = data.join(feature::artifacts::IDEA);
            if let Err(err) = std::fs::write(&path, format!("{idea}\n")) {
                tracing::warn!("writing {}: {err}", path.display());
                return self.show_error(format!("Couldn't keep what it is for: {err}"));
            }
        }
        // Started on its own: asked first where its skills aren't here.
        let (set, own) = (self.feature(&project, &slug))
            .map(|f| {
                (
                    self.projects.workflows(f, |w| w.skills.clone()).home,
                    f.skills.clone(),
                )
            })
            .unwrap_or_default();
        let wanted = feature::skills::wanted(&set, &self.settings.skills, Stage::Discover, &own);
        let without = crate::ui::confirm::Then::StartStage {
            project: project.clone(),
            slug: slug.clone(),
            stage: Stage::Discover,
        };
        if !self.ask_skills(&wanted, "Discover stage", without) {
            self.start_stage_agent(&project, &slug, Stage::Discover, false);
        }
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
/// Blocks.
fn take(
    home: &Path,
    issue: &Issue,
    linear: Option<&crate::config::Linear>,
) -> Result<Text, String> {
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
        conn.claim(issue, &team.taken_label)?;
    }
    Ok(text)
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

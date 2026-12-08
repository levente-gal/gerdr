//! What reviewing and watching pull requests changes in a feature's
//! record, made by the flow daemon (`flow::Act::Pr`): the desktop reads
//! GitHub, moves worktrees and shows what came of it; the daemon keeps it.

use serde_json::{Value, json};

use crate::feature::{self, Feature, Status, layout, pr};

/// One change a pull request review makes to a feature's record.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PrChange {
    /// GitHub has the pull request of repository `key` as `read`: answers
    /// what to tell of it, if anything, and whether it has new commits.
    Read { key: String, read: pr::Remote },
    /// Repositories' worktrees moved to their pull requests' heads:
    /// answers what was logged of each.
    HeadMoved {
        moved: Vec<(String, layout::MovedPr)>,
    },
    /// Its pull requests ended: finish it. Answers what to tell, if it
    /// finished.
    Finish,
    /// Title it `title`: answers its title before.
    Title { title: String },
    /// Projects linked (`made`), repositories joined and pull requests
    /// `pulls` added: answers its title before and now (it follows its
    /// pull requests when they gave it).
    Added {
        made: Vec<(feature::Link, layout::Created)>,
        repos: Vec<feature::Repo>,
        pulls: Vec<pr::PullRef>,
    },
}

impl crate::Gerdr {
    /// Have the flow daemon make `change` to review `slug`: its answer.
    pub(crate) fn pr_change<T: serde::de::DeserializeOwned + Default>(
        &mut self,
        project: &str,
        slug: &str,
        change: PrChange,
    ) -> T {
        self.flow_act(
            project,
            slug,
            crate::flow::Act::Pr {
                change: Box::new(change),
            },
        )
    }
}

/// Title `f` `title`, logged: its title before.
fn retitle(f: &mut Feature, title: &str) -> String {
    let old = std::mem::replace(&mut f.title, title.to_owned());
    f.log(feature::now(), format!("titled \u{201c}{title}\u{201d}"));
    old
}

impl crate::flow::engine::Engine {
    /// Keep review `feature`, just made: whether it was new.
    pub(crate) fn create_review(&mut self, project: &str, feature: Feature) -> bool {
        let slug = feature.slug.clone();
        if self.feature(project, &slug).is_some() {
            tracing::warn!("making review {project}/{slug}: it is there already");
            return false;
        }
        (self
            .view
            .features
            .all
            .entry(project.to_owned())
            .or_default())
        .push(feature);
        self.save_feature(project, &slug);
        true
    }

    /// Make the pull request review's `change` to feature `slug`, and save
    /// it if it changed: its answer.
    pub(crate) fn change_pr(&mut self, project: &str, slug: &str, change: PrChange) -> Value {
        let Some(f) = self.feature_mut(project, slug) else {
            return Value::Null;
        };
        let now = feature::now();
        let out = match change {
            PrChange::Read { key, read } => {
                if f.status != Status::Open {
                    return Value::Null;
                }
                // By repository: two can each have a #12.
                let Some(pull) = f.pulls_mut().iter_mut().find(|p| p.repo == key) else {
                    return Value::Null;
                };
                let first = pull.remote.is_none();
                match pull.take_remote(read) {
                    pr::Change::Nothing => return Value::Null,
                    pr::Change::Checks => {
                        self.save_feature(project, slug);
                        return Value::Null;
                    }
                    // Read the first time as it was reviewed: nothing to tell.
                    pr::Change::Pull
                        if first && pull.ended().is_none() && pull.moved().is_none() =>
                    {
                        self.save_feature(project, slug);
                        return Value::Null;
                    }
                    pr::Change::Pull => {}
                }
                let number = pull.number;
                let moved = pull.moved().is_some();
                let (what, tell) = match (pull.ended(), pull.moved()) {
                    (Some(end), _) => {
                        let how = if end.merged() { "merged" } else { "closed" };
                        let text = format!("#{number} was {how} on GitHub: its review can finish");
                        (format!("#{number} {how} on GitHub"), Some(text))
                    }
                    (None, Some(_)) => (
                        format!("#{number} has new commits on GitHub"),
                        Some(format!("#{number} has new commits on GitHub")),
                    ),
                    // Back where the worktree is: an update elsewhere, or undone.
                    (None, None) => (format!("#{number} is as reviewed again"), None),
                };
                f.log(now, what);
                json!(tell.map(|text| (text, moved)))
            }
            PrChange::HeadMoved { moved } => {
                let mut done = Vec::new();
                for (key, moved) in moved {
                    if let Some(repo) = f.repos.iter_mut().find(|r| r.key() == key) {
                        repo.base = moved.base.clone();
                        repo.base_commit = moved.base_commit.clone();
                    }
                    let first = f.repos.first().is_some_and(|r| r.key() == key);
                    let Some(pull) = (f.pulls_mut().iter_mut())
                        .find(|p| p.repo == key || (p.repo.is_empty() && first))
                    else {
                        continue;
                    };
                    pull.moved_to(&moved.head_sha, &moved.base_ref);
                    let text = format!("#{} updated to {}", pull.number, pull.short_head());
                    f.log(now, text.clone());
                    done.push(text);
                }
                // Nothing moved: nothing to save.
                if done.is_empty() {
                    return json!(done);
                }
                json!(done)
            }
            PrChange::Finish => {
                if f.pull().is_none() || f.status != Status::Open {
                    return Value::Null;
                }
                let how = match (f.pr_ended(), f.shipping.reviews.last()) {
                    (Some(end), _) if end.merged() => "merged on GitHub".to_owned(),
                    (Some(_), _) => "closed on GitHub".to_owned(),
                    (None, Some(r)) => format!("{} on GitHub", r.event.done()),
                    (None, None) => "nothing posted".to_owned(),
                };
                // Ship marked done, its Reopen brings the review back for new commits.
                if f.current() == Some(feature::Stage::Ship) {
                    f.tick(now, "you", None);
                }
                f.status = Status::Done;
                f.log(now, format!("Finished: {how}"));
                json!(format!("\u{201c}{}\u{201d} finished", f.title))
            }
            PrChange::Title { title } => json!(retitle(f, &title)),
            PrChange::Added { made, repos, pulls } => {
                let auto = f.auto_title();
                let mut joined = repos;
                for (link, created) in made {
                    f.log(now, format!("linked project {}", link.project));
                    f.links.push(link);
                    joined.extend(created.repos);
                }
                f.insert_repos(joined);
                if let feature::Kind::PrReview(all) = &mut f.kind {
                    all.extend(pulls.iter().cloned());
                }
                for pull in &pulls {
                    f.log(
                        now,
                        format!("added #{} at {}", pull.number, pull.short_head()),
                    );
                }
                let before = f.title.clone();
                // A title its pull requests gave it follows them.
                if auto.is_some_and(|a| a == f.title)
                    && let Some(new) = f.auto_title().filter(|n| *n != f.title)
                {
                    retitle(f, &new);
                }
                json!((before, f.title.clone()))
            }
        };
        self.save_feature(project, slug);
        out
    }
}

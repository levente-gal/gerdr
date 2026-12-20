//! Removing a feature's worktrees from the web, asked first as the
//! desktop asks, and bringing them back.

use serde_json::json;

use super::{Answer, Question, Reply, flow_link, run_acts, said_reply};
use crate::feature::{AfterStep, Feature, Status, layout};
use crate::features::{FeatureRemoval, shipping::after::after_refusal, shipping::run::ShipRun};
use crate::flow::Act;

/// What the feature page's menu offers of these: Remove (named Abandon
/// while it is open) while it has worktrees, Restore once they went and
/// can come back.
pub(super) fn offer(f: &Feature) -> Offer {
    let remove = (f.repos.iter().any(|r| r.worktree.is_dir())).then_some(match f.status {
        Status::Done => "Remove worktrees",
        _ => "Abandon",
    });
    let restore = after_refusal(f, AfterStep::Remove).is_none();
    Offer { remove, restore }
}

/// What the feature page's menu offers of removing its worktrees (`offer`).
pub(super) struct Offer {
    /// Remove's label, while it has worktrees.
    pub(super) remove: Option<&'static str>,
    pub(super) restore: bool,
}

/// Feature `slug`, when it may be acted on from here: written here, and
/// not busy.
fn actable(project: &str, slug: &str) -> Result<Feature, Reply> {
    let found = flow_link::with_view(|v| {
        let f = v
            .feature(project, slug)
            .ok_or("gerdr has no such feature")?;
        if let Some(machine) = &f.writer {
            return Err(format!(
                "{machine} writes it: act there, or take it over on the desktop"
            ));
        }
        if v.feature_busy(project, slug) {
            let title = &f.title;
            return Err(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
        }
        Ok(f.clone())
    });
    match found {
        Err(why) => Err(Reply::error(502, &why)),
        Ok(Err(why)) => Err(Reply::json(&json!({ "error": why }))),
        Ok(Ok(f)) => Ok(f),
    }
}

/// Remove feature `slug`'s worktrees: asked first, naming what goes with
/// them; on yes (`confirm`, `force` as the question had it) the flow
/// daemon closes its terminals and takes them away.
pub(super) fn remove(project: &str, slug: &str, confirm: bool, force: bool) -> Reply {
    let feature = match actable(project, slug) {
        Ok(f) => f,
        Err(reply) => return reply,
    };
    if !confirm {
        let losses = layout::losses(&feature);
        let q = feature.removal_question(&losses);
        let mut lines = q.lines;
        lines.push("Its terminals close".to_owned());
        lines.push("Restore brings it back: this page's menu".to_owned());
        let asks = Question {
            title: q.question,
            body: format!("{}.", lines.join(".\n")),
            go: q.go.into(),
            with: Some(json!({ "force": !losses.is_empty() })),
            ..Question::default()
        };
        return said_reply(Answer::asks(asks));
    }
    let how = FeatureRemoval {
        abandon: feature.removal_question(&[]).abandon,
        force,
    };
    let run = Box::new(ShipRun::RemoveAsked { how });
    said_reply(run_acts(project, slug, vec![Act::ShipRun { run }], None))
}

/// Bring feature `slug`'s worktrees back as they were when they went.
pub(super) fn restore(project: &str, slug: &str) -> Reply {
    let feature = match actable(project, slug) {
        Ok(f) => f,
        Err(reply) => return reply,
    };
    if let Some(why) = after_refusal(&feature, AfterStep::Remove) {
        return Reply::json(&json!({ "error": why }));
    }
    let run = Box::new(ShipRun::Restore);
    said_reply(run_acts(project, slug, vec![Act::ShipRun { run }], None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::fixtures::{feature, repo};

    #[test]
    fn the_menu_offers_remove_while_worktrees_are_there_and_restore_after() {
        let dir = std::env::temp_dir().join(format!("gerdr-removal-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut f = feature("s", vec![repo("api", true)], 1);
        f.repos[0].worktree = dir.clone();
        let o = offer(&f);
        assert_eq!((o.remove, o.restore), (Some("Abandon"), false));
        f.status = Status::Done;
        assert_eq!(offer(&f).remove, Some("Remove worktrees"));
        let _ = std::fs::remove_dir_all(&dir);
        f.after_ran(crate::feature::AfterDone {
            at: 1,
            step: AfterStep::Remove,
            tabs: Vec::new(),
            heads: Vec::new(),
            undone: None,
        });
        let o = offer(&f);
        assert_eq!((o.remove, o.restore), (None, true));
    }
}

//! The errors of the services running in the panes (web servers, workers),
//! as gerdr shows them: a desktop notification as each comes, an inbox
//! item per error (the same one again counted on it), a count on its
//! workspace in the sidebar until it is looked at. A service whose command
//! stops by itself (not by a Ctrl+C typed into its pane, nor by gerdr
//! stopping or restarting it) is told the same way, until it runs again.
//!
//! Every project whose herdr session runs is watched, the one shown and
//! the others (by the commands their records keep), unless another gerdr
//! shows it: an error in a project out of sight is told too, and going to
//! it switches to its project. What was found is kept in `state.json`, so
//! it outlives a restart of gerdr, and where reading each pane left off
//! too, so a restarted gerdr tells what came while it was down.
//!
//! An error the user ignores (by its fingerprint, in every pane of its
//! project) is kept apart, one record for all its panes: still counted as
//! it comes, listed light in the inbox, but never notified nor counted in
//! the sidebar. Unlike `[services] ignore`, which never takes its lines for
//! errors at all, it stays in sight.
//!
//! `service_watch` finds them, on a thread per session; this keeps them
//! and wires them into gerdr.

#[cfg(feature = "desktop")]
mod desktop;
pub(crate) mod errors;
pub(crate) mod watch;

use std::{
    collections::HashMap,
    sync::mpsc,
    time::{Duration, Instant},
};

use calloop::RegistrationToken;
use serde::{Deserialize, Serialize};

use crate::{
    chrome,
    config::Services,
    projects::services::{errors::ServiceError, watch::Service},
};

/// The prefix of a notification's key for a service's error:
/// `service:<project>|<pane id>|<fingerprint>`.
pub const NOTIFY_PREFIX: &str = "service:";
/// The fingerprint of a service having stopped.
pub const STOPPED: &str = "stopped";
/// How long after a Ctrl+C typed into a pane its service stopping is the
/// user's doing.
const INTERRUPT_GRACE: Duration = Duration::from_secs(15);
/// How often the projects out of sight are looked for running sessions.
const DISCOVER_EVERY: Duration = Duration::from_secs(30);
/// How long an error asked for in another project waits for it to show.
const SHOW_WAIT: Duration = Duration::from_secs(20);
/// The most errors kept, the newest.
const MAX_GROUPS: usize = 200;
/// The most ignored errors kept, the last to come.
const MAX_IGNORED: usize = 100;

/// An error a service printed (or its stopping), and how many times since.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorGroup {
    /// The project of its pane, by id.
    pub project: String,
    pub pane_id: String,
    pub fingerprint: String,
    pub title: String,
    /// All of its last time, as printed; a stopped service's last lines.
    pub lines: Vec<String>,
    /// What the service was called when it last came.
    #[serde(default)]
    pub service: String,
    pub count: u32,
    /// When it first and last came, in seconds since the epoch.
    pub first_secs: u64,
    pub last_secs: u64,
    /// Whether it was looked at since it last came.
    #[serde(default)]
    pub seen: bool,
    /// Whether its pane was closed since it last came: an ignored error's
    /// record outlives its pane.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pane_gone: bool,
}

impl ErrorGroup {
    /// Whether it is a service having stopped.
    pub fn is_stop(&self) -> bool {
        self.fingerprint == STOPPED
    }
}

/// The watcher of a project's session.
struct Watcher {
    session: String,
    tx: mpsc::Sender<Vec<Service>>,
    token: RegistrationToken,
    /// The list last sent to it.
    sent: Vec<Service>,
}

/// Which error of which pane of which project: what an Undo marks as not
/// looked at again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceErrorKey {
    /// The project's id.
    pub project: String,
    pub pane_id: String,
    pub fingerprint: String,
}

/// What gerdr keeps of the watching (the errors themselves are in the
/// store, `Store::service_errors`).
#[derive(Default)]
pub struct ServiceErrors {
    /// By project id.
    watchers: HashMap<String, Watcher>,
    /// When Ctrl+C was last typed into each pane of the project shown.
    interrupts: HashMap<String, Instant>,
    pub settings: Services,
    /// An error to show once its project does: project, pane,
    /// fingerprint, until when.
    pending: Option<(String, String, String, Instant)>,
    /// Whether the projects out of sight are being looked at.
    discovering: bool,
    /// The source of their answer, while it is awaited.
    discovery: Option<RegistrationToken>,
}

impl ServiceErrors {
    /// Watching nothing yet, with the `[services]` settings.
    pub fn new(settings: Services) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }
}

/// The key of pane `pane_id` of herdr session `session` among the saved
/// anchors.
fn anchor_key(session: &str, pane_id: &str) -> String {
    format!("{session}|{pane_id}")
}

/// What a notification or an inbox item calls `command`.
fn command_label(command: &str) -> String {
    chrome::command_line(command).unwrap_or_else(|| command.to_owned())
}

/// An error's state across both lists, by project and fingerprint, before
/// it was ignored, ignored no more or forgotten: what an Undo puts back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorsSnapshot {
    /// The project's id.
    pub project: String,
    pub fingerprint: String,
    /// Its groups, a pane each, the newest first.
    pub groups: Vec<ErrorGroup>,
    /// Its record, when it was ignored.
    pub ignored: Option<ErrorGroup>,
    /// How many times it had come, across both lists, right after: what
    /// is over that came since.
    pub after: u32,
}

impl ErrorsSnapshot {
    /// How many times it had come, across both lists.
    fn total(&self) -> u32 {
        self.groups
            .iter()
            .chain(&self.ignored)
            .map(|g| g.count)
            .sum()
    }
}

/// Whether `g` is project `project`'s error `fingerprint`, of any pane.
fn same_error(g: &ErrorGroup, project: &str, fingerprint: &str) -> bool {
    g.project == project && g.fingerprint == fingerprint
}

/// Project `project`'s error `fingerprint` as `groups` and `ignored` hold
/// it, `after` its count as it is: what ignoring it or ignoring it no
/// more leaves.
fn snapshot(
    groups: &[ErrorGroup],
    ignored: &[ErrorGroup],
    project: &str,
    fingerprint: &str,
) -> ErrorsSnapshot {
    let mut snap = ErrorsSnapshot {
        project: project.to_owned(),
        fingerprint: fingerprint.to_owned(),
        groups: groups
            .iter()
            .filter(|g| same_error(g, project, fingerprint))
            .cloned()
            .collect(),
        ignored: ignored
            .iter()
            .find(|g| same_error(g, project, fingerprint))
            .cloned(),
        after: 0,
    };
    snap.after = snap.total();
    snap
}

/// Ignore project `project`'s error `fingerprint`: its groups (one per
/// pane) leave `groups` for one record in `ignored`, their counts summed,
/// the newest's lines kept. `None` for a service having stopped (every
/// stop shares that fingerprint) or an error not there.
fn ignore_in(
    groups: &mut Vec<ErrorGroup>,
    ignored: &mut Vec<ErrorGroup>,
    project: &str,
    fingerprint: &str,
) -> Option<ErrorsSnapshot> {
    if fingerprint == STOPPED {
        return None;
    }
    let before = snapshot(groups, ignored, project, fingerprint);
    let newest = before.groups.iter().max_by_key(|g| g.last_secs)?;
    let mut record = before.ignored.clone().unwrap_or_else(|| ErrorGroup {
        count: 0,
        first_secs: newest.first_secs,
        ..newest.clone()
    });
    if record.last_secs <= newest.last_secs {
        take_last(&mut record, newest);
    }
    record.count += before.groups.iter().map(|g| g.count).sum::<u32>();
    record.first_secs = before
        .groups
        .iter()
        .map(|g| g.first_secs)
        .fold(record.first_secs, u64::min);
    record.seen = true;
    groups.retain(|g| !same_error(g, project, fingerprint));
    ignored.retain(|g| !same_error(g, project, fingerprint));
    insert_newest_first(ignored, record, MAX_IGNORED);
    Some(before)
}

/// Stop ignoring project `project`'s error `fingerprint`: its record goes
/// back among `groups`, as looked at. `None` if it wasn't ignored.
fn unignore_in(
    groups: &mut Vec<ErrorGroup>,
    ignored: &mut Vec<ErrorGroup>,
    project: &str,
    fingerprint: &str,
) -> Option<ErrorsSnapshot> {
    let before = snapshot(groups, ignored, project, fingerprint);
    let at = ignored
        .iter()
        .position(|g| same_error(g, project, fingerprint))?;
    let mut record = ignored.remove(at);
    record.seen = true;
    // A group of the same pane can't be there: ignored errors make none.
    groups.retain(|g| !(same_error(g, project, fingerprint) && g.pane_id == record.pane_id));
    insert_newest_first(groups, record, MAX_GROUPS);
    Some(before)
}

/// Forget project `project`'s ignored error `fingerprint`: its record
/// leaves `ignored`, so the next time it comes it is told of as new.
/// `None` if it wasn't ignored.
fn forget_in(
    groups: &[ErrorGroup],
    ignored: &mut Vec<ErrorGroup>,
    project: &str,
    fingerprint: &str,
) -> Option<ErrorsSnapshot> {
    let mut before = snapshot(groups, ignored, project, fingerprint);
    before.after -= before.ignored.as_ref()?.count;
    ignored.retain(|g| !same_error(g, project, fingerprint));
    Some(before)
}

/// Put project `snap.project`'s error `snap.fingerprint` back in `groups`
/// and `ignored` as `snap` holds it, with what came of it since: counted
/// on its record when that is put back, else on its group of the pane it
/// last came in (a new one if none), as not looked at.
fn restore_in(groups: &mut Vec<ErrorGroup>, ignored: &mut Vec<ErrorGroup>, snap: ErrorsSnapshot) {
    let (project, fingerprint) = (snap.project.clone(), snap.fingerprint.clone());
    let now = snapshot(groups, ignored, &project, &fingerprint);
    let came = now.total().saturating_sub(snap.after);
    let newest = (now.groups.iter())
        .chain(&now.ignored)
        .max_by_key(|g| g.last_secs)
        .cloned()
        .filter(|_| came > 0);
    groups.retain(|g| !same_error(g, &project, &fingerprint));
    ignored.retain(|g| !same_error(g, &project, &fingerprint));
    let ErrorsSnapshot {
        groups: mut kept,
        ignored: mut record,
        ..
    } = snap;
    if let Some(newest) = newest {
        match record.as_mut() {
            Some(record) => {
                record.count += came;
                if record.last_secs <= newest.last_secs {
                    take_last(record, &newest);
                }
            }
            None => match kept.iter_mut().find(|g| g.pane_id == newest.pane_id) {
                Some(group) => {
                    group.count += came;
                    take_last(group, &newest);
                    group.seen = false;
                }
                None => kept.push(ErrorGroup {
                    count: came,
                    first_secs: newest.last_secs,
                    seen: false,
                    ..newest
                }),
            },
        }
    }
    for group in kept {
        insert_newest_first(groups, group, MAX_GROUPS);
    }
    if let Some(record) = record {
        insert_newest_first(ignored, record, MAX_IGNORED);
    }
}

/// Take `newest`'s last time (when, where, what) onto `g`.
fn take_last(g: &mut ErrorGroup, newest: &ErrorGroup) {
    g.pane_id = newest.pane_id.clone();
    g.title = newest.title.clone();
    g.lines = newest.lines.clone();
    g.service = newest.service.clone();
    g.last_secs = newest.last_secs;
    g.pane_gone = newest.pane_gone;
}

/// Put `group` into `groups` (the newest first) where its last time goes,
/// keeping at most `max`.
fn insert_newest_first(groups: &mut Vec<ErrorGroup>, group: ErrorGroup, max: usize) {
    let at = groups
        .iter()
        .position(|g| g.last_secs <= group.last_secs)
        .unwrap_or(groups.len());
    groups.insert(at, group);
    groups.truncate(max);
}

/// Mark the records in `ignored` of project `project` whose pane `closed`
/// says is closed as such; whether one was not yet.
fn mark_panes_gone(
    ignored: &mut [ErrorGroup],
    project: &str,
    closed: impl Fn(&str) -> bool,
) -> bool {
    let mut changed = false;
    for record in ignored
        .iter_mut()
        .filter(|g| g.project == project && !g.pane_gone && closed(&g.pane_id))
    {
        record.pane_gone = true;
        changed = true;
    }
    changed
}

/// Count `error` of project `project`'s pane `pane_id` (service `label`)
/// on its record in `ignored`, at `now`, the record then first: whether
/// it is ignored.
fn record_ignored(
    ignored: &mut Vec<ErrorGroup>,
    project: &str,
    pane_id: &str,
    label: &str,
    error: &ServiceError,
    now: u64,
) -> bool {
    let Some(at) = ignored
        .iter()
        .position(|g| same_error(g, project, &error.fingerprint))
    else {
        return false;
    };
    let mut record = ignored.remove(at);
    record.count += 1;
    record.pane_id = pane_id.to_owned();
    record.title = error.title.clone();
    record.lines = error.lines.clone();
    record.service = label.to_owned();
    record.last_secs = now;
    record.pane_gone = false;
    ignored.insert(0, record);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_round_trip() {
        let g = ErrorGroup {
            project: "api".into(),
            pane_id: "w1:p2".into(),
            fingerprint: STOPPED.into(),
            title: "Stopped: npm run dev".into(),
            lines: vec!["boom".into()],
            service: "npm run dev".into(),
            count: 2,
            first_secs: 1,
            last_secs: 2,
            seen: false,
            pane_gone: false,
        };
        let text = serde_json::to_string(&g).unwrap();
        // Not written while its pane is there.
        assert!(!text.contains("pane_gone"));
        assert_eq!(serde_json::from_str::<ErrorGroup>(&text).unwrap(), g);
        assert!(g.is_stop());
        let gone = ErrorGroup {
            pane_gone: true,
            ..g
        };
        let text = serde_json::to_string(&gone).unwrap();
        assert_eq!(serde_json::from_str::<ErrorGroup>(&text).unwrap(), gone);
    }

    fn group(pane: &str, fingerprint: &str, count: u32, first: u64, last: u64) -> ErrorGroup {
        ErrorGroup {
            project: "api".into(),
            pane_id: pane.into(),
            fingerprint: fingerprint.into(),
            title: format!("ValueError {pane}"),
            lines: vec![format!("line {pane}")],
            service: "runserver".into(),
            count,
            first_secs: first,
            last_secs: last,
            seen: false,
            pane_gone: false,
        }
    }

    #[test]
    fn ignoring_merges_the_panes_into_one_record() {
        let mut groups = vec![
            group("w1:p1", "f", 3, 10, 50),
            group("w1:p1", "g", 1, 20, 40),
            group("w2:p1", "f", 2, 5, 30),
        ];
        let mut ignored = Vec::new();
        let before = ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].fingerprint, "g");
        assert_eq!(ignored.len(), 1);
        let record = &ignored[0];
        assert_eq!(
            (record.count, record.first_secs, record.last_secs),
            (5, 5, 50)
        );
        assert_eq!(record.pane_id, "w1:p1");
        assert_eq!(record.lines, vec!["line w1:p1".to_owned()]);
        assert!(record.seen);
        assert_eq!(before.groups.len(), 2);
        assert!(before.ignored.is_none());
        // Another project's same fingerprint stays.
        let mut other = vec![ErrorGroup {
            project: "web".into(),
            ..group("w1:p1", "f", 1, 1, 1)
        }];
        assert!(ignore_in(&mut other, &mut ignored, "api", "f").is_none());
        assert_eq!(other.len(), 1);
    }

    #[test]
    fn a_stop_cant_be_ignored() {
        let mut groups = vec![group("w1:p1", STOPPED, 1, 1, 1)];
        let mut ignored = Vec::new();
        assert!(ignore_in(&mut groups, &mut ignored, "api", STOPPED).is_none());
        assert_eq!(groups.len(), 1);
        assert!(ignored.is_empty());
    }

    #[test]
    fn an_ignored_error_counts_on_its_record() {
        let mut groups = vec![group("w1:p1", "f", 1, 1, 1)];
        let mut ignored = Vec::new();
        ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        let error = ServiceError {
            fingerprint: "f".into(),
            title: "ValueError: tool 3".into(),
            lines: vec!["new".into()],
        };
        assert!(record_ignored(
            &mut ignored,
            "api",
            "w9:p1",
            "dev",
            &error,
            99
        ));
        assert_eq!(ignored[0].count, 2);
        assert_eq!(ignored[0].pane_id, "w9:p1");
        assert_eq!(ignored[0].title, "ValueError: tool 3");
        assert_eq!(ignored[0].last_secs, 99);
        let other = ServiceError {
            fingerprint: "g".into(),
            ..error
        };
        assert!(!record_ignored(
            &mut ignored,
            "api",
            "w9:p1",
            "dev",
            &other,
            99
        ));
    }

    #[test]
    fn ignored_no_more_it_lists_again_looked_at() {
        let mut groups = vec![
            group("w1:p1", "g", 1, 1, 100),
            group("w1:p1", "f", 1, 1, 10),
        ];
        let mut ignored = Vec::new();
        ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        let before = unignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        assert!(ignored.is_empty());
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].fingerprint, "f");
        assert!(groups[1].seen);
        assert!(before.ignored.is_some());
        assert!(unignore_in(&mut groups, &mut ignored, "api", "f").is_none());
    }

    fn error(fingerprint: &str, line: &str) -> ServiceError {
        ServiceError {
            fingerprint: fingerprint.into(),
            title: format!("ValueError: {line}"),
            lines: vec![line.into()],
        }
    }

    #[test]
    fn undo_of_ignoring_keeps_what_came_since() {
        let mut groups = vec![
            group("w1:p1", "f", 3, 10, 50),
            group("w2:p1", "f", 2, 5, 30),
        ];
        let mut ignored = Vec::new();
        let before = ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        // Twice more while ignored, in the second pane.
        for at in [60, 70] {
            assert!(record_ignored(
                &mut ignored,
                "api",
                "w2:p1",
                "dev",
                &error("f", "late"),
                at
            ));
        }
        restore_in(&mut groups, &mut ignored, before);
        assert!(ignored.is_empty());
        assert_eq!(groups.len(), 2);
        // Counted on the pane it came in, as not looked at, the newest now.
        let late = &groups[0];
        assert_eq!(late.pane_id, "w2:p1");
        assert_eq!((late.count, late.first_secs, late.last_secs), (4, 5, 70));
        assert_eq!(late.lines, vec!["late".to_owned()]);
        assert!(!late.seen);
        assert_eq!((groups[1].pane_id.as_str(), groups[1].count), ("w1:p1", 3));

        // Come in a pane it had no group of: a group of its own.
        let mut groups = vec![group("w1:p1", "f", 3, 10, 50)];
        let before = ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        record_ignored(&mut ignored, "api", "w9:p1", "dev", &error("f", "new"), 80);
        restore_in(&mut groups, &mut ignored, before);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            (
                groups[0].pane_id.as_str(),
                groups[0].count,
                groups[0].first_secs
            ),
            ("w9:p1", 1, 80)
        );
        assert_eq!(groups[1].count, 3);
    }

    #[test]
    fn undo_of_ignoring_no_more_keeps_what_came_since() {
        let mut groups = vec![group("w1:p1", "f", 3, 10, 50)];
        let mut ignored = Vec::new();
        ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        let before = unignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        // Since: once more in its pane, once in another (told of, a
        // group of its own).
        groups[0].count += 1;
        groups[0].last_secs = 60;
        groups.insert(
            0,
            ErrorGroup {
                lines: vec!["other".into()],
                ..group("w2:p1", "f", 1, 90, 90)
            },
        );
        restore_in(&mut groups, &mut ignored, before);
        assert!(groups.is_empty());
        assert_eq!(ignored.len(), 1);
        let record = &ignored[0];
        assert_eq!((record.count, record.last_secs), (5, 90));
        assert_eq!(record.pane_id, "w2:p1");
        assert_eq!(record.lines, vec!["other".to_owned()]);
    }

    #[test]
    fn a_forgotten_record_comes_back_with_an_undo() {
        let mut groups = vec![group("w1:p1", "f", 3, 10, 50)];
        let mut ignored = Vec::new();
        ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        let kept = ignored.clone();
        let before = forget_in(&groups, &mut ignored, "api", "f").unwrap();
        assert!(ignored.is_empty());
        assert!(forget_in(&groups, &mut ignored, "api", "f").is_none());
        restore_in(&mut groups, &mut ignored, before);
        assert_eq!(ignored, kept);
        // One that came while forgotten made a group: back on the record.
        let before = forget_in(&groups, &mut ignored, "api", "f").unwrap();
        groups.push(group("w1:p1", "f", 1, 70, 70));
        restore_in(&mut groups, &mut ignored, before);
        assert!(groups.is_empty());
        assert_eq!((ignored[0].count, ignored[0].last_secs), (4, 70));
    }

    #[test]
    fn ignored_records_are_kept_the_last_to_come_first_and_capped() {
        let mut groups = Vec::new();
        let mut ignored = Vec::new();
        for k in 0..MAX_IGNORED as u64 + 5 {
            let fingerprint = format!("f{k}");
            groups.push(group("w1:p1", &fingerprint, 1, k, k));
            ignore_in(&mut groups, &mut ignored, "api", &fingerprint).unwrap();
        }
        assert_eq!(ignored.len(), MAX_IGNORED);
        assert_eq!(ignored[0].fingerprint, format!("f{}", MAX_IGNORED + 4));
        // The oldest went.
        assert!(ignored.iter().all(|g| g.fingerprint != "f0"));
        // One coming again goes first.
        let last = ignored.last().unwrap().fingerprint.clone();
        record_ignored(&mut ignored, "api", "w1:p1", "dev", &error(&last, "x"), 999);
        assert_eq!(ignored[0].fingerprint, last);
    }

    #[test]
    fn a_closed_panes_record_stays_marked_until_it_comes_again() {
        let mut groups = vec![group("w1:p1", "f", 1, 1, 1), group("w2:p1", "g", 1, 1, 1)];
        let mut ignored = Vec::new();
        ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        ignore_in(&mut groups, &mut ignored, "api", "g").unwrap();
        assert!(mark_panes_gone(&mut ignored, "api", |p| p == "w1:p1"));
        // Once only; another project's untouched.
        assert!(!mark_panes_gone(&mut ignored, "api", |p| p == "w1:p1"));
        assert!(!mark_panes_gone(&mut ignored, "web", |_| true));
        let gone = |ignored: &[ErrorGroup], f: &str| {
            ignored
                .iter()
                .find(|g| g.fingerprint == f)
                .unwrap()
                .pane_gone
        };
        assert!(gone(&ignored, "f"));
        assert!(!gone(&ignored, "g"));
        record_ignored(&mut ignored, "api", "w3:p1", "dev", &error("f", "x"), 9);
        assert!(!gone(&ignored, "f"));
    }

    #[test]
    fn undo_puts_both_lists_back() {
        let start = vec![
            group("w1:p1", "f", 3, 10, 50),
            group("w1:p1", "g", 1, 20, 40),
            group("w2:p1", "f", 2, 5, 30),
        ];
        let mut groups = start.clone();
        let mut ignored = Vec::new();
        let before = ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        restore_in(&mut groups, &mut ignored, before);
        assert_eq!(groups, start);
        assert!(ignored.is_empty());

        ignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        let (kept_groups, kept_ignored) = (groups.clone(), ignored.clone());
        let before = unignore_in(&mut groups, &mut ignored, "api", "f").unwrap();
        restore_in(&mut groups, &mut ignored, before);
        assert_eq!((groups, ignored), (kept_groups, kept_ignored));
    }

    #[test]
    fn labels_commands() {
        assert_eq!(command_label("npm run dev"), "npm run dev");
    }

    #[test]
    fn anchors_are_kept_by_session() {
        assert_eq!(anchor_key("gerdr-api", "w1:p1"), "gerdr-api|w1:p1");
    }
}

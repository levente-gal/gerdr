//! Workspace records: when what a project remembers of its workspaces is
//! forgotten. The shell feeds it what herdr reports and which records are
//! still open in gerdr; it says what changed, and the shell saves it.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};

use super::{Captured, Foreground, PaneRecord, Project};
use crate::panes::herdr::{TabDetail, WorkspaceInfo};

/// How long a pane's shell must stay idle (or the pane gone) before the
/// command it ran is forgotten: panes dying while the machine shuts down
/// mustn't count.
pub const FORGET_IDLE: Duration = Duration::from_secs(10);

/// What the rules for forgetting workspace records keep between rounds.
#[derive(Debug, Default)]
pub struct Forgetting {
    /// Since when each herdr pane's shell has been idle, by pane id: its
    /// command is forgotten only after a while, so panes dying on shutdown
    /// don't count.
    idle_since: HashMap<String, Instant>,
    /// The process leading each herdr pane's foreground when its command was
    /// last noted, by pane id: a command is noted once per process, as
    /// some rewrite their command line once running.
    pane_leaders: HashMap<String, i32>,
    /// Since when each workspace herdr said closed has been, by herdr id:
    /// forgotten only after a while, so a server going down doesn't count.
    closed_workspaces: HashMap<String, Instant>,
    /// The project's workspaces, by herdr id, that the restarted server
    /// hasn't brought back yet: what ran in them runs again once it does.
    replay_pending: HashSet<String>,
    /// Since when each record without a herdr workspace has had no
    /// workspace open, by id (see `keep`).
    gone_since: HashMap<String, Instant>,
    /// The records of the workspaces closed on purpose, to forget once
    /// they are gone (see `keep`).
    closing_records: HashSet<String>,
}

/// What a round of herdr's reports did to the records.
#[derive(Debug, Default, PartialEq)]
pub struct Kept {
    /// Whether the records changed: they need saving.
    pub changed: bool,
    /// The workspaces, by herdr id, the restarted server brought back late:
    /// what ran in them runs again.
    pub replay: Vec<String>,
}

impl Forgetting {
    /// Herdr said workspace `herdr_id` closed: forgotten if it stays closed
    /// (see `capture`).
    pub fn closed(&mut self, herdr_id: String, now: Instant) {
        self.closed_workspaces.entry(herdr_id).or_insert(now);
    }

    /// The server went away: the workspaces closed as it went down come
    /// back with it.
    pub fn server_gone(&mut self) {
        self.closed_workspaces.clear();
    }

    /// Record `id`'s workspace is closed on purpose: once gone, it doesn't
    /// come back.
    pub fn closing(&mut self, id: String) {
        self.closing_records.insert(id);
    }

    /// Whether record `id`'s workspace is being closed on purpose.
    pub fn is_closing(&self, id: &str) -> bool {
        self.closing_records.contains(id)
    }

    /// The server was restarted with `workspaces`: those of `project` it
    /// hasn't brought back yet are run again once it does.
    pub fn restored(&mut self, project: Option<&Project>, workspaces: &[WorkspaceInfo]) {
        self.replay_pending = project.map_or_else(HashSet::new, |p| {
            p.workspaces
                .iter()
                .filter_map(|r| r.herdr_id.clone())
                .filter(|id| workspaces.iter().all(|ws| ws.workspace_id != *id))
                .collect()
        });
    }

    /// What ran in workspace `herdr_id` was run again.
    pub fn replayed(&mut self, herdr_id: &str) {
        self.replay_pending.remove(herdr_id);
    }

    /// Remember what runs in each pane of `project` from a round of herdr's
    /// `tabs`, and what was learnt of their `foregrounds` (by pane id; a
    /// pane missing herdr couldn't tell). A command is forgotten once its
    /// shell has been idle (or its pane gone) for `FORGET_IDLE`, a workspace
    /// once it has been closed that long, unless its record is still `open`
    /// in gerdr. A round with no tabs at all says nothing: the server may be
    /// on its way down. Nothing is forgotten while `restoring`, and the
    /// workspaces the restarted server brings back late are to be replayed.
    pub fn capture(
        &mut self,
        mut project: Option<&mut Project>,
        tabs: &HashMap<String, TabDetail>,
        mut foregrounds: HashMap<String, Foreground>,
        open: &HashSet<&str>,
        restoring: bool,
        now: Instant,
    ) -> Kept {
        if tabs.is_empty() {
            return Kept::default();
        }
        if !restoring {
            self.replay_pending.clear();
        }
        let mut changed = false;
        let mut live: HashSet<&str> = HashSet::new();
        let mut seen_workspaces: HashSet<&str> = HashSet::new();
        for detail in tabs.values() {
            for (index, pane) in detail.panes.iter().enumerate() {
                live.insert(&pane.pane_id);
                seen_workspaces.insert(&pane.workspace_id);
                // Without an answer about the process, nothing is known.
                let foreground = foregrounds.remove(&pane.pane_id);
                let idle_long = match foreground {
                    Some(Foreground::Idle) => {
                        let since = self.idle_since.entry(pane.pane_id.clone()).or_insert(now);
                        now - *since >= FORGET_IDLE && !restoring
                    }
                    _ => {
                        self.idle_since.remove(&pane.pane_id);
                        false
                    }
                };
                let leader = self.pane_leaders.get(&pane.pane_id).copied();
                let (mut note, leader) = leader_note(foreground, leader, idle_long);
                match leader {
                    Some(pid) => self.pane_leaders.insert(pane.pane_id.clone(), pid),
                    None => self.pane_leaders.remove(&pane.pane_id),
                };
                if restoring && note == Note::Clear {
                    note = Note::Keep;
                }
                if let Some(record) = project.as_deref_mut().and_then(|p| {
                    p.workspaces
                        .iter_mut()
                        .find(|w| w.mirrors(&pane.workspace_id))
                }) {
                    let place = (detail.index, index);
                    let cwd = pane.cwd.as_deref();
                    changed |= note_pane(&mut record.panes, &pane.pane_id, place, note, cwd);
                }
            }
        }
        self.pane_leaders.retain(|id, _| live.contains(id.as_str()));
        let late: Vec<String> = self
            .replay_pending
            .iter()
            .filter(|id| seen_workspaces.contains(id.as_str()))
            .cloned()
            .collect();
        // Closed for a while, and not back.
        let closed: Vec<String> = self
            .closed_workspaces
            .iter()
            .filter(|(_, since)| now - **since >= FORGET_IDLE && !restoring)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &closed {
            self.closed_workspaces.remove(id);
        }
        let closed: HashSet<&str> = closed
            .iter()
            .map(String::as_str)
            .filter(|id| !seen_workspaces.contains(id))
            .collect();
        // Panes gone from a workspace still there.
        if let Some(p) = project {
            let before = p.workspaces.len();
            // A workspace still open in gerdr, with its apps, keeps its record.
            p.workspaces.retain(|r| {
                !r.herdr_id
                    .as_deref()
                    .is_some_and(|id| closed.contains(id) && !open.contains(r.id.as_str()))
            });
            changed |= p.workspaces.len() != before;
            for record in &mut p.workspaces {
                if record
                    .herdr_id
                    .as_deref()
                    .is_some_and(|id| closed.contains(id))
                {
                    record.herdr_id = None;
                    record.panes.clear();
                    changed = true;
                }
                let seen = record
                    .herdr_id
                    .as_deref()
                    .is_some_and(|id| seen_workspaces.contains(id));
                if !seen || restoring {
                    continue;
                }
                let before = record.panes.len();
                record.panes.retain(|r| {
                    if live.contains(r.pane_id.as_str()) {
                        return true;
                    }
                    let since = self.idle_since.entry(r.pane_id.clone()).or_insert(now);
                    now - *since < FORGET_IDLE
                });
                changed |= record.panes.len() != before;
            }
            let recorded: HashSet<&str> = p
                .workspaces
                .iter()
                .flat_map(|r| &r.panes)
                .map(|r| r.pane_id.as_str())
                .collect();
            self.idle_since
                .retain(|id, _| live.contains(id.as_str()) || recorded.contains(id.as_str()));
        }
        Kept {
            changed,
            replay: late,
        }
    }

    /// Forget the records of `project` whose workspace closed on purpose
    /// and is no longer `open` in gerdr, and one without a herdr workspace
    /// once it has had none open for `FORGET_IDLE` (not while `restoring`);
    /// a quit app's record keeps its place, without what to start. Whether
    /// the records changed.
    pub fn keep(
        &mut self,
        mut project: Option<&mut Project>,
        open: &HashSet<&str>,
        restoring: bool,
        now: Instant,
    ) -> bool {
        let mut changed = false;
        let closed: Vec<String> = self
            .closing_records
            .extract_if(|id| !open.contains(id.as_str()))
            .collect();
        if let Some(p) = project.as_deref_mut()
            && !closed.is_empty()
        {
            p.workspaces.retain(|r| !closed.contains(&r.id));
            changed = true;
        }
        let gone: Vec<String> = project.as_deref().map_or(Vec::new(), |p| {
            p.workspaces
                .iter()
                .filter(|r| r.herdr_id.is_none() && !open.contains(r.id.as_str()))
                .map(|r| r.id.clone())
                .collect()
        });
        self.gone_since.retain(|id, _| gone.contains(id));
        for id in gone {
            let since = *self.gone_since.entry(id.clone()).or_insert(now);
            if now - since >= FORGET_IDLE && !restoring {
                self.gone_since.remove(&id);
                if let Some(p) = project.as_deref_mut() {
                    match p.workspaces.iter_mut().find(|r| r.id == id) {
                        // Its app quit: keep the place, not what to start.
                        Some(r) if r.keeps_place() => {
                            if !r.tabs.is_empty() || !r.panes.is_empty() {
                                r.tabs.clear();
                                r.panes.clear();
                                changed = true;
                            }
                        }
                        _ => {
                            p.workspaces.retain(|r| r.id != id);
                            changed = true;
                        }
                    }
                }
            }
        }
        changed
    }
}

/// Let go of the herdr workspaces of `project` that a server started with
/// `herdr_ids` doesn't have, if it is `complete`: their apps come back
/// without them. Whether the records changed.
pub fn started(project: &mut Project, herdr_ids: &[&str], complete: bool) -> bool {
    let mut changed = false;
    if !complete {
        return changed;
    }
    for record in &mut project.workspaces {
        if let Some(id) = &record.herdr_id
            && herdr_ids.iter().all(|ws| *ws != id.as_str())
        {
            record.herdr_id = None;
            changed = true;
        }
    }
    changed
}

/// What a round of herdr's reports changes in a pane's saved command.
#[derive(Clone, Debug, PartialEq)]
enum Note {
    /// Nothing.
    Keep,
    /// This, if it has none.
    Fill(Captured),
    /// This instead.
    Set(Captured),
    /// It runs nothing worth running again.
    Clear,
}

/// What `foreground` (`None`: herdr couldn't tell) changes in a pane's
/// saved command, given the process `leader` that led its foreground when
/// it was last noted, and whether its shell has been idle long enough to
/// forget its command (`idle_long`); and the leader to remember now.
/// A command is noted once per process: some rewrite their command line
/// once running (setproctitle). One that can't be read back then keeps
/// what was noted, as it may be the same program run again; one never run
/// again (see `projects::DENY`) is another program, and clears it.
fn leader_note(
    foreground: Option<Foreground>,
    leader: Option<i32>,
    idle_long: bool,
) -> (Note, Option<i32>) {
    use Foreground::{Busy, Idle, Untracked};
    match foreground {
        None => (Note::Keep, leader),
        Some(Idle) if idle_long => (Note::Clear, None),
        Some(Idle) => (Note::Keep, None),
        Some(Busy { pid, captured }) if leader == Some(pid) => (Note::Fill(captured), leader),
        Some(Busy { pid, captured }) => (Note::Set(captured), Some(pid)),
        Some(Untracked { pid, .. }) if leader == Some(pid) => (Note::Keep, leader),
        Some(Untracked { pid, denied: true }) => (Note::Clear, Some(pid)),
        Some(Untracked { pid, denied: false }) => (Note::Keep, Some(pid)),
    }
}

/// Bring the record of herdr pane `pane_id` (tab `tab`, pane `index` in it,
/// in folder `pane_cwd`) up to date with what runs in it, as `note` says.
/// Returns whether it changed.
fn note_pane(
    records: &mut Vec<PaneRecord>,
    pane_id: &str,
    (tab, index): (usize, usize),
    note: Note,
    pane_cwd: Option<&Path>,
) -> bool {
    let existing = records.iter_mut().find(|r| r.pane_id == pane_id);
    let record = match (existing, &note) {
        (Some(record), _) => record,
        (None, Note::Fill(_) | Note::Set(_)) => {
            records.push(PaneRecord {
                pane_id: pane_id.to_owned(),
                ..Default::default()
            });
            records.last_mut().expect("just pushed")
        }
        (None, Note::Keep | Note::Clear) => return false,
    };
    let before = record.clone();
    record.tab = tab;
    record.index = index;
    // The last command, with where it ran: the shell may move on. Kept
    // whatever runs next, for the pane's Restart button.
    if let Note::Set(captured) | Note::Fill(captured) = &note
        && (matches!(note, Note::Set(_)) || record.last.is_none())
        && super::reboot::is_last_command(&captured.command)
    {
        let mut last = captured.clone();
        last.cwd = last.cwd.or_else(|| pane_cwd.map(Path::to_path_buf));
        record.last = Some(last);
    }
    match note {
        Note::Fill(_) if record.command.is_some() => {}
        Note::Fill(captured) | Note::Set(captured) => {
            record.command = Some(captured.command);
            record.cwd = captured.cwd;
            record.env = captured.env;
        }
        Note::Clear => {
            record.command = None;
            record.cwd = None;
            record.env.clear();
        }
        Note::Keep => {}
    }
    *record != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panes::herdr::{PaneState, TabInfo};
    use crate::projects::{Kind, RunState, WorkspaceRecord};

    fn captured(command: &str) -> Captured {
        Captured {
            command: command.into(),
            cwd: Some("/src/app".into()),
            env: vec![("MISE_NODE_VERSION".into(), "20".into())],
        }
    }

    fn busy(pid: i32, command: &str) -> Foreground {
        Foreground::Busy {
            pid,
            captured: captured(command),
        }
    }

    /// Pane `pane_id` of workspace `ws` (its herdr id).
    fn pane(ws: &str, pane_id: &str) -> PaneState {
        serde_json::from_value(serde_json::json!({
            "pane_id": pane_id,
            "terminal_id": "t",
            "workspace_id": ws,
            "tab_id": format!("{ws}:t1"),
            "cwd": null,
            "foreground_cwd": null,
            "agent": null,
            "terminal_title": null,
            "terminal_title_stripped": null,
            "scroll": null,
        }))
        .unwrap()
    }

    /// A round of herdr's reports: one tab per workspace, with its panes.
    fn round(workspaces: &[(&str, &[&str])]) -> HashMap<String, TabDetail> {
        workspaces
            .iter()
            .map(|(ws, panes)| {
                let tab_id = format!("{ws}:t1");
                let tab: TabInfo =
                    serde_json::from_value(serde_json::json!({ "tab_id": tab_id })).unwrap();
                let panes = panes.iter().map(|p| pane(ws, p)).collect();
                let detail = TabDetail {
                    tab,
                    index: 0,
                    panes,
                };
                (tab_id, detail)
            })
            .collect()
    }

    fn record(id: &str, herdr_id: Option<&str>, panes: &[(&str, &str)]) -> WorkspaceRecord {
        WorkspaceRecord {
            id: id.into(),
            herdr_id: herdr_id.map(Into::into),
            label: id.into(),
            kind: Kind::Project,
            dir: "/src/app".into(),
            venv: Default::default(),
            tabs: Vec::new(),
            panes: panes
                .iter()
                .map(|(pane_id, command)| PaneRecord {
                    pane_id: (*pane_id).into(),
                    command: Some((*command).into()),
                    ..Default::default()
                })
                .collect(),
            folded: None,
            side: None,
            restart_choices: Vec::new(),
            unopened: false,
            checks_open: false,
        }
    }

    fn project(workspaces: Vec<WorkspaceRecord>) -> Project {
        Project {
            id: "p".into(),
            name: "P".into(),
            session: "gerdr-p".into(),
            created: 0,
            last_used: 0,
            state: RunState::Kept,
            workspaces,
            before_start: String::new(),
            after_stop: String::new(),
            tickets: Vec::new(),
            workflow: Default::default(),
            shared_base: None,
        }
    }

    fn idle(pane_id: &str) -> HashMap<String, Foreground> {
        HashMap::from([(pane_id.into(), Foreground::Idle)])
    }

    fn command<'a>(p: &'a Project, pane_id: &str) -> Option<&'a str> {
        p.workspaces
            .iter()
            .flat_map(|r| &r.panes)
            .find(|r| r.pane_id == pane_id)?
            .command
            .as_deref()
    }

    fn ids(p: &Project) -> Vec<&str> {
        p.workspaces.iter().map(|r| r.id.as_str()).collect()
    }

    fn none() -> HashSet<&'static str> {
        HashSet::new()
    }

    fn secs(start: Instant, s: u64) -> Instant {
        start + Duration::from_secs(s)
    }

    #[test]
    fn an_idle_pane_keeps_its_command_for_a_while() {
        let t0 = Instant::now();
        let mut p = project(vec![record("w1", Some("w1"), &[])]);
        let mut f = Forgetting::default();
        let tabs = round(&[("w1", &["w1:p1"])]);
        let ran = HashMap::from([("w1:p1".into(), busy(7, "npm run dev"))]);
        let kept = f.capture(Some(&mut p), &tabs, ran, &none(), false, t0);
        assert!(kept.changed);
        assert_eq!(command(&p, "w1:p1"), Some("npm run dev"));
        // Idle 9 s, then busy again: kept.
        f.capture(Some(&mut p), &tabs, idle("w1:p1"), &none(), false, t0);
        let kept = f.capture(
            Some(&mut p),
            &tabs,
            idle("w1:p1"),
            &none(),
            false,
            secs(t0, 9),
        );
        assert!(!kept.changed);
        let ran = HashMap::from([("w1:p1".into(), busy(7, "npm run dev"))]);
        f.capture(Some(&mut p), &tabs, ran, &none(), false, secs(t0, 9));
        assert_eq!(command(&p, "w1:p1"), Some("npm run dev"));
        // Idle 10 s: gone.
        let t1 = secs(t0, 20);
        f.capture(Some(&mut p), &tabs, idle("w1:p1"), &none(), false, t1);
        let kept = f.capture(
            Some(&mut p),
            &tabs,
            idle("w1:p1"),
            &none(),
            false,
            secs(t1, 10),
        );
        assert!(kept.changed);
        assert_eq!(command(&p, "w1:p1"), None);
    }

    #[test]
    fn nothing_is_forgotten_while_restoring() {
        let t0 = Instant::now();
        let mut p = project(vec![
            record(
                "w1",
                Some("w1"),
                &[("w1:p1", "npm run dev"), ("w1:p2", "make")],
            ),
            record("w2", Some("w2"), &[("w2:p1", "cargo run")]),
        ]);
        let before = p.clone();
        let mut f = Forgetting::default();
        f.closed("w2".into(), t0);
        let tabs = round(&[("w1", &["w1:p1"])]);
        for s in [0, 10, 60] {
            let kept = f.capture(
                Some(&mut p),
                &tabs,
                idle("w1:p1"),
                &none(),
                true,
                secs(t0, s),
            );
            assert!(!kept.changed);
        }
        assert_eq!(p, before);
        // Once restored, the closed workspace still goes.
        f.capture(
            Some(&mut p),
            &tabs,
            idle("w1:p1"),
            &none(),
            false,
            secs(t0, 60),
        );
        assert_eq!(ids(&p), ["w1"]);
    }

    #[test]
    fn a_closed_workspace_goes_unless_open_in_gerdr() {
        let t0 = Instant::now();
        let mut p = project(vec![
            record("w1", Some("w1"), &[]),
            record("w2", Some("w2"), &[("w2:p1", "cargo run")]),
            record("g3", Some("w3"), &[("w3:p1", "make")]),
        ]);
        let mut f = Forgetting::default();
        f.closed("w2".into(), t0);
        f.closed("w3".into(), t0);
        let tabs = round(&[("w1", &["w1:p1"])]);
        let open = HashSet::from(["w1", "g3"]);
        let kept = f.capture(
            Some(&mut p),
            &tabs,
            HashMap::new(),
            &open,
            false,
            secs(t0, 9),
        );
        assert!(!kept.changed);
        assert_eq!(ids(&p), ["w1", "w2", "g3"]);
        let kept = f.capture(
            Some(&mut p),
            &tabs,
            HashMap::new(),
            &open,
            false,
            secs(t0, 10),
        );
        assert!(kept.changed);
        // Still open in gerdr: kept, without its herdr workspace.
        assert_eq!(ids(&p), ["w1", "g3"]);
        assert_eq!(p.workspaces[1].herdr_id, None);
        assert!(p.workspaces[1].panes.is_empty());
    }

    #[test]
    fn a_workspace_closed_and_back_is_kept() {
        let t0 = Instant::now();
        let mut p = project(vec![record("w2", Some("w2"), &[("w2:p1", "cargo run")])]);
        let before = p.clone();
        let mut f = Forgetting::default();
        f.closed("w2".into(), t0);
        let tabs = round(&[("w2", &["w2:p1"])]);
        let kept = f.capture(
            Some(&mut p),
            &tabs,
            HashMap::new(),
            &none(),
            false,
            secs(t0, 10),
        );
        assert!(!kept.changed);
        assert_eq!(p, before);
        // And it is no longer counted as closed.
        let tabs = round(&[("w9", &["w9:p1"])]);
        f.capture(
            Some(&mut p),
            &tabs,
            HashMap::new(),
            &none(),
            false,
            secs(t0, 60),
        );
        assert_eq!(p, before);
    }

    #[test]
    fn panes_gone_from_a_live_workspace_go_after_a_while() {
        let t0 = Instant::now();
        let mut p = project(vec![record(
            "w1",
            Some("w1"),
            &[("w1:p1", "npm run dev"), ("w1:p2", "make")],
        )]);
        let mut f = Forgetting::default();
        let tabs = round(&[("w1", &["w1:p1"])]);
        let kept = f.capture(Some(&mut p), &tabs, HashMap::new(), &none(), false, t0);
        assert!(!kept.changed);
        f.capture(
            Some(&mut p),
            &tabs,
            HashMap::new(),
            &none(),
            false,
            secs(t0, 9),
        );
        assert_eq!(command(&p, "w1:p2"), Some("make"));
        let kept = f.capture(
            Some(&mut p),
            &tabs,
            HashMap::new(),
            &none(),
            false,
            secs(t0, 10),
        );
        assert!(kept.changed);
        assert_eq!(command(&p, "w1:p2"), None);
        assert_eq!(command(&p, "w1:p1"), Some("npm run dev"));
    }

    #[test]
    fn a_late_workspace_is_replayed_once_it_shows() {
        let t0 = Instant::now();
        let mut p = project(vec![
            record("w1", Some("w1"), &[]),
            record("w2", Some("w2"), &[("w2:p1", "cargo run")]),
        ]);
        let mut f = Forgetting::default();
        let came: WorkspaceInfo =
            serde_json::from_value(serde_json::json!({ "workspace_id": "w1", "label": "w1" }))
                .unwrap();
        f.restored(Some(&p), &[came]);
        let tabs = round(&[("w1", &["w1:p1"])]);
        let kept = f.capture(Some(&mut p), &tabs, HashMap::new(), &none(), true, t0);
        assert_eq!(kept.replay, Vec::<String>::new());
        let tabs = round(&[("w1", &["w1:p1"]), ("w2", &["w2:p1"])]);
        let kept = f.capture(Some(&mut p), &tabs, HashMap::new(), &none(), true, t0);
        assert_eq!(kept.replay, ["w2"]);
        f.replayed("w2");
        let kept = f.capture(Some(&mut p), &tabs, HashMap::new(), &none(), true, t0);
        assert_eq!(kept.replay, Vec::<String>::new());
    }

    #[test]
    fn an_empty_round_changes_nothing() {
        let t0 = Instant::now();
        let mut p = project(vec![record("w1", Some("w1"), &[("w1:p1", "make")])]);
        let before = p.clone();
        let mut f = Forgetting::default();
        f.closed("w1".into(), t0);
        let kept = f.capture(
            Some(&mut p),
            &HashMap::new(),
            idle("w1:p1"),
            &none(),
            false,
            secs(t0, 60),
        );
        assert_eq!(kept, Kept::default());
        assert_eq!(p, before);
    }

    #[test]
    fn a_record_without_a_workspace_goes_after_a_while() {
        let t0 = Instant::now();
        let mut p = project(vec![
            record("g1", None, &[]),
            record("g2", None, &[]),
            record("w3", Some("w3"), &[]),
        ]);
        let mut f = Forgetting::default();
        let open = HashSet::from(["g2"]);
        assert!(!f.keep(Some(&mut p), &open, false, t0));
        assert!(!f.keep(Some(&mut p), &open, true, secs(t0, 10)));
        assert!(!f.keep(Some(&mut p), &open, false, secs(t0, 9)));
        assert_eq!(ids(&p), ["g1", "g2", "w3"]);
        assert!(f.keep(Some(&mut p), &open, false, secs(t0, 10)));
        assert_eq!(ids(&p), ["g2", "w3"]);
    }

    #[test]
    fn a_quit_cursor_record_keeps_its_place_only() {
        let t0 = Instant::now();
        let mut cursor = record("g1", None, &[("w1:p1", "make")]);
        cursor.kind = Kind::Cursor;
        cursor.tabs.push(crate::projects::TabRecord {
            herdr_tab: None,
            layout: crate::panes::layout::SavedNode::Leaf(crate::panes::layout::SavedLeaf::Zed),
            label: None,
            doc: None,
        });
        let mut p = project(vec![cursor]);
        let mut f = Forgetting::default();
        assert!(!f.keep(Some(&mut p), &none(), false, t0));
        assert!(f.keep(Some(&mut p), &none(), false, secs(t0, 10)));
        assert_eq!(ids(&p), ["g1"]);
        assert!(p.workspaces[0].tabs.is_empty());
        assert!(p.workspaces[0].panes.is_empty());
        // Nothing more to lose.
        assert!(!f.keep(Some(&mut p), &none(), false, secs(t0, 20)));
        assert!(!f.keep(Some(&mut p), &none(), false, secs(t0, 30)));
    }

    #[test]
    fn a_record_closed_on_purpose_goes_once_not_open() {
        let t0 = Instant::now();
        let mut p = project(vec![
            record("w1", Some("w1"), &[]),
            record("w2", Some("w2"), &[]),
        ]);
        let mut f = Forgetting::default();
        f.closing("w2".into());
        assert!(f.is_closing("w2"));
        let open = HashSet::from(["w1", "w2"]);
        assert!(!f.keep(Some(&mut p), &open, false, t0));
        assert_eq!(ids(&p), ["w1", "w2"]);
        // Gone from gerdr: forgotten at once, even while restoring.
        assert!(f.keep(Some(&mut p), &HashSet::from(["w1"]), true, t0));
        assert_eq!(ids(&p), ["w1"]);
        assert!(!f.is_closing("w2"));
    }

    #[test]
    fn a_started_server_lets_go_of_what_it_lacks_once_complete() {
        let mut p = project(vec![
            record("w1", Some("w1"), &[]),
            record("g2", Some("w2"), &[]),
            record("g3", None, &[]),
        ]);
        let before = p.clone();
        assert!(!started(&mut p, &["w1"], false));
        assert_eq!(p, before);
        assert!(started(&mut p, &["w1"], true));
        assert_eq!(p.workspaces[0].herdr_id.as_deref(), Some("w1"));
        assert_eq!(p.workspaces[1].herdr_id, None);
        assert_eq!(ids(&p), ["w1", "g2", "g3"]);
        assert!(!started(&mut p, &["w1"], true));
    }

    #[test]
    fn commands_are_kept_until_forgotten() {
        let mut records = Vec::new();
        assert!(!note_pane(&mut records, "w1:p1", (0, 0), Note::Clear, None));
        assert!(!note_pane(&mut records, "w1:p1", (0, 0), Note::Keep, None));
        assert!(records.is_empty());

        let busy = Note::Set(captured("npm run dev"));
        assert!(note_pane(&mut records, "w1:p1", (1, 2), busy.clone(), None));
        assert_eq!(records[0].command.as_deref(), Some("npm run dev"));
        assert_eq!(records[0].cwd, Some("/src/app".into()));
        assert_eq!((records[0].tab, records[0].index), (1, 2));
        assert!(!note_pane(&mut records, "w1:p1", (1, 2), busy, None));

        // Filled only if empty.
        let fill = Note::Fill(captured("gunicorn: master"));
        assert!(!note_pane(
            &mut records,
            "w1:p1",
            (1, 2),
            fill.clone(),
            None
        ));
        assert_eq!(records[0].command.as_deref(), Some("npm run dev"));

        // Idle for a moment: kept, though its place is followed.
        assert!(note_pane(&mut records, "w1:p1", (0, 0), Note::Keep, None));
        assert_eq!(records[0].command.as_deref(), Some("npm run dev"));

        records[0].skip.push("npm run dev".into());
        assert!(note_pane(&mut records, "w1:p1", (0, 0), Note::Clear, None));
        assert_eq!(records[0].command, None);
        assert_eq!(records[0].cwd, None);
        assert!(records[0].env.is_empty());
        assert_eq!(records[0].skip, ["npm run dev"]);
        // The last command stays, for the pane's Restart button.
        let last = records[0].last.as_ref().map(|l| l.command.as_str());
        assert_eq!(last, Some("npm run dev"));

        assert!(note_pane(&mut records, "w1:p1", (0, 0), fill, None));
        assert_eq!(records[0].command.as_deref(), Some("gunicorn: master"));
        let last = records[0].last.as_ref().map(|l| l.command.as_str());
        assert_eq!(last, Some("npm run dev"));
        // Where it ran is kept with it: the pane's folder when not apart.
        let mut set = captured("cargo test");
        set.cwd = None;
        assert!(note_pane(
            &mut records,
            "w1:p1",
            (0, 0),
            Note::Set(set),
            Some(Path::new("/p"))
        ));
        assert_eq!(records[0].last.as_ref().unwrap().cwd, Some("/p".into()));
        assert!(note_pane(
            &mut records,
            "w1:p2",
            (0, 1),
            Note::Fill(captured("x")),
            None
        ));
        assert_eq!(records.len(), 2);
    }

    #[test]
    fn a_command_is_noted_once_per_process() {
        use Foreground::{Busy, Idle, Untracked};
        let busy = |pid, command: &str| {
            Some(Busy {
                pid,
                captured: captured(command),
            })
        };
        // herdr couldn't tell: nothing changes, the leader is kept.
        assert_eq!(leader_note(None, Some(7), true), (Note::Keep, Some(7)));
        // Idle: forgotten only once idle for long.
        assert_eq!(leader_note(Some(Idle), Some(7), false), (Note::Keep, None));
        assert_eq!(leader_note(Some(Idle), Some(7), true), (Note::Clear, None));
        // A new process: noted.
        assert_eq!(
            leader_note(busy(8, "gunicorn app.wsgi"), Some(7), false),
            (Note::Set(captured("gunicorn app.wsgi")), Some(8))
        );
        // The same one again: only if nothing was noted.
        assert_eq!(
            leader_note(busy(8, "gunicorn app.wsgi"), Some(8), false),
            (Note::Fill(captured("gunicorn app.wsgi")), Some(8))
        );
        // It rewrote its command line: what was noted of it stays.
        let rewritten = Some(Untracked {
            pid: 8,
            denied: false,
        });
        assert_eq!(
            leader_note(rewritten.clone(), Some(8), false),
            (Note::Keep, Some(8))
        );
        // Unreadable from the start: whatever was noted stays.
        assert_eq!(
            leader_note(rewritten, Some(7), false),
            (Note::Keep, Some(8))
        );
        // Another program, never run again: what ran before is gone.
        let editor = Some(Untracked {
            pid: 9,
            denied: true,
        });
        assert_eq!(
            leader_note(editor.clone(), Some(8), false),
            (Note::Clear, Some(9))
        );
        assert_eq!(leader_note(editor, Some(9), false), (Note::Keep, Some(9)));
    }
}

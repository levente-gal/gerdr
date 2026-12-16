//! A project's workspaces as the flow daemon sees them, for the web's
//! sidebar: its records, each with the herdr workspace it has open and the
//! agents there (ADR 0027). A desktop keeps its own list.

use std::{collections::BTreeMap, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::{panes::herdr::AgentStatus, projects::WorkspaceRecord};

/// A herdr workspace a session's poll found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeenSpace {
    pub id: String,
    pub label: String,
    /// The folder gerdr opened it for; none for one gerdr didn't open.
    pub dir: Option<PathBuf>,
    /// Whether gerdr opened it.
    pub gerdr: bool,
    /// Its panes, in herdr's order.
    pub panes: Vec<String>,
}

/// A workspace of a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    /// Its record's id, else herdr's for one with no record.
    pub id: String,
    pub label: String,
    pub dir: PathBuf,
    /// Whether herdr has it open.
    pub open: bool,
    pub agents: Vec<SpaceAgent>,
}

/// A coding agent in a workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceAgent {
    pub pane: String,
    pub label: String,
    pub status: AgentStatus,
    /// Its chat's title, as its sidebar card shows it.
    #[serde(default)]
    pub title: Option<String>,
}

/// The workspaces of a project with `records`, with what the poll of its
/// session found (`live`, its workspaces; `agents`, by pane, each with its
/// label, status and title), if it runs. Its records come first, in their order; then the
/// workspaces gerdr opened with no record, except the run consoles'.
pub fn of(
    records: &[WorkspaceRecord],
    live: &[SeenSpace],
    agents: &BTreeMap<String, (String, AgentStatus, Option<String>)>,
) -> Vec<Space> {
    let agents_in = |w: &SeenSpace| -> Vec<SpaceAgent> {
        (w.panes.iter())
            .filter_map(|pane| {
                let (label, status, title) = agents.get(pane)?;
                Some(SpaceAgent {
                    pane: pane.clone(),
                    label: label.clone(),
                    status: *status,
                    title: title.clone(),
                })
            })
            .collect()
    };
    let mut taken = Vec::new();
    let mut all: Vec<Space> = (records.iter())
        .map(|r| {
            let found = (live.iter())
                .find(|w| r.mirrors(&w.id))
                .or_else(|| (live.iter()).find(|w| w.dir.as_ref() == Some(&r.dir)));
            if let Some(w) = found {
                taken.push(w.id.clone());
            }
            Space {
                id: r.id.clone(),
                label: r.label.clone(),
                dir: r.dir.clone(),
                open: found.is_some(),
                agents: found.map(agents_in).unwrap_or_default(),
            }
        })
        .collect();
    let others = (live.iter()).filter(|w| {
        w.gerdr && !taken.contains(&w.id) && w.label != crate::projects::run_commands::WORKSPACE
    });
    all.extend(others.map(|w| Space {
        id: w.id.clone(),
        label: w.label.clone(),
        dir: w.dir.clone().unwrap_or_default(),
        open: true,
        agents: agents_in(w),
    }));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::Kind;

    fn record(id: &str, herdr: Option<&str>, dir: &str) -> WorkspaceRecord {
        WorkspaceRecord {
            id: id.into(),
            herdr_id: herdr.map(Into::into),
            label: id.to_uppercase(),
            kind: Kind::Project,
            dir: dir.into(),
            venv: Default::default(),
            tabs: Vec::new(),
            panes: Vec::new(),
            folded: None,
            side: None,
            restart_choices: Vec::new(),
            unopened: false,
            checks_open: false,
        }
    }

    fn live(id: &str, label: &str, dir: &str, panes: &[&str]) -> SeenSpace {
        SeenSpace {
            id: id.into(),
            label: label.into(),
            dir: Some(dir.into()),
            gerdr: true,
            panes: panes.iter().map(|p| p.to_string()).collect(),
        }
    }

    #[test]
    fn records_find_their_herdr_workspace_by_id_then_by_folder() {
        let records = [record("g1", Some("w1"), "/a"), record("g2", None, "/b"), record("g3", None, "/c")];
        let seen = [live("w1", "x", "/z", &["p1", "p2"]), live("w2", "y", "/b", &["p3"])];
        let agents = BTreeMap::from([
            ("p2".to_string(), ("claude".to_string(), AgentStatus::Blocked, Some("Fix login".to_string()))),
            ("p3".to_string(), ("codex".to_string(), AgentStatus::Working, None)),
        ]);
        let all = of(&records, &seen, &agents);
        let open: Vec<_> = all.iter().map(|s| (s.id.as_str(), s.open)).collect();
        assert_eq!(open, [("g1", true), ("g2", true), ("g3", false)]);
        assert_eq!(all[0].agents, [SpaceAgent { pane: "p2".into(), label: "claude".into(), status: AgentStatus::Blocked, title: Some("Fix login".into()) }]);
        assert_eq!(all[1].agents[0].pane, "p3");
        assert!(all[2].agents.is_empty());
    }

    #[test]
    fn gerdr_workspaces_with_no_record_follow_except_the_run_consoles() {
        let mut stranger = live("w3", "mine", "/s", &[]);
        stranger.gerdr = false;
        let seen = [
            live("w1", "Run", "/r", &[]),
            live("w2", "loose", "/l", &[]),
            stranger,
        ];
        let all = of(&[record("g1", None, "/a")], &seen, &BTreeMap::new());
        let ids: Vec<_> = all.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["g1", "w2"]);
        assert!(all[1].open);
    }
}

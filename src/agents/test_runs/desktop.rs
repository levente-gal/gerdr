//! What a gerdr with a window adds to `test_runs`.

use super::*;
use crate::{Gerdr, Workspace};

impl Gerdr {
    /// Follow the test runs in what herdr just reported (see `step`), and
    /// read how each that just finished went from its pane's text. One
    /// finished in sight is seen.
    pub(crate) fn track_tests(&mut self) {
        let finished = step(&mut self.test_runs, &self.session.tabs, Instant::now());
        for i in finished {
            let run = &self.test_runs[i];
            let Some(herdr) = self.session.herdr.as_mut() else {
                break;
            };
            let text = herdr
                .pane_read(&run.pane_id, "recent", READ_LINES)
                .inspect_err(|err| tracing::debug!("herdr: {err}"));
            if let Ok(text) = text {
                let (state, summary) = verdict(&text, &run.short);
                if let Some(outcome) = self.test_runs[i].outcome.as_mut() {
                    outcome.state = state;
                    outcome.summary = summary;
                }
            }
        }
        let shown: Vec<bool> = self
            .test_runs
            .iter()
            .map(|r| self.test_run_shown(&r.pane_id))
            .collect();
        for (run, shown) in self.test_runs.iter_mut().zip(shown) {
            run.seen |= run.outcome.is_some() && shown;
        }
        self.sync_check_cards();
    }

    /// Whether the user sees herdr pane `pane_id` now.
    fn test_run_shown(&self, pane_id: &str) -> bool {
        self.notices.host_focused
            && self
                .herdr_pane_place(pane_id)
                .is_some_and(|(w, t)| self.is_visible(w, t))
    }

    /// The cards of the test runs in workspace `ws`, by tab; Verify's
    /// checks last, as the config lists them.
    pub(crate) fn test_cards(&self, ws: &Workspace) -> Vec<AgentView> {
        let Some(id) = ws.herdr_id() else {
            return Vec::new();
        };
        let tab_of = |pane_id: &str| {
            ws.tabs
                .iter()
                .position(|t| t.herdr_panes().any(|p| p.pane_id == pane_id))
        };
        let mut runs: Vec<_> = self
            .test_runs
            .iter()
            .filter(|r| r.workspace_id == id)
            .map(|r| (tab_of(&r.pane_id), r))
            .collect();
        runs.sort_by_key(|(tab, r)| match r.check {
            Some(_) => (true, 0),
            None => (false, tab.unwrap_or(usize::MAX)),
        });
        runs.into_iter().map(|(_, r)| r.view()).collect()
    }

    /// The test runs, as notifications see them.
    pub(crate) fn test_watched(&self) -> Vec<agents::Watched> {
        self.test_runs
            .iter()
            .map(|run| {
                let place = self.herdr_pane_place(&run.pane_id);
                let mut body: Vec<&str> = place
                    .map(|(w, _)| self.workspaces[w].name.as_str())
                    .into_iter()
                    .collect();
                body.extend(run.outcome.as_ref().and_then(|o| o.summary.as_deref()));
                agents::Watched {
                    key: agents::AgentKey::Test(run.pane_id.clone()),
                    status: run.status(),
                    label: run.short.clone(),
                    body: body.join(" · "),
                    seen: self.test_run_shown(&run.pane_id),
                    finished: run.finished_word(),
                }
            })
            .collect()
    }

    /// Show the pane of the test run in `pane_id`; a finished run is seen.
    /// Whether it shows.
    pub(crate) fn focus_test_run(&mut self, pane_id: &str) -> bool {
        let shown = match crate::machines::work::split_pane(pane_id) {
            Some(_) => self.show_machine_pane(pane_id),
            None => self.show_herdr_pane(pane_id),
        };
        if !shown {
            return false;
        }
        if let Some(run) = self.test_runs.iter_mut().find(|r| r.pane_id == pane_id) {
            run.seen |= run.outcome.is_some();
        }
        true
    }

    /// Take the card of the test run in `pane_id` off the sidebar. A check's
    /// stays off until it runs again.
    pub(crate) fn dismiss_test(&mut self, pane_id: &str) {
        let check = (self.test_runs.iter()).any(|r| r.pane_id == pane_id && r.check.is_some());
        self.test_runs.retain(|r| r.pane_id != pane_id);
        if !check {
            return;
        }
        let Some(project) = self.project.clone() else {
            return;
        };
        let held: Vec<String> = (self.view.features.all.get(&project).into_iter().flatten())
            .filter(|f| {
                (f.verify.as_ref())
                    .is_some_and(|v| v.checks.iter().any(|c| c.pane.as_deref() == Some(pane_id)))
            })
            .map(|f| f.slug.clone())
            .collect();
        for slug in held {
            let change = crate::features::record_change::RecordChange::CheckCardOff {
                pane: pane_id.to_owned(),
            };
            self.flow_do(&project, &slug, crate::flow::Act::Record { change });
        }
    }

    /// Make the cards say what the shown project's features' Verify checks
    /// are at, those whose terminals are open. They come from the features'
    /// records, so they are there again after a gerdr restart or a project
    /// switch. A check ended before the card was made has been seen.
    pub(crate) fn sync_check_cards(&mut self) {
        let Some(all) = (self.project.as_ref()).and_then(|p| self.view.features.all.get(p)) else {
            return;
        };
        let rows: Vec<(&crate::feature::Feature, _)> = all
            .iter()
            .filter_map(|f| Some((f, f.verify.as_ref()?)))
            .flat_map(|(f, v)| v.checks.iter().map(move |row| (f, row)))
            .collect();
        let panes: Vec<&PaneState> = self.session.tabs.values().flat_map(|d| &d.panes).collect();
        // A check no longer among them takes its card along: its terminal
        // may stay, for the user to look at.
        self.test_runs.retain(|r| {
            r.check.is_none_or(|run| {
                let pane = Some(r.pane_id.as_str());
                rows.iter()
                    .any(|(_, row)| row.pane.as_deref() == pane && row.run == run)
            })
        });
        let mut new = Vec::new();
        for (feature, row) in rows.iter().copied().filter(|(_, row)| !row.card_off) {
            let Some(pane_id) = row.pane.as_deref() else {
                continue;
            };
            let at = self.test_runs.iter().position(|r| r.pane_id == pane_id);
            let current = at.filter(|i| self.test_runs[*i].check == Some(row.run));
            if let Some(i) = current {
                self.test_runs[i].queued = row.queued;
                if self.test_runs[i].outcome.is_none()
                    && let Some(o) = &row.outcome
                {
                    self.test_runs[i].outcome = Some(check_outcome(o));
                }
                continue;
            }
            // Something the user ran since has its own card.
            if at.is_some_and(|i| self.test_runs[i].check.is_none()) {
                continue;
            }
            // One on another machine goes with its feature's workspace here.
            let place = match crate::machines::work::split_pane(pane_id) {
                Some(_) => self
                    .feature_workspace(&feature.project, &feature.slug)
                    .and_then(|w| self.workspaces[w].herdr_id())
                    .map(|id| (id.to_owned(), String::new())),
                None => (panes.iter().find(|p| p.pane_id == pane_id))
                    .map(|pane| (pane.workspace_id.clone(), pane.tab_id.clone())),
            };
            let Some((workspace_id, tab_id)) = place else {
                continue;
            };
            let short = row.command.lines().next().unwrap_or_default().to_owned();
            let run = TestRun {
                pane_id: pane_id.to_owned(),
                workspace_id,
                tab_id,
                pid: row.run as i32,
                command: short.clone(),
                short,
                dir: Some(row.dir.clone()),
                folder: Some(row.place().to_owned()),
                started: Instant::now(),
                outcome: row.outcome.as_ref().map(check_outcome),
                seen: row.outcome.is_some(),
                check: Some(row.run),
                queued: row.queued,
            };
            new.push((at, run));
        }
        for (at, run) in new {
            match at {
                Some(i) => self.test_runs[i] = run,
                None => self.test_runs.push(run),
            }
        }
        // The Checks group lists them as the config does; the user's own
        // runs keep their order, after them.
        let rank = |r: &TestRun| {
            let pane = Some(r.pane_id.as_str());
            (r.check.is_some())
                .then(|| rows.iter().position(|(_, row)| row.pane.as_deref() == pane))
                .flatten()
                .unwrap_or(usize::MAX)
        };
        self.test_runs.sort_by_cached_key(rank);
    }
}

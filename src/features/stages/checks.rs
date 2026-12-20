//! Verify's checks in terminals: a tab of panes in the feature's workspace,
//! each check in its own, all at once but for those of one folder, which take
//! turns (see `feature::verify` for what runs in them, and how it ends). A
//! terminal stays when its check ended, and the
//! next run of the check uses it again while it is at its prompt.
//!
//! The panes go on without gerdr: a run still under way when gerdr starts is
//! waited for again (`adopt_checks`), as what each check leaves is in files.
//!
//! Placed on another machine, a run's terminals are there, and opened from the
//! thread that waits for them (`machine_checks`). They show here only on
//! request (`show_check`), as an agent there does.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::{
    feature::{
        Feature,
        verify::{self, CheckRun, Outcome, Unread},
    },
    flow::engine::Place,
    panes::{herdr::Herdr, layout::Dir},
};

/// What a tab of checks is called.
pub(crate) const TAB_LABEL: &str = "Checks";
/// How many terminals share a tab; more open another. Past this they get too
/// small to follow.
pub(crate) const TAB_PANES: usize = 6;
/// How many times in a row herdr must fail to know a pane before it counts
/// as closed.
const GONE_AFTER: u32 = 3;

/// What a new tab of `n` terminals does to lay them out: for each one after
/// the first, the one it splits off, how, and the share that one keeps. They
/// end up in a grid, of equal sizes.
fn grid(n: usize) -> Vec<(usize, Dir, f64)> {
    let columns = (1..=n).find(|c| c * c >= n).unwrap_or(1);
    let rows = |c: usize| n / columns + usize::from(c < n % columns);
    let mut splits = Vec::with_capacity(n.saturating_sub(1));
    let mut heads = vec![0];
    for c in 1..columns {
        let share = 1.0 / (columns - c + 1) as f64;
        splits.push((heads[c - 1], Dir::Right, share));
        heads.push(c);
    }
    let mut next = columns;
    for (c, head) in heads.iter().enumerate() {
        let mut last = *head;
        for r in 1..rows(c) {
            splits.push((last, Dir::Down, 1.0 / (rows(c) - r + 1) as f64));
            last = next;
            next += 1;
        }
    }
    splits
}

/// herdr, as `verify::watch` needs it, on a connection of its own.
pub(crate) struct HerdrPanes {
    pub(crate) herdr: Herdr,
    pub(crate) missed: HashMap<String, u32>,
    /// The server last didn't answer: told to the log once.
    pub(crate) busy: bool,
    /// It is reached over a link to another machine: no connection only says
    /// that machine is out of reach.
    pub(crate) over_link: bool,
    /// The checks' whole logs are kept with the AI work.
    pub(crate) keep_logs: bool,
}

impl HerdrPanes {
    /// Whether `err`, of a call about a pane, says that pane is gone.
    fn lost(&self, err: &str) -> bool {
        match self.over_link {
            true => Herdr::says_no_pane(err),
            false => self.herdr.pane_lost(err),
        }
    }
}

impl verify::Panes for HerdrPanes {
    fn gone(&mut self, pane: &str) -> bool {
        let Err(err) = self.herdr.process_info(pane) else {
            self.missed.remove(pane);
            self.busy = false;
            return false;
        };
        // A machine under load stalls the server for a minute or more. Its
        // terminals go on, and a check counted as closed gets killed.
        if !self.lost(&err) {
            if !self.busy {
                tracing::warn!("herdr didn't answer about the checks' pane {pane}: {err}");
                self.busy = true;
            }
            return false;
        }
        let missed = self.missed.entry(pane.to_owned()).or_default();
        *missed += 1;
        if *missed < GONE_AFTER {
            return false;
        }
        tracing::warn!("the checks' pane {pane} is gone: {err}");
        true
    }

    fn text(&mut self, pane: &str) -> Result<String, Unread> {
        let read = self
            .herdr
            .pane_read(pane, "recent_unwrapped", verify::READ_LINES);
        read.map_err(|err| match self.lost(&err) {
            true => Unread::Gone(err),
            false => Unread::Busy(err),
        })
    }

    fn interrupt(&mut self, pane: &str) {
        if let Err(err) = self.herdr.send_keys(pane, &["ctrl+c"]) {
            // It's killed after a moment all the same.
            tracing::warn!("stopping the check in pane {pane}: {err}");
        }
    }

    fn keep_log(&mut self, pane: &str) -> Option<String> {
        if !self.keep_logs {
            return None;
        }
        match self.herdr.pane_scrollback(pane) {
            Ok((text, _)) => Some(text),
            Err(err) => {
                // Its last lines are in the record all the same.
                tracing::warn!("reading all the check's pane {pane} kept: {err}");
                None
            }
        }
    }
}

/// Keep what check `i` of Verify run `run` printed, `scrollback` all its
/// terminal kept, in AI work folder `dir`, with how it ended.
pub(crate) fn keep_check_log(dir: &Path, run: &str, i: usize, outcome: &Outcome, scrollback: &str) {
    use crate::ai_work::{Event, Line, observe, write};
    let kept = write::check_log(dir, scrollback, verify::HEAD).and_then(|(log, truncated)| {
        let event = Event::CheckEnded {
            run: run.to_owned(),
            key: observe::check_key(&outcome.repo, &outcome.command),
            i,
            outcome: serde_json::to_value(outcome).unwrap_or_default(),
            log: Some(log),
            truncated,
        };
        write::append(dir, &Line::now(event))
    });
    // Each check's own: another kept doesn't clear it.
    let at = format!(
        "{}#{}",
        dir.display(),
        observe::check_key(&outcome.repo, &outcome.command)
    );
    match kept {
        Ok(()) => crate::problems::clear_at("ai-work", &at),
        Err(err) => crate::problems::report_at(
            "ai-work",
            &at,
            format!("Couldn't keep the log of {}: {err}", outcome.command),
        ),
    }
}

/// The outcome of a check that couldn't even start, because `why`.
pub(crate) fn not_started(row: &CheckRun, why: String) -> Outcome {
    Outcome {
        repo: row.repo.clone(),
        command: row.command.clone(),
        error: Some(why),
        interrupted: true,
        ..Outcome::default()
    }
}

/// Whether check `row` passed.
pub(crate) fn check_passed(row: &CheckRun) -> bool {
    row.outcome.as_ref().is_some_and(Outcome::passed)
}

/// Whether `feature`'s Verify run is under way.
pub(crate) fn checks_running(feature: &Feature) -> bool {
    (feature.verify.as_ref()).is_some_and(|v| v.opened && v.finished.is_none())
}

/// Whether a check of `feature`'s Verify run under way runs in herdr pane
/// `pane` and hasn't ended.
pub(crate) fn check_runs_in(feature: &Feature, pane: &str) -> bool {
    checks_running(feature)
        && (feature.verify.iter().flat_map(|v| &v.checks))
            .any(|c| c.outcome.is_none() && c.pane.as_deref() == Some(pane))
}

/// `open_terminal_tabs`, for what fits in one tab.
pub(crate) fn open_terminal_tab(
    herdr: &mut dyn crate::flow::engine::Herdr,
    at: &Place,
    dirs: &[PathBuf],
    display: &crate::flow::Display,
) -> Vec<String> {
    let mut opened: Vec<String> = Vec::with_capacity(dirs.len());
    let splits = std::iter::once(None).chain(grid(dirs.len()).into_iter().map(Some));
    for (split, dir) in splits.zip(dirs) {
        let beside =
            split.map(|(from, way, share): (usize, Dir, f64)| (opened[from].clone(), way, share));
        let beside = beside
            .as_ref()
            .map(|(pane, way, share)| (pane.as_str(), *way, *share));
        match herdr.pane(at, beside, dir, display) {
            Ok(pane) => opened.push(pane),
            Err(err) => {
                tracing::warn!("herdr didn't open a terminal for {}: {err}", at.tab);
                break;
            }
        }
    }
    opened
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::net::UnixListener;
    use std::io::{BufRead, BufReader, Write};

    use super::*;
    use crate::panes::prepare::Prep;

    /// A herdr that only notes where each new pane went.
    #[derive(Default)]
    struct Splits(Vec<Option<(String, Dir, f64)>>);

    impl crate::flow::engine::Herdr for Splits {
        fn open(
            &mut self,
            _: &Place,
            _: &Path,
            _: &str,
            _: &crate::flow::Display,
        ) -> Result<String, String> {
            Err("not here".into())
        }
        fn seen(&mut self, _: &str) -> Result<Option<crate::flow::engine::Seen>, String> {
            Ok(None)
        }
        fn close(&mut self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn runs(&mut self, _: &str, _: &str) -> Result<bool, String> {
            Ok(false)
        }
        fn pane(
            &mut self,
            _: &Place,
            beside: Option<(&str, Dir, f64)>,
            _: &Path,
            _: &crate::flow::Display,
        ) -> Result<String, String> {
            self.0.push(beside.map(|(p, d, s)| (p.to_owned(), d, s)));
            Ok(format!("p{}", self.0.len()))
        }
        fn tabs(&mut self, _: &Place) -> Result<Vec<(String, Vec<String>)>, String> {
            Ok(Vec::new())
        }
        fn at_prompt(&mut self, _: &str, _: &str) -> bool {
            false
        }
        fn prepare(&mut self, _: &str, _: Vec<Prep>) {}
    }

    #[test]
    fn a_tab_of_four_terminals_opens_them_two_by_two() {
        let mut herdr = Splits::default();
        let at = Place {
            session: "s",
            workspace: None,
            dir: Path::new("/f"),
            title: "F",
            tab: TAB_LABEL,
        };
        let dirs = vec![PathBuf::from("/f"); 4];
        let panes = open_terminal_tab(&mut herdr, &at, &dirs, &Default::default());
        assert_eq!(panes, ["p1", "p2", "p3", "p4"]);
        let split = |p: &str, d| Some((p.to_owned(), d, 0.5));
        assert_eq!(
            herdr.0,
            [
                None,
                split("p1", Dir::Right),
                split("p1", Dir::Down),
                split("p2", Dir::Down)
            ]
        );
    }
    use crate::feature::verify::Panes;

    #[cfg(unix)]
    /// A server that gives each of `replies` to one request. `pane_lost` only
    /// connects, and gets none.
    fn server(name: &str, replies: Vec<&'static str>) -> PathBuf {
        let socket = std::env::temp_dir().join(format!("gerdr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            let mut replies = replies.into_iter();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                if !line.is_empty()
                    && let Some(reply) = replies.next()
                {
                    stream.write_all(reply.as_bytes()).unwrap();
                }
            }
        });
        socket
    }

    fn panes_on(socket: &Path) -> HerdrPanes {
        HerdrPanes {
            herdr: Herdr::on_socket(socket.to_path_buf()),
            missed: HashMap::new(),
            busy: false,
            over_link: false,
            keep_logs: false,
        }
    }

    const NOT_FOUND: &str =
        "{\"error\":{\"code\":\"pane_not_found\",\"message\":\"pane not found\"}}\n";

    #[cfg(unix)]
    #[test]
    fn only_the_servers_word_makes_a_terminal_closed() {
        let socket = server("gone", vec![NOT_FOUND, NOT_FOUND, NOT_FOUND]);
        let mut panes = panes_on(&socket);
        assert!(!panes.gone("p"));
        assert!(!panes.gone("p"));
        assert!(panes.gone("p"));
        let _ = std::fs::remove_file(&socket);
    }

    #[cfg(unix)]
    #[test]
    fn a_server_with_trouble_answering_closes_no_terminal() {
        let not_json = "not json\n";
        let socket = server("stall", vec![not_json; 5]);
        let mut panes = panes_on(&socket);
        assert!((0..5).all(|_| !panes.gone("p")));
        assert!(panes.missed.is_empty());
        let _ = std::fs::remove_file(&socket);
    }

    #[test]
    fn no_server_at_all_closes_its_terminals() {
        let socket = std::env::temp_dir().join(format!("gerdr-none-{}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let mut panes = panes_on(&socket);
        assert!(!panes.gone("p"));
        assert!(!panes.gone("p"));
        assert!(panes.gone("p"));
        assert!(matches!(panes.text("p"), Err(Unread::Gone(_))));
    }

    /// The rows and columns the panes of `grid(n)` end in: it must be
    /// (nearly) square, with equal shares.
    fn shape(n: usize) -> Vec<(usize, Dir, f64)> {
        let splits = grid(n);
        assert_eq!(splits.len(), n - 1);
        for (i, (from, _, _)) in splits.iter().enumerate() {
            assert!(*from <= i, "pane {} splits one not yet there", i + 1);
        }
        splits
    }

    #[test]
    fn the_checks_lay_out_in_a_grid_of_equal_panes() {
        assert_eq!(shape(1), vec![]);
        assert_eq!(shape(2), vec![(0, Dir::Right, 0.5)]);
        assert_eq!(shape(3), vec![(0, Dir::Right, 0.5), (0, Dir::Down, 0.5)]);
        assert_eq!(
            shape(4),
            vec![
                (0, Dir::Right, 0.5),
                (0, Dir::Down, 0.5),
                (1, Dir::Down, 0.5),
            ]
        );
        // Three columns: the first keeps a third, then half of the rest.
        let six = shape(6);
        assert_eq!(six[0], (0, Dir::Right, 1.0 / 3.0));
        assert_eq!(six[1], (1, Dir::Right, 0.5));
        assert_eq!(six[2..].iter().filter(|s| s.1 == Dir::Down).count(), 3);
    }
}

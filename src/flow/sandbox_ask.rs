//! `gerdr sandbox-ask <start|restart> <project> <slug>`: what a stage
//! agent's `sandbox-run start` and `restart` run. It asks the flow daemon
//! for the feature's sandbox and waits until it runs or fails. A plain
//! client: with no daemon it says so, and never starts one.

use std::time::{Duration, Instant};

use super::{Reply, Request, acted, client::Conn};
use crate::{
    feature::Feature,
    features::stages::gerdr_sandbox::{Asked, SandboxAct, StopFor},
};

/// The subcommand, as gerdr's first argument.
pub const COMMAND: &str = "sandbox-ask";

/// How long it waits for the sandbox to run.
const WAIT: Duration = Duration::from_secs(10 * 60);

/// How long the daemon has to answer: a restart stops the sandbox first.
const ASK_TIME: Duration = Duration::from_secs(30);

const NOT_RUNNING: &str = "gerdr's flow isn't running: start gerdr";

/// Run it on gerdr's arguments after the subcommand: the exit code.
pub fn run(args: &[String]) -> i32 {
    let [what, project, slug] = args else {
        eprintln!("usage: gerdr {COMMAND} <start|restart> <project> <slug>");
        return 2;
    };
    let Some(act) = act_of(what) else {
        eprintln!("sandbox-run: {what}: only start or restart");
        return 2;
    };
    let Some(path) = super::socket() else {
        eprintln!("sandbox-run: {NOT_RUNNING}");
        return 1;
    };
    // Heard from before asking: no change of it is missed.
    let watched = Conn::hello_at(&path).and_then(|(mut watch, _)| {
        let subscribe = Request::Subscribe {
            projects: vec![project.clone()],
        };
        watch.call(&subscribe, ASK_TIME)?;
        let (ask, _) = Conn::hello_at(&path)?;
        Ok((watch, ask))
    });
    let Ok((watch, mut ask)) = watched else {
        eprintln!("sandbox-run: {NOT_RUNNING}");
        return 1;
    };
    let answer = match ask.call(&request(project, slug, act), ASK_TIME) {
        Ok(reply) => super::outcome::Outcome::of(Ok(reply))
            .value()
            .and_then(|value| match acted::read::<acted::AgentSandboxRun>(value) {
                Ok(Some(asked)) => asked,
                Ok(None) => Err("gerdr answered nothing".to_owned()),
                Err(err) => Err(format!("gerdr answered what this one doesn't read: {err}")),
            }),
        Err(_) => Err(NOT_RUNNING.to_owned()),
    };
    match answer {
        Ok(Asked::Running) => {
            println!("The sandbox of {slug} is running already.");
            0
        }
        Ok(Asked::Started { since }) => wait(watch, project, slug, since),
        Err(why) => {
            eprintln!("sandbox-run: {why}");
            1
        }
    }
}

fn act_of(what: &str) -> Option<SandboxAct> {
    match what {
        "start" => Some(SandboxAct::Start),
        "restart" => Some(SandboxAct::Stop {
            what: StopFor::Restart,
        }),
        _ => None,
    }
}

fn request(project: &str, slug: &str, run: SandboxAct) -> Request {
    Request::Command {
        project: project.to_owned(),
        slug: slug.to_owned(),
        act: acted::AgentSandboxRun { run }.into(),
    }
}

/// Wait on `watch`'s changes of feature `slug` for the run started at
/// `since` or later to end: the exit code.
fn wait(mut watch: Conn, project: &str, slug: &str, since: u64) -> i32 {
    println!("Starting the sandbox of {slug}\u{2026}");
    let end = Instant::now() + WAIT;
    let mut setup = SetupWait::default();
    loop {
        let now = Instant::now();
        if setup.left.is_some_and(|at| now >= at + SETTLE) {
            eprintln!(
                "sandbox-run: it waited for the setup of {slug} and was stopped, or couldn't start: its page in gerdr says more"
            );
            return 1;
        }
        let mut left = end.saturating_duration_since(now);
        if left.is_zero() {
            eprintln!(
                "sandbox-run: still starting after 10 minutes: run sandbox-run start to wait on"
            );
            return 2;
        }
        if setup.left.is_some() {
            left = left.min(SETTLE);
        }
        let held = match watch.next(left) {
            Ok(Reply::Changed { held }) => held,
            Ok(Reply::Gone {
                project: p,
                slug: s,
            }) if (p.as_str(), s.as_str()) == (project, slug) => {
                eprintln!("sandbox-run: the feature is no longer written on this machine");
                return 1;
            }
            Ok(_) => continue,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => {
                eprintln!("sandbox-run: gerdr's flow stopped");
                return 1;
            }
        };
        let f = &held.feature;
        if (f.project.as_str(), f.slug.as_str()) != (project, slug) {
            continue;
        }
        if let Some(said) = setup.said(f, since, Instant::now()) {
            println!("{said}");
        }
        match ended(f, since) {
            None => continue,
            Some(Ok(said)) => {
                println!("{said}");
                return 0;
            }
            Some(Err(said)) => {
                eprintln!("{said}");
                return 1;
            }
        }
    }
}

/// How long a sandbox whose wait for the setup is over has to be starting.
const SETTLE: Duration = Duration::from_secs(5);

/// The wait of a sandbox for the feature's setup, as the agent hears of it.
#[derive(Default)]
struct SetupWait {
    waits: bool,
    /// When it no longer waited, while its start isn't seen yet.
    left: Option<Instant>,
}

impl SetupWait {
    /// What `feature`, as it is at `now`, adds for the agent to read, asked at
    /// `since`.
    fn said(&mut self, feature: &Feature, since: u64, now: Instant) -> Option<String> {
        if (feature.sandbox.as_ref()).is_some_and(|run| run.started >= since) {
            self.left = None;
        }
        let was = std::mem::replace(&mut self.waits, feature.setup_waits.sandbox);
        let slug = &feature.slug;
        match (was, self.waits) {
            (false, true) => {
                self.left = None;
                Some(format!("Waiting for the setup of {slug} first\u{2026}"))
            }
            (true, false) => {
                let started = (feature.sandbox.as_ref()).is_some_and(|run| run.started >= since);
                self.left = (!started).then_some(now);
                let why = feature.setup.as_ref().filter(|s| s.finished.is_some());
                let why = why.and_then(|s| s.failed.as_deref())?;
                Some(format!("The setup of {slug} failed: {why}"))
            }
            _ => None,
        }
    }
}

/// How `feature`'s sandbox run started at `since` or later ended, as said
/// to the agent: `None` while it hasn't.
fn ended(feature: &Feature, since: u64) -> Option<Result<String, String>> {
    let run = feature.sandbox.as_ref()?;
    if run.started < since || run.finished.is_none() {
        return None;
    }
    let slug = &feature.slug;
    let Some(why) = &run.failed else {
        return Some(Ok(format!(
            "The sandbox of {slug} is running: sandbox-run --help says how to reach it."
        )));
    };
    let mut said = format!("sandbox-run: the sandbox of {slug} failed to start: {why}");
    if let Some(step) = &run.failed_step {
        said.push_str(&format!("\nPrepare step: {}", step.shown));
        for line in &step.excerpt {
            said.push_str(&format!("\n  {line}"));
        }
        said.push_str(&format!("\nIts whole output: {}", step.log.display()));
    }
    Some(Err(said))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::sandbox_run::{FailedStep, SandboxRun};

    #[test]
    fn asks_as_an_agent() {
        let line = serde_json::to_string(&request("p", "f", act_of("restart").unwrap())).unwrap();
        assert_eq!(
            line,
            r#"{"command":{"project":"p","slug":"f","act":{"sandbox_run":{"run":{"stop":{"what":"restart"}},"by_agent":true}}}}"#
        );
        assert!(act_of("stop").is_none());
    }

    #[test]
    fn a_desktops_ask_has_no_agent_field() {
        let act = super::super::Act::SandboxRun {
            run: SandboxAct::Start,
            by_agent: false,
        };
        assert_eq!(
            serde_json::to_string(&act).unwrap(),
            r#"{"sandbox_run":{"run":"start"}}"#
        );
    }

    #[test]
    fn a_wait_for_the_setup_is_told_and_does_not_hang() {
        let mut f = Feature {
            slug: "f".into(),
            ..Feature::default()
        };
        let now = Instant::now();
        let mut setup = SetupWait::default();
        assert_eq!(setup.said(&f, 10, now), None);
        f.setup_waits.sandbox = true;
        let said = setup.said(&f, 10, now).unwrap();
        assert_eq!(said, "Waiting for the setup of f first\u{2026}");
        assert_eq!(setup.said(&f, 10, now), None, "once");
        // The setup failed; its start comes a moment later.
        f.setup_waits.sandbox = false;
        f.setup = Some(crate::feature::setup::SetupRun {
            finished: Some(11),
            failed: Some("api: x".into()),
            ..Default::default()
        });
        let said = setup.said(&f, 10, now).unwrap();
        assert_eq!(said, "The setup of f failed: api: x");
        assert_eq!(setup.left, Some(now), "or it was stopped");
        f.sandbox = Some(SandboxRun {
            started: 12,
            ..SandboxRun::default()
        });
        assert_eq!(setup.said(&f, 10, now), None);
        assert_eq!(setup.left, None);
    }

    #[test]
    fn waits_for_the_run_it_asked_for() {
        let mut f = Feature {
            slug: "f".into(),
            ..Feature::default()
        };
        assert!(ended(&f, 100).is_none());
        // An older run, or one still starting, is waited past.
        f.sandbox = Some(SandboxRun {
            started: 99,
            finished: Some(99),
            ..SandboxRun::default()
        });
        assert!(ended(&f, 100).is_none());
        f.sandbox = Some(SandboxRun {
            started: 100,
            ..SandboxRun::default()
        });
        assert!(ended(&f, 100).is_none());
        f.sandbox.as_mut().unwrap().finished = Some(101);
        assert!(matches!(ended(&f, 100), Some(Ok(_))));
        let run = f.sandbox.as_mut().unwrap();
        run.failed = Some("npm ci failed".into());
        run.failed_step = Some(Box::new(FailedStep {
            shown: "npm ci".into(),
            line: String::new(),
            dir: "/w".into(),
            excerpt: vec!["ENOENT package.json".into()],
            log: "/w/log".into(),
        }));
        let Some(Err(said)) = ended(&f, 100) else {
            panic!("not failed");
        };
        assert!(
            said.contains("npm ci failed") && said.contains("  ENOENT package.json"),
            "{said}"
        );
    }
}

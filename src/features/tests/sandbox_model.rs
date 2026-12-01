//! Tests of what starting and stopping a sandbox decide
//! (`stages/sandbox_model.rs`).

use super::*;
use crate::feature::sandbox_run::{Elsewhere, SandboxRun};
use crate::features::stages::{
    gerdr_sandbox::StopFor,
    sandbox_model::{StartRefusal, sandbox_start_refusal},
};

/// A sandbox running on worker `w1`, with a pane and copied data.
fn running() -> SandboxRun {
    SandboxRun {
        machine: Some("w1".into()),
        started: 5,
        panes: vec!["p1".into()],
        copied: vec!["db".into()],
        elsewhere: Some(Elsewhere {
            asked: true,
            alive: true,
            ports: Vec::new(),
        }),
        ..SandboxRun::default()
    }
}

#[test]
fn a_reset_keeps_its_machine_and_loses_its_data() {
    let mut f = feature("f", vec![repo("api", true)], 0);
    f.sandbox = Some(running());
    f.sandbox_stopped(StopFor::Reset);
    let run = f.sandbox.unwrap();
    assert_eq!(run.machine.as_deref(), Some("w1"));
    assert!(run.stopped && run.copied.is_empty() && run.panes.is_empty());

    let mut f = feature("f", vec![repo("api", true)], 0);
    f.sandbox = Some(running());
    f.sandbox_stopped(StopFor::Remove);
    assert!(f.sandbox.is_none());
}

#[test]
fn a_stop_keeps_the_data_and_drops_the_panes() {
    let mut f = feature("f", vec![repo("api", true)], 0);
    f.sandbox = Some(running());
    f.sandbox_stopped(StopFor::Stop);
    let run = f.sandbox.unwrap();
    assert!(run.stopped && run.panes.is_empty());
    assert_eq!(run.copied, ["db".to_owned()]);
    assert_eq!((run.machine.as_deref(), run.started), (Some("w1"), 5));
}

#[test]
fn a_running_sandbox_refuses_to_start() {
    let mut f = feature("f", vec![repo("api", true)], 0);
    f.sandbox = Some(running());
    // Being stopped is said first, then running, then no commands.
    assert_eq!(
        sandbox_start_refusal(&f, true, false),
        Some(StartRefusal::Busy)
    );
    assert_eq!(
        sandbox_start_refusal(&f, false, false),
        Some(StartRefusal::Running)
    );
    f.sandbox_stopped(StopFor::Stop);
    assert_eq!(
        sandbox_start_refusal(&f, false, false),
        Some(StartRefusal::NoCommands)
    );
    assert_eq!(sandbox_start_refusal(&f, false, true), None);
}

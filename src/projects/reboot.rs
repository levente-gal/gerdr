//! What a pane runs when its terminal comes back after a reboot (a herdr
//! server restart): one source of commands per workspace (ADR 0028).
//!
//! A workspace in the shared file starts only its shared commands, the
//! file's lines as written. Any other workspace runs again what ran at
//! shutdown, as captured. A pane's own Restart button is apart from this:
//! it reruns the pane's last command (`PaneRecord::last`).

use std::path::Path;

use super::{
    PaneRecord, WorkspaceRecord,
    shared::{self, Shared},
    shared_sync::item_key,
};

/// Whether a leaf of the shared file is a command: not Zed, a bare shell
/// or a page.
pub fn is_command(leaf: &str) -> bool {
    !(leaf == shared::ZED
        || leaf == shared::SHELL
        || leaf.starts_with("https://")
        || leaf.starts_with("http://"))
}

/// The shared commands of workspace `r`, of a project whose home is
/// `home`: the command leaves of its tabs in `file`. `None` when `r`
/// isn't in the file.
pub fn shared_commands(file: &Shared, r: &WorkspaceRecord, home: &Path) -> Option<Vec<String>> {
    let key = item_key(r, home)?;
    let ws = (file.workspaces.iter())
        .find(|ws| super::shared_sync::workspace_key(&ws.dir, ws.kind) == key)?;
    let leaves = ws.tabs.iter().flat_map(|t| t.rows.iter().flatten());
    Some(leaves.filter(|l| is_command(l)).cloned().collect())
}

/// Programs that take the whole screen: an editor or a pager isn't a last
/// command to run again.
const FULL_SCREEN: &[&str] = &[
    "vi",
    "vim",
    "nvim",
    "nano",
    "emacs",
    "hx",
    "helix",
    "micro",
    "kak",
    "htop",
    "btop",
    "top",
    "k9s",
    "lazydocker",
    "lazygit",
    "tig",
    "less",
    "more",
    "man",
    "most",
];

/// Whether `command` counts as a pane's last command (`PaneRecord::last`):
/// not a full-screen program.
pub fn is_last_command(command: &str) -> bool {
    super::command_program(command).is_none_or(|p| !FULL_SCREEN.contains(&p.as_str()))
}

/// What a pane does after a reboot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reboot<'a> {
    /// It runs `command` again: the shared file's line (`shared`), typed
    /// in the workspace's folder, else what was captured, where it ran.
    Runs { command: &'a str, shared: bool },
    /// The user said not to run `command` again (`PaneRecord::skip`).
    Skipped(&'a str),
    /// `command` ran at shutdown in an extra pane of a shared workspace:
    /// it isn't in the file, so it doesn't start.
    Extra(&'a str),
    /// Nothing runs again.
    Nothing,
}

/// What `pane` does after a reboot, its workspace's shared commands
/// being `shared` (`None`: the workspace isn't in the shared file).
pub fn after_reboot<'a>(pane: &'a PaneRecord, shared: Option<&[String]>) -> Reboot<'a> {
    // A sandbox's: outside its namespace it would reach main's database.
    if pane.in_sandbox() {
        return Reboot::Nothing;
    }
    let skipped = |command: &str| pane.skip.iter().any(|s| s == command);
    if let Some(commands) = shared {
        // A pane whose leaf the team took out is an extra pane.
        if let Some(leaf) = (pane.shared.as_deref()).filter(|l| commands.iter().any(|c| c == l)) {
            return match skipped(leaf) {
                true => Reboot::Skipped(leaf),
                false => Reboot::Runs {
                    command: leaf,
                    shared: true,
                },
            };
        }
        return match pane.restart_command() {
            Some(command) => Reboot::Extra(command),
            None => Reboot::Nothing,
        };
    }
    match pane.command.as_deref() {
        Some(command) if super::denied_command(command) => Reboot::Nothing,
        Some(command) if skipped(command) => Reboot::Skipped(command),
        Some(command) => Reboot::Runs {
            command,
            shared: false,
        },
        None => Reboot::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::Kind;
    use std::path::PathBuf;

    fn pane(command: Option<&str>, shared: Option<&str>) -> PaneRecord {
        PaneRecord {
            pane_id: "w1:p1".into(),
            command: command.map(Into::into),
            shared: shared.map(Into::into),
            ..Default::default()
        }
    }

    fn file() -> Shared {
        shared::parse(
            r#"
name = "app"

[[workspace]]
label = "api"
dir = "api"

[[workspace.tab]]
rows = [["zed", "npm run dev"], ["shell", "https://localhost:3000", "npm test"]]
"#,
        )
        .unwrap()
    }

    fn record(dir: &str) -> WorkspaceRecord {
        crate::projects::record(
            "w1".into(),
            "api".into(),
            Kind::Project,
            PathBuf::from("/home/me/app").join(dir),
        )
    }

    #[test]
    fn shared_commands_are_the_command_leaves_of_its_workspace() {
        let home = Path::new("/home/me/app");
        assert_eq!(
            shared_commands(&file(), &record("api"), home),
            Some(vec!["npm run dev".to_owned(), "npm test".to_owned()])
        );
        assert_eq!(shared_commands(&file(), &record("web"), home), None);
    }

    #[test]
    fn a_workspace_not_in_the_file_runs_what_ran() {
        let p = pane(Some("npm run worker"), None);
        assert_eq!(
            after_reboot(&p, None),
            Reboot::Runs {
                command: "npm run worker",
                shared: false
            }
        );
        let mut skipped = p.clone();
        skipped.skip.push("npm run worker".into());
        assert_eq!(
            after_reboot(&skipped, None),
            Reboot::Skipped("npm run worker")
        );
        assert_eq!(
            after_reboot(&pane(Some("git log"), None), None),
            Reboot::Nothing
        );
        assert_eq!(after_reboot(&pane(None, None), None), Reboot::Nothing);
    }

    #[test]
    fn a_linked_pane_runs_the_files_line_whatever_ran() {
        let commands = ["npm run dev".to_owned()];
        // Stopped, or something else ran since: the file's line all the same.
        for command in [None, Some("cargo test"), Some("git status")] {
            let p = pane(command, Some("npm run dev"));
            assert_eq!(
                after_reboot(&p, Some(&commands)),
                Reboot::Runs {
                    command: "npm run dev",
                    shared: true
                },
                "{command:?}"
            );
        }
        let mut skipped = pane(None, Some("npm run dev"));
        skipped.skip.push("npm run dev".into());
        assert_eq!(
            after_reboot(&skipped, Some(&commands)),
            Reboot::Skipped("npm run dev")
        );
    }

    #[test]
    fn an_extra_pane_starts_nothing_and_says_what_ran() {
        let commands = ["npm run dev".to_owned()];
        let extra = pane(Some("npm run worker"), None);
        assert_eq!(
            after_reboot(&extra, Some(&commands)),
            Reboot::Extra("npm run worker")
        );
        assert_eq!(
            after_reboot(&pane(None, None), Some(&commands)),
            Reboot::Nothing
        );
        // Its leaf taken out of the file by the team.
        let gone = pane(Some("npm start"), Some("npm start"));
        assert_eq!(
            after_reboot(&gone, Some(&commands)),
            Reboot::Extra("npm start")
        );
        // A shell leaf isn't a command.
        assert_eq!(
            after_reboot(&pane(None, Some("shell")), Some(&commands)),
            Reboot::Nothing
        );
    }

    #[test]
    fn full_screen_programs_are_no_last_command() {
        assert!(is_last_command("npm test"));
        assert!(is_last_command("cargo test -p app"));
        assert!(!is_last_command("nvim src/main.rs"));
        assert!(!is_last_command("/usr/bin/htop"));
    }

    #[test]
    fn a_sandbox_pane_starts_nothing() {
        let mut p = pane(Some("npm run dev"), Some("npm run dev"));
        p.env
            .push((crate::feature::sandbox_run::SANDBOX_VAR.into(), "x".into()));
        assert_eq!(after_reboot(&p, None), Reboot::Nothing);
        assert_eq!(
            after_reboot(&p, Some(&["npm run dev".to_owned()])),
            Reboot::Nothing
        );
    }
}

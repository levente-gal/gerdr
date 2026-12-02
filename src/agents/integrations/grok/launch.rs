//! Grok's commands and models: its built-ins, its command files on disk,
//! and the models `grok models` lists.

use std::{path::Path, process::Command, time::Duration};

use crate::{
    agents::integrations::{
        common::commands::skills,
        cursor::commands::{cursor_commands, cursor_disk},
    },
    ai_work::locate::Homes,
    chat::commands,
    feature::agents::program,
    features::stages::models::Offer,
    sys::process::output_within,
};

// shortcut: as Grok 2.0.7's docs list them (`~/.grok/docs/user-guide/04-slash-commands.md`);
// refresh them when it changes. `/btw` waits for its side panel to be read.
pub(super) const BUILTINS: &[(&str, &str)] = &[
    ("always-approve", "Skip all permission prompts"),
    ("auto-review", "Approve safe tools by themselves"),
    ("compact", "Summarize the chat to free context"),
    ("context", "Show the context"),
    ("copy", "Copy the last reply"),
    ("effort", "Set the reasoning effort"),
    ("export", "Export the chat"),
    ("fork", "Fork the chat"),
    ("hooks", "Show the hooks"),
    ("model", "Pick the model"),
    ("new", "Start a new chat"),
    ("plan", "Plan first"),
    ("quit", "Quit"),
    ("rename", "Rename the chat"),
    ("resume", "Resume a chat"),
    ("rewind", "Go back to a message"),
    ("settings", "Open the settings"),
    ("skills", "List skills"),
    ("usage", "Show usage"),
    ("view-plan", "Show the plan"),
];

/// Its commands on disk: Cursor's and Claude's, which it reads too, and its
/// own `.grok` ones, the project's and the home's.
pub(super) fn disk_commands(cwd: &Path, homes: &Homes, found: &mut Vec<commands::Command>) {
    cursor_disk(cwd, homes, found);
    for root in [cwd, homes.grok.parent().unwrap_or(Path::new("/"))] {
        cursor_commands(&root.join(".grok/commands"), found);
        skills(&root.join(".grok/skills"), "", found);
    }
}

/// How long `grok models` may take: it asks over the network.
const READ_LIMIT: Duration = Duration::from_secs(30);

/// The models its CLI `base` lists, for this account.
pub(super) fn list_models(base: &str) -> Result<Vec<Offer>, String> {
    let mut cmd = Command::new(program(base));
    cmd.arg("models");
    let out = output_within(cmd, READ_LIMIT)?;
    let offers = parse_models(&String::from_utf8_lossy(&out.stdout));
    if out.status.success() && !offers.is_empty() {
        return Ok(offers);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let why = stderr.lines().map(str::trim).find(|line| !line.is_empty());
    Err(why.unwrap_or("it listed none").to_owned())
}

/// The models in what `grok models` printed: its rows are `- id`, the
/// default's `* id (default)`, under "Available models:".
fn parse_models(text: &str) -> Vec<Offer> {
    let rows = text
        .lines()
        .skip_while(|line| !line.starts_with("Available models"));
    rows.filter_map(|line| {
        let row = line
            .trim()
            .strip_prefix("- ")
            .or(line.trim().strip_prefix("* "))?;
        let id = row.split_whitespace().next()?;
        Some(Offer {
            id: id.to_owned(),
            name: match id {
                "default" => "Auto".to_owned(),
                _ => id.to_owned(),
            },
        })
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groks_list_gives_its_rows_only() {
        let text = "You are logged in with cursor.com.\n\nDefault model: grok-4.7\n\n\
                    Available models:\n  - default\n  * grok-4.7 (default)\n  - claude-opus-5-5\n";
        let ids: Vec<_> = parse_models(text)
            .into_iter()
            .map(|o| (o.id, o.name))
            .collect();
        assert_eq!(
            ids,
            [
                ("default".into(), "Auto".into()),
                ("grok-4.7".into(), "grok-4.7".into()),
                ("claude-opus-5-5".into(), "claude-opus-5-5".into()),
            ]
        );
        assert!(parse_models("- not a model\n").is_empty());
    }
}

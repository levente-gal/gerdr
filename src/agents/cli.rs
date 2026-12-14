//! The agents a workspace can start (see `Gerdr::start_agent`): the known
//! agent CLIs that are installed, as the `[agents]` table of the config
//! file changes them, and the ones it adds.

use std::collections::BTreeMap;

use crate::{agents::icons::AgentIcon, panes::desktop};

/// An agent to start: run by `sh` in the workspace folder in a new tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliAgent {
    /// What the picker calls it ("Claude Code").
    pub name: String,
    /// The command it runs, which a feature stage's agent starts from too.
    pub command: String,
    pub icon: AgentIcon,
}

/// The agents gerdr knows but has no integration of (`crate::agents::integrations`),
/// offered after those: (the `[agents]` key and command, the name).
const OTHERS: &[(&str, &str)] = &[
    ("copilot", "Copilot"),
    ("amp", "Amp"),
    ("qwen", "Qwen Code"),
    ("kimi", "Kimi"),
    ("kiro-cli", "Kiro"),
    ("cline", "Cline"),
    ("mastracode", "Mastra"),
    ("droid", "Droid"),
    ("aider", "Aider"),
    ("goose", "Goose"),
    ("crush", "Crush"),
];

/// The agents gerdr knows, in the order offered: (the `[agents]` key and
/// command, the name).
fn known() -> impl Iterator<Item = (&'static str, &'static str)> {
    let ours = (crate::agents::integrations::ALL.iter())
        .filter_map(|agent| Some((agent.command()?, agent.label())));
    ours.chain(OTHERS.iter().copied())
}

/// The agents installed: the known ones with `config`'s commands for them
/// (an empty one hides it), then the ones `config` adds, by name.
pub fn installed(config: &BTreeMap<String, String>) -> Vec<CliAgent> {
    let replaced: Vec<&str> = (crate::agents::integrations::ALL.iter())
        .filter(|agent| agent.replaced())
        .filter_map(|agent| agent.command())
        .collect();
    offered(config, |program| {
        desktop::installed(program) && !replaced.contains(&program)
    })
}

/// `installed`, with `installed` telling whether a program is.
fn offered(config: &BTreeMap<String, String>, installed: impl Fn(&str) -> bool) -> Vec<CliAgent> {
    let ours = known().filter_map(|(key, name)| {
        let command = config.get(key).map(|c| c.trim()).unwrap_or(key);
        let on_path = program(command).is_some_and(&installed);
        on_path.then(|| agent(key, name.to_owned(), command.to_owned()))
    });
    let added = config
        .iter()
        .filter(|(key, _)| !known().any(|(k, ..)| k == key.as_str()))
        .filter(|(_, command)| program(command).is_some_and(&installed))
        .map(|(key, command)| agent(key, key.clone(), command.trim().to_owned()));
    ours.chain(added).collect()
}

/// Whether the saved `command` runs an agent CLI: one gerdr knows, installed
/// or not, or one `config` starts. npm's OpenCode runs as `opencode.exe`, on
/// Linux too. One started by another name tells itself
/// (`Integration::runs_as`).
pub fn runs_agent(command: &str, config: &BTreeMap<String, String>) -> bool {
    use crate::projects::command_program;
    let Some(program) = command_program(command) else {
        return false;
    };
    let name = program.strip_suffix(".exe").unwrap_or(&program);
    known().any(|(key, ..)| key == name)
        || (crate::agents::integrations::ALL.iter()).any(|agent| agent.runs_as(name, command))
        || config
            .values()
            .any(|c| command_program(c).as_ref() == Some(&program))
}

/// The agent `[agents]` calls `key`, named `name`, run by `command`.
fn agent(key: &str, name: String, command: String) -> CliAgent {
    CliAgent {
        icon: AgentIcon::from_agent(key),
        name,
        command,
    }
}

/// The program `command` runs, as written: past `env`, `exec` and the
/// variables it sets.
fn program(command: &str) -> Option<&str> {
    command
        .split_whitespace()
        .find(|word| !matches!(*word, "exec" | "env") && !word.contains('='))
        .map(|word| word.trim_matches(['\'', '"']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn cursors_other_name_is_told_by_where_it_leads() {
        let dir = std::env::temp_dir().join(format!("gerdr-agent-link-{}", std::process::id()));
        let real = dir.join("cursor-agent/versions/1");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("cursor-agent"), "").unwrap();
        let link = dir.join("agent");
        std::os::unix::fs::symlink(real.join("cursor-agent"), &link).unwrap();
        let config = config(&[]);
        assert!(runs_agent(&format!("{} --trust", link.display()), &config));
        assert!(!runs_agent("./agent --port 8000", &config));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_saved_command_line_tells_agents() {
        let config = config(&[
            ("mine", "bash ./my-agent.sh --fast"),
            ("codex", ""),
            ("wrapped", "env FOO=1 /opt/bot"),
        ]);
        for agent in [
            "claude",
            "claude --resume 062f528e",
            "/home/me/.local/bin/cursor-agent --trust",
            "node /usr/lib/node_modules/.bin/codex",
            "python /venv/bin/aider",
            "bash ./my-agent.sh",
            "/opt/bot --x",
            "/home/me/.opencode/node_modules/opencode-linux-x64/bin/opencode.exe",
            "agent --use-system-ca /home/me/.local/share/cursor-agent/versions/1/index.js",
        ] {
            assert!(runs_agent(agent, &config), "{agent}");
        }
        for service in [
            "./agent --port 8000",
            "bash ./runlocal.sh",
            "bash ./run_celery.sh",
            "python /venv/bin/celery -A app worker",
            "npm run dev",
            "python3",
            "",
        ] {
            assert!(!runs_agent(service, &config), "{service}");
        }
    }

    fn commands(agents: &[CliAgent]) -> Vec<&str> {
        agents.iter().map(|a| a.command.as_str()).collect()
    }

    #[test]
    fn only_the_installed_known_agents_show_in_order() {
        let on_path = |p: &str| ["opencode", "claude", "cursor-agent"].contains(&p);
        let agents = offered(&BTreeMap::new(), on_path);
        assert_eq!(commands(&agents), ["claude", "cursor-agent", "opencode"]);
        assert_eq!(agents[0].name, "Claude Code");
        assert_eq!(agents[0].icon, AgentIcon::Claude);
        assert_eq!(agents[1].icon, AgentIcon::Cursor);
    }

    #[test]
    fn the_config_changes_hides_and_adds_agents() {
        let config = config(&[
            ("claude", " claude --dangerously-skip-permissions "),
            ("opencode", ""),
            ("my-agent", "FOO=1 my-agent --fast"),
            ("missing", "not-installed"),
        ]);
        let on_path = |p: &str| ["claude", "opencode", "my-agent"].contains(&p);
        let agents = offered(&config, on_path);
        assert_eq!(
            commands(&agents),
            [
                "claude --dangerously-skip-permissions",
                "FOO=1 my-agent --fast"
            ]
        );
        assert_eq!(agents[1].name, "my-agent");
        assert_eq!(agents[1].icon, AgentIcon::Generic);
    }

    #[test]
    fn the_program_skips_what_sets_the_environment() {
        assert_eq!(program("env A=1 exec 'claude' -c"), Some("claude"));
        assert_eq!(program("  "), None);
    }
}

//! Cursor's CLI driven over ACP (`cursor-agent acp`) by gerdr's host in its
//! pane, started as `cursor-acp` (docs/adr/0002). Beside `Cursor`, its TUI:
//! the user picks one. Its chats are the host's logs under
//! `~/.local/share/gerdr/acp/cursor-acp/`; its live word comes from the
//! host. Its commands and skills on disk are the CLI's own.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::{
    Integration, ModelSwitch, Parser, PickedFor, Store,
    common::{
        acp::{self, parse::AcpLog},
        find::found,
    },
    cursor::Cursor,
};
use crate::chat::screen::Screen;
use crate::{
    ai_work::{
        AgentKind, Chat,
        locate::{Form, Found, Homes, Span},
    },
    chat::{commands::Command, parse::Reader},
    features::stages::models::Offer,
};

/// Its command, the name gerdr's host is run by.
const COMMAND: &str = "cursor-acp";

pub struct CursorAcp;

impl CursorAcp {
    fn logs(homes: &Homes) -> PathBuf {
        acp::log_dir(&homes.acp, COMMAND)
    }
}

impl Integration for CursorAcp {
    fn kind(&self) -> AgentKind {
        AgentKind::CursorAcp
    }

    fn label(&self) -> &'static str {
        "Cursor (ACP)"
    }

    /// herdr knows it only by what the host reports.
    fn herdr_target(&self) -> Option<&'static str> {
        None
    }

    fn store(&self) -> Option<Store> {
        Some(Store::Lines)
    }

    fn parser(&self) -> Box<dyn Parser> {
        Box::<AcpLog>::default()
    }

    fn find(
        &self,
        homes: &Homes,
        _chat: &Chat,
        id: Option<&str>,
        _claimed: &HashSet<String>,
        _span: Span,
    ) -> Result<Option<Found>, String> {
        let Some(id) = id else { return Ok(None) };
        let path = acp::log_path(&Self::logs(homes), id);
        Ok(path
            .is_file()
            .then(|| found(self.kind(), id, path, Form::Lines)))
    }

    fn transcript_at(&self, path: &str, homes: &Homes) -> Option<PathBuf> {
        let path = PathBuf::from(path);
        (path.starts_with(Self::logs(homes)) && path.is_file()).then_some(path)
    }

    fn transcripts_under(&self, homes: &Homes) -> Vec<PathBuf> {
        vec![Self::logs(homes)]
    }

    fn model_in_chat(&self, reader: &Reader) -> Option<String> {
        reader.model()
    }

    fn modes(&self) -> &'static [&'static str] {
        &["Agent", "Plan", "Ask"]
    }

    fn mode_shown(&self, on: &Screen) -> Option<String> {
        acp::shown(&on.last(8), 0).map(str::to_owned)
    }

    fn model_on_screen<'a>(&self, on: &'a Screen) -> Option<&'a str> {
        acp::shown(&on.last(6), 1)
    }

    /// Its host's status row says it where the agent can (Grok's
    /// `/always-approve`).
    fn auto_approve_on_screen<'a>(&self, on: &'a Screen) -> Option<&'a str> {
        // Only a whole word: a row cut short isn't a state.
        let state = acp::shown(&on.last(6), 3)?.strip_prefix(acp::AUTO)?;
        ["on", "off", "unknown"].contains(&state).then_some(state)
    }

    /// The host takes `/model <id>`.
    fn model_switch(&self) -> ModelSwitch {
        ModelSwitch::Typed
    }

    fn offers(&self, listed: &[Offer]) -> Vec<Offer> {
        listed.to_vec()
    }

    fn models_read(&self) -> bool {
        true
    }

    /// The models its server offered the last session the host held.
    fn list_models(&self, _base: &str) -> Result<Vec<Offer>, String> {
        let homes = Homes::here().ok_or("no home folder")?;
        acp::models(&Self::logs(&homes))
    }

    fn reading_hint(&self, failed: bool) -> &'static str {
        match failed {
            false => "Reading Cursor's models…",
            true => "Couldn't read Cursor's models: type a model's id…",
        }
    }

    fn model_hint(&self, of: PickedFor) -> Option<&'static str> {
        Some(match of {
            PickedFor::Stage => "Model for this stage's next start…",
            PickedFor::Start | PickedFor::Chat => "Model for this chat…",
        })
    }

    /// Those its ACP server last offered in `cwd`, as the host kept them;
    /// before it offered any, Cursor's on disk.
    fn disk_commands(&self, cwd: &Path, homes: &Homes, config: &Path, found: &mut Vec<Command>) {
        let Some(offered) = acp::commands(&acp::log_dir(&homes.acp, COMMAND), cwd) else {
            return Cursor.disk_commands(cwd, homes, config, found);
        };
        found.extend(offered.into_iter().map(|(name, about)| Command {
            name,
            about,
            ..Command::default()
        }));
    }

    fn command(&self) -> Option<&'static str> {
        Some(COMMAND)
    }

    fn acp_server(&self) -> Option<(&'static str, &'static [&'static str])> {
        Some(("cursor-agent", &["acp"]))
    }

    /// Grok, which `cursor-agent` may start now, has no `acp`.
    fn replaced(&self) -> bool {
        super::cursor::launch::switched_to_grok()
    }

    fn takes_model(&self) -> bool {
        true
    }

    /// The host takes `--add-dir` and does nothing with it: ACP has no
    /// such thing, and Cursor reads and writes outside its folder anyway
    /// (tried on 2026.11.22). It is for its first message after `--`.
    fn adds_dirs(&self) -> bool {
        true
    }

    /// The host is told its model again as it resumes.
    fn retells_model(&self) -> bool {
        true
    }

    fn resumes(&self) -> bool {
        true
    }

    /// The host writes a new session's id to the file.
    fn new_chat(&self, _base: &str, id_file: &str) -> Option<String> {
        Some(format!(" --id-file {id_file}"))
    }

    /// The model its log last names.
    fn run_model(&self, homes: &Homes, id: &str) -> Option<String> {
        let log = std::fs::read_to_string(acp::log_path(&Self::logs(homes), id)).ok()?;
        (log.lines().rev())
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find_map(|line| line["model"].as_str().map(str::to_owned))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_chat_is_the_hosts_log_by_id() {
        let home = std::env::temp_dir().join(format!("gerdr-cursor-acp-{}", std::process::id()));
        let homes = Homes::under(&home);
        let logs = CursorAcp::logs(&homes);
        std::fs::create_dir_all(&logs).unwrap();
        let log = acp::log_path(&logs, "s1");
        std::fs::write(&log, "{}\n{\"at\":1,\"model\":\"grok-4.6\"}\n").unwrap();
        let chat = Chat {
            agent: AgentKind::CursorAcp,
            id: Some("s1".into()),
            stage: crate::feature::Stage::Build,
            n: 1,
            started: 0,
            folders: Vec::new(),
            machine: None,
        };
        let got = CursorAcp.find(&homes, &chat, Some("s1"), &HashSet::new(), Span::of(0));
        assert_eq!(got.unwrap().map(|f| f.main), Some(log.clone()));
        assert_eq!(
            CursorAcp.transcript_at(&log.to_string_lossy(), &homes),
            Some(log)
        );
        assert_eq!(CursorAcp.transcript_at("/elsewhere/s1.jsonl", &homes), None);
        assert_eq!(
            CursorAcp.run_model(&homes, "s1").as_deref(),
            Some("grok-4.6")
        );
        assert!(CursorAcp.runs_stages());
        assert_eq!(AgentKind::of("cursor-acp"), AgentKind::CursorAcp);
        assert_eq!(AgentKind::of("cursor"), AgentKind::Cursor);
        std::fs::remove_dir_all(&home).unwrap();
    }
}

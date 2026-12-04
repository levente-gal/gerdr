//! Codex. Its chats are rollouts, JSON lines under
//! `~/.codex/sessions/<y>/<m>/<d>/`, read as they grow. Its hooks tell
//! gerdr live what it does and ask the chat to allow a tool (`live`). Its
//! subagents write rollouts of their own (`subagents.rs`).

mod commands;
mod efforts;
pub(crate) mod find;
mod live;
mod parse;
mod screen;
mod stats;
mod subagents;
mod trust;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::{
    Integration, ModelSwitch, Parser, Store,
    common::{files::SubFiles, install::Changed},
};
use crate::chat::screen::Screen;
use crate::{
    ai_work::{
        AgentKind, Chat,
        context::Context,
        locate::{Found, Homes, Span},
        usage::Message,
    },
    chat::{Source, commands::Command, menu::Menu, parse::Reader},
};

pub struct Codex;

impl Integration for Codex {
    fn kind(&self) -> AgentKind {
        AgentKind::Codex
    }

    fn label(&self) -> &'static str {
        "Codex"
    }

    fn screen_on(&self) -> Option<&'static str> {
        Some(screen::SCREEN_ON)
    }

    fn command(&self) -> Option<&'static str> {
        Some("codex")
    }

    fn adds_dirs(&self) -> bool {
        true
    }

    /// In a folder it doesn't trust, and each feature's folder is new, it
    /// runs read-only and refuses to start on `--add-dir` (0.171: "the
    /// effective permissions do not allow additional writable roots").
    /// `--sandbox workspace-write` is what a trusted folder gets. A command
    /// that picks its own sandbox keeps it. It still asks to trust a
    /// repository it doesn't know: `trust_folder` answers for it.
    fn add_dirs(&self, line: String, dirs: &[PathBuf]) -> String {
        let own = line.split_whitespace().any(|word| {
            matches!(
                word.split('=').next(),
                Some("-s" | "--sandbox" | "--dangerously-bypass-approvals-and-sandbox")
            )
        });
        let line = match own {
            true => line,
            false => format!("{line} --sandbox workspace-write"),
        };
        super::common::launch::add_dirs(line, dirs)
    }

    /// Its answer is kept for the repository's root, and only its
    /// `config.toml` counts: `-c projects…` doesn't (probed, 0.171).
    fn trust_folder(
        &self,
        line: &str,
        cwd: &Path,
        homes: &Homes,
    ) -> Result<Option<Changed>, String> {
        match line.split_whitespace().any(|word| word == "--add-dir") {
            true => trust::trust(&homes.codex, cwd),
            false => Ok(None),
        }
    }

    fn hook_command(&self) -> Option<&'static str> {
        Some(live::HOOK_COMMAND)
    }

    fn run_hook(&self) {
        live::run_hook();
    }

    fn install_live(&self, home: &Path) -> Vec<Result<Option<Changed>, String>> {
        live::install(home)
    }

    fn store(&self) -> Option<Store> {
        Some(Store::Lines)
    }

    fn parser(&self) -> Box<dyn Parser> {
        Box::<parse::Codex>::default()
    }

    fn subagents(
        &self,
        chat: &Source,
        reader: &mut Reader,
        files: &mut SubFiles,
        chunk: u64,
    ) -> std::io::Result<()> {
        subagents::read(chat, reader, files, chunk)
    }

    fn guesses(&self) -> bool {
        true
    }

    fn backfill_by_time(&self) -> bool {
        true
    }

    fn find(
        &self,
        homes: &Homes,
        chat: &Chat,
        id: Option<&str>,
        claimed: &HashSet<String>,
        span: Span,
    ) -> Result<Option<Found>, String> {
        Ok(match id {
            Some(id) => find::codex_by_id(&homes.codex, id),
            None => find::codex_by_time(&homes.codex, chat, claimed, span),
        })
    }

    fn transcript_at(&self, path: &str, homes: &Homes) -> Option<PathBuf> {
        find::codex_rollout(path, &homes.codex)
    }

    fn transcripts_under(&self, homes: &Homes) -> Vec<PathBuf> {
        vec![homes.codex.join("sessions")]
    }

    /// A rollout is `rollout-<yyyy-mm-ddThh-mm-ss>-<id>`.
    fn id_in_path<'a>(&self, stem: &'a str, _path: &'a Path) -> &'a str {
        stem.get("rollout-".len() + 20..).unwrap_or(stem)
    }

    fn remote_script(&self, chat: &Chat, id: Option<&str>) -> Option<String> {
        Some(find::codex_script(chat, id))
    }

    fn remote_guesses(&self) -> bool {
        true
    }

    fn has_context(&self) -> bool {
        true
    }

    fn context_in(&self, tail: &[u8]) -> Option<Context> {
        stats::codex_context(tail)
    }

    fn usage(&self, raw: &[u8]) -> Vec<Message> {
        stats::codex(raw)
    }

    fn modes(&self) -> &'static [&'static str] {
        &["Build", "Plan"]
    }

    fn mode_shown(&self, on: &Screen) -> Option<String> {
        screen::codex_shown(&on.last(8))
    }

    fn model_switch(&self) -> ModelSwitch {
        ModelSwitch::OwnMenu
    }

    fn model_menu(&self, on: &Screen) -> Option<Menu> {
        screen::codex(on.rows())
    }

    fn model_on_screen<'a>(&self, on: &'a Screen) -> Option<&'a str> {
        screen::codex_now(&on.last(6))
    }

    fn effort_switch(&self) -> ModelSwitch {
        ModelSwitch::OwnMenu
    }

    fn effort_line(&self) -> Option<(&'static str, bool)> {
        Some(("/model", true))
    }

    /// Those `model` (none: `model` in its `config.toml`) takes, as its
    /// `models_cache.json` lists them; else most of its models' levels.
    fn efforts(&self, model: Option<&str>) -> Vec<&'static str> {
        match efforts::words(model) {
            Ok(words) => super::effort::levels(words.iter().map(String::as_str)),
            Err(why) => {
                tracing::info!("Codex's efforts: {why}; its usual ones offered");
                vec!["low", "medium", "high", "xhigh", "max"]
            }
        }
    }

    /// Plan mode has an effort of its own: both are set.
    fn effort_args(&self, word: &str) -> Vec<String> {
        let set = |key: &str| ["-c".to_owned(), format!("{key}={word}")];
        [
            set("model_reasoning_effort"),
            set("plan_mode_reasoning_effort"),
        ]
        .concat()
    }

    fn effort_on_screen<'a>(&self, on: &'a Screen) -> Option<&'a str> {
        screen::codex_effort(&on.last(6))
    }

    fn plan_menu(&self) -> Option<(&'static str, &'static str, &'static str)> {
        Some(screen::PLAN_MENU)
    }

    fn builtins(&self) -> &'static [(&'static str, &'static str)] {
        commands::CODEX
    }

    fn disk_commands(&self, cwd: &Path, homes: &Homes, _config: &Path, found: &mut Vec<Command>) {
        let mut dirs = vec![cwd.join(".agents/skills"), homes.codex.join("skills")];
        dirs.extend(
            homes
                .cursor
                .parent()
                .map(|home| home.join(".agents/skills")),
        );
        commands::codex_disk(homes, &dirs, found);
    }
}

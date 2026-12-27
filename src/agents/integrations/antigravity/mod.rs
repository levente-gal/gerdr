//! Google's Antigravity CLI (`agy`). Its chats are transcripts of lines,
//! one per conversation, under `~/.gemini/antigravity-cli/brain/<id>/`;
//! a subagent is a conversation of its own. Its live word comes from hooks
//! in `~/.gemini/config/hooks.json` that run `gerdr agy-hook`.

mod commands;
mod efforts;
pub(crate) mod find;
mod launch;
pub(crate) mod live;
mod parse;
mod screen;
mod stats;
mod subagents;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::{
    Integration, ModelSwitch, Parser, SidePanel, Store,
    common::{
        files::SubFiles,
        install::{self, Changed},
    },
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
    features::stages::models::Offer,
};

pub struct Antigravity;

impl Integration for Antigravity {
    fn kind(&self) -> AgentKind {
        AgentKind::Antigravity
    }

    fn label(&self) -> &'static str {
        "Antigravity"
    }

    fn screen_on(&self) -> Option<&'static str> {
        Some(screen::SCREEN_ON)
    }

    fn command(&self) -> Option<&'static str> {
        Some("agy")
    }

    fn herdr_target(&self) -> Option<&'static str> {
        Some("antigravity-cli")
    }

    fn store(&self) -> Option<Store> {
        Some(Store::Lines)
    }

    fn parser(&self) -> Box<dyn Parser> {
        Box::<parse::Antigravity>::default()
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

    fn find(
        &self,
        homes: &Homes,
        chat: &Chat,
        id: Option<&str>,
        claimed: &HashSet<String>,
        span: Span,
    ) -> Result<Option<Found>, String> {
        Ok(match id {
            Some(id) => find::by_id(&homes.antigravity, id),
            None => find::by_time(&homes.antigravity, chat, claimed, span),
        })
    }

    fn transcript_at(&self, path: &str, homes: &Homes) -> Option<PathBuf> {
        find::transcript_at(path, homes)
    }

    fn transcripts_under(&self, homes: &Homes) -> Vec<PathBuf> {
        vec![homes.antigravity.join("brain")]
    }

    /// A transcript is in `brain/<id>/.system_generated/logs/`.
    fn id_in_path<'a>(&self, stem: &'a str, path: &'a Path) -> &'a str {
        find::id_of(path).unwrap_or(stem)
    }

    fn has_context(&self) -> bool {
        true
    }

    fn context_in(&self, tail: &[u8]) -> Option<Context> {
        stats::context(tail)
    }

    fn usage(&self, raw: &[u8]) -> Vec<Message> {
        stats::usage(raw)
    }

    fn modes(&self) -> &'static [&'static str] {
        &["Auto", "Plan", "Default", "Edits"]
    }

    fn mode_shown(&self, on: &Screen) -> Option<String> {
        screen::mode_shown(&on.last(8))
    }

    fn model_switch(&self) -> ModelSwitch {
        ModelSwitch::OwnMenu
    }

    fn model_menu(&self, on: &Screen) -> Option<Menu> {
        screen::model_menu(on.rows())
    }

    fn model_on_screen<'a>(&self, on: &'a Screen) -> Option<&'a str> {
        screen::model_now(&on.last(6))
    }

    /// `/effort <level>` typed sets it (1.5.23).
    fn effort_switch(&self) -> ModelSwitch {
        ModelSwitch::Typed
    }

    fn efforts(&self, model: Option<&str>) -> Vec<&'static str> {
        efforts::of(model)
    }

    /// It refuses a level its model lacks: `efforts` fits it first.
    fn effort_args(&self, word: &str) -> Vec<String> {
        vec!["--effort".into(), word.into()]
    }

    fn adds_dirs(&self) -> bool {
        true
    }

    fn add_dirs(&self, line: String, dirs: &[PathBuf]) -> String {
        launch::add_dirs(line, dirs)
    }

    /// It refuses a bare prompt, after `--` too (1.6.4).
    fn prompt_flag(&self) -> Option<&'static str> {
        Some("-i")
    }

    fn takes_model(&self) -> bool {
        true
    }

    /// A chat gone back to starts on its default model (1.6.4).
    fn retells_model(&self) -> bool {
        true
    }

    fn resumes(&self) -> bool {
        true
    }

    fn new_chat(&self, base: &str, id_file: &str) -> Option<String> {
        Some(launch::new_chat(base, id_file))
    }

    fn run_model(&self, homes: &Homes, id: &str) -> Option<String> {
        let chat = find::by_id(&homes.antigravity, id)?.main;
        launch::last_model(&std::fs::read(chat).ok()?)
    }

    fn offers(&self, listed: &[Offer]) -> Vec<Offer> {
        listed.to_vec()
    }

    fn models_read(&self) -> bool {
        true
    }

    fn list_models(&self, base: &str) -> Result<Vec<Offer>, String> {
        efforts::list_models(base)
    }

    fn reading_hint(&self, failed: bool) -> &'static str {
        match failed {
            false => "Reading Antigravity's models…",
            true => "Couldn't read Antigravity's models: type a model's id…",
        }
    }

    fn effort_on_screen<'a>(&self, on: &'a Screen) -> Option<&'a str> {
        screen::effort_now(&on.last(6))
    }

    fn side_panel(&self) -> Option<SidePanel> {
        Some(screen::SIDE_PANEL)
    }

    fn builtins(&self) -> &'static [(&'static str, &'static str)] {
        commands::BUILTINS
    }

    fn disk_commands(&self, cwd: &Path, homes: &Homes, _config: &Path, found: &mut Vec<Command>) {
        commands::on_disk(cwd, homes, found);
    }

    fn hook_command(&self) -> Option<&'static str> {
        Some(live::HOOK_COMMAND)
    }

    fn run_hook(&self) {
        live::run_hook();
    }

    fn install_live(&self, home: &Path) -> Vec<Result<Option<Changed>, String>> {
        if !home.join(".gemini/config").is_dir() {
            return Vec::new();
        }
        vec![
            install::hook_command(live::HOOK_COMMAND).and_then(|command| {
                install::install(&home.join(".gemini/config/hooks.json"), |text| {
                    live::merged(text, &command)
                })
            }),
        ]
    }
}

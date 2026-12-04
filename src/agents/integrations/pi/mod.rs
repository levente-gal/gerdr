//! pi (`pi`). Its chats are session files of JSON lines under
//! `~/.pi/agent/sessions/--<folder>--/`, each entry a node of a tree. Its
//! live word comes from gerdr's extension in pi's extensions folder.

mod commands;
mod efforts;
mod find;
mod live;
mod parse;
mod screen;
mod stats;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use super::{Integration, ModelSwitch, Parser, Store};
use crate::chat::screen::Screen;
use crate::{
    agents::integrations::common::install::Changed,
    ai_work::{
        AgentKind, Chat,
        context::Context,
        locate::{Found, Homes, Span},
        usage::Message,
    },
    chat::{commands::Command, menu::Menu, source},
};

pub struct Pi;

impl Integration for Pi {
    fn kind(&self) -> AgentKind {
        AgentKind::Pi
    }

    fn label(&self) -> &'static str {
        "pi"
    }

    fn screen_on(&self) -> Option<&'static str> {
        Some(screen::SCREEN_ON)
    }

    fn command(&self) -> Option<&'static str> {
        Some("pi")
    }

    fn store(&self) -> Option<Store> {
        Some(Store::Lines)
    }

    fn parser(&self) -> Box<dyn Parser> {
        Box::<parse::Pi>::default()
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
            Some(id) => find::by_id(&homes.pi, id),
            None => find::by_time(&homes.pi, chat, claimed, span),
        })
    }

    fn transcript_at(&self, path: &str, homes: &Homes) -> Option<PathBuf> {
        source::transcript(path, std::slice::from_ref(&homes.pi), |_| true)
    }

    fn transcripts_under(&self, homes: &Homes) -> Vec<PathBuf> {
        vec![homes.pi.clone()]
    }

    /// A pi session is `<time>_<id>`.
    fn id_in_path<'a>(&self, stem: &'a str, _path: &'a Path) -> &'a str {
        stem.split_once('_').map_or(stem, |(_, id)| id)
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

    fn model_switch(&self) -> ModelSwitch {
        ModelSwitch::OwnMenu
    }

    fn model_menu(&self, on: &Screen) -> Option<Menu> {
        screen::model_menu(on.rows())
    }

    fn model_on_screen<'a>(&self, on: &'a Screen) -> Option<&'a str> {
        screen::model_now(&on.last(6))
    }

    fn effort_switch(&self) -> ModelSwitch {
        ModelSwitch::OwnMenu
    }

    fn effort_line(&self) -> Option<(&'static str, bool)> {
        Some(("/thinking", false))
    }

    /// The model's levels from pi's models store; `--thinking`'s whole list
    /// when it can't be read (pi fits one its model lacks itself, 1.6.0).
    fn efforts(&self, model: Option<&str>) -> Vec<&'static str> {
        match efforts::words(model) {
            Ok(words) => super::effort::levels(words.iter().map(String::as_str)),
            Err(why) => {
                tracing::info!("pi's efforts: {why}; its usual ones offered");
                vec!["none", "minimal", "low", "medium", "high", "xhigh", "max"]
            }
        }
    }

    fn effort_word(&self, _model: Option<&str>, level: &str) -> String {
        match level {
            "none" => "off".to_owned(),
            level => level.to_owned(),
        }
    }

    fn effort_args(&self, word: &str) -> Vec<String> {
        vec!["--thinking".into(), word.into()]
    }

    fn effort_on_screen<'a>(&self, on: &'a Screen) -> Option<&'a str> {
        screen::effort_now(&on.last(6))
    }

    fn builtins(&self) -> &'static [(&'static str, &'static str)] {
        commands::BUILTINS
    }

    fn disk_commands(&self, cwd: &Path, homes: &Homes, _config: &Path, found: &mut Vec<Command>) {
        commands::on_disk(cwd, homes, found);
    }

    fn install_live(&self, home: &Path) -> Vec<Result<Option<Changed>, String>> {
        live::install(home)
    }
}

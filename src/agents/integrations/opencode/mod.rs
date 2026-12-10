//! OpenCode. Its chats are sessions in its database,
//! `~/.local/share/opencode/opencode.db`, read by what changed. Its live
//! word comes from a plugin in its TUI (`~/.config/opencode/gerdr-live/`)
//! that tells gerdr's socket itself. How full its context is comes from
//! the tokens kept on each answer.

mod commands;
mod db;
mod find;
mod live;
pub(crate) mod parse;
mod screen;
mod stats;

use std::{collections::HashSet, path::Path};

use super::{
    DbChat, Integration, ModelSwitch, Parser, SidePanel, Store,
    common::install::{self, Changed},
};
use crate::chat::screen::Screen;
use crate::{
    ai_work::{
        AgentKind, Chat,
        context::Context,
        locate::{Found, Homes, Span},
    },
    chat::{commands::Command, menu::Menu},
};

pub struct OpenCode;

impl Integration for OpenCode {
    fn kind(&self) -> AgentKind {
        AgentKind::OpenCode
    }

    fn label(&self) -> &'static str {
        "OpenCode"
    }

    fn screen_on(&self) -> Option<&'static str> {
        Some(screen::SCREEN_ON)
    }

    fn command(&self) -> Option<&'static str> {
        Some("opencode")
    }

    fn store(&self) -> Option<Store> {
        Some(Store::Database)
    }

    fn parser(&self) -> Box<dyn Parser> {
        Box::new(parse::OpenCode)
    }

    fn db(&self) -> Option<Box<dyn DbChat>> {
        Some(Box::<db::OpenCodeDb>::default())
    }

    fn guesses(&self) -> bool {
        true
    }

    fn backfill_by_time(&self) -> bool {
        true
    }

    /// By `chat`'s id, or by folder and time.
    fn find(
        &self,
        homes: &Homes,
        chat: &Chat,
        _id: Option<&str>,
        claimed: &HashSet<String>,
        span: Span,
    ) -> Result<Option<Found>, String> {
        find::find(&homes.opencode, chat, claimed, span)
    }

    fn has_context(&self) -> bool {
        true
    }

    fn context(&self, path: &Path, id: &str) -> Option<Context> {
        stats::context(path, id)
    }

    fn modes(&self) -> &'static [&'static str] {
        &["Build", "Plan"]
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

    fn effort_switch(&self) -> ModelSwitch {
        ModelSwitch::OwnMenu
    }

    fn effort_line(&self) -> Option<(&'static str, bool)> {
        Some(("/variants", false))
    }

    // shortcut: the variants its models mostly have (2.3.0); each model has
    // its own, read off its `/variants` menu as one is switched, where a
    // level is fitted to those it shows.
    fn efforts(&self, _model: Option<&str>) -> Vec<&'static str> {
        vec!["none", "low", "medium", "high", "xhigh", "max"]
    }

    /// Its TUI takes no effort as it starts: its `/variants` switches it
    /// before the stage's prompt goes (`stage_effort_switch`).
    fn takes_effort(&self) -> bool {
        true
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

    fn disk_commands(&self, cwd: &Path, _homes: &Homes, config: &Path, found: &mut Vec<Command>) {
        commands::on_disk(cwd, config, found);
    }

    fn install_live(&self, home: &Path) -> Vec<Result<Option<Changed>, String>> {
        let config = home.join(".config/opencode");
        if !config.is_dir() {
            return Vec::new();
        }
        (live::files(&config).into_iter())
            .map(|(path, merge)| install::install(&path, merge))
            .collect()
    }
}

/// What locks OpenCode's light or dark colours to `theme` in a new pane:
/// inline settings it merges over the user's `cli.json`. It can't see the
/// terminal's background in herdr, so it would guess dark. None when the
/// user sets that variable themselves.
pub(crate) fn theme_env(theme: crate::chrome::Theme) -> Option<(&'static str, String)> {
    const VAR: &str = "OPENCODE_CLI_CONFIG_CONTENT";
    (std::env::var_os(VAR).is_none())
        .then(|| (VAR, format!(r#"{{"theme":{{"mode":"{}"}}}}"#, theme.name())))
}

//! Grok (`grok`), the CLI Cursor's update switched `cursor-agent` to. Its
//! chats are `session.sqlite` databases under
//! `~/.grok/agent-host/sessions/<id>/`, holding the blobs Cursor's
//! `store.db` holds, so Cursor's reader reads them (`cursor::db`,
//! `cursor::parse`). Its live word comes from `~/.grok/hooks/gerdr.json`
//! (`live`).

mod find;
mod launch;
mod live;

use std::{collections::HashSet, path::Path};

use super::{DbChat, Integration, ModelSwitch, Parser, Store, common::install::Changed, cursor};
use crate::{
    ai_work::{
        AgentKind, Chat,
        context::Context,
        locate::{self, Found, Homes, Span},
    },
    chat::{commands::Command, parse::Reader},
    features::stages::models::Offer,
};

pub struct Grok;

impl Integration for Grok {
    fn kind(&self) -> AgentKind {
        AgentKind::Grok
    }

    fn label(&self) -> &'static str {
        "Grok"
    }

    fn store(&self) -> Option<Store> {
        Some(Store::Database)
    }

    fn parser(&self) -> Box<dyn Parser> {
        Box::new(cursor::parse::Cursor)
    }

    fn db(&self) -> Option<Box<dyn DbChat>> {
        Some(Box::new(cursor::db::CursorDb::grok()))
    }

    fn guesses(&self) -> bool {
        true
    }

    fn find(
        &self,
        homes: &Homes,
        _chat: &Chat,
        id: Option<&str>,
        _claimed: &HashSet<String>,
        _span: Span,
    ) -> Result<Option<Found>, String> {
        Ok(id.and_then(|id| find::by_id(homes, id)))
    }

    /// One without an id is found by folder and time in a pane only.
    fn find_pane(
        &self,
        homes: &Homes,
        chat: &Chat,
        claimed: &HashSet<String>,
        span: Span,
    ) -> Result<Option<Found>, String> {
        match chat.id {
            None => Ok(find::by_time(homes, chat, claimed, span)),
            Some(_) => locate::find_in(homes, chat, claimed, span),
        }
    }

    fn model_in_chat(&self, _reader: &Reader) -> Option<String> {
        None
    }

    fn model_now(&self, chat: Option<&Path>) -> Option<String> {
        find::turn_model(chat?).map(|(model, _)| model)
    }

    fn effort_in_chat(&self, _reader: &Reader) -> Option<String> {
        None
    }

    fn effort_now(&self, chat: Option<&Path>) -> Option<String> {
        find::turn_model(chat?).and_then(|(_, effort)| effort)
    }

    fn has_context(&self) -> bool {
        true
    }

    fn context(&self, path: &Path, _id: &str) -> Option<Context> {
        find::context(path)
    }

    fn model_switch(&self) -> ModelSwitch {
        ModelSwitch::Typed
    }

    fn offers(&self, listed: &[Offer]) -> Vec<Offer> {
        listed.to_vec()
    }

    fn models_read(&self) -> bool {
        true
    }

    fn effort_switch(&self) -> ModelSwitch {
        ModelSwitch::Typed
    }

    /// Those `model` (none: its `[models] default`) takes, as its
    /// `models_cache.json` lists them; else most of its models' levels.
    fn efforts(&self, model: Option<&str>) -> Vec<&'static str> {
        match launch::effort_words(model) {
            Ok(words) => super::effort::levels(words.iter().map(String::as_str)),
            Err(why) => {
                tracing::info!("Grok's efforts: {why}; its usual ones offered");
                vec!["low", "medium", "high", "xhigh"]
            }
        }
    }

    /// Its own word for `level` on `model`: older GPT models' `extra-high`.
    fn effort_word(&self, model: Option<&str>, level: &str) -> String {
        let words = launch::effort_words(model).unwrap_or_default();
        (words.into_iter())
            .find(|w| super::effort::named(w) == Some(level))
            .unwrap_or_else(|| level.to_owned())
    }

    fn effort_args(&self, word: &str) -> Vec<String> {
        vec!["--effort".into(), word.into()]
    }

    fn builtins(&self) -> &'static [(&'static str, &'static str)] {
        launch::BUILTINS
    }

    fn disk_commands(&self, cwd: &Path, homes: &Homes, _config: &Path, found: &mut Vec<Command>) {
        launch::disk_commands(cwd, homes, found);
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

    /// Its menus' looks (`chat::menu::radio_menu`).
    fn screen_on(&self) -> Option<&'static str> {
        Some("2.0.13")
    }

    fn command(&self) -> Option<&'static str> {
        Some("grok")
    }

    /// Its hooks wait for a folder to be trusted, and each feature's folder
    /// is new to it.
    fn asks_trust(&self) -> bool {
        true
    }

    fn adds_dirs(&self) -> bool {
        true
    }

    /// It refuses `--add-dir` (2.0.7: "a session works only in its cwd"):
    /// it reaches the feature's files through `layout::DOCS_LINK`. It still
    /// takes its first message after `--`.
    fn add_dirs(&self, line: String, _dirs: &[std::path::PathBuf]) -> String {
        line
    }

    fn takes_model(&self) -> bool {
        true
    }

    fn retells_model(&self) -> bool {
        true
    }

    fn resumes(&self) -> bool {
        true
    }

    /// It takes `--session-id <uuid>` as Claude does (checked on 2.0.7).
    fn new_chat(&self, _base: &str, id_file: &str) -> Option<String> {
        Some(super::claude::launch::new_chat(id_file))
    }

    fn run_model(&self, homes: &Homes, id: &str) -> Option<String> {
        let db = find::by_id(homes, id)?.main;
        find::turn_model(&db).map(|(model, _)| model)
    }

    fn list_models(&self, base: &str) -> Result<Vec<Offer>, String> {
        launch::list_models(base)
    }

    fn reading_hint(&self, failed: bool) -> &'static str {
        match failed {
            false => "Reading Grok's models…",
            true => "Couldn't read Grok's models: type a model's id…",
        }
    }
}

/// What sets Grok's theme on every pane of a herdr server gerdr starts:
/// `terminal` draws in the terminal's own colours, which gerdr's theme
/// sets. Grok's own default is a dark theme it can't tell is wrong there.
/// None when the user picked a theme: theirs wins (`GROK_THEME` would
/// override the one in their `config.toml`).
pub(crate) fn theme_env() -> Option<[(&'static str, &'static str); 2]> {
    let set = ["GROK_THEME", "LC_GROK_THEME"]
        .iter()
        .any(|var| std::env::var_os(var).is_some());
    let home = std::env::var_os("GROK_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| crate::home_dir().map(|home| home.join(".grok")));
    let config = home.and_then(|home| std::fs::read_to_string(home.join("config.toml")).ok());
    // shortcut: drop `GROK_TERMINAL_THEME` once the terminal theme leaves Grok's rollout.
    (!set && !config.as_deref().is_some_and(picks_theme))
        .then_some([("GROK_THEME", "terminal"), ("GROK_TERMINAL_THEME", "1")])
}

/// Whether Grok's `config.toml` picks a theme: `[ui] theme`, or its older
/// name `[ui] ui_theme`. A file that doesn't parse picks none.
fn picks_theme(config: &str) -> bool {
    let Ok(table) = config.parse::<toml::Table>() else {
        return false;
    };
    let ui = table.get("ui").and_then(|ui| ui.as_table());
    ui.is_some_and(|ui| ui.contains_key("theme") || ui.contains_key("ui_theme"))
}

#[cfg(test)]
mod tests {
    use super::picks_theme;

    #[test]
    fn a_theme_the_user_set_keeps_gerdrs_off() {
        assert!(!picks_theme(""));
        assert!(!picks_theme("[ui]\npermission_mode = \"always-approve\"\n"));
        assert!(!picks_theme("[ui]\nauto_light_theme = \"grokday\"\n"));
        assert!(picks_theme("[ui]\ntheme = \"tokyonight\"\n"));
        assert!(picks_theme("[ui]\nui_theme = \"grokday\"\n"));
        assert!(!picks_theme("[ui\ntheme = 1"));
    }
}

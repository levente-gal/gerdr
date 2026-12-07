//! gerdr's config file, `$XDG_CONFIG_HOME/gerdr/config.toml` (by default
//! `~/.config/gerdr/config.toml`): the shortcuts (see `keys`) and the apps
//! offered to launch into a split (see `launch`). Without the file, gerdr
//! uses the default keys and offers no apps.
//!
//! ```toml
//! [keys]
//! prefix = "Ctrl+A"
//!
//! [apps]
//! # Run by `sh` in the workspace folder.
//! browser = "firefox http://localhost:3000"
//! files = "nautilus ."
//!
//! [ui]
//! density = "compact"   # or "comfortable", the default
//! theme = "light"       # or "dark" or "system"; else the last choice
//! needs_you = false     # hide the sidebar's "Needs you" list; shown by default
//! motion = "reduced"    # or "off": no blinking dots or pulses; "full", the default
//! footer = false        # hide the footer with the background tasks; shown by default
//! agent_hooks = false   # don't add gerdr's hooks to Claude, Codex, Cursor, OpenCode, pi and Antigravity; added by default
//! zoom = 1.25           # draw everything bigger, panes too; Prefix Alt+= / Alt+- / Alt+0
//! text_size = 19        # gerdr's own text, 12 to 24, 17 by default; Prefix Alt+Shift+= / - / 0
//!
//! [git]
//! # Branch names that are one branch across repositories, in the
//! # repositories panel's branch picker. By default main and master.
//! same_branches = [["main", "master"], ["production", "prod"]]
//! # Branches listed first in its branch lists, in this order, after the
//! # default branch; the rest go newest first. By default main, master,
//! # dev and develop.
//! top_branches = ["main", "dev", "staging"]
//!
//! [agents]
//! # The agent CLIs the AI button of a workspace starts in a new tab: the
//! # known ones on PATH (claude, codex, cursor-agent, opencode…),
//! # each run by its own command unless given another here ("" hides it),
//! # and the ones added here, by name.
//! claude = "claude --dangerously-skip-permissions"
//! my-agent = "my-agent --fast"
//!
//! [machines]
//! # Other machines gerdr reaches over SSH, by name: "Connect a machine" in
//! # the launcher adds them here. gerdr connects with your SSH keys. A
//! # feature stage's page picks the machine it runs on; a project's
//! # file gives its stages one under "machines", and folders under
//! # "machine_folders". A machine with several addresses (the office's and
//! # home's) has them as a list, tried in their order, the one that
//! # answered last first.
//! build-box = "ana@10.0.0.5"
//! ZenBook = ["lga@zenbook-office", "lga@192.168.1.14"]
//!
//! [keep]
//! # Apps that keep running when gerdr quits, as terminals do, by program:
//! # gerdr shows them again when it starts. Needs wprs (wprsd and wprsc) on
//! # PATH. By default Cursor; [] keeps none.
//! apps = ["cursor"]
//!
//! [inbox]
//! # Linear's issues assigned to you show in the inbox's todos with an API
//! # key; LINEAR_API_KEY in the environment wins over this.
//! linear_api_key = "lin_api_…"
//! # Only these teams' issues, by key. By default every team's.
//! linear_teams = ["ENG"]
//!
//! [services]
//! # Output lines of the services (web servers, workers) taken for errors,
//! # as regexes, in place of the default ones (tracebacks, panics, ERROR,
//! # CRITICAL and FATAL, 5xx answers in access logs…).
//! errors = ['Traceback \(most recent call last\)', '\bERROR\b']
//! # More, besides the default ones (or those of `errors`).
//! extra_errors = ['level=error']
//! # Lines never taken for errors, though they match: never shown. To
//! # keep an error in sight but quiet, ignore it in the inbox (Ctrl+I).
//! ignore = ['DeprecationWarning']
//! # Desktop notifications of the errors; on by default ([notifications]
//! # enabled = false turns them off too).
//! notify = false
//! # Tell when a service's command stops by itself; on by default.
//! stopped = false
//!
//! [terminal]
//! # Whether each Alacritty gerdr starts reloads its config file when it
//! # changes, which takes one of the user's inotify instances (128 by
//! # default, and Zed needs them too). With false, new terminals read the
//! # file once and take none; open ones let go of theirs when gerdr
//! # restarts. On by default. The launcher's row turning it on or off
//! # writes this key.
//! live_config_reload = false
//!
//! [fixes]
//! # Tokens in the Build agent's context past which its fix page warns that
//! # a fresh agent may fix better, and a fix round sent to it asks first.
//! # By default 150000.
//! fresh_above = 200000
//! # Tokens under which a fix round sent to a fresh agent asks first whether
//! # the open Build agent should take it, as it knows the code. By default
//! # 50000.
//! same_below = 30000
//!
//! [chat]
//! # Tokens in an agent's context from which its chat's Send compacts the
//! # context first (its Compact and send), and the context words warn. 0
//! # never does. By default 150000.
//! compact_above = 100000
//!
//! [notifications]
//! # Desktop notifications: of agents that need you, finished test runs and
//! # the services' errors. On by default.
//! enabled = false
//! # Seconds gerdr's desktop notifications stay on screen; 0 keeps them
//! # until dismissed, -1 leaves it to the notification daemon. By default 30.
//! timeout = 0
//! # A sound when an agent needs you or finishes, in sight or not: the
//! # system's sound theme, played with pw-play or paplay. On by default.
//! sound = false
//! # Files to play instead (Ogg, WAV or FLAC; ~ is your home folder).
//! sound-blocked = "~/sounds/knock.oga"
//! sound-done = "~/sounds/ding.oga"
//!
//! [skills]
//! # The skills a feature stage's agent is told to work by, by name, where
//! # gerdr's own folder of them holds them (a project's file names its own
//! # under "skills"); [] names none. A stage left out keeps gerdr's: discover
//! # grilling and domain-modeling, plan and ai-review codebase-design,
//! # build tdd and diagnosing-bugs.
//! discover = ["grilling", "domain-modeling"]
//! build = ["tdd"]
//! # The git repository "Install skills" clones into gerdr's folder of
//! # them (~/.local/share/gerdr/skills): a GitHub owner/repo, a URL or a
//! # path. By default mattpocock/skills. Gerdr reads no other skills.
//! source = "mattpocock/skills"
//!
//! [effort]
//! # The effort a new feature's stage starts its agent on while none is
//! # picked on its page: none, minimal, low, medium, high, xhigh, max or
//! # ultra, each agent fitted to its nearest level; "" leaves it to the
//! # agent. By default plan-review and ai-review high,
//! # fix (Build in a fix round) high, every other stage medium.
//! default = "medium"
//! ai-review = "xhigh"
//! fix = "high"
//! ```
//!
//! Each table is read on its own, and a key that can't be read on its
//! own too: a mistake spoils only that key (or, when the file isn't TOML at
//! all, the file), and the defaults stand in for what it spoils. Mistakes
//! go to the problems list (see `problems`) and the log, and gerdr says so
//! with an error toast. gerdr reads the file again when it is saved (see
//! `Gerdr::watch_settings`).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde::{Deserialize, de::DeserializeOwned};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::{
    Gerdr, ZoomStep,
    chrome::{DEFAULT_TEXT, Density, TEXT_MAX, TEXT_MIN, ThemeMode},
    home_dir,
    keys::{Keymap, KeysConfig},
    panes::launch::App,
    projects::services::errors::{DEFAULT_ERRORS, Patterns},
    ui::anim::Motion,
    ui::menu::MenuAction,
    ui::toast::Level,
};

/// The file's tables, as written; each read on its own (see `read`).
#[derive(Default)]
struct Config {
    keys: KeysConfig,
    /// Commands by name.
    apps: BTreeMap<String, String>,
    ui: UiConfig,
    git: GitConfig,
    keep: KeepConfig,
    inbox: InboxConfig,
    /// Agent CLI commands by name (see `cli_agents`).
    agents: BTreeMap<String, String>,
    /// Other machines' SSH addresses by name (see `machines`).
    machines: BTreeMap<String, Addresses>,
    services: ServicesConfig,
    terminal: TerminalConfig,
    fixes: FixesConfig,
    chat: ChatConfig,
    notifications: NotificationsConfig,
    skills: SkillsConfig,
    effort: EffortConfig,
}

/// The `[effort]` table, as written: `default`, `fix`, and each stage's by
/// its kebab-case name.
#[derive(Default, Deserialize)]
#[serde(default)]
struct EffortConfig {
    default: Option<String>,
    fix: Option<String>,
    #[serde(flatten)]
    stages: BTreeMap<crate::feature::Stage, String>,
}

/// The `[skills]` table, as written: `source`, and each stage's names by
/// its kebab-case name.
#[derive(Default, Deserialize)]
#[serde(default)]
struct SkillsConfig {
    source: Option<String>,
    #[serde(flatten)]
    stages: BTreeMap<crate::feature::Stage, Vec<String>>,
}

/// The `[terminal]` table, as written.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TerminalConfig {
    live_config_reload: Option<bool>,
}

/// How the Alacrittys gerdr starts behave, from the `[terminal]` table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSettings {
    /// Whether each reloads its config file when it changes, which takes
    /// one of the user's inotify instances (see `inotify_limit`).
    pub live_config_reload: bool,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            live_config_reload: true,
        }
    }
}

/// The `[terminal]` settings `text` describes. What is wrong with them is
/// `from_text`'s to say.
pub fn terminal_from_text(text: &str) -> TerminalSettings {
    let table = Config::read(text, &mut Vec::new()).terminal;
    TerminalSettings {
        live_config_reload: table
            .live_config_reload
            .unwrap_or(TerminalSettings::default().live_config_reload),
    }
}

/// The `[fixes]` table, as written.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FixesConfig {
    fresh_above: Option<u64>,
    same_below: Option<u64>,
}

/// Which agent the context of the Build agent suggests for fix rounds,
/// from the `[fixes]` table (see `feature::fix_round::agent_hint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixesSettings {
    /// Tokens from which the open agent is better left for a fresh one.
    pub fresh_above: u64,
    /// Tokens under which the open agent is better kept.
    pub same_below: u64,
}

impl Default for FixesSettings {
    fn default() -> Self {
        Self {
            fresh_above: 150_000,
            same_below: 50_000,
        }
    }
}

/// The `[fixes]` settings `text` describes. What is wrong with them is
/// `from_text`'s to say.
pub fn fixes_from_text(text: &str) -> FixesSettings {
    let table = Config::read(text, &mut Vec::new()).fixes;
    let default = FixesSettings::default();
    FixesSettings {
        fresh_above: table.fresh_above.unwrap_or(default.fresh_above),
        same_below: table.same_below.unwrap_or(default.same_below),
    }
}

/// The `[chat]` table, as written.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ChatConfig {
    compact_above: Option<u64>,
}

/// The agent chats' settings, from the `[chat]` table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatSettings {
    /// Tokens in an agent's context from which its chat's Send compacts
    /// first (`chat::view`); 0 never.
    pub compact_above: u64,
}

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            compact_above: 150_000,
        }
    }
}

/// The `[chat]` settings `text` describes. What is wrong with them is
/// `from_text`'s to say.
pub fn chat_from_text(text: &str) -> ChatSettings {
    let table = Config::read(text, &mut Vec::new()).chat;
    ChatSettings {
        compact_above: (table.compact_above).unwrap_or(ChatSettings::default().compact_above),
    }
}

/// `text` with `key` of table `table` set to `value`: the table added at
/// the end when it isn't there, everything else (comments, other keys,
/// their order and spacing) as it was.
pub fn with_bool(text: &str, table: &str, key: &str, value: bool) -> Result<String, String> {
    with_value(text, table, key, Some(toml_edit::value(value)))
}

/// `write_bool` for the `[ui] zoom`, given in percent: written as `1.25`.
pub fn write_zoom(percent: u16) -> Result<(), String> {
    write_with(|text| with_zoom(text, percent))
}

/// `write_bool` for the `[ui] text_size`, in px.
pub fn write_text_size(px: u16) -> Result<(), String> {
    write_with(|text| with_text_size(text, px))
}

/// The config file changed by `edit`, made first when there is none.
fn write_with(edit: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let path = config_file();
    ensure_file(&path).map_err(|err| err.to_string())?;
    let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
    let text = edit(&text)?;
    crate::projects::write_atomic(&path, text.as_bytes()).map_err(|err| err.to_string())
}

/// `text` with `[ui] text_size` set to `px`, as `with_bool` does.
fn with_text_size(text: &str, px: u16) -> Result<String, String> {
    let px = toml_edit::value(i64::from(px));
    with_value(text, "ui", "text_size", Some(px))
}

/// `text` with `[ui] zoom` set to `percent`, as `with_bool` does.
fn with_zoom(text: &str, percent: u16) -> Result<String, String> {
    let zoom = toml_edit::value(f64::from(percent) / 100.0);
    with_value(text, "ui", "zoom", Some(zoom))
}

/// The zoom the screen can take, in percent.
pub const ZOOM_MIN: u16 = 50;
pub const ZOOM_MAX: u16 = 300;
/// How much a zoom key changes it, in percent.
pub const ZOOM_STEP: u16 = 10;

/// A zoom as written (`1.25`) in percent, kept within what can be shown.
fn zoom_percent(zoom: f64) -> u16 {
    (zoom * 100.0)
        .round()
        .clamp(ZOOM_MIN.into(), ZOOM_MAX.into()) as u16
}

/// `with_bool` for any value; no value takes the key out, what else the
/// table holds and its comments left be.
fn with_value(
    text: &str,
    table: &str,
    key: &str,
    value: Option<toml_edit::Item>,
) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|err: toml_edit::TomlError| {
        err.message().to_owned() + &line_of(text, err.span())
    })?;
    match doc.get(table) {
        Some(item) if !item.is_table_like() => return Err(format!("[{table}] isn't a table")),
        Some(_) => {}
        None => {
            // After what the file ends with (the template's comments), not
            // above it, a blank line between.
            let mut new = toml_edit::Table::new();
            let trailing = doc.trailing().as_str().unwrap_or_default().to_owned();
            let gap = if text.trim().is_empty() || trailing.ends_with("\n\n") {
                ""
            } else {
                "\n"
            };
            new.decor_mut().set_prefix(format!("{trailing}{gap}"));
            doc.set_trailing("");
            doc.insert(table, toml_edit::Item::Table(new));
        }
    }
    match value {
        Some(mut value) => {
            // A comment after the old value stays after the new one.
            let old = doc[table].get(key).and_then(toml_edit::Item::as_value);
            if let (Some(new), Some(old)) = (value.as_value_mut(), old) {
                *new.decor_mut() = old.decor().clone();
            }
            doc[table][key] = value;
        }
        None => {
            if let Some(table) = doc[table].as_table_like_mut() {
                table.remove(key);
            }
        }
    }
    Ok(doc.to_string())
}

/// Set `key` of table `table` to `value` in the config file, made from
/// the template first when there is none, keeping the rest of it as it
/// was (see `with_bool`).
pub fn write_bool(table: &str, key: &str, value: bool) -> Result<(), String> {
    let path = config_file();
    ensure_file(&path).map_err(|err| err.to_string())?;
    let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
    let text = with_bool(&text, table, key, value)?;
    crate::projects::write_atomic(&path, text.as_bytes()).map_err(|err| err.to_string())
}

/// A machine's SSH addresses, in the order they are tried: one is written as
/// a string (`"ZenBook" = "me@zenbook"`), several as a list (`"ZenBook" =
/// ["me@zenbook-office", "me@192.168.101.14"]`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Addresses(pub Vec<String>);

impl Addresses {
    pub fn one(address: &str) -> Self {
        Self(vec![address.to_owned()])
    }

    /// The first address: the one tried first, and what one address is.
    pub fn first(&self) -> &str {
        self.0.first().map_or("", String::as_str)
    }

    pub fn contains(&self, address: &str) -> bool {
        self.0.iter().any(|a| a == address)
    }

    /// As the config file has it: a string for one, a list for more.
    fn item(&self) -> toml_edit::Item {
        match self.0.as_slice() {
            [one] => toml_edit::value(one.as_str()),
            many => toml_edit::value(
                many.iter()
                    .map(String::as_str)
                    .collect::<toml_edit::Array>(),
            ),
        }
    }
}

impl std::fmt::Display for Addresses {
    /// The addresses as the user reads them: "a, b".
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.join(", "))
    }
}

impl From<&str> for Addresses {
    fn from(address: &str) -> Self {
        Self::one(address)
    }
}

impl<'de> Deserialize<'de> for Addresses {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Written {
            One(String),
            Many(Vec<String>),
        }
        match Written::deserialize(d)? {
            Written::One(one) => Ok(Self(vec![one])),
            Written::Many(many) if many.is_empty() => {
                Err(serde::de::Error::custom("a machine needs an address"))
            }
            Written::Many(many) => Ok(Self(many)),
        }
    }
}

/// Keep machine `name`'s SSH addresses in `[machines]` of the config file, or
/// take it out, keeping the rest of the file as it was (see `with_bool`).
pub fn write_machine(name: &str, addresses: Option<&Addresses>) -> Result<(), String> {
    let path = config_file();
    ensure_file(&path).map_err(|err| err.to_string())?;
    let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
    let text = with_machine(&text, name, addresses)?;
    crate::projects::write_atomic(&path, text.as_bytes()).map_err(|err| err.to_string())
}

/// `text` with machine `name` at `addresses` in `[machines]`, or taken
/// out: what `write_machine` writes.
fn with_machine(text: &str, name: &str, addresses: Option<&Addresses>) -> Result<String, String> {
    with_value(text, "machines", name, addresses.map(Addresses::item))
}

/// Rename machine `old` to `new` in `[machines]` of the config file: its
/// address, its place among the others and the comments around it stay
/// (see `with_machine_renamed`).
pub fn rename_machine(old: &str, new: &str) -> Result<(), String> {
    let path = config_file();
    let text = std::fs::read_to_string(&path).map_err(|err| err.to_string())?;
    let text = with_machine_renamed(&text, old, new)?;
    crate::projects::write_atomic(&path, text.as_bytes()).map_err(|err| err.to_string())
}

/// `text` with key `old` of `[machines]` called `new`: its value, its place
/// in the table and its comments as they were, the rest of the file too.
pub fn with_machine_renamed(text: &str, old: &str, new: &str) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|err: toml_edit::TomlError| {
        err.message().to_owned() + &line_of(text, err.span())
    })?;
    let Some(table) = doc
        .get_mut("machines")
        .and_then(toml_edit::Item::as_table_like_mut)
    else {
        return Err("the settings have no [machines] table".into());
    };
    if !table.contains_key(old) {
        return Err(format!("the settings have no machine called {old}"));
    }
    if table.contains_key(new) {
        return Err(format!("the settings have a machine called {new} already"));
    }
    // A key can't be renamed where it is: every entry comes out and goes
    // back in order, the one renamed keeping its decor (its comments).
    let names: Vec<String> = table.iter().map(|(name, _)| name.to_owned()).collect();
    let mut entries = Vec::new();
    for name in &names {
        let key = table.key(name).cloned();
        if let (Some(key), Some(item)) = (key, table.remove(name)) {
            entries.push((key, item));
        }
    }
    for (key, item) in entries {
        let key = match key.get() == old {
            true => toml_edit::Key::new(new)
                .with_leaf_decor(key.leaf_decor().clone())
                .with_dotted_decor(key.dotted_decor().clone()),
            false => key,
        };
        table.entry_format(&key).or_insert(item);
    }
    Ok(doc.to_string())
}

/// The `[notifications]` table, as written.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct NotificationsConfig {
    enabled: Option<bool>,
    timeout: Option<i64>,
    sound: Option<bool>,
    #[serde(rename = "sound-blocked")]
    sound_blocked: Option<String>,
    #[serde(rename = "sound-done")]
    sound_done: Option<String>,
}

/// The sounds of agents that need the user or finish, from the
/// `[notifications]` table (see `sound`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sounds {
    pub enabled: bool,
    /// A file to play when one needs input, in place of the theme's.
    pub blocked: Option<PathBuf>,
    /// A file to play when one finishes, in place of the theme's.
    pub done: Option<PathBuf>,
}

impl Default for Sounds {
    fn default() -> Self {
        Self {
            enabled: true,
            blocked: None,
            done: None,
        }
    }
}

/// The sounds `text`'s `[notifications]` table asks for; the rest of the
/// file is `from_text`'s, which tells its mistakes.
/// The skills `text`'s `[skills]` names, each stage's without the names
/// that can't be a skill's folder, which go to `problems`.
pub fn skills_from_text(
    text: &str,
    problems: &mut Vec<String>,
) -> crate::feature::skills::Settings {
    let table = Config::read(text, &mut Vec::new()).skills;
    let mut stages = table.stages;
    for (stage, names) in &mut stages {
        names.retain(|name| {
            let plain = crate::feature::skills::plain(name);
            if !plain {
                problems.push(format!(
                    "[skills] {}: `{name}` isn't a skill's name",
                    stage.label()
                ));
            }
            plain
        });
    }
    let source = (table.source.map(|s| s.trim().to_owned())).filter(|s| !s.is_empty());
    crate::feature::skills::Settings::with(source, stages)
}

/// The efforts `text`'s `[effort]` gives, over the defaults; a word that
/// isn't an effort level (`effort::LEVELS`) goes to `problems`, the
/// default standing for it. Each agent is fitted to its nearest as it
/// starts.
pub fn effort_from_text(
    text: &str,
    problems: &mut Vec<String>,
) -> crate::feature::agents::EffortDefaults {
    let table = Config::read(text, &mut Vec::new()).effort;
    let levels = crate::agents::integrations::effort::LEVELS;
    let mut fine = |key: &str, level: String| {
        let level = level.trim().to_owned();
        let known = level.is_empty() || levels.contains(&level.as_str());
        if !known {
            let all = levels.join(", ");
            problems.push(format!(
                "[effort] {key}: `{level}` isn't one of {all} or \"\""
            ));
        }
        known.then_some(level)
    };
    let mut set = crate::feature::agents::EffortDefaults::default();
    if let Some(level) = table.default.and_then(|l| fine("default", l)) {
        set.other = level;
    }
    if let Some(level) = table.fix.and_then(|l| fine("fix", l)) {
        set.fix = level;
    }
    for (stage, level) in table.stages {
        if let Some(level) = fine(stage.label(), level) {
            set.stages.insert(stage, level);
        }
    }
    set
}

pub fn sounds_from_text(text: &str) -> Sounds {
    let table = Config::read(text, &mut Vec::new()).notifications;
    let home = home_dir().unwrap_or_default();
    let file = |path: Option<String>| {
        path.filter(|p| !p.trim().is_empty())
            .map(|p| match p.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None => PathBuf::from(p),
            })
    };
    Sounds {
        enabled: table.sound.unwrap_or(true),
        blocked: file(table.sound_blocked),
        done: file(table.sound_done),
    }
}

/// How gerdr's desktop notifications show, from the `[notifications]`
/// table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notifications {
    /// Whether gerdr sends any: agents that need the user, finished test
    /// runs, the services' errors (see `notify`).
    pub enabled: bool,
    /// Seconds each stays on screen: 0 until dismissed, below 0 as long as
    /// the notification daemon likes.
    pub timeout: i64,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            enabled: true,
            timeout: 30,
        }
    }
}

impl Notifications {
    /// The timeout as the notification spec has it: milliseconds, 0 for
    /// never, -1 for the daemon's choice.
    pub fn expire_ms(self) -> i32 {
        if self.timeout < 0 {
            -1
        } else {
            i32::try_from(self.timeout.saturating_mul(1000)).unwrap_or(i32::MAX)
        }
    }
}

/// How gerdr's desktop notifications show, as the config file says.
pub fn load_notifications() -> Notifications {
    let text = std::fs::read_to_string(config_file()).unwrap_or_default();
    notifications_from_text(&text)
}

/// The `[notifications]` settings `text` describes; the rest of the file is
/// `from_text`'s, which tells its mistakes.
pub fn notifications_from_text(text: &str) -> Notifications {
    let table = Config::read(text, &mut Vec::new()).notifications;
    let mut settings = Notifications::default();
    if let Some(enabled) = table.enabled {
        settings.enabled = enabled;
    }
    if let Some(timeout) = table.timeout {
        settings.timeout = timeout;
    }
    settings
}

/// The `[services]` table, as written.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ServicesConfig {
    errors: Option<Vec<String>>,
    extra_errors: Option<Vec<String>>,
    ignore: Option<Vec<String>>,
    notify: Option<bool>,
    stopped: Option<bool>,
}

/// How the services' errors are found and told, from the `[services]`
/// table.
#[derive(Clone, Debug)]
pub struct Services {
    /// Which output lines are errors.
    pub patterns: Patterns,
    /// Whether errors get desktop notifications.
    pub notify: bool,
    /// Whether a service's command stopping by itself is told.
    pub stopped: bool,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            patterns: Patterns::default(),
            notify: true,
            stopped: true,
        }
    }
}

/// The `[services]` settings `text` describes, and what's wrong with them
/// (the defaults stand in for patterns that spoil them). The rest of the
/// file is `from_text`'s.
pub fn services_from_text(text: &str) -> (Services, Vec<String>) {
    // What else is wrong with the file is `from_text`'s to say.
    let table = Config::read(text, &mut Vec::new()).services;
    let mut problems = Vec::new();
    let mut services = Services::default();
    if table.errors.is_some() || table.extra_errors.is_some() || table.ignore.is_some() {
        let mut errors: Vec<String> = match table.errors {
            Some(errors) => errors,
            None => DEFAULT_ERRORS.iter().map(|p| (*p).to_owned()).collect(),
        };
        errors.extend(table.extra_errors.unwrap_or_default());
        errors.retain(|p| !p.trim().is_empty());
        let ignore: Vec<String> = table
            .ignore
            .unwrap_or_default()
            .into_iter()
            .filter(|p| !p.trim().is_empty())
            .collect();
        match Patterns::new(&errors, &ignore) {
            Ok(patterns) => services.patterns = patterns,
            Err(err) => problems.push(format!("[services]: {err}")),
        }
    }
    services.notify = table.notify.unwrap_or(true);
    services.stopped = table.stopped.unwrap_or(true);
    (services, problems)
}

/// How a problem of the `[keys]` table starts.
const KEYS_PROBLEM: &str = "[keys] ";

/// The tables the file may have.
const TABLES: [&str; 16] = [
    "keys",
    "apps",
    "ui",
    "git",
    "keep",
    "inbox",
    "agents",
    "machines",
    "services",
    "t3",
    "terminal",
    "fixes",
    "chat",
    "notifications",
    "skills",
    "effort",
];

impl Config {
    /// The tables of `text`, each read on its own: one that can't be read
    /// whole is read key by key (see `table`). What is wrong goes to
    /// `problems`, as "[table] key: why".
    fn read(text: &str, problems: &mut Vec<String>) -> Self {
        let mut file: toml::Table = match text.parse() {
            Ok(file) => file,
            Err(err) => {
                problems.push(err.message().to_owned() + &line_of(text, err.span()));
                return Self::default();
            }
        };
        for name in file.keys().filter(|name| !TABLES.contains(&name.as_str())) {
            problems.push(format!("[{name}] isn't a table gerdr reads"));
        }
        let mut take = |name: &str| file.remove(name);
        let (keys, apps, ui, git) = (take("keys"), take("apps"), take("ui"), take("git"));
        let (keep, inbox, agents) = (take("keep"), take("inbox"), take("agents"));
        let (services, notifications) = (take("services"), take("notifications"));
        // T3 Code is gone: its table from before is read as nothing.
        let _ = take("t3");
        let (terminal, machines, fixes) = (take("terminal"), take("machines"), take("fixes"));
        let (skills, effort, chat) = (take("skills"), take("effort"), take("chat"));
        Self {
            keys: table("keys", keys, problems),
            apps: table("apps", apps, problems),
            ui: table("ui", ui, problems),
            git: table("git", git, problems),
            keep: table("keep", keep, problems),
            inbox: table("inbox", inbox, problems),
            agents: table("agents", agents, problems),
            machines: table("machines", machines, problems),
            services: table("services", services, problems),
            terminal: table("terminal", terminal, problems),
            fixes: table("fixes", fixes, problems),
            chat: table("chat", chat, problems),
            notifications: table("notifications", notifications, problems),
            skills: table("skills", skills, problems),
            effort: table("effort", effort, problems),
        }
    }
}

/// " (line N)" for where `span` starts in `text`, if it says.
fn line_of(text: &str, span: Option<std::ops::Range<usize>>) -> String {
    span.map_or_else(String::new, |span| {
        let line = text[..span.start.min(text.len())].lines().count().max(1);
        format!(" (line {line})")
    })
}

/// Table `name` of the file, `value`, as `T`: whole when it reads so,
/// else key by key, each key that doesn't read on its own reported to
/// `problems` and left out; the default without it.
fn table<T: DeserializeOwned + Default>(
    name: &str,
    value: Option<toml::Value>,
    problems: &mut Vec<String>,
) -> T {
    let Some(value) = value else {
        return T::default();
    };
    if let Ok(read) = T::deserialize(value.clone()) {
        return read;
    }
    let toml::Value::Table(keys) = value else {
        problems.push(format!("[{name}] isn't a table"));
        return T::default();
    };
    let mut good = toml::Table::new();
    for (key, value) in keys {
        let alone = toml::Table::from_iter([(key.clone(), value.clone())]);
        match T::deserialize(toml::Value::Table(alone)) {
            Ok(_) => {
                good.insert(key, value);
            }
            Err(err) => problems.push(format!("[{name}] {key}: {}", err.message().trim())),
        }
    }
    T::deserialize(toml::Value::Table(good)).unwrap_or_default()
}

/// The `[ui]` table, as written.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct UiConfig {
    density: Option<String>,
    theme: Option<String>,
    needs_you: Option<bool>,
    motion: Option<String>,
    footer: Option<bool>,
    agent_hooks: Option<bool>,
    zoom: Option<toml::Value>,
    text_size: Option<toml::Value>,
}

/// The `[git]` table, as written.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct GitConfig {
    same_branches: Option<Vec<Vec<String>>>,
    top_branches: Option<Vec<String>>,
}

/// The `[keep]` table, as written.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct KeepConfig {
    apps: Option<Vec<String>>,
}

/// The programs whose apps keep running when gerdr quits, by default.
const KEEP_APPS: [&str; 1] = ["cursor"];

/// The `[inbox]` table, as written.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct InboxConfig {
    linear_api_key: Option<String>,
    linear_teams: Option<Vec<String>>,
}

/// What the inbox reads Linear with, from the `[inbox]` table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InboxSettings {
    /// Linear's API key in the file; the environment's wins (see `linear`).
    pub linear_api_key: Option<String>,
    /// The teams whose issues to list, by key; empty for every team's.
    pub linear_teams: Vec<String>,
}

impl InboxSettings {
    /// How to read Linear, with `env_key` (`LINEAR_API_KEY`) over the
    /// file's key; `None` without either.
    pub fn linear(self, env_key: Option<String>) -> Option<Linear> {
        let key = env_key
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty())
            .or(self.linear_api_key)?;
        Some(Linear {
            key,
            teams: self.linear_teams,
        })
    }
}

/// How to read the Linear issues assigned to the user.
#[derive(Clone, PartialEq, Eq)]
pub struct Linear {
    /// The API key: never logged nor put on a command line.
    pub key: String,
    /// The teams whose issues to list, by key; empty for every team's.
    pub teams: Vec<String>,
}

impl std::fmt::Debug for Linear {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Linear")
            .field("key", &"…")
            .field("teams", &self.teams)
            .finish()
    }
}

/// How git branches are seen, from the `[git]` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Git {
    /// Groups of branch names that are one branch: a repository's `master`
    /// is another's `main`.
    pub same_branches: Vec<Vec<String>>,
    /// Branches the branch lists show first, in this order, after the
    /// default branch.
    pub top_branches: Vec<String>,
}

impl Default for Git {
    fn default() -> Self {
        Git {
            same_branches: vec![vec!["main".into(), "master".into()]],
            top_branches: ["main", "master", "dev", "develop"]
                .map(String::from)
                .into(),
        }
    }
}

/// How the chrome looks, from the `[ui]` table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ui {
    pub density: Density,
    /// The theme named in the file; `None` leaves it to the last choice.
    pub theme: Option<ThemeMode>,
    /// Whether the sidebar gathers the blocked and done agents of the
    /// other workspaces in a "Needs you" list at its top.
    pub needs_you: bool,
    /// How much the chrome moves (see `anim::Motion`).
    pub motion: Motion,
    /// Whether the footer with the background tasks shows.
    pub footer: bool,
    /// Whether gerdr adds its hooks to the agents, for their chats to hear
    /// them at once (see `chat::live`).
    pub agent_hooks: bool,
    /// How big the whole screen is drawn, chrome and panes, in percent of
    /// the monitor's own scale: `zoom = 1.25` is 125.
    pub zoom: u16,
    /// The chrome's text size in px, its rows grown with it; the panes
    /// keep theirs.
    pub text_size: u16,
}

impl Default for Ui {
    fn default() -> Self {
        Ui {
            density: Density::default(),
            theme: None,
            needs_you: true,
            motion: Motion::Full,
            footer: true,
            agent_hooks: true,
            zoom: 100,
            text_size: DEFAULT_TEXT as u16,
        }
    }
}

/// Everything the config file sets, as `load` reads it.
pub struct Settings {
    pub keymap: Keymap,
    pub apps: Vec<App>,
    pub ui: Ui,
    pub git: Git,
    pub linear: Option<Linear>,
    /// The programs whose apps keep running (see `keep`).
    pub keep: Vec<String>,
    /// The agent CLI commands by name (see `cli_agents`).
    pub agents: BTreeMap<String, String>,
    /// Other machines' SSH addresses by name (see `machines`).
    pub machines: BTreeMap<String, Addresses>,
    /// How the services' errors are found and told (see `services`).
    pub services: Services,
    /// How the Alacrittys gerdr starts behave.
    pub terminal: TerminalSettings,
    /// Which agent fix rounds are offered by its context.
    pub fixes: FixesSettings,
    /// How the agent chats behave.
    pub chat: ChatSettings,
    /// Whether and how desktop notifications show.
    pub notifications: Notifications,
    /// The sounds of agents that need the user or finish.
    pub sounds: Sounds,
    /// The skills feature stages name, and where they are installed from.
    pub skills: crate::feature::skills::Settings,
    /// The efforts new features' stages start on with none picked.
    pub effort: crate::feature::agents::EffortDefaults,
    /// What is wrong with the file, as sentences for the user.
    pub problems: Vec<String>,
}

/// The shortcuts, apps, look and git settings in the config file, how
/// the inbox reads Linear (`LINEAR_API_KEY` in the environment over the
/// file's key), the programs whose apps keep running (see `keep`) and the
/// agent CLI commands by name (see `cli_agents`), how the services'
/// errors are found (see `services`).
/// What is wrong with the file is kept in the problems list under
/// `"config"` (and logged), in place of what was there before.
pub fn load() -> Settings {
    let path = config_file();
    let mut problems = Vec::new();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => {
            if err.kind() != std::io::ErrorKind::NotFound {
                problems.push(format!("can't be read: {err}"));
            }
            String::new()
        }
    };
    let (keymap, apps, ui, git, inbox, found, keep, agents) = from_text(&text);
    problems.extend(found);
    let (services, service_problems) = services_from_text(&text);
    problems.extend(service_problems);
    let terminal = terminal_from_text(&text);
    let fixes = fixes_from_text(&text);
    let chat = chat_from_text(&text);
    let notifications = notifications_from_text(&text);
    let sounds = sounds_from_text(&text);
    let skills = skills_from_text(&text, &mut problems);
    let effort = effort_from_text(&text, &mut problems);
    let machines = Config::read(&text, &mut Vec::new()).machines;
    // `Keymap::new` keeps its own under "keys": only the rest here.
    crate::problems::clear("config");
    for problem in problems.iter().filter(|p| !p.starts_with(KEYS_PROBLEM)) {
        crate::problems::report("config", format!("Settings: {problem}"));
    }
    let linear = inbox.linear(std::env::var("LINEAR_API_KEY").ok());
    Settings {
        keymap,
        apps,
        ui,
        git,
        linear,
        keep,
        agents,
        machines,
        services,
        terminal,
        fixes,
        chat,
        notifications,
        sounds,
        skills,
        effort,
        problems,
    }
}

/// When the config file was last written, if it is there.
pub fn modified() -> Option<SystemTime> {
    std::fs::metadata(config_file()).ok()?.modified().ok()
}

/// The shortcuts, apps, look, git and inbox settings `text` describes,
/// what's wrong with it, the programs whose apps keep running and the
/// agent CLI commands by name.
#[allow(clippy::type_complexity)]
pub fn from_text(
    text: &str,
) -> (
    Keymap,
    Vec<App>,
    Ui,
    Git,
    InboxSettings,
    Vec<String>,
    Vec<String>,
    BTreeMap<String, String>,
) {
    let mut problems = Vec::new();
    let config = Config::read(text, &mut problems);
    let (keymap, keys_problems) = Keymap::new(config.keys);
    problems.extend(
        keys_problems
            .into_iter()
            .map(|p| format!("{KEYS_PROBLEM}{p}")),
    );
    let mut apps = Vec::new();
    for (name, command) in config.apps {
        match command.trim() {
            "" => problems.push(format!("app `{name}` has no command")),
            command => apps.push(App {
                name,
                command: command.into(),
                detail: command.into(),
                icon: None,
            }),
        }
    }
    let mut ui = Ui::default();
    match config.ui.density.as_deref().map(str::trim) {
        None | Some("comfortable") => {}
        Some("compact") => ui.density = Density::Compact,
        Some(other) => problems.push(format!("unknown density `{other}`")),
    }
    match config.ui.motion.as_deref().map(str::trim) {
        None | Some("full") => {}
        Some("reduced") => ui.motion = Motion::Reduced,
        Some("off") => ui.motion = Motion::Off,
        Some(other) => problems.push(format!("unknown motion `{other}`")),
    }
    if let Some(theme) = config.ui.theme.as_deref() {
        match ThemeMode::from_name(theme) {
            Some(mode) => ui.theme = Some(mode),
            None => problems.push(format!("unknown theme `{theme}`")),
        }
    }
    if let Some(needs_you) = config.ui.needs_you {
        ui.needs_you = needs_you;
    }
    if let Some(footer) = config.ui.footer {
        ui.footer = footer;
    }
    if let Some(agent_hooks) = config.ui.agent_hooks {
        ui.agent_hooks = agent_hooks;
    }
    match config.ui.zoom {
        None => {}
        Some(toml::Value::Float(zoom)) if zoom.is_finite() => ui.zoom = zoom_percent(zoom),
        Some(toml::Value::Integer(zoom)) => ui.zoom = zoom_percent(zoom as f64),
        Some(other) => problems.push(format!("zoom `{other}` isn't a number like 1.25")),
    }
    let text_px = |px: f64| px.round().clamp(TEXT_MIN.into(), TEXT_MAX.into()) as u16;
    match config.ui.text_size {
        None => {}
        Some(toml::Value::Integer(px)) => ui.text_size = text_px(px as f64),
        Some(toml::Value::Float(px)) if px.is_finite() => ui.text_size = text_px(px),
        Some(other) => problems.push(format!("text_size `{other}` isn't a number like 17")),
    }
    let mut git = Git::default();
    if let Some(groups) = config.git.same_branches {
        git.same_branches = same_branches(groups, &mut problems);
    }
    if let Some(names) = config.git.top_branches {
        git.top_branches = names
            .into_iter()
            .map(|name| name.trim().to_owned())
            .filter(|name| {
                let blank = name.is_empty();
                if blank {
                    problems.push("a blank branch name in `top_branches`".into());
                }
                !blank
            })
            .collect();
    }
    let inbox = InboxSettings {
        linear_api_key: config
            .inbox
            .linear_api_key
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty()),
        linear_teams: config
            .inbox
            .linear_teams
            .unwrap_or_default()
            .into_iter()
            .map(|team| team.trim().to_owned())
            .filter(|team| !team.is_empty())
            .collect(),
    };
    let keep = match config.keep.apps {
        Some(names) => names
            .into_iter()
            .map(|name| name.trim().to_owned())
            .filter(|name| {
                let blank = name.is_empty();
                if blank {
                    problems.push("a blank program name in `[keep] apps`".into());
                }
                !blank
            })
            .collect(),
        None => KEEP_APPS.map(String::from).into(),
    };
    (keymap, apps, ui, git, inbox, problems, keep, config.agents)
}

/// The groups of branch names as written, without the blank names, the
/// names already in a group and the groups left with fewer than two.
fn same_branches(groups: Vec<Vec<String>>, problems: &mut Vec<String>) -> Vec<Vec<String>> {
    let mut seen = std::collections::HashSet::new();
    let mut kept = Vec::new();
    for group in groups {
        let mut names = Vec::new();
        for name in group {
            let name = name.trim().to_owned();
            if name.is_empty() {
                problems.push("a blank branch name in `same_branches`".into());
            } else if !seen.insert(name.clone()) {
                problems.push(format!("branch `{name}` is in two `same_branches` groups"));
            } else {
                names.push(name);
            }
        }
        match names.len() {
            0 => {}
            1 => problems.push(format!(
                "branch `{}` has no other name in `same_branches`",
                names[0]
            )),
            _ => kept.push(names),
        }
    }
    kept
}

/// What a config file made for the user to edit starts with: all of it
/// commented out, so it changes nothing yet.
const TEMPLATE: &str = "\
# gerdr's settings, read again each time this file is saved. A mistake
# spoils only its own line: gerdr says what is wrong, and the default
# stands in for it.
#
# [keys]
# # A key is modifiers (Ctrl, Alt, Shift, Super) and a key name joined by
# # \"+\": \"Shift+Tab\", \"F12\", \"Down\". Letters are the same either case,
# # so \"Shift+X\" needs its Shift. A character typed with Shift (\"?\",
# # \"!\", \"@\") is Shift and the key it is on in the keyboard's layout;
# # one the layout types only with AltGr is a mistake: name the key it is
# # on instead. Ctrl still held from the prefix doesn't count: a key
# # with Ctrl in it takes pressing Ctrl again. An action given keys
# # loses its default ones; [] leaves it none. The prefix is Ctrl+B by
# # default. open-workspace was called open-project, and new-agent
# # new-cursor-agent: the old names still work, with a word that they
# # changed.
# prefix = \"Ctrl+A\"
# new-tab = \"t\"
# toggle-theme = [\"Alt+T\", \"F12\"]
# open-workspace = \"q\"
# rename-tab = [\",\", \"F2\"]
#
# [apps]
# # Run by `sh` in the workspace folder.
# browser = \"firefox http://localhost:3000\"
# files = \"nautilus .\"
#
# [ui]
# density = \"compact\"   # or \"comfortable\", the default
# theme = \"light\"       # or \"dark\" or \"system\"; else the last choice
# needs_you = false     # hide the sidebar's \"Needs you\" list; shown by default
# footer = false        # hide the footer with the background tasks; shown by default
# agent_hooks = false   # don't add gerdr's hooks to Claude, Codex, Cursor, OpenCode, pi and Antigravity; added by default
# motion = \"reduced\"    # or \"off\": no blinking dots or pulses; \"full\", the default
# zoom = 1.25           # draw everything bigger, panes too; Prefix Alt+= / Alt+- / Alt+0
# text_size = 19        # gerdr's own text, 12 to 24, 17 by default; Prefix Alt+Shift+= / - / 0
#
# [git]
# # Branch names that are one branch across repositories, in the
# # repositories panel's branch picker. By default main and master.
# same_branches = [[\"main\", \"master\"], [\"production\", \"prod\"]]
# # Branches listed first in its branch lists, in this order, after the
# # default branch; the rest go newest first. By default main, master,
# # dev and develop.
# top_branches = [\"main\", \"dev\", \"staging\"]
#
# [agents]
# # The agent CLIs the AI button of a workspace starts in a new tab: the
# # known ones on PATH (claude, codex, cursor-agent, opencode…),
# # each run by its own command unless given another here (\"\" hides it),
# # and the ones added here, by name. Each runs in a new terminal tab of
# # the workspace, in its folder, as typed at its shell.
# claude = \"claude --dangerously-skip-permissions\"
# my-agent = \"my-agent --fast\"
#
# [machines]
# # Other machines gerdr reaches over SSH, by name: \"Connect a machine\" in
# # the launcher adds them here. gerdr connects with your SSH keys. A
# # feature stage's page picks the machine it runs on; a project's
# # file gives its stages one under \"machines\", and folders under
# # \"machine_folders\". A machine with several addresses (the office's
# # and home's) has them as a list, tried in their order, the one that
# # answered last first.
# build-box = \"ana@10.0.0.5\"
# ZenBook = [\"lga@zenbook-office\", \"lga@192.168.1.14\"]
#
# [keep]
# # Apps that keep running when gerdr quits, as terminals do, by program:
# # gerdr shows them again when it starts. Needs wprs (wprsd and wprsc) on
# # PATH. By default Cursor; [] keeps none.
# apps = [\"cursor\"]
#
# [inbox]
# # Linear's issues assigned to you show in the inbox's todos with an API
# # key; LINEAR_API_KEY in the environment wins over this.
# linear_api_key = \"lin_api_…\"
# # Only these teams' issues, by key. By default every team's.
# linear_teams = [\"ENG\"]
#
# [services]
# # Output lines of the services (web servers, workers) taken for errors,
# # as regexes, in place of the default ones (tracebacks, panics, ERROR,
# # CRITICAL and FATAL, 5xx answers in access logs…).
# errors = ['Traceback \\(most recent call last\\)', '\\bERROR\\b']
# # More, besides the default ones (or those of `errors`).
# extra_errors = ['level=error']
# # Lines never taken for errors, though they match: never shown. To
# # keep an error in sight but quiet, ignore it in the inbox (Ctrl+I).
# ignore = ['DeprecationWarning']
# # Desktop notifications of the errors; on by default ([notifications]
# # enabled = false turns them off too).
# notify = false
# # Tell when a service's command stops by itself; on by default.
# stopped = false
#
# [terminal]
# # Whether each Alacritty gerdr starts reloads its config file when it
# # changes, which takes one of the user's inotify instances (128 by
# # default, and Zed needs them too). With false, new terminals read the
# # file once and take none; open ones let go of theirs when gerdr
# # restarts. On by default. The launcher's row turning it on or off
# # writes this key.
# live_config_reload = false
#
# [fixes]
# # Tokens in the Build agent's context past which its fix page warns that
# # a fresh agent may fix better, and a fix round sent to it asks first.
# # By default 150000.
# fresh_above = 200000
# # Tokens under which a fix round sent to a fresh agent asks first whether
# # the open Build agent should take it, as it knows the code. By default
# # 50000.
# same_below = 30000
#
# [chat]
# # Tokens in an agent's context from which its chat's Send compacts the
# # context first (its Compact and send), and the context words warn. 0
# # never does. By default 150000.
# compact_above = 100000
#
# [notifications]
# # Desktop notifications: of agents that need you, finished test runs and
# # the services' errors. On by default.
# enabled = false
# # Seconds gerdr's desktop notifications stay on screen; 0 keeps them
# # until dismissed, -1 leaves it to the notification daemon. By default 30.
# timeout = 0
# # A sound when an agent needs you or finishes, in sight or not: the
# # system's sound theme, played with pw-play or paplay. On by default.
# sound = false
# # Files to play instead (Ogg, WAV or FLAC; ~ is your home folder).
# sound-blocked = \"~/sounds/knock.oga\"
# sound-done = \"~/sounds/ding.oga\"
#
# [skills]
# # The skills a feature stage's agent is told to work by, by name, where
# # gerdr's own folder of them holds them (a project's file names its own
# # under \"skills\"); [] names none. A stage left out keeps gerdr's: discover
# # grilling and domain-modeling, plan and ai-review codebase-design,
# # build tdd and diagnosing-bugs.
# discover = [\"grilling\", \"domain-modeling\"]
# build = [\"tdd\"]
# # The git repository \"Install skills\" clones into gerdr's folder of
# # them (~/.local/share/gerdr/skills): a GitHub owner/repo, a URL or a
# # path. By default mattpocock/skills. Gerdr reads no other skills.
# source = \"mattpocock/skills\"
#
# [effort]
# # The effort a new feature's stage starts its agent on while none is
# # picked on its page: none, minimal, low, medium, high, xhigh, max or
# # ultra, each agent fitted to its nearest level; \"\" leaves it to the
# # agent. By default plan-review and ai-review high,
# # fix (Build in a fix round) high, every other stage medium.
# default = \"medium\"
# ai-review = \"xhigh\"
# fix = \"high\"
";

/// Make the config file at `path` from `TEMPLATE`, with its folder, unless
/// there is one.
pub fn ensure_file(path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => std::io::Write::write_all(&mut file, TEMPLATE.as_bytes()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err),
    }
}

/// How often gerdr looks whether the config file was saved, when the
/// kernel can't tell it (no inotify instance left, see `inotify_limit`).
const WATCH_INTERVAL: Duration = Duration::from_secs(2);

/// An inotify instance watching folder `dir` for files written, moved,
/// made or removed in it (editors save by moving a new file over the old);
/// `None` when the kernel gives none.
fn watch_dir(dir: &Path) -> Option<std::os::fd::OwnedFd> {
    use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
    let dir = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mask = libc::IN_CLOSE_WRITE
        | libc::IN_MOVED_TO
        | libc::IN_MOVED_FROM
        | libc::IN_CREATE
        | libc::IN_DELETE;
    // SAFETY: `dir` is a C string that outlives the call, and the
    // descriptor is owned from here on or closed on failure.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK);
        if fd < 0 {
            return None;
        }
        let fd = std::os::fd::OwnedFd::from_raw_fd(fd);
        (libc::inotify_add_watch(std::os::fd::AsRawFd::as_raw_fd(&fd), dir.as_ptr(), mask) >= 0)
            .then_some(fd)
    }
}

/// Read all that came on inotify `fd`; whether its watch went (its folder
/// removed or moved away).
fn drain(fd: &std::os::fd::OwnedFd) -> bool {
    let mut buf = [0u8; 4096];
    let mut gone = false;
    loop {
        // SAFETY: `buf` is writable for its whole length.
        let n = unsafe {
            libc::read(
                std::os::fd::AsRawFd::as_raw_fd(fd),
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        let Ok(n) = usize::try_from(n) else {
            return gone;
        };
        if n == 0 {
            return gone;
        }
        gone |= watch_gone(&buf[..n]);
    }
}

/// Whether events `bytes` (`struct inotify_event`s back to back) say the
/// watch is gone.
fn watch_gone(bytes: &[u8]) -> bool {
    let word = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    let mut at = 0;
    let mut gone = false;
    while at + 16 <= bytes.len() {
        gone |= word(at + 4) & libc::IN_IGNORED != 0;
        at += 16 + word(at + 12) as usize;
    }
    gone
}

impl Gerdr {
    /// Read the config file again whenever it is saved (see
    /// `reload_settings`): told by the kernel, else looking every
    /// `WATCH_INTERVAL`.
    pub fn watch_settings(&mut self) {
        use smithay::reexports::calloop::{Interest, Mode, PostAction, generic::Generic};
        let path = config_file();
        // Made now, so that a config file made later is seen.
        let watch = path.parent().and_then(|dir| {
            std::fs::create_dir_all(dir).ok()?;
            watch_dir(dir)
        });
        let Some(fd) = watch else {
            return self.poll_settings();
        };
        let source = Generic::new(fd, Interest::READ, Mode::Level);
        let inserted = self.loop_handle.insert_source(source, |_, fd, state| {
            let gone = drain(fd);
            state.settings_maybe_saved();
            if gone {
                state.poll_settings();
                return Ok(PostAction::Remove);
            }
            Ok(PostAction::Continue)
        });
        if let Err(err) = inserted {
            tracing::warn!("watching the settings: {err}");
            self.poll_settings();
        }
    }

    /// Look whether the config file was saved every `WATCH_INTERVAL`.
    fn poll_settings(&mut self) {
        let timer = Timer::from_duration(WATCH_INTERVAL);
        let look = |_, _: &mut (), state: &mut Gerdr| {
            state.settings_maybe_saved();
            TimeoutAction::ToDuration(WATCH_INTERVAL)
        };
        if let Err(err) = self.loop_handle.insert_source(timer, look) {
            tracing::warn!("watching the settings: {err}");
        }
    }

    /// Read the config file again if it changed since it was last read.
    fn settings_maybe_saved(&mut self) {
        let modified = modified();
        if modified != self.settings.settings_modified {
            self.settings.settings_modified = modified;
            self.reload_settings();
        }
    }

    /// Read the config file again and use what it says now (see
    /// `apply_settings`). Says so, with what is wrong with it.
    pub fn reload_settings(&mut self) {
        let problems = self.apply_settings();
        self.settings_problems(&problems, true);
    }

    /// Read the config file again and use what it says now: the keys,
    /// apps, look, git, inbox, kept apps, agents, notifications, how the
    /// services' errors are found and whether new terminals reload their
    /// config.
    /// What is wrong with it.
    pub fn apply_settings(&mut self) -> Vec<String> {
        self.settings.settings_modified = modified();
        let settings = load();
        self.ui.keys.keymap = settings.keymap;
        self.launcher.apps = settings.apps;
        self.settings.density = settings.ui.density;
        self.set_zoom(settings.ui.zoom);
        // Cached drawings see the new size; `arrange` below lays out again.
        self.set_text_size(settings.ui.text_size);
        self.settings.needs_you = settings.ui.needs_you;
        // Turned on again: added again, now.
        if settings.ui.agent_hooks && !self.settings.agent_hooks {
            self.chats.live.installed = false;
        }
        self.settings.agent_hooks = settings.ui.agent_hooks;
        // The panes take the footer's room, or give it back (`arrange`).
        self.settings.show_footer = settings.ui.footer;
        if !self.settings.show_footer {
            self.ui.hover.footer = None;
            self.ui.overlays.tasks_panel = None;
        }
        crate::ui::anim::set_motion(settings.ui.motion);
        if let Some(mode) = settings
            .ui
            .theme
            .filter(|mode| *mode != self.settings.theme_mode)
        {
            self.set_theme_mode(mode);
        }
        self.repos.same_branches = settings.git.same_branches;
        self.repos.top_branches = settings.git.top_branches;
        self.inbox.linear = settings.linear;
        self.engine.view.linear = self.inbox.linear.clone();
        self.keep.apps = settings.keep;
        self.launcher.cli_agents = crate::agents::cli::installed(&settings.agents);
        self.engine.view.cli_agents = self.launcher.cli_agents.clone();
        self.settings.agent_config = settings.agents;
        self.set_saved_machines(settings.machines);
        if let Some(notifier) = &mut self.notices.notifier {
            notifier.set_settings(settings.notifications);
        }
        self.settings.sounds = settings.sounds;
        self.engine.view.skills = settings.skills.clone();
        self.settings.skills = settings.skills;
        crate::feature::agents::set_effort_defaults(settings.effort);
        if settings.notifications.enabled != self.settings.notify {
            self.settings.notify = settings.notifications.enabled;
            // The bus source lets go once the notifier is gone.
            match self.settings.notify {
                true => self.connect_notifier(),
                false => self.notices.notifier = None,
            }
        }
        self.set_service_settings(settings.services);
        // Terminals read it when they start: only new ones change.
        self.settings.live_config_reload = settings.terminal.live_config_reload;
        self.settings.fixes = settings.fixes;
        self.engine.view.fixes = settings.fixes;
        self.settings.chat = settings.chat;
        self.arrange();
        settings.problems
    }

    /// Say what is wrong with the config file, `problems`, in an error
    /// toast with a button opening it; once `reloaded`, that it was read
    /// again, either way.
    pub fn settings_problems(&mut self, problems: &[String], reloaded: bool) {
        let read = if reloaded {
            "Settings reloaded"
        } else {
            "Settings"
        };
        let text = match problems {
            [] if reloaded => return self.show_success(read.into()),
            [] => return,
            [one] => format!("{read}: {one}"),
            [first, rest @ ..] => {
                format!("{read}: {first} \u{b7} {} more in the log", rest.len())
            }
        };
        let open = ("Open settings".to_owned(), MenuAction::OpenSettings);
        self.toast_with(text, Level::Error, Some(open));
    }

    /// Draw at `zoom` percent from now on; `arrange` tells the panes.
    fn set_zoom(&mut self, zoom: u16) {
        if zoom != self.settings.zoom {
            self.settings.zoom = zoom;
            self.rescale();
        }
    }

    /// Set the chrome's text at `px`: the sidebar keeps its width in
    /// characters, growing or shrinking with it.
    fn set_text_size(&mut self, px: u16) {
        let chars = crate::chrome::from_text(self.sidebar_width);
        crate::chrome::set_text_size(f32::from(px));
        let max = crate::chrome::at_text(crate::chrome::SIDEBAR_MAX_WIDTH)
            .min(self.output_size().w - crate::MIN_PANE);
        let min = crate::chrome::at_text(crate::chrome::SIDEBAR_MIN_WIDTH);
        self.sidebar_width = crate::chrome::at_text(chars).min(max).max(min);
    }

    /// Draw everything a step bigger or smaller, or at the monitor's own
    /// size, kept as `[ui] zoom` in the config file.
    pub fn step_zoom(&mut self, step: ZoomStep) {
        let zoom = match step {
            ZoomStep::In => self.settings.zoom + ZOOM_STEP,
            ZoomStep::Out => self.settings.zoom.saturating_sub(ZOOM_STEP),
            ZoomStep::Reset => 100,
        }
        .clamp(ZOOM_MIN, ZOOM_MAX);
        if let Err(err) = write_zoom(zoom) {
            let text = format!("Couldn't change the zoom in Settings: {err}");
            let open = ("Open settings".to_owned(), MenuAction::OpenSettings);
            return self.toast_with(text, Level::Error, Some(open));
        }
        // Read again whole, as `toggle_terminal_reload` does.
        let _ = self.apply_settings();
        let text = format!(
            "Drawn at {}% \u{b7} [ui] zoom in Settings",
            self.settings.zoom
        );
        self.show_success(text);
    }

    /// Set gerdr's own text a px bigger or smaller, or back to the default,
    /// kept as `[ui] text_size` in the config file. The panes keep theirs.
    pub fn step_text_size(&mut self, step: ZoomStep) {
        let now = crate::chrome::text_size() as u16;
        let px = match step {
            ZoomStep::In => now + 1,
            ZoomStep::Out => now.saturating_sub(1),
            ZoomStep::Reset => DEFAULT_TEXT as u16,
        }
        .clamp(TEXT_MIN as u16, TEXT_MAX as u16);
        if let Err(err) = write_text_size(px) {
            let text = format!("Couldn't change the text size in Settings: {err}");
            let open = ("Open settings".to_owned(), MenuAction::OpenSettings);
            return self.toast_with(text, Level::Error, Some(open));
        }
        let _ = self.apply_settings();
        let px = crate::chrome::text_size();
        self.show_success(format!("Text at {px} px \u{b7} [ui] text_size in Settings"));
    }
}

/// gerdr's config file: `$XDG_CONFIG_HOME/gerdr/config.toml`, by default
/// `~/.config/gerdr/config.toml`.
pub fn config_file() -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| home_dir().unwrap_or_default().join(".config"));
    config.join("gerdr/config.toml")
}

#[cfg(test)]
mod tests {
    use super::{
        Density, Git, InboxSettings, TEMPLATE, ThemeMode, Ui, ZOOM_MAX, ZOOM_MIN, from_text,
        with_text_size, with_zoom,
    };

    #[test]
    fn the_template_changes_nothing() {
        let (_, apps, ui, git, inbox, problems, ..) = from_text(TEMPLATE);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(apps.is_empty());
        assert_eq!(ui, Ui::default());
        assert_eq!(git, Git::default());
        assert_eq!(inbox, InboxSettings::default());
        // Each example, uncommented, is understood.
        let examples: String = TEMPLATE
            .lines()
            .filter(|line| !line.starts_with("# ") || line.contains('=') || line.contains('['))
            .map(|line| line.strip_prefix("# ").unwrap_or(line))
            .filter(|line| !line.starts_with('#'))
            .map(|line| format!("{line}\n"))
            .collect();
        let (_, apps, ui, git, inbox, problems, _, agents) = from_text(&examples);
        assert!(problems.is_empty(), "{problems:?}\n{examples}");
        assert_eq!(agents["my-agent"], "my-agent --fast");
        assert_eq!(apps.len(), 2);
        assert_eq!(ui.density, Density::Compact);
        assert_eq!(git.same_branches.len(), 2);
        assert_eq!(git.top_branches, ["main", "dev", "staging"]);
        assert_eq!(inbox.linear_teams, ["ENG"]);
        assert!(inbox.linear_api_key.is_some());
        let (services, problems) = super::services_from_text(&examples);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(!services.notify && !services.stopped);
        let mut problems = Vec::new();
        super::skills_from_text(&examples, &mut problems);
        super::effort_from_text(&examples, &mut problems);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(services.patterns.is_error("x level=error"));
        assert!(services.patterns.is_error("an ERROR"));
        assert!(!services.patterns.is_error("ERROR DeprecationWarning"));
        assert!(!services.patterns.is_error("a 500 FATAL"));
        assert_eq!(
            super::fixes_from_text(TEMPLATE),
            super::FixesSettings::default()
        );
        let set = super::fixes_from_text("[fixes]\nfresh_above = 90000\n");
        assert_eq!((set.fresh_above, set.same_below), (90_000, 50_000));
        assert_eq!(
            super::chat_from_text(TEMPLATE),
            super::ChatSettings::default()
        );
        let chat = super::chat_from_text("[chat]\ncompact_above = 0\n");
        assert_eq!(chat.compact_above, 0);
        let machines = super::Config::read(&examples, &mut Vec::new()).machines;
        assert_eq!(machines["build-box"], "ana@10.0.0.5".into());
        assert_eq!(machines["ZenBook"].0.len(), 2);
    }

    #[test]
    fn terminals_reload_their_config_unless_the_file_turns_it_off() {
        let reload = |text: &str| super::terminal_from_text(text).live_config_reload;
        assert!(reload(""));
        assert!(reload(TEMPLATE));
        assert!(!reload("[terminal]\nlive_config_reload = false\n"));
        let (.., problems, _, _) = from_text("[terminal]\nlive_config_reload = false\n");
        assert!(problems.is_empty(), "{problems:?}");
        let (.., problems, _, _) = from_text("[terminal]\nlive_reload = false\n");
        assert_eq!(problems.len(), 1, "{problems:?}");
    }

    #[test]
    fn skills_default_to_gerdrs_and_the_file_changes_each_stage_it_names() {
        use crate::feature::{Stage, skills::SOURCE};
        let read = |text: &str| {
            let mut problems = Vec::new();
            (super::skills_from_text(text, &mut problems), problems)
        };
        let (none, problems) = read("");
        assert_eq!(none, crate::feature::skills::Settings::default());
        assert!(problems.is_empty());
        assert_eq!(none.stages[&Stage::Build], ["tdd", "diagnosing-bugs"]);
        let text =
            "[skills]\nsource = \"me/skills\"\nbuild = [\"tdd\", \"../x\"]\nai-review = []\n";
        let (set, problems) = read(text);
        assert_eq!(set.source, "me/skills");
        assert_eq!(set.stages[&Stage::Build], ["tdd"]);
        assert!(set.stages[&Stage::AiReview].is_empty());
        assert_eq!(
            set.stages[&Stage::Discover],
            ["grilling", "domain-modeling"]
        );
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(from_text(text).5.is_empty(), "{:?}", from_text(text).5);
        // A stage gerdr doesn't have is told; the rest stands.
        let (set, _) = read("[skills]\nbiuld = [\"x\"]\nplan = [\"mine\"]\n");
        assert_eq!(set.source, SOURCE);
        assert_eq!(set.stages[&Stage::Plan], ["mine"]);
        assert_eq!(from_text("[skills]\nbiuld = [\"x\"]\n").5.len(), 1);
    }

    #[test]
    fn efforts_default_to_gerdrs_and_the_file_changes_those_it_names() {
        use crate::feature::{Stage, agents::EffortDefaults};
        let read = |text: &str| {
            let mut problems = Vec::new();
            (super::effort_from_text(text, &mut problems), problems)
        };
        let (none, problems) = read("");
        assert_eq!(none, EffortDefaults::default());
        assert!(problems.is_empty());
        assert_eq!(none.of(Stage::AiReview, false), "high");
        assert_eq!(none.of(Stage::Plan, false), "medium");
        assert_eq!(none.of(Stage::Build, true), "high");
        let text =
            "[effort]\ndefault = \"low\"\nai-review = \"ultra\"\nplan = \"\"\nfix = \"huge\"\n";
        let (set, problems) = read(text);
        assert_eq!(set.of(Stage::Verify, false), "low");
        assert_eq!(set.of(Stage::AiReview, false), "ultra");
        assert_eq!(set.of(Stage::Plan, false), "");
        assert_eq!(set.of(Stage::PlanReview, false), "high");
        // Not a level: told, and the default stands.
        assert_eq!(set.of(Stage::Build, true), "high");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(from_text(text).5.is_empty(), "{:?}", from_text(text).5);
        assert_eq!(from_text("[effort]\nbiuld = \"low\"\n").5.len(), 1);
    }

    #[test]
    fn a_t3_table_from_before_is_read_as_nothing() {
        assert!(from_text("[t3]\nupdates = false\n").5.is_empty());
        assert!(from_text("[agents]\nt3 = \"\"\n").5.is_empty());
    }

    #[test]
    fn writing_a_key_keeps_the_rest_of_the_file() {
        use super::{notifications_from_text, with_bool};
        // An existing table: its other keys and every comment stay.
        let text = "\
# My settings.
[ui]
density = \"compact\"  # tight

[notifications]
# Off while on the train.
enabled = true
other = 1
";
        let out = with_bool(text, "notifications", "enabled", false).unwrap();
        assert_eq!(out, text.replace("enabled = true", "enabled = false"));
        // A missing table: added at the end, after the comments the file
        // ends with.
        let text = "# My settings.\n[ui]\ndensity = \"compact\" # tight\n\n# [notifications]\n# enabled = false\n";
        let out = with_bool(text, "notifications", "enabled", false).unwrap();
        assert_eq!(out, format!("{text}\n[notifications]\nenabled = false\n"));
        assert!(!notifications_from_text(&out).enabled);
        assert_eq!(from_text(&out).2.density, Density::Compact);
        // The template: still all its comments, then the key.
        let out = with_bool(TEMPLATE, "notifications", "enabled", true).unwrap();
        assert!(out.starts_with(TEMPLATE), "{out}");
        assert!(
            out.ends_with("\n[notifications]\nenabled = true\n"),
            "{out}"
        );
        assert!(from_text(&out).5.is_empty());
        // An empty file, one of tables only.
        assert_eq!(
            with_bool("", "notifications", "enabled", false).unwrap(),
            "[notifications]\nenabled = false\n"
        );
        let out = with_bool(
            "[ui]\nneeds_you = false\n",
            "notifications",
            "enabled",
            true,
        )
        .unwrap();
        assert_eq!(
            out,
            "[ui]\nneeds_you = false\n\n[notifications]\nenabled = true\n"
        );
        // A table without the key, written inline: the key joins it.
        let out = with_bool("notifications = { }\n", "notifications", "enabled", false).unwrap();
        assert!(!notifications_from_text(&out).enabled, "{out}");
        // What can't be written says why.
        assert!(with_bool("notifications = 1\n", "notifications", "enabled", false).is_err());
        assert!(with_bool("[notifications\n", "notifications", "enabled", false).is_err());
    }

    #[test]
    fn zoom_reads_as_percent_within_what_can_be_shown() {
        let zoom = |text: &str| {
            let (_, _, ui, _, _, problems, _, _) = from_text(text);
            (ui.zoom, problems)
        };
        assert_eq!(zoom(""), (100, vec![]));
        assert_eq!(zoom("[ui]\nzoom = 1.25\n"), (125, vec![]));
        assert_eq!(zoom("[ui]\nzoom = 2\n"), (200, vec![]));
        assert_eq!(zoom("[ui]\nzoom = 9.0\n"), (ZOOM_MAX, vec![]));
        assert_eq!(zoom("[ui]\nzoom = 0.1\n"), (ZOOM_MIN, vec![]));
        let (percent, problems) = zoom("[ui]\nzoom = \"big\"\n");
        assert_eq!(percent, 100);
        assert!(problems[0].contains("zoom"), "{problems:?}");
        // Written as it is read back, comments and the rest kept.
        let text = "# Mine.\n[ui]\ndensity = \"compact\"  # tight\nzoom = 1.25\n";
        let out = with_zoom(text, 110).unwrap();
        assert_eq!(out, text.replace("1.25", "1.1"));
        assert_eq!(zoom(&out).0, 110);
        assert_eq!(with_zoom("", 130).unwrap(), "[ui]\nzoom = 1.3\n");
    }

    #[test]
    fn text_size_reads_as_px_within_what_can_be_shown() {
        let size = |text: &str| {
            let (_, _, ui, _, _, problems, _, _) = from_text(text);
            (ui.text_size, problems)
        };
        assert_eq!(size(""), (17, vec![]));
        assert_eq!(size("[ui]\ntext_size = 19\n"), (19, vec![]));
        assert_eq!(size("[ui]\ntext_size = 18.6\n"), (19, vec![]));
        assert_eq!(size("[ui]\ntext_size = 99\n"), (24, vec![]));
        assert_eq!(size("[ui]\ntext_size = 3\n"), (12, vec![]));
        let (px, problems) = size("[ui]\ntext_size = \"big\"\n");
        assert_eq!(px, 17);
        assert!(problems[0].contains("text_size"), "{problems:?}");
        let text = "# Mine.\n[ui]\nzoom = 1.25  # big\n";
        let out = with_text_size(text, 20).unwrap();
        assert!(out.starts_with(text), "{out}");
        assert_eq!(size(&out).0, 20);
    }

    #[test]
    fn services() {
        let (services, problems) = super::services_from_text("");
        assert!(problems.is_empty());
        assert!(services.notify && services.stopped);
        assert!(services.patterns.is_error("FATAL boom"));
        let (services, problems) =
            super::services_from_text("[services]\nextra_errors = ['level=error', '(']\n");
        assert_eq!(problems.len(), 1, "{problems:?}");
        // The defaults stand in.
        assert!(services.patterns.is_error("FATAL boom"));
        assert!(!services.patterns.is_error("level=error"));
    }

    #[test]
    fn apps() {
        let (_, apps, _, _, _, problems, ..) =
            from_text("[apps]\nfiles = \"nautilus .\"\nbrowser = \" firefox \"\nnone = \"\"\n");
        let apps: Vec<_> = apps
            .iter()
            .map(|app| (app.name.as_str(), app.command.as_str()))
            .collect();
        assert_eq!(apps, [("browser", "firefox"), ("files", "nautilus .")]);
        assert_eq!(problems, ["app `none` has no command"]);
    }

    #[test]
    fn keep_apps() {
        assert_eq!(from_text("").6, ["cursor"]);
        assert!(from_text("[keep]\napps = []\n").6.is_empty());
        let (.., problems, keep, _) = from_text("[keep]\napps = [\" code \", \"\"]\n");
        assert_eq!(keep, ["code"]);
        assert_eq!(problems, ["a blank program name in `[keep] apps`"]);
    }

    #[test]
    fn mistakes() {
        assert_eq!(from_text("[key]\n").5, ["[key] isn't a table gerdr reads"]);
        assert_eq!(from_text("[apps]\nbrowser = 1\n").5.len(), 1);
        assert_eq!(from_text("[inbox]\nlinear = 1\n").5.len(), 1);
        // Not TOML at all: where it goes wrong.
        let problems = from_text("[ui]\ndensity = \"compact\"\ntheme = \n").5;
        assert_eq!(problems.len(), 1);
        assert!(problems[0].ends_with("(line 3)"), "{problems:?}");
    }

    #[test]
    fn a_mistake_spoils_only_its_own_key() {
        let text = "[keys]\nprefix = \"Ctrl+A\"\n\
                    [apps]\nbrowser = 1\nfiles = \"nautilus .\"\n\
                    [ui]\ndensty = \"compact\"\ntheme = \"light\"\n\
                    [agents]\nmine = \"mine --fast\"\n";
        let (keymap, apps, ui, _, _, problems, _, agents) = from_text(text);
        assert_eq!(keymap.help().prefix, "Ctrl+A");
        assert_eq!(apps.len(), 1);
        assert_eq!(ui.theme, Some(ThemeMode::Light));
        assert_eq!(agents["mine"], "mine --fast");
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].starts_with("[apps] browser: "), "{problems:?}");
        assert!(problems[1].starts_with("[ui] densty: "), "{problems:?}");
    }

    fn ui(text: &str) -> (Ui, Vec<String>) {
        let (_, _, ui, _, _, problems, ..) = from_text(text);
        (ui, problems)
    }

    fn same(text: &str) -> (Vec<Vec<String>>, Vec<String>) {
        let (_, _, _, git, _, problems, ..) = from_text(text);
        (git.same_branches, problems)
    }

    #[test]
    fn main_and_master_are_one_branch_unless_the_file_says_otherwise() {
        let main = vec![vec!["main".to_owned(), "master".to_owned()]];
        assert_eq!(same(""), (main.clone(), vec![]));
        assert_eq!(same("[git]\n"), (main, vec![]));
        let (groups, problems) = same("[git]\nsame_branches = [[\"production\", \" prod \"]]\n");
        assert_eq!(groups, [["production", "prod"]]);
        assert!(problems.is_empty());
        // None at all, if the file says so.
        assert_eq!(same("[git]\nsame_branches = []\n"), (vec![], vec![]));
    }

    #[test]
    fn main_master_dev_and_develop_go_first_unless_the_file_says_otherwise() {
        let top = |text: &str| {
            let (_, _, _, git, _, problems, ..) = from_text(text);
            (git.top_branches, problems)
        };
        assert_eq!(top("").0, ["main", "master", "dev", "develop"]);
        let (names, problems) = top("[git]\ntop_branches = [\" trunk \", \"\"]\n");
        assert_eq!(names, ["trunk"]);
        assert_eq!(problems, ["a blank branch name in `top_branches`"]);
    }

    #[test]
    fn a_wrong_branch_group_is_reported_and_left_out() {
        let (groups, problems) = same(
            "[git]\nsame_branches = [[\"main\", \"master\", \"\"], [\"master\", \"trunk\"], [\"dev\"]]\n",
        );
        assert_eq!(groups, [["main", "master"]]);
        assert_eq!(
            problems,
            [
                "a blank branch name in `same_branches`",
                "branch `master` is in two `same_branches` groups",
                "branch `trunk` has no other name in `same_branches`",
                "branch `dev` has no other name in `same_branches`",
            ]
        );
    }

    #[test]
    fn density_is_comfortable_unless_the_file_says_compact() {
        assert_eq!(ui("").0, Ui::default());
        assert_eq!(Ui::default().density, Density::Comfortable);
        let (parsed, problems) = ui("[ui]\ndensity = \"compact\"\n");
        assert_eq!(parsed.density, Density::Compact);
        assert!(problems.is_empty());
        let (parsed, problems) = ui("[ui]\ndensity = \" comfortable \"\n");
        assert_eq!(parsed.density, Density::Comfortable);
        assert!(problems.is_empty());
        // The density alone leaves the theme to the last choice.
        assert_eq!(parsed.theme, None);
    }

    #[test]
    fn the_theme_names_a_mode_or_is_left_to_the_last_choice() {
        assert_eq!(ui("").0.theme, None);
        for (name, mode) in [
            ("system", ThemeMode::System),
            ("dark", ThemeMode::Dark),
            ("light", ThemeMode::Light),
        ] {
            let (parsed, problems) = ui(&format!("[ui]\ntheme = \"{name}\"\n"));
            assert_eq!(parsed.theme, Some(mode));
            assert_eq!(parsed.density, Density::Comfortable);
            assert!(problems.is_empty());
        }
        let (parsed, problems) = ui("[ui]\ndensity = \"compact\"\ntheme = \"light\"\n");
        assert_eq!(
            parsed,
            Ui {
                density: Density::Compact,
                theme: Some(ThemeMode::Light),
                needs_you: true,
                motion: crate::ui::anim::Motion::Full,
                footer: true,
                agent_hooks: true,
                zoom: 100,
                text_size: 17,
            }
        );
        assert!(problems.is_empty());
    }

    #[test]
    fn the_needs_you_list_shows_unless_the_file_hides_it() {
        assert!(ui("").0.needs_you);
        let (parsed, problems) = ui("[ui]\nneeds_you = false\n");
        assert!(!parsed.needs_you);
        assert!(problems.is_empty());
    }

    #[test]
    fn agent_hooks_are_added_unless_the_file_says_not() {
        assert!(ui("").0.agent_hooks);
        let (parsed, problems) = ui("[ui]\nagent_hooks = false\n");
        assert!(!parsed.agent_hooks);
        assert!(problems.is_empty());
    }

    #[test]
    fn the_footer_shows_unless_the_file_hides_it() {
        assert!(ui("").0.footer);
        let (parsed, problems) = ui("[ui]\nfooter = false\n");
        assert!(!parsed.footer);
        assert!(problems.is_empty());
    }

    #[test]
    fn linear_is_read_with_the_environments_key_over_the_files() {
        let settings = |text: &str| from_text(text).4;
        assert_eq!(settings("").linear(None), None);
        assert_eq!(
            settings("[inbox]\nlinear_api_key = \" \"\n").linear(None),
            None
        );
        let file =
            settings("[inbox]\nlinear_api_key = \"from-file\"\nlinear_teams = [\"ENG\", \"\"]\n");
        let linear = file.clone().linear(None).expect("the file's key");
        assert_eq!(
            (linear.key.as_str(), linear.teams),
            ("from-file", vec!["ENG".to_owned()])
        );
        let linear = file.clone().linear(Some("from-env".into())).expect("a key");
        assert_eq!(linear.key, "from-env");
        // A blank one in the environment leaves the file's.
        assert_eq!(
            file.linear(Some(" ".into())).map(|l| l.key),
            Some("from-file".into())
        );
        assert_eq!(
            settings("").linear(Some("k".into())).map(|l| l.teams),
            Some(vec![])
        );
        // The key stays out of logs.
        let linear = settings("").linear(Some("secret".into())).unwrap();
        assert!(!format!("{linear:?}").contains("secret"));
    }

    #[test]
    fn a_wrong_ui_value_is_reported_and_the_default_stands() {
        let (parsed, problems) = ui("[ui]\ndensity = \"cosy\"\n");
        assert_eq!(parsed, Ui::default());
        assert_eq!(problems, ["unknown density `cosy`"]);
        let (parsed, problems) = ui("[ui]\ntheme = \"blue\"\n");
        assert_eq!(parsed, Ui::default());
        assert_eq!(problems, ["unknown theme `blue`"]);
        let (parsed, problems) = ui("[ui]\ndensity = \"cosy\"\ntheme = \"blue\"\n");
        assert_eq!(parsed, Ui::default());
        assert_eq!(problems.len(), 2);
        // A wrong type, or a key that isn't there, spoils only that key.
        let (parsed, problems) = ui("[ui]\ndensity = 1\n");
        assert_eq!(parsed, Ui::default());
        assert_eq!(problems.len(), 1);
        let (parsed, problems) = ui("[ui]\ncolour = \"red\"\ntheme = \"dark\"\n");
        assert_eq!(parsed.theme, Some(ThemeMode::Dark));
        assert_eq!(problems.len(), 1);
    }

    #[test]
    fn a_saved_config_file_is_told_and_a_removed_folder_ends_the_watch() {
        let dir = std::env::temp_dir().join(format!("gerdr-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fd = super::watch_dir(&dir).expect("an inotify instance");
        assert!(!super::drain(&fd), "nothing yet");
        // An editor's save: a new file moved over the old.
        std::fs::write(dir.join(".config.toml.tmp"), "x").unwrap();
        std::fs::rename(dir.join(".config.toml.tmp"), dir.join("config.toml")).unwrap();
        let mut buf = [0u8; 4096];
        // SAFETY: `buf` is writable for its whole length.
        let n = unsafe {
            libc::read(
                std::os::fd::AsRawFd::as_raw_fd(&fd),
                buf.as_mut_ptr().cast(),
                buf.len(),
            )
        };
        assert!(n > 0, "the save is told");
        assert!(!super::watch_gone(&buf[..n as usize]));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(super::drain(&fd), "the folder went");
    }

    #[test]
    fn sounds_are_on_and_the_themes_unless_told() {
        use super::{Sounds, sounds_from_text};
        assert_eq!(sounds_from_text(""), Sounds::default());
        assert!(!sounds_from_text("[notifications]\nsound = false\n").enabled);
        let own = sounds_from_text(
            "[notifications]\nsound-blocked = \"~/a.oga\"\nsound-done = \"/b.wav\"\n",
        );
        let home = super::home_dir().unwrap_or_default();
        assert_eq!(own.blocked, Some(home.join("a.oga")));
        assert_eq!(own.done, Some("/b.wav".into()));
        assert_eq!(
            sounds_from_text("[notifications]\nsound-done = \"\"\n").done,
            None
        );
    }

    #[test]
    fn notifications_last_30_seconds_unless_told() {
        use super::{Notifications, notifications_from_text};
        assert_eq!(notifications_from_text(""), Notifications::default());
        assert!(Notifications::default().enabled);
        assert!(!notifications_from_text("[notifications]\nenabled = false\n").enabled);
        assert_eq!(notifications_from_text("").expire_ms(), 30_000);
        let never = notifications_from_text("[notifications]\ntimeout = 0\n");
        assert_eq!(never.expire_ms(), 0);
        let daemon = notifications_from_text("[notifications]\ntimeout = -1\n");
        assert_eq!(daemon.expire_ms(), -1);
        let long = notifications_from_text("[notifications]\ntimeout = 99999999\n");
        assert_eq!(long.expire_ms(), i32::MAX);
    }

    #[test]
    fn a_machine_renamed_keeps_its_address_place_and_comments() {
        use super::with_machine_renamed;
        let text = "# my settings\n[ui]\ntheme = \"dark\"\n\n[machines]\n# the desk one\n\"ZenBook Home\" = \"me@zen\"  # at home\nfedora = \"me@fed\"\n# last\nz = \"me@z\"\n\n[git]\n";
        let renamed = with_machine_renamed(text, "ZenBook Home", "ZenBook").unwrap();
        assert_eq!(
            renamed,
            "# my settings\n[ui]\ntheme = \"dark\"\n\n[machines]\n# the desk one\nZenBook = \"me@zen\"  # at home\nfedora = \"me@fed\"\n# last\nz = \"me@z\"\n\n[git]\n"
        );
        let back = with_machine_renamed(&renamed, "fedora", "Fedora Office").unwrap();
        assert!(back.contains(
            "ZenBook = \"me@zen\"  # at home\n\"Fedora Office\" = \"me@fed\"\n# last\nz"
        ));
        assert!(with_machine_renamed(text, "gone", "x").is_err());
        assert!(with_machine_renamed(text, "fedora", "z").is_err());
        assert!(with_machine_renamed("[ui]\n", "a", "b").is_err());
    }

    use super::{Addresses, BTreeMap};

    /// `[machines]` of `text`, and what was wrong in it.
    fn machines_of(text: &str) -> (BTreeMap<String, Addresses>, Vec<String>) {
        let mut problems = Vec::new();
        let machines = super::Config::read(text, &mut problems).machines;
        (machines, problems)
    }

    #[test]
    fn a_machine_has_one_address_or_a_list() {
        let (machines, problems) = machines_of(
            "[machines]\nbox = \"me@box\"\nzen = [\"me@zen-office\", \"me@10.0.0.4\"]\n",
        );
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(machines["box"], Addresses::one("me@box"));
        let zen = &machines["zen"];
        assert_eq!(zen.0, ["me@zen-office", "me@10.0.0.4"]);
        assert_eq!(zen.first(), "me@zen-office");
        assert!(zen.contains("me@10.0.0.4") && !zen.contains("me@box"));
        assert_eq!(zen.to_string(), "me@zen-office, me@10.0.0.4");
        // An empty list is no address: that machine is refused, said so,
        // and the others are read.
        let (machines, problems) = machines_of("[machines]\nbox = \"me@box\"\nzen = []\n");
        assert_eq!(machines.keys().collect::<Vec<_>>(), ["box"]);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].starts_with("[machines] zen"), "{problems:?}");
        let (machines, problems) = machines_of("[machines]\nzen = 4\n");
        assert!(machines.is_empty() && problems.len() == 1);
    }

    #[test]
    fn a_machine_written_keeps_the_rest_of_the_file() {
        use super::with_machine;
        let text = "# mine\n[ui]\ntheme = \"dark\"\n\n[machines]\n# the desk one\nbox = \"me@box\"\nzen = \"me@zen\"  # at home\n";
        let two = Addresses(vec!["me@zen-office".into(), "me@zen".into()]);
        let out = with_machine(text, "zen", Some(&two)).unwrap();
        assert_eq!(
            out,
            "# mine\n[ui]\ntheme = \"dark\"\n\n[machines]\n# the desk one\nbox = \"me@box\"\nzen = [\"me@zen-office\", \"me@zen\"]  # at home\n"
        );
        let (machines, problems) = machines_of(&out);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(
            (&machines["zen"], &machines["box"]),
            (&two, &"me@box".into())
        );
        // One address goes back to a string.
        let back = with_machine(&out, "zen", Some(&"me@zen".into())).unwrap();
        assert_eq!(back, text);
        // None takes it out, the rest as it was.
        let gone = with_machine(text, "box", None).unwrap();
        assert!(!gone.contains("me@box") && gone.contains("zen = \"me@zen\"  # at home"));
        assert!(gone.starts_with("# mine\n[ui]\ntheme = \"dark\"\n"));
    }

    #[test]
    fn a_machine_renamed_keeps_its_list() {
        use super::with_machine_renamed;
        let text = "[machines]\nzen = [\"me@zen-office\", \"me@zen\"]  # two\nz = \"me@z\"\n";
        let renamed = with_machine_renamed(text, "zen", "ZenBook").unwrap();
        assert_eq!(
            renamed,
            "[machines]\nZenBook = [\"me@zen-office\", \"me@zen\"]  # two\nz = \"me@z\"\n"
        );
        let (machines, _) = machines_of(&renamed);
        assert_eq!(machines["ZenBook"].0, ["me@zen-office", "me@zen"]);
    }
}

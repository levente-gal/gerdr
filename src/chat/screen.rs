//! One read of an agent pane's screen (`Screen`), and what the agent's
//! integration reads off it (`ScreenFacts`): the menu it waits on, its own
//! model or effort menu, the model, effort and mode it says it is on, and
//! what it suggests saying next. The desktop chat, the agent driver and
//! the phone read them all here, so each agent's rows have one shape.

use std::sync::Arc;

use super::{
    PaneChat,
    menu::{self, Menu},
};
use crate::{
    ChatRows,
    agents::integrations::{self, ModelSwitch},
    ai_work::AgentKind,
    panes::{herdr::AgentStatus, scrollback::Styled},
};

/// How many of a pane's last rows a screen holds: enough for a menu with
/// its question.
pub const ROWS: usize = 60;

/// A pane's last rows with their colours, in screen order, as
/// `panes::scrollback::parse_ansi` reads them: the empty ones at the bottom
/// left out, at most `ROWS`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen {
    rows: ChatRows,
}

impl Screen {
    pub fn new(mut rows: ChatRows) -> Self {
        cut_side_panel(&mut rows);
        while rows.last().is_some_and(|(text, _)| text.trim().is_empty()) {
            rows.pop();
        }
        let cut = rows.len().saturating_sub(ROWS);
        Self {
            rows: rows.split_off(cut),
        }
    }

    /// The screen in `ansi`, a pane's text with its escape sequences as
    /// herdr reads it.
    pub fn parse(ansi: &str) -> Self {
        Self::new(crate::panes::scrollback::parse_ansi(ansi))
    }

    /// Pane `pane`'s screen, read through `io`.
    pub(crate) fn read(io: &mut impl super::drive::Pane, pane: &str) -> Result<Self, String> {
        Ok(Self::parse(&io.screen(pane, ROWS)?))
    }

    /// Its rows with their colours, in screen order.
    pub fn rows(&self) -> &[(String, Styled)] {
        &self.rows
    }

    pub fn into_rows(self) -> ChatRows {
        self.rows
    }

    /// Its rows' words, in screen order.
    pub fn texts(&self) -> Vec<&str> {
        self.rows.iter().map(|(text, _)| text.as_str()).collect()
    }

    /// Its last `n` rows that aren't empty, trimmed, last first: where an
    /// agent says its mode, model and effort, under its reply box.
    pub fn last(&self, n: usize) -> Vec<&str> {
        (self.rows.iter().rev())
            .map(|(text, _)| text.trim())
            .filter(|text| !text.is_empty())
            .take(n)
            .collect()
    }
}

/// The fewest rows a side panel's border runs down.
const PANEL_ROWS: usize = 8;

/// Cut off a panel the agent draws on the right of its screen, behind a
/// `│` many rows share (Claude's `/diff` panel, in a wide pane): read on,
/// each row would join the agent's words to the panel's. A table's `│`s
/// don't count: its rows start with a border of their own.
fn cut_side_panel(rows: &mut ChatRows) {
    let mut count = std::collections::HashMap::<usize, usize>::new();
    for (text, _) in rows.iter() {
        let first = text.trim_start().chars().next();
        if matches!(first, Some('│' | '├' | '┌' | '└' | '╭' | '╰' | '|')) {
            continue;
        }
        for (col, c) in text.chars().enumerate() {
            if c == '│' && col > 0 {
                *count.entry(col).or_default() += 1;
            }
        }
    }
    let Some((col, _)) = (count.into_iter())
        .filter(|&(_, n)| n >= PANEL_ROWS)
        .max_by_key(|&(col, n)| (n, col))
    else {
        return;
    };
    for (text, styles) in rows.iter_mut() {
        if text.chars().nth(col) != Some('│') {
            continue;
        }
        let kept = text.chars().take(col).collect::<String>();
        let kept = kept.trim_end();
        let end = kept.chars().count();
        styles.retain_mut(|(r, _)| {
            r.end = r.end.min(end);
            r.start < r.end
        });
        *text = kept.to_owned();
    }
}

/// What a screen says of its agent (`facts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreenFacts {
    /// The menu at its bottom that the agent waits on (`menu::menu`).
    pub waiting: Option<Menu>,
    /// The agent's own model or effort menu (`model_menu::read`).
    pub own_menu: Option<Menu>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    /// Whether it approves every tool itself: `on`, `off` or `unknown`.
    pub auto_approve: Option<String>,
    /// What the agent suggests the user says next.
    pub suggestion: Option<String>,
}

/// What `screen` says of its agent of `kind`; only the menu it waits on
/// for an agent of no kind gerdr knows.
pub fn facts(kind: Option<AgentKind>, screen: &Screen) -> ScreenFacts {
    let waiting = menu::menu(screen.rows());
    let Some(kind) = kind else {
        return ScreenFacts {
            waiting,
            ..ScreenFacts::default()
        };
    };
    let agent = integrations::of(kind);
    let said = |said: Option<&str>| Some(said?.trim().to_owned()).filter(|s| !s.is_empty());
    ScreenFacts {
        waiting,
        own_menu: super::model_menu::read(kind, screen),
        model: said(agent.model_on_screen(screen)),
        effort: said(agent.effort_on_screen(screen)),
        mode: agent.mode_shown(screen),
        auto_approve: said(agent.auto_approve_on_screen(screen)),
        suggestion: agent.suggestion(screen),
    }
}

/// What a chat's waiting panel shows while its agent waits: its screen's
/// rows, and the menu at their bottom (`ScreenFacts::waiting`), if any.
#[derive(Debug, PartialEq)]
pub struct Waiting {
    pub rows: ChatRows,
    pub menu: Option<Arc<Menu>>,
}

impl Waiting {
    /// The panel of `rows`, its menu read off them.
    pub fn of(rows: ChatRows) -> Self {
        Self {
            menu: menu::menu(&rows).map(Arc::new),
            rows,
        }
    }
}

/// What the shell does after a screen was taken into a chat (`apply`).
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Its agent waits on a menu herdr takes for idle: mark the agents
    /// again, and tell the user.
    Waits,
    /// That menu went: its agent, marked waiting, is idle again.
    WaitsNoMore,
    /// Its own model menu shows: the `/model` asked for was taken.
    MenuShown,
    /// Whether it approves every tool itself couldn't be read any more:
    /// its pane says why.
    AutoUnknown,
    /// Its screen couldn't be read; it is read again on herdr's next round.
    /// `quiet`: nothing waited on it but its mode or model.
    Unread { err: String, quiet: bool },
}

/// Take what a pane's screen says, as `read`, into its chat: its agent is
/// of `kind`, and herdr says its status is `status`.
///
/// A menu herdr doesn't see (Cursor's questions, its plan's) waits on the
/// user all the same; gone, the agent is idle again. An agent with a model
/// menu of its own gets its menu, model and effort. One not waiting gets
/// its mode, and its model till its chat names one. One whose turn ended
/// gets its suggestion; one waiting, the rows of its waiting panel.
pub fn apply(
    chat: &mut PaneChat,
    kind: Option<AgentKind>,
    mut status: Option<AgentStatus>,
    read: Result<Screen, String>,
) -> Vec<Effect> {
    use AgentStatus::{Blocked, Done, Idle};
    let mut effects = Vec::new();
    let screen = match read {
        Ok(screen) => screen,
        Err(err) => {
            let quiet = !matches!(status, Some(Idle | Done | Blocked));
            if matches!(status, Some(Idle | Done)) {
                // A failed read counts too, so a pane herdr can't read isn't
                // asked again every second for ever.
                chat.suggest_reads = chat.suggest_reads.saturating_add(1);
            }
            // The waiting panel keeps the rows it had.
            return vec![Effect::Unread { err, quiet }];
        }
    };
    let facts = facts(kind, &screen);
    let shows = facts.waiting.is_some();
    if shows && matches!(status, Some(Idle | Done)) {
        chat.screen_wait = true;
        effects.push(Effect::Waits);
        status = Some(Blocked);
    } else if !shows && chat.screen_wait {
        chat.screen_wait = false;
        effects.push(Effect::WaitsNoMore);
        status = Some(Idle);
    }
    if kind.is_some_and(|k| integrations::caps(k).model == ModelSwitch::OwnMenu) {
        if facts.own_menu.is_some() {
            effects.push(Effect::MenuShown);
        }
        if chat.list.is_none() && chat.picker.as_deref() != facts.own_menu.as_ref() {
            chat.picker = facts.own_menu.clone().map(Arc::new);
        }
        if facts.model.is_some() {
            chat.model.clone_from(&facts.model);
        }
        if facts.effort.is_some() {
            chat.effort.clone_from(&facts.effort);
        }
    }
    if status != Some(Blocked) && kind.is_some() {
        if facts.mode.is_some() {
            chat.mode = facts.mode;
        }
        let unknown = |state: &Option<String>| state.as_deref() == Some("unknown");
        if unknown(&facts.auto_approve) && !unknown(&chat.auto_approve) {
            effects.push(Effect::AutoUnknown);
        }
        // A row that doesn't say it (cut short) keeps what it last said.
        if facts.auto_approve.is_some() {
            chat.auto_approve = facts.auto_approve;
        }
        // Its model, till its chat names one: before its first message
        // (Cursor's), there is no chat yet.
        if chat.model.is_none() {
            chat.model = facts.model;
        }
    }
    match status {
        Some(Idle | Done) => {
            chat.suggest_reads = chat.suggest_reads.saturating_add(1);
            chat.suggestion = facts.suggestion;
        }
        Some(Blocked)
            if chat.waiting.as_ref().map(|w| w.rows.as_slice()) != Some(screen.rows()) =>
        {
            chat.waiting = Some(Arc::new(Waiting {
                menu: facts.waiting.map(Arc::new),
                rows: screen.into_rows(),
            }));
        }
        // Too late: its agent waits no more.
        _ => {}
    }
    effects
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts_of(kind: AgentKind, ansi: &str) -> ScreenFacts {
        facts(Some(kind), &Screen::parse(ansi))
    }

    #[test]
    fn a_screen_keeps_its_last_rows_but_the_empty_ones_at_its_bottom() {
        let text: String = (1..=70).map(|n| format!("row {n}\n")).collect();
        let screen = Screen::parse(&format!("{text}\n  \n"));
        assert_eq!(screen.rows().len(), ROWS);
        assert_eq!(screen.texts()[0], "row 11");
        assert_eq!(screen.last(2), ["row 70", "row 69"]);
        let screen = Screen::parse("  a  \n\n  b\n\n");
        assert_eq!(
            screen.last(8),
            ["b", "a"],
            "trimmed, the empty ones left out"
        );
    }

    #[test]
    fn a_side_panel_on_the_right_is_cut_off_but_a_table_stays() {
        let panel: String = (0..PANEL_ROWS)
            .map(|n| format!("Do you want to proceed? {n}   │ 3460 + }});\n"))
            .collect();
        let screen = Screen::parse(&format!("{panel}❯ 1. Yes\n  2. No\n"));
        assert_eq!(screen.texts()[0], "Do you want to proceed? 0");
        assert_eq!(screen.texts()[PANEL_ROWS], "❯ 1. Yes");
        let table: String = (0..PANEL_ROWS).map(|_| "│ a   │ b   │\n").collect();
        let screen = Screen::parse(&table);
        assert_eq!(screen.texts()[0], "│ a   │ b   │");
        let screen = Screen::parse(include_str!("fixtures/screen/claude-diff-panel.ansi"));
        assert!(
            screen
                .texts()
                .iter()
                .all(|row| !row.contains("/diff to close")),
            "Claude's /diff panel, read off a live pane, is cut off"
        );
    }

    #[test]
    fn claudes_screen_says_its_mode_and_its_suggestion() {
        let facts = facts_of(
            AgentKind::Claude,
            include_str!("fixtures/screen/claude-idle.ansi"),
        );
        assert_eq!(facts.mode.as_deref(), Some("Plan"));
        assert_eq!(facts.suggestion.as_deref(), Some("commit this"));
        assert_eq!((facts.waiting, facts.own_menu), (None, None));
    }

    #[test]
    fn cursors_model_is_the_row_over_its_folder_whatever_lies_under_it() {
        let ansi = include_str!("fixtures/screen/cursor-idle.ansi");
        let facts = facts_of(AgentKind::Cursor, ansi);
        assert_eq!(facts.model.as_deref(), Some("Composer 2.5 Fast"));
        assert_eq!(facts.mode.as_deref(), Some("Plan"));
        // Blank rows under it, indented rows: the row over the folder still.
        let padded = format!("{ansi}\n\n   \n");
        assert_eq!(facts_of(AgentKind::Cursor, &padded), facts);
    }

    #[test]
    fn each_agents_model_and_effort_read_off_its_screen() {
        let idle = |kind, ansi| {
            let facts = facts_of(kind, ansi);
            (facts.model, facts.effort)
        };
        let codex = include_str!("fixtures/model_menu/codex-idle.ansi");
        assert_eq!(
            idle(AgentKind::Codex, codex).0.as_deref(),
            Some("GPT-6.2-Astra")
        );
        let oc = include_str!("fixtures/model_menu/oc-idle.ansi");
        assert_eq!(
            idle(AgentKind::OpenCode, oc),
            (Some("GPT-5.6 Sol OpenAI".into()), Some("high".into()))
        );
        let pi = include_str!("fixtures/model_menu/pi-idle.ansi");
        assert_eq!(
            idle(AgentKind::Pi, pi),
            (Some("claude-opus-5-5".into()), Some("medium".into()))
        );
        let agy = include_str!("fixtures/model_menu/agy-idle.ansi");
        assert_eq!(
            idle(AgentKind::Antigravity, agy).0.as_deref(),
            Some("Gemini 4 Hydrogen")
        );
    }

    #[test]
    fn an_agents_own_menu_reads_while_it_shows_and_not_as_a_waiting_one() {
        for (kind, ansi) in [
            (
                AgentKind::Codex,
                include_str!("fixtures/model_menu/codex.ansi"),
            ),
            (
                AgentKind::OpenCode,
                include_str!("fixtures/model_menu/oc.ansi"),
            ),
            (
                AgentKind::Pi,
                include_str!("fixtures/model_menu/pi-few.ansi"),
            ),
            (
                AgentKind::Antigravity,
                include_str!("fixtures/model_menu/agy.ansi"),
            ),
        ] {
            let facts = facts_of(kind, ansi);
            let menu = facts.own_menu.expect("its own menu");
            assert!(menu.arrows && menu.choices[0].n == 1, "{kind:?}");
        }
        let idle = facts_of(
            AgentKind::Codex,
            include_str!("fixtures/model_menu/codex-idle.ansi"),
        );
        assert_eq!(idle.own_menu, None);
    }

    #[test]
    fn an_agent_of_no_kind_known_shows_only_the_menu_it_waits_on() {
        let screen = Screen::parse("Allow it?\n❯ 1. Yes\n  2. No\n");
        let facts = facts(None, &screen);
        assert!(facts.waiting.is_some());
        assert_eq!(
            facts,
            ScreenFacts {
                waiting: facts.waiting.clone(),
                ..ScreenFacts::default()
            }
        );
    }

    const ASKS: &str = "Allow it?\n❯ 1. Yes\n  2. No\n";

    #[test]
    fn a_menu_herdr_takes_for_idle_waits_till_it_goes() {
        let mut chat = PaneChat::default();
        let idle = Some(AgentStatus::Idle);
        let asks = Ok(Screen::parse(ASKS));
        let effects = apply(&mut chat, Some(AgentKind::Cursor), idle, asks);
        assert_eq!(effects, [Effect::Waits]);
        assert!(chat.screen_wait);
        let waiting = chat.waiting.as_ref().expect("its panel");
        assert_eq!(waiting.rows.len(), 3);
        assert!(waiting.menu.is_some(), "read once, for the painter");
        assert_eq!(chat.mode, None, "a menu covers its mode");
        // herdr still says idle; the menu went.
        let gone = Ok(Screen::parse(include_str!(
            "fixtures/screen/cursor-idle.ansi"
        )));
        let effects = apply(&mut chat, Some(AgentKind::Cursor), idle, gone);
        assert_eq!(effects, [Effect::WaitsNoMore]);
        assert!(!chat.screen_wait);
        assert_eq!(chat.mode.as_deref(), Some("Plan"));
        assert_eq!(chat.suggest_reads, 1);
    }

    #[test]
    fn an_acp_hosts_status_row_says_whether_its_agent_auto_approves() {
        let mut chat = PaneChat::default();
        let row = |auto: &str| {
            Ok(Screen::parse(&format!(
                "done\r\n── ACP · Agent · grok-4.7 · idle · auto-approve {auto}\r\n"
            )))
        };
        let idle = Some(AgentStatus::Idle);
        let kind = Some(AgentKind::CursorAcp);
        assert_eq!(apply(&mut chat, kind, idle, row("on")), []);
        assert_eq!(chat.auto_approve.as_deref(), Some("on"));
        // Unread: the shell says so once.
        assert_eq!(
            apply(&mut chat, kind, idle, row("unknown")),
            [Effect::AutoUnknown]
        );
        assert_eq!(apply(&mut chat, kind, idle, row("unknown")), []);
        // A row cut short in a narrow pane keeps what it last said.
        let cut = Ok(Screen::parse(
            "done\r\n── ACP · Agent · grok-4.7 · idle · auto-approve\r\n",
        ));
        assert_eq!(apply(&mut chat, kind, idle, cut), []);
        assert_eq!(chat.auto_approve.as_deref(), Some("unknown"));
        // An agent that can't has none.
        assert_eq!(
            facts_of(AgentKind::CursorAcp, "done\r\n").auto_approve,
            None
        );
    }

    #[test]
    fn an_agents_own_menu_is_its_picker_but_over_gerdrs_list() {
        let mut chat = PaneChat::default();
        let menu = || {
            Ok(Screen::parse(include_str!(
                "fixtures/model_menu/codex.ansi"
            )))
        };
        let working = Some(AgentStatus::Working);
        let effects = apply(&mut chat, Some(AgentKind::Codex), working, menu());
        assert_eq!(effects, [Effect::MenuShown]);
        assert!(chat.picker.is_some());
        let mut listed = PaneChat {
            list: Some(crate::chat::pick::List::new(
                crate::chat::pick::What::Model,
                Vec::new(),
                None,
            )),
            ..PaneChat::default()
        };
        apply(&mut listed, Some(AgentKind::Codex), working, menu());
        assert_eq!(listed.picker, None);
    }

    #[test]
    fn the_screens_model_stands_in_till_the_chat_names_one() {
        let screen = || {
            Ok(Screen::parse(include_str!(
                "fixtures/screen/cursor-idle.ansi"
            )))
        };
        let working = Some(AgentStatus::Working);
        let mut chat = PaneChat::default();
        apply(&mut chat, Some(AgentKind::Cursor), working, screen());
        assert_eq!(chat.model.as_deref(), Some("Composer 2.5 Fast"));
        chat.model = Some("GPT-5.2".into());
        apply(&mut chat, Some(AgentKind::Cursor), working, screen());
        assert_eq!(chat.model.as_deref(), Some("GPT-5.2"));
    }

    #[test]
    fn an_unread_screen_counts_as_a_suggestion_read_and_keeps_the_panel() {
        let mut chat = PaneChat {
            waiting: Some(Arc::new(Waiting::of(Screen::parse(ASKS).into_rows()))),
            ..PaneChat::default()
        };
        let err = || Err::<Screen, _>("gone".to_owned());
        let effects = apply(&mut chat, None, Some(AgentStatus::Idle), err());
        let loud = Effect::Unread {
            err: "gone".into(),
            quiet: false,
        };
        assert_eq!(effects, [loud]);
        assert_eq!(chat.suggest_reads, 1);
        let effects = apply(&mut chat, None, Some(AgentStatus::Working), err());
        assert_eq!(
            effects,
            [Effect::Unread {
                err: "gone".into(),
                quiet: true
            }]
        );
        assert!(chat.waiting.is_some());
    }

    #[test]
    fn claudes_suggestion_shows_once_its_turn_ended() {
        let mut chat = PaneChat::default();
        let screen = || {
            Ok(Screen::parse(include_str!(
                "fixtures/screen/claude-idle.ansi"
            )))
        };
        apply(
            &mut chat,
            Some(AgentKind::Claude),
            Some(AgentStatus::Working),
            screen(),
        );
        assert_eq!(chat.suggestion, None);
        apply(
            &mut chat,
            Some(AgentKind::Claude),
            Some(AgentStatus::Done),
            screen(),
        );
        assert_eq!(chat.suggestion.as_deref(), Some("commit this"));
    }
}

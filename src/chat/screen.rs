//! One read of an agent pane's screen (`Screen`), and what the agent's
//! integration reads off it (`ScreenFacts`): the menu it waits on, its own
//! model or effort menu, the model, effort and mode it says it is on, and
//! what it suggests saying next. The desktop chat, the agent driver and
//! the phone read them all here, so each agent's rows have one shape.

use super::menu::{self, Menu};
use crate::{ChatRows, agents::integrations, ai_work::AgentKind, panes::scrollback::Styled};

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
        suggestion: agent.suggestion(screen),
    }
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
}

//! Chat offers: what one agent pane's chat offers right now (`of`). Its
//! modes, models and effort levels with the one it is on, its compact
//! line, its Auto-approve and its context, worked out once from what its
//! transcript and its screen said (`Said`). The desktop chat and the phone
//! show it; the agent driver acts only on what it offers.
//!
//! Which one it is on goes by how the agent switches it: an agent with a
//! menu of its own says it on its screen; one that takes a typed line says
//! it in its transcript, its screen filling in. A pick made here shows
//! till either says something new, or its switch fails.

use crate::{
    agents::integrations::{self, ModelSwitch},
    ai_work::{AgentKind, context::Context},
    features::stages::models::Offer,
};

use super::{commands, mode, model, screen::ScreenFacts};

/// What a pane's transcript says, as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub context: Option<Context>,
}

/// What a pane's screen last said: a row cut short keeps what it said
/// before.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    /// `on`, `off` or `unknown`; none for an agent that can't.
    pub auto_approve: Option<String>,
}

/// What was picked here and not said back yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
}

/// Everything said of one pane's agent that its offers are worked out
/// from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub told: Told,
    pub shown: Shown,
    pub picked: Picked,
}

impl Said {
    /// Take its transcript's read `told`; `other`: another chat than the
    /// last (another agent, a new session), whose model and effort aren't
    /// the last one's. A pick goes once the transcript names one again,
    /// even the old one: a switch turned down says the model it kept.
    pub fn told(&mut self, told: Told, other: bool) {
        let was = std::mem::take(&mut self.told);
        if other || told.model.is_some() {
            self.picked.model = None;
        }
        if other || told.effort.is_some() {
            self.picked.effort = None;
        }
        self.told = Told {
            model: told.model.or(was.model.filter(|_| !other)),
            effort: told.effort.or(was.effort.filter(|_| !other)),
            context: told.context,
        };
    }

    /// Its chat went (a new session not written yet) or can't be read.
    pub fn told_none(&mut self) {
        self.told = Told::default();
    }

    /// Take what its screen says, `facts`; `covered`: a menu covers it,
    /// so only its own model menu's model and effort are taken. Whether
    /// its Auto-approve became unknown just now. What the screen doesn't
    /// say keeps what it last said; a pick goes once it says something new.
    pub fn shown(&mut self, facts: &ScreenFacts, covered: bool) -> bool {
        let s = &mut self.shown;
        newer(&mut self.picked.model, &s.model, &facts.model);
        newer(&mut self.picked.effort, &s.effort, &facts.effort);
        keep_said(&mut s.model, &facts.model);
        keep_said(&mut s.effort, &facts.effort);
        if covered {
            return false;
        }
        newer(&mut self.picked.mode, &s.mode, &facts.mode);
        keep_said(&mut s.mode, &facts.mode);
        let unknown = |state: &Option<String>| state.as_deref() == Some("unknown");
        let went = unknown(&facts.auto_approve) && !unknown(&s.auto_approve);
        keep_said(&mut s.auto_approve, &facts.auto_approve);
        went
    }
}

/// `was` takes `now` when it says something.
fn keep_said(was: &mut Option<String>, now: &Option<String>) {
    if now.is_some() {
        was.clone_from(now);
    }
}

/// Drop `picked` when `now` says something other than `was`.
fn newer(picked: &mut Option<String>, was: &Option<String>, now: &Option<String>) {
    if now.is_some() && now != was {
        *picked = None;
    }
}

/// Something to step through, and the one it is on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub list: Vec<String>,
    pub on: Option<String>,
}

/// Something switched, how, what to (`Offers::listed`) and the one it is
/// on.
#[derive(Clone, Debug, PartialEq)]
pub struct Switch<T> {
    pub how: ModelSwitch,
    pub list: Vec<T>,
    pub on: Option<String>,
}

/// What one pane's chat offers right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Offers {
    pub modes: Choice,
    pub models: Switch<Offer>,
    /// Effort levels, as `effort::LEVELS` names them; `on` as said.
    pub efforts: Switch<&'static str>,
    /// The line that compacts its context.
    pub compact: Option<String>,
    pub auto_approve: Option<String>,
    pub context: Option<Context>,
}

/// What the chat of agent `kind` offers, by what was `said` of it. Its
/// lists of models and effort levels come with `Offers::listed`.
pub fn of(kind: AgentKind, said: &Said) -> Offers {
    let caps = integrations::caps(kind);
    let (told, shown, picked) = (&said.told, &said.shown, &said.picked);
    let on = |how: ModelSwitch, told: &Option<String>, shown: &Option<String>| {
        let (first, then) = match how {
            ModelSwitch::OwnMenu => (shown, told),
            _ => (told, shown),
        };
        first.clone().or_else(|| then.clone())
    };
    let mode = picked.mode.clone().or_else(|| shown.mode.clone());
    Offers {
        modes: Choice {
            list: match caps.modes {
                true => mode::offered(kind, mode.as_deref()),
                false => Vec::new(),
            },
            on: mode,
        },
        models: Switch {
            how: caps.model,
            list: Vec::new(),
            on: (picked.model.clone()).or_else(|| on(caps.model, &told.model, &shown.model)),
        },
        efforts: Switch {
            how: caps.effort,
            list: Vec::new(),
            on: (picked.effort.clone()).or_else(|| on(caps.effort, &told.effort, &shown.effort)),
        },
        compact: commands::compact_line(kind),
        auto_approve: shown.auto_approve.clone(),
        context: told.context,
    }
}

impl Offers {
    /// With its lists: the models of `listed` (those read from its CLI)
    /// it takes, its own choice first, for one switched by a typed line;
    /// and the levels `efforts` gives for the model it is on (the agent's
    /// `efforts`, which may read its files).
    pub fn listed(
        mut self,
        kind: AgentKind,
        listed: &[Offer],
        efforts: impl FnOnce(Option<&str>) -> Vec<&'static str>,
    ) -> Self {
        if self.models.how.typed() {
            let agent = integrations::of(kind);
            self.models.list = agent
                .own_model()
                .into_iter()
                .chain(model::offers(kind, listed))
                .collect();
        }
        if self.efforts.how != ModelSwitch::None {
            self.efforts.list = efforts(self.models.on.as_deref());
        }
        self
    }

    /// The id among its models of the one it is on.
    pub fn model_id(&self) -> Option<String> {
        model::picked(&self.models.list, self.models.on.as_deref()?)
    }

    /// The level among its efforts nearest `want`, for an agent that
    /// refuses one its model lacks.
    pub fn effort_fit<'a>(&self, want: &'a str) -> &'a str {
        integrations::effort::fit(want, &self.efforts.list).unwrap_or(want)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    fn told(model: &str) -> Told {
        Told {
            model: s(model),
            ..Told::default()
        }
    }

    fn screen(model: &str, effort: &str) -> ScreenFacts {
        ScreenFacts {
            model: s(model),
            effort: s(effort),
            ..ScreenFacts::default()
        }
    }

    #[test]
    fn the_one_it_is_on_goes_by_how_it_switches() {
        let mut said = Said::default();
        said.told(
            Told {
                model: s("claude-opus-5-5"),
                effort: s("high"),
                context: None,
            },
            false,
        );
        said.shown(&screen("Sonnet 5.5", "low"), false);
        // Typed: its transcript, then its screen.
        let claude = of(AgentKind::Claude, &said);
        assert_eq!(claude.models.how, ModelSwitch::Typed);
        assert_eq!(claude.models.on, s("claude-opus-5-5"));
        assert_eq!(claude.efforts.on, s("high"));
        // Own menu: its screen.
        let codex = of(AgentKind::Codex, &said);
        assert_eq!(codex.models.how, ModelSwitch::OwnMenu);
        assert_eq!(codex.models.on, s("Sonnet 5.5"));
        assert_eq!(codex.efforts.on, s("low"));
        // Typed with a transcript silent on it: its screen fills in.
        said.told(Told::default(), true);
        assert_eq!(of(AgentKind::Claude, &said).models.on, s("Sonnet 5.5"));
        // None: nothing to list.
        let plain = of(AgentKind::Unknown, &said).listed(AgentKind::Unknown, &[], |_| vec!["low"]);
        assert_eq!(plain.models.how, ModelSwitch::None);
        assert!(plain.efforts.list.is_empty() && plain.modes.list.is_empty());
    }

    #[test]
    fn a_pick_shows_till_its_chat_names_a_model_or_its_screen_a_new_one() {
        let mut said = Said::default();
        said.told(told("claude-opus-5-5"), false);
        said.picked.model = s("Sonnet");
        said.told(Told::default(), false);
        assert_eq!(of(AgentKind::Claude, &said).models.on, s("Sonnet"));
        said.told(told("claude-sonnet-5-5"), false);
        assert_eq!(said.picked.model, None);
        assert_eq!(
            of(AgentKind::Claude, &said).models.on,
            s("claude-sonnet-5-5")
        );
        // A switch turned down: "Kept model as" the old one.
        said.picked.model = s("Opus");
        said.told(told("claude-sonnet-5-5"), false);
        assert_eq!(
            of(AgentKind::Claude, &said).models.on,
            s("claude-sonnet-5-5")
        );
        // Its screen saying a new mode takes the mode's pick.
        said.picked.mode = s("Plan");
        let mode = |m: &str| ScreenFacts {
            mode: s(m),
            ..ScreenFacts::default()
        };
        said.shown(&mode("Default"), false);
        assert_eq!(said.picked.mode, None);
        // A menu over the screen leaves its mode be.
        said.picked.mode = s("Plan");
        said.shown(&mode("Auto"), true);
        assert_eq!(of(AgentKind::Claude, &said).modes.on, s("Plan"));
    }

    #[test]
    fn a_row_cut_short_keeps_what_it_last_said() {
        let mut said = Said::default();
        let auto = |a: Option<&str>| ScreenFacts {
            auto_approve: a.map(str::to_owned),
            ..ScreenFacts::default()
        };
        assert!(!said.shown(&auto(Some("on")), false));
        assert!(said.shown(&auto(Some("unknown")), false), "once");
        assert!(!said.shown(&auto(Some("unknown")), false));
        said.shown(&auto(None), false);
        assert_eq!(of(AgentKind::CursorAcp, &said).auto_approve, s("unknown"));
        // The transcript's model stays while a read says none, but not into
        // another chat.
        said.told(told("gpt-5.2"), false);
        said.told(Told::default(), false);
        assert_eq!(said.told.model, s("gpt-5.2"));
        said.told(Told::default(), true);
        assert_eq!(said.told.model, None);
    }

    #[test]
    fn listed_models_and_their_id() {
        let listed = [Offer {
            id: "opus".into(),
            name: "Opus 5.5".into(),
        }];
        let mut said = Said::default();
        said.told(told("Opus 5.5"), false);
        let offers =
            of(AgentKind::Claude, &said).listed(AgentKind::Claude, &listed, |_| Vec::new());
        assert_eq!(offers.models.list[0].id, "default", "its own choice first");
        assert_eq!(offers.model_id(), s("opus"));
    }

    #[test]
    fn models_are_offered_for_an_agent_switched_by_a_typed_line_only() {
        let said = Said::default();
        let models = |kind| {
            of(kind, &said)
                .listed(kind, &[], |_| Vec::new())
                .models
                .list
        };
        assert!(models(AgentKind::Pi).is_empty(), "its own menu");
        let claude = models(AgentKind::Claude);
        assert_eq!(claude[0].id, "default");
        assert!(claude.iter().any(|m| m.id == "opus"));
        let cursor = [Offer {
            id: "gpt-5.2".into(),
            name: "GPT-5.2".into(),
        }];
        let listed =
            of(AgentKind::Cursor, &said).listed(AgentKind::Cursor, &cursor, |_| Vec::new());
        assert_eq!(listed.models.list, cursor);
        // Cursor over ACP: no transcript names it; its status row says.
        let screen = super::super::screen::Screen::parse("› hi\n── ACP · Agent · gpt-5.2 · idle\n");
        let mut said = Said::default();
        said.shown(
            &super::super::screen::facts(Some(AgentKind::CursorAcp), &screen),
            false,
        );
        let acp =
            of(AgentKind::CursorAcp, &said).listed(AgentKind::CursorAcp, &cursor, |_| Vec::new());
        assert_eq!(acp.models.on, s("gpt-5.2"));
        assert_eq!(acp.model_id(), s("gpt-5.2"));
    }

    /// 21d73eb1: agy refused `/effort max` on a model without it.
    #[test]
    fn an_effort_is_fitted_to_the_levels_of_the_model_it_is_on() {
        let mut said = Said::default();
        said.shown(&screen("Gemini 4 Flash", "high"), false);
        let offers = of(AgentKind::Antigravity, &said).listed(AgentKind::Antigravity, &[], |m| {
            assert_eq!(m, Some("Gemini 4 Flash"));
            vec!["low", "medium", "high", "xhigh"]
        });
        assert_eq!(offers.efforts.how, ModelSwitch::Typed);
        assert_eq!(offers.effort_fit("max"), "xhigh");
        assert_eq!(offers.effort_fit("low"), "low");
    }
}

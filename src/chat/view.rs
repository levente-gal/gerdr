//! The chat in gerdr: flipping a pane between its chat and its screen,
//! the chat's keys, pointer and scrolling, and what it sends to the agent.
//!
//! A pane shows its chat while it was asked to (`PaneChat::shown`) and herdr
//! still finds an agent in it: one that quit leaves its shell, and the
//! screen shows again. The chats of the shown tab are followed by the tail
//! thread; hidden ones (Screen, or a tab out of sight) are not, and are
//! read again once shown (`chats_sync`).

#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
pub(crate) use desktop::{chat_mut, chat_of};

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use xkeysym::Keysym;

use super::{
    ChatFocus, Event, Item, PaneChat, Reading,
    btw::{self, Follow, Side, SideState},
    commands::{self, Command, Slash},
    drive::{Act, Done, Facts, Menu as OwnMenu},
    files,
    live::{Answers, AskReply, Choice, PendingAsk, Question},
    mode, model,
    offers::{self, Offers},
    pick,
    questions::Card,
    rows::rows,
};
use crate::features::lower_first;
use crate::{
    ChatRows,
    agents::integrations::{ModelSwitch, caps},
    ai_work::AgentKind,
    chrome::{self, CardHit, ChatHit, ChatView, WaitKey},
    keys::ModifiersState,
    panes::herdr::{AgentInfo, AgentSession, AgentStatus, Herdr},
    text::markdown::{DocBlock, ItemMark, Styled},
    ui::{
        key_table::{self, Binding},
        scroll::{Bounds, Motion, NOTCH_PX, Scroll},
        text_field::{self, TextField},
    },
};

/// How often a pane's screen (`screen::Screen`) is read again while its
/// agent waits, at most.
const WAITING_EVERY: Duration = Duration::from_secs(1);
/// How many of a pane's last rows are read for a side question's panel:
/// Cursor draws its answer into the chat, as long as it is.
const SIDE_ROWS: usize = 200;
/// How often they are read while a side question is followed.
const SIDE_EVERY: Duration = Duration::from_millis(300);
/// How many reads in a row may fail before it gives up.
const SIDE_MISSES: u32 = 10;
/// How often a chat's screen is read for its agent's mode otherwise: the
/// agent changes it by itself too (Claude leaving plan mode).
const MODE_EVERY: Duration = Duration::from_secs(3);
/// How long an agent's model menu may take to show once `/model` went: its
/// screen is read often till then.
const MENU_TAKES: Duration = Duration::from_secs(5);
/// When the screen is first read for it: OpenCode's dialog showed in
/// under half a second.
const MENU_SHOWS: Duration = Duration::from_millis(400);

/// What goes to an agent's model menu from its chat's keys.
#[derive(Debug)]
enum Press<'a> {
    /// A key, by herdr's name.
    Key(&'static str),
    /// Letters typed.
    Text(&'a str),
}
/// How many times, `WAITING_EVERY` apart, an idle Claude Code's screen is
/// read for its suggestion before gerdr gives up until its next turn: it
/// comes a few seconds after the turn, or never when it is turned off.
pub(super) const SUGGEST_READS: u8 = 20;

impl PaneChat {
    /// A chat asked for the first time: shown, following its bottom, with an
    /// empty reply of lines.
    pub(crate) fn opened() -> Box<Self> {
        Box::new(Self {
            shown: true,
            stick: true,
            draft: TextField::multiline(""),
            ..Default::default()
        })
    }
}

/// Show a pane's chat the first time, then flip it between chat and screen;
/// all else it holds is kept, so the next flip is instant.
fn flip(chat: &mut Option<Box<PaneChat>>) {
    match chat {
        Some(chat) => chat.shown = !chat.shown,
        None => *chat = Some(PaneChat::opened()),
    }
}

/// A key of the chat's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListKey {
    Next,
    Previous,
    Fold,
    Top,
    Bottom,
    /// A page up (-1) or down (1).
    Page(i8),
    Copy,
    Compose,
    /// Fill the reply with what the agent suggests saying next.
    Suggested,
}

/// A key of the chat's reply box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ComposerKey {
    Send,
    /// Send the other way: plain where Send compacts first, else compact
    /// and send (`compact_send`).
    SendOther,
    Newline,
    /// Back to the list, the reply kept as a draft.
    Back,
    Discard,
    /// Fill the empty reply with what the agent suggests saying next.
    Suggested,
}

/// A key of the `/` menu over the reply box, while it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlashKey {
    Next,
    Previous,
    /// Fill the reply with the command picked, to add to it.
    Fill,
    /// Send the command picked.
    Run,
    Close,
}

/// A key of the ask's card, while its agent waits on the chat's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AskKey {
    Answer(AskReply),
    /// Show or fold what it would run.
    Input,
}

/// The ask card's keys: they come before the list's and the reply box's
/// (`docs/ux-conventions.md`: Ctrl+Enter / Ctrl+Shift+Enter approve and
/// send back).
const ASK_KEYS: &[Binding<(), AskKey>] = &[
    Binding {
        chord: "Ctrl+Enter",
        does: |_| Some(AskKey::Answer(AskReply::Allow)),
        footer: true,
        f1: "allow what the agent asks to run",
    },
    Binding {
        chord: "Ctrl+Shift+Enter",
        does: |_| Some(AskKey::Answer(AskReply::Deny)),
        footer: true,
        f1: "deny what the agent asks to run",
    },
    Binding {
        chord: "Alt+Shift+I",
        does: |_| Some(AskKey::Input),
        footer: true,
        f1: "show or fold what the agent would run",
    },
];

/// Alt+Shift+1…9: the ask's choice at that place on its card, from the
/// left (`chrome::choice_order`); `ctx` is how many it has.
const CHOICE_KEYS: &[Binding<usize, usize>] = &[
    Binding {
        chord: "Alt+Shift+1",
        does: |n| (*n > 0).then_some(0),
        footer: false,
        f1: "pick the agent's own answer by its place on the ask's card",
    },
    key_table::alias("Alt+Shift+2", |n| (*n > 1).then_some(1)),
    key_table::alias("Alt+Shift+3", |n| (*n > 2).then_some(2)),
    key_table::alias("Alt+Shift+4", |n| (*n > 3).then_some(3)),
    key_table::alias("Alt+Shift+5", |n| (*n > 4).then_some(4)),
    key_table::alias("Alt+Shift+6", |n| (*n > 5).then_some(5)),
    key_table::alias("Alt+Shift+7", |n| (*n > 6).then_some(6)),
    key_table::alias("Alt+Shift+8", |n| (*n > 7).then_some(7)),
    key_table::alias("Alt+Shift+9", |n| (*n > 8).then_some(8)),
];

/// The place in `choices` Allow or Deny picks, as the ACP host does: the
/// first that allows (once, before always), or rejects.
fn choice_of(choices: &[Choice], reply: AskReply) -> Option<usize> {
    let kinds = match reply {
        AskReply::Choice(i) => return Some(i).filter(|&i| i < choices.len()),
        AskReply::Allow => ["allow_once", "allow_always"],
        AskReply::Deny | AskReply::Pass => ["reject_once", "reject_always"],
    };
    (kinds.iter()).find_map(|kind| choices.iter().position(|c| c.kind == *kind))
}

/// The footer's hints of `ask`'s card's keys, its input shown (`open`) or
/// not: Allow and Deny in their buttons' words (checklist K3), and where
/// the agent names its own answers, each in its button's words.
fn ask_footer(ask: &PendingAsk, open: bool, what: &str) -> Vec<(String, String)> {
    let choices = &ask.choices;
    let said = |reply: AskReply| match choice_of(choices, reply) {
        Some(i) if !choices.is_empty() => lower_first(&chrome::choice_label(&choices[i].label)),
        _ => (chrome::ASK_BUTTONS.iter())
            .find(|(h, _)| *h == ChatHit::Answer(reply))
            .map_or("", |(_, label)| label)
            .to_lowercase(),
    };
    let mut hints: Vec<(String, String)> = (key_table::hints(ASK_KEYS, &(), |k| match k {
        AskKey::Answer(reply) => said(*reply),
        AskKey::Input if open => format!("fold {what}"),
        AskKey::Input => format!("show {what}"),
    })
    .into_iter())
    .map(|(chord, said)| (chord.to_owned(), said))
    .collect();
    let order = chrome::choice_order(choices);
    let picks = (CHOICE_KEYS.iter().zip(order)).map(|(b, i)| {
        let label = lower_first(&chrome::choice_label(&choices[i].label));
        (b.chord.to_owned(), label)
    });
    hints.extend(picks);
    hints
}

/// The key that opens a plan's review (`docs/ux-conventions.md`:
/// Ctrl+Shift+O opens the selected row's page): the picked plan card's, or
/// the plan its agent waits on.
const PLAN_KEYS: &[Binding<(), ()>] = &[Binding {
    chord: "Ctrl+Shift+O",
    does: |_| Some(()),
    footer: true,
    f1: "review the plan: comment on it and send it back",
}];

/// The plan item whose review Ctrl+Shift+O opens in `chat`: the picked
/// row's, in the list, else the plan its agent waits on (`ask`, its card's).
fn review_target(chat: &PaneChat, ask: Option<&PendingAsk>) -> Option<String> {
    let plan = |item: &Item| match item {
        Item::Plan { id, .. } => Some(id.clone()),
        _ => None,
    };
    let shown = rows(&chat.items, &chat.unfolded);
    let picked = (chat.picked.filter(|_| chat.focus == ChatFocus::List))
        .and_then(|i| shown.get(i)?.item(&chat.items))
        .and_then(plan);
    picked.or_else(|| crate::chat::plan_review::asked_plan(chat, ask).map(str::to_owned))
}

/// Open the plan card `chat`'s plan ask is on in the list and pick it,
/// folding the ask's peek: the list has the room the waiting panel lacks.
/// The card's row, to scroll to; `None` and nothing changed without one.
fn show_plan(chat: &mut PaneChat, ask: Option<&PendingAsk>) -> Option<usize> {
    let asked = crate::chat::plan_review::asked_plan(chat, ask)?.to_owned();
    let shown = rows(&chat.items, &chat.unfolded);
    let i = (shown.iter()).rposition(
        |row| matches!(row.item(&chat.items), Some(Item::Plan { id, .. }) if *id == asked),
    )?;
    if let Some(id) = shown[i].fold_key(&chat.items) {
        chat.unfolded.insert(id);
    }
    if let Some(ask) = ask {
        chat.unfolded.insert(chrome::ask_key(&ask.ask));
    }
    chat.picked = Some(i);
    chat.focus = ChatFocus::List;
    Some(i)
}

/// A key of the questions' card, while it has the keys (the list's place).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardKey {
    /// Next, or Submit on the last question.
    Go,
    /// Answer in terminal.
    Pass,
    /// From Other's words back to the options.
    Back,
    /// Pick or tick the row the keys are on.
    Pick,
    Down,
    Up,
    /// The question before or after.
    Before,
    After,
}

/// Where the questions' card stands, for its keys.
struct CardCtx {
    /// Several questions, Several picks, the last question shown.
    many: bool,
    multi: bool,
    last: bool,
    /// The keys are on Other: what they type is its words.
    other: bool,
    /// Its words aren't empty: Space is one of them.
    typing: bool,
}

/// The questions' card's keys: they come before the list's (Up, Down,
/// Space, Enter are the card's while it shows), never the reply box's.
const CARD_KEYS: &[Binding<CardCtx, CardKey>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(CardKey::Go),
        footer: true,
        f1: "go to the next question; on the last, submit the answers",
    },
    Binding {
        chord: "Space",
        does: |c| (!c.typing).then_some(CardKey::Pick),
        footer: true,
        f1: "pick the option the keys are on (tick it, where several go)",
    },
    Binding {
        chord: "Up",
        does: |_| Some(CardKey::Up),
        footer: true,
        f1: "go to the option above",
    },
    Binding {
        chord: "Down",
        does: |_| Some(CardKey::Down),
        footer: true,
        f1: "go to the option below",
    },
    Binding {
        chord: "Left",
        does: |c| (c.many && !c.other).then_some(CardKey::Before),
        footer: true,
        f1: "show the question before",
    },
    Binding {
        chord: "Right",
        does: |c| (c.many && !c.other).then_some(CardKey::After),
        footer: true,
        f1: "show the next question",
    },
    Binding {
        chord: "Esc",
        does: |c| {
            Some(if c.other {
                CardKey::Back
            } else {
                CardKey::Pass
            })
        },
        footer: true,
        f1: "give the questions back to the agent's own menu (from Other: back to the options)",
    },
];

/// The digits picking the card's options, hinted as one (they type into
/// Other while the keys are on it).
const CARD_DIGITS: &str = "1–9";

fn card_ctx(card: &Card, qs: &[Question]) -> CardCtx {
    let other = card.on_other(qs);
    CardCtx {
        many: qs.len() > 1,
        multi: qs.get(card.at).is_some_and(|q| q.multi),
        last: card.at + 1 >= qs.len(),
        other,
        typing: other && card.other.get(card.at).is_some_and(|f| !f.is_empty()),
    }
}

/// The footer's hints of the questions' card's keys, Next / Submit and
/// Answer in terminal in their buttons' words (checklist K3).
fn card_footer(card: &Card, ask: &PendingAsk) -> Vec<(String, String)> {
    let mut card = card.clone();
    card.sync(ask);
    let ctx = card_ctx(&card, &ask.questions);
    let [go, pass] = chrome::question_buttons(ctx.last).map(|(_, label)| label.to_lowercase());
    let pick = if ctx.multi { "tick" } else { "pick" };
    let mut hints = key_table::hints(CARD_KEYS, &ctx, |k| match k {
        CardKey::Go => go.clone(),
        CardKey::Pass => pass.clone(),
        CardKey::Back => "back".to_owned(),
        CardKey::Pick => pick.to_owned(),
        CardKey::Up | CardKey::Down => "choose".to_owned(),
        CardKey::Before | CardKey::After => "question".to_owned(),
    });
    if !ctx.other {
        hints.insert(1, (CARD_DIGITS, pick.to_owned()));
    }
    key_table::joined(hints)
}

/// A key for `chat`'s questions' card, while it has the keys: `Some` with
/// what it asks of gerdr when the card took it, `None` when it is the
/// list's.
fn card_key(
    chat: &mut PaneChat,
    ask: Option<&PendingAsk>,
    mods: &ModifiersState,
    sym: Keysym,
    typed: Keysym,
) -> Option<Option<ChatDo>> {
    let ask = ask?;
    let qs = &ask.questions;
    let card = &mut chat.card;
    card.sync(ask);
    let ctx = card_ctx(card, qs);
    match key_table::press(CARD_KEYS, &ctx, mods, sym) {
        Some(CardKey::Go) => return Some(card_go(card, qs)),
        Some(CardKey::Pass) => return Some(Some(ChatDo::Answer(AskReply::Pass))),
        Some(CardKey::Pick) => card.pick(qs, card.row),
        Some(CardKey::Back | CardKey::Up) => card.step(qs, -1),
        Some(CardKey::Down) => card.step(qs, 1),
        Some(CardKey::Before) => card.go(qs, card.at.saturating_sub(1)),
        Some(CardKey::After) => card.go(qs, card.at + 1),
        // On Other, the keys write its words.
        None if ctx.other => {
            let edit = card.field()?.key(mods, sym, typed);
            if edit.changed() {
                card.typed(qs);
            }
            return (edit != text_field::Edit::Ignored).then_some(None);
        }
        None => {
            let digit = (typed.key_char())
                .filter(|_| !(mods.ctrl || mods.alt || mods.logo))
                .and_then(|c| c.to_digit(10))
                .filter(|d| (1..=9).contains(d))?;
            card.pick(qs, digit as usize - 1);
        }
    }
    Some(None)
}

/// Next, or Submit on the last question: the answers to send once each
/// question has one, else the first without one shown.
fn card_go(card: &mut Card, qs: &[Question]) -> Option<ChatDo> {
    if card.at + 1 < qs.len() {
        card.go(qs, card.at + 1);
        return None;
    }
    if let Some(answers) = card.answers(qs) {
        return Some(ChatDo::Answers(answers));
    }
    let open = (0..qs.len()).find(|i| card.answer(qs, *i).is_none());
    card.go(qs, open.unwrap_or(card.at));
    None
}

/// A press on `hit` of `chat`'s questions' card: what it asks of gerdr.
fn card_press(chat: &mut PaneChat, ask: Option<&PendingAsk>, hit: CardHit) -> Option<ChatDo> {
    let ask = ask?;
    let qs = &ask.questions;
    chat.focus = ChatFocus::List;
    chat.card.sync(ask);
    match hit {
        CardHit::Tab(i) => chat.card.go(qs, i),
        CardHit::Row(i) => chat.card.pick(qs, i),
        CardHit::Other => chat.card.row = qs.get(chat.card.at)?.options.len(),
        CardHit::Go => return card_go(&mut chat.card, qs),
    }
    None
}

/// The list's keys (`docs/ux-conventions.md`, the agent chat). As the
/// reply box's, they are offered by whether Left fills in a suggestion
/// (`fillable`).
const LIST_KEYS: &[Binding<bool, ListKey>] = &[
    Binding {
        chord: "J",
        does: |_| Some(ListKey::Next),
        footer: true,
        f1: "go to the next item",
    },
    Binding {
        chord: "Ctrl+J",
        does: |_| Some(ListKey::Next),
        footer: false,
        f1: "go to the next item",
    },
    key_table::alias("Down", |_| Some(ListKey::Next)),
    Binding {
        chord: "K",
        does: |_| Some(ListKey::Previous),
        footer: true,
        f1: "go to the previous item",
    },
    Binding {
        chord: "Ctrl+K",
        does: |_| Some(ListKey::Previous),
        footer: false,
        f1: "go to the previous item",
    },
    key_table::alias("Up", |_| Some(ListKey::Previous)),
    Binding {
        chord: "Space",
        does: |_| Some(ListKey::Fold),
        footer: true,
        f1: "fold or unfold the item",
    },
    Binding {
        chord: "Enter",
        does: |_| Some(ListKey::Fold),
        footer: false,
        f1: "fold or unfold the item",
    },
    Binding {
        chord: "G",
        does: |_| Some(ListKey::Top),
        footer: false,
        f1: "go to the first item",
    },
    key_table::alias("Home", |_| Some(ListKey::Top)),
    Binding {
        chord: "Shift+G",
        does: |_| Some(ListKey::Bottom),
        footer: false,
        f1: "go to the last item, following new ones",
    },
    key_table::alias("End", |_| Some(ListKey::Bottom)),
    Binding {
        chord: "PgUp",
        does: |_| Some(ListKey::Page(-1)),
        footer: false,
        f1: "scroll a page up",
    },
    Binding {
        chord: "PgDn",
        does: |_| Some(ListKey::Page(1)),
        footer: false,
        f1: "scroll a page down",
    },
    Binding {
        chord: "Y",
        does: |_| Some(ListKey::Copy),
        footer: true,
        f1: "copy the item",
    },
    Binding {
        chord: "Ctrl+C",
        does: |_| Some(ListKey::Copy),
        footer: false,
        f1: "copy the item",
    },
    Binding {
        chord: "I",
        does: |_| Some(ListKey::Compose),
        footer: true,
        f1: "write a reply (or type it at once)",
    },
    Binding {
        chord: "Left",
        does: |&fill| fill.then_some(ListKey::Suggested),
        footer: true,
        f1: "fill the reply with what the agent suggests saying next",
    },
];

/// The reply box's keys; the rest edit it as any text field. Left fills
/// in a suggestion only while the reply is empty (then it moves nothing).
const COMPOSER_KEYS: &[Binding<bool, ComposerKey>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(ComposerKey::Send),
        footer: true,
        f1: "send the reply to the agent (compacting its context first past [chat] compact_above)",
    },
    Binding {
        chord: "Alt+Enter",
        does: |_| Some(ComposerKey::SendOther),
        footer: true,
        f1: "send the reply the other way: plain, or compact and send",
    },
    Binding {
        chord: "Shift+Enter",
        does: |_| Some(ComposerKey::Newline),
        footer: true,
        f1: "start a new line",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(ComposerKey::Back),
        footer: true,
        f1: "go back to the list, the reply kept as a draft",
    },
    Binding {
        chord: text_field::DISCARD_KEY,
        does: |_| Some(ComposerKey::Discard),
        footer: true,
        f1: "discard the draft",
    },
    Binding {
        chord: "Left",
        does: |&fill| fill.then_some(ComposerKey::Suggested),
        footer: true,
        f1: "",
    },
];

/// The mode key, from the list and the reply box alike: the agents' own.
const MODE_KEYS: &[Binding<(), ()>] = &[Binding {
    chord: "Shift+Tab",
    does: |_| Some(()),
    footer: true,
    f1: "switch the agent to its next mode (plan, build, …)",
}];

/// The model key, from the list and the reply box alike: the key that
/// picks a stage agent's model on the feature tab.
pub(crate) const MODEL_KEYS: &[Binding<(), ()>] = &[Binding {
    chord: "Alt+Shift+A",
    does: |_| Some(()),
    footer: true,
    f1: "pick the model the agent runs on",
}];

/// The effort key, from the list and the reply box alike.
pub(crate) const EFFORT_KEYS: &[Binding<(), ()>] = &[Binding {
    chord: "Alt+Shift+E",
    does: |_| Some(()),
    footer: true,
    f1: "pick the effort the agent reasons with",
}];

/// The compact key, from the list and the reply box alike (also Compact
/// under the reply box).
pub(crate) const COMPACT_KEYS: &[Binding<(), ()>] = &[Binding {
    chord: "Alt+Shift+C",
    does: |_| Some(()),
    footer: true,
    f1: "have the agent compact its context (its /compact; Cursor's /summarize)",
}];

/// The auto-approve key, from the list and the reply box alike, for an
/// agent that can switch it (also Auto-approve under the reply box).
pub(crate) const AUTO_KEYS: &[Binding<(), ()>] = &[Binding {
    chord: "Alt+Shift+Y",
    does: |_| Some(()),
    footer: true,
    f1: "have the agent approve every tool itself, or ask again (Grok's /always-approve)",
}];

/// The side questions' key, from the list and the reply box alike (also
/// their list right of the column, or "Side questions" under the reply box).
pub(crate) const SIDES_KEYS: &[Binding<(), ()>] = &[Binding {
    chord: "Alt+Shift+B",
    does: |_| Some(()),
    footer: true,
    f1: "list the side questions (/btw) asked in the agent's session, to show one",
}];

/// Whether `line` is agent `kind`'s bare effort line (`/effort`,
/// `/thinking`, `/variants`): the chat's effort picker opens instead.
fn effort_typed(kind: AgentKind, line: &str) -> bool {
    let agent = crate::agents::integrations::of(kind);
    match agent.effort_switch() {
        ModelSwitch::None => false,
        ModelSwitch::Typed => line == "/effort",
        ModelSwitch::OwnMenu => agent
            .effort_line()
            .is_some_and(|(l, in_model)| !in_model && l == line),
    }
}

/// The file picker's key, from the list and the reply box alike: its
/// files are attached to the reply (also the Attach button).
pub(crate) const ATTACH_KEYS: &[Binding<(), ()>] = &[Binding {
    chord: "Ctrl+O",
    does: |_| Some(()),
    footer: true,
    f1: "open the file picker, to attach files to the reply",
}];

/// The reply box's key taking the last file attached off its reply, while
/// one is and the caret is at the reply's start (Backspace does nothing
/// there otherwise).
const UNATTACH_KEYS: &[Binding<bool, ()>] = &[Binding {
    chord: "Backspace",
    does: |&some| some.then_some(()),
    footer: true,
    f1: "at the reply's start: take the last file attached off it",
}];

/// Whether Backspace takes a file off `chat`'s reply now.
fn unattaches(chat: &PaneChat) -> bool {
    let line = chat.draft.line();
    !chat.attached.is_empty() && line.caret == 0 && line.anchor == 0
}

/// The keys of the agent's own model menu while the chat shows it
/// (`model_menu`): they come before all the chat's others, and go to the
/// agent's menu as pressed, the letters typed too (its search). Left and
/// Right only where they change something (`Menu::sideways`).
const PICKER_KEYS: &[Binding<bool, &'static str>] = &[
    Binding {
        chord: "Down",
        does: |_| Some("Down"),
        footer: true,
        f1: "move the arrow of the agent's model menu",
    },
    key_table::alias("Ctrl+J", |_| Some("Down")),
    Binding {
        chord: "Up",
        does: |_| Some("Up"),
        footer: true,
        f1: "move the arrow of the agent's model menu",
    },
    key_table::alias("Ctrl+K", |_| Some("Up")),
    Binding {
        chord: "Left",
        does: |&side| side.then_some("Left"),
        footer: true,
        f1: "lower the effort of the model under the arrow",
    },
    Binding {
        chord: "Right",
        does: |&side| side.then_some("Right"),
        footer: true,
        f1: "raise the effort of the model under the arrow",
    },
    Binding {
        chord: "Enter",
        does: |_| Some("Enter"),
        footer: true,
        f1: "pick the model under the arrow",
    },
    Binding {
        chord: "BackSpace",
        does: |_| Some("backspace"),
        footer: true,
        f1: "take back a letter of the menu's search (letters typed search it)",
    },
    Binding {
        chord: "Esc",
        does: |_| Some("esc"),
        footer: true,
        f1: "close the agent's model menu, or clear its search first",
    },
];

/// The footer's key hints while the agent's model menu shows (checklist K3).
pub(crate) fn picker_footer(sideways: bool) -> Vec<(String, String)> {
    key_table::joined(key_table::hints(PICKER_KEYS, &sideways, |k| {
        match *k {
            "Up" | "Down" => "move",
            "Left" | "Right" => "effort",
            "Enter" => "pick",
            "backspace" => "erase",
            _ => "close",
        }
        .to_owned()
    }))
}

/// The `/` menu's keys: they come before the reply box's while it shows.
const SLASH_KEYS: &[Binding<(), SlashKey>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(SlashKey::Run),
        footer: true,
        f1: "send the command picked to the agent; in the @ menu, attach the file picked",
    },
    Binding {
        chord: "Tab",
        does: |_| Some(SlashKey::Fill),
        footer: true,
        f1: "fill in the command picked, to add to it; in the @ menu, attach the file picked",
    },
    Binding {
        chord: "Down",
        does: |_| Some(SlashKey::Next),
        footer: true,
        f1: "pick the next command or file",
    },
    key_table::alias("Ctrl+J", |_| Some(SlashKey::Next)),
    Binding {
        chord: "Up",
        does: |_| Some(SlashKey::Previous),
        footer: true,
        f1: "pick the previous command or file",
    },
    key_table::alias("Ctrl+K", |_| Some(SlashKey::Previous)),
    Binding {
        chord: "Esc",
        does: |_| Some(SlashKey::Close),
        footer: true,
        f1: "close the menu, keeping the reply",
    },
];

/// The footer's key hints while the `/` menu shows (checklist K3), or
/// the `@` menu of `files`.
pub(crate) fn slash_footer(files: bool) -> Vec<(String, String)> {
    key_table::joined(key_table::hints(SLASH_KEYS, &(), |k| {
        match k {
            SlashKey::Run | SlashKey::Fill if files => "attach",
            SlashKey::Run => "run",
            SlashKey::Fill => "fill in",
            SlashKey::Next | SlashKey::Previous => "pick",
            SlashKey::Close => "close",
        }
        .to_owned()
    }))
}

/// How long the `@` menu waits for its files as it opens, before it shows
/// without them: they come later (`Gerdr::chats_files_poll`).
const FILES_WAIT: Duration = Duration::from_millis(60);

/// Open, filter or close `chat`'s `/` menu for its reply as it now is;
/// `load` lists its agent's commands, read each time the menu opens. An
/// `@word` at the caret opens the `@` menu of the files under `root`.
fn slash_sync(chat: &mut PaneChat, root: Option<&Path>, load: impl FnOnce() -> Vec<Command>) {
    let composing = chat.focus == ChatFocus::Composer;
    let line = chat.draft.line();
    if composing
        && let Some(root) = root
        && let Some((_, typed)) = files::query(&line)
    {
        let same = |s: &Slash| s.files.as_deref() == Some(root);
        let menu = match chat.slash.take().filter(same) {
            Some(mut menu) => {
                menu.take_loaded(Duration::ZERO);
                menu
            }
            None => {
                let mut menu = Slash::files(root.to_path_buf());
                menu.take_loaded(FILES_WAIT);
                menu
            }
        };
        let menu = chat.slash.insert(menu);
        return menu.sync(typed);
    }
    let typed = composing
        .then(|| commands::query(&chat.draft).map(str::to_owned))
        .flatten();
    match typed {
        Some(typed) => {
            if chat.slash.as_ref().is_some_and(|s| s.files.is_some()) {
                chat.slash = None;
            }
            (chat.slash.get_or_insert_with(|| Slash::new(load()))).sync(&typed)
        }
        None => chat.slash = None,
    }
}

/// The footer's key hints of a chat whose keys are at `focus` (checklist
/// K3: from the tables the keys are read with), with the mode key's if its
/// agent has `modes` and the model key's if it `models`. Esc in the list does nothing, so it has none; Esc in
/// the reply box says what becomes of the draft. Enter says what Send does
/// with `compact`: none for an agent that can't compact, else whether it
/// compacts first; Alt+Enter, the other way, shows only for one that can.
pub(crate) fn footer(
    focus: ChatFocus,
    draft_empty: bool,
    suggested: bool,
    modes: bool,
    models: bool,
    compact: Option<bool>,
) -> Vec<(String, String)> {
    let fill = draft_empty && suggested;
    let mode = (key_table::hints(MODE_KEYS, &(), |_| "mode".to_owned()).into_iter())
        .filter(|_| modes)
        .chain(
            (key_table::hints(MODEL_KEYS, &(), |_| "model".to_owned()).into_iter())
                .filter(|_| models),
        )
        .map(|(chord, said)| (chord.to_owned(), said));
    let keys = match focus {
        ChatFocus::List => key_table::joined(key_table::hints(LIST_KEYS, &fill, |k| {
            match k {
                ListKey::Next | ListKey::Previous => "move",
                ListKey::Fold => "fold",
                ListKey::Copy => "copy",
                ListKey::Compose => "reply",
                ListKey::Suggested => "fill in",
                ListKey::Top | ListKey::Bottom | ListKey::Page(_) => "scroll",
            }
            .to_owned()
        })),
        ChatFocus::Composer => {
            let send = |compacts: bool| match compacts {
                true => "compact and send",
                false => "send",
            };
            let hints = key_table::hints(COMPOSER_KEYS, &fill, |k| {
                match k {
                    ComposerKey::Send => send(compact == Some(true)),
                    ComposerKey::SendOther => send(compact == Some(false)),
                    ComposerKey::Newline => "new line",
                    ComposerKey::Back if draft_empty => "back",
                    ComposerKey::Back => "keep draft",
                    ComposerKey::Discard => "discard",
                    ComposerKey::Suggested => "fill in",
                }
                .to_owned()
            });
            let discard = |chord: &str| chord == text_field::DISCARD_KEY;
            let other = |chord: &str| chord == "Alt+Enter";
            (hints.into_iter())
                .filter(|(chord, _)| !(draft_empty && discard(chord)))
                .filter(|(chord, _)| compact.is_some() || !other(chord))
                .map(|(chord, said)| (chord.to_owned(), said))
                .collect()
        }
    };
    keys.into_iter().chain(mode).collect()
}

/// `hints` while a reply waits for the compact: Esc takes it back, and
/// Enter sends nothing till then.
pub(crate) fn held_footer(hints: Vec<(String, String)>) -> Vec<(String, String)> {
    (hints.into_iter())
        .filter(|(chord, _)| chord != "Enter" && chord != "Alt+Enter")
        .map(|(chord, said)| match chord == "Esc" {
            true => (chord, "take back".to_owned()),
            false => (chord, said),
        })
        .collect()
}

/// The footer's key hints of `chat` (K3): its ask card's, or its questions'
/// card's while that has the keys, then those of where its keys are, but
/// for a key the card took.
fn chat_footer(
    chat: &PaneChat,
    ask: Option<&PendingAsk>,
    modes: bool,
    models: bool,
    efforts: bool,
    compacts: bool,
    compact_first: bool,
) -> Vec<(String, String)> {
    let questions = ask.filter(|a| !a.questions.is_empty());
    let card = questions.filter(|_| chat.focus == ChatFocus::List);
    let mut hints = match (ask, card) {
        (_, Some(ask)) => card_footer(&chat.card, ask),
        (Some(ask), _) if questions.is_none() => {
            let what = match ask.plan {
                true => "plan",
                false => "input",
            };
            ask_footer(ask, chrome::ask_open(ask, &chat.unfolded), what)
        }
        _ => Vec::new(),
    };
    if let Some(m) = &chat.picker {
        return picker_footer(m.sideways);
    }
    let rest = match chat.slash.as_ref().filter(|s| s.open()) {
        Some(menu) => slash_footer(menu.files.is_some()),
        None => {
            let unattach = (key_table::hints(UNATTACH_KEYS, &unattaches(chat), |_| {
                "remove file".to_owned()
            }))
            .into_iter()
            .filter(|_| chat.focus == ChatFocus::Composer);
            let attach = key_table::hints(ATTACH_KEYS, &(), |_| "attach".to_owned());
            let effort = (key_table::hints(EFFORT_KEYS, &(), |_| "effort".to_owned()).into_iter())
                .filter(|_| efforts);
            let compact = (key_table::hints(COMPACT_KEYS, &(), |_| "compact".to_owned()))
                .into_iter()
                .filter(|_| compacts);
            let auto = (key_table::hints(AUTO_KEYS, &(), |_| "auto-approve".to_owned()))
                .into_iter()
                .filter(|_| chat.said.shown.auto_approve.is_some());
            let sides = (key_table::hints(SIDES_KEYS, &(), |_| "side questions".to_owned()))
                .into_iter()
                .filter(|_| chat.items.iter().any(|i| btw::is_side(i.id())));
            let keys = footer(
                chat.focus,
                chat.draft.line().text.is_empty(),
                chat.suggestion.is_some(),
                modes,
                models,
                compacts.then_some(compact_first),
            );
            (match chat.held {
                true => held_footer(keys),
                false => keys,
            })
            .into_iter()
            .chain(
                (effort
                    .chain(compact)
                    .chain(auto)
                    .chain(sides)
                    .chain(unattach)
                    .chain(attach))
                .map(|(chord, said)| (chord.to_owned(), said)),
            )
            .collect()
        }
    };
    let taken = |chord: &str| card.is_some() && CARD_KEYS.iter().any(|b| b.chord == chord);
    if card.is_none() && review_target(chat, ask).is_some() {
        let review = key_table::hints(PLAN_KEYS, &(), |_| "review plan".to_owned());
        hints.extend(
            review
                .into_iter()
                .map(|(chord, said)| (chord.to_owned(), said)),
        );
    }
    // Words selected take Ctrl+C, `y` and Esc from the list.
    let pick = match chat.pick.is_some() && chat.focus == ChatFocus::List {
        true => crate::features::page_text::pick_hints(false),
        false => Vec::new(),
    };
    let picks = |chord: &str| {
        (pick.iter()).any(|(keys, _)| keys.split(" / ").any(|k| k.eq_ignore_ascii_case(chord)))
    };
    hints.extend(pick.iter().cloned());
    hints.extend(
        rest.into_iter()
            .filter(|(chord, _)| !taken(chord) && !picks(chord)),
    );
    hints
}

/// What a key of the chat asks of gerdr, once the chat took it.
#[derive(Clone, Debug, PartialEq)]
enum ChatDo {
    /// Send the reply to the agent: compacting first where its context is
    /// past the limit (`compact_send`), or the other way.
    Send,
    SendOther,
    /// Open the list behind Send's ▾: send, or compact and send.
    SendMenu,
    /// Take back the reply held for the compact.
    TakeBack,
    /// Answer the ask on the chat's card.
    Answer(AskReply),
    /// List the ask's choices ("›"), where they don't all fit on its card.
    Choices,
    /// Answer the questions on the chat's card.
    Answers(Answers),
    /// Give the clipboard this text.
    Copy(String),
    /// Scroll to the top, to the bottom (following new items again), or a
    /// page up or down.
    Top,
    Bottom,
    Page(i8),
    /// Step the agent to its next mode.
    NextMode,
    /// Open the picker of the agent's model, or its effort.
    PickModel,
    PickEffort,
    /// Have the agent compact its context.
    Compact,
    /// Turn the agent's own approving of every tool on or off.
    AutoApprove,
    /// List the side questions asked.
    Sides,
    /// Open plan item `.0`'s review.
    Review(String),
    /// Open the file picker, to attach files to the reply.
    PickFiles,
    /// Press this key in the agent's own model menu (herdr's name), or
    /// type these letters into its search.
    MenuKey(&'static str),
    MenuText(String),
    /// Give the clipboard this code, said as copied code.
    CopyCode(String),
    /// Stand the list this many pixels down.
    ScrollTo(f64),
    /// Switch the agent to this mode.
    PickMode(String),
    /// Show side question `.0`'s answer.
    ShowSide(usize),
    /// Open the file of item `.0`, or this link.
    OpenPath(usize),
    OpenLink(String),
    /// Read the messages before those read.
    Earlier,
    /// Press this key on the agent's screen, for what it waits on.
    WaitKey(WaitKey),
    /// Warn of this.
    Warn(&'static str),
    /// A press's own: the field pressed takes the caret, the pane shows
    /// its screen, or the list's scrollbar is held (`Gerdr::chat_press`).
    Field,
    ShowScreen,
    BarDrag,
}

/// A left press on `hit` of `chat`, shown as `view` and laid out as
/// `layout`: what changes in the chat, and what it asks of gerdr. Off the
/// words, what was selected goes.
/// A left press on a chat while gerdr's own list shows: off the panel it
/// shows in (`on_panel` false), the list closes, as a panel does on a press
/// outside. Whether the press stops there: on the button that opened that
/// list, which toggles it, rather than opening it again.
fn press_off_list(chat: &mut PaneChat, on_panel: bool, hit: Option<ChatHit>) -> bool {
    let Some(list) = chat.list.as_ref().filter(|_| !on_panel) else {
        return false;
    };
    let opener = match list.what {
        pick::What::Model => ChatHit::Model,
        pick::What::Effort => ChatHit::Effort,
        pick::What::Side => ChatHit::Sides,
        pick::What::Send => ChatHit::SendMore,
        pick::What::Answer => ChatHit::AskMore,
    };
    (chat.list, chat.picker) = (None, None);
    hit == Some(opener)
}

/// A key of the reply box, while it has the keys.
fn composer_key(
    chat: &mut PaneChat,
    mods: &ModifiersState,
    sym: Keysym,
    typed: Keysym,
) -> Option<ChatDo> {
    if key_table::press(UNATTACH_KEYS, &unattaches(chat), mods, sym).is_some() {
        chat.attached.pop();
        return None;
    }
    match key_table::press(COMPOSER_KEYS, &fillable(chat), mods, sym) {
        Some(ComposerKey::Send) => return Some(ChatDo::Send),
        Some(ComposerKey::SendOther) => return Some(ChatDo::SendOther),
        Some(ComposerKey::Newline) => _ = chat.draft.newline(),
        // A reply held for the compact comes back first.
        Some(ComposerKey::Back) if chat.held => return Some(ChatDo::TakeBack),
        // Never saved nor thrown away (checklist K2).
        Some(ComposerKey::Back) => chat.focus = ChatFocus::List,
        Some(ComposerKey::Discard) => chat.draft.clear(),
        Some(ComposerKey::Suggested) => fill_suggested(chat),
        None => _ = chat.draft.key(mods, sym, typed),
    }
    None
}

/// Whether Left fills `chat`'s reply with its agent's suggestion: one
/// waits, and the reply is empty.
fn fillable(chat: &PaneChat) -> bool {
    chat.suggestion.is_some() && chat.draft.is_empty()
}

/// Fill `chat`'s reply with its agent's suggestion, the caret at its end,
/// to send or change.
fn fill_suggested(chat: &mut PaneChat) {
    if let Some(text) = chat.suggestion.clone() {
        chat.draft.set(&text);
        chat.focus = ChatFocus::Composer;
    }
}

/// Attach the file of row `i` among those the `@` menu of `chat` shows,
/// in place of the `@word` typed for it; the menu closes.
fn attach_from_menu(chat: &mut PaneChat, i: usize) {
    let Some(menu) = chat.slash.take() else {
        return;
    };
    let (Some(root), Some(file)) = (&menu.files, menu.shown.get(i).map(|c| &menu.all[*c])) else {
        return chat.slash = Some(menu);
    };
    attach(chat, [root.join(&file.name)]);
    let line = chat.draft.line();
    if let Some((at, _)) = files::query(&line) {
        let (text, caret) = files::without_query(&line, at);
        chat.draft.set(&text);
        chat.draft.move_to(caret, false);
    }
    chat.focus = ChatFocus::Composer;
}

/// Attach `paths` to `chat`'s reply, after those already, each once.
fn attach(chat: &mut PaneChat, paths: impl IntoIterator<Item = PathBuf>) {
    for path in paths {
        if !chat.attached.contains(&path) {
            chat.attached.push(path);
        }
    }
}

/// Whether the key typed is a character, to write into the reply box.
fn types(mods: &ModifiersState, typed: Keysym) -> bool {
    !(mods.ctrl || mods.alt || mods.logo) && typed.key_char().is_some_and(|c| !c.is_control())
}

/// A key for `chat` while it has the keys, `ask` on its card: `sym` the
/// key's own symbol, `typed` what Shift and the layout made of it
/// (checklist K8).
fn chat_key(
    chat: &mut PaneChat,
    ask: Option<&PendingAsk>,
    mods: &ModifiersState,
    sym: Keysym,
    typed: Keysym,
) -> Option<ChatDo> {
    // The agent's own menu has every key while it shows.
    if let Some(m) = &chat.picker {
        return match key_table::press(PICKER_KEYS, &m.sideways, mods, sym) {
            Some(key) => Some(ChatDo::MenuKey(key)),
            None => (types(mods, typed))
                .then(|| typed.key_char().map(|c| ChatDo::MenuText(c.to_string())))
                .flatten(),
        };
    }
    let questions = ask.is_some_and(|a| !a.questions.is_empty());
    if questions
        && chat.focus == ChatFocus::List
        && let Some(done) = card_key(chat, ask, mods, sym, typed)
    {
        return done;
    }
    if let Some(ask) = ask.filter(|_| !questions) {
        if let Some(at) = key_table::press(CHOICE_KEYS, &ask.choices.len(), mods, sym) {
            let order = chrome::choice_order(&ask.choices);
            return order.get(at).map(|&i| ChatDo::Answer(AskReply::Choice(i)));
        }
        match key_table::press(ASK_KEYS, &(), mods, sym) {
            Some(AskKey::Answer(reply)) => return Some(ChatDo::Answer(reply)),
            Some(AskKey::Input) => {
                let key = chrome::ask_key(&ask.ask);
                if !chat.unfolded.remove(&key) {
                    chat.unfolded.insert(key);
                }
                return None;
            }
            None => {}
        }
    }
    if !questions && key_table::press(PLAN_KEYS, &(), mods, sym).is_some() {
        return review_target(chat, ask).map(ChatDo::Review);
    }
    if key_table::press(MODE_KEYS, &(), mods, sym).is_some() {
        return Some(ChatDo::NextMode);
    }
    if key_table::press(MODEL_KEYS, &(), mods, sym).is_some() {
        return Some(ChatDo::PickModel);
    }
    if key_table::press(EFFORT_KEYS, &(), mods, sym).is_some() {
        return Some(ChatDo::PickEffort);
    }
    if key_table::press(COMPACT_KEYS, &(), mods, sym).is_some() {
        return Some(ChatDo::Compact);
    }
    if chat.said.shown.auto_approve.is_some()
        && key_table::press(AUTO_KEYS, &(), mods, sym).is_some()
    {
        return Some(ChatDo::AutoApprove);
    }
    if key_table::press(SIDES_KEYS, &(), mods, sym).is_some() {
        return Some(ChatDo::Sides);
    }
    if key_table::press(ATTACH_KEYS, &(), mods, sym).is_some() {
        return Some(ChatDo::PickFiles);
    }
    if chat.focus == ChatFocus::Composer
        && let Some(slash) = chat.slash.as_mut().filter(|slash| slash.open())
    {
        let line = slash.picked().map(Command::line).unwrap_or_default();
        match key_table::press(SLASH_KEYS, &(), mods, sym) {
            Some(SlashKey::Next) => slash.step(1),
            Some(SlashKey::Previous) => slash.step(-1),
            Some(SlashKey::Close) => slash.hidden = true,
            Some(SlashKey::Fill | SlashKey::Run) if slash.files.is_some() => {
                let picked = slash.picked;
                attach_from_menu(chat, picked);
            }
            Some(SlashKey::Fill) => chat.draft.set(&format!("{line} ")),
            Some(SlashKey::Run) => {
                chat.draft.set(&line);
                return Some(ChatDo::Send);
            }
            None => return composer_key(chat, mods, sym, typed),
        }
        return None;
    }
    if chat.focus == ChatFocus::Composer {
        return composer_key(chat, mods, sym, typed);
    }
    // The keys move over the rows as they show: a fold of steps is one.
    let shown = rows(&chat.items, &chat.unfolded);
    let n = shown.len();
    let last = n.checked_sub(1);
    match key_table::press(LIST_KEYS, &fillable(chat), mods, sym) {
        Some(ListKey::Next) => chat.picked = chat.picked.map_or(last, |i| Some((i + 1).min(n - 1))),
        Some(ListKey::Previous) => {
            chat.picked = chat.picked.map_or(last, |i| Some(i.saturating_sub(1)))
        }
        Some(ListKey::Fold) => {
            let row = chat.picked.and_then(|i| shown.get(i));
            if let Some(id) = row.and_then(|row| row.fold_key(&chat.items))
                && !chat.unfolded.remove(&id)
            {
                chat.unfolded.insert(id);
            }
        }
        Some(ListKey::Top) => {
            chat.picked = (n > 0).then_some(0);
            return Some(ChatDo::Top);
        }
        Some(ListKey::Bottom) => {
            chat.picked = last;
            return Some(ChatDo::Bottom);
        }
        Some(ListKey::Page(by)) => return Some(ChatDo::Page(by)),
        Some(ListKey::Copy) => {
            let row = chat.picked.or(last).and_then(|i| shown.get(i))?;
            let texts: Vec<String> = row.items(&chat.items).iter().map(item_text).collect();
            return Some(ChatDo::Copy(texts.join("\n\n")));
        }
        Some(ListKey::Compose) => chat.focus = ChatFocus::Composer,
        Some(ListKey::Suggested) => fill_suggested(chat),
        // Any character goes to the reply box, typed into it; a paste too.
        None if sym == text_field::PASTE || types(mods, typed) => {
            chat.focus = ChatFocus::Composer;
            chat.draft.key(mods, sym, typed);
        }
        None => {}
    }
    None
}

/// What copying `item` gives: what the user wrote, the agent's words, a
/// tool's input and output, an edit's change.
fn item_text(item: &Item) -> String {
    match item {
        Item::User { text, .. }
        | Item::Thinking { text, .. }
        | Item::Note { text, .. }
        | Item::Plan { text, .. } => text.clone(),
        Item::Assistant { blocks, .. } => blocks_text(blocks),
        Item::Tool {
            name,
            input,
            output,
            ..
        } => {
            let mut text = format!("{name}\n{input}");
            if let Some(out) = output {
                text.push_str("\n\n");
                text.push_str(&out.text);
            }
            text
        }
        Item::Edit { path, diff, .. } => {
            let mut text = path.clone();
            for line in diff {
                let mark = match line.side {
                    super::DiffSide::Context => ' ',
                    super::DiffSide::Added => '+',
                    super::DiffSide::Removed => '-',
                };
                text.push('\n');
                text.push(mark);
                text.push_str(&line.text);
            }
            text
        }
        Item::Subagent { title, items, .. } => std::iter::once(title.clone())
            .chain(items.iter().map(item_text))
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

/// The agent's words as markdown again, near enough: what the transcript
/// gave is parsed into blocks once, off the UI thread.
fn blocks_text(blocks: &[DocBlock]) -> String {
    blocks_as(blocks, &|text| text.text.clone())
}

/// The agent's words as markdown, their bold, code and links kept and the
/// rest escaped: what the phone renders as HTML.
pub(crate) fn blocks_markdown(blocks: &[DocBlock]) -> String {
    blocks_as(blocks, &Styled::markdown)
}

/// `blocks` as markdown, each run of words written by `words`.
fn blocks_as(blocks: &[DocBlock], words: &dyn Fn(&Styled) -> String) -> String {
    let block = |b: &DocBlock| match b {
        DocBlock::Heading { level, text } => {
            format!("{} {}", "#".repeat(usize::from(*level)), words(text))
        }
        DocBlock::Para(text) => words(text),
        DocBlock::Item { depth, mark, text } => {
            let mark = match mark {
                ItemMark::Bullet => "- ".to_owned(),
                ItemMark::Number(n) => format!("{n}. "),
                ItemMark::Task(done) => format!("- [{}] ", if *done { 'x' } else { ' ' }),
                ItemMark::Under => "  ".to_owned(),
            };
            format!("{}{mark}{}", "  ".repeat(usize::from(*depth)), words(text))
        }
        DocBlock::Code { lines, .. } => format!("```\n{}\n```", lines.join("\n")),
        DocBlock::Quote { alert, blocks } => {
            let head = alert
                .as_ref()
                .map(|(kind, title)| match title == kind.title() {
                    true => format!("[!{}]\n", kind.title().to_uppercase()),
                    false => format!("[!{}] {title}\n", kind.title().to_uppercase()),
                });
            let text = head.unwrap_or_default() + &blocks_as(blocks, words);
            (text.lines())
                .map(|l| format!("> {l}").trim_end().to_owned())
                .collect::<Vec<_>>()
                .join("\n")
        }
        DocBlock::Nested { depth, blocks } => {
            let indent = "  ".repeat(usize::from(*depth) + 1);
            (blocks_as(blocks, words).lines())
                .map(|l| format!("{indent}{l}").trim_end().to_owned())
                .collect::<Vec<_>>()
                .join("\n")
        }
        DocBlock::Table { rows, .. } => {
            let row = |cells: Vec<String>| format!("| {} |", cells.join(" | "));
            let mut lines: Vec<String> = (rows.iter())
                .map(|r| row(r.iter().map(words).collect()))
                .collect();
            if let Some(head) = rows.first() {
                lines.insert(1, row(vec!["---".to_owned(); head.len()]));
            }
            lines.join("\n")
        }
        DocBlock::Image { url, alt } => format!("![{alt}]({url})"),
        DocBlock::Rule => "---".to_owned(),
        DocBlock::Note(text) => text.clone(),
    };
    blocks.iter().map(block).collect::<Vec<_>>().join("\n\n")
}

/// Which panes' chats to follow afresh and which to stop following: `wanted`
/// are those to follow now (shown, in sight), with their agents as herdr has
/// them. One already followed is followed again when herdr says its agent
/// holds another session (`/clear`, `/resume`, a new chat).
fn follow_plan<'a>(
    followed: &HashMap<String, Option<AgentSession>>,
    wanted: &'a [AgentInfo],
) -> (Vec<&'a AgentInfo>, Vec<String>) {
    let follow = (wanted.iter())
        .filter(|a| followed.get(&a.pane_id) != Some(&a.agent_session))
        .collect();
    let stop = (followed.keys())
        .filter(|id| !wanted.iter().any(|a| &a.pane_id == *id))
        .cloned()
        .collect();
    (follow, stop)
}

/// How far the bar of the user's words has slid out of sight, from `hid`,
/// once the list scrolled `moved` down: down slides it away, up brings it
/// back from all of it shown (`full`), so it starts coming back at once.
fn pin_slid(hid: i32, moved: f64, full: impl FnOnce() -> i32) -> i32 {
    let moved = moved.round() as i32;
    match moved {
        0 => hid,
        m if m > 0 => hid.saturating_add(m).min(1 << 20),
        m => (hid.min(full()) + m).max(0),
    }
}

/// Where a chat stands: its first item, that item's row's top in its list,
/// and how far the list is scrolled.
struct Place {
    first: String,
    y: i32,
    top: f64,
}

/// Take `event` from the tail into its pane's chat, among `chats` (by herdr
/// pane id). Whether a chat took it: one closed meanwhile doesn't.
fn take_event<'a>(
    chats: impl IntoIterator<Item = (&'a str, &'a mut PaneChat)>,
    event: Event,
) -> bool {
    let pane_id = match &event {
        Event::Items { pane_id, .. }
        | Event::Missing { pane_id, .. }
        | Event::Failed { pane_id, .. } => pane_id.clone(),
    };
    let Some((_, chat)) = chats.into_iter().find(|(id, _)| *id == pane_id) else {
        return false;
    };
    match event {
        Event::Items {
            source,
            items,
            earlier,
            model,
            effort,
            context,
            ..
        } => {
            // Another chat in the pane (another agent, a new session): its
            // own model and effort, not the last one's.
            let other = chat.source.as_ref() != Some(&source);
            let told = super::offers::Told {
                model,
                effort,
                context,
            };
            chat.said.told(told, other);
            let n = rows(&items, &chat.unfolded).len();
            chat.picked = chat.picked.filter(|i| *i < n);
            chat.items = chat.live.timed(items);
            chat.earlier = earlier;
            chat.reading_earlier = false;
            chat.source = Some(source);
            chat.reading = Reading::Read;
        }
        Event::Missing { why, .. } => {
            // A new session (`/new`, `/clear`) not written yet: the last
            // one's rows go, its side questions stay.
            let sides: Vec<Item> = (chat.items.iter())
                .filter(|item| btw::is_side(item.id()))
                .cloned()
                .collect();
            chat.picked = None;
            chat.items = Arc::new(sides);
            (chat.earlier, chat.reading_earlier) = (false, false);
            chat.source = None;
            chat.reading = Reading::Missing(why);
            chat.said.told_none();
        }
        Event::Failed { error, .. } => {
            chat.reading = Reading::Failed(error);
            chat.said.told_none();
        }
    }
    true
}

/// The rows of a pane's screen worth showing: the last `n`, without the
/// empty ones at the bottom.
fn last_rows(mut rows: ChatRows, n: usize) -> ChatRows {
    while rows.last().is_some_and(|(text, _)| text.trim().is_empty()) {
        rows.pop();
    }
    let cut = rows.len().saturating_sub(n);
    rows.split_off(cut)
}

/// Pane `pane_id`'s last `n` screen rows with their colours, read from
/// herdr off the UI thread.
pub(crate) fn screen_rows(herdr: &mut Herdr, pane_id: &str, n: usize) -> Result<ChatRows, String> {
    let text = herdr.pane_styled(pane_id, n)?;
    // An app on the alternate screen has no scrollback: its screen, plainly.
    let text = match text.trim().is_empty() {
        true => herdr.pane_screen_styled(pane_id, n)?,
        false => text,
    };
    Ok(last_rows(crate::panes::scrollback::parse_ansi(&text), n))
}

/// Follow side question `follow` asked of pane `pane_id`'s agent, of kind
/// `kind`, on its screen (`btw::Follow`), on the thread it runs on, until it
/// is answered or fails; each change goes to `put`, which says whether
/// anyone still takes them. The desktop and the flow daemon follow alike.
pub(crate) fn follow_side(
    herdr: &mut Herdr,
    pane_id: &str,
    kind: AgentKind,
    mut follow: Follow,
    mut put: impl FnMut(Side) -> bool,
) {
    let mut misses = 0;
    loop {
        std::thread::sleep(SIDE_EVERY);
        let was = follow.side.clone();
        let step = match screen_rows(herdr, pane_id, SIDE_ROWS) {
            Ok(rows) => {
                misses = 0;
                let rows: Vec<&str> = rows.iter().map(|(text, _)| text.as_str()).collect();
                follow.took(btw::panel_of(kind, &rows), Instant::now())
            }
            Err(err) => {
                misses += 1;
                if misses < SIDE_MISSES {
                    continue;
                }
                follow.side.state = SideState::Failed(format!("couldn't read its pane: {err}"));
                btw::Step::Done
            }
        };
        let keys: &[&str] = match &step {
            btw::Step::Press(keys) => keys,
            btw::Step::Close(key) => std::slice::from_ref(key),
            btw::Step::Wait | btw::Step::Done => &[],
        };
        // Read again on the next round: a key herdr refused shows the
        // same panel, and its answer is kept as read.
        if !keys.is_empty()
            && let Err(err) = herdr.send_keys(pane_id, keys)
        {
            tracing::warn!("pressing {keys:?} for a side question in pane {pane_id}: {err}");
        }
        if follow.side != was && !put(follow.side.clone()) {
            return;
        }
        if matches!(step, btw::Step::Close(_) | btw::Step::Done) {
            return;
        }
    }
}

/// Whether `agent`'s screen may show what it suggests saying next: a
/// Claude Code whose turn ended.
pub(crate) fn suggests(agent: &AgentInfo) -> bool {
    matches!(agent.agent_status, AgentStatus::Idle | AgentStatus::Done)
        && super::source::kind(agent)
            .is_some_and(|kind| crate::agents::integrations::of(kind).caps().suggests)
}

impl PaneChat {
    /// A press on its words at `spot` (where, and that line's text), with
    /// Shift or not, the `count`th in a row: it selects from there by
    /// chars, words or lines, or reaches what was selected there
    /// (`page_text::press_pick`). Whether a selection began; off the words
    /// what was selected goes.
    fn press_text(
        &mut self,
        spot: Option<(crate::chrome::TextSpot, String)>,
        shift: bool,
        count: u32,
    ) -> bool {
        let had = self.pick.take();
        let Some(spot) = spot else {
            self.pick_by = None;
            return false;
        };
        let (pick, by) =
            crate::features::page_text::press_pick(had, self.pick_by, spot, shift, count);
        (self.pick, self.pick_by) = (Some(pick), Some(by));
        true
    }

    /// The list moved by the wheel or fingers within `b`: moved up, it
    /// stops following new items.
    pub(crate) fn wheel(&mut self, motion: Motion, now: Instant, b: Bounds) {
        let top = self.top;
        (self.scroll.get_or_insert_with(|| Scroll::at(top))).apply(motion, now, b);
        let up = match motion {
            Motion::Wheel(n) | Motion::Notches(n) => n < 0.0,
            Motion::Finger { px, .. } => px < 0.0,
            Motion::Lift { .. } => false,
        };
        if up {
            self.stick = false;
        }
    }

    /// The list glides `by` pages down (up when negative) and stops
    /// following new items.
    fn page(&mut self, by: i8, b: Bounds, now: Instant) {
        let scroll = self.scroll.get_or_insert_with(Scroll::default);
        let to = scroll.pos() + f64::from(by) * b.view;
        scroll.glide_to(to, now, b);
        self.stick = false;
    }

    /// The list stands at `top` pixels down, or at its bottom following
    /// new items (`None`).
    fn scroll_to(&mut self, top: Option<f64>) {
        self.stick = top.is_none();
        if let Some(top) = top {
            self.top = top;
            self.scroll.get_or_insert_with(Scroll::default).jump(top);
        }
    }

    /// The list moved on to `now` within `b`: following new items it
    /// stands at its bottom, and back at its bottom it follows them again.
    /// The bar of the user's words slides by what it moved (`pin_full`
    /// is its height). Whether it stands at the first message read with
    /// earlier ones to read.
    fn scroll_tick(&mut self, now: Instant, b: Bounds, pin_full: impl FnOnce() -> i32) -> bool {
        let top = self.top;
        let scroll = self.scroll.get_or_insert_with(|| Scroll::at(top));
        if self.stick && !scroll.moving(now) {
            scroll.jump(b.max);
        }
        let moving = scroll.tick(now, b);
        if !moving && b.max > 0.0 && scroll.pos() >= b.max - 0.5 {
            self.stick = true;
        }
        self.top = scroll.pos().clamp(0.0, b.max);
        self.pin_hid = pin_slid(self.pin_hid, self.top - top, pin_full);
        !self.stick && self.top < 1.0 && self.earlier && !self.reading_earlier
    }
}

/// What a line typed to an agent off the compositor's thread was for, as
/// its failure is said (`Gerdr::line_typed`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum LineFor {
    /// A reply from its chat: it goes back in the chat's draft.
    Chat,
    /// A line to a feature's stage agent: kept as not told with its AI work.
    Told(Box<crate::features::stages::tell::Told>),
    /// A line whose going is said once it is typed: `done` logged with
    /// feature `slug` of `project` in `log`, if any, its `doc` done there
    /// (`doc_done`), and `success` as a toast; else `failed` logged with
    /// why, and the doc keeps its comments to send again.
    Said {
        log: Option<(String, String)>,
        done: String,
        failed: String,
        success: Option<String>,
        doc: Option<crate::features::stages::doc_review::DocFile>,
    },
}

/// What the agent lines' thread is asked (`Gerdr::lines_sender`).
pub(crate) enum LineJob {
    /// Do `act` on pane `pane`'s agent, on the herdr server at `socket`; a
    /// line for `then`.
    Act {
        socket: PathBuf,
        pane: String,
        facts: Facts,
        /// What its chat offers, as the chat shows it.
        offers: Option<Box<Offers>>,
        act: Act,
        then: LineFor,
    },
    /// Look at the lines typed that agents haven't taken yet; the `paused`
    /// panes' agents take theirs once they go on.
    Tick { paused: HashSet<String> },
}

/// What the agent lines' thread did, with the panes whose line it still
/// looks at (`Driver::watched`).
enum LinesDone {
    Acted {
        pane: String,
        act: Act,
        then: Box<LineFor>,
        sent: Result<Done, String>,
        watched: Vec<String>,
    },
    Ticked {
        gave_up: Vec<String>,
        watched: Vec<String>,
    },
}

/// What a chat is called: its agent, its title, then its folder (cut first
/// when narrow); herdr named no chat when it was found by folder and time:
/// it may be the wrong one.
fn chat_label(agent: &AgentInfo, chat: &PaneChat) -> String {
    let mut label = agent.label().to_owned();
    if let Some(title) = agent.shown_title() {
        label = format!("{label} · {title}");
    }
    if let Some(name) = (agent.cwd.as_deref())
        .and_then(|cwd| cwd.file_name())
        .and_then(|name| name.to_str())
    {
        label = format!("{label} · {name}");
    }
    if chat.source.as_ref().is_some_and(|source| source.guessed) {
        label.push_str(" · found by folder and time");
    }
    label
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct ChatPopup;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_of_the_users_words_slides_away_down_and_back_up() {
        let full = || 40;
        assert_eq!(pin_slid(0, 15.0, full), 15);
        assert_eq!(pin_slid(15, 0.0, full), 15);
        // Far down, then up: it starts coming back at once.
        assert_eq!(pin_slid(900, -10.0, full), 30);
        assert_eq!(pin_slid(30, -100.0, full), 0);
    }
    use crate::chat::menu::Menu;
    use crate::chat::{DiffLine, DiffSide, Source, ToolOut};

    fn agent(pane: &str, session: Option<&str>) -> AgentInfo {
        let session = session.map(|id| {
            format!(r#","agent_session":{{"source":"herdr:claude","agent":"claude","kind":"id","value":"{id}"}}"#)
        });
        serde_json::from_str(&format!(
            r#"{{"pane_id":"{pane}","terminal_id":"t","workspace_id":"w1","tab_id":"w1:t1","agent":"claude","display_agent":null,"name":null,"cwd":null,"foreground_cwd":null,"title":null,"terminal_title":null,"terminal_title_stripped":null{}}}"#,
            session.unwrap_or_default()
        ))
        .unwrap()
    }

    /// A key as input sends it: `sym` the key's own, `typed` what Shift made
    /// of it (checklist K8).
    pub(super) fn press(chat: &mut PaneChat, keys: &str, typed: char) -> Option<ChatDo> {
        press_on(chat, None, keys, typed)
    }

    /// `press`, `ask` on the chat's card.
    fn press_on(
        chat: &mut PaneChat,
        ask: Option<&PendingAsk>,
        keys: &str,
        typed: char,
    ) -> Option<ChatDo> {
        let (mods, sym) = crate::keys::hint_key(keys).unwrap();
        chat_key(chat, ask, &mods, sym, Keysym::from_char(typed))
    }

    #[test]
    fn a_press_off_gerdrs_list_closes_it_and_its_button_toggles_it() {
        let open = || {
            let mut chat = *PaneChat::opened();
            let list = pick::List::new(pick::What::Send, pick::sends(), None);
            chat.picker = Some(Arc::new(list.menu()));
            chat.list = Some(list);
            chat
        };
        // On its panel: it stays, the press goes on.
        let mut chat = open();
        assert!(!press_off_list(&mut chat, true, Some(ChatHit::SendMore)));
        assert!(chat.list.is_some() && chat.picker.is_some());
        // Off it: it closes, the press goes on to what is there.
        let mut chat = open();
        assert!(!press_off_list(&mut chat, false, Some(ChatHit::Composer)));
        assert!(chat.list.is_none() && chat.picker.is_none());
        let mut chat = open();
        assert!(!press_off_list(&mut chat, false, None));
        assert!(chat.list.is_none());
        // On the ▾ that opened it: it closes and the press stops.
        let mut chat = open();
        assert!(press_off_list(&mut chat, false, Some(ChatHit::SendMore)));
        assert!(chat.list.is_none());
        // No list of gerdr's own: nothing changes.
        let mut chat = *PaneChat::opened();
        assert!(!press_off_list(&mut chat, false, Some(ChatHit::SendMore)));
    }

    pub(super) fn user(id: &str, text: &str) -> Item {
        Item::User {
            id: id.into(),
            at: None,
            text: text.into(),
        }
    }

    pub(super) fn with_items(items: Vec<Item>) -> PaneChat {
        let mut chat = *PaneChat::opened();
        chat.items = Arc::new(items);
        chat
    }

    #[test]
    fn the_first_toggle_shows_the_chat_and_the_next_flip_keeps_it() {
        let mut chat = None;
        flip(&mut chat);
        let shown = chat.as_mut().unwrap();
        assert!(shown.shown && shown.stick);
        assert_eq!(shown.focus, ChatFocus::List);
        shown.draft.set("half a reply");
        shown.unfolded.insert("t1".into());
        shown.top = 120.0;
        flip(&mut chat);
        let hidden = chat.as_ref().unwrap();
        assert!(!hidden.shown);
        assert_eq!(hidden.draft, "half a reply");
        assert!(hidden.unfolded.contains("t1"));
        assert_eq!(hidden.top, 120.0);
        flip(&mut chat);
        assert!(chat.unwrap().shown);
    }

    #[test]
    fn shown_chats_are_followed_hidden_and_closed_ones_stopped() {
        let followed = HashMap::new();
        let wanted = [agent("w1:p1", Some("a"))];
        let (follow, stop) = follow_plan(&followed, &wanted);
        assert_eq!(follow.len(), 1);
        assert!(stop.is_empty());
        let followed = HashMap::from([("w1:p1".to_owned(), wanted[0].agent_session.clone())]);
        assert_eq!(follow_plan(&followed, &wanted), (vec![], vec![]));
        // Another session in the pane: found and read afresh.
        let again = [agent("w1:p1", Some("b"))];
        assert_eq!(follow_plan(&followed, &again).0.len(), 1);
        // Closed, hidden or out of sight: no longer wanted.
        assert_eq!(
            follow_plan(&followed, &[]),
            (vec![], vec!["w1:p1".to_owned()])
        );
    }

    #[test]
    fn what_the_tail_reads_goes_to_its_own_pane() {
        let (mut one, mut two) = (*PaneChat::opened(), *PaneChat::opened());
        one.picked = Some(4);
        let source = Source {
            agent: crate::ai_work::AgentKind::Claude,
            id: "abc".into(),
            path: "/x.jsonl".into(),
            guessed: false,
        };
        let event = Event::Items {
            pane_id: "w1:p2".into(),
            source: source.clone(),
            items: Arc::new(vec![user("u1", "hi")]),
            earlier: true,
            model: Some("Opus 5.5".into()),
            effort: None,
            context: Some(crate::ai_work::context::Context {
                used: 84_000,
                window: Some(1_000_000),
            }),
        };
        assert!(take_event(
            [("w1:p1", &mut one), ("w1:p2", &mut two)],
            event
        ));
        assert_eq!(two.reading, Reading::Read);
        assert_eq!(two.items.len(), 1);
        assert!(two.earlier && !two.reading_earlier);
        assert_eq!(two.said.told.model.as_deref(), Some("Opus 5.5"));
        assert_eq!(two.source, Some(source));
        assert_eq!(one.reading, Reading::Finding);
        // Another agent in the pane, its chat not written yet: the last
        // one's model goes.
        one.said.told.model = Some("Haiku 5.5".into());
        let missing = Event::Missing {
            pane_id: "w1:p1".into(),
            why: "no chat".into(),
        };
        assert!(take_event([("w1:p1", &mut one)], missing));
        assert_eq!(one.reading, Reading::Missing("no chat".into()));
        assert_eq!(one.said.told.model, None);
        assert_eq!(
            two.said.told.context.map(|c| c.said()).as_deref(),
            Some("context 84k / 1M")
        );
        // `/new` in the pane: the last session's rows go at once.
        let new = Event::Missing {
            pane_id: "w1:p2".into(),
            why: crate::chat::source::NOT_YET.into(),
        };
        assert!(take_event([("w1:p2", &mut two)], new));
        assert!(two.items.is_empty() && two.source.is_none() && !two.earlier);
        let gone = Event::Failed {
            pane_id: "w1:p9".into(),
            error: "x".into(),
        };
        assert!(!take_event([("w1:p1", &mut one)], gone));
    }

    #[test]
    fn list_keys_move_fold_copy_and_type_into_the_reply() {
        let mut chat = with_items(vec![user("u1", "one"), user("u2", "two")]);
        assert_eq!(press(&mut chat, "K", 'k'), None);
        assert_eq!(chat.picked, Some(1));
        press(&mut chat, "Ctrl+K", 'k');
        assert_eq!(chat.picked, Some(0));
        press(&mut chat, "J", 'j');
        assert_eq!(chat.picked, Some(1));
        press(&mut chat, "Space", ' ');
        assert!(chat.unfolded.contains("u2"));
        press(&mut chat, "Enter", '\r');
        assert!(chat.unfolded.is_empty());
        assert_eq!(press(&mut chat, "G", 'g'), Some(ChatDo::Top));
        assert_eq!(chat.picked, Some(0));
        // Shift+G comes as g, Shift held, G typed.
        assert_eq!(press(&mut chat, "Shift+G", 'G'), Some(ChatDo::Bottom));
        assert_eq!(press(&mut chat, "Y", 'y'), Some(ChatDo::Copy("two".into())));
        assert_eq!(chat.focus, ChatFocus::List);
        // A character goes to the reply, typed into it; Shift+J too.
        press(&mut chat, "Shift+J", 'J');
        assert_eq!(chat.focus, ChatFocus::Composer);
        assert_eq!(chat.draft, "J");
    }

    #[test]
    fn the_reply_sends_on_enter_and_esc_keeps_its_draft() {
        let mut chat = with_items(Vec::new());
        press(&mut chat, "I", 'i');
        assert_eq!(chat.focus, ChatFocus::Composer);
        // In the reply, list keys are letters.
        press(&mut chat, "J", 'j');
        press(&mut chat, "K", 'k');
        assert_eq!(chat.draft, "jk");
        press(&mut chat, "Shift+Enter", '\r');
        assert_eq!(chat.draft, "jk\n");
        press(&mut chat, "Esc", '\u{1b}');
        assert_eq!(chat.focus, ChatFocus::List);
        assert_eq!(chat.draft, "jk\n");
        press(&mut chat, "I", 'i');
        assert_eq!(press(&mut chat, "Enter", '\r'), Some(ChatDo::Send));
        press(&mut chat, "Ctrl+Shift+Del", '\u{7f}');
        assert_eq!(chat.draft, "");
    }

    /// Type `text` into `chat`, the `/` menu kept up after each key as
    /// gerdr does, from `all`.
    fn type_in(chat: &mut PaneChat, text: &str, all: &[&str]) {
        for c in text.chars() {
            let sym = Keysym::from_char(c);
            chat_key(chat, None, &ModifiersState::default(), sym, sym);
            sync(chat, all);
        }
    }

    fn sync(chat: &mut PaneChat, all: &[&str]) {
        let cmd = |name: &&str| Command {
            name: (*name).into(),
            about: String::new(),
            hint: String::new(),
            mention: false,
        };
        slash_sync(chat, None, || all.iter().map(cmd).collect());
    }

    #[test]
    fn an_at_word_offers_the_agents_files_to_attach() {
        let root = std::env::temp_dir().join(format!("gerdr-chat-at-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "").unwrap();
        std::fs::write(root.join("notes.md"), "").unwrap();
        let mut chat = with_items(Vec::new());
        for c in "read @mai".chars() {
            let sym = Keysym::from_char(c);
            chat_key(&mut chat, None, &ModifiersState::default(), sym, sym);
            slash_sync(&mut chat, Some(&root), Vec::new);
        }
        let menu = chat.slash.as_mut().unwrap();
        menu.take_loaded(Duration::from_secs(10));
        assert!(menu.open() && menu.files.is_some());
        assert_eq!(menu.picked().unwrap().name, "src/main.rs");
        assert_eq!(footer_of(&chat)[0], ("Enter / Tab".into(), "attach".into()));
        // Enter attaches it in place of the @word; nothing is sent.
        assert_eq!(press(&mut chat, "Enter", '\r'), None);
        slash_sync(&mut chat, Some(&root), Vec::new);
        assert_eq!(chat.attached, [root.join("src/main.rs")]);
        assert_eq!(chat.draft, "read ");
        assert!(chat.slash.is_none());
        // Backspace takes it off only from the reply's start.
        press(&mut chat, "Backspace", '\u{8}');
        assert_eq!((&*chat.draft, chat.attached.len()), ("read", 1));
        let removes = |chat: &PaneChat| footer_of(chat).iter().any(|(_, s)| s == "remove file");
        assert!(!removes(&chat));
        chat.draft.move_to(0, false);
        assert!(removes(&chat));
        press(&mut chat, "Backspace", '\u{8}');
        assert_eq!((&*chat.draft, chat.attached.len()), ("read", 0));
        // Ctrl+O opens the file picker, from the list too.
        assert_eq!(press(&mut chat, "Ctrl+O", 'o'), Some(ChatDo::PickFiles));
        chat.focus = ChatFocus::List;
        assert_eq!(press(&mut chat, "Ctrl+O", 'o'), Some(ChatDo::PickFiles));
        assert!(footer_of(&chat).contains(&("Ctrl+O".into(), "attach".into())));
        // The new chords mean nothing else in the chat (K1).
        let others: Vec<&str> = (LIST_KEYS.iter().map(|b| b.chord))
            .chain(COMPOSER_KEYS.iter().map(|b| b.chord))
            .chain(SLASH_KEYS.iter().map(|b| b.chord))
            .chain(ASK_KEYS.iter().map(|b| b.chord))
            .chain(MODE_KEYS.iter().map(|b| b.chord))
            .chain(MODEL_KEYS.iter().map(|b| b.chord))
            .collect();
        let new = ATTACH_KEYS.iter().map(|b| b.chord);
        for b in new.chain(UNATTACH_KEYS.iter().map(|b| b.chord)) {
            assert!(!others.contains(&b), "{b}");
            assert!(crate::keys::hint_key(b).is_some(), "{b}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_slash_offers_the_agents_commands_to_pick() {
        let all = ["clear", "compact", "config"];
        let mut chat = with_items(Vec::new());
        type_in(&mut chat, "/co", &all);
        assert_eq!(chat.focus, ChatFocus::Composer);
        let slash = chat.slash.as_ref().unwrap();
        assert!(slash.open());
        assert_eq!(slash.shown.len(), 2);
        assert_eq!(footer_of(&chat)[0].1, "run");
        // Down picks the next; Tab fills it in and closes the menu.
        press(&mut chat, "Down", '\0');
        let picked = chat.slash.as_ref().unwrap().picked().unwrap().name.clone();
        press(&mut chat, "Tab", '\t');
        sync(&mut chat, &all);
        assert_eq!(chat.draft, &*format!("/{picked} "));
        assert!(chat.slash.is_none());

        // Esc closes the menu and keeps the reply, then goes to the list.
        press(&mut chat, "Ctrl+Shift+Del", '\u{7f}');
        sync(&mut chat, &all);
        type_in(&mut chat, "/cl", &all);
        press(&mut chat, "Esc", '\u{1b}');
        sync(&mut chat, &all);
        assert!(!chat.slash.as_ref().unwrap().open());
        assert_eq!((&*chat.draft, chat.focus), ("/cl", ChatFocus::Composer));
        // Typing on opens it again; Enter sends the command picked.
        type_in(&mut chat, "e", &all);
        assert!(chat.slash.as_ref().unwrap().open());
        assert_eq!(press(&mut chat, "Enter", '\r'), Some(ChatDo::Send));
        assert_eq!(chat.draft, "/clear");
        press(&mut chat, "Esc", '\u{1b}');
        press(&mut chat, "Esc", '\u{1b}');
        assert_eq!(chat.focus, ChatFocus::List);
        sync(&mut chat, &all);
        assert!(chat.slash.is_none());

        // No command matches: Enter sends what was typed.
        press(&mut chat, "I", 'i');
        press(&mut chat, "Ctrl+Shift+Del", '\u{7f}');
        type_in(&mut chat, "/xyz", &all);
        assert!(!chat.slash.as_ref().unwrap().open());
        assert_eq!(press(&mut chat, "Enter", '\r'), Some(ChatDo::Send));
        assert_eq!(chat.draft, "/xyz");
    }

    fn footer_of(chat: &PaneChat) -> Vec<(String, String)> {
        chat_footer(chat, None, false, false, false, false, false)
    }

    #[test]
    fn a_copied_item_says_what_it_holds() {
        let tool = Item::Tool {
            id: "t".into(),
            name: "Bash".into(),
            gist: "ls".into(),
            input: "ls -la".into(),
            output: Some(ToolOut {
                text: "a\nb".into(),
                failed: false,
                ms: None,
            }),
        };
        assert_eq!(item_text(&tool), "Bash\nls -la\n\na\nb");
        let edit = Item::Edit {
            id: "e".into(),
            path: "src/a.rs".into(),
            diff: vec![
                DiffLine {
                    side: DiffSide::Removed,
                    text: "old".into(),
                },
                DiffLine {
                    side: DiffSide::Added,
                    text: "new".into(),
                },
            ],
            output: None,
        };
        assert_eq!(item_text(&edit), "src/a.rs\n-old\n+new");
        let said = Item::Assistant {
            id: "a".into(),
            at: None,
            blocks: Arc::new(crate::text::markdown::blocks(
                "# Done\n\nIt **works**.\n\n- one",
            )),
        };
        assert_eq!(item_text(&said), "# Done\n\nIt works.\n\n- one");
        let table = Item::Assistant {
            id: "t".into(),
            at: None,
            blocks: Arc::new(crate::text::markdown::blocks(
                "| a | b |\n|---|---|\n| 1 | 2 |",
            )),
        };
        assert_eq!(item_text(&table), "| a | b |\n| --- | --- |\n| 1 | 2 |");
    }

    #[test]
    fn the_waiting_panel_shows_the_last_rows_but_empty_ones() {
        let rows = |texts: &[&str]| -> ChatRows {
            texts
                .iter()
                .map(|t| ((*t).to_owned(), Vec::new()))
                .collect()
        };
        let got = last_rows(rows(&["a", "b", "c", "", " "]), 2);
        assert_eq!(got, rows(&["b", "c"]));
    }

    #[test]
    fn the_agents_model_menu_takes_every_key_while_it_shows() {
        let mut chat = with_items(vec![user("u1", "one")]);
        chat.focus = ChatFocus::Composer;
        chat.draft.set("kept");
        chat.picker = Some(Arc::new(Menu {
            arrows: true,
            ..Menu::default()
        }));
        assert_eq!(press(&mut chat, "Down", 'j'), Some(ChatDo::MenuKey("Down")));
        assert_eq!(press(&mut chat, "Ctrl+K", 'k'), Some(ChatDo::MenuKey("Up")));
        assert_eq!(
            press(&mut chat, "Enter", '\r'),
            Some(ChatDo::MenuKey("Enter"))
        );
        assert_eq!(
            press(&mut chat, "Esc", '\u{1b}'),
            Some(ChatDo::MenuKey("esc"))
        );
        assert_eq!(
            press(&mut chat, "BackSpace", '\u{8}'),
            Some(ChatDo::MenuKey("backspace"))
        );
        // Letters search it, the reply kept as it was.
        assert_eq!(
            press(&mut chat, "S", 's'),
            Some(ChatDo::MenuText("s".into()))
        );
        assert_eq!(press(&mut chat, "Shift+Tab", '\t'), None);
        assert_eq!(chat.draft, "kept");
        // Left and Right only where they change its effort.
        assert_eq!(press(&mut chat, "Left", '\0'), None);
        let hinted = |chat: &PaneChat| chat_footer(chat, None, true, true, true, true, false);
        assert!(!hinted(&chat).iter().any(|(_, said)| said == "effort"));
        assert!(!hinted(&chat).iter().any(|(_, said)| said == "send"));
        chat.picker = Some(Arc::new(Menu {
            arrows: true,
            sideways: true,
            ..Menu::default()
        }));
        assert_eq!(
            press(&mut chat, "Right", '\0'),
            Some(ChatDo::MenuKey("Right"))
        );
        assert!(
            hinted(&chat)
                .iter()
                .any(|(k, said)| k == "Left / Right" && said == "effort")
        );
        // Gone with the menu.
        chat.picker = None;
        assert_eq!(press(&mut chat, "Enter", '\r'), Some(ChatDo::Send));
    }

    #[test]
    fn shift_tab_steps_the_mode_from_the_list_and_the_reply_box() {
        let mut chat = with_items(vec![user("u1", "one")]);
        assert_eq!(press(&mut chat, "Shift+Tab", '\t'), Some(ChatDo::NextMode));
        chat.focus = ChatFocus::Composer;
        chat.draft.set("/co");
        assert_eq!(press(&mut chat, "Shift+Tab", '\t'), Some(ChatDo::NextMode));
        assert_eq!(chat.draft, "/co");
        // Hinted only where the agent has modes.
        let has = |modes| {
            footer(ChatFocus::List, true, false, modes, false, None)
                .iter()
                .any(|(k, _)| k == "Shift+Tab")
        };
        assert!(has(true) && !has(false));
        // It means nothing else in the chat (K1).
        let others: Vec<&str> = (LIST_KEYS.iter().map(|b| b.chord))
            .chain(COMPOSER_KEYS.iter().map(|b| b.chord))
            .chain(SLASH_KEYS.iter().map(|b| b.chord))
            .chain(ASK_KEYS.iter().map(|b| b.chord))
            .collect();
        assert!(!others.contains(&"Shift+Tab"));
    }

    #[test]
    fn alt_shift_a_picks_the_model_from_the_list_and_the_reply_box() {
        let mut chat = with_items(vec![user("u1", "one")]);
        assert_eq!(
            press(&mut chat, "Alt+Shift+A", 'A'),
            Some(ChatDo::PickModel)
        );
        chat.focus = ChatFocus::Composer;
        chat.draft.set("hi");
        assert_eq!(
            press(&mut chat, "Alt+Shift+A", 'A'),
            Some(ChatDo::PickModel)
        );
        assert_eq!(chat.draft, "hi");
        // Hinted only where gerdr can switch the agent's model.
        let has = |models| {
            (footer(ChatFocus::List, true, false, false, models, None).iter())
                .any(|(k, said)| k == "Alt+Shift+A" && said == "model")
        };
        assert!(has(true) && !has(false));
        let others: Vec<&str> = (LIST_KEYS.iter().map(|b| b.chord))
            .chain(COMPOSER_KEYS.iter().map(|b| b.chord))
            .chain(SLASH_KEYS.iter().map(|b| b.chord))
            .chain(ASK_KEYS.iter().map(|b| b.chord))
            .chain(MODE_KEYS.iter().map(|b| b.chord))
            .collect();
        assert!(!others.contains(&MODEL_KEYS[0].chord));
        assert!(crate::keys::hint_key(MODEL_KEYS[0].chord).is_some());
    }

    #[test]
    fn alt_shift_e_picks_the_effort_from_the_list_and_the_reply_box() {
        let mut chat = with_items(vec![user("u1", "one")]);
        assert_eq!(
            press(&mut chat, "Alt+Shift+E", 'E'),
            Some(ChatDo::PickEffort)
        );
        chat.focus = ChatFocus::Composer;
        chat.draft.set("hi");
        assert_eq!(
            press(&mut chat, "Alt+Shift+E", 'E'),
            Some(ChatDo::PickEffort)
        );
        assert_eq!(chat.draft, "hi");
        // Hinted only where gerdr can switch the agent's effort.
        let has = |chat: &PaneChat, efforts| {
            (chat_footer(chat, None, false, false, efforts, false, false).iter())
                .any(|(k, said)| k == "Alt+Shift+E" && said == "effort")
        };
        assert!(has(&chat, true) && !has(&chat, false));
        let others: Vec<&str> = (LIST_KEYS.iter().map(|b| b.chord))
            .chain(COMPOSER_KEYS.iter().map(|b| b.chord))
            .chain(SLASH_KEYS.iter().map(|b| b.chord))
            .chain(ASK_KEYS.iter().map(|b| b.chord))
            .chain(MODE_KEYS.iter().map(|b| b.chord))
            .chain(MODEL_KEYS.iter().map(|b| b.chord))
            .chain(ATTACH_KEYS.iter().map(|b| b.chord))
            .collect();
        assert!(!others.contains(&EFFORT_KEYS[0].chord));
        assert!(crate::keys::hint_key(EFFORT_KEYS[0].chord).is_some());
        // Typed bare, each agent's effort line opens the picker instead.
        assert!(effort_typed(AgentKind::Claude, "/effort"));
        assert!(effort_typed(AgentKind::Pi, "/thinking"));
        assert!(!effort_typed(AgentKind::Codex, "/model"));
        assert!(!effort_typed(AgentKind::Cursor, "/effort"));
    }

    #[test]
    fn alt_shift_c_compacts_from_the_list_and_the_reply_box() {
        let mut chat = with_items(vec![user("u1", "one")]);
        assert_eq!(press(&mut chat, "Alt+Shift+C", 'C'), Some(ChatDo::Compact));
        chat.focus = ChatFocus::Composer;
        chat.draft.set("hi");
        assert_eq!(press(&mut chat, "Alt+Shift+C", 'C'), Some(ChatDo::Compact));
        assert_eq!(chat.draft, "hi");
        // Hinted only for an agent that compacts.
        let has = |chat: &PaneChat, compacts| {
            (chat_footer(chat, None, false, false, false, compacts, false).iter())
                .any(|(k, said)| k == "Alt+Shift+C" && said == "compact")
        };
        assert!(has(&chat, true) && !has(&chat, false));
        let others: Vec<&str> = (LIST_KEYS.iter().map(|b| b.chord))
            .chain(COMPOSER_KEYS.iter().map(|b| b.chord))
            .chain(SLASH_KEYS.iter().map(|b| b.chord))
            .chain(ASK_KEYS.iter().map(|b| b.chord))
            .chain(MODE_KEYS.iter().map(|b| b.chord))
            .chain(MODEL_KEYS.iter().map(|b| b.chord))
            .chain(EFFORT_KEYS.iter().map(|b| b.chord))
            .chain(ATTACH_KEYS.iter().map(|b| b.chord))
            .collect();
        assert!(!others.contains(&COMPACT_KEYS[0].chord));
        assert!(crate::keys::hint_key(COMPACT_KEYS[0].chord).is_some());
        assert!(
            !others.contains(&SIDES_KEYS[0].chord) && SIDES_KEYS[0].chord != COMPACT_KEYS[0].chord
        );
        assert!(crate::keys::hint_key(SIDES_KEYS[0].chord).is_some());
    }

    #[test]
    fn alt_enter_sends_the_other_way_and_esc_takes_a_held_reply_back() {
        let mut chat = with_items(vec![user("u1", "one")]);
        chat.focus = ChatFocus::Composer;
        chat.draft.set("hi");
        assert_eq!(press(&mut chat, "Enter", '\r'), Some(ChatDo::Send));
        assert_eq!(press(&mut chat, "Alt+Enter", '\r'), Some(ChatDo::SendOther));
        // A reply held for the compact: Esc takes it back, the box keeps the keys.
        chat.held = true;
        let held = chat_footer(&chat, None, false, false, false, true, false);
        assert!(held.contains(&("Esc".into(), "take back".into())));
        assert!(!held.iter().any(|(k, _)| k == "Enter" || k == "Alt+Enter"));
        assert_eq!(press(&mut chat, "Esc", '\u{1b}'), Some(ChatDo::TakeBack));
        assert_eq!((&*chat.draft, chat.focus), ("hi", ChatFocus::Composer));
        chat.held = false;
        assert_eq!(press(&mut chat, "Esc", '\u{1b}'), None);
        assert_eq!(chat.focus, ChatFocus::List);
        // Each hinted with what it does; Alt+Enter only for an agent that compacts.
        chat.focus = ChatFocus::Composer;
        let hints =
            |compacts, first| chat_footer(&chat, None, false, false, false, compacts, first);
        let has = |hints: &[(String, String)], key: &str, said: &str| {
            hints.iter().any(|(k, s)| k == key && s == said)
        };
        assert!(has(&hints(true, true), "Enter", "compact and send"));
        assert!(has(&hints(true, true), "Alt+Enter", "send"));
        assert!(has(&hints(true, false), "Enter", "send"));
        assert!(has(&hints(true, false), "Alt+Enter", "compact and send"));
        assert!(!hints(false, false).iter().any(|(k, _)| k == "Alt+Enter"));
        let others: Vec<&str> = (LIST_KEYS.iter().map(|b| b.chord))
            .chain(SLASH_KEYS.iter().map(|b| b.chord))
            .chain(ASK_KEYS.iter().map(|b| b.chord))
            .chain(MODE_KEYS.iter().map(|b| b.chord))
            .chain(MODEL_KEYS.iter().map(|b| b.chord))
            .chain(EFFORT_KEYS.iter().map(|b| b.chord))
            .chain(COMPACT_KEYS.iter().map(|b| b.chord))
            .chain(ATTACH_KEYS.iter().map(|b| b.chord))
            .collect();
        assert!(!others.contains(&"Alt+Enter"));
    }

    #[test]
    fn gerdrs_list_has_the_keys_and_the_footer_of_an_agents_menu() {
        let mut chat = with_items(vec![user("u1", "one")]);
        let list = pick::List::new(pick::What::Effort, pick::levels(&["low", "high"]), None);
        chat.picker = Some(Arc::new(list.menu()));
        chat.list = Some(list);
        assert_eq!(
            press(&mut chat, "Down", '\0'),
            Some(ChatDo::MenuKey("Down"))
        );
        assert_eq!(
            press(&mut chat, "h", 'h'),
            Some(ChatDo::MenuText("h".into()))
        );
        assert!(
            chat_footer(&chat, None, false, true, true, false, false)
                .iter()
                .any(|(_, said)| said == "pick")
        );
    }

    #[test]
    fn left_fills_the_empty_reply_with_the_suggestion() {
        let mut chat = with_items(vec![user("u1", "one")]);
        // None waits: Left does nothing and isn't hinted.
        assert_eq!(press(&mut chat, "Left", '\0'), None);
        assert_eq!((&*chat.draft, chat.focus), ("", ChatFocus::List));
        assert!(!footer_of(&chat).iter().any(|(k, _)| k == "Left"));
        chat.suggestion = Some("commit this".into());
        assert!(footer_of(&chat).contains(&("Left".into(), "fill in".into())));
        // From the list it fills the reply and goes there, to send or change.
        press(&mut chat, "Left", '\0');
        assert_eq!(
            (&*chat.draft, chat.focus),
            ("commit this", ChatFocus::Composer)
        );
        assert_eq!(press(&mut chat, "Enter", '\r'), Some(ChatDo::Send));
        // In a reply written, Left moves the caret as ever.
        chat.draft.set("ab");
        press(&mut chat, "Left", '\0');
        chat.draft
            .key(&ModifiersState::default(), Keysym::x, Keysym::x);
        assert_eq!(chat.draft, "axb");
        assert!(!footer_of(&chat).iter().any(|(k, _)| k == "Left"));
        // The empty reply box takes it too.
        chat.draft.clear();
        press(&mut chat, "Left", '\0');
        assert_eq!(chat.draft, "commit this");
    }

    #[test]
    fn the_chat_keys_agree_with_their_hints() {
        for (chord, _) in key_table::f1_rows(LIST_KEYS)
            .into_iter()
            .chain(key_table::f1_rows(COMPOSER_KEYS))
        {
            assert!(crate::keys::hint_key(chord).is_some(), "{chord}");
        }
    }

    #[test]
    fn show_whole_plan_opens_its_card_in_the_list() {
        let mut chat = with_items(vec![user("u1", "one")]);
        assert_eq!(show_plan(&mut chat, None), None);
        assert!(chat.unfolded.is_empty());
        let plan = crate::chat::parse::plan_item("p".into(), None, "# Plan\n\nDo it.");
        let mut chat = with_items(vec![user("u1", "one"), plan, user("u2", "two")]);
        let ask = Some(crate::chat::live::PendingAsk {
            ask: "a1".into(),
            tool: "ExitPlanMode".into(),
            gist: String::new(),
            input: "# Plan\n\nDo it.".into(),
            questions: Vec::new(),
            choices: Vec::new(),
            plan: true,
            tui_prompts: false,
            since: Instant::now(),
        });
        chat.focus = ChatFocus::Composer;
        assert_eq!(show_plan(&mut chat, ask.as_ref()), Some(1));
        assert!(chat.unfolded.contains("p"));
        // The panel's peek folds: the card shows the plan.
        assert!(!chrome::ask_open(ask.as_ref().unwrap(), &chat.unfolded));
        assert_eq!((chat.picked, chat.focus), (Some(1), ChatFocus::List));
    }

    #[test]
    fn ctrl_shift_o_reviews_the_picked_plan_or_the_one_waited_on() {
        let review = |chat: &PaneChat, ask: Option<&PendingAsk>| {
            (chat_footer(chat, ask, false, false, false, false, false).iter())
                .any(|(k, said)| k == "Ctrl+Shift+O" && said == "review plan")
        };
        let plan = |id: &str| crate::chat::parse::plan_item(id.into(), None, "# Plan\n");
        let mut chat = with_items(vec![plan("p1"), user("u1", "one"), plan("p2")]);
        // Nothing picked, nothing waits: nothing to review.
        assert_eq!(press(&mut chat, "Ctrl+Shift+O", 'O'), None);
        assert!(!review(&chat, None));
        chat.picked = Some(0);
        assert!(review(&chat, None));
        assert_eq!(
            press(&mut chat, "Ctrl+Shift+O", 'O'),
            Some(ChatDo::Review("p1".into()))
        );
        // Not a plan's row: none, but the plan waited on.
        chat.picked = Some(1);
        assert_eq!(press(&mut chat, "Ctrl+Shift+O", 'O'), None);
        let ask = Some(crate::chat::live::PendingAsk {
            ask: "a1".into(),
            tool: "ExitPlanMode".into(),
            gist: String::new(),
            input: "# Plan\n".into(),
            questions: Vec::new(),
            choices: Vec::new(),
            plan: true,
            tui_prompts: false,
            since: Instant::now(),
        });
        assert!(review(&chat, ask.as_ref()));
        assert_eq!(
            press_on(&mut chat, ask.as_ref(), "Ctrl+Shift+O", 'O'),
            Some(ChatDo::Review("p2".into()))
        );
        // From the reply box too, its draft kept.
        chat.focus = ChatFocus::Composer;
        chat.draft.set("hi");
        assert_eq!(
            press_on(&mut chat, ask.as_ref(), "Ctrl+Shift+O", 'O'),
            Some(ChatDo::Review("p2".into()))
        );
        assert_eq!(chat.draft, "hi");
        key_table::check(PLAN_KEYS, &[()]);
    }

    #[test]
    fn an_asks_keys_answer_it_and_show_what_it_would_run() {
        let mut chat = with_items(vec![user("u1", "one")]);
        // No card: no answer.
        assert_eq!(press(&mut chat, "Ctrl+Enter", '\r'), None);
        let ask = Some(crate::chat::live::PendingAsk {
            ask: "q1".into(),
            tool: "Bash".into(),
            gist: "ls".into(),
            input: "{}".into(),
            questions: Vec::new(),
            choices: Vec::new(),
            plan: false,
            tui_prompts: false,
            since: Instant::now(),
        });
        let allow = Some(ChatDo::Answer(AskReply::Allow));
        assert_eq!(press_on(&mut chat, ask.as_ref(), "Ctrl+Enter", '\r'), allow);
        let deny = Some(ChatDo::Answer(AskReply::Deny));
        assert_eq!(
            press_on(&mut chat, ask.as_ref(), "Ctrl+Shift+Enter", '\r'),
            deny
        );
        // From the reply box too, nothing typed into it.
        chat.focus = ChatFocus::Composer;
        assert_eq!(press_on(&mut chat, ask.as_ref(), "Ctrl+Enter", '\r'), allow);
        press_on(&mut chat, ask.as_ref(), "Alt+Shift+I", 'I');
        assert!(chat.unfolded.contains(&chrome::ask_key("q1")));
        press_on(&mut chat, ask.as_ref(), "Alt+Shift+I", 'I');
        assert!(chat.unfolded.is_empty());
        assert_eq!(chat.draft, "");
        // The footer says them in the buttons' words.
        let asked = ask.as_ref().unwrap();
        let hints: Vec<(String, String)> = [
            ("Ctrl+Enter", "allow"),
            ("Ctrl+Shift+Enter", "deny"),
            ("Alt+Shift+I", "show input"),
        ]
        .map(|(k, s)| (k.to_owned(), s.to_owned()))
        .into();
        assert_eq!(ask_footer(asked, false, "input"), hints);
        assert_eq!(ask_footer(asked, true, "input")[2].1, "fold input");
        assert_eq!(ask_footer(asked, true, "plan")[2].1, "fold plan");
        // Their chords parse and mean nothing else in the chat (K1).
        key_table::check(ASK_KEYS, &[()]);
        let others: Vec<&str> = (LIST_KEYS.iter().map(|b| b.chord))
            .chain(COMPOSER_KEYS.iter().map(|b| b.chord))
            .collect();
        assert!(ASK_KEYS.iter().all(|b| !others.contains(&b.chord)));
    }

    #[test]
    fn an_acp_asks_own_answers_are_picked_by_their_place_on_its_card() {
        let mut chat = with_items(vec![user("u1", "one")]);
        let c = |label: &str, kind: &str| Choice {
            label: label.into(),
            kind: kind.into(),
        };
        // Grok's shell ask, in its order: always first, once second.
        let ask = crate::chat::live::PendingAsk {
            ask: "q1".into(),
            tool: "Bash".into(),
            gist: "python3 -c".into(),
            input: "{}".into(),
            questions: Vec::new(),
            choices: vec![
                c("Yes, and don't ask again for bash commands", "allow_always"),
                c("Yes, proceed", "allow_once"),
                c("No, and tell Grok what to do differently", "reject_once"),
                c("No, and don't ask again for this command", "reject_always"),
            ],
            plan: false,
            tui_prompts: true,
            since: Instant::now(),
        };
        // From the left: the agent's order, allow once last (rightmost).
        assert_eq!(chrome::choice_order(&ask.choices), [0, 2, 3, 1]);
        let pick = |chat: &mut PaneChat, keys| press_on(chat, Some(&ask), keys, '!');
        let choice = |i| Some(ChatDo::Answer(AskReply::Choice(i)));
        assert_eq!(pick(&mut chat, "Alt+Shift+1"), choice(0));
        assert_eq!(pick(&mut chat, "Alt+Shift+4"), choice(1));
        assert_eq!(pick(&mut chat, "Alt+Shift+5"), None);
        // Allow and Deny still go once.
        assert_eq!(
            pick(&mut chat, "Ctrl+Enter"),
            Some(ChatDo::Answer(AskReply::Allow))
        );
        assert_eq!(choice_of(&ask.choices, AskReply::Allow), Some(1));
        assert_eq!(choice_of(&ask.choices, AskReply::Deny), Some(2));
        // The footer says each in its button's words, cut short.
        let footer = ask_footer(&ask, false, "input");
        assert_eq!(footer[0], ("Ctrl+Enter".into(), "yes, proceed".into()));
        assert_eq!(
            footer[1],
            (
                "Ctrl+Shift+Enter".into(),
                "no, and tell Grok what to do…".into()
            )
        );
        assert_eq!(footer[3].0, "Alt+Shift+1");
        assert_eq!(footer.len(), 3 + 4);
        // Their chords parse and mean nothing else in the chat (K1).
        key_table::check(CHOICE_KEYS, &[0, 9]);
        let others: Vec<&str> = (LIST_KEYS.iter().map(|b| b.chord))
            .chain(COMPOSER_KEYS.iter().map(|b| b.chord))
            .chain(ASK_KEYS.iter().map(|b| b.chord))
            .chain(MODE_KEYS.iter().map(|b| b.chord))
            .chain(MODEL_KEYS.iter().map(|b| b.chord))
            .chain(EFFORT_KEYS.iter().map(|b| b.chord))
            .chain(COMPACT_KEYS.iter().map(|b| b.chord))
            .collect();
        assert!(CHOICE_KEYS.iter().all(|b| !others.contains(&b.chord)));
    }

    #[test]
    fn auto_approve_switches_only_for_an_agent_that_can() {
        let mut chat = with_items(vec![user("u1", "one")]);
        let hinted = |chat: &PaneChat| {
            (chat_footer(chat, None, false, false, false, false, false).iter())
                .any(|(k, said)| k == "Alt+Shift+Y" && said == "auto-approve")
        };
        assert_eq!(press(&mut chat, "Alt+Shift+Y", 'Y'), None);
        assert!(!hinted(&chat));
        chat.said.shown.auto_approve = Some("off".into());
        assert_eq!(
            press(&mut chat, "Alt+Shift+Y", 'Y'),
            Some(ChatDo::AutoApprove)
        );
        assert!(hinted(&chat));
        chat.focus = ChatFocus::Composer;
        assert_eq!(
            press(&mut chat, "Alt+Shift+Y", 'Y'),
            Some(ChatDo::AutoApprove)
        );
        assert_eq!(crate::chat::drive::auto_line(true), "/always-approve on");
        assert_eq!(chrome::auto_label("unknown"), "Auto-approve ?");
        // Its chord means nothing else in the chat (K1).
        let others: Vec<&str> = (LIST_KEYS.iter().map(|b| b.chord))
            .chain(COMPOSER_KEYS.iter().map(|b| b.chord))
            .chain(SLASH_KEYS.iter().map(|b| b.chord))
            .chain(ASK_KEYS.iter().map(|b| b.chord))
            .chain(MODE_KEYS.iter().map(|b| b.chord))
            .chain(MODEL_KEYS.iter().map(|b| b.chord))
            .chain(EFFORT_KEYS.iter().map(|b| b.chord))
            .chain(COMPACT_KEYS.iter().map(|b| b.chord))
            .chain(SIDES_KEYS.iter().map(|b| b.chord))
            .chain(ATTACH_KEYS.iter().map(|b| b.chord))
            .chain(CHOICE_KEYS.iter().map(|b| b.chord))
            .collect();
        assert!(!others.contains(&AUTO_KEYS[0].chord));
        key_table::check(AUTO_KEYS, &[()]);
    }

    /// Two questions: a size, one pick; fruits, several.
    fn questions_ask() -> PendingAsk {
        use crate::chat::live::QuestionOption;
        let q = |text: &str, labels: &[&str], multi| Question {
            question: text.into(),
            header: String::new(),
            options: (labels.iter())
                .map(|l| QuestionOption {
                    label: (*l).into(),
                    description: String::new(),
                })
                .collect(),
            multi,
        };
        PendingAsk {
            ask: "q2".into(),
            tool: "AskUserQuestion".into(),
            gist: String::new(),
            input: String::new(),
            questions: vec![
                q("Size?", &["Small", "Big"], false),
                q("Fruits?", &["Apple", "Pear", "Fig"], true),
            ],
            choices: Vec::new(),
            plan: false,
            tui_prompts: false,
            since: Instant::now(),
        }
    }

    #[test]
    fn a_questions_card_takes_the_keys_till_its_answers_go() {
        let mut chat = with_items(vec![user("u1", "one")]);
        let ask = Some(questions_ask());
        // Not a permission: Ctrl+Enter allows nothing.
        assert_eq!(press_on(&mut chat, ask.as_ref(), "Ctrl+Enter", '\r'), None);
        // A digit picks; one pick goes on to the next question.
        assert_eq!(press_on(&mut chat, ask.as_ref(), "2", '2'), None);
        assert_eq!(chat.card.at, 1);
        // Space ticks the row the keys are on; Down moves; a digit ticks.
        press_on(&mut chat, ask.as_ref(), "Space", ' ');
        press_on(&mut chat, ask.as_ref(), "Down", '\0');
        press_on(&mut chat, ask.as_ref(), "Space", ' ');
        press_on(&mut chat, ask.as_ref(), "3", '3');
        press_on(&mut chat, ask.as_ref(), "2", '2');
        assert_eq!(
            chat.card.answer(&questions_ask().questions, 1).as_deref(),
            Some("Apple, Fig")
        );
        // On Other the keys write, digits and Space too; Esc steps back.
        press_on(&mut chat, ask.as_ref(), "4", '4');
        for (key, c) in [("K", 'k'), ("Space", ' '), ("2", '2')] {
            assert_eq!(press_on(&mut chat, ask.as_ref(), key, c), None);
        }
        assert_eq!(chat.card.other[1], "k 2");
        assert_eq!(chat.draft, "", "nothing went to the reply box");
        press_on(&mut chat, ask.as_ref(), "Esc", '\x1b');
        assert_eq!(chat.card.row, 2);
        // Left shows the question before; Enter the next again.
        press_on(&mut chat, ask.as_ref(), "Left", '\0');
        assert_eq!((chat.card.at, chat.card.row), (0, 1));
        assert_eq!(press_on(&mut chat, ask.as_ref(), "Enter", '\r'), None);
        assert_eq!(chat.card.at, 1);
        // On the last, Enter submits them all.
        let Some(ChatDo::Answers(answers)) = press_on(&mut chat, ask.as_ref(), "Enter", '\r')
        else {
            panic!("the answers");
        };
        assert_eq!(answers["Size?"], "Big");
        assert_eq!(answers["Fruits?"], "Apple, Fig, k 2");
        // Esc off Other gives the questions back to the agent's menu.
        let pass = Some(ChatDo::Answer(AskReply::Pass));
        assert_eq!(press_on(&mut chat, ask.as_ref(), "Esc", '\x1b'), pass);
        // The reply box keeps its keys: Enter sends, a digit is typed.
        chat.focus = ChatFocus::Composer;
        press_on(&mut chat, ask.as_ref(), "1", '1');
        assert_eq!(chat.draft, "1");
        assert_eq!(
            press_on(&mut chat, ask.as_ref(), "Enter", '\r'),
            Some(ChatDo::Send)
        );
    }

    #[test]
    fn submit_waits_for_every_answer() {
        let mut chat = with_items(Vec::new());
        let ask = Some(questions_ask());
        press_on(&mut chat, ask.as_ref(), "Right", '\0');
        press_on(&mut chat, ask.as_ref(), "1", '1');
        // The size has none: Enter shows it, sending nothing.
        assert_eq!(press_on(&mut chat, ask.as_ref(), "Enter", '\r'), None);
        assert_eq!(chat.card.at, 0);
        assert!(!chat.card.view(ask.as_ref().unwrap()).ready());
        press_on(&mut chat, ask.as_ref(), "1", '1');
        assert!(matches!(
            press_on(&mut chat, ask.as_ref(), "Enter", '\r'),
            Some(ChatDo::Answers(_))
        ));
    }

    #[test]
    fn the_cards_footer_says_its_keys_in_its_buttons_words() {
        let ask = questions_ask();
        let mut card = Card::default();
        let hints: Vec<(String, String)> = [
            ("Enter", "next"),
            ("1–9 / Space", "pick"),
            ("Up / Down", "choose"),
            ("Left / Right", "question"),
            ("Esc", "answer in terminal"),
        ]
        .map(|(k, s)| (k.to_owned(), s.to_owned()))
        .into();
        assert_eq!(card_footer(&card, &ask), hints);
        card.sync(&ask);
        card.go(&ask.questions, 1);
        let last = card_footer(&card, &ask);
        assert_eq!(last[0], ("Enter".to_owned(), "submit".to_owned()));
        assert_eq!(last[1].1, "tick");
        // On Other: no digits, no question keys, Esc steps back.
        card.row = 3;
        let other = card_footer(&card, &ask);
        assert!(
            other
                .iter()
                .all(|(k, _)| !k.contains('1') && !k.contains("Left"))
        );
        assert_eq!(other.last().unwrap().1, "back");
        let ctxs = [false, true].map(|b| CardCtx {
            many: b,
            multi: b,
            last: b,
            other: b,
            typing: b,
        });
        key_table::check(CARD_KEYS, &ctxs);
        // While the card has the keys, the list's hints lose its keys.
        let chat = with_items(Vec::new());
        let hints = chat_footer(&chat, Some(&ask), false, false, false, false, false);
        assert!(hints.iter().all(|(k, s)| k != "Space" || s != "fold"));
        assert!(hints.iter().any(|(k, _)| k == "Y"));
    }

    #[test]
    fn a_press_off_the_words_selects_nothing() {
        let mut chat = with_items(vec![user("u1", "one")]);
        assert!(!chat.press_text(None, false, 1));
        assert_eq!((chat.pick.is_none(), chat.pick_by), (true, None));
    }

    #[test]
    fn the_list_scrolls_in_its_chat_and_follows_new_items_at_its_bottom() {
        let b = Bounds {
            max: 500.0,
            notch: NOTCH_PX,
            unit: 1.0,
            next: 1.0,
            prev: 1.0,
            view: 200.0,
        };
        let now = Instant::now();
        let mut chat = with_items(vec![user("u1", "one")]);
        chat.stick = true;
        // Following new items, it stands at its bottom.
        assert!(!chat.scroll_tick(now, b, || 0));
        assert_eq!(chat.top, 500.0);
        // The wheel up stops following; down does not.
        chat.wheel(Motion::Wheel(1.0), now, b);
        assert!(chat.stick);
        chat.wheel(Motion::Wheel(-1.0), now, b);
        assert!(!chat.stick);
        // At the top with earlier messages to read, the tick says so.
        chat.scroll_to(Some(0.0));
        chat.earlier = true;
        assert!(chat.scroll_tick(now + Duration::from_secs(1), b, || 0));
        assert_eq!(chat.top, 0.0);
        // To its bottom, it follows again; a page stops that.
        chat.scroll_to(None);
        assert!(chat.stick);
        chat.page(1, b, now);
        assert!(!chat.stick);
    }
}

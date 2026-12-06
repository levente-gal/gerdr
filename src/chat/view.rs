//! The chat in gerdr: flipping a pane between its chat and its screen,
//! the chat's keys, pointer and scrolling, and what it sends to the agent.
//!
//! A pane shows its chat while it was asked to (`PaneChat::shown`) and herdr
//! still finds an agent in it: one that quit leaves its shell, and the
//! screen shows again. The chats of the shown tab are followed by the tail
//! thread; hidden ones (Screen, or a tab out of sight) are not, and are
//! read again once shown (`chats_sync`).

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use smithay::{
    desktop::Window,
    input::keyboard::{Keysym, ModifiersState},
    reexports::calloop::channel,
    utils::{Logical, Point},
};

use super::{
    ChatFocus, Event, Item, PaneChat, Reading,
    btw::{self, Follow, Side, SideState},
    commands::{self, Command, Slash},
    drive::{Act, Done, Driver, Facts, Menu as OwnMenu},
    files,
    live::{Answers, AskReply, Choice, PendingAsk, Question},
    mode, model, model_menu,
    offers::{self, Offers},
    pick,
    questions::Card,
    rows::{rows, unread},
    screen::{self, Effect, Screen},
    tail::Tail,
};
use crate::features::lower_first;
use crate::{
    ChatRows, Gerdr, Pane, Workspace,
    agents::integrations::{ModelSwitch, PickedFor, caps},
    ai_work::{AgentKind, locate::Homes},
    chrome::{self, CardHit, ChatHit, ChatLayout, ChatView, FieldSpot, WaitKey},
    panes::herdr::{AgentInfo, AgentSession, AgentStatus, Herdr},
    text::markdown::{DocBlock, ItemMark, Styled},
    ui::key_table::{self, Binding},
    ui::pointer::{Grab, Owner},
    ui::scroll::{Bounds, Motion, NOTCH_PX, Scroll},
    ui::text_field::{self, TextField},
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
const ATTACH_KEYS: &[Binding<(), ()>] = &[Binding {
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

fn press_hit(
    chat: &mut PaneChat,
    hit: ChatHit,
    view: &ChatView,
    layout: &ChatLayout,
) -> Option<ChatDo> {
    if !matches!(hit, ChatHit::Item(_)) {
        (chat.pick, chat.pick_by) = (None, None);
    }
    match hit {
        ChatHit::Item(i) => {
            chat.picked = Some(i);
            chat.focus = ChatFocus::List;
        }
        ChatHit::Fold(i) => {
            chat.picked = Some(i);
            let row = rows(&chat.items, &chat.unfolded).get(i).cloned();
            if let Some(id) = row.and_then(|row| row.fold_key(&chat.items))
                && !chat.unfolded.remove(&id)
            {
                chat.unfolded.insert(id);
            }
        }
        ChatHit::ShowAll(i) => {
            chat.picked = Some(i);
            let shown = rows(&chat.items, &chat.unfolded);
            if let Some(id) = shown.get(i).and_then(|row| row.fold_key(&chat.items)) {
                chat.unfolded.insert(chrome::whole_key(&id));
                chat.unfolded.insert(id);
            }
        }
        ChatHit::Path(i) => return Some(ChatDo::OpenPath(i)),
        ChatHit::CopyCode(item, k) => return layout.code(item, k).map(ChatDo::CopyCode),
        ChatHit::Link(item, k) => return layout.link(item, k).map(ChatDo::OpenLink),
        ChatHit::Earlier => return Some(ChatDo::Earlier),
        ChatHit::Key(key) => return Some(ChatDo::WaitKey(key)),
        ChatHit::Composer => {
            chat.focus = ChatFocus::Composer;
            return Some(ChatDo::Field);
        }
        ChatHit::Command(i) if chat.slash.as_ref().is_some_and(|s| s.files.is_some()) => {
            attach_from_menu(chat, i);
        }
        ChatHit::Attach => return Some(ChatDo::PickFiles),
        ChatHit::Attached(i) => {
            if i < chat.attached.len() {
                chat.attached.remove(i);
            }
        }
        ChatHit::Command(i) => {
            let line = (chat.slash.as_ref())
                .and_then(|slash| slash.shown.get(i).map(|c| slash.all[*c].line()));
            if let Some(line) = line {
                chat.draft.set(&format!("{line} "));
                chat.focus = ChatFocus::Composer;
                chat.slash = None;
            }
        }
        ChatHit::Send if view.held => return Some(ChatDo::TakeBack),
        ChatHit::Send => return Some(ChatDo::Send),
        ChatHit::SendMore => return Some(ChatDo::SendMenu),
        ChatHit::Bottom => return Some(ChatDo::Bottom),
        ChatHit::Pinned(i) => {
            chat.picked = Some(i);
            chat.focus = ChatFocus::List;
            let to = chrome::chat_item_span(view, i).map_or(0, |(y, _)| y);
            return Some(ChatDo::ScrollTo(f64::from(to)));
        }
        ChatHit::Mode(i) => return view.modes.get(i).cloned().map(ChatDo::PickMode),
        ChatHit::Model => return Some(ChatDo::PickModel),
        ChatHit::Effort => return Some(ChatDo::PickEffort),
        ChatHit::Compact => return Some(ChatDo::Compact),
        ChatHit::AutoApprove => return Some(ChatDo::AutoApprove),
        ChatHit::Sides => return Some(ChatDo::Sides),
        ChatHit::Side(n) => return Some(ChatDo::ShowSide(n)),
        ChatHit::Answer(reply) => return Some(ChatDo::Answer(reply)),
        ChatHit::AskMore => return Some(ChatDo::Choices),
        ChatHit::Card(hit) => {
            let answers = card_press(chat, view.ask.as_ref(), hit);
            if hit == CardHit::Other {
                return Some(ChatDo::Field);
            }
            return answers.filter(|act| matches!(act, ChatDo::Answers(_)));
        }
        ChatHit::AskFold => {
            if let Some(ask) = &view.ask {
                let key = chrome::ask_key(&ask.ask);
                if !chat.unfolded.remove(&key) {
                    chat.unfolded.insert(key);
                }
            }
        }
        ChatHit::AskPlan => {
            let i = show_plan(chat, view.ask.as_ref())?;
            let to = chrome::chat_item_span(view, i).map_or(0, |(y, _)| y)
                - chrome::chat_pin_room(view, i);
            return Some(ChatDo::ScrollTo(f64::from(to)));
        }
        ChatHit::AskReview => {
            return Some(
                match crate::chat::plan_review::asked_plan(chat, view.ask.as_ref()) {
                    Some(item_id) => ChatDo::Review(item_id.to_owned()),
                    None => ChatDo::Warn("The plan isn't in the chat yet"),
                },
            );
        }
        ChatHit::ReviewPlan(i) => {
            chat.picked = Some(i);
            let shown = rows(&chat.items, &chat.unfolded);
            if let Some(Item::Plan { id, .. }) = shown.get(i).and_then(|row| row.item(&chat.items))
            {
                return Some(ChatDo::Review(id.clone()));
            }
        }
        ChatHit::ShowScreen => return Some(ChatDo::ShowScreen),
        // Pressed before, as its key.
        ChatHit::Hint(_) => {}
        ChatHit::Scrollbar => return Some(ChatDo::BarDrag),
    }
    None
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

/// Whether `over`, the overlay on top at a chat's middle, hides it: the
/// small ones that come and go over everything don't.
fn covers_chat(over: Option<crate::overlay::Overlay>) -> bool {
    use crate::overlay::Overlay;
    over.is_some_and(|o| !matches!(o, Overlay::Tooltip | Overlay::Toasts | Overlay::Help))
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
/// is answered or fails; each change goes to `tx` as side `n` of the pane.
fn follow_side(
    herdr: &mut Herdr,
    pane_id: &str,
    kind: AgentKind,
    n: usize,
    mut follow: Follow,
    tx: &channel::Sender<(String, usize, Side)>,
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
        // The loop is gone only as gerdr quits.
        if follow.side != was
            && tx
                .send((pane_id.to_owned(), n, follow.side.clone()))
                .is_err()
        {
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

/// How a chat's list scrolls: in pixels, from its top to as far as its
/// items are higher than it.
fn chat_bounds(layout: &ChatLayout) -> Bounds {
    let view = f64::from(layout.list.size.h);
    Bounds {
        max: (f64::from(layout.content) - view).max(0.0),
        notch: NOTCH_PX,
        unit: 1.0,
        next: 1.0,
        prev: 1.0,
        view,
    }
}

/// The chat of herdr pane `pane_id`, among `workspaces`' panes and those
/// whose window is still to come.
pub(crate) fn chat_mut<'a>(
    workspaces: &'a mut [Workspace],
    pane_id: &str,
) -> Option<&'a mut PaneChat> {
    chats_mut(workspaces).find_map(|(id, chat)| (id == pane_id).then_some(chat))
}

/// The chat of pane `pane_id` among `workspaces`' panes and those whose
/// window is still to come.
pub(crate) fn chat_of<'a>(workspaces: &'a [Workspace], pane_id: &str) -> Option<&'a PaneChat> {
    let tabs = workspaces.iter().flat_map(|ws| &ws.tabs);
    tabs.flat_map(|tab| {
        let panes = (tab.panes.iter())
            .filter_map(|p| Some((p.herdr.as_ref()?.pane_id.as_str(), p.chat.as_deref()?)));
        let expected = (tab.expected.iter())
            .filter_map(|e| Some((e.herdr.as_ref()?.pane_id.as_str(), e.chat.as_deref()?)));
        panes.chain(expected)
    })
    .find_map(|(id, chat)| (id == pane_id).then_some(chat))
}

/// Every chat of `workspaces`, by herdr pane id.
fn chats_mut(workspaces: &mut [Workspace]) -> impl Iterator<Item = (&str, &mut PaneChat)> {
    workspaces
        .iter_mut()
        .flat_map(|ws| &mut ws.tabs)
        .flat_map(|tab| {
            let panes = (tab.panes.iter_mut())
                .filter_map(|p| Some((p.herdr.as_ref()?.pane_id.as_str(), p.chat.as_deref_mut()?)));
            let expected = (tab.expected.iter_mut())
                .filter_map(|e| Some((e.herdr.as_ref()?.pane_id.as_str(), e.chat.as_deref_mut()?)));
            panes.chain(expected)
        })
}

impl Gerdr {
    /// herdr's agent in pane `pane_id`, if it found one there.
    pub(crate) fn chat_agent(&self, pane_id: &str) -> Option<&AgentInfo> {
        self.session.agents.iter().find(|a| a.pane_id == pane_id)
    }

    /// Whether `pane` shows its chat in its place: it was asked to, and herdr
    /// still finds its agent. One that quit leaves its shell: the screen.
    pub(crate) fn chat_shown(&self, pane: &Pane) -> bool {
        pane.chat.as_ref().is_some_and(|c| c.shown)
            && (pane.herdr.as_ref()).is_some_and(|h| self.chat_agent(&h.pane_id).is_some())
    }

    /// Whether `window`'s pane shows its chat in its place.
    pub(crate) fn window_shows_chat(&self, window: &Window) -> bool {
        (self.workspaces.iter().flat_map(|ws| &ws.tabs))
            .flat_map(|tab| &tab.panes)
            .find(|p| &p.window == window)
            .is_some_and(|p| self.chat_shown(p))
    }

    /// Show the focused agent pane as a chat, or its screen again.
    pub(crate) fn toggle_chat(&mut self) {
        match self.tab().and_then(|tab| tab.focused_id()) {
            Some(id) => self.toggle_pane_chat(id),
            None => self.show_notice("No agent runs in this pane".into()),
        }
    }

    /// Show pane `id` of the active tab as its agent's chat, or its screen
    /// again (the prefix key, its bar's button, its bar's menu). Hiding the
    /// chat never stops the agent. A pane herdr finds no agent in has no
    /// chat: nothing changes.
    pub(crate) fn toggle_pane_chat(&mut self, id: u32) {
        let pane_id = (self.tab())
            .and_then(|tab| tab.herdr_pane(id))
            .map(|p| p.pane_id.clone());
        if !pane_id.is_some_and(|p| self.chat_agent(&p).is_some()) {
            return self.show_notice("No agent runs in this pane".into());
        }
        let (w, t) = match self.workspace() {
            Some(ws) => (self.active_workspace, ws.active_tab),
            None => return,
        };
        let Some(pane) = (self.workspaces[w].tabs[t].panes.iter_mut()).find(|p| p.id == id) else {
            return;
        };
        flip(&mut pane.chat);
        // Its window off screen or back, the chat followed or not.
        self.arrange();
        // The keys go to the chat, or to the window again.
        self.focus_pane(|_| Some(id));
    }

    /// The chats shown and followed brought in line with what shows and with
    /// herdr's agents, after a round of them: a chat whose agent came or
    /// went shows or hides.
    pub(crate) fn chats_refresh(&mut self) {
        // herdr and the hooks may name a side question's own conversation
        // the pane's (see `with_live_session`).
        for agent in &mut self.session.agents {
            if let Some(sides) = self.chats.sides.get_mut(&agent.pane_id) {
                btw::note_own(sides, agent.agent_session.as_ref());
                btw::note_own(sides, self.chats.live.sessions.get(&agent.pane_id));
                btw::main_of(sides, &mut agent.agent_session);
            }
        }
        self.chats_held_step();
        self.chats_held_sync();
        let shown: HashSet<String> = (self.workspaces.iter().flat_map(|ws| &ws.tabs))
            .flat_map(|tab| &tab.panes)
            .filter(|p| self.chat_shown(p))
            .filter_map(|p| Some(p.herdr.as_ref()?.pane_id.clone()))
            .collect();
        if shown == self.chat_jobs.shown {
            return self.chats_sync();
        }
        // `arrange` syncs them.
        self.arrange();
        // The keys go to the chat that came, or to the window again.
        if let Some(window) = self.tab().and_then(|tab| tab.focused.clone()) {
            self.focus(Some(window));
        }
    }

    /// Follow the chats shown in sight, and only those (checklist C6: a
    /// closed pane's, a hidden one's, one in a tab out of sight stop), and
    /// read the screens of those whose agent waits on the user.
    pub(crate) fn chats_sync(&mut self) {
        let mut shown = HashSet::new();
        let mut wanted = Vec::new();
        for (w, ws) in self.workspaces.iter().enumerate() {
            for (t, tab) in ws.tabs.iter().enumerate() {
                for pane in tab.panes.iter().filter(|p| self.chat_shown(p)) {
                    let Some(agent) =
                        (pane.herdr.as_ref()).and_then(|h| self.chat_agent(&h.pane_id))
                    else {
                        continue;
                    };
                    shown.insert(agent.pane_id.clone());
                    if self.is_visible(w, t) {
                        wanted.push(self.with_live_session(agent));
                    }
                }
            }
        }
        if !shown.is_empty() {
            self.install_live_hooks();
        }
        self.chat_jobs.shown = shown;
        let (follow, stop) = follow_plan(&self.chat_jobs.followed, &wanted);
        let follow: Vec<AgentInfo> = follow.into_iter().cloned().collect();
        if !(follow.is_empty() && stop.is_empty())
            && self.start_chat_tail()
            && let Some(tail) = self.chat_jobs.tail.as_ref()
        {
            for pane_id in stop {
                tail.stop(&pane_id);
                self.chat_jobs.followed.remove(&pane_id);
            }
            for agent in follow {
                (self.chat_jobs.followed)
                    .insert(agent.pane_id.clone(), agent.agent_session.clone());
                tail.follow(agent);
            }
        }
        // When each agent's turn began, as this round of herdr's sees it.
        let now = crate::ai_work::now_ms();
        let agents = &self.session.agents;
        let turns = &mut self.chats.turns;
        turns.retain(|id, _| agents.iter().any(|a| a.pane_id == *id));
        (self.chats.sides).retain(|id, _| agents.iter().any(|a| a.pane_id == *id));
        for agent in agents {
            let turn = turns.entry(agent.pane_id.clone()).or_default();
            turn.note(agent.agent_status, now);
        }
        // Side questions asked before `/clear` or `/new` go with that session.
        let agents: Vec<AgentInfo> = (self.session.agents.iter())
            .map(|a| self.with_live_session(a))
            .collect();
        let homes = Homes::here();
        let mut left = Vec::new();
        for (pane_id, sides) in &mut self.chats.sides {
            let Some(agent) = agents.iter().find(|a| a.pane_id == *pane_id) else {
                continue;
            };
            // Asked in a session with no chat, a side question's own that
            // gerdr didn't follow, it is the next one's: a `/clear` leaves one.
            if let (Some(now), Some(homes)) = (&agent.agent_session, &homes) {
                for side in sides.iter_mut().filter(|s| !s.going()) {
                    let Some(was) = side.session.clone().filter(|was| was != now) else {
                        continue;
                    };
                    let asked_in = AgentInfo {
                        agent_session: Some(was),
                        ..agent.clone()
                    };
                    if super::source::find(&asked_in, homes).is_err() {
                        side.session = Some(now.clone());
                    }
                }
            }
            if btw::drop_left(sides, agent.agent_session.as_ref()) {
                left.push(pane_id.clone());
            }
        }
        for pane_id in left {
            self.chat_put_sides(&pane_id);
        }
        // What is kept of chats gone with their panes.
        let kept: HashSet<String> = chats_mut(&mut self.workspaces)
            .map(|(id, _)| id.to_owned())
            .collect();
        self.chat_jobs.read_at.retain(|id, _| kept.contains(id));
        self.chats_read_rows(&wanted);
        self.live_due();
    }

    /// Start the thread following the chats, the first time one shows;
    /// whether it runs.
    fn start_chat_tail(&mut self) -> bool {
        if self.chat_jobs.tail.is_none() {
            let (tx, rx) = channel::channel::<Event>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg(event) = event {
                    state.chat_event(event);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("agent chats: {err}");
                self.show_error("Couldn't start reading the agents' chats".into());
                return false;
            }
            let socket = (self.session.herdr.as_ref()).map(|h| h.socket().to_path_buf());
            self.chat_jobs.tail = Some(Tail::spawn(tx, socket));
        }
        true
    }

    /// What the tail read of a pane's chat, or why it couldn't.
    fn chat_event(&mut self, event: Event) {
        // The chat says it too, in its place (checklist E7).
        if let Event::Failed { pane_id, error } = &event {
            tracing::warn!("the chat of pane {pane_id}: {error}");
        }
        let items_of = match &event {
            Event::Items { pane_id, .. } => Some(pane_id.clone()),
            _ => None,
        };
        let place = items_of.as_deref().and_then(|p| self.chat_place_of(p));
        // A pane closed meanwhile: nothing waits for it.
        take_event(chats_mut(&mut self.workspaces), event);
        if let Some(pane_id) = &items_of {
            self.chat_put_sides(pane_id);
        }
        if let (Some(pane_id), Some(place)) = (items_of, place) {
            self.chat_keep_place(&pane_id, place);
        }
    }

    /// Where pane `pane_id`'s chat stands, to stay there as earlier
    /// messages come in above.
    fn chat_place_of(&self, pane_id: &str) -> Option<Place> {
        let (_, _, view) = (self.chat_places().into_iter()).find(|(_, p, _)| p == pane_id)?;
        let first = view.items.first()?.id().to_owned();
        let (y, _) = chrome::chat_item_span(&view, 0)?;
        Some(Place {
            first,
            y,
            top: view.top,
        })
    }

    /// Earlier messages came in above pane `pane_id`'s chat, which stood
    /// at `place`: the same messages stay in view, and the same one picked.
    fn chat_keep_place(&mut self, pane_id: &str, place: Place) {
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| p == pane_id)
        else {
            return;
        };
        let Some(i) = (view.items.iter()).position(|item| item.id() == place.first) else {
            return;
        };
        let shown = rows(&view.items, &view.unfolded);
        let Some(r) = shown.iter().position(|row| row.holds(i)) else {
            return;
        };
        let Some((y, _)) = chrome::chat_item_span(&view, r).filter(|(y, _)| *y != place.y) else {
            return;
        };
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        chat.picked = chat
            .picked
            .map(|p| (p + r).min(shown.len().saturating_sub(1)));
        if !chat.stick {
            self.chat_scroll_to(pane_id, Some(place.top + f64::from(y - place.y)));
        }
    }

    /// Ask for the messages before those read of pane `pane_id`'s chat,
    /// once until they come.
    fn chat_earlier(&mut self, pane_id: &str) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        if !chat.earlier || chat.reading_earlier {
            return;
        }
        if let Some(tail) = self.chat_jobs.tail.as_ref() {
            chat.reading_earlier = true;
            tail.earlier(pane_id);
        }
    }

    /// Read the screens of the chats in `wanted` whose agent waits on the
    /// user, once a `WAITING_EVERY` at most; the others show none. Those of
    /// idle Claude Codes are read too, until their suggestion shows or
    /// `SUGGEST_READS` found none; it goes as the agent works again.
    fn chats_read_rows(&mut self, wanted: &[AgentInfo]) {
        let blocked: HashSet<&str> = (wanted.iter())
            .filter(|a| a.agent_status == AgentStatus::Blocked)
            .map(|a| a.pane_id.as_str())
            .collect();
        let idle: HashSet<&str> = (wanted.iter())
            .filter(|a| suggests(a))
            .map(|a| a.pane_id.as_str())
            .collect();
        let mut suggesting = Vec::new();
        let mut picking = HashSet::new();
        for (pane_id, chat) in chats_mut(&mut self.workspaces) {
            if chat.picker.is_some() {
                picking.insert(pane_id.to_owned());
            }
            if !blocked.contains(pane_id) {
                chat.waiting = None;
            }
            if !idle.contains(pane_id) {
                (chat.suggestion, chat.suggest_reads) = (None, 0);
            } else if chat.suggestion.is_none() && chat.suggest_reads < SUGGEST_READS {
                suggesting.push(pane_id.to_owned());
            }
        }
        // The others with modes, for the one they are in.
        let moded = (wanted.iter())
            .filter(|a| !blocked.contains(a.pane_id.as_str()))
            .filter(|a| super::source::kind(a).is_some_and(|k| caps(k).modes))
            .map(|a| (a.pane_id.as_str(), MODE_EVERY));
        // Those that pick their model in a menu of their own, for the model
        // they are on; often while the menu shows or was just asked for.
        let asked = |id: &str| {
            (self.chat_jobs.model_asked.get(id)).is_some_and(|at| at.elapsed() < MENU_TAKES)
        };
        let menus = (wanted.iter())
            .filter(|a| {
                super::source::kind(a).is_some_and(|k| caps(k).model == ModelSwitch::OwnMenu)
            })
            .map(|a| a.pane_id.as_str())
            .map(|id| match picking.contains(id) || asked(id) {
                true => (id, WAITING_EVERY),
                false => (id, MODE_EVERY),
            });
        let due: Vec<String> = (blocked.iter().map(|id| (*id, WAITING_EVERY)))
            .chain(suggesting.iter().map(|id| (id.as_str(), WAITING_EVERY)))
            .chain(moded)
            .chain(menus)
            .filter(|(id, every)| {
                (self.chat_jobs.read_at.get(*id)).is_none_or(|at| at.elapsed() >= *every)
            })
            .map(|(id, _)| id.to_owned())
            .collect();
        for pane_id in due {
            self.read_rows(pane_id, Duration::ZERO);
        }
    }

    /// Read pane `pane_id`'s screen rows on a thread of its own, `after`
    /// from now; not while they are being read already.
    fn read_rows(&mut self, pane_id: String, after: Duration) {
        if self.chat_jobs.reading.contains(&pane_id) {
            return;
        }
        let Some(socket) = (self.session.herdr.as_ref()).map(|h| h.socket().to_path_buf()) else {
            return;
        };
        let Some(tx) = self.rows_sender() else {
            return;
        };
        self.chat_jobs.reading.insert(pane_id.clone());
        self.chat_jobs
            .read_at
            .insert(pane_id.clone(), Instant::now());
        let id = pane_id.clone();
        let spawned = std::thread::Builder::new()
            .name("chat rows".into())
            .spawn(move || {
                std::thread::sleep(after);
                let screen = Screen::read(&mut Herdr::on_socket(socket), &id);
                // The loop is gone only as gerdr quits.
                let _ = tx.send((id, screen));
            });
        if let Err(err) = spawned {
            tracing::warn!("reading the screen of pane {pane_id}: {err}");
            self.chat_jobs.reading.remove(&pane_id);
        }
    }

    /// Where the reads of screen rows come back; set up the first time.
    fn rows_sender(&mut self) -> Option<channel::Sender<(String, Result<Screen, String>)>> {
        if self.chat_jobs.rows_tx.is_none() {
            let (tx, rx) = channel::channel();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg((pane_id, rows)) = event {
                    state.take_rows(pane_id, rows);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("agent chats' screens: {err}");
                return None;
            }
            self.chat_jobs.rows_tx = Some(tx);
        }
        self.chat_jobs.rows_tx.clone()
    }

    /// Pane `pane_id`'s screen rows as read, for its waiting panel, for
    /// the suggestion of its idle agent, and for its agent's mode while it
    /// doesn't wait (a menu then covers it).
    fn take_rows(&mut self, pane_id: String, rows: Result<Screen, String>) {
        self.chat_jobs.reading.remove(&pane_id);
        let Some(agent) = self.chat_agent(&pane_id) else {
            return;
        };
        let (status, kind) = (Some(agent.agent_status), super::source::kind(agent));
        let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) else {
            return;
        };
        for effect in screen::apply(chat, kind, status, rows) {
            match effect {
                Effect::Waits => {
                    self.mark_agent_statuses();
                    self.notify_agents();
                }
                Effect::WaitsNoMore => {
                    let agents = self.session.agents.iter_mut();
                    if let Some(agent) = agents.into_iter().find(|a| a.pane_id == pane_id)
                        && agent.agent_status == AgentStatus::Blocked
                    {
                        agent.agent_status = AgentStatus::Idle;
                    }
                }
                Effect::MenuShown => _ = self.chat_jobs.model_asked.remove(&pane_id),
                Effect::AutoUnknown => self.show_warning(
                    "Couldn't read whether the agent auto-approves; its screen says why".into(),
                ),
                // A toast a second would drown the rest.
                Effect::Unread { err, quiet: true } => {
                    tracing::debug!("the screen of pane {pane_id}: {err}")
                }
                Effect::Unread { err, quiet: false } => {
                    tracing::warn!("the screen of pane {pane_id}: {err}")
                }
            }
        }
    }

    /// The focused pane of the active tab while it shows its chat in sight.
    fn focused_chat(&self) -> Option<&Pane> {
        let tab = self.tab()?;
        if tab.review().is_some_and(|review| review.page.is_none()) {
            return None;
        }
        let id = tab.focused_id()?;
        (tab.panes.iter()).find(|p| p.id == id && self.chat_shown(p))
    }

    /// Whether the keys go to the focused pane's chat: it shows one, and
    /// nothing over it takes them. The prefix works as everywhere.
    pub(crate) fn chat_has_keys(&self) -> bool {
        self.key_overlay() == Some(crate::overlay::Overlay::Chat)
    }

    /// The herdr pane of the focused chat, and the chat.
    fn focused_chat_mut(&mut self) -> Option<(String, &mut PaneChat)> {
        let pane_id = self.focused_chat()?.herdr.as_ref()?.pane_id.clone();
        let chat = chat_mut(&mut self.workspaces, &pane_id)?;
        Some((pane_id, chat))
    }

    /// The field of the focused chat with the keys: its reply box, or its
    /// questions' card's Other.
    pub(crate) fn chat_field_mut(&mut self) -> Option<&mut TextField> {
        let pane_id = self.focused_chat()?.herdr.as_ref()?.pane_id.clone();
        let chat = chat_mut(&mut self.workspaces, &pane_id)?;
        if chat.focus == ChatFocus::Composer {
            return Some(&mut chat.draft);
        }
        let ask = self.chats.live.asks.shown(&pane_id)?;
        (chat.card.ask == ask.ask && chat.card.on_other(&ask.questions))
            .then(|| chat.card.field())
            .flatten()
    }

    /// Where the focused chat's field with the keys is (`chat_field_mut`).
    pub(crate) fn chat_field_spot(&self) -> Option<FieldSpot> {
        let (_, _, view) = self.chat_places().into_iter().find(|(_, _, v)| v.focused)?;
        self.chat_drawn(view.rect)?.field_spot(&view, self.scale())
    }

    /// A key for the focused chat (see `chat_key`). Lays a chat out for
    /// a page key's scroll bounds.
    pub(crate) fn chat_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) {
        let Some((pane_id, _)) = self.focused_chat_mut() else {
            return;
        };
        if self.chat_pick_key(&pane_id, mods, sym) {
            return;
        }
        let ask = self.chats.live.asks.shown(&pane_id).cloned();
        let Some((pane_id, chat)) = self.focused_chat_mut() else {
            return;
        };
        let picked = chat.picked;
        match chat_key(chat, ask.as_ref(), mods, sym, typed) {
            None => self.chat_show_picked(&pane_id, picked),
            Some(act) => self.chat_do(&pane_id, act),
        }
        self.chat_slash_sync(&pane_id);
    }

    /// Do what pane `pane_id`'s chat asks of gerdr (`ChatDo`), after a key
    /// or a press. Lays the chat out for a page's scroll bounds.
    fn chat_do(&mut self, pane_id: &str, act: ChatDo) {
        match act {
            ChatDo::Send => self.chat_send_as(pane_id, false),
            ChatDo::SendOther => self.chat_send_as(pane_id, true),
            ChatDo::SendMenu => self.chat_open_send_list(pane_id),
            ChatDo::TakeBack => {
                if self.held_take_back(pane_id, false).is_some() {
                    self.show_success("Took the reply back; nothing was sent".into());
                }
            }
            ChatDo::Answer(reply) => self.chat_answer(pane_id, reply, None),
            ChatDo::Choices => self.chat_open_choice_list(pane_id),
            ChatDo::Answers(answers) => self.chat_answer(pane_id, AskReply::Allow, Some(answers)),
            ChatDo::Copy(text) => {
                let lines = text.lines().count().max(1);
                let s = if lines == 1 { "" } else { "s" };
                self.copy_text(text);
                self.show_success(format!("Copied {lines} line{s}"));
            }
            ChatDo::CopyCode(text) => {
                let note = crate::features::page_text::copied_note(&text);
                self.copy_text(text);
                self.show_success(note);
            }
            ChatDo::NextMode => self.chat_next_mode(pane_id),
            ChatDo::PickMode(want) => self.chat_pick_mode(pane_id, &want),
            ChatDo::PickModel => self.chat_open_model_picker(pane_id),
            ChatDo::PickEffort => self.chat_open_effort_picker(pane_id),
            ChatDo::Compact => self.chat_compact(pane_id),
            ChatDo::AutoApprove => self.chat_auto_approve(pane_id),
            ChatDo::Sides => self.chat_open_side_list(pane_id),
            ChatDo::ShowSide(n) => self.chat_show_side(pane_id, n),
            ChatDo::Review(item_id) => self.open_chat_plan(pane_id, &item_id),
            ChatDo::PickFiles => self.chat_pick_files(pane_id),
            ChatDo::MenuKey(key) => self.chat_menu_press(pane_id, Press::Key(key)),
            ChatDo::MenuText(text) => self.chat_menu_press(pane_id, Press::Text(&text)),
            ChatDo::Top => self.chat_scroll_to(pane_id, Some(0.0)),
            ChatDo::Bottom => self.chat_scroll_to(pane_id, None),
            ChatDo::ScrollTo(top) => self.chat_scroll_to(pane_id, Some(top)),
            ChatDo::Page(by) => {
                let page = (self.chat_places().into_iter())
                    .find(|(_, p, _)| p == pane_id)
                    .map(|(_, _, view)| chrome::chat_layout(&view));
                if let Some(layout) = page
                    && let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
                {
                    chat.page(by, chat_bounds(&layout), Instant::now());
                }
            }
            ChatDo::OpenPath(i) => self.chat_open_path(pane_id, i),
            ChatDo::OpenLink(url) => self.chat_open_link(pane_id, url),
            ChatDo::Earlier => self.chat_earlier(pane_id),
            ChatDo::WaitKey(key) => self.chat_wait_key(pane_id, key),
            ChatDo::Warn(text) => self.show_warning(text.into()),
            // The press's own, done where it knows the pane and the field
            // (`chat_press`).
            ChatDo::Field | ChatDo::ShowScreen | ChatDo::BarDrag => {}
        }
    }

    /// Open, filter or close pane `pane_id`'s `/` menu for its reply.
    fn chat_slash_sync(&mut self, pane_id: &str) {
        let agent = self.session.agents.iter().find(|a| a.pane_id == pane_id);
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        let root = agent.and_then(|a| a.cwd.as_deref());
        slash_sync(chat, root, || {
            let kind = agent.and_then(super::source::kind);
            let cwd = agent.and_then(|a| a.cwd.as_deref());
            match (kind, cwd) {
                (Some(kind), Some(cwd)) => commands::here(kind, cwd),
                _ => Vec::new(),
            }
        });
    }

    /// Stand pane `pane_id`'s chat at `top` pixels down, or at its bottom
    /// following new items (`None`).
    fn chat_scroll_to(&mut self, pane_id: &str, top: Option<f64>) {
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
            chat.scroll_to(top);
        }
    }

    /// Take the files listed for the `@` menus still waiting on them: a
    /// menu opened in a big folder shows them once they come.
    pub(crate) fn chats_files_poll(&mut self) {
        for (_, chat) in chats_mut(&mut self.workspaces) {
            if let Some(menu) = chat.slash.as_mut() {
                menu.take_loaded(Duration::ZERO);
            }
        }
    }

    /// Open the file picker for pane `pane_id`'s chat: the files picked
    /// are attached to its reply (`chat_attach`).
    pub(crate) fn chat_pick_files(&mut self, pane_id: &str) {
        let start = self.chat_agent(pane_id).and_then(|a| a.cwd.clone());
        self.pick_files(start, crate::PickFor::ChatFiles(pane_id.to_owned()));
    }

    /// Attach `paths` to pane `pane_id`'s reply, its chips over the reply
    /// box; the reply box gets the keys.
    pub(crate) fn chat_attach(&mut self, pane_id: &str, paths: Vec<PathBuf>) {
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
            attach(chat, paths);
            chat.focus = ChatFocus::Composer;
        }
    }

    /// Attach `paths` to the focused chat's reply: files copied in a file
    /// manager and pasted, or an image pasted.
    pub(crate) fn chat_attach_focused(&mut self, paths: Vec<PathBuf>) {
        if let Some((pane_id, _)) = self.focused_chat_mut() {
            self.chat_attach(&pane_id, paths);
        }
    }

    /// Send pane `pane_id`'s reply as its Send does (`other`: the other
    /// way, as its ▾ offers): compacting first where its context is past
    /// `[chat] compact_above`, else plainly. Refused while a reply waits
    /// for the compact.
    fn chat_send_as(&mut self, pane_id: &str, other: bool) {
        if self.chats.after_compact.contains_key(pane_id) {
            return self.show_warning("A reply waits for the compact; Esc takes it back".into());
        }
        let compacts = (self.chat_agent(pane_id))
            .and_then(super::source::kind)
            .and_then(commands::compact_line)
            .is_some();
        let first = self.chat_compact_first(pane_id);
        match (other, first) {
            (true, _) if !compacts => {}
            (false, true) | (true, false) => self.chat_compact_send(pane_id),
            (false, false) | (true, true) => self.chat_send(pane_id),
        }
    }

    /// Open the list behind pane `pane_id`'s Send's ▾: Send, or Compact and
    /// send, the one Send does now marked.
    fn chat_open_send_list(&mut self, pane_id: &str) {
        let now = match self.chat_compact_first(pane_id) {
            true => "compact",
            false => "send",
        };
        self.chat_show_list(
            pane_id,
            pick::List::new(pick::What::Send, pick::sends(), Some(now.into())),
        );
    }

    /// Send the focused chat's reply to its agent, as if typed in its pane,
    /// with the paths of the files attached to it. A reply refused keeps
    /// its draft and its files.
    fn chat_send(&mut self, pane_id: &str) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        // Its line breaks stay: herdr pastes the text, and every agent
        // turns paste mode on (probed 2026-11-28), so they don't send it.
        let line = files::reply(&chat.draft, &chat.attached);
        if line.is_empty() {
            return;
        }
        // A bare `/model` typed opens the model button's picker instead, and
        // the agent's effort line its effort's.
        let kind = self.chat_agent(pane_id).and_then(super::source::kind);
        let models = kind.is_some_and(|kind| caps(kind).model != ModelSwitch::None);
        let effort = kind.is_some_and(|kind| effort_typed(kind, line.trim()));
        if (models && line.trim() == model_menu::LINE) || effort {
            if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                chat.draft.clear();
            }
            return match effort {
                true => self.chat_open_effort_picker(pane_id),
                false => self.chat_open_model_picker(pane_id),
            };
        }
        match self.send_line(pane_id, &line) {
            Ok(()) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                    chat.draft.clear();
                    chat.attached.clear();
                    chat.stick = true;
                    // Spent: none is read again until the turn it starts.
                    (chat.suggestion, chat.suggest_reads) = (None, SUGGEST_READS);
                }
            }
            Err(why) => {
                tracing::warn!("a reply to the agent in pane {pane_id}: {why}");
                self.show_error(format!("Couldn't send the reply: {why}"));
            }
        }
    }

    /// Send `line` to pane `pane_id`'s agent, from its chat or the phone: a
    /// side question (`/btw …`) to an agent that takes them is followed for
    /// its answer. Nothing goes while its side panel shows: that would take
    /// the keys (Cursor's closes on any).
    pub(crate) fn send_line(&mut self, pane_id: &str, line: &str) -> Result<(), String> {
        let facts = self.chat_facts(pane_id);
        self.type_with(pane_id, line, LineFor::Chat, facts)
    }

    /// What gerdr knows of pane `pane_id`'s agent, for the agent driver's
    /// guard: whether it is paused, and answering a side question.
    pub(crate) fn chat_facts(&self, pane_id: &str) -> Facts {
        let sides = self
            .chats
            .sides
            .get(pane_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        Facts {
            paused: Some(self.pane_paused(pane_id)),
            aside: Some((sides.iter()).any(|side| side.state == SideState::Answering)),
        }
    }

    /// What pane `pane_id`'s chat offers now, for an agent gerdr knows; with
    /// `lists`, its models and effort levels too (which may read the
    /// agent's files).
    pub(crate) fn chat_offers(&self, pane_id: &str, lists: bool) -> Option<Offers> {
        let kind = self.chat_agent(pane_id).and_then(super::source::kind)?;
        let offers = offers::of(kind, &chat_of(&self.workspaces, pane_id)?.said);
        Some(match lists {
            true => {
                let agent = crate::agents::integrations::of(kind);
                let listed = &self.engine.features.listed_models.offers;
                offers.listed(kind, listed, |model| agent.efforts(model))
            }
            false => offers,
        })
    }

    /// The side question `line` asks pane `pane_id`'s agent, if it is one
    /// and the agent's side panel can be read, with the agent's kind.
    fn side_asked<'a>(&self, pane_id: &str, line: &'a str) -> Option<(AgentKind, &'a str)> {
        let kind = (self.session.agents.iter())
            .find(|a| a.pane_id == pane_id)
            .and_then(super::source::kind)
            .filter(|kind| caps(*kind).side)?;
        Some((kind, btw::question(line)?))
    }

    /// Follow side question `question`, just sent to pane `pane_id`'s agent
    /// of kind `kind`, on a thread of its own; its rows show in the chat
    /// meanwhile.
    fn ask_side(&mut self, pane_id: &str, kind: AgentKind, question: &str) {
        let mut side = Side::new(question, crate::ai_work::now_ms());
        side.session =
            (self.chat_agent(pane_id)).and_then(|a| self.with_live_session(a).agent_session);
        let list = self.chats.sides.entry(pane_id.to_owned()).or_default();
        list.push(side.clone());
        let n = list.len() - 1;
        let socket = (self.session.herdr.as_ref()).map(|h| h.socket().to_path_buf());
        let tx = self.sides_sender();
        let started = match (socket, tx) {
            (Some(socket), Some(tx)) => {
                let id = pane_id.to_owned();
                let follow = Follow::new(side, Instant::now());
                std::thread::Builder::new()
                    .name("side question".into())
                    .spawn(move || {
                        follow_side(&mut Herdr::on_socket(socket), &id, kind, n, follow, &tx)
                    })
                    .map(drop)
                    .map_err(|err| err.to_string())
            }
            _ => Err("herdr isn't connected".into()),
        };
        if let Err(why) = started {
            tracing::warn!("following a side question in pane {pane_id}: {why}");
            let side = &mut self.chats.sides.get_mut(pane_id).expect("just pushed")[n];
            side.state = SideState::Failed(format!("gerdr couldn't read it: {why}"));
        }
        self.chat_put_sides(pane_id);
    }

    /// Where followed side questions come back; set up the first time.
    fn sides_sender(&mut self) -> Option<channel::Sender<(String, usize, Side)>> {
        if self.chat_jobs.sides_tx.is_none() {
            let (tx, rx) = channel::channel();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg((pane_id, n, side)) = event {
                    state.take_side(pane_id, n, side);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("agent side questions: {err}");
                return None;
            }
            self.chat_jobs.sides_tx = Some(tx);
        }
        self.chat_jobs.sides_tx.clone()
    }

    /// Side question `n` of pane `pane_id` as followed now.
    fn take_side(&mut self, pane_id: String, n: usize, side: Side) {
        // Its chat says why too (checklist E7).
        if let SideState::Failed(why) = &side.state {
            tracing::warn!("the side question in pane {pane_id}: {why}");
        }
        // Too late: its pane's agent is gone.
        let Some(slot) = self
            .chats
            .sides
            .get_mut(&pane_id)
            .and_then(|l| l.get_mut(n))
        else {
            return;
        };
        // Its follower doesn't know the conversation it got.
        let own = std::mem::take(&mut slot.own);
        *slot = Side { own, ..side };
        self.chat_put_sides(&pane_id);
    }

    /// Pane `pane_id`'s chat with its side questions' rows as they stand.
    fn chat_put_sides(&mut self, pane_id: &str) {
        let sides = self
            .chats
            .sides
            .get(pane_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
            chat.items = btw::with_sides(&chat.items, sides);
        }
    }

    /// The side questions asked of pane `pane_id`'s agent this run, for
    /// the phone's card: each answer as HTML.
    pub(crate) fn phone_sides(&self, pane_id: &str) -> serde_json::Value {
        let sides = self
            .chats
            .sides
            .get(pane_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        (sides.iter())
            .map(|side| {
                let html = crate::text::markdown_html::render(&btw::answer_md(&side.lines));
                let mut entry = serde_json::to_value(&side.state).unwrap_or_default();
                entry["question"] = side.question.clone().into();
                // Which it is, for the phone: a new one is asked later.
                entry["at"] = side.at.into();
                entry["html"] = html.into();
                entry
            })
            .collect()
    }

    /// Type `line` into the agent CLI in herdr pane `pane_id`, then Enter,
    /// off this thread (`lines_sender`): Ok once it is on its way. A failure,
    /// the agent driver's guard refusing it too, comes later, as an error
    /// said for `then`.
    pub(crate) fn type_to_agent(
        &mut self,
        pane_id: &str,
        line: &str,
        then: LineFor,
    ) -> Result<(), String> {
        self.type_with(pane_id, line, then, Facts::default())
    }

    /// `type_to_agent`, with what gerdr knows of the agent for the guard.
    fn type_with(
        &mut self,
        pane_id: &str,
        line: &str,
        then: LineFor,
        facts: Facts,
    ) -> Result<(), String> {
        self.drive(pane_id, facts, Act::Line(line.to_owned()), then)
    }

    /// Do `act` on pane `pane_id`'s agent through the agent driver, off
    /// this thread (`lines_sender`): Ok once it is on its way. How it went
    /// comes back to `lines_done`; `then` says what a line was for.
    pub(crate) fn drive(
        &mut self,
        pane_id: &str,
        facts: Facts,
        act: Act,
        then: LineFor,
    ) -> Result<(), String> {
        let herdr = (self.session.herdr.as_ref()).ok_or("herdr isn't connected")?;
        let socket = herdr.socket().to_path_buf();
        let lines = self
            .lines_sender()
            .ok_or("gerdr couldn't start typing to agents")?;
        // The offers its chat shows: the driver acts only on them.
        let offers = self
            .chat_offers(pane_id, matches!(act, Act::Effort(_)))
            .map(Box::new);
        let job = LineJob::Act {
            socket,
            pane: pane_id.to_owned(),
            facts,
            offers,
            act,
            then,
        };
        (lines.send(job)).map_err(|_| "gerdr stopped typing to agents".to_owned())
    }

    /// Have the agent driver look at the lines it typed that agents haven't
    /// taken yet (`Driver::tick`): one left in its input box gets its Enter
    /// again. A paused agent takes the line once it goes on.
    pub(crate) fn agent_lines_tick(&mut self) {
        if self.chat_jobs.lines_watched.is_empty() {
            return;
        }
        let paused = (self.chat_jobs.lines_watched.iter())
            .filter(|pane| self.pane_paused(pane))
            .cloned()
            .collect();
        if let Some(lines) = self.chat_jobs.lines_tx.as_ref() {
            // A worker gone said why when it went.
            let _ = lines.send(LineJob::Tick { paused });
        }
    }

    /// Pane `pane`'s agent never took the line typed to it: the user's to see.
    fn line_ignored(&mut self, pane: &str) {
        tracing::warn!("pane {pane} never took the line typed to it");
        let place = (self.herdr_pane_place(pane))
            .and_then(|(w, _)| self.workspaces.get(w))
            .map_or_else(
                || "a tab".to_owned(),
                |ws| format!("\u{201c}{}\u{201d}", ws.name),
            );
        self.show_warning(format!(
            "An agent in {place} didn't take the line typed to it: press Enter in its tab"
        ));
    }

    /// Where lines for agents are typed, set up the first time: off this
    /// thread, as leaving a plan menu and waiting to press Enter would hold
    /// up the compositor. One thread, with one agent driver, for every pane
    /// keeps the lines to each in order.
    fn lines_sender(&mut self) -> Option<std::sync::mpsc::Sender<LineJob>> {
        if self.chat_jobs.lines_tx.is_none() {
            let (done_tx, done_rx) = channel::channel();
            let inserted = self.loop_handle.insert_source(done_rx, |event, _, state| {
                if let channel::Event::Msg(done) = event {
                    state.lines_done(done);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("typing to agents: {err}");
                return None;
            }
            let (tx, rx) = std::sync::mpsc::channel::<LineJob>();
            let spawned =
                (std::thread::Builder::new().name("agent lines".into())).spawn(move || {
                    let mut driver: Option<(PathBuf, Driver<Herdr>)> = None;
                    for job in rx {
                        let done = match job {
                            LineJob::Act {
                                socket,
                                pane,
                                facts,
                                offers,
                                act,
                                then,
                            } => {
                                if driver.as_ref().is_none_or(|(on, _)| *on != socket) {
                                    let herdr = Herdr::on_socket(socket.clone());
                                    driver = Some((socket, Driver::new(herdr)));
                                }
                                let Some((_, driver)) = driver.as_mut() else {
                                    continue;
                                };
                                let sent = driver.act(&pane, facts, offers.as_deref(), act.clone());
                                let sent = sent.map_err(|refusal| refusal.said);
                                let watched = driver.watched();
                                LinesDone::Acted {
                                    pane,
                                    act,
                                    then: Box::new(then),
                                    sent,
                                    watched,
                                }
                            }
                            LineJob::Tick { paused } => {
                                let Some((_, driver)) = driver.as_mut() else {
                                    continue;
                                };
                                let now = Instant::now();
                                let gave_up = driver.tick(now, |pane| paused.contains(pane));
                                let watched = driver.watched();
                                LinesDone::Ticked { gave_up, watched }
                            }
                        };
                        // No loop to hear it: gerdr is stopping.
                        if done_tx.send(done).is_err() {
                            return;
                        }
                    }
                });
            if let Err(err) = spawned {
                tracing::warn!("typing to agents: {err}");
                return None;
            }
            self.chat_jobs.lines_tx = Some(tx);
        }
        self.chat_jobs.lines_tx.clone()
    }

    /// What the agent lines' thread did.
    fn lines_done(&mut self, done: LinesDone) {
        match done {
            LinesDone::Acted {
                pane,
                act,
                then,
                sent,
                watched,
            } => {
                self.chat_jobs.lines_watched = watched.into_iter().collect();
                self.acted(pane, act, *then, sent);
            }
            LinesDone::Ticked { gave_up, watched } => {
                self.chat_jobs.lines_watched = watched.into_iter().collect();
                for pane in gave_up {
                    self.line_ignored(&pane);
                }
            }
        }
    }

    /// How `act` on pane `pane`'s agent went, on the agent lines' thread.
    fn acted(&mut self, pane: String, act: Act, then: LineFor, done: Result<Done, String>) {
        let failed = match (act, done) {
            (Act::Line(line), done) => return self.line_typed(pane, line, then, done.map(drop)),
            (Act::Mode { want, .. }, done) => {
                return self.mode_switched(pane, want, done.map(drop));
            }
            (Act::AutoApprove(on), Ok(Done::Sent)) => {
                return self.show_success(match on {
                    true => "Asked the agent to auto-approve every tool".into(),
                    false => "Asked the agent to stop auto-approving tools".into(),
                });
            }
            (_, Ok(Done::WriteIt)) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, &pane) {
                    chat.focus = ChatFocus::Composer;
                }
                return;
            }
            (Act::Answer(_) | Act::Pick(_) | Act::Search { .. }, Ok(Done::Sent)) => {
                // Its menu moved.
                return self.read_rows(pane, mode::READ_EVERY);
            }
            (_, Ok(Done::Sent)) => return,
            (Act::Effort(to), Err(why)) => {
                // Its button said the pick: what the agent is on is read again.
                if let Some(chat) = chat_mut(&mut self.workspaces, &pane) {
                    chat.said.picked.effort = None;
                }
                format!("Couldn't switch the agent's effort to {to}: {why}")
            }
            (Act::Model(to), Err(why)) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, &pane) {
                    chat.said.picked.model = None;
                }
                format!("Couldn't switch the agent to {to}: {why}")
            }
            (Act::Compact, Err(why)) => match self.held_compact_failed(&pane) {
                Some(went) => format!("Couldn't compact: {why}; {went}"),
                None => format!("Couldn't compact: {why}"),
            },
            (Act::Open(_), Err(why)) => format!("Couldn't open the agent's menu: {why}"),
            (Act::AutoApprove(_), Err(why)) => format!("Couldn't switch auto-approve: {why}"),
            (Act::Pick(label), Err(why)) => format!("Couldn't pick {label}: {why}"),
            (Act::Answer(_) | Act::Search { .. }, Err(why)) => {
                format!("Couldn't press the key in the agent's pane: {why}")
            }
        };
        tracing::warn!("pane {pane}: {failed}");
        self.show_error(failed);
        self.read_rows(pane, Duration::ZERO);
    }

    /// Line `line`, typed to pane `pane_id`'s agent off this thread, as it
    /// went.
    fn line_typed(
        &mut self,
        pane_id: String,
        line: String,
        then: LineFor,
        sent: Result<(), String>,
    ) {
        let side = matches!(then, LineFor::Chat)
            .then(|| self.side_asked(&pane_id, &line))
            .flatten();
        let Err(why) = sent else {
            if let LineFor::Said {
                log,
                done,
                success,
                doc,
                ..
            } = then
            {
                if let Some((project, slug)) = log {
                    if let Some(file) = doc {
                        self.doc_done(&project, &slug, file);
                    }
                    self.log_line_went(&project, &slug, done);
                }
                if let Some(success) = success {
                    self.show_success(success);
                }
            }
            // Followed once typed: its panel can't show before.
            if let Some((kind, question)) = side {
                self.ask_side(&pane_id, kind, question);
            }
            return;
        };
        tracing::warn!("a line to the agent in pane {pane_id}: {why}");
        // Said on its row too, which the phone shows when it asked.
        if let Some((_, question)) = side {
            let mut failed = Side::new(question, crate::ai_work::now_ms());
            failed.state = SideState::Failed(format!("Couldn't type it to the agent: {why}"));
            (self.chats.sides.entry(pane_id.clone()).or_default()).push(failed);
            self.chat_put_sides(&pane_id);
        }
        match then {
            // Its words aren't lost: back in its chat's draft, if that is empty.
            LineFor::Chat => {
                let chat = chat_mut(&mut self.workspaces, &pane_id);
                if let Some(chat) = chat.filter(|c| c.draft.is_empty()) {
                    chat.draft = line.into();
                }
            }
            LineFor::Told(told) => self
                .engine
                .told_failed(&told, crate::ai_work::Via::Pane, &why),
            LineFor::Said {
                log: Some((project, slug)),
                failed,
                ..
            } => self.log_line_went(&project, &slug, format!("{failed}: {why}")),
            LineFor::Said { log: None, .. } => {}
        }
        self.show_error(format!("Couldn't type to the agent: {why}"));
    }

    /// Log `what` with feature `slug` of `project`, if it is still there.
    fn log_line_went(&mut self, project: &str, slug: &str, what: String) {
        if let Some(f) = self.feature_mut(project, slug) {
            f.log(crate::feature::now(), what);
            self.save_feature(project, slug);
        }
    }

    /// Switch pane `pane_id`'s agent to mode `want`, picked in its chat:
    /// by the agent driver, a press of its mode key at a time till its
    /// screen shows it. One switch per pane at a time.
    fn chat_pick_mode(&mut self, pane_id: &str, want: &str) {
        let was = self.chat_offers(pane_id, false).and_then(|o| o.modes.on);
        if self.chat_jobs.switching.contains(pane_id) || was.as_deref() == Some(want) {
            return;
        }
        let act = Act::Mode {
            want: want.to_owned(),
        };
        let facts = self.chat_facts(pane_id);
        match self.drive(pane_id, facts, act, LineFor::Chat) {
            Ok(()) => _ = self.chat_jobs.switching.insert(pane_id.to_owned()),
            Err(why) => self.chat_mode_failed(pane_id, want, &why),
        }
    }

    /// Pane `pane_id`'s agent was switched to `want`, or `went` says why not.
    fn mode_switched(&mut self, pane_id: String, want: String, went: Result<(), String>) {
        self.chat_jobs.switching.remove(&pane_id);
        match went {
            Ok(()) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) {
                    chat.said.picked.mode = Some(want);
                }
            }
            Err(why) => {
                self.chat_mode_failed(&pane_id, &want, &why);
                // What it is in now.
                self.read_rows(pane_id, Duration::ZERO);
            }
        }
    }

    /// Step pane `pane_id`'s agent to its next mode, as its own key does;
    /// nothing for an agent without modes, where the key means another
    /// thing (pi's thinking level), or while one is being switched.
    fn chat_next_mode(&mut self, pane_id: &str) {
        let kind = self.chat_agent(pane_id).and_then(super::source::kind);
        if kind.is_none_or(|kind| !caps(kind).modes) || self.chat_jobs.switching.contains(pane_id) {
            return;
        }
        // The one after the mode shown, as its key would step to.
        let modes = self
            .chat_offers(pane_id, false)
            .map(|o| o.modes)
            .unwrap_or_default();
        let at = (modes.list.iter()).position(|m| Some(m) == modes.on.as_ref());
        let next = at.map(|at| modes.list[(at + 1) % modes.list.len()].clone());
        let Some(next) = next else {
            return self.show_error(
                "Couldn't switch the agent's mode: its screen doesn't show its mode".into(),
            );
        };
        self.chat_pick_mode(pane_id, &next);
    }

    /// Have pane `pane_id`'s agent compact its context: its own command,
    /// typed as a reply is. Refused while it works or waits on an answer:
    /// the line would join its turn or answer its menu.
    pub(crate) fn chat_compact(&mut self, pane_id: &str) {
        let Some(now) = self.chat_agent(pane_id).map(commands::compact_now) else {
            return;
        };
        let facts = self.chat_facts(pane_id);
        let sent = match now {
            Ok(_) => self.drive(pane_id, facts, Act::Compact, LineFor::Chat),
            Err(why) => Err(why.into()),
        };
        match sent {
            Ok(()) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                    chat.stick = true;
                }
                self.show_success("Compacting the agent's context".into());
            }
            Err(why) => {
                tracing::warn!("compacting the agent in pane {pane_id}: {why}");
                self.show_error(format!("Couldn't compact: {why}"));
            }
        }
    }

    /// Turn pane `pane_id`'s agent's own approving of every tool on, or
    /// off; off where it isn't known to be off. The chip says what the
    /// agent says once the line is taken (`acp::AUTO`).
    pub(crate) fn chat_auto_approve(&mut self, pane_id: &str) {
        let Some(now) = self
            .chat_offers(pane_id, false)
            .and_then(|o| o.auto_approve)
        else {
            return;
        };
        let on = now == "off";
        let facts = self.chat_facts(pane_id);
        // Its toast comes once the line is typed (`acted`): the agent
        // driver may still refuse it.
        match self.drive(pane_id, facts, Act::AutoApprove(on), LineFor::Chat) {
            Ok(()) => {}
            Err(why) => {
                tracing::warn!("switching auto-approve in pane {pane_id}: {why}");
                self.show_error(format!("Couldn't switch auto-approve: {why}"));
            }
        }
    }

    /// Open the picker of pane `pane_id`'s agent's model, on the one its
    /// chat says it is on: its own menu, or gerdr's list of them for one
    /// that takes it on a typed line; nothing for one gerdr can't switch.
    pub(crate) fn chat_open_model_picker(&mut self, pane_id: &str) {
        let Some(kind) = self.chat_agent(pane_id).and_then(super::source::kind) else {
            return;
        };
        match caps(kind).model {
            ModelSwitch::None => {}
            ModelSwitch::OwnMenu => self.chat_open_own_menu(pane_id, OwnMenu::Model),
            ModelSwitch::Typed => {
                if model::read(kind) {
                    self.read_listed_models(model::base(kind));
                }
                let Some(offers) = self.chat_offers(pane_id, true) else {
                    return;
                };
                let picked = offers.model_id();
                let mut list = pick::List::new(pick::What::Model, offers.models.list, picked);
                list.note = self.chat_models_note(kind);
                // Where its `/model` keeps the pick as its default too.
                let hint = crate::agents::integrations::of(kind).model_hint(PickedFor::Chat);
                list.hint = hint.map(|h| h.trim_end_matches('…').to_owned());
                self.chat_show_list(pane_id, list);
            }
        }
    }

    /// Open the picker of pane `pane_id`'s agent's effort: gerdr's list of
    /// the levels its model has, for every agent that has any. A pick is
    /// typed as its `/effort`, or picked in its own effort menu.
    pub(crate) fn chat_open_effort_picker(&mut self, pane_id: &str) {
        use crate::agents::integrations::effort;
        let Some(kind) = self.chat_agent(pane_id).and_then(super::source::kind) else {
            return;
        };
        if caps(kind).effort == ModelSwitch::None {
            return;
        }
        let Some(offers) = self.chat_offers(pane_id, true) else {
            return;
        };
        let now = (offers.efforts.on).and_then(|e| effort::named(&e).map(str::to_owned));
        let levels = offers.efforts.list;
        let list = pick::List::new(pick::What::Effort, pick::levels(&levels), now);
        self.chat_show_list(pane_id, list);
    }

    /// Why a list of agent `kind`'s models shows none: they are being read,
    /// or the read failed.
    fn chat_models_note(&self, kind: AgentKind) -> Option<String> {
        use crate::features::stages::models::Reading;
        let name = model::name(kind);
        match self.engine.features.listed_models.reading {
            Reading::Failed => Some(format!("Couldn't read {name}'s models")),
            _ if model::read(kind) => Some(format!("Reading {name}'s models…")),
            _ => None,
        }
    }

    /// Show gerdr's list `list` in pane `pane_id`'s chat, in its agent's
    /// own menu's place, with the keys.
    fn chat_show_list(&mut self, pane_id: &str, list: pick::List) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        if chat.picker.is_some() && chat.list.is_none() {
            return; // The agent's own menu shows.
        }
        chat.picker = Some(Arc::new(list.menu()));
        chat.list = Some(list);
    }

    /// Open the list of the side questions asked of pane `pane_id`'s agent
    /// in its session, the latest first and picked.
    fn chat_open_side_list(&mut self, pane_id: &str) {
        let sides = self
            .chats
            .sides
            .get(pane_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let offers = (sides.iter().enumerate().rev())
            .map(|(n, side)| crate::features::stages::models::Offer {
                id: n.to_string(),
                name: side.question.clone(),
            })
            .collect::<Vec<_>>();
        if offers.is_empty() {
            return self.show_notice("No side questions asked in this session yet".to_owned());
        }
        self.chat_show_list(pane_id, pick::List::new(pick::What::Side, offers, None));
    }

    /// Show side question `n` of pane `pane_id`: its card in the chat,
    /// picked and scrolled into sight.
    fn chat_show_side(&mut self, pane_id: &str, n: usize) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        let Some(row) = btw::row_of(&chat.items, &chat.unfolded, n) else {
            return;
        };
        chat.picked = Some(row);
        chat.focus = ChatFocus::List;
        self.chat_show_picked(pane_id, None);
    }

    /// Bring the chats' lists of models up to date, after a read of them.
    pub(crate) fn refresh_chat_lists(&mut self) {
        let mut kinds = Vec::new();
        for (pane_id, chat) in chats_mut(&mut self.workspaces) {
            if (chat.list.as_ref()).is_some_and(|l| l.what == pick::What::Model) {
                kinds.push(pane_id.to_owned());
            }
        }
        for pane_id in kinds {
            let Some(kind) = self.chat_agent(&pane_id).and_then(super::source::kind) else {
                continue;
            };
            let offers =
                (self.chat_offers(&pane_id, true)).map_or_else(Vec::new, |o| o.models.list);
            let note = self.chat_models_note(kind);
            if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id)
                && let Some(list) = chat.list.as_mut()
            {
                list.refresh(offers);
                list.note = note;
                chat.picker = Some(Arc::new(list.menu()));
            }
        }
    }

    /// Open pane `pane_id`'s agent's own model or effort menu, by the agent
    /// driver: the chat shows it once its screen does (`model_menu`).
    fn chat_open_own_menu(&mut self, pane_id: &str, menu: OwnMenu) {
        if chat_mut(&mut self.workspaces, pane_id).is_some_and(|chat| chat.picker.is_some()) {
            return;
        }
        let facts = self.chat_facts(pane_id);
        if let Err(why) = self.drive(pane_id, facts, Act::Open(menu), LineFor::Chat) {
            tracing::warn!("opening the menu of the agent in pane {pane_id}: {why}");
            return self.show_error(format!("Couldn't open the agent's menu: {why}"));
        }
        (self.chat_jobs.model_asked).insert(pane_id.to_owned(), Instant::now());
        self.read_rows(pane_id.to_owned(), MENU_SHOWS);
    }

    /// Press `press` in pane `pane_id`'s agent's model menu, from its
    /// chat's keys; its screen is read again soon, as the menu moves.
    /// gerdr's own list takes it itself.
    fn chat_menu_press(&mut self, pane_id: &str, press: Press) {
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
            && let Some(list) = chat.list.as_mut()
        {
            let step = match press {
                Press::Key(key) => list.press(key),
                Press::Text(text) => {
                    list.typed(text);
                    pick::Step::Stay
                }
            };
            return self.chat_list_step(pane_id, step);
        }
        let act = match press {
            Press::Key("backspace") => Act::Search {
                erase: 1,
                typed: String::new(),
            },
            Press::Key(key) => match super::drive::key_named(key) {
                Some(key) => Act::Answer(key),
                None => return,
            },
            Press::Text(text) => Act::Search {
                erase: 0,
                typed: text.to_owned(),
            },
        };
        self.chat_on_screen(pane_id, act);
    }

    /// Have the agent driver do `act`, a key or a pick, in what pane
    /// `pane_id`'s agent shows: its screen is read again once it went.
    fn chat_on_screen(&mut self, pane_id: &str, act: Act) {
        let facts = self.chat_facts(pane_id);
        if let Err(why) = self.drive(pane_id, facts, act, LineFor::Chat) {
            tracing::warn!("pressing a key in pane {pane_id}: {why}");
            self.show_error(format!("Couldn't press the key in the agent's pane: {why}"));
        }
    }

    /// What a key or a pick did to pane `pane_id`'s gerdr list: it stays
    /// (drawn again), closes, or types its line to the agent and closes.
    /// A line refused keeps the list open.
    fn chat_list_step(&mut self, pane_id: &str, step: pick::Step) {
        let close = |me: &mut Self| {
            if let Some(chat) = chat_mut(&mut me.workspaces, pane_id) {
                (chat.list, chat.picker) = (None, None);
            }
        };
        match step {
            pick::Step::Stay => {
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
                    && let Some(list) = &chat.list
                {
                    chat.picker = Some(Arc::new(list.menu()));
                }
            }
            pick::Step::Close => close(self),
            pick::Step::Side(n) => {
                close(self);
                self.chat_show_side(pane_id, n);
            }
            pick::Step::Choice(i) => {
                close(self);
                self.chat_answer(pane_id, AskReply::Choice(i), None);
            }
            pick::Step::Send { compact } => {
                close(self);
                match compact {
                    true => self.chat_compact_send(pane_id),
                    false => self.chat_send(pane_id),
                }
            }
            pick::Step::Pick { act, name } => {
                let effort = matches!(act, Act::Effort(_));
                let in_menu = self
                    .chat_agent(pane_id)
                    .and_then(super::source::kind)
                    .is_some_and(|k| {
                        crate::agents::integrations::caps(k).effort == ModelSwitch::OwnMenu
                    });
                let facts = self.chat_facts(pane_id);
                if let Err(why) = self.drive(pane_id, facts, act, LineFor::Chat) {
                    tracing::warn!("switching the agent in pane {pane_id} to {name}: {why}");
                    return self.show_error(format!("Couldn't switch the agent to {name}: {why}"));
                }
                close(self);
                if effort && in_menu {
                    self.show_notice(format!("Switching the agent's effort to {name}"));
                }
                // Its button says it till its chat says what it is on.
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                    match effort {
                        true => chat.said.picked.effort = Some(name),
                        false => chat.said.picked.model = Some(name),
                    }
                }
            }
        }
    }

    /// Pick row `n` (from 1) of pane `pane_id`'s agent's model menu, as the
    /// chat shows it: its arrow moved onto it on the screen as it is now,
    /// then Enter. gerdr's own list types its line.
    fn chat_pick_row(&mut self, pane_id: &str, n: u8) {
        if let Some(list) = chat_mut(&mut self.workspaces, pane_id).and_then(|c| c.list.as_ref()) {
            let step = list.pick(usize::from(n).wrapping_sub(1));
            return self.chat_list_step(pane_id, step);
        }
        let chat = chat_of(&self.workspaces, pane_id);
        let (picking, waiting) = chat.map_or((false, false), |c| {
            (c.picker.is_some(), c.waiting.is_some())
        });
        if !picking && waiting {
            return self.chat_pick_waiting(pane_id, n);
        }
        let shown = chat_mut(&mut self.workspaces, pane_id).and_then(|chat| chat.picker.clone());
        let Some(label) = (shown.as_ref())
            .and_then(|shown| shown.choices.get(usize::from(n).wrapping_sub(1)))
            .map(|c| c.label.clone())
        else {
            return;
        };
        self.chat_on_screen(pane_id, Act::Pick(label));
    }

    /// Pick choice `n` of the menu pane `pane_id`'s agent waits on, one
    /// picked with its arrow (`Menu::arrows`): as its screen is now, the
    /// arrow moved onto it. The user's own answer is written in the reply
    /// box.
    fn chat_pick_waiting(&mut self, pane_id: &str, n: u8) {
        self.chat_on_screen(pane_id, Act::Answer(WaitKey::Row(n)));
    }

    /// Switching pane `pane_id`'s agent to mode `want` failed for `why`.
    fn chat_mode_failed(&mut self, pane_id: &str, want: &str, why: &str) {
        tracing::warn!("switching the agent in pane {pane_id} to {want}: {why}");
        self.show_error(format!("Couldn't switch the agent to {want}: {why}"));
    }

    /// Answer what pane `pane_id`'s agent asks, from its chat's card, with
    /// `answers` to its questions. One that waits no more (its hook gone,
    /// its time up) just loses its card.
    /// An answer that refuses once, where the agent asks what to do
    /// instead, gives the keys to the reply box.
    fn chat_answer(&mut self, pane_id: &str, reply: AskReply, answers: Option<Answers>) {
        let ask = self.chats.live.asks.shown(pane_id);
        let Some((ask, choices)) = ask.map(|ask| (ask.ask.clone(), ask.choices.clone())) else {
            return;
        };
        match answers {
            Some(answers) => self.live_answers(&ask, answers),
            None => self.live_answer(&ask, reply),
        }
        let picked = choice_of(&choices, reply).map(|i| &choices[i]);
        if picked.is_some_and(Choice::rejects_once)
            && let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
        {
            chat.focus = ChatFocus::Composer;
        }
    }

    /// Open the list of the choices pane `pane_id`'s ask offers, as its
    /// card has them from the left ("›").
    fn chat_open_choice_list(&mut self, pane_id: &str) {
        let Some(ask) = self.chats.live.asks.shown(pane_id) else {
            return;
        };
        let offers = (chrome::choice_order(&ask.choices).into_iter())
            .map(|i| crate::features::stages::models::Offer {
                id: i.to_string(),
                name: ask.choices[i].label.clone(),
            })
            .collect();
        self.chat_show_list(pane_id, pick::List::new(pick::What::Answer, offers, None));
    }

    /// Press `key` in pane `pane_id`, from its waiting panel's button, by the
    /// agent driver: a digit picks a menu's choice, without Enter.
    fn chat_wait_key(&mut self, pane_id: &str, key: WaitKey) {
        match key {
            WaitKey::Row(n) => self.chat_pick_row(pane_id, n),
            key => self.chat_on_screen(pane_id, Act::Answer(key)),
        }
    }

    /// Open the file edit or plan `i` of pane `pane_id`'s chat wrote, in the
    /// workspace's Zed.
    fn chat_open_path(&mut self, pane_id: &str, i: usize) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        let shown = rows(&chat.items, &chat.unfolded);
        let path = match shown.get(i).and_then(|row| row.item(&chat.items)) {
            Some(
                Item::Edit { path, .. }
                | Item::Plan {
                    path: Some(path), ..
                },
            ) => path,
            _ => return,
        };
        let mut file = PathBuf::from(path);
        if file.is_relative()
            && let Some(cwd) = self.chat_agent(pane_id).and_then(|a| a.cwd.clone())
        {
            file = cwd.join(file);
        }
        self.open_in_zed(&file, crate::panes::launch::Place::Tab, "the file");
    }

    /// Open link `url` in agent pane `pane_id`'s chat: a web page in a tab
    /// of the workspace, a file in its Zed, a relative path in the
    /// agent's folder.
    fn chat_open_link(&mut self, pane_id: &str, url: String) {
        if crate::is_web_link(&url) {
            return self.open_page(self.active_workspace, url);
        }
        let cwd = self.chat_agent(pane_id).and_then(|a| a.cwd.clone());
        if let Some(file) = crate::text::markdown::file_target(&url, cwd.as_deref()) {
            self.open_linked_file(file);
        }
    }

    /// Whether herdr pane `pane_id`'s own screen can be seen: painted in the
    /// active tab, not as its chat, and no panel or dialog over it (the
    /// feature panel, the repositories, the inbox…). An ask its TUI doesn't
    /// show beside the wait goes back to it then, to be answered there.
    pub(crate) fn screen_in_sight(&self, pane_id: &str) -> bool {
        let Some(tab) = self.tab() else {
            return false;
        };
        if tab.review().is_some_and(|review| review.page.is_none()) {
            return false;
        }
        (tab.shown_rects(self.content_rect()).into_iter()).any(|(id, rect)| {
            let screen = (tab.panes.iter()).any(|p| {
                p.id == id
                    && !self.chat_shown(p)
                    && p.herdr.as_ref().is_some_and(|h| h.pane_id == pane_id)
            });
            let r = tab.window_rect(id, rect).to_f64();
            let middle = Point::from((r.loc.x + r.size.w / 2.0, r.loc.y + r.size.h / 2.0));
            screen && !covers_chat(self.overlay_at(middle))
        })
    }

    /// The active tab's panes shown as chats: each pane's id, its herdr
    /// pane's, and what its chat is painted from.
    /// How long agent pane `pane_id`'s turn has run, in seconds, while it
    /// works as its chat would say: not paused, not asking. Its chat's
    /// words date the turn when it shows one. For the phone's working row.
    pub(crate) fn turn_took(&self, pane_id: &str) -> Option<u64> {
        let agent = (self.session.agents.iter()).find(|a| a.pane_id == pane_id)?;
        let asks = self.chats.live.asks.waits(pane_id);
        if agent.agent_status != AgentStatus::Working || asks || self.pane_paused(pane_id) {
            return None;
        }
        let items = (self.workspaces.iter().flat_map(|ws| &ws.tabs))
            .flat_map(|tab| &tab.panes)
            .filter(|p| p.herdr.as_ref().is_some_and(|h| h.pane_id == pane_id))
            .find_map(|p| p.chat.as_deref())
            .map_or(&[][..], |chat| &chat.items[..]);
        let since = self.chats.turns.get(pane_id)?.since(items)?;
        Some(crate::ai_work::now_ms().saturating_sub(since) / 1000)
    }

    /// What the bar over `pane` says while it shows its chat, in its
    /// command's place: the chat's label, where its agent stands, and when
    /// its turn began while it works.
    pub(crate) fn chat_head(
        &self,
        pane: &crate::Pane,
    ) -> Option<(String, Option<chrome::Standing>, Option<u64>)> {
        if !self.chat_shown(pane) {
            return None;
        }
        let pane_id = &pane.herdr.as_ref()?.pane_id;
        let agent = self.chat_agent(pane_id)?;
        let chat = pane.chat.as_ref()?;
        let standing = chrome::chat_standing(
            self.pane_paused(pane_id),
            self.chats.live.asks.waits(pane_id),
            agent.agent_status,
        );
        let since = (standing == Some(chrome::Standing::Working))
            .then(|| self.chats.turns.get(pane_id)?.since(&chat.items))
            .flatten();
        Some((chat_label(agent, chat), standing, since))
    }

    /// The chats of the active tab, each by its pane: view building, so
    /// it lays each out for the hover it draws.
    fn chat_places(&self) -> Vec<(u32, String, ChatView)> {
        let Some(tab) = self.tab() else {
            return Vec::new();
        };
        if tab.review().is_some_and(|review| review.page.is_none()) {
            return Vec::new();
        }
        let focused = tab.focused_id().filter(|_| self.chat_has_keys());
        let pointer = Some(self.ui.mouse.pos).filter(|pos| self.overlay_at(*pos).is_none());
        (tab.shown_rects(self.content_rect()).into_iter())
            .filter_map(|(id, rect)| {
                let pane = (tab.panes.iter()).find(|p| p.id == id && self.chat_shown(p))?;
                let pane_id = &pane.herdr.as_ref()?.pane_id;
                let agent = self.chat_agent(pane_id)?;
                let chat = pane.chat.as_ref()?;
                let label = chat_label(agent, chat);
                let offers = (super::source::kind(agent)).map(|kind| offers::of(kind, &chat.said));
                let offers = offers.as_ref();
                // Its model's button, and its effort's right of it: the one
                // its chat offers it is on.
                let button = |how: ModelSwitch, on: &Option<String>, none: &str| {
                    (how != ModelSwitch::None)
                        .then(|| on.clone().unwrap_or_else(|| none.to_owned()))
                };
                let model = offers.and_then(|o| button(o.models.how, &o.models.on, "Model"));
                let effort = offers.and_then(|o| button(o.efforts.how, &o.efforts.on, "Effort"));
                let compact = offers.is_some_and(|o| o.compact.is_some());
                let modes = offers.map_or_else(Vec::new, |o| o.modes.list.clone());
                let mode_on = offers.and_then(|o| o.modes.on.clone());
                let auto_approve = offers.and_then(|o| o.auto_approve.clone());
                let context_now = offers.and_then(|o| o.context);
                // Send compacts first past the limit; while a reply waits
                // for the compact, the context's place says so.
                let limit = self.settings.chat.compact_above;
                let draft = chat.draft.line();
                let compact_first = super::compact_send::compact_first(
                    context_now.as_ref(),
                    limit,
                    compact,
                    &draft.text,
                );
                let context = match chat.held {
                    true => Some(super::compact_send::HELD_SAID.to_owned()),
                    false => context_now.map(|c| c.said_over(limit)),
                };
                let over = !chat.held && context_now.is_some_and(|c| c.over(limit));
                let ask = self.chats.live.asks.shown(pane_id).cloned();
                let mut view = ChatView {
                    rect: tab.window_rect(id, rect),
                    label,
                    cwd: agent.cwd.clone(),
                    status: agent.agent_status,
                    paused: self.pane_paused(pane_id),
                    reading: chat.reading.clone(),
                    items: chat.items.clone(),
                    unfolded: chat.unfolded.clone(),
                    picked: chat.picked,
                    top: chat.top,
                    pin_hid: chat.pin_hid,
                    focus: chat.focus,
                    focused: focused == Some(id),
                    draft,
                    // The agent's model menu takes the waiting panel's place.
                    waiting: chat.waiting.clone().filter(|_| chat.picker.is_none()),
                    suggestion: chat.suggestion.clone(),
                    hints: chat_footer(
                        chat,
                        ask.as_ref(),
                        !modes.is_empty(),
                        model.is_some(),
                        effort.is_some(),
                        compact,
                        compact_first,
                    ),
                    slash: (chat.slash.as_ref())
                        .filter(|slash| slash.open())
                        .map(chrome::SlashView::of),
                    attached: (chat.attached.iter())
                        .map(|path| files::label(path, agent.cwd.as_deref()))
                        .collect(),
                    earlier: match (chat.earlier, chat.reading_earlier) {
                        (false, _) => None,
                        (true, reading) => Some(reading),
                    },
                    hover: None,
                    running: unread(&chat.items, &chat.live.running),
                    card: (ask.as_ref())
                        .filter(|ask| !ask.questions.is_empty())
                        .map(|ask| chat.card.view(ask)),
                    ask,
                    since: (self.chats.turns.get(pane_id)).and_then(|t| t.since(&chat.items)),
                    modes,
                    mode: mode_on,
                    model,
                    effort,
                    auto_approve,
                    zoomed: tab.zoomed() == Some(id),
                    context,
                    context_over: over,
                    compact,
                    compact_first,
                    held: chat.held,
                    sides: (self.chats.sides.get(pane_id).into_iter().flatten())
                        .map(|side| side.question.clone())
                        .collect(),
                    picker: chat.picker.clone(),
                    pick: chat.pick.clone(),
                };
                view.hover = pointer
                    .filter(|pos| view.rect.to_f64().contains(*pos))
                    .and_then(|pos| chrome::chat_layout(&view).hit(pos));
                Some((id, pane_id.clone(), view))
            })
            .collect()
    }

    /// The layout of the chat in the window at `rect`, as the last frame
    /// drew it.
    fn chat_drawn(&self, rect: chrome::Rect) -> Option<chrome::ChatLayout> {
        let mut drawn = self.chrome.drawn().chats.iter();
        drawn
            .find(|(at, _)| *at == rect)
            .map(|(_, layout)| layout.clone())
    }

    /// What the chats of the active tab are painted from.
    pub(crate) fn chat_views(&self) -> Vec<ChatView> {
        (self.chat_places().into_iter())
            .map(|(_, _, view)| view)
            .collect()
    }

    /// Whether a pane shown as a chat is at `pos`.
    pub(crate) fn chat_at(&self, pos: Point<f64, Logical>) -> bool {
        self.chat_place_at(pos).is_some()
    }

    /// The chat at `pos`, if one is painted there.
    fn chat_place_at(&self, pos: Point<f64, Logical>) -> Option<(u32, String, ChatView)> {
        (self.chat_places().into_iter()).find(|(_, _, view)| view.rect.to_f64().contains(pos))
    }

    /// Whether a chat's control is under `pos`: the pointer is a hand over
    /// it (see `ChatHit::is_control`).
    pub(crate) fn chat_control_at(&self, pos: Point<f64, Logical>) -> bool {
        let Some(layout) =
            (self.chat_place_at(pos)).and_then(|(_, _, view)| self.chat_drawn(view.rect))
        else {
            return false;
        };
        layout.hint_at(pos).is_some() || layout.hit(pos).is_some_and(chrome::ChatHit::is_control)
    }

    /// Whether a chat's text field is under `pos`: its reply box or the
    /// Other field of its card. The pointer is an I-beam there.
    pub(crate) fn chat_field_at(&self, pos: Point<f64, Logical>) -> bool {
        let hit = (self.chat_place_at(pos))
            .and_then(|(_, _, view)| self.chat_drawn(view.rect))
            .and_then(|layout| layout.hit(pos));
        matches!(
            hit,
            Some(ChatHit::Composer | ChatHit::Card(chrome::CardHit::Other))
        )
    }

    /// The tooltip of a chat's part under `pos`: its button to the end's.
    pub(crate) fn chat_tip(&self, pos: Point<f64, Logical>) -> Option<crate::ui::tooltip::Tooltip> {
        let (_, _, view) = self.chat_place_at(pos)?;
        let layout = self.chat_drawn(view.rect)?;
        if let Some((i, rect)) = layout.mode_at(pos) {
            let tip = format!(
                "Switch the agent to {}, or to its next mode with",
                view.modes[i]
            );
            return Some(crate::ui::tooltip::Tooltip::new(&tip, rect).key(MODE_KEYS[0].chord));
        }
        if let Some(bar) = layout.pinned().filter(|bar| bar.to_f64().contains(pos)) {
            return Some(crate::ui::tooltip::Tooltip::new("Go to your message", bar));
        }
        if let Some(rect) = layout.model_at(pos) {
            let tip = "Pick the model the agent runs on";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(MODEL_KEYS[0].chord));
        }
        if let Some(rect) = layout.effort_at(pos) {
            let tip = "Pick the effort the agent reasons with";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(EFFORT_KEYS[0].chord));
        }
        if let Some(rect) = layout.auto_at(pos) {
            let tip = "Have the agent run every tool without asking, or ask again";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(AUTO_KEYS[0].chord));
        }
        if let Some(rect) = layout.compact_at(pos) {
            let tip = "Have the agent compact its context, keeping a summary";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(COMPACT_KEYS[0].chord));
        }
        if let Some(rect) = layout.sides_at(pos) {
            let tip = "List the side questions asked in this session";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(SIDES_KEYS[0].chord));
        }
        if view.compact && layout.send.to_f64().contains(pos) {
            let (tip, key) = match (view.held, view.compact_first) {
                (true, _) => ("Take the reply back; nothing was sent", "Esc"),
                (false, true) => (
                    "Have the agent compact its context, then send this reply",
                    "Enter",
                ),
                (false, false) => ("Send this reply", "Enter"),
            };
            return Some(crate::ui::tooltip::Tooltip::new(tip, layout.send).key(key));
        }
        if let Some(rect) = layout.send_more_at(pos) {
            let tip = match view.compact_first {
                true => "Send without compacting",
                false => "Compact the agent's context first, then send",
            };
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key("Alt+Enter"));
        }
        let button = layout.bottom_button()?;
        (button.to_f64().contains(pos))
            .then(|| crate::ui::tooltip::Tooltip::new("Go to the end", button).key("Shift+G"))
    }

    /// `button` went down at `pos` over a chat: its pane takes the focus, and
    /// a left press (only: checklist O2) does what is under it. Whether a
    /// chat was there. A press in the reply box gives it the keys; the caret
    /// is then placed by `field` (the text fields' own press).
    pub(crate) fn chat_press(
        &mut self,
        pos: Point<f64, Logical>,
        button: u32,
        field: impl FnOnce(&mut Self),
    ) -> bool {
        let Some((id, pane_id, view)) = self.chat_place_at(pos) else {
            return false;
        };
        self.focus_pane(|_| Some(id));
        if button != crate::input::BTN_LEFT {
            return true;
        }
        let Some(layout) = self.chat_drawn(view.rect) else {
            return true;
        };
        // A key hint does what its key does (checklist K3).
        if let Some(i) = layout.hint_at(pos) {
            let keys = view.hints[i].0.clone();
            self.press_hint(crate::overlay::Overlay::Chat, &keys, pos);
            return true;
        }
        let on_panel = layout
            .waiting
            .is_some_and(|panel| panel.to_f64().contains(pos));
        if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id)
            && press_off_list(chat, on_panel, layout.hit(pos))
        {
            return true;
        }
        let Some(hit) = layout.hit(pos) else {
            return true;
        };
        // A press on the words selects from there.
        if matches!(hit, ChatHit::Item(_)) {
            self.chat_press_text(&pane_id, &layout, pos);
        }
        let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) else {
            return true;
        };
        match press_hit(chat, hit, &view, &layout) {
            None => {}
            Some(ChatDo::Field) => field(self),
            Some(ChatDo::ShowScreen) => self.toggle_pane_chat(id),
            Some(ChatDo::BarDrag) => {
                self.ui.mouse.grab = Some(Grab::ChatBar(pane_id));
                self.chat_drag(pos);
            }
            Some(act) => self.chat_do(&pane_id, act),
        }
        true
    }

    /// A press at `pos` on pane `pane_id`'s chat laid out as `layout`, on
    /// an item: on its words, it starts selecting there, by chars; a second
    /// in a row by words and a third by lines; with Shift, what was
    /// selected reaches there instead (`page_text::press_pick`). Off them,
    /// what was selected goes.
    fn chat_press_text(
        &mut self,
        pane_id: &str,
        layout: &chrome::ChatLayout,
        pos: Point<f64, Logical>,
    ) {
        let spot =
            (layout.text_at(pos, false)).and_then(|at| Some((at, layout.line_text(at.line)?)));
        let shift = (self.seat.get_keyboard()).is_some_and(|k| k.modifier_state().shift);
        let count = self.ui.mouse.press_count;
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        if chat.press_text(spot, shift, count) {
            self.ui.mouse.grab = Some(Grab::Text(Owner::Chat(pane_id.to_owned(), None)));
        }
    }

    /// The pointer moved to `pos` holding a press on a chat's words: the
    /// selection reaches the char nearest it in view. Past the list's top
    /// or bottom the list scrolls on (`chat_text_edge_tick`).
    pub(crate) fn chat_text_drag(&mut self, pos: Point<f64, Logical>) {
        let Some(Grab::Text(Owner::Chat(pane_id, _))) = self.ui.mouse.grab.clone() else {
            return;
        };
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| *p == pane_id)
        else {
            self.ui.mouse.grab = None;
            return;
        };
        let Some(layout) = self.chat_drawn(view.rect) else {
            return;
        };
        let list = layout.list;
        let mut at = pos;
        at.y = at.y.clamp(
            f64::from(list.loc.y),
            f64::from(list.loc.y + list.size.h - 1),
        );
        let Some(spot) = layout.text_at(at, true) else {
            return;
        };
        let Some(said) = layout.line_text(spot.line) else {
            return;
        };
        if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id)
            && let (Some(pick), Some(by)) = (chat.pick.as_mut(), chat.pick_by)
        {
            crate::features::page_text::drag_pick(pick, by, spot, said);
        }
    }

    /// The press selecting pane `pane_id`'s chat's words is let go: a
    /// click that went nowhere selects nothing.
    pub(crate) fn chat_text_release(&mut self, pane_id: &str) {
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
            && chat.pick.as_ref().is_some_and(|p| p.anchor == p.cursor)
        {
            (chat.pick, chat.pick_by) = (None, None);
        }
    }

    /// Every frame: a press selecting a chat's words held past its list's
    /// top or bottom scrolls it on that way, faster the further past, and
    /// the selection with it. Whether it is past. Lays out: it runs
    /// before a frame, for scroll bounds.
    pub(crate) fn chat_text_edge_tick(&mut self, now: Instant) -> bool {
        let Some(Grab::Text(Owner::Chat(pane_id, _))) = self.ui.mouse.grab.clone() else {
            return false;
        };
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| *p == pane_id)
        else {
            return false;
        };
        let layout = chrome::chat_layout(&view);
        let (top, bottom) = (
            f64::from(layout.list.loc.y),
            f64::from(layout.list.loc.y + layout.list.size.h),
        );
        let edge = match self.ui.mouse.pos.y {
            y if y < top => y - top,
            y if y > bottom => y - bottom,
            _ => 0.0,
        };
        let Some(held) = self.ui.mouse.grab.as_mut().and_then(Grab::edge) else {
            return false;
        };
        let by = crate::ui::scrolling::edge_steps(held, now, edge);
        if by != 0 {
            let max = chat_bounds(&layout).max;
            let to = (view.top + (by * i64::from(chrome::body_line())) as f64).clamp(0.0, max);
            if to != view.top {
                self.chat_scroll_to(&pane_id, Some(to));
                self.chat_text_drag(self.ui.mouse.pos);
            }
        }
        edge != 0.0
    }

    /// A key for the words selected in the focused chat: Ctrl+C and `y`
    /// copy them, Esc lets them go (`page_text::PICK_KEYS`). False when
    /// none are selected or the key isn't one of those.
    fn chat_pick_key(&mut self, pane_id: &str, mods: &ModifiersState, sym: Keysym) -> bool {
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| p == pane_id)
        else {
            return false;
        };
        if view.pick.is_none() || view.focus != ChatFocus::List {
            return false;
        }
        let picked = (self.chat_drawn(view.rect)).and_then(|l| l.picked_text(view.pick.as_ref()));
        let ctx = crate::features::page_text::PickCtx {
            picked: picked.is_some(),
            search: false,
        };
        match key_table::press(crate::features::page_text::PICK_KEYS, &ctx, mods, sym) {
            Some(crate::features::page_text::PickKey::Copy) => {
                if let Some(text) = picked {
                    let note = crate::features::page_text::copied_note(&text);
                    self.copy_text(text);
                    self.show_success(note);
                }
                true
            }
            Some(crate::features::page_text::PickKey::Unselect) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                    (chat.pick, chat.pick_by) = (None, None);
                }
                true
            }
            _ => false,
        }
    }

    /// The pointer moved to `pos` holding a chat's scrollbar: its list
    /// stands where the pointer is along it.
    pub(crate) fn chat_drag(&mut self, pos: Point<f64, Logical>) {
        let Some(Grab::ChatBar(pane_id)) = self.ui.mouse.grab.clone() else {
            return;
        };
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| *p == pane_id)
        else {
            self.ui.mouse.grab = None;
            return;
        };
        let Some(layout) = self.chat_drawn(view.rect) else {
            return;
        };
        let b = chat_bounds(&layout);
        let list = layout.list;
        let along = (pos.y - f64::from(list.loc.y)) / f64::from(list.size.h.max(1));
        let top = along.clamp(0.0, 1.0) * b.max;
        self.chat_scroll_to(&pane_id, (top < b.max).then_some(top));
    }

    /// The list of pane `pane_id`'s chat scrolled for its picked item to
    /// show, when the keys moved it from `was`. Lays out: scrolling into
    /// view after a key.
    fn chat_show_picked(&mut self, pane_id: &str, was: Option<usize>) {
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| p == pane_id)
        else {
            return;
        };
        let Some(i) = view.picked.filter(|_| view.picked != was) else {
            return;
        };
        let Some((y, h)) = chrome::chat_item_span(&view, i) else {
            return;
        };
        // Above, it shows under the bar of the user's words.
        let room = chrome::chat_pin_room(&view, i);
        let (y, h, shown) = (
            f64::from(y - room),
            f64::from(h + room),
            f64::from(chrome::chat_layout(&view).list.size.h),
        );
        let to = match () {
            _ if y < view.top => y,
            _ if y + h > view.top + shown => (y + h - shown).min(y),
            _ => return,
        };
        self.chat_scroll_to(pane_id, Some(to));
    }

    /// The wheel or fingers moved over a chat at `pos`: its list moves, and
    /// stops following new items once moved up. Whether a chat was there.
    /// Lays out for its scroll bounds.
    pub(crate) fn chat_scroll(&mut self, pos: Point<f64, Logical>, motion: Option<Motion>) -> bool {
        let Some((_, pane_id, view)) = self.chat_place_at(pos) else {
            return false;
        };
        let Some(motion) = motion else {
            return true;
        };
        let b = chat_bounds(&chrome::chat_layout(&view));
        if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) {
            chat.wheel(motion, Instant::now(), b);
        }
        true
    }

    /// Move each chat shown on to `now`: one following new items stands at
    /// its bottom; one scrolled back to its bottom follows them again.
    /// Lays out: it runs before a frame, for scroll bounds.
    pub(crate) fn chat_scroll_tick(&mut self, now: Instant) {
        let mut at_top = Vec::new();
        for (_, pane_id, view) in self.chat_places() {
            let b = chat_bounds(&chrome::chat_layout(&view));
            let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) else {
                continue;
            };
            if chat.scroll_tick(now, b, || chrome::chat_pin_full(&view)) {
                at_top.push(pane_id);
            }
        }
        for pane_id in at_top {
            self.chat_earlier(&pane_id);
        }
    }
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
pub(crate) enum LineFor {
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

impl crate::overlay::Popup for ChatPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts {
            name: "the chat",
            class: crate::overlay::Class::Inline,
            grabs: false,
            keys: crate::overlay::Keys::AfterPrefix,
            over: crate::overlay::Over::Everything,
            toggled_by: None,
            outside: crate::overlay::Outside::Nothing,
            field: true,
            all_buttons: false,
        }
    }

    fn is_open(&self, g: &Gerdr) -> bool {
        g.focused_chat().is_some()
    }

    /// The chat takes its presses and wheel in the panes' own way (see
    /// `chat_press`, `chat_scroll`), not as a popup.
    fn covers(&self, _g: &Gerdr, _pos: Point<f64, Logical>) -> bool {
        false
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        g.chat_key(mods, sym, typed);
        None
    }

    fn field_spot(&self, g: &Gerdr) -> Option<FieldSpot> {
        g.chat_field_spot()
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.chat_field_mut()
    }

    /// Its reply box holds lines wrapped to it.
    fn field_wraps(&self, _g: &Gerdr) -> bool {
        true
    }
}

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

    #[test]
    fn a_panel_over_a_chat_hides_it_but_toasts_and_help_dont() {
        use crate::overlay::Overlay;
        assert!(!covers_chat(None));
        assert!(covers_chat(Some(Overlay::Features)));
        assert!(covers_chat(Some(Overlay::Repos)));
        assert!(covers_chat(Some(Overlay::Confirm)));
        assert!(!covers_chat(Some(Overlay::Toasts)));
        assert!(!covers_chat(Some(Overlay::Help)));
        assert!(!covers_chat(Some(Overlay::Tooltip)));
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
    fn press(chat: &mut PaneChat, keys: &str, typed: char) -> Option<ChatDo> {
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

    fn user(id: &str, text: &str) -> Item {
        Item::User {
            id: id.into(),
            at: None,
            text: text.into(),
        }
    }

    fn with_items(items: Vec<Item>) -> PaneChat {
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
    fn a_press_changes_the_chat_or_says_what_gerdr_does() {
        let mut view = crate::chrome::test_chat_view();
        view.modes = vec!["Plan".into()];
        let layout = chrome::chat_layout(&view);
        let mut chat = with_items(vec![user("u1", "one"), user("u2", "two")]);
        chat.attached = vec!["a.txt".into()];
        let press = |chat: &mut PaneChat, hit| press_hit(chat, hit, &view, &layout);
        // In the chat itself: a fold opens and closes, a chip goes.
        assert_eq!(press(&mut chat, ChatHit::Fold(0)), None);
        assert!(chat.unfolded.contains("u1"));
        assert_eq!(chat.picked, Some(0));
        assert_eq!(press(&mut chat, ChatHit::Fold(0)), None);
        assert!(!chat.unfolded.contains("u1"));
        assert_eq!(press(&mut chat, ChatHit::Attached(0)), None);
        assert!(chat.attached.is_empty());
        // Asked of gerdr.
        assert_eq!(press(&mut chat, ChatHit::Composer), Some(ChatDo::Field));
        assert_eq!(chat.focus, ChatFocus::Composer);
        assert_eq!(press(&mut chat, ChatHit::Send), Some(ChatDo::Send));
        assert_eq!(press(&mut chat, ChatHit::Scrollbar), Some(ChatDo::BarDrag));
        assert_eq!(
            press(&mut chat, ChatHit::ShowScreen),
            Some(ChatDo::ShowScreen)
        );
        assert_eq!(
            press(&mut chat, ChatHit::Mode(0)),
            Some(ChatDo::PickMode("Plan".into()))
        );
        assert_eq!(press(&mut chat, ChatHit::Mode(1)), None);
        assert_eq!(
            press(&mut chat, ChatHit::Side(2)),
            Some(ChatDo::ShowSide(2))
        );
        assert_eq!(
            press(&mut chat, ChatHit::AskReview),
            Some(ChatDo::Warn("The plan isn't in the chat yet"))
        );
        // The bar of the user's words picks its item and scrolls to it.
        assert!(matches!(
            press(&mut chat, ChatHit::Pinned(1)),
            Some(ChatDo::ScrollTo(_))
        ));
        assert_eq!((chat.picked, chat.focus), (Some(1), ChatFocus::List));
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

//! An agent's pane painted as a chat (see `crate::chat`), in the pane's
//! place, under its pane bar (which names it): the items (folded tool cards, edits with their
//! change, the agent's markdown), the waiting panel while it waits on the
//! user (its menu as gerdr's own, else its screen rows, and the keys to
//! answer), and the reply box.

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    cell::RefCell,
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use super::consts::{SIDEBAR_WIDTH, at_text};
use super::features::{LineText, TextPick, TextSpot};
use super::{Palette, Rect, Rgb, Standing, Thumb, row_button};
use crate::{
    chat::{
        ChatFocus, Item, Reading, ToolOut,
        commands::Slash,
        live::{AskReply, Choice, PendingAsk, Question, Running},
        menu::Menu,
        questions::CardView,
        rows::{self, Row},
        screen::Waiting,
        source::NOT_YET,
    },
    geometry::Rectangle,
    panes::herdr::AgentStatus,
    text::markdown::DocBlock,
    ui::text_field::Line,
};

#[cfg(feature = "desktop")]
pub use desktop::*;

/// What a pane's chat is painted from, each frame. Cheap to compare: the
/// items and screen rows by their `Arc`.
#[derive(Clone, Debug)]
pub struct ChatView {
    /// The pane's client rect, in output coordinates.
    pub rect: Rect,
    /// What the chat is called: the agent, and the chat found ("Reply to
    /// claude…" names its agent).
    pub label: String,
    /// The agent's folder: paths in it show relative to it.
    pub cwd: Option<PathBuf>,
    pub status: AgentStatus,
    /// Its agent is paused (Prefix Alt+A): nothing can be sent.
    pub paused: bool,
    pub reading: Reading,
    pub items: Arc<Vec<Item>>,
    pub unfolded: HashSet<String>,
    pub picked: Option<usize>,
    /// How far down the list is scrolled, in logical pixels.
    pub top: f64,
    /// How far the bar of the user's words has slid up out of sight:
    /// scrolling down slides it away, scrolling up brings it back.
    pub pin_hid: i32,
    pub focus: ChatFocus,
    /// This pane has the keys.
    pub focused: bool,
    pub draft: Line,
    pub waiting: Option<Arc<Waiting>>,
    /// What its agent suggests saying next: the empty reply box shows it
    /// in place of its placeholder.
    pub suggestion: Option<String>,
    /// The footer's key hints, from the chat's key tables (`chat::footer`).
    pub hints: Vec<(String, String)>,
    /// Its transcript holds messages before those read: whether they are
    /// being read (true) or can be asked for (false).
    pub earlier: Option<bool>,
    pub hover: Option<ChatHit>,
    /// The tools its agent's hooks said run that the transcript doesn't
    /// hold yet (`rows::unread`): rows at the list's end.
    pub running: Vec<Running>,
    /// What its agent asks to run, waiting on the chat's answer: a card in
    /// the waiting panel's place.
    pub ask: Option<PendingAsk>,
    /// When its agent's turn began (Unix ms), while it works: what the
    /// working row's clock counts from.
    pub since: Option<u64>,
    /// The `/` menu over the reply box, while it shows.
    pub slash: Option<SlashView>,
    /// What the chips of the files attached to the reply say, over the
    /// reply box.
    pub attached: Vec<String>,
    /// The modes its agent offers (`chat::mode::offered`), under the reply
    /// box; none for an agent without.
    pub modes: Vec<String>,
    /// The one its screen last said it is in.
    pub mode: Option<String>,
    /// The label of its model's button at the right of the modes, for an
    /// agent whose model gerdr can switch (`chat::model`): the model it is
    /// on, else "Model".
    pub model: Option<String>,
    /// The label of its effort's button, right of the model's, for an
    /// agent whose effort gerdr can switch: the effort it is on, else
    /// "Effort".
    pub effort: Option<String>,
    /// Whether its agent approves every tool itself (`on`, `off`,
    /// `unknown`), for one that can switch it: its button right of the
    /// effort's.
    pub auto_approve: Option<String>,
    /// Whether its pane is zoomed: the button unzooming it floats in its
    /// bottom right corner, so the column keeps clear of it.
    pub zoomed: bool,
    /// How full its agent's context is, in words ("context 84k / 1M"),
    /// where its chat says: left of Compact under the reply box.
    pub context: Option<String>,
    /// Whether the context is past `[chat] compact_above`: its words warn.
    pub context_over: bool,
    /// Whether its agent compacts its context on a command of its own
    /// (`chat::commands::compact_line`): Compact under the reply box, left
    /// of the model's button, and Send's ▾.
    pub compact: bool,
    /// Whether Send compacts first ("Compact and send",
    /// `chat::compact_send`).
    pub compact_first: bool,
    /// A reply waits for the compact: Send takes it back.
    pub held: bool,
    /// The side questions (`/btw …`) asked in its agent's session, in the
    /// order asked: listed right of the column when there is room, else
    /// behind "Side questions" under the reply box.
    pub sides: Vec<String>,
    /// The user's picks on the card of the ask's questions, while it asks
    /// some.
    pub card: Option<CardView>,
    /// The agent's own model menu, read off its screen while it shows
    /// (`chat::model_menu`): in the waiting panel's place, its rows picked
    /// with the arrows.
    pub picker: Option<Arc<Menu>>,
    /// Its words selected with the pointer: lines as `ChatLayout::line_text`
    /// counts them.
    pub pick: Option<TextPick>,
}

/// The `/` menu's rows in sight, as painted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlashView {
    /// Each command's `/name` with what it takes, and what it does.
    pub rows: Vec<(String, String)>,
    /// Where the first row is among the commands matching.
    pub first: usize,
    /// The row picked, among `rows`.
    pub picked: usize,
}

impl SlashView {
    pub fn of(slash: &Slash) -> Self {
        let (first, shown) = slash.in_sight();
        let rows = (shown.iter().map(|i| &slash.all[*i]))
            .map(|c| {
                let name = match c.hint.is_empty() {
                    _ if slash.files.is_some() => c.name.clone(),
                    true => c.line(),
                    false => format!("{} {}", c.line(), c.hint),
                };
                (name, c.about.clone())
            })
            .collect();
        Self {
            rows,
            first,
            picked: slash.picked - first,
        }
    }
}

impl PartialEq for ChatView {
    fn eq(&self, other: &Self) -> bool {
        let rows = |w: &Option<Arc<Waiting>>, v: &Option<Arc<Waiting>>| match (w, v) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        self.rect == other.rect
            && self.zoomed == other.zoomed
            && self.label == other.label
            && self.cwd == other.cwd
            && self.status == other.status
            && self.paused == other.paused
            && self.reading == other.reading
            && Arc::ptr_eq(&self.items, &other.items)
            && self.unfolded == other.unfolded
            && self.picked == other.picked
            && self.top == other.top
            && self.pin_hid == other.pin_hid
            && self.focus == other.focus
            && self.focused == other.focused
            && self.draft == other.draft
            && rows(&self.waiting, &other.waiting)
            && self.suggestion == other.suggestion
            && self.hints == other.hints
            && self.earlier == other.earlier
            && self.hover == other.hover
            && self.running == other.running
            && self.ask == other.ask
            && self.since == other.since
            && self.slash == other.slash
            && self.attached == other.attached
            && self.modes == other.modes
            && self.mode == other.mode
            && self.model == other.model
            && self.effort == other.effort
            && self.context == other.context
            && self.compact == other.compact
            && self.context_over == other.context_over
            && self.compact_first == other.compact_first
            && self.held == other.held
            && self.sides == other.sides
            && self.card == other.card
            && self.picker == other.picker
            && self.pick == other.pick
    }
}

/// A key the waiting panel sends the agent, by its button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WaitKey {
    Esc,
    Up,
    Down,
    /// To the questions' tab before or after.
    Left,
    Right,
    Enter,
    /// Takes back a letter typed on its screen, as in a menu's search.
    Backspace,
    /// Opens the question an agent asked while it works on (Codex's queued
    /// `request_user_input_async`: "shift+← to answer").
    ShiftLeft,
    /// A menu choice, 1 to 9.
    Digit(u8),
    /// A row of the agent's model menu, from 1: its arrow moved onto it,
    /// then Enter.
    Row(u8),
}

/// What is under the pointer in a chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatHit {
    /// An item's card, by index: picks it.
    Item(usize),
    /// An item's fold mark or head row: folds or unfolds it.
    Fold(usize),
    /// An edit's path: opens the file.
    Path(usize),
    /// "Show all" under a tool output cut short.
    ShowAll(usize),
    /// "Earlier messages", above the first one read.
    Earlier,
    /// A key button of the waiting panel.
    Key(WaitKey),
    /// The reply box.
    Composer,
    /// Send: says what it does (`ChatView::compact_first`, `held`).
    Send,
    /// The ▾ right of Send: lists the ways to send.
    SendMore,
    /// The Attach button, left of Send: opens the file picker.
    Attach,
    /// A file attached to the reply, by its chip's place: takes it off.
    Attached(usize),
    /// "Show screen", where the chat couldn't be found or read, and on the
    /// ask's card.
    ShowScreen,
    /// Allow or Deny on the ask's card, or one of the agent's own choices.
    Answer(AskReply),
    /// "›" on the ask's card, where its choices don't all fit: lists them.
    AskMore,
    /// The ask's head row: shows or folds what it would run.
    AskFold,
    /// "Show whole plan" under a plan ask's peek: opens the plan's card in
    /// the list instead.
    AskPlan,
    /// "Review" under a plan ask's peek: opens the plan in a file's tab, to
    /// comment on and send back.
    AskReview,
    /// "Review" under a plan card, by row: the same for that plan.
    ReviewPlan(usize),
    /// The list's scrollbar.
    Scrollbar,
    /// A command of the `/` menu, by its place among those matching.
    Command(usize),
    /// The button at the list's foot while it is scrolled up: goes to the
    /// last item and follows new ones.
    Bottom,
    /// The bar at the list's top while it is scrolled up past the user's
    /// words: row `n`, the last of them. Goes to it.
    Pinned(usize),
    /// One of the agent's modes under the reply box, by its place in
    /// `ChatView::modes`: switches the agent to it.
    Mode(usize),
    /// The model's button under the reply box: opens the picker of the
    /// agent's model; the effort's, of its effort.
    Model,
    Effort,
    /// Compact under the reply box: has the agent compact its context.
    Compact,
    /// Auto-approve under the reply box: turns the agent's own approving
    /// of every tool on or off.
    AutoApprove,
    /// "Side questions" under the reply box: lists them.
    Sides,
    /// A side question in the list right of the column, by its place in
    /// `ChatView::sides`: shows its card in the chat.
    Side(usize),
    /// A part of the card of the ask's questions.
    Card(CardHit),
    /// "Copy" on code block `.1` of item `.0` (its place among the item's
    /// blocks with a head), or of the ask's card's plan with no item.
    CopyCode(Option<usize>, usize),
    /// Link `.1` in the words of item `.0` (its place among the item's
    /// links), or of the ask's card's plan with no item: opens its page or
    /// its file.
    Link(Option<usize>, usize),
    /// Footer hint `n`: lights under the pointer, and a press does what its
    /// key does (`ChatLayout::hint_at`).
    Hint(usize),
}

impl ChatHit {
    /// Whether the pointer is a hand over it: not over the words, the reply
    /// box, the card's field or the scrollbar.
    pub fn is_control(self) -> bool {
        !matches!(
            self,
            ChatHit::Item(_)
                | ChatHit::Composer
                | ChatHit::Scrollbar
                | ChatHit::Card(CardHit::Other)
        )
    }
}

/// What is under the pointer on the card of an ask's questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardHit {
    /// A question's tab: shows it.
    Tab(usize),
    /// An option's row, Other's last: picks it.
    Row(usize),
    /// Other's field: its words.
    Other,
    /// Next, or Submit on the last question.
    Go,
}

/// `pick`'s ends, first to last, while the lines it was made on say what
/// they did then and it holds a char.
fn pick_ends(
    pick: Option<&TextPick>,
    lines: &[(Rect, LineText, bool)],
) -> Option<(TextSpot, TextSpot)> {
    let pick = pick?;
    let says = |spot: TextSpot, said: &str| lines.get(spot.line).is_some_and(|l| l.1.0 == said);
    (says(pick.anchor, &pick.said[0]) && says(pick.cursor, &pick.said[1]))
        .then(|| pick.ends())
        .filter(|(from, to)| from != to)
}
/// The questions' card has the keys, on its Other row: what they type is
/// its words.
fn on_other(view: &ChatView, card: &CardView) -> bool {
    view.focus == ChatFocus::List
        && (view.ask.as_ref())
            .and_then(|ask| ask.questions.get(card.at))
            .is_some_and(|q| card.row == q.options.len())
}

/// Whether its agent works: neither paused nor asking (what the pane bar's
/// mark blinking says).
fn works(view: &ChatView) -> bool {
    standing(view) == Some(Standing::Working)
}

/// The longest a clock reads (`clock::took`), every digit its widest: what
/// its place is laid out for, so the time it tells never changes the chat.
pub(super) const CLOCK_WIDEST: &str = "88m 88s";
/// Between "working" and its clock: a space.
pub(super) const CLOCK_GAP: i32 = 4;

/// Room in from the chat's sides, and between its parts.
const PAD: i32 = 12;
const PART_GAP: i32 = 8;
/// Between the `/` menu's edge and its rows: as far as a lit row's corner
/// is round, so it keeps inside the popup's corner.
const SLASH_BORDER: i32 = 4;
/// The widest the items' column gets: longer lines read badly.
const CHAT_MAX_W: i32 = 800;
/// Between two rows of one speaker, and where the speaker changes.
const STEP_GAP: i32 = 6;
const TURN_GAP: i32 = 18;
/// How many lines of an edit's change show while it is folded.
const EDIT_PEEK: usize = 8;
/// How many lines of the prompt a subagent was given show while folded.
const PROMPT_PEEK: usize = 3;
/// How many lines of a plan show while its card is folded.
const PLAN_PEEK: usize = 12;
/// A card's head row: its fold mark, name, gist and state.
fn card_row() -> i32 {
    row_button()
}
const CARD_GAP: i32 = 8;
/// Between links on one row: "Show whole plan" and "Review".
const LINK_GAP: i32 = 16;

/// What a plan's link to its review says, on its card and under its ask.
pub const REVIEW_PLAN: &str = "Review";
/// How far an option's description is pulled up into its label's row.
const NOTE_PULL: i32 = 6;
/// Room around the user's words on their ground.
const BUBBLE_PAD: i32 = 8;
/// How far a subagent's items are in from its card.
const NEST: i32 = 16;
/// How many lines of a tool's input or output, or of an edit's change,
/// show before "Show all".
pub const CHAT_CUT: usize = 200;
/// The most screen rows the waiting panel shows.
const WAIT_ROWS: usize = 14;
/// Room either side of a key button's label.
const KEY_PAD: i32 = 12;
/// How far a mode's segment sits in from its track's edge.
const MODE_INSET: i32 = 2;
/// The waiting panel's keys under the agent's screen rows.
const WAIT_KEYS: [WaitKey; 8] = [
    WaitKey::Esc,
    WaitKey::Digit(1),
    WaitKey::Digit(2),
    WaitKey::Digit(3),
    WaitKey::Up,
    WaitKey::Down,
    WaitKey::Enter,
    WaitKey::ShiftLeft,
];
/// The most lines of what an ask would run its card shows unfolded.
const ASK_LINES: usize = 12;
/// The ask card's buttons, as they say them (the footer hints take their
/// words: checklist K3).
pub const ASK_BUTTONS: [(ChatHit, &str); 3] = [
    (ChatHit::Answer(AskReply::Allow), "Allow"),
    (ChatHit::Answer(AskReply::Deny), "Deny"),
    (ChatHit::ShowScreen, SHOW_SCREEN),
];

/// The questions' card's buttons, as they say them: Next, or Submit on the
/// last question, then the one giving the questions back to the agent's own
/// menu (the footer hints take their words: checklist K3).
pub fn question_buttons(last: bool) -> [(ChatHit, &'static str); 2] {
    let go = if last { "Submit" } else { "Next" };
    [
        (ChatHit::Card(CardHit::Go), go),
        (ChatHit::Answer(AskReply::Pass), "Answer in terminal"),
    ]
}

/// The most characters a choice's button says of the agent's words.
const CHOICE_CHARS: usize = 28;
/// The button listing an ask's choices where they don't all fit.
pub const ASK_MORE: &str = "›";

/// The places in `choices` from left to right on the ask's card: the
/// agent's order, but the one that allows once last, as every bar's
/// primary (Alt+Shift+1… number them so).
pub fn choice_order(choices: &[Choice]) -> Vec<usize> {
    let (once, rest): (Vec<usize>, Vec<usize>) =
        (0..choices.len()).partition(|&i| choices[i].allows_once());
    rest.into_iter().chain(once).collect()
}

/// What a choice's button says: the agent's words, cut short.
pub fn choice_label(label: &str) -> String {
    match label.char_indices().nth(CHOICE_CHARS) {
        Some((cut, _)) => format!("{}…", label[..cut].trim_end()),
        None => label.to_owned(),
    }
}

/// The buttons under `view`'s ask, the primary first (laid from the
/// right): the questions' card's; else the agent's choices and Show
/// screen; else Allow, Deny and Show screen.
fn ask_buttons(view: &ChatView) -> Vec<(ChatHit, String)> {
    let owned = |(hit, label): (ChatHit, &str)| (hit, label.to_owned());
    match (&view.card, &view.ask) {
        (Some(card), Some(ask)) => (question_buttons(card.at + 1 >= ask.questions.len()))
            .map(owned)
            .to_vec(),
        (None, Some(ask)) if !ask.choices.is_empty() => {
            let choices = (choice_order(&ask.choices).into_iter().rev()).map(|i| {
                let label = choice_label(&ask.choices[i].label);
                (ChatHit::Answer(AskReply::Choice(i)), label)
            });
            choices
                .chain([owned((ChatHit::ShowScreen, SHOW_SCREEN))])
                .collect()
        }
        _ => ASK_BUTTONS.map(owned).to_vec(),
    }
}

/// What the questions' card's Other field says while it is empty.
const OTHER_HINT: &str = "Other…";

/// What `unfolded` holds for ask `ask` while its card shows what it would
/// run.
pub fn ask_key(ask: &str) -> String {
    format!("{ask}\u{0}ask")
}

/// Whether `ask`'s card shows what it would run, as `unfolded` has it: a
/// plan shows until folded, as it is what the answer is about; other input
/// once unfolded.
pub fn ask_open(ask: &PendingAsk, unfolded: &HashSet<String>) -> bool {
    unfolded.contains(&ask_key(&ask.ask)) != ask.plan
}

/// Plan `md` as blocks, parsed once while it stays the same (the ask's
/// card is laid out on every paint).
fn plan_blocks(md: &str) -> Arc<Vec<DocBlock>> {
    thread_local! {
        static KEPT: RefCell<Option<(String, Arc<Vec<DocBlock>>)>> = const { RefCell::new(None) };
    }
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        match kept.as_ref().filter(|(said, _)| said == md) {
            Some((_, blocks)) => blocks.clone(),
            None => {
                let blocks = Arc::new(crate::text::markdown::blocks(md));
                *kept = Some((md.to_owned(), blocks.clone()));
                blocks
            }
        }
    })
}

/// Its keys under a menu: its choices are buttons of their own. The tab
/// keys go when it asks one question.
const MENU_KEYS: [WaitKey; 6] = [
    WaitKey::Esc,
    WaitKey::Left,
    WaitKey::Right,
    WaitKey::Up,
    WaitKey::Down,
    WaitKey::Enter,
];
/// How wide a menu choice's number is.
const CHOICE_NUM: i32 = 28;
/// How big the check of an answered question's tab is.
const TAB_CHECK: i32 = 14;

/// What a key's button says.
fn key_label(key: WaitKey) -> String {
    match key {
        WaitKey::Esc => "Esc".into(),
        WaitKey::Up => "↑".into(),
        WaitKey::Down => "↓".into(),
        WaitKey::Left => "←".into(),
        WaitKey::Right => "→".into(),
        WaitKey::Enter => "Enter".into(),
        WaitKey::Backspace => "⌫".into(),
        WaitKey::ShiftLeft => "Shift+←".into(),
        WaitKey::Digit(d) | WaitKey::Row(d) => d.to_string(),
    }
}

/// Compact's label.
const COMPACT: &str = "Compact";

/// What Auto-approve's button says while the agent's approving is `state`
/// (`on`, `off`, `unknown`).
pub fn auto_label(state: &str) -> String {
    match state {
        "unknown" => "Auto-approve ?".to_owned(),
        state => format!("Auto-approve {state}"),
    }
}
/// The gap between Send and its ▾, one split button.
const SEND_SPLIT: i32 = 1;

/// What Send says: what it does now.
fn send_label(view: &ChatView) -> &'static str {
    use crate::chat::compact_send::{COMPACT_AND_SEND, SEND, TAKE_BACK};
    match (view.held, view.compact_first) {
        (true, _) => TAKE_BACK,
        (false, true) => COMPACT_AND_SEND,
        (false, false) => SEND,
    }
}
/// The side questions' button, and their list's title.
const SIDES: &str = "Side questions";

/// How wide the side questions' list right of the column is, when `view`
/// has some and room for it there.
fn sides_w(view: &ChatView) -> Option<i32> {
    let full = (view.rect.size.w - 2 * PAD).max(0);
    let room = (full - full.min(CHAT_MAX_W)) / 2;
    let w = at_text(SIDEBAR_WIDTH);
    (!view.sides.is_empty() && room >= w + 2 * PART_GAP).then_some(w)
}
/// Attach's label.
const ATTACH: &str = "Attach";

/// What ends a file's chip: a press on it takes the file off the reply.
const CHIP_X: &str = "\u{00d7}";

/// The first of `widths` that fit across `room`, `PART_GAP / 2` apart: the
/// rest drop from the end.
fn fitting<T>(widths: impl IntoIterator<Item = (T, i32)>, room: i32) -> Vec<(T, i32)> {
    let mut used = -(PART_GAP / 2);
    (widths.into_iter())
        .take_while(|(_, w)| {
            used += w + PART_GAP / 2;
            used <= room
        })
        .collect()
}

/// Whether a screen row is only a rule the terminal draws across: `────`.
fn is_rule_row(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.chars().all(|ch| matches!(ch, '─' | '━' | '═'))
}

/// The screen rows the waiting panel shows of `rows`: up to the last
/// one with something on it, the last `WAIT_ROWS` of those.
fn screen_rows<T>(rows: &[(String, T)]) -> &[(String, T)] {
    let end = (rows.iter())
        .rposition(|(text, _)| !text.trim().is_empty())
        .map_or(0, |i| i + 1);
    &rows[end.saturating_sub(WAIT_ROWS)..end]
}

/// The most characters of a question a tab without a header shows.
const TAB_CHARS: usize = 24;

/// What question `q`'s tab says: its header, else its first words.
fn tab_name(q: &Question) -> String {
    match q.header.trim() {
        "" if q.question.chars().count() > TAB_CHARS => {
            let cut: String = q.question.chars().take(TAB_CHARS - 1).collect();
            format!("{}…", cut.trim_end())
        }
        "" => q.question.clone(),
        header => header.to_owned(),
    }
}

/// Where a chat's agent stands, as the pane bar over the chat says it:
/// nothing while it is paused (the bar's note says so), the user's turn
/// while it asks the chat (herdr sees no menu on its screen then).
pub fn chat_standing(paused: bool, asks: bool, status: AgentStatus) -> Option<Standing> {
    if paused {
        return None;
    }
    if asks {
        return Some(Standing::Yours);
    }
    match status {
        AgentStatus::Working => Some(Standing::Working),
        AgentStatus::Blocked => Some(Standing::Yours),
        AgentStatus::Idle => Some(Standing::Idle),
        AgentStatus::Done => Some(Standing::Done),
        AgentStatus::Unknown => None,
    }
}

/// Where `view`'s agent stands.
fn standing(view: &ChatView) -> Option<Standing> {
    chat_standing(view.paused, view.ask.is_some(), view.status)
}

/// The agent's name in the chat's label ("claude · api" names claude).
fn agent_name(label: &str) -> &str {
    match label.split(" · ").next().map(str::trim) {
        Some(name) if !name.is_empty() => name,
        _ => "agent",
    }
}

/// What the list says in its items' place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Say<'a> {
    /// What goes on, centred: "Reading the chat…".
    Note(&'a str),
    /// Why there is no chat, centred, with "Show screen" under it.
    Problem(&'a str),
    /// Nothing said yet: where to start, at the list's top, with a link to
    /// the screen.
    Start,
}

/// What the list says in its items' place; none while it shows items.
fn message(view: &ChatView) -> Option<Say<'_>> {
    match &view.reading {
        Reading::Failed(why) => Some(Say::Problem(why)),
        // A chat not found holds side questions only: they show in its place.
        Reading::Missing(why) if why != NOT_YET && view.items.is_empty() => Some(Say::Problem(why)),
        Reading::Missing(why) if why != NOT_YET => None,
        _ if !view.running.is_empty() || works(view) => None,
        // The agent writes its chat with its first message; side questions
        // asked before it show meanwhile.
        Reading::Missing(_) if view.items.is_empty() => Some(Say::Start),
        Reading::Finding if view.items.is_empty() => Some(Say::Note("Reading the chat…")),
        Reading::Read if view.items.is_empty() => Some(Say::Start),
        _ => None,
    }
}

/// What the list says before the agent's first message.
const START: &str = "Type your message below";
const START_NOTE: &str = "A placeholder until the agent's first message";
const SHOW_SCREEN: &str = "Show screen";

/// The list's message laid out: its lines (wrapped to three at most) and
/// "Show screen" under them, centred in the `list`; a start's at its top,
/// its first line the larger one.
struct Message {
    lines: Vec<(String, Rect)>,
    screen: Option<Rect>,
    start: bool,
}

/// How many lines a message takes at most.
const MESSAGE_LINES: usize = 3;

/// How high the "Earlier messages" row above the items is, with its gap:
/// none when the transcript was read from its start.
fn earlier_h(view: &ChatView) -> i32 {
    match view.earlier {
        Some(_) => card_row() + TURN_GAP,
        None => 0,
    }
}

/// What the "Earlier messages" row says, and its colour.
fn earlier_words(reading: bool) -> (&'static str, Mark) {
    match reading {
        true => ("Reading earlier messages…", Mark::Muted),
        false => ("Earlier messages", Mark::Link),
    }
}

/// How far past each side of a column `w` wide a table too wide for it
/// may reach: to the list's edges, the column being in their middle.
/// The side questions' list takes its room from that.
fn reach(view: &ChatView, w: i32) -> i32 {
    let room = ((view.rect.size.w - 2 * PAD).max(0) - w).max(0) / 2;
    (room - sides_w(view).map_or(0, |sw| sw + 2 * PART_GAP)).max(0)
}

/// What the working row says while the agent works.
const WORKING: &str = "working";

/// The row `row` is down its subagent cards.
fn innermost(row: &Row) -> &Row {
    match row {
        Row::In { row, .. } => innermost(row),
        row => row,
    }
}

/// How far down a list `h` high of `content` is scrolled: `view.top`, no
/// further than its end. A list stuck to its bottom can ask for any more.
fn top_of(view: &ChatView, content: i32, h: i32) -> i32 {
    view.top.max(0.0).min((content - h).max(0) as f64).round() as i32
}

/// What a press on part of an item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Fold,
    Path,
    ShowAll,
    /// A menu's choice: presses its key.
    Key(WaitKey),
    /// A part of the questions' card.
    Card(CardHit),
    /// A plan ask's "Show whole plan".
    Plan,
    /// A plan's "Review": opens it in a file's tab.
    Review,
    /// A code block's "Copy": copies `Laid::codes`' that one.
    Copy(usize),
    /// A link in the words: opens `Laid::links`' that one.
    Link(usize),
}

/// A colour of a card's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Text,
    Muted,
    Added,
    Removed,
    Failed,
    Link,
}

impl Mark {
    fn color(self, p: &Palette) -> Rgb {
        match self {
            Mark::Text => p.text,
            Mark::Muted => p.muted,
            Mark::Added => p.success,
            Mark::Removed | Mark::Failed => p.error,
            Mark::Link => p.accent,
        }
    }
}

/// How a step stands, as its node on the rail says: done steps quiet,
/// failed ones red, running ones blinking (composed, as `Bit::Running`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NodeMark {
    Ok,
    Failed,
    Running,
}

/// What of an item's words is selected: where its lines start among the
/// list's, and the selection's ends (see `pick_ends`).
type Picked = Option<(usize, (TextSpot, TextSpot))>;

/// How thick the rail joining a turn's steps is, as the stage rail's lines.
const RAIL: i32 = 2;

/// A card's head row (see `Laid::head`).
struct Head<'a> {
    x: i32,
    w: i32,
    open: bool,
    name: &'a str,
    bold: bool,
    gist: &'a str,
    tail: Vec<(String, Mark)>,
    running: bool,
    /// The gist is a file's path: a press on it opens the file.
    path: bool,
    /// The gist is a command or a path: in the small monospace face.
    mono: bool,
    /// A step of the agent's turn: a node on its rail in the fold mark's
    /// place (a card, a plan's or an ask's, keeps its fold mark).
    node: bool,
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rectangle::new((x, y).into(), (w.max(0), h.max(0)).into())
}

/// How a tool's result says how it went: ok or failed, and how long it
/// took.
fn outcome(output: &Option<ToolOut>) -> Vec<(String, Mark)> {
    let Some(out) = output else {
        return Vec::new();
    };
    let took = out.ms.and_then(took);
    match (out.failed, took) {
        (true, Some(took)) => vec![(format!("failed · {took}"), Mark::Failed)],
        (true, None) => vec![("failed".to_owned(), Mark::Failed)],
        (false, Some(took)) => vec![(took, Mark::Muted)],
        (false, None) => Vec::new(),
    }
}

/// How long `ms` took, said once it is a second or more: quicker is noise.
fn took(ms: u64) -> Option<String> {
    match ms {
        0..1000 => None,
        1000..60_000 => Some(format!("{:.1} s", ms as f64 / 1000.0)),
        _ => Some(format!("{} min {} s", ms / 60_000, ms % 60_000 / 1000)),
    }
}

/// `gist` shorter for a card's row, in the agent's folder `cwd`.
fn short(gist: &str, cwd: Option<&Path>) -> String {
    rows::short_gist(gist, cwd, crate::home_dir().as_deref())
}

/// `text`'s paragraphs, split at its blank lines.
fn paragraphs(text: &str) -> impl Iterator<Item = &str> {
    text.split("\n\n")
        .map(str::trim_end)
        .filter(|p| !p.trim().is_empty())
}

/// What `unfolded` holds for item `id` once its output shows whole ("Show
/// all"), beside its id for it being unfolded.
pub fn whole_key(id: &str) -> String {
    format!("{id}\u{0}whole")
}

/// How many items `MEMO` holds before it starts over.
const MEMOS: usize = 4096;

#[cfg(test)]
thread_local! {
    /// How many items were laid out, memo or not: for the tests.
    static LAYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether `item` is unfolded, and its output shown whole: what its layout
/// depends on of `unfolded` (an open subagent's own rows are rows of the
/// list).
fn opened(item: &Item, unfolded: &HashSet<String>, out: &mut Vec<bool>) {
    let open = unfolded.contains(item.id());
    out.push(open);
    out.push(unfolded.contains(&whole_key(item.id())));
}

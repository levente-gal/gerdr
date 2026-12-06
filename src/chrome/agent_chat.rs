//! An agent's pane painted as a chat (see `crate::chat`), in the pane's
//! place, under its pane bar (which names it): the items (folded tool cards, edits with their
//! change, the agent's markdown), the waiting panel while it waits on the
//! user (its menu as gerdr's own, else its screen rows, and the keys to
//! answer), and the reply box.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use smithay::{
    backend::renderer::element::memory::MemoryRenderBuffer,
    utils::{Logical, Point, Rectangle},
};

use super::consts::{SIDEBAR_WIDTH, at_text};
use super::doc_layout::{self, DocPiece, width_in};
use super::features::{
    Font, LineText, TextPick, TextSpot, char_at_x, doc_text, inset, picked_ground, small_line,
    text_width_of,
};
use super::glyphs::Face;
use super::repos::{DIFF_BAR, DIFF_INSET, DIFF_TINT};
use super::scrollback::{StyledRow, styled_row};
use super::{
    BUTTON_RADIUS, BUTTON_WIDTH, ButtonStyle, CHECKBOX_GAP, CHECKBOX_SIZE, CHEVRON_WIDTH, Canvas,
    Check, DOT, DOT_SLOT, Dot, FIELD_GAP, FieldSpot, ListBar, POPUP_RADIUS, Painter, Palette,
    ROW_INSET, Rect, Rgb, SHADOW, Standing, Thumb, band, button_width, cards, centred_dot, check,
    chevron_down, chevron_side, field_text, focus_ring, font_size, gutter_track, hint_at,
    hint_spots, hints_height, icon_sdf, mix, phys, physical, rect_px, row_button, small_font_size,
    soft_rows, status_dot, suggestion_row, wrap_field_height,
};
use crate::{
    chat::{
        ChatFocus, DiffSide, Item, Reading, ToolOut, btw,
        commands::Slash,
        live::{AskReply, Choice, PendingAsk, Question, Running},
        menu::Menu,
        questions::CardView,
        rows::{self, Row, Summary},
        screen::Waiting,
        source::NOT_YET,
    },
    panes::herdr::AgentStatus,
    text::markdown::DocBlock,
    ui::text_field::Line,
};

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

/// Where a chat's parts go, in output coordinates, as a frame drew them:
/// input answers from it (ADR 0007).
#[derive(Clone, Debug, PartialEq)]
pub struct ChatLayout {
    /// How high all items are, laid out for the list's width.
    pub content: i32,
    /// The list, from the pane's top.
    pub list: Rect,
    pub waiting: Option<Rect>,
    pub composer: Rect,
    pub send: Rect,
    parts: Rc<Parts>,
    /// The items down the list (`stacked`); none while a message shows.
    items: Rc<Vec<(i32, Rc<Laid>)>>,
    /// How far down the list is scrolled.
    top: i32,
    /// A message in the list's place, and its button showing the screen.
    message: Option<Option<Rect>>,
    /// The first of the items that aren't the transcript's: the running
    /// rows and the working row.
    transcript: usize,
    earlier: bool,
    /// The first command of the `/` menu's rows, while it is open.
    slash_first: Option<usize>,
    hints: Vec<(String, String)>,
    hint_spots: Vec<(usize, Rect)>,
    /// The bar of the user's words, by its item, and the button to the end.
    pinned: Option<(usize, Rect)>,
    bottom: Option<Rect>,
}

impl ChatLayout {
    /// What is at `pos`, if anything.
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<ChatHit> {
        let on = |rect: Rect| rect.to_f64().contains(pos);
        let parts = &*self.parts;
        if let Some(i) = self.hint_at(pos) {
            return Some(ChatHit::Hint(i));
        }
        // The menu lies over the list and the waiting panel.
        if let (Some(first), Some(i)) = (self.slash_first, parts.slash.iter().position(|r| on(*r)))
        {
            return Some(ChatHit::Command(first + parts.slash_skip + i));
        }
        if on(self.send) {
            return Some(ChatHit::Send);
        }
        if self.send_more_at(pos).is_some() {
            return Some(ChatHit::SendMore);
        }
        if on(parts.attach) {
            return Some(ChatHit::Attach);
        }
        if let Some(i) = parts.chips.iter().position(|r| on(*r)) {
            return Some(ChatHit::Attached(i));
        }
        if on(self.composer) {
            return Some(ChatHit::Composer);
        }
        if let Some((i, _)) = self.mode_at(pos) {
            return Some(ChatHit::Mode(i));
        }
        if self.model_at(pos).is_some() {
            return Some(ChatHit::Model);
        }
        if self.effort_at(pos).is_some() {
            return Some(ChatHit::Effort);
        }
        if self.auto_at(pos).is_some() {
            return Some(ChatHit::AutoApprove);
        }
        if self.compact_at(pos).is_some() {
            return Some(ChatHit::Compact);
        }
        if self.sides_at(pos).is_some() {
            return Some(ChatHit::Sides);
        }
        // Elsewhere on the reply's card: its words.
        if on(parts.reply) {
            return Some(ChatHit::Composer);
        }
        if let Some((key, _)) = parts.keys.iter().find(|(_, rect)| on(*rect)) {
            return Some(ChatHit::Key(*key));
        }
        if let Some((hit, _)) = parts.answers.iter().find(|(_, rect)| on(*rect)) {
            return Some(*hit);
        }
        if let Some((at, laid)) = &parts.card
            && let Some((_, spot)) =
                (laid.spots.iter()).find(|(r, _)| on(Rectangle::new(r.loc + *at, r.size)))
        {
            return Some(match spot {
                Spot::Card(hit) => ChatHit::Card(*hit),
                Spot::Plan => ChatHit::AskPlan,
                Spot::Review => ChatHit::AskReview,
                Spot::Copy(k) => ChatHit::CopyCode(None, *k),
                Spot::Link(k) => ChatHit::Link(None, *k),
                _ => ChatHit::AskFold,
            });
        }
        if let Some((at, laid)) = &parts.menu
            && on(*at)
        {
            let pos = pos - at.loc.to_f64();
            return (laid.spots.iter())
                .find(|(rect, _)| rect.to_f64().contains(pos))
                .and_then(|(_, spot)| match spot {
                    Spot::Key(key) => Some(ChatHit::Key(*key)),
                    _ => None,
                });
        }
        // The side questions' list lies in the list's room right of the column.
        if let Some((n, _)) = parts.side_rows.iter().find(|(_, rect)| on(*rect)) {
            return Some(ChatHit::Side(*n));
        }
        if !on(self.list) {
            return None;
        }
        if let Some(screen) = self.message {
            return screen.filter(|b| on(*b)).map(|_| ChatHit::ShowScreen);
        }
        if self.bottom.is_some_and(on) {
            return Some(ChatHit::Bottom);
        }
        if let Some((i, _)) = self.pinned.filter(|(_, bar)| on(*bar)) {
            return Some(ChatHit::Pinned(i));
        }
        if thumb_of(parts, self.content, self.top).is_some_and(|thumb| thumb.takes(pos)) {
            return Some(ChatHit::Scrollbar);
        }
        let y = (pos.y - self.list.loc.y as f64).floor() as i32 + self.top;
        let x = (pos.x - parts.column.0 as f64).floor() as i32;
        if self.earlier && (PART_GAP..PART_GAP + card_row()).contains(&y) {
            return (0..parts.column.1).contains(&x).then_some(ChatHit::Earlier);
        }
        let i = self.items.partition_point(|(t, laid)| t + laid.h <= y);
        // The running rows and the working row at the end aren't the
        // transcript's: nothing to pick or fold there.
        if i >= self.transcript {
            return None;
        }
        let (t, laid) = self.items.get(i).filter(|(t, _)| *t <= y)?;
        let at = Point::from((x, y - t));
        let spot = laid.spots.iter().find(|(rect, _)| rect.contains(at));
        Some(match spot.map(|(_, spot)| *spot) {
            Some(Spot::Fold) => ChatHit::Fold(i),
            Some(Spot::Path) => ChatHit::Path(i),
            Some(Spot::ShowAll) => ChatHit::ShowAll(i),
            Some(Spot::Key(key)) => ChatHit::Key(key),
            Some(Spot::Card(hit)) => ChatHit::Card(hit),
            Some(Spot::Plan) => ChatHit::AskPlan,
            Some(Spot::Review) => ChatHit::ReviewPlan(i),
            Some(Spot::Copy(k)) => ChatHit::CopyCode(Some(i), k),
            Some(Spot::Link(k)) => ChatHit::Link(Some(i), k),
            None => ChatHit::Item(i),
        })
    }

    /// The footer hint (`ChatView::hints`) under `pos`, to press as its key.
    pub fn hint_at(&self, pos: Point<f64, Logical>) -> Option<usize> {
        hint_at(&super::hint_strs(&self.hints), &self.hint_spots, pos)
    }

    /// The line of the list's words at `pos`, and the char in it nearest
    /// the pointer: on the line under it, nearest it across. With `near`,
    /// also off the words or the list: the line nearest, as a drag goes on
    /// past the list's edge.
    pub fn text_at(&self, pos: Point<f64, Logical>, near: bool) -> Option<TextSpot> {
        let (list, column) = (self.parts.list, self.parts.column);
        if self.message.is_some() || (!near && !list.to_f64().contains(pos)) {
            return None;
        }
        let at: Point<i32, Logical> = Point::from((
            (pos.x - f64::from(column.0)).floor() as i32,
            (pos.y - f64::from(list.loc.y)).floor() as i32 + self.top,
        ));
        let lines = text_lines(&self.items);
        let apart = |(r, (text, font, bold, runs, code), _): &(Rect, LineText, bool)| {
            let dy = (r.loc.y - at.y).max(at.y - (r.loc.y + r.size.h - 1)).max(0);
            let end = r.loc.x
                + inset(*code)
                + text_width_of(text, *font, *bold, runs, *code).ceil() as i32;
            let dx = (r.loc.x - at.x).max(at.x - end).max(0);
            (dy, dx)
        };
        let (line, found) = lines.iter().enumerate().min_by_key(|(_, l)| apart(l))?;
        if !near && apart(found) != (0, 0) {
            return None;
        }
        let (r, (text, font, bold, runs, code), _) = found;
        let x = (at.x - r.loc.x - inset(*code)) as f32;
        let ch = char_at_x(text, *font, *bold, runs, *code, x);
        Some(TextSpot { line, ch })
    }

    /// What line `line` of the list's words says (see `text_at`).
    pub fn line_text(&self, line: usize) -> Option<String> {
        text_lines(&self.items)
            .get(line)
            .map(|(_, (text, ..), _)| (*text).to_owned())
    }

    /// The words `pick` selects, as they go on the clipboard: lines side by
    /// side or wrapped joined by a space, others by a new line. `None` with
    /// none, or once the chat changed under it.
    pub fn picked_text(&self, pick: Option<&TextPick>) -> Option<String> {
        let lines = text_lines(&self.items);
        let (from, to) = pick_ends(pick, &lines)?;
        let mut out = String::new();
        for line in from.line..=to.line {
            let (r, (text, ..), joins) = &lines[line];
            let n = text.chars().count();
            let start = if line == from.line { from.ch } else { 0 };
            let end = if line == to.line { to.ch } else { n };
            if line > from.line {
                let beside = lines[line - 1].0.loc.y == r.loc.y;
                out.push(if beside || *joins { ' ' } else { '\n' });
            }
            out.extend(text.chars().skip(start).take(end.saturating_sub(start)));
        }
        (!out.is_empty()).then_some(out)
    }

    /// What "Copy" on code block `k` copies (`ChatHit::CopyCode`): of item
    /// `item`, or of the ask's card with none.
    pub fn code(&self, item: Option<usize>, k: usize) -> Option<String> {
        self.laid_of(item)?.codes.get(k).cloned()
    }

    /// Where link `k` of item `item` goes (`ChatHit::Link`), or of the ask's
    /// card's with none: as the words have it, a path maybe relative.
    pub fn link(&self, item: Option<usize>, k: usize) -> Option<String> {
        self.laid_of(item)?.links.get(k).cloned()
    }

    /// Item `item` laid out, or the ask's card with none.
    fn laid_of(&self, item: Option<usize>) -> Option<&Laid> {
        match item {
            None => self.parts.card.as_ref().map(|(_, laid)| laid),
            Some(i) => self.items.get(i).map(|(_, laid)| &**laid),
        }
    }

    /// The field with the keys, for the pointer and the caret (checklist
    /// O6): the reply box, or the Other field of the questions' card while
    /// the card's keys are on it. Its words are `view`'s.
    pub fn field_spot(&self, view: &ChatView, scale: f64) -> Option<FieldSpot> {
        let (area, line) = match &view.card {
            _ if view.focus == ChatFocus::Composer => (self.composer, view.draft.clone()),
            Some(card) if on_other(view, card) => {
                let (at, laid) = self.parts.card.as_ref()?;
                let (r, _) = (laid.spots.iter()).find(|(_, s)| *s == Spot::Card(CardHit::Other))?;
                (Rectangle::new(r.loc + *at, r.size), card.other.clone())
            }
            _ => return None,
        };
        (area.size.w > 0 && area.size.h > 0).then(|| FieldSpot {
            area,
            text: field_text(area, scale),
            size: font_size(),
            line,
        })
    }

    /// The agent's mode under `pos`, by its place in `ChatView::modes`,
    /// and where its segment is.
    pub fn mode_at(&self, pos: Point<f64, Logical>) -> Option<(usize, Rect)> {
        (self.parts.modes.iter().copied()).find(|(_, rect)| rect.to_f64().contains(pos))
    }

    /// The model's button, if `pos` is on it.
    pub fn model_at(&self, pos: Point<f64, Logical>) -> Option<Rect> {
        self.parts.model.filter(|rect| rect.to_f64().contains(pos))
    }

    /// The effort's button, if `pos` is on it.
    pub fn effort_at(&self, pos: Point<f64, Logical>) -> Option<Rect> {
        self.parts.effort.filter(|rect| rect.to_f64().contains(pos))
    }

    /// Auto-approve's button, if `pos` is on it.
    pub fn auto_at(&self, pos: Point<f64, Logical>) -> Option<Rect> {
        self.parts.auto.filter(|rect| rect.to_f64().contains(pos))
    }

    /// Send's ▾, if `pos` is on it.
    pub fn send_more_at(&self, pos: Point<f64, Logical>) -> Option<Rect> {
        (self.parts.send_more).filter(|rect| rect.to_f64().contains(pos))
    }

    /// Compact, if `pos` is on it.
    pub fn compact_at(&self, pos: Point<f64, Logical>) -> Option<Rect> {
        self.parts
            .compact
            .filter(|rect| rect.to_f64().contains(pos))
    }

    /// "Side questions", if `pos` is on it.
    pub fn sides_at(&self, pos: Point<f64, Logical>) -> Option<Rect> {
        self.parts.sides.filter(|rect| rect.to_f64().contains(pos))
    }

    /// Where the bar of the user's words at the list's top is, while it
    /// shows.
    pub fn pinned(&self) -> Option<Rect> {
        self.pinned.map(|(_, bar)| bar)
    }

    /// Where the button to the list's end is, while it shows.
    pub fn bottom_button(&self) -> Option<Rect> {
        self.bottom
    }

    /// What takes a press, for the debug outlines (ADR 0007): the buttons,
    /// the fields, the list's rows and what in them presses, as far as the
    /// list shows them.
    pub fn controls(&self) -> Vec<Rect> {
        let parts = &*self.parts;
        let at = |at: Point<i32, Logical>, r: &Rect| Rectangle::new(r.loc + at, r.size);
        let mut out: Vec<Rect> = (self.hint_spots.iter())
            .filter(|(i, _)| {
                self.hints
                    .get(*i)
                    .is_some_and(|(keys, _)| !keys.contains(" / "))
            })
            .map(|(_, r)| *r)
            .collect();
        out.extend(parts.slash.iter().copied());
        out.extend([self.send, parts.attach, self.composer, parts.reply]);
        out.extend(parts.chips.iter().copied());
        out.extend(parts.modes.iter().map(|(_, r)| *r));
        out.extend(
            [
                parts.send_more,
                parts.model,
                parts.effort,
                parts.compact,
                parts.sides,
            ]
            .into_iter()
            .flatten(),
        );
        out.extend(parts.keys.iter().map(|(_, r)| *r));
        out.extend(parts.answers.iter().map(|(_, r)| *r));
        if let Some((from, laid)) = &parts.card {
            out.extend(laid.spots.iter().map(|(r, _)| at(*from, r)));
        }
        if let Some((menu, laid)) = &parts.menu {
            let keys = laid
                .spots
                .iter()
                .filter(|(_, spot)| matches!(spot, Spot::Key(_)));
            out.extend(
                keys.map(|(r, _)| at(menu.loc, r))
                    .filter_map(|r| r.intersection(*menu)),
            );
        }
        out.extend(parts.side_rows.iter().map(|(_, r)| *r));
        if let Some(screen) = self.message {
            out.extend(screen);
            return out;
        }
        out.extend([self.bottom, self.pinned()].into_iter().flatten());
        out.extend(thumb_of(parts, self.content, self.top).map(|thumb| thumb.track));
        // The rows and their spots, moved up by the scroll.
        let list = self.list;
        let shown = |r: Rect| r.intersection(list);
        let down = |y: i32| Point::from((parts.column.0, list.loc.y - self.top + y));
        if self.earlier {
            out.extend(shown(rect(
                parts.column.0,
                list.loc.y - self.top + PART_GAP,
                parts.column.1,
                card_row(),
            )));
        }
        for (y, laid) in &self.items[..self.transcript.min(self.items.len())] {
            // A row takes a press across the whole list.
            let row = (list.loc.x, list.loc.y - self.top + y);
            out.extend(shown(Rectangle::new(
                row.into(),
                (list.size.w, laid.h).into(),
            )));
            out.extend(
                laid.spots
                    .iter()
                    .filter_map(|(r, _)| shown(at(down(*y), r))),
            );
        }
        out
    }
}

/// The lines of words and code down the list's `items` (as `stacked` lays
/// them out), as the pointer selects them: each one's place in the list's
/// content, from the column's left, and what it says.
fn text_lines(items: &[(i32, Rc<Laid>)]) -> Vec<(Rect, LineText<'_>, bool)> {
    let mut out = Vec::new();
    for (y, laid) in items {
        for (r, bit) in &laid.bits {
            if let Bit::Doc(piece) = bit
                && let Some(line) = doc_text(piece)
            {
                let joins = matches!(piece, DocPiece::Text { joins: true, .. });
                let r = Rectangle::new(r.loc + Point::from((0, *y)), r.size);
                out.push((r, line, joins));
            }
        }
    }
    out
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

/// Where `view`'s parts go.
pub fn chat_layout(view: &ChatView) -> ChatLayout {
    let parts = parts(view);
    let message = message_layout(view, parts.list).map(|m| m.screen);
    let (items, content) = match message {
        Some(_) => (Vec::new(), 0),
        None => stacked(view, parts.column.1),
    };
    let (pinned, bottom) = match message {
        Some(_) => (None, None),
        None => (
            pinned(view, &parts, &items, content).map(|(i, bar, _)| (i, bar)),
            bottom_button(view, &parts, content),
        ),
    };
    let hint_spots = hint_spots(&chat_hints(view), parts.hints);
    ChatLayout {
        content,
        list: parts.list,
        waiting: parts.waiting,
        composer: parts.composer,
        send: parts.send,
        top: top_of(view, content, parts.list.size.h),
        message,
        transcript: items
            .len()
            .saturating_sub(view.running.len() + usize::from(works(view))),
        earlier: view.earlier.is_some(),
        slash_first: view.slash.as_ref().map(|slash| slash.first),
        hints: view.hints.clone(),
        hint_spots,
        pinned,
        bottom,
        items: Rc::new(items),
        parts: Rc::new(parts),
    }
}
/// The questions' card has the keys, on its Other row: what they type is
/// its words.
fn on_other(view: &ChatView, card: &CardView) -> bool {
    view.focus == ChatFocus::List
        && (view.ask.as_ref())
            .and_then(|ask| ask.questions.get(card.at))
            .is_some_and(|q| card.row == q.options.len())
}

/// The list's scrollbar, while not all of it shows.
#[cfg(test)]
fn chat_thumb(view: &ChatView) -> Option<Thumb> {
    if message(view).is_some() {
        return None;
    }
    let parts = parts(view);
    let (_, content) = stacked(view, parts.column.1);
    thumb_of(&parts, content, top_of(view, content, parts.list.size.h))
}

/// Where item `i` of `view` is down its list's content: its top and height,
/// to scroll it into view.
pub fn chat_item_span(view: &ChatView, i: usize) -> Option<(i32, i32)> {
    let (items, _) = stacked(view, parts(view).column.1);
    items.get(i).map(|(y, laid)| (*y, laid.h))
}

/// How much of the list's top the bar of the user's words would cover
/// with row `i` scrolled up to it: the bar of the last words before the
/// row, else nothing. A row scrolled into sight starts under it.
pub fn chat_pin_room(view: &ChatView, i: usize) -> i32 {
    let parts = parts(view);
    let rows = rows::rows(&view.items, &view.unfolded);
    let said = (rows.iter().take(i).rev()).find_map(|row| match row {
        Row::Item(j) => match &view.items[*j] {
            Item::User { text, .. } => Some(text),
            _ => None,
        },
        _ => None,
    });
    let room = said.map_or(0, |text| lay_pinned(text, parts.column.1).h + PART_GAP);
    // As `pinned`: no bar over half the list.
    if room <= parts.list.size.h / 2 {
        room
    } else {
        0
    }
}

/// The footer's key hints (K3), as the chat's key tables say them.
pub fn chat_hints(view: &ChatView) -> Vec<(&str, &str)> {
    super::hint_strs(&view.hints)
}

/// Where the dots of what works in `view` blink (output coordinates): its
/// running tools' in view, while its agent works. The pane bar's mark
/// blinks for the agent.
pub fn chat_blinkers(view: &ChatView) -> Vec<Rect> {
    if !works(view) {
        return Vec::new();
    }
    let parts = parts(view);
    let nodes = in_sight(view, &parts, &Bit::Node(NodeMark::Running));
    (in_sight(view, &parts, &Bit::Running).into_iter())
        .chain(nodes)
        .map(centred_dot)
        .filter(|dot| parts.list.contains_rect(*dot))
        .collect()
}

/// Where the spinner of the working row turns (output coordinates), while
/// its agent works and the row is in view.
pub fn chat_spinners(view: &ChatView) -> Vec<Rect> {
    if !works(view) {
        return Vec::new();
    }
    let parts = parts(view);
    let side = super::features::RUN_SPIN;
    (in_sight(view, &parts, &Bit::Spinner).into_iter())
        .map(|slot| {
            let at = slot.loc + Point::from(((slot.size.w - side) / 2, (slot.size.h - side) / 2));
            Rectangle::new(at, (side, side).into())
        })
        .filter(|spin| parts.list.contains_rect(*spin))
        .collect()
}

/// The clocks telling how long its agent has worked this turn at `now`
/// (Unix ms), with where they go (output coordinates) and their font size:
/// the working row's while it is in view (the pane bar has its own).
pub fn chat_clocks(view: &ChatView, now: u64) -> Vec<(String, Rect, f32)> {
    let Some(since) = view.since.filter(|_| works(view)) else {
        return Vec::new();
    };
    let text = crate::sys::clock::took(std::time::Duration::from_millis(now.saturating_sub(since)));
    let parts = parts(view);
    let fit = |slot: Rect, size: f32| {
        let w = (width_in(&text, Face::Ui, size).ceil() as i32).min(slot.size.w);
        (
            text.clone(),
            Rectangle::new(slot.loc, (w, slot.size.h).into()),
            size,
        )
    };
    (in_sight(view, &parts, &Bit::Clock).into_iter())
        .filter(|slot| parts.list.contains_rect(*slot))
        .map(|slot| fit(slot, font_size()))
        .collect()
}

/// Where the rows in sight of `view`'s list hold `bit` (output
/// coordinates); none while the list shows a message instead.
fn in_sight(view: &ChatView, parts: &Parts, bit: &Bit) -> Vec<Rect> {
    if message(view).is_some() {
        return Vec::new();
    }
    let list = parts.list;
    let (items, content) = stacked(view, parts.column.1);
    let top = top_of(view, content, list.size.h);
    let mut found = Vec::new();
    for (y, laid) in &items[in_view(&items, top, list.size.h)] {
        let at = Point::from((parts.column.0, list.loc.y + y - top));
        found.extend(
            (laid.bits.iter())
                .filter(|(_, b)| b == bit)
                .map(|(rect, _)| Rectangle::new(rect.loc + at, rect.size)),
        );
    }
    found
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
const WAIT_KEYS: [WaitKey; 7] = [
    WaitKey::Esc,
    WaitKey::Digit(1),
    WaitKey::Digit(2),
    WaitKey::Digit(3),
    WaitKey::Up,
    WaitKey::Down,
    WaitKey::Enter,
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

/// `widths` of the ask's buttons (`ask_buttons`) that fit in `room`; where
/// an ask's choices don't all fit, those that do, then "›" listing them
/// all, then Show screen (the last).
fn ask_fitting(widths: Vec<(ChatHit, i32)>, room: i32, choices: bool) -> Vec<(ChatHit, i32)> {
    let fit = fitting(widths.clone(), room);
    if !choices || fit.len() == widths.len() {
        return fit;
    }
    let Some((&last, firsts)) = widths.split_last() else {
        return fit;
    };
    let more = (ChatHit::AskMore, button_width(ASK_MORE));
    let room = room - last.1 - more.1 - PART_GAP;
    let mut fit = fitting(firsts.iter().copied(), room);
    fit.extend([more, last]);
    fit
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
        WaitKey::Digit(d) | WaitKey::Row(d) => d.to_string(),
    }
}

/// All of a chat's parts, in output coordinates.
#[derive(Debug, PartialEq)]
struct Parts {
    list: Rect,
    /// Where the items go across the list: from x, so wide.
    column: (i32, i32),
    /// Where the list's scrollbar goes: at the pane's right edge.
    bar_x: i32,
    waiting: Option<Rect>,
    /// The agent's menu in the waiting panel, laid out from where it goes.
    menu: Option<(Rect, Rc<Laid>)>,
    /// The screen rows in the waiting panel when it shows no menu, and
    /// its key buttons.
    rows: Rect,
    keys: Vec<(WaitKey, Rect)>,
    /// The ask's card in the waiting panel's place: where its body is laid
    /// from, and its body; and its buttons.
    card: Option<(Point<i32, Logical>, Laid)>,
    answers: Vec<(ChatHit, Rect)>,
    /// The reply box's card: the files attached, the words, and its row of
    /// buttons, in one frame.
    reply: Rect,
    /// Where the words go in it.
    composer: Rect,
    /// Send, at the right end of the card's row, and its ▾ right of it.
    send: Rect,
    send_more: Option<Rect>,
    /// The Attach button, after the model's and the effort's.
    attach: Rect,
    /// The chips of the files attached, in rows over the words.
    chips: Vec<Rect>,
    hints: Rect,
    /// The `/` menu's rows, hanging over the reply box, and how many of
    /// its first rows don't fit above them (the picked one always shows).
    slash: Vec<Rect>,
    slash_skip: usize,
    /// The agent's modes at the left of the card's row: their track, and
    /// each one that fits, by its place in `ChatView::modes`.
    mode_track: Option<Rect>,
    modes: Vec<(usize, Rect)>,
    /// The model's button right of the modes, the effort's right of it.
    model: Option<Rect>,
    effort: Option<Rect>,
    /// Auto-approve's button, right of the effort's.
    auto: Option<Rect>,
    /// Compact, left of Send, and how full the context is, left of it.
    compact: Option<Rect>,
    context: Option<Rect>,
    /// "Side questions", left of Compact, while their list has no room.
    sides: Option<Rect>,
    /// Their list right of the column: its title, and its rows, the
    /// latest first, by their place in `ChatView::sides`.
    side_title: Option<Rect>,
    side_rows: Vec<(usize, Rect)>,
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

/// How wide the chip of a file attached is, saying `label` then `CHIP_X`.
fn chip_width(label: &str) -> i32 {
    key_width(&format!("{label}  {CHIP_X}"))
}

/// How wide a key button labelled `label` is.
fn key_width(label: &str) -> i32 {
    (width_in(label, Face::Ui, font_size()).ceil() as i32 + 2 * KEY_PAD).max(BUTTON_WIDTH)
}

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

/// From the bottom up: the hints, the agent's modes, the reply box with
/// Send at its right, the waiting panel while the agent waits (as many screen rows as leave
/// the list three card rows), and the list from the top.
fn parts(view: &ChatView) -> Parts {
    let r = view.rect;
    let right = match view.zoomed {
        true => PAD.max(super::pane_bar::UNZOOM_BUTTON + super::pane_bar::UNZOOM_MARGIN + PAD / 2),
        false => PAD,
    };
    // In the middle, unless that reaches the unzoom button.
    let w = (r.size.w - PAD - right).clamp(0, CHAT_MAX_W);
    // Where the column may reach, the scrollbar's place right of it.
    let edge = r.loc.x + r.size.w - right;
    let x = (r.loc.x + (r.size.w - w) / 2).min(edge - w);
    let bottom = r.loc.y + r.size.h;
    let hints = Rectangle::new(
        (r.loc.x, bottom - hints_height()).into(),
        (r.size.w, hints_height()).into(),
    );
    // The reply box's card, from the bottom up: its row of buttons, the
    // words over it, the files' chips over them.
    let inset = PART_GAP / 2;
    let reply_bottom = hints.loc.y - PART_GAP;
    let y = reply_bottom - inset - row_button();
    let (left, right) = (x + inset, x + w - inset);
    // Send says what it does; its ▾ lists the other way, for an agent that
    // compacts, but while a reply waits for the compact.
    let more_w = (view.compact && !view.held).then(row_button);
    let more_x = right - more_w.map_or(0, |mw| mw + SEND_SPLIT);
    let send_w = button_width(send_label(view));
    let send = rect(more_x - send_w, y, send_w, row_button());
    let send_more = more_w.map(|mw| rect(right - mw, y, mw, row_button()));
    let attach_w = key_width(ATTACH);
    // What fits besides Send and Attach, in the order it goes when the card
    // is narrow: the context first, then the modes from the last, the side
    // questions, Compact, the effort and the model.
    let mut room = send.loc.x - FIELD_GAP - left - attach_w;
    let take = |room: &mut i32, want: i32| {
        let fits = want + FIELD_GAP <= *room;
        if fits {
            *room -= want + FIELD_GAP;
        }
        fits
    };
    let model_w = (view.model.as_ref()).map(|label| key_width(label).min(w / 2));
    let model_w = model_w.filter(|mw| take(&mut room, *mw));
    // Auto-approve before the effort: whether tools run unasked matters
    // more.
    let auto_w = (view.auto_approve.as_deref()).map(|state| key_width(&auto_label(state)));
    let auto_w = auto_w.filter(|aw| take(&mut room, *aw));
    let effort_w = (view.effort.as_ref()).map(|label| key_width(label).min(w / 4));
    let effort_w = effort_w.filter(|ew| take(&mut room, *ew));
    let compact_w = (view.compact.then(|| key_width(COMPACT))).filter(|cw| take(&mut room, *cw));
    let sides_button = !view.sides.is_empty() && sides_w(view).is_none();
    let sides_bw = (sides_button.then(|| key_width(SIDES))).filter(|sw| take(&mut room, *sw));
    let context_width = |said: &String| width_in(said, Face::Ui, small_font_size()).ceil() as i32;
    // Past the limit, or with a reply held, the context's words matter
    // more than the modes: they go before them.
    let urgent = view.held || view.context_over;
    let early = (view.context.as_ref())
        .filter(|_| urgent)
        .map(context_width)
        .filter(|cw| take(&mut room, *cw));
    let mut shown_modes = Vec::new();
    if !view.modes.is_empty() {
        let mut track = 2 * MODE_INSET;
        for (i, mode) in view.modes.iter().enumerate() {
            let sw = width_in(mode, Face::Ui, small_font_size()).ceil() as i32 + 2 * KEY_PAD;
            if track + sw + FIELD_GAP > room {
                break;
            }
            track += sw;
            shown_modes.push((i, sw));
        }
        if !shown_modes.is_empty() {
            room -= track + FIELD_GAP;
        }
    }
    let context_w = early.or_else(|| {
        (view.context.as_ref())
            .filter(|_| !urgent)
            .map(context_width)
            .filter(|cw| take(&mut room, *cw))
    });
    // Left to right: the modes, the model, the effort, Attach.
    let (mut mode_track, mut modes, mut lx) = (None, Vec::new(), left);
    if !shown_modes.is_empty() {
        let mut sx = lx + MODE_INSET;
        for (i, sw) in shown_modes {
            modes.push((
                i,
                rect(sx, y + MODE_INSET, sw, row_button() - 2 * MODE_INSET),
            ));
            sx += sw;
        }
        mode_track = Some(rect(lx, y, sx + MODE_INSET - lx, row_button()));
        lx = sx + MODE_INSET + FIELD_GAP;
    }
    let mut place = |bw: i32| {
        let at = rect(lx, y, bw, row_button());
        lx += bw + FIELD_GAP;
        at
    };
    let model = model_w.map(&mut place);
    let effort = effort_w.map(&mut place);
    let auto = auto_w.map(&mut place);
    let attach = place(attach_w);
    // Right to left from Send: Compact, the side questions, then how full
    // the context is.
    let mut rx = send.loc.x - FIELD_GAP;
    let mut leftwards = |bw: i32| {
        rx -= bw;
        let at = rect(rx, y, bw, row_button());
        rx -= FIELD_GAP;
        at
    };
    let compact = compact_w.map(&mut leftwards);
    let sides = sides_bw.map(&mut leftwards);
    let context = context_w.map(|cw| rect(rx - cw, y, cw, row_button()));
    let field_h = wrap_field_height(&view.draft, w);
    let composer = rect(x, y - field_h, w, field_h);
    // The chips, left to right in rows over the words, a long name cut
    // short.
    let mut chips = Vec::new();
    let (mut cx, mut row) = (left, 0);
    for label in &view.attached {
        let cw = chip_width(label).min(right - left);
        if cx > left && cx + cw > right {
            (cx, row) = (left, row + 1);
        }
        chips.push((cx, row, cw));
        cx += cw + inset;
    }
    let rows_h = |n: i32| n * (row_button() + inset);
    let chips_top = composer.loc.y - chips.last().map_or(0, |(_, row, _)| rows_h(row + 1));
    let chips = (chips.into_iter())
        .map(|(cx, row, cw)| rect(cx, chips_top + rows_h(row), cw, row_button()))
        .collect();
    let box_top = match chips_top < composer.loc.y {
        true => chips_top - inset,
        false => composer.loc.y,
    };
    let reply = rect(x, box_top, w, reply_bottom - box_top);
    let list_top = r.loc.y;
    let mut end = box_top - PART_GAP;
    let (mut waiting, mut menu, mut rows, mut keys) = (None, None, Rect::default(), Vec::new());
    let (mut card, mut answers) = (None, Vec::new());
    let frame = 3 * PART_GAP + row_button();
    let inner = (w - 2 * PART_GAP).max(0);
    // A list over the ask (its choices, "›") shows in its place.
    if let Some(ask) = view.ask.as_ref().filter(|_| view.picker.is_none()) {
        // As many lines of what it would run as leave the list three card
        // rows; the options' descriptions go when they don't fit.
        let mut laid = match &view.card {
            Some(card) => lay_question(view, &ask.questions, card, inner, true),
            None => lay_ask(view, ask, inner, 0),
        };
        let room = (end - list_top - 3 * card_row() - frame).max(0);
        if let Some(card) = view.card.as_ref().filter(|_| laid.h > room) {
            laid = lay_question(view, &ask.questions, card, inner, false);
        } else if view.card.is_none() && ask_open(ask, &view.unfolded) {
            let room = (end - list_top - 3 * card_row() - frame - laid.h - PART_GAP).max(0);
            let lines = (room / small_line()) as usize;
            laid = lay_ask(view, ask, inner, lines.min(ASK_LINES));
        }
        let h = frame + laid.h;
        let panel = Rectangle::new((x, end - h).into(), (w, h).into());
        let at = Point::from((x + PART_GAP, panel.loc.y + PART_GAP));
        let by = at.y + laid.h + PART_GAP;
        let widths = (ask_buttons(view).into_iter())
            .map(|(hit, label)| (hit, button_width(&label)))
            .collect();
        let choices = view.card.is_none() && !ask.choices.is_empty();
        // The answer to give at the right end, as every bar's primary; the
        // others left of it.
        let mut bx = at.x + inner;
        for (hit, bw) in ask_fitting(widths, inner, choices) {
            bx -= bw;
            answers.push((hit, rect(bx, by, bw, row_button())));
            bx -= PART_GAP / 2;
        }
        card = Some((at, laid));
        waiting = Some(panel);
        end = panel.loc.y - PART_GAP;
    } else if view.waiting.is_some() || view.picker.is_some() {
        // The list keeps three card rows, but not before the panel has
        // three rows of its own: what the agent asks matters more.
        let full = (end - list_top - frame - PART_GAP).max(0);
        let room = (full - 3 * card_row()).max(full.min(3 * styled_row()));
        let laid = match (&view.picker, &view.waiting) {
            (Some(m), _) => picker_laid(m, inner, room),
            (None, Some(waiting)) => {
                (waiting.menu.as_ref()).and_then(|m| menu_laid(m, inner, room))
            }
            (None, None) => None,
        };
        let screen = (view.waiting.as_deref()).map_or(&[][..], |w| w.rows.as_slice());
        let (body, shown_keys) = match &laid {
            Some((laid, tabs)) => {
                let keys = MENU_KEYS.iter().copied();
                let keys: Vec<WaitKey> = match tabs {
                    true => keys.collect(),
                    false => keys
                        .filter(|k| !matches!(k, WaitKey::Left | WaitKey::Right))
                        .collect(),
                };
                (laid.h, keys)
            }
            None => {
                let n = (screen_rows(screen).len() as i32).min(room / styled_row());
                (n * styled_row(), WAIT_KEYS.to_vec())
            }
        };
        let h = frame + body;
        let panel = Rectangle::new((x, end - h).into(), (w, h).into());
        let at = Rectangle::new(
            (x + PART_GAP, panel.loc.y + PART_GAP).into(),
            (inner, body).into(),
        );
        match laid {
            Some((laid, _)) => menu = Some((at, laid)),
            None => rows = at,
        }
        // The keys at the right end, Enter last.
        let fit = fitting(
            shown_keys
                .into_iter()
                .map(|k| (k, key_width(&key_label(k)))),
            inner,
        );
        let used: i32 = fit.iter().map(|(_, kw)| kw + PART_GAP / 2).sum::<i32>() - PART_GAP / 2;
        let (mut kx, ky) = (
            x + PART_GAP + inner - used.max(0),
            at.loc.y + body + PART_GAP,
        );
        for (key, kw) in fit {
            keys.push((
                key,
                Rectangle::new((kx, ky).into(), (kw, row_button()).into()),
            ));
            kx += kw + PART_GAP / 2;
        }
        waiting = Some(panel);
        end = panel.loc.y - PART_GAP;
    }
    let list = Rectangle::new(
        (r.loc.x, list_top).into(),
        (r.size.w, (end - list_top).max(0)).into(),
    );
    // As many rows as fit between the top and the reply box.
    let n = view.slash.as_ref().map_or(0, |s| s.rows.len()) as i32;
    let n = n.min((box_top - PART_GAP / 2 - list_top - 2 * SLASH_BORDER) / suggestion_row());
    let n = n.max(0);
    let slash_skip = view
        .slash
        .as_ref()
        .map_or(0, |s| (s.picked + 1).saturating_sub(n as usize));
    let slash = (0..n)
        .map(|i| {
            let y = box_top - PART_GAP / 2 - SLASH_BORDER - (n - i) * suggestion_row();
            rect(x, y, w, suggestion_row())
        })
        .collect();
    // The side questions right of the column, under their title, the latest
    // first: as many as fit the list's height.
    let (mut side_title, mut side_rows) = (None, Vec::new());
    if let Some(sw) = sides_w(view) {
        // At the right edge, by the scrollbar: a table too wide for the
        // column reaches out up to it (`reach`).
        let (sx, row) = (edge - PART_GAP - sw, suggestion_row());
        let fit = ((list.size.h - 2 * PART_GAP) / row - 1).max(0) as usize;
        side_title = Some(rect(sx, list_top + PART_GAP, sw, row));
        side_rows = (0..view.sides.len())
            .rev()
            .take(fit)
            .enumerate()
            .map(|(k, n)| {
                (
                    n,
                    rect(sx, list_top + PART_GAP + (k as i32 + 1) * row, sw, row),
                )
            })
            .collect();
    }
    Parts {
        reply,
        list,
        column: (x, w),
        bar_x: edge + 2,
        waiting,
        menu,
        rows,
        keys,
        card,
        answers,
        composer,
        send,
        send_more,
        attach,
        chips,
        hints,
        slash,
        slash_skip,
        mode_track,
        modes,
        model,
        effort,
        auto,
        compact,
        context,
        sides,
        side_title,
        side_rows,
    }
}

/// The menu `m` at the bottom of the waiting panel's screen laid out `w`
/// wide, if it fits `room` high (without what its choices say more, if
/// need be), and whether it has tabs; else the panel shows the screen
/// rows. Laid out once while it stays.
fn menu_laid(m: &Arc<Menu>, w: i32, room: i32) -> Option<(Rc<Laid>, bool)> {
    type Kept = (Arc<Menu>, i32, i32, Option<(Rc<Laid>, bool)>);
    thread_local! {
        static MENU: RefCell<(u32, Option<Kept>)> = const { RefCell::new((0, None)) };
    }
    let kept = MENU.with_borrow_mut(|memo| {
        (super::sized(memo).as_ref())
            .filter(|(menu, mw, mr, _)| Arc::ptr_eq(menu, m) && *mw == w && *mr == room)
            .map(|(.., laid)| laid.clone())
    });
    if let Some(laid) = kept {
        return laid;
    }
    let fits = |laid: &Laid| laid.h <= room;
    let laid = Some(lay_menu(m, w, true))
        .filter(fits)
        .or_else(|| Some(lay_menu(m, w, false)).filter(fits))
        .map(|laid| (Rc::new(laid), !m.tabs.is_empty()));
    MENU.with_borrow_mut(|memo| *super::sized(memo) = Some((m.clone(), w, room, laid.clone())));
    laid
}

/// The agent's model menu `m` laid out for `w` (as `menu_laid`), in
/// `room`: what its rows say more goes first, then the rows farthest from
/// its arrow's, so that one always shows.
fn picker_laid(m: &Arc<Menu>, w: i32, room: i32) -> Option<(Rc<Laid>, bool)> {
    type Kept = (Arc<Menu>, i32, i32, Option<(Rc<Laid>, bool)>);
    thread_local! {
        static PICKER: RefCell<(u32, Option<Kept>)> = const { RefCell::new((0, None)) };
    }
    let kept = PICKER.with_borrow_mut(|memo| {
        (super::sized(memo).as_ref())
            .filter(|(menu, mw, mr, _)| Arc::ptr_eq(menu, m) && *mw == w && *mr == room)
            .map(|(.., laid)| laid.clone())
    });
    if let Some(laid) = kept {
        return laid;
    }
    let fits = |laid: &Laid| laid.h <= room;
    let mut shown = Menu::clone(m);
    let mut laid = Some(lay_menu(&shown, w, true)).filter(fits);
    while laid.is_none() {
        laid = Some(lay_menu(&shown, w, false)).filter(fits);
        if laid.is_some() || shown.choices.len() <= 1 {
            break;
        }
        let at = shown.choices.iter().position(|c| c.picked).unwrap_or(0);
        match at * 2 < shown.choices.len() {
            true => shown.choices.pop(),
            false => Some(shown.choices.remove(0)),
        };
    }
    let laid = laid.map(|laid| (Rc::new(laid), m.sideways));
    PICKER.with_borrow_mut(|memo| *super::sized(memo) = Some((m.clone(), w, room, laid.clone())));
    laid
}

/// A menu laid out from `(0, 0)` for `w`: its questions' tabs, what it
/// asks, and its choices, each a press on its key, with what they say
/// more when `more`. An agent's model menu's choices have no numbers.
fn lay_menu(m: &Menu, w: i32, more: bool) -> Laid {
    let mut l = Laid::default();
    let size = Font::Body.size();
    let mut y = 0;
    if !m.tabs.is_empty() {
        let tabs = m.tabs.iter().map(|t| (t.label.as_str(), t.done, t.current));
        lay_tabs(&mut l, tabs, w);
        y = l.h + PART_GAP;
    }
    for (text, bold) in &m.ask {
        let block = match bold {
            true => DocBlock::Heading {
                level: 3,
                text: text.as_str().into(),
            },
            false => DocBlock::Para(text.as_str().into()),
        };
        let (pieces, h) = doc_layout::stack_of(&[block], w);
        l.doc(pieces, (0, y));
        y += h + PART_GAP / 2;
    }
    y += PART_GAP / 2;
    // An agent's model menu has no numbers to make room for.
    let num_w = if m.arrows { 0 } else { CHOICE_NUM };
    let tw = (w - num_w).max(1);
    for choice in &m.choices {
        let top = y;
        // A check box's choice: the box, then its label.
        let (box_w, tw) = match choice.checked {
            Some(_) => (
                CHECKBOX_SIZE + CHECKBOX_GAP,
                tw - CHECKBOX_SIZE - CHECKBOX_GAP,
            ),
            None => (0, tw),
        };
        let num = format!("{}.", choice.n);
        let num = Bit::Label {
            text: num,
            face: Face::Ui,
            size,
            mark: Mark::Muted,
            centred: false,
        };
        let face = if choice.picked { Face::Bold } else { Face::Ui };
        let label = Bit::Label {
            text: choice.label.clone(),
            face,
            size,
            mark: Mark::Text,
            centred: false,
        };
        let label_x = ROW_INSET + num_w + box_w;
        let mut bits = Vec::new();
        if !m.arrows {
            bits.push((rect(ROW_INSET, y, CHOICE_NUM, card_row()), num));
        }
        bits.push((rect(label_x, y, tw - ROW_INSET, card_row()), label));
        if let Some(on) = choice.checked {
            let at = rect(ROW_INSET + num_w, y, CHECKBOX_SIZE, card_row());
            bits.push((at, Bit::Checkbox(on)));
        }
        y += card_row();
        if more && !choice.detail.is_empty() {
            let note = DocBlock::Note(choice.detail.clone());
            let (pieces, h) = doc_layout::stack_of(&[note], tw - 2 * ROW_INSET);
            let at = Point::from((label_x, y));
            bits.extend(
                (pieces.into_iter())
                    .map(|(r, piece)| (Rectangle::new(r.loc + at, r.size), Bit::Doc(piece))),
            );
            y += h + PART_GAP / 2;
        }
        let ground = rect(0, top, w, y - top);
        if choice.picked {
            l.put(ground, Bit::Picked);
        }
        for (r, bit) in bits {
            l.put(r, bit);
        }
        if m.arrows {
            l.spots.push((ground, Spot::Key(WaitKey::Row(choice.n))));
        } else if (1..=9).contains(&choice.n) {
            l.spots.push((ground, Spot::Key(WaitKey::Digit(choice.n))));
        }
        y += STEP_GAP / 2;
    }
    l.h = l.h.max(y - STEP_GAP / 2);
    l
}

/// Tab chips `tabs` (label, answered, current) in a row at the top of `l`,
/// `w` wide, as many as fit: the current one on its own ground and bold,
/// an answered one checked. Where each chip went.
fn lay_tabs<'a>(
    l: &mut Laid,
    tabs: impl Iterator<Item = (&'a str, bool, bool)>,
    w: i32,
) -> Vec<Rect> {
    let size = Font::Body.size();
    let mut chips = Vec::new();
    let mut x = 0;
    for (text, done, current) in tabs {
        let face = if current { Face::Bold } else { Face::Ui };
        let mark_w = if done { TAB_CHECK + PART_GAP / 2 } else { 0 };
        let text_w = width_in(text, face, size).ceil() as i32;
        let tw = mark_w + text_w + 2 * BUBBLE_PAD;
        if x + tw > w {
            break;
        }
        let chip = rect(x, 0, tw, card_row());
        if current {
            l.put(chip, Bit::Picked);
        }
        if done {
            let y = (card_row() - TAB_CHECK) / 2;
            l.put(rect(x + BUBBLE_PAD, y, TAB_CHECK, TAB_CHECK), Bit::Check);
        }
        let mark = if current { Mark::Text } else { Mark::Muted };
        let bit = Bit::Label {
            text: text.to_owned(),
            face,
            size,
            mark,
            centred: false,
        };
        l.put(rect(x + BUBBLE_PAD + mark_w, 0, text_w, card_row()), bit);
        chips.push(chip);
        x += tw + PART_GAP / 2;
    }
    chips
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

/// The card of the questions `qs` laid out from `(0, 0)` for `w` wide, as
/// `card` has them, one at a time: their tabs (with more than one), the
/// question shown, a row per option (a radio, or a check box where several
/// may be picked, the label and, when `more`, its description), and last
/// Other, a field for the user's own words. The row with the keys is lit
/// while the card has them.
fn lay_question(view: &ChatView, qs: &[Question], card: &CardView, w: i32, more: bool) -> Laid {
    let mut l = Laid::default();
    let Some(q) = qs.get(card.at) else {
        return l;
    };
    let mut y = 0;
    if qs.len() > 1 {
        let names: Vec<String> = qs.iter().map(tab_name).collect();
        let tabs = (names.iter().enumerate())
            .map(|(i, name)| (name.as_str(), card.answered[i], i == card.at));
        for (i, chip) in lay_tabs(&mut l, tabs, w).into_iter().enumerate() {
            l.spots.push((chip, Spot::Card(CardHit::Tab(i))));
        }
        y = l.h + PART_GAP;
    }
    let block = DocBlock::Heading {
        level: 3,
        text: q.question.as_str().into(),
    };
    let (pieces, h) = doc_layout::stack_of(&[block], w);
    l.doc(pieces, (0, y));
    y += h + PART_GAP;
    let keys = view.focused && view.focus == ChatFocus::List;
    let mark = |on: bool| match q.multi {
        true => Bit::Checkbox(on),
        false => Bit::Radio(on),
    };
    let tx = ROW_INSET + CHECKBOX_SIZE + CHECKBOX_GAP;
    let tw = (w - tx - ROW_INSET).max(1);
    let other = q.options.len();
    for i in 0..=other {
        let option = q.options.get(i);
        let top = y;
        let row_h = match i == other {
            true => wrap_field_height(&card.other, tw).max(card_row()),
            false => card_row(),
        };
        // By the first line of Other's words, as they wrap.
        let mark_h = row_h.min(wrap_field_height(&Line::default(), tw).max(card_row()));
        let mut bits = vec![(
            rect(ROW_INSET, y, CHECKBOX_SIZE, mark_h),
            mark(card.picked.contains(&i)),
        )];
        match option {
            Some(option) => {
                // Bold at the page's size: its description under it is a
                // page note.
                let text = Bit::Label {
                    text: option.label.clone(),
                    face: Face::Bold,
                    size: Font::Body.size(),
                    mark: Mark::Text,
                    centred: false,
                };
                bits.push((rect(tx, y, tw, row_h), text));
            }
            None => {
                let field = rect(tx, y, tw, row_h);
                let focused = keys && card.row == other;
                bits.push((field, Bit::Field(card.other.clone(), focused)));
                l.spots.push((field, Spot::Card(CardHit::Other)));
            }
        }
        let described = option.filter(|o| more && !o.description.is_empty());
        // A description sits up against its label, in the row's slack below it.
        y += row_h - if described.is_some() { NOTE_PULL } else { 0 };
        if let Some(option) = described {
            let note = DocBlock::Note(option.description.clone());
            let (pieces, h) = doc_layout::stack_of(&[note], tw);
            let at = Point::from((tx, y));
            bits.extend(
                (pieces.into_iter())
                    .map(|(r, piece)| (Rectangle::new(r.loc + at, r.size), Bit::Doc(piece))),
            );
            y += h + PART_GAP / 2;
        }
        let ground = rect(0, top, w, y - top);
        if keys && card.row == i {
            l.put(ground, Bit::Picked);
        }
        for (r, bit) in bits {
            l.put(r, bit);
        }
        // Other's field takes its own presses (put first, found first).
        l.spots.push((ground, Spot::Card(CardHit::Row(i))));
        y += STEP_GAP / 2;
    }
    l.h = l.h.max(y - STEP_GAP / 2);
    l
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

fn message_layout(view: &ChatView, list: Rect) -> Option<Message> {
    let say = message(view)?;
    let room = (list.size.w - 2 * PAD).max(1);
    let row = |y: i32, h: i32| Rectangle::new((list.loc.x + PAD, y).into(), (room, h).into());
    let centred = |y: i32, w: i32, h: i32| {
        Rectangle::new(
            (list.loc.x + (list.size.w - w) / 2, y).into(),
            (w, h).into(),
        )
    };
    let wrapped = |text: &str, mut y: i32, lines: &mut Vec<(String, Rect)>| {
        let rows = soft_rows(text, room as f32);
        let n = rows.len().min(MESSAGE_LINES);
        for (i, at) in rows.iter().take(n).enumerate() {
            // The last line shown takes the rest, cut short as it is painted.
            let end = if i + 1 == n { text.len() } else { at.end };
            lines.push((text[at.start..end].trim().to_owned(), row(y, small_line())));
            y += small_line();
        }
        y
    };
    let mut lines = Vec::new();
    let (text, screen) = match say {
        Say::Start => {
            let top = list.loc.y + 2 * PART_GAP;
            lines.push((START.to_owned(), row(top, small_line())));
            let y = wrapped(START_NOTE, top + small_line(), &mut lines);
            let w = button_width(SHOW_SCREEN);
            let link = centred(y + PART_GAP, w, row_button());
            return Some(Message {
                lines,
                screen: Some(link),
                start: true,
            });
        }
        Say::Note(text) => (text, false),
        Say::Problem(text) => (text, true),
    };
    let n = soft_rows(text, room as f32).len().min(MESSAGE_LINES);
    let button = if screen {
        PART_GAP * 2 + row_button()
    } else {
        0
    };
    let y = list.loc.y + (list.size.h - n as i32 * small_line() - button) / 2;
    let y = wrapped(text, y, &mut lines);
    let screen = screen.then(|| centred(y + PART_GAP * 2, button_width(SHOW_SCREEN), row_button()));
    Some(Message {
        lines,
        screen,
        start: false,
    })
}

/// The items laid out for a column `w` wide: each one's top in the list
/// and its layout, and how high they all are with the room above and
/// below them.
fn stacked(view: &ChatView, w: i32) -> (Vec<(i32, Rc<Laid>)>, i32) {
    let rows = rows::rows(&view.items, &view.unfolded);
    let mut y = PART_GAP + earlier_h(view);
    let mut laid_rows = Vec::with_capacity(rows.len() + view.running.len());
    let mut was = None;
    let said = (rows.iter()).map(|row| {
        let yours = matches!(row, Row::Item(i) if matches!(view.items[*i], Item::User { .. }));
        (yours, laid_row(view, row, w))
    });
    let running = (view.running.iter()).map(|r| (false, running_row(view, r, w)));
    let working = works(view).then(|| (false, working_row()));
    for (yours, laid) in said.chain(running).chain(working) {
        if let Some(was) = was {
            y += if was == yours { STEP_GAP } else { TURN_GAP };
        }
        laid_rows.push((y, laid.clone()));
        y += laid.h;
        was = Some(yours);
    }
    let content = if laid_rows.is_empty() {
        0
    } else {
        y + PART_GAP
    };
    (laid_rows, content)
}

/// Where a row's node is: its left, and its middle down the row's head.
/// The working row's spinner stands as one.
fn node_of(laid: &Laid) -> Option<(i32, i32)> {
    (laid.bits.iter())
        .find(|(_, bit)| matches!(bit, Bit::Node(_) | Bit::Spinner))
        .map(|(r, _)| (r.loc.x, r.loc.y + r.size.h / 2))
}

/// The lines of the turns' rails down `items` (each row's top in the list
/// and its layout), in the column's coordinates: from each step's node
/// past the rows nested deeper than it (its body, its steps, a subagent's
/// rows) to the next step's node at its depth; or, with no step there,
/// to the end of what it passed. Words at its depth end it.
fn rails(items: &[(i32, Rc<Laid>)]) -> Vec<Rect> {
    let left = |laid: &Laid| (laid.bits.iter()).map(|(r, _)| r.loc.x).min();
    let gap = DOT / 2 + RAIL;
    let mut lines = Vec::new();
    for (i, (y, laid)) in items.iter().enumerate() {
        let Some((x, mid)) = node_of(laid) else {
            continue;
        };
        let from = y + mid + gap;
        let mut end = y + laid.h;
        let mut to = None;
        for (ny, next) in &items[i + 1..] {
            if left(next).is_some_and(|l| l > x) {
                end = ny + next.h;
                continue;
            }
            to = node_of(next)
                .filter(|(nx, _)| *nx == x)
                .map(|(_, nmid)| ny + nmid - gap);
            break;
        }
        // Folded and with nothing under it, a step is its node alone.
        let to = to.unwrap_or(if end > y + card_row() { end } else { from });
        if to > from {
            let x = x + (CHEVRON_WIDTH - RAIL) / 2;
            lines.push(rect(x, from, RAIL, to - from));
        }
    }
    lines
}

/// The frames of the open subagents in `items` (each row's top in the list
/// and its layout), in the column's coordinates: round each one's head and
/// the rows nested deeper than it, as far as a row picked or hovered
/// lights, and its hairline just outside that.
fn groups(items: &[(i32, Rc<Laid>)]) -> Vec<Rect> {
    let left = |laid: &Laid| (laid.bits.iter()).map(|(r, _)| r.loc.x).min();
    let mut frames = Vec::new();
    for (i, (y, laid)) in items.iter().enumerate() {
        let Some((x, w)) = (laid.bits.iter())
            .find(|(_, bit)| *bit == Bit::Group)
            .map(|(r, _)| (r.loc.x, r.size.w))
        else {
            continue;
        };
        let deeper = (items[i + 1..].iter())
            .take_while(|(_, next)| left(next).is_some_and(|l| l > x))
            .last();
        let end = deeper.map_or(y + laid.h, |(ny, next)| ny + next.h);
        let (out, line) = (ROW_INSET + 1, STEP_GAP / 2 + 1);
        frames.push(rect(x - out, y - line, w + 2 * out, end - y + 2 * line));
    }
    frames
}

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

/// Row `row` of `view` laid out for a column `w` wide: a subagent's own
/// rows in from its card.
fn laid_row(view: &ChatView, row: &Row, w: i32) -> Rc<Laid> {
    let (cwd, unfolded) = (view.cwd.as_deref(), &view.unfolded);
    let nest = NEST * row.depth() as i32;
    let items = row.items(&view.items);
    let Some(first) = items.first() else {
        return Rc::default();
    };
    match row.item(&view.items) {
        Some(item) => {
            let step = matches!(innermost(row), Row::Step(_));
            let nest = nest + if step { NEST } else { 0 };
            laid(item, (w, reach(view, w)), nest, unfolded, cwd)
        }
        None => {
            let open = matches!(innermost(row), Row::Steps { open: true, .. });
            let mut s = rows::summary(items);
            s.running = (s.running.take()).map(|gist| short(&gist, cwd));
            laid_steps(first.id(), s, open, w, nest)
        }
    }
}

/// A tool its agent's hooks said runs, laid out as the transcript's
/// running tools are.
fn running_row(view: &ChatView, r: &Running, w: i32) -> Rc<Laid> {
    let item = Item::Tool {
        id: r.call.clone(),
        name: r.name.clone(),
        gist: r.gist.clone(),
        input: String::new(),
        output: None,
    };
    laid(&item, (w, 0), 0, &view.unfolded, view.cwd.as_deref())
}

/// The row at the list's end while its agent works: a spinner in the fold
/// marks' column, "working", and its clock's place (both composed).
fn working_row() -> Rc<Laid> {
    let mut l = Laid::default();
    l.put(rect(0, 0, CHEVRON_WIDTH, card_row()), Bit::Spinner);
    let word_w = width_in(WORKING, Face::Ui, font_size()).ceil() as i32;
    let x = CHEVRON_WIDTH;
    l.put(
        rect(x, 0, word_w, card_row()),
        label(WORKING, Face::Ui, Mark::Muted),
    );
    let clock_w = width_in(CLOCK_WIDEST, Face::Ui, font_size()).ceil() as i32;
    l.put(
        rect(x + word_w + CLOCK_GAP, 0, clock_w, card_row()),
        Bit::Clock,
    );
    Rc::new(l)
}

/// What the working row says while the agent works.
const WORKING: &str = "working";

/// The ask's card laid out from `(0, 0)` for `w` wide: the tool and its
/// gist on a row that folds, under it unfolded the first `lines` of what it
/// would run, then what the agent waits for.
fn lay_ask(view: &ChatView, ask: &PendingAsk, w: i32, lines: usize) -> Laid {
    let mut l = Laid::default();
    let open = ask_open(ask, &view.unfolded);
    // A plan's gist is its first line, which its markdown shows.
    let gist = match ask.plan {
        true => String::new(),
        false => short(&ask.gist, view.cwd.as_deref()),
    };
    l.head(Head {
        x: 0,
        w,
        open,
        name: if ask.plan { "Plan" } else { &ask.tool },
        bold: true,
        gist: &gist,
        tail: Vec::new(),
        running: false,
        path: false,
        mono: true,
        node: false,
    });
    if open && ask.plan {
        // The plan as markdown, as much as `lines` small lines' room
        // holds: the whole of it is on its card in the chat.
        let (ix, iw) = (CHEVRON_WIDTH, (w - CHEVRON_WIDTH).max(1));
        let room = lines as i32 * small_line();
        let (mut pieces, mut h) = doc_layout::stack_of(&plan_blocks(&ask.input), iw);
        let mut fit: Vec<i32> = (pieces.iter())
            .filter(|(r, piece)| {
                matches!(piece, DocPiece::Text { .. } | DocPiece::CodeLine(..))
                    && r.loc.y + r.size.h <= room
            })
            .map(|(r, _)| r.loc.y)
            .collect();
        fit.dedup();
        let more = peek(&mut pieces, &mut h, fit.len());
        let top = l.below();
        l.doc(pieces, (ix, top));
        let whole = match more {
            0 => None,
            1 => Some("Show whole plan (1 more line)".to_owned()),
            n => Some(format!("Show whole plan ({n} more lines)")),
        };
        let review = (REVIEW_PLAN.to_owned(), Spot::Review);
        let row = whole
            .map(|text| (text, Spot::Plan))
            .into_iter()
            .chain([review]);
        l.links(ix, iw, row.collect());
    } else if open {
        let (ix, iw) = (CHEVRON_WIDTH, (w - CHEVRON_WIDTH).max(1));
        let all: Vec<&str> = ask.input.lines().collect();
        let shown = all.len().min(lines);
        let mut y = l.below();
        for line in &all[..shown] {
            let bit = Bit::Label {
                text: line.replace('\t', "    "),
                face: Face::Mono,
                size: small_font_size(),
                mark: Mark::Text,
                centred: false,
            };
            l.put(rect(ix, y, iw, small_line()), bit);
            y += small_line();
        }
        if all.len() > shown {
            let text = format!("{} more lines", all.len() - shown);
            l.put(
                rect(ix, l.below(), iw, small_line()),
                label(&text, Face::Ui, Mark::Muted),
            );
        }
    }
    let words = format!(
        "{} waits for your answer · Show screen to answer in its own prompt",
        agent_name(&view.label)
    );
    l.put(
        rect(0, l.below(), w, small_line()),
        label(&words, Face::Ui, Mark::Muted),
    );
    l
}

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

/// Which of `items` (as `stacked` gives them) show in a list `h` high
/// scrolled `top` down: only those are painted.
fn in_view(items: &[(i32, Rc<Laid>)], top: i32, h: i32) -> Range<usize> {
    let from = items.partition_point(|(y, laid)| y + laid.h <= top);
    let to = items.partition_point(|(y, _)| *y < top + h);
    from..to.max(from)
}

/// The button that goes to the list's end, centred at its foot, while
/// more than a card row of it is below what shows.
fn bottom_button(view: &ChatView, parts: &Parts, content: i32) -> Option<Rect> {
    let list = parts.list;
    let below = content - list.size.h - top_of(view, content, list.size.h);
    let size = row_button();
    (below > card_row() && list.size.h > size + 2 * PART_GAP).then(|| {
        let x = parts.column.0 + (parts.column.1 - size) / 2;
        rect(x, list.loc.y + list.size.h - size - PART_GAP, size, size)
    })
}

/// The bar at the list's top while it is scrolled up from its end past
/// the user's words: the last of their rows above what shows, where the bar
/// goes, and its layout. A subagent's prompt isn't the user's.
fn pinned(
    view: &ChatView,
    parts: &Parts,
    items: &[(i32, Rc<Laid>)],
    content: i32,
) -> Option<(usize, Rect, Laid)> {
    pinned_by(view, parts, items, content, view.pin_hid)
}

/// As `pinned`, the bar slid `hid` up out of the list's top: gone once it
/// has slid all the way.
fn pinned_by(
    view: &ChatView,
    parts: &Parts,
    items: &[(i32, Rc<Laid>)],
    content: i32,
    hid: i32,
) -> Option<(usize, Rect, Laid)> {
    let list = parts.list;
    let top = top_of(view, content, list.size.h);
    if content - list.size.h - top <= card_row() {
        return None;
    }
    let rows = rows::rows(&view.items, &view.unfolded);
    let mut said = (rows.iter().enumerate().take(items.len())).filter_map(|(i, row)| match row {
        Row::Item(j) => match &view.items[*j] {
            Item::User { text, .. } => Some((i, text)),
            _ => None,
        },
        _ => None,
    });
    // The last above what shows, and the one after it.
    let mut last = None;
    let next = said.find(|&(i, text)| {
        let above = items[i].0 < top;
        if above {
            last = Some((i, text));
        }
        !above
    });
    let (i, text) = last?;
    let laid = lay_pinned(text, parts.column.1);
    let hid = hid.clamp(0, laid.h + PART_GAP);
    let bar = rect(
        parts.column.0,
        list.loc.y + PART_GAP / 2 - hid,
        parts.column.1,
        laid.h,
    );
    // Over half the list, it would hide what it is there to help read; and
    // it would hide the user's next words starting under it.
    let under = next.is_some_and(|(n, _)| items[n].0 < top + bar.size.h + PART_GAP - hid);
    let gone = hid >= laid.h + PART_GAP;
    (bar.size.h + PART_GAP <= list.size.h / 2 && !under && !gone).then_some((i, bar, laid))
}

/// How much of the list's top `view`'s bar of the user's words would take
/// shown whole: what it can slide away by. Nothing while no bar shows.
pub fn chat_pin_full(view: &ChatView) -> i32 {
    if message(view).is_some() {
        return 0;
    }
    let parts = parts(view);
    let (items, content) = stacked(view, parts.column.1);
    pinned_by(view, &parts, &items, content, 0).map_or(0, |(_, bar, _)| bar.size.h + PART_GAP)
}

/// The list's scrollbar in the room right of its items, while they don't
/// all show.
fn thumb_of(parts: &Parts, content: i32, top: i32) -> Option<Thumb> {
    let track = gutter_track(parts.bar_x, parts.list);
    let bar = ListBar {
        down: top as f64,
        total: content as f64,
    };
    Thumb::of(track, parts.list.size.h as f64, bar)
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

/// A thing an item paints, in its place.
#[derive(Clone, Debug, PartialEq)]
enum Bit {
    /// The ground under the user's words.
    Bubble,
    /// A framed card's ground: a side question's, a plan's.
    Card,
    /// A piece of markdown or code, as a file's page paints it.
    Doc(DocPiece),
    /// A card's fold mark: open or not.
    Fold(bool),
    /// A step's node on the turn's rail, in the fold mark's place.
    Node(NodeMark),
    /// Where an open subagent's frame starts, round its head and the rows
    /// nested under it: across the row, no height.
    Group,
    /// One line, cut short with "…" where its place ends (L5).
    Label {
        text: String,
        face: Face,
        size: f32,
        mark: Mark,
        centred: bool,
    },
    /// A line of an edit's change, tinted as the diff view tints it.
    Diff(DiffSide, String),
    /// Where a running tool's dot blinks: composed, not painted.
    Running,
    /// Where the working row's spinner turns and its clock ticks: composed.
    Spinner,
    Clock,
    /// The ground of the choice a menu's arrow is on, or of its current
    /// tab.
    Picked,
    /// The check of a question answered.
    Check,
    /// A radio button, on or not: one pick of several.
    Radio(bool),
    /// A check box, ticked or not.
    Checkbox(bool),
    /// A field for the user's own words, wrapping them as the reply box
    /// does; with the keys or not.
    Field(Line, bool),
}

/// An item laid out from `(0, 0)` for its width: what it paints, where a
/// press on it does something of its own, and how high it is.
#[derive(Debug, Default, PartialEq)]
struct Laid {
    bits: Vec<(Rect, Bit)>,
    spots: Vec<(Rect, Spot)>,
    /// Its code blocks' lines, as their "Copy" copies them (`Spot::Copy`).
    codes: Vec<String>,
    /// Where its words' links go (`Spot::Link`).
    links: Vec<String>,
    h: i32,
}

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

fn label(text: &str, face: Face, mark: Mark) -> Bit {
    Bit::Label {
        text: text.to_owned(),
        face,
        size: font_size(),
        mark,
        centred: false,
    }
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

/// The tops of `pieces`' lines of words and code, top first.
fn line_tops(pieces: &[(Rect, DocPiece)]) -> Vec<i32> {
    let mut tops: Vec<i32> = (pieces.iter())
        .filter(|(_, piece)| matches!(piece, DocPiece::Text { .. } | DocPiece::CodeLine(..)))
        .map(|(r, _)| r.loc.y)
        .collect();
    // A table's cells side by side share their tops.
    tops.sort_unstable();
    tops.dedup();
    tops
}

/// `pieces` cut to their first `n` lines, `h` their height then: how many
/// lines were cut. A quote's bar or a code block's ground ends at the cut.
fn peek(pieces: &mut Vec<(Rect, DocPiece)>, h: &mut i32, n: usize) -> usize {
    let tops = line_tops(pieces);
    let Some(&cut) = tops.get(n) else {
        return 0;
    };
    // A code block's head with none of its lines over the cut goes too: it
    // would show as an empty block.
    let head = (pieces.iter())
        .filter(|(r, p)| matches!(p, DocPiece::CodeHead { .. }) && r.loc.y < cut)
        .map(|(r, _)| r.loc.y)
        .max();
    let cut = match head {
        Some(head) if !tops.iter().any(|&t| t > head && t < cut) => head,
        _ => cut,
    };
    let n = tops.iter().take_while(|&&t| t < cut).count();
    pieces.retain(|(r, _)| r.loc.y < cut);
    for (r, _) in pieces.iter_mut() {
        r.size.h = r.size.h.min(cut - r.loc.y);
    }
    *h = (pieces.iter())
        .map(|(r, _)| r.loc.y + r.size.h)
        .max()
        .unwrap_or(0);
    tops.len() - n
}

/// `text`'s paragraphs, split at its blank lines.
fn paragraphs(text: &str) -> impl Iterator<Item = &str> {
    text.split("\n\n")
        .map(str::trim_end)
        .filter(|p| !p.trim().is_empty())
}

impl Laid {
    fn put(&mut self, rect: Rect, bit: Bit) {
        self.h = self.h.max(rect.loc.y + rect.size.h);
        self.bits.push((rect, bit));
    }

    /// `pieces` laid out from `(0, 0)` put with that at `at`.
    fn doc(&mut self, pieces: Vec<(Rect, DocPiece)>, at: (i32, i32)) {
        for (rect, piece) in pieces {
            let rect = Rectangle::new(rect.loc + Point::from(at), rect.size);
            match &piece {
                DocPiece::CodeHead { text, .. } => {
                    let spot = doc_layout::copy_spot(rect);
                    self.spots.push((spot, Spot::Copy(self.codes.len())));
                    self.codes.push(text.clone());
                }
                DocPiece::Text {
                    text,
                    runs,
                    font,
                    bold,
                    ..
                } => {
                    for (span, url) in doc_layout::link_spans(text, runs, *font, *bold) {
                        let x = rect.loc.x + span.start.floor() as i32;
                        let w =
                            (rect.loc.x + span.end.ceil() as i32).min(rect.loc.x + rect.size.w) - x;
                        let spot = Rectangle::new((x, rect.loc.y).into(), (w, rect.size.h).into());
                        self.spots.push((spot, Spot::Link(self.links.len())));
                        self.links.push(url.to_owned());
                    }
                }
                _ => {}
            }
            self.put(rect, Bit::Doc(piece));
        }
    }

    /// Where the next part of an unfolded card goes.
    fn below(&self) -> i32 {
        self.h + PART_GAP / 2
    }

    /// A card's head row at the top: the fold mark, its name, the gist
    /// cut short before the tail (the state, at the row's right end), a
    /// press on it folding or unfolding the card.
    fn head(&mut self, head: Head) {
        let Head { x, w, open, .. } = head;
        let slot = rect(x, 0, CHEVRON_WIDTH, card_row());
        let failed = head.tail.iter().any(|(_, mark)| *mark == Mark::Failed);
        let bit = match (head.node, head.running, failed) {
            (false, ..) => Bit::Fold(open),
            (true, true, _) => Bit::Node(NodeMark::Running),
            (true, false, true) => Bit::Node(NodeMark::Failed),
            (true, false, false) => Bit::Node(NodeMark::Ok),
        };
        self.put(slot, bit);
        // A step's node says it runs; a card says it at its right.
        let running = head.running && !head.node;
        let face = if head.bold { Face::Bold } else { Face::Ui };
        let mark = if head.bold { Mark::Text } else { Mark::Muted };
        let wide = |text: &str, face| width_in(text, face, font_size()).ceil() as i32;
        let widths: Vec<i32> = head.tail.iter().map(|(t, _)| wide(t, Face::Ui)).collect();
        let dot = if running { DOT_SLOT } else { 0 };
        let tail_w = widths.iter().map(|w| w + CARD_GAP).sum::<i32>() + dot;
        let end = x + w;
        let tail_x = (end - tail_w).max(x + CHEVRON_WIDTH);
        let name_x = x + CHEVRON_WIDTH;
        let name_w = wide(head.name, face).min(tail_x - name_x);
        self.put(
            rect(name_x, 0, name_w, card_row()),
            label(head.name, face, mark),
        );
        let gist_x = name_x + name_w + CARD_GAP;
        let gist_w = tail_x - CARD_GAP - gist_x;
        if !head.gist.is_empty() && gist_w > 0 {
            let gist = head.gist.lines().next().unwrap_or_default();
            let mark = if head.path { Mark::Text } else { Mark::Muted };
            let (gface, gsize) = match head.mono {
                true => (Face::Mono, small_font_size()),
                false => (Face::Ui, font_size()),
            };
            let bit = Bit::Label {
                text: gist.to_owned(),
                face: gface,
                size: gsize,
                mark,
                centred: false,
            };
            self.put(rect(gist_x, 0, gist_w, card_row()), bit);
            if head.path {
                let shown = (width_in(gist, gface, gsize).ceil() as i32).min(gist_w);
                self.spots
                    .push((rect(gist_x, 0, shown, card_row()), Spot::Path));
            }
        }
        let mut tx = tail_x;
        if running {
            self.put(rect(tx, 0, DOT_SLOT, card_row()), Bit::Running);
            tx += DOT_SLOT;
        }
        for ((text, mark), w) in head.tail.into_iter().zip(widths) {
            let room = w.min(end - tx);
            self.put(
                rect(tx + CARD_GAP, 0, room, card_row()),
                label(&text, Face::Ui, mark),
            );
            tx += w + CARD_GAP;
        }
        self.spots.push((rect(x, 0, w, card_row()), Spot::Fold));
    }

    /// `links` on one row below the rest, from `x`, each pressed as its
    /// spot: those past `w` left out, the first cut to it.
    fn links(&mut self, x: i32, w: i32, links: Vec<(String, Spot)>) {
        let y = self.below();
        let mut lx = x;
        for (n, (text, spot)) in links.into_iter().enumerate() {
            let wide = width_in(&text, Face::Ui, font_size()).ceil() as i32;
            let room = (x + w - lx).max(0);
            if n > 0 && wide > room {
                break;
            }
            let at = rect(lx, y, wide.min(room), small_line());
            self.put(at, label(&text, Face::Ui, Mark::Link));
            self.spots.push((at, spot));
            lx += wide + LINK_GAP;
        }
    }

    /// "Show all (N lines)" under what was cut to `CHAT_CUT` of `n` lines.
    fn more(&mut self, x: i32, w: i32, n: usize) {
        let row = rect(x, self.below(), w, small_line());
        let text = format!("Show all ({n} lines)");
        let shown = width_in(&text, Face::Ui, font_size()).ceil() as i32;
        self.put(row, label(&text, Face::Ui, Mark::Link));
        self.spots.push((
            rect(x, row.loc.y, shown.min(w), small_line()),
            Spot::ShowAll,
        ));
    }

    /// `text` as a code block from `x`, `w` wide, below the rest: its
    /// first `CHAT_CUT` lines, and "Show all" when it has more.
    fn code(&mut self, text: &str, x: i32, w: i32, cut: usize) {
        let lines: Vec<String> = (text.lines().take(cut))
            .map(|line| line.replace('\t', "    "))
            .collect();
        let (pieces, _) =
            doc_layout::stack_of(&[crate::text::markdown::code_block(None, lines)], w);
        let top = self.below();
        self.doc(pieces, (x, top));
        let n = text.lines().count();
        if n > cut {
            self.more(x, w, n);
        }
    }
}

/// What `unfolded` holds for item `id` once its output shows whole ("Show
/// all"), beside its id for it being unfolded.
pub fn whole_key(id: &str) -> String {
    format!("{id}\u{0}whole")
}

/// The user's words `text` on the bar at the list's top, `w` wide: their
/// first `PROMPT_PEEK` lines, an ellipsis ending them when there is more.
fn lay_pinned(text: &str, w: i32) -> Laid {
    let blocks: Vec<DocBlock> = paragraphs(text).map(|p| DocBlock::Para(p.into())).collect();
    let (mut pieces, mut h) = doc_layout::stack_of(&blocks, (w - 2 * BUBBLE_PAD).max(1));
    let more = peek(&mut pieces, &mut h, PROMPT_PEEK);
    if more > 0
        && let Some((_, DocPiece::Text { text, .. })) = (pieces.iter_mut())
            .rev()
            .find(|(_, piece)| matches!(piece, DocPiece::Text { .. }))
    {
        text.push('…');
    }
    let mut l = Laid::default();
    l.put(rect(0, 0, w, h + 2 * BUBBLE_PAD), Bit::Bubble);
    l.doc(pieces, (BUBBLE_PAD, BUBBLE_PAD));
    l
}

/// `item` laid out for a column `w` wide, in `nest` from its left, as
/// `unfolded` has its cards; its paths shown from the agent's `cwd`. The
/// agent's tables too wide for it reach `out` further either side.
fn lay(
    item: &Item,
    (w, out): (i32, i32),
    nest: i32,
    unfolded: &HashSet<String>,
    cwd: Option<&Path>,
) -> Laid {
    #[cfg(test)]
    LAYS.with(|n| n.set(n.get() + 1));
    let mut l = Laid::default();
    let (x, cw) = (nest, (w - nest).max(1));
    let open = unfolded.contains(item.id());
    let cut = match unfolded.contains(&whole_key(item.id())) {
        true => usize::MAX,
        false => CHAT_CUT,
    };
    // A card's insides: in from its fold mark.
    let (ix, iw) = (x + CHEVRON_WIDTH, (cw - CHEVRON_WIDTH).max(1));
    match item {
        // The user's words on the accent's tint with its stripe, as gerdr
        // shows them everywhere; the agent's on the page.
        Item::User { text, .. } => {
            let inner = (cw - 2 * BUBBLE_PAD).max(1);
            let blocks: Vec<DocBlock> =
                paragraphs(text).map(|p| DocBlock::Para(p.into())).collect();
            let (mut pieces, mut h) = doc_layout::stack_of(&blocks, inner);
            // A subagent's prompt is long and said already by its card's
            // title: its first lines, unfolded on asking.
            let more = match nest > 0 && !open {
                true => peek(&mut pieces, &mut h, PROMPT_PEEK),
                false => 0,
            };
            let (bx, bw) = (x, cw);
            l.put(rect(bx, 0, bw, h + 2 * BUBBLE_PAD), Bit::Bubble);
            l.doc(pieces, (bx + BUBBLE_PAD, BUBBLE_PAD));
            if more > 0 || (nest > 0 && open) {
                l.spots
                    .push((rect(bx, 0, bw, h + 2 * BUBBLE_PAD), Spot::Fold));
            }
            if more > 0 {
                let text = format!("{more} more lines");
                let wide = width_in(&text, Face::Ui, font_size()).ceil() as i32;
                let row = rect(x + BUBBLE_PAD, l.below(), wide, small_line());
                l.put(row, label(&text, Face::Ui, Mark::Link));
                l.spots.push((row, Spot::Fold));
            }
        }
        // A side question: its question and answer framed apart, as the
        // agent's chat won't keep them.
        Item::Assistant { id, blocks, .. } if btw::is_side(id) => {
            let (pieces, h) = doc_layout::stack_of(blocks, (cw - 2 * BUBBLE_PAD).max(1));
            l.put(rect(x, 0, cw, h + 2 * BUBBLE_PAD), Bit::Card);
            l.doc(pieces, (x + BUBBLE_PAD, BUBBLE_PAD));
        }
        Item::Assistant { blocks, .. } => {
            let (pieces, _) = doc_layout::stack_in(blocks, cw, (-out - x, cw + out));
            l.doc(pieces, (x, 0));
        }
        Item::Plan {
            path,
            blocks,
            output,
            ..
        } => {
            let gist = path.as_deref().map(|p| short(p, cwd)).unwrap_or_default();
            l.head(Head {
                x,
                w: cw,
                open,
                name: "Plan",
                bold: true,
                gist: &gist,
                tail: outcome(output),
                running: output.is_none(),
                path: path.is_some(),
                mono: true,
                node: false,
            });
            // The plan on its card, as the agent's words read: its first
            // lines, whole once unfolded.
            let (mut pieces, mut h) = doc_layout::stack_of(blocks, (iw - 2 * BUBBLE_PAD).max(1));
            let lines = line_tops(&pieces).len();
            let more = match open {
                true => 0,
                false => peek(&mut pieces, &mut h, PLAN_PEEK),
            };
            let top = l.below();
            l.put(rect(ix, top, iw, h + 2 * BUBBLE_PAD), Bit::Card);
            l.doc(pieces, (ix + BUBBLE_PAD, top + BUBBLE_PAD));
            let link = match (more, open && lines > PLAN_PEEK) {
                (0, false) => None,
                (0, true) => Some("Show less".to_owned()),
                (1, _) => Some("Show whole plan (1 more line)".to_owned()),
                (n, _) => Some(format!("Show whole plan ({n} more lines)")),
            };
            let review = (REVIEW_PLAN.to_owned(), Spot::Review);
            let row = link
                .map(|text| (text, Spot::Fold))
                .into_iter()
                .chain([review]);
            l.links(ix, iw, row.collect());
        }
        Item::Thinking { text, .. } => {
            // A thinking that opens with a bold title (`**…**`) heads its
            // row without the stars.
            let first = (text
                .lines()
                .map(|line| line.trim().trim_matches('*').trim()))
            .find(|line| !line.is_empty());
            l.head(Head {
                x,
                w: cw,
                open,
                name: "Thinking",
                bold: false,
                gist: if open { "" } else { first.unwrap_or_default() },
                tail: Vec::new(),
                running: false,
                path: false,
                mono: false,
                node: true,
            });
            if open {
                let blocks: Vec<DocBlock> =
                    paragraphs(text).map(|p| DocBlock::Note(p.into())).collect();
                let (pieces, _) = doc_layout::stack_of(&blocks, iw);
                let top = l.below();
                l.doc(pieces, (ix, top));
            }
        }
        Item::Tool {
            name,
            gist,
            input,
            output,
            ..
        } => {
            l.head(Head {
                x,
                w: cw,
                open,
                name,
                bold: true,
                gist: &short(gist, cwd),
                tail: outcome(output),
                running: output.is_none(),
                path: false,
                mono: true,
                node: true,
            });
            if open {
                // An input its row already says whole isn't said again.
                if !input.trim().is_empty() && input.trim() != gist.trim() {
                    l.code(input, ix, iw, cut);
                }
                if let Some(out) = output.as_ref().filter(|out| !out.text.trim().is_empty()) {
                    l.code(&out.text, ix, iw, cut);
                }
            }
        }
        Item::Edit {
            path, diff, output, ..
        } => {
            let count = |side| diff.iter().filter(|line| line.side == side).count();
            let (added, removed) = (count(DiffSide::Added), count(DiffSide::Removed));
            let mut tail = Vec::new();
            if added > 0 {
                tail.push((format!("+{added}"), Mark::Added));
            }
            if removed > 0 {
                tail.push((format!("−{removed}"), Mark::Removed));
            }
            tail.extend(outcome(output));
            l.head(Head {
                x,
                w: cw,
                open,
                name: "Edit",
                bold: true,
                gist: &short(path, cwd),
                tail,
                running: output.is_none() && diff.is_empty(),
                path: true,
                mono: true,
                node: true,
            });
            // Its first lines show folded, as the change is what it says.
            let shown = if open { cut } else { EDIT_PEEK };
            let mut y = l.below();
            for line in diff.iter().take(shown) {
                let text = line.text.replace('\t', "    ");
                l.put(rect(ix, y, iw, small_line()), Bit::Diff(line.side, text));
                y += small_line();
            }
            if open && diff.len() > cut {
                l.more(ix, iw, diff.len());
            } else if !open && diff.len() > EDIT_PEEK {
                let text = format!("{} more lines", diff.len() - EDIT_PEEK);
                let row = rect(ix, l.below(), iw, small_line());
                let wide = width_in(&text, Face::Ui, font_size()).ceil() as i32;
                l.put(row, label(&text, Face::Ui, Mark::Link));
                l.spots
                    .push((rect(ix, row.loc.y, wide.min(iw), small_line()), Spot::Fold));
            }
        }
        Item::Subagent {
            title,
            items,
            output,
            ..
        } => {
            let steps = match items.len() {
                1 => "1 step".to_owned(),
                n => format!("{n} steps"),
            };
            let mut tail = vec![(steps, Mark::Muted)];
            tail.extend(outcome(output));
            l.head(Head {
                x,
                w: cw,
                open,
                name: "Subagent",
                bold: true,
                gist: title,
                tail,
                running: output.is_none(),
                path: false,
                mono: false,
                node: true,
            });
            // Open, its own rows follow it in the list (`rows::rows`),
            // framed with it.
            if open {
                l.put(rect(x, 0, cw, 0), Bit::Group);
            }
        }
        Item::Note { text, .. } => {
            let line = text.lines().next().unwrap_or_default();
            let bit = Bit::Label {
                text: line.to_owned(),
                face: Face::Ui,
                size: small_font_size(),
                mark: Mark::Muted,
                centred: true,
            };
            l.put(rect(0, 0, w, small_line()), bit);
        }
    }
    l
}

/// An item's last layout: laying one out measures its every word, and the
/// list is laid out whenever its view changes (a scroll, a hover).
struct Memo {
    item: Item,
    /// The column's width, and how far past it a table may reach.
    w: (i32, i32),
    nest: i32,
    cwd: Option<PathBuf>,
    /// Which of it is unfolded (see `opened`).
    open: Vec<bool>,
    laid: Rc<Laid>,
}

/// How many items `MEMO` holds before it starts over.
const MEMOS: usize = 4096;

thread_local! {
    static MEMO: RefCell<(u32, HashMap<String, Memo>)> = RefCell::new((0, HashMap::new()));
}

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

/// `item` laid out for a column `w` wide, as `unfolded` has it: once per
/// its id, width, folds and content, whatever the theme (layout doesn't
/// depend on it).
fn laid(
    item: &Item,
    w: (i32, i32),
    nest: i32,
    unfolded: &HashSet<String>,
    cwd: Option<&Path>,
) -> Rc<Laid> {
    let mut open = Vec::new();
    opened(item, unfolded, &mut open);
    let kept = MEMO.with_borrow_mut(|memo| {
        let m = super::sized(memo).get(item.id())?;
        let same = m.w == w && m.nest == nest && m.open == open && m.cwd.as_deref() == cwd;
        (same && m.item == *item).then(|| m.laid.clone())
    });
    if let Some(laid) = kept {
        return laid;
    }
    let laid = Rc::new(lay(item, w, nest, unfolded, cwd));
    MEMO.with_borrow_mut(|memo| {
        let memo = super::sized(memo);
        if memo.len() >= MEMOS {
            memo.clear();
        }
        let item = item.clone();
        let entry = Memo {
            item,
            w,
            nest,
            cwd: cwd.map(Path::to_path_buf),
            open,
            laid: laid.clone(),
        };
        memo.insert(entry.item.id().to_owned(), entry);
    });
    laid
}

/// A steps row's last layout: what it said, open or not, and how wide.
type StepsMemo = (Summary, bool, i32, Rc<Laid>);

thread_local! {
    /// Each steps row's last layout, by its first item's id.
    static STEPS: RefCell<(u32, HashMap<String, StepsMemo>)> = RefCell::new((0, HashMap::new()));
}

/// The steps row from item `id` on saying `s`, its fold mark `open`, for
/// a column `w` wide: laid out once while they stay.
fn laid_steps(id: &str, s: Summary, open: bool, w: i32, nest: i32) -> Rc<Laid> {
    let kept = STEPS.with_borrow_mut(|memo| {
        let (was, o, ww, laid) = super::sized(memo).get(id)?;
        (*was == s && *o == open && *ww == w).then(|| laid.clone())
    });
    if let Some(laid) = kept {
        return laid;
    }
    let laid = lay_steps(&s, open, w, nest);
    STEPS.with_borrow_mut(|memo| {
        let memo = super::sized(memo);
        if memo.len() >= MEMOS {
            memo.clear();
        }
        memo.insert(id.to_owned(), (s, open, w, laid.clone()));
    });
    laid
}

fn lay_steps(s: &Summary, open: bool, w: i32, nest: i32) -> Rc<Laid> {
    #[cfg(test)]
    LAYS.with(|n| n.set(n.get() + 1));
    let mut l = Laid::default();
    let mut tail = Vec::new();
    if s.failed > 0 {
        tail.push((format!("{} failed", s.failed), Mark::Failed));
    }
    tail.extend(took(s.ms).map(|took| (took, Mark::Muted)));
    l.head(Head {
        x: nest,
        w: (w - nest).max(1),
        open,
        name: &s.text,
        bold: false,
        gist: s.running.as_deref().unwrap_or_default(),
        tail,
        running: s.running.is_some(),
        path: false,
        mono: true,
        node: true,
    });
    Rc::new(l)
}

impl Painter {
    /// A pane's chat, the size of its pane. The blinking dots (see
    /// `chat_blinkers`) are composed over it.
    pub(super) fn agent_chat(
        &self,
        view: &ChatView,
        scale: f64,
        p: &Palette,
    ) -> MemoryRenderBuffer {
        let r = view.rect;
        let mut c = Canvas::new(physical(r.size, scale));
        // The ground a terminal pane has, as the chat stands in for one.
        c.fill(0, 0, c.w, c.h, p.elevated);
        let here = |rect: Rect| Rectangle::new(rect.loc - r.loc, rect.size);
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let rule = |c: &mut Canvas, y: i32| {
            c.fill(0, px(y - r.loc.y), c.w, px(1).max(1), p.border_variant)
        };
        let parts = parts(view);

        // The list, or what it says in its place.
        let list = here(parts.list);
        if let Some(message) = message_layout(view, parts.list) {
            for (i, (text, rect)) in message.lines.iter().enumerate() {
                let (size, color) = match (message.start, i) {
                    (true, 0) => (font_size(), p.text),
                    (true, _) => (small_font_size(), p.muted),
                    (false, _) => (font_size(), p.muted),
                };
                self.centered(&mut c, text, size, here(*rect), scale, color);
            }
            let lit = view.hover == Some(ChatHit::ShowScreen);
            if let Some(button) = message.screen {
                let style = ButtonStyle::Plain;
                self.button(
                    &mut c,
                    SHOW_SCREEN,
                    here(button),
                    (lit, false),
                    style,
                    scale,
                    p,
                );
            }
        } else {
            let (items, content) = stacked(view, parts.column.1);
            let top = top_of(view, content, list.size.h);
            let (lx, ly, lw, lh) = rect_px(list, scale);
            c.clipped(lx as i32, ly as i32, lw as i32, lh as i32, |c| {
                if let Some(reading) = view.earlier {
                    let row = rect(
                        parts.column.0 - r.loc.x,
                        list.loc.y + PART_GAP - top,
                        parts.column.1,
                        card_row(),
                    );
                    let hover = if view.hover == Some(ChatHit::Earlier) {
                        1.0
                    } else {
                        0.0
                    };
                    self.row_highlight(c, row, (false, hover), scale, p);
                    let (words, mark) = earlier_words(reading);
                    self.centered(c, words, font_size(), row, scale, mark.color(p));
                }
                // An open subagent's frame, under its rows' grounds.
                let at = Point::from((parts.column.0 - r.loc.x, list.loc.y - top));
                for frame in groups(&items) {
                    let frame = Rectangle::new(frame.loc + at, frame.size);
                    cards::group_frame(c, frame, scale, p);
                }
                let lines = text_lines(&items);
                let pick = pick_ends(view.pick.as_ref(), &lines);
                // Where each item's lines start among the list's.
                let mut first = 0;
                let firsts: Vec<usize> = (items.iter())
                    .map(|(_, laid)| {
                        let at = first;
                        first += (laid.bits.iter())
                            .filter(|(_, b)| matches!(b, Bit::Doc(d) if doc_text(d).is_some()))
                            .count();
                        at
                    })
                    .collect();
                for i in in_view(&items, top, list.size.h) {
                    let (y, laid) = &items[i];
                    let at = Point::from((parts.column.0 - r.loc.x, list.loc.y + y - top));
                    let pick = pick.map(|ends| (firsts[i], ends));
                    self.chat_item(c, view, (i, laid), (at, pick), parts.column.1, scale, p);
                }
                // The turn's rail, between its steps' nodes.
                let at = Point::from((parts.column.0 - r.loc.x, list.loc.y - top));
                for line in rails(&items) {
                    let line = Rectangle::new(line.loc + at, line.size);
                    let (x, y, w, h) = rect_px(line, scale);
                    c.fill(x as i32, y as i32, w as i32, h as i32, p.border);
                }
            });
            if let Some((_, bar, laid)) = pinned(view, &parts, &items, content) {
                // Slid up, it goes under the list's top edge.
                c.clipped(lx as i32, ly as i32, lw as i32, lh as i32, |c| {
                    // A ground across the list, so no item shows beside it.
                    let at = parts.list.loc;
                    let y = bar.loc.y - PART_GAP / 2;
                    let strip = rect(at.x, y, parts.list.size.w, bar.size.h + PART_GAP);
                    let (x, y, w, h) = rect_px(here(strip), scale);
                    c.fill(x as i32, y as i32, w as i32, h as i32, p.elevated);
                    rule(c, strip.loc.y + strip.size.h - 1);
                    let lit = matches!(view.hover, Some(ChatHit::Pinned(_)));
                    for (rect, bit) in &laid.bits {
                        let rect = here(Rectangle::new(rect.loc + bar.loc, rect.size));
                        match bit {
                            Bit::Bubble if lit => {
                                cards::your_words(c, rect, cards::comment_lit(p), scale, p);
                            }
                            bit => self.chat_bit(c, rect, bit, scale, p),
                        }
                    }
                });
            }
            if let Some(thumb) = thumb_of(&parts, content, top) {
                let thumb = Thumb {
                    track: here(thumb.track),
                    top: thumb.top - r.loc.y as f64,
                    ..thumb
                };
                self.thumb_in(&mut c, &thumb, scale, p);
            }
            if let Some(button) = bottom_button(view, &parts, content) {
                // As the waiting panel's ↓ key.
                let lit = view.hover == Some(ChatHit::Bottom);
                let style = ButtonStyle::Plain;
                self.button(&mut c, "↓", here(button), (lit, false), style, scale, p);
            }
        }
        // The side questions right of the column, over the pinned bar's
        // ground: rows as a menu's, a long question cut short.
        if let Some(title) = parts.side_title {
            let size = small_font_size();
            let pad = (f64::from(PART_GAP) * scale) as f32;
            let (start, end) = phys(here(title), scale);
            let b = band(here(title), scale);
            self.text(
                &mut c,
                SIDES,
                size,
                start + pad,
                end - pad,
                b,
                scale,
                p.muted,
            );
            for (n, row) in &parts.side_rows {
                let row = here(*row);
                let lit = view.hover == Some(ChatHit::Side(*n));
                self.row_highlight(&mut c, row, (false, f32::from(lit)), scale, p);
                let (start, end) = phys(row, scale);
                let b = band(row, scale);
                self.text(
                    &mut c,
                    &view.sides[*n],
                    size,
                    start + pad,
                    end - pad,
                    b,
                    scale,
                    p.text,
                );
            }
        }
        rule(&mut c, parts.list.loc.y + parts.list.size.h);

        // The waiting panel: the agent's screen rows and the keys to answer.
        if let Some(panel) = parts.waiting {
            // The agent waits on the user, as its card on a feature page
            // says; a picker the user opened is a plain card.
            match view.picker.is_some() {
                true => cards::card_frame(&mut c, here(panel), scale, p),
                false => cards::waits_frame(&mut c, here(panel), scale, p),
            }
            if let Some((at, laid)) = &parts.card {
                let at = *at - r.loc;
                for (spot, what) in &laid.spots {
                    let row = Rectangle::new(spot.loc + at, spot.size);
                    match what {
                        Spot::Card(CardHit::Other) => {}
                        Spot::Card(hit) if view.hover == Some(ChatHit::Card(*hit)) => {
                            self.row_highlight(&mut c, row, (false, 1.0), scale, p);
                        }
                        Spot::Fold if view.hover == Some(ChatHit::AskFold) => {
                            self.row_highlight(&mut c, row, (false, 1.0), scale, p);
                        }
                        _ => {}
                    }
                }
                self.laid_bits(&mut c, view, (None, laid), (at, None), scale, p);
                let buttons = ask_buttons(view);
                let ready = view.card.as_ref().is_none_or(CardView::ready);
                for (hit, rect) in &parts.answers {
                    let label = (buttons.iter())
                        .find(|(h, _)| h == hit)
                        .map_or(ASK_MORE, |(_, l)| l);
                    let allows_once = |i: &usize| {
                        (view.ask.as_ref())
                            .and_then(|a| a.choices.get(*i))
                            .is_some_and(Choice::allows_once)
                    };
                    let style = match hit {
                        ChatHit::Answer(AskReply::Allow) => ButtonStyle::Primary,
                        ChatHit::Answer(AskReply::Choice(i)) if allows_once(i) => {
                            ButtonStyle::Primary
                        }
                        // Submit waits for every answer.
                        ChatHit::Card(CardHit::Go) if label == "Submit" && !ready => {
                            ButtonStyle::Off
                        }
                        ChatHit::Card(CardHit::Go) => ButtonStyle::Primary,
                        _ => ButtonStyle::Plain,
                    };
                    let lit = view.hover == Some(*hit);
                    self.button(&mut c, label, here(*rect), (lit, false), style, scale, p);
                }
            } else if let Some((at, laid)) = &parts.menu {
                let at = here(*at).loc;
                for (rect, spot) in &laid.spots {
                    if matches!(spot, Spot::Key(key) if view.hover == Some(ChatHit::Key(*key))) {
                        let rect = Rectangle::new(rect.loc + at, rect.size);
                        self.row_highlight(&mut c, rect, (false, 1.0), scale, p);
                    }
                }
                for (rect, bit) in &laid.bits {
                    let rect = Rectangle::new(rect.loc + at, rect.size);
                    self.chat_bit(&mut c, rect, bit, scale, p);
                }
            } else {
                let screen = view
                    .waiting
                    .as_deref()
                    .map_or(&[][..], |w| screen_rows(&w.rows));
                let n = (parts.rows.size.h / styled_row()) as usize;
                let area = here(parts.rows);
                let line = scale.round().max(1.0) as i32;
                let rows: Vec<StyledRow> = (screen[screen.len().saturating_sub(n)..].iter())
                    .enumerate()
                    .map(|(i, (text, styles))| {
                        if !is_rule_row(text) {
                            return (text.as_str(), styles.as_slice());
                        }
                        // The terminal's rule: a hairline, not a row of dashes.
                        let y = area.loc.y + i as i32 * styled_row() + styled_row() / 2;
                        let spot = Rectangle::new((area.loc.x, y).into(), (area.size.w, 1).into());
                        let (x, y, w, _) = rect_px(spot, scale);
                        c.fill(x as i32, y as i32, w as i32, line, p.border_variant);
                        ("", &[][..])
                    })
                    .collect();
                self.paint_styled_rows(&mut c, &rows, area, scale, p);
            }
            for (key, rect) in &parts.keys {
                let lit = view.hover == Some(ChatHit::Key(*key));
                self.button(
                    &mut c,
                    &key_label(*key),
                    here(*rect),
                    (lit, false),
                    ButtonStyle::Plain,
                    scale,
                    p,
                );
            }
        }

        // The reply box and Send, dimmed while there is nothing to send or
        // the agent is paused.
        let focused = view.focused && view.focus == ChatFocus::Composer;
        let hint = (view.suggestion.clone())
            .unwrap_or_else(|| format!("Reply to {}…", agent_name(&view.label)));
        // One card for the reply: a field's frame round the files, the
        // words and the row of buttons, ringed in the accent while it has
        // the keys.
        let reply = here(parts.reply);
        if focused {
            focus_ring(&mut c, reply, BUTTON_RADIUS, p.elevated, scale, p.accent);
        }
        self.field_box(&mut c, reply, scale, p);
        let composer = here(parts.composer);
        self.wrap_lines(&mut c, &view.draft, &hint, composer, focused, scale, p);
        for (i, (label, rect)) in view.attached.iter().zip(&parts.chips).enumerate() {
            let lit = view.hover == Some(ChatHit::Attached(i));
            self.chat_chip(&mut c, label, here(*rect), lit, scale, p);
        }
        if let Some(track) = parts.mode_track {
            let segments: Vec<(&str, Rect)> = (parts.modes.iter())
                .map(|(i, rect)| (view.modes[*i].as_str(), here(*rect)))
                .collect();
            let on = (view.mode.as_ref())
                .and_then(|now| parts.modes.iter().position(|(i, _)| view.modes[*i] == *now))
                .unwrap_or(usize::MAX);
            let hover = match view.hover {
                Some(ChatHit::Mode(m)) => parts.modes.iter().position(|(i, _)| *i == m),
                _ => None,
            };
            self.segmented(&mut c, here(track), &segments, on, hover, scale, p);
        }
        // The card's own buttons say their words on it, framed under the
        // pointer; Send, the one filled, dimmed while there is nothing to
        // send or the agent is paused.
        let auto = view.auto_approve.as_deref().map(auto_label);
        let buttons = [
            (parts.model, view.model.as_deref(), ChatHit::Model),
            (parts.effort, view.effort.as_deref(), ChatHit::Effort),
            (parts.auto, auto.as_deref(), ChatHit::AutoApprove),
            (Some(parts.attach), Some(ATTACH), ChatHit::Attach),
            (parts.compact, Some(COMPACT), ChatHit::Compact),
            (parts.sides, Some(SIDES), ChatHit::Sides),
        ];
        for (rect, label, hit) in buttons {
            if let (Some(rect), Some(label)) = (rect, label) {
                let lit = view.hover == Some(hit);
                // While the agent runs every tool unasked, it warns.
                let style = match hit {
                    ChatHit::AutoApprove if view.auto_approve.as_deref() == Some("on") => {
                        ButtonStyle::Danger
                    }
                    _ => ButtonStyle::Quiet,
                };
                self.button(&mut c, label, here(rect), (lit, false), style, scale, p);
            }
        }
        let empty = view.draft.text.trim().is_empty() && view.attached.is_empty();
        let style = match (view.held, view.paused || empty) {
            (true, _) => ButtonStyle::Quiet,
            (false, true) => ButtonStyle::Off,
            (false, false) => ButtonStyle::Primary,
        };
        let lit = view.hover == Some(ChatHit::Send);
        let label = send_label(view);
        if let Some(more) = parts.send_more {
            // One split button: the whole pill drawn into each half, so
            // the outer corners round and the seam stays straight, each
            // half lit on its own, a thin rule between them.
            let (send, more) = (here(parts.send), here(more));
            let whole_w = more.loc.x + more.size.w - send.loc.x;
            let whole = rect(send.loc.x, send.loc.y, whole_w, send.size.h);
            let (x, y, _, h) = rect_px(whole, scale);
            let (sx, ex) = (x.round() as i32, rect_px(more, scale).0.round() as i32);
            let end = rect_px(whole, scale).2.round() as i32 + sx;
            let lit_more = view.hover == Some(ChatHit::SendMore);
            for (from, to, lit) in [(sx, ex, lit), (ex, end, lit_more)] {
                c.clipped(
                    from,
                    y.floor() as i32,
                    to - from,
                    h.ceil() as i32 + 1,
                    |c| {
                        self.button(c, "", whole, (lit, false), style, scale, p);
                    },
                );
            }
            let ink = match style {
                ButtonStyle::Primary => p.on_accent,
                _ => p.muted,
            };
            let rule = match style {
                ButtonStyle::Primary => mix(p.accent, p.on_accent, 0.35),
                _ => p.border,
            };
            let inset = (h / 4.0).round() as i32;
            let b = (scale.round() as i32).max(1);
            c.fill(
                ex - b,
                y.round() as i32 + inset,
                b,
                h.round() as i32 - 2 * inset,
                rule,
            );
            self.centered(&mut c, label, font_size(), send, scale, ink);
            let s = scale as f32;
            icon_sdf(&mut c, more, scale, ink, |x, y| chevron_down(x, y, s));
        } else {
            self.button(
                &mut c,
                label,
                here(parts.send),
                (lit, false),
                style,
                scale,
                p,
            );
        }
        if let (Some(rect), Some(said)) = (parts.context, &view.context) {
            let (cx, cend) = phys(here(rect), scale);
            let b = band(here(rect), scale);
            let size = small_font_size();
            let ink = match view.context_over {
                true => p.warning,
                false => p.muted,
            };
            self.text(&mut c, said, size, cx, cend, b, scale, ink);
        }

        if let Some(slash) = &view.slash {
            let rows = (parts.slash.as_slice(), parts.slash_skip);
            self.chat_slash(&mut c, view, slash, rows, &here, scale, p);
        }

        let hints = chat_hints(view);
        let spots = hint_spots(&hints, here(parts.hints));
        let lit = match view.hover {
            Some(ChatHit::Hint(i)) => Some(i),
            _ => None,
        };
        self.hints(&mut c, &hints, &spots, lit, scale, p);
        c.into_buffer(true)
    }

    /// A file attached to the reply: a plain button's frame, its `label`
    /// cut short to leave room for the `CHIP_X` at its right end.
    fn chat_chip(
        &self,
        c: &mut Canvas,
        label: &str,
        rect: Rect,
        lit: bool,
        scale: f64,
        p: &Palette,
    ) {
        self.button(c, "", rect, (lit, false), ButtonStyle::Plain, scale, p);
        let (start, end) = phys(rect, scale);
        let pad = (f64::from(KEY_PAD) * scale) as f32;
        let size = font_size();
        let x_w = (width_in(CHIP_X, Face::Ui, size) as f64 * scale) as f32;
        let band = band(rect, scale);
        let x_at = end - pad - x_w;
        let label_end = x_at - pad / 2.0;
        self.text(c, label, size, start + pad, label_end, band, scale, p.text);
        self.text(c, CHIP_X, size, x_at, end, band, scale, p.placeholder);
    }

    /// The `/` menu in a box over the reply box, as the folder suggestions
    /// of the new project form: the picked row on the selected ground, the
    /// hovered one half way to it.
    #[allow(clippy::too_many_arguments)]
    fn chat_slash(
        &self,
        c: &mut Canvas,
        view: &ChatView,
        slash: &SlashView,
        (rows, skip): (&[Rect], usize),
        here: &dyn Fn(Rect) -> Rect,
        scale: f64,
        p: &Palette,
    ) {
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            return;
        };
        let edge = SLASH_BORDER;
        let frame = here(rect(
            first.loc.x - edge,
            first.loc.y - edge,
            first.size.w + 2 * edge,
            last.loc.y + last.size.h - first.loc.y + 2 * edge,
        ));
        // A popup as every menu's, its shadow round it.
        let panel = self.popup(frame.size, POPUP_RADIUS, scale, p);
        let px = |v: i32| (f64::from(v) * scale).round() as i32;
        let (x, y) = (px(frame.loc.x - SHADOW), px(frame.loc.y - SHADOW));
        let all = [0, 0, c.w, c.h];
        super::inbox::blit(c, &panel, x, y, all);
        let shown = slash.rows.iter().enumerate().skip(skip);
        for (row, (i, (name, about))) in rows.iter().zip(shown) {
            let row = here(*row);
            let lit = view.hover == Some(ChatHit::Command(slash.first + i));
            self.row_highlight(c, row, (i == slash.picked, f32::from(lit)), scale, p);
            let (start, end) = phys(row, scale);
            let pad = (f64::from(PART_GAP) * scale) as f32;
            let band = band(row, scale);
            let size = small_font_size();
            let after = self.text(c, name, size, start + pad, end - pad, band, scale, p.text);
            if !about.is_empty() {
                let x = after + 2.0 * pad;
                self.text(c, about, size, x, end - pad, band, scale, p.placeholder);
            }
        }
    }

    /// Row `i`, laid out as `laid`, with its `(0, 0)` at `at`: on the
    /// selected ground when picked, the element's when hovered and a press
    /// does something on it (words don't light up).
    #[allow(clippy::too_many_arguments)]
    fn chat_item(
        &self,
        c: &mut Canvas,
        view: &ChatView,
        (i, laid): (usize, &Laid),
        (at, pick): (Point<i32, Logical>, Picked),
        w: i32,
        scale: f64,
        p: &Palette,
    ) {
        let hovered = !laid.spots.is_empty()
            && matches!(
                view.hover,
                Some(ChatHit::Item(j) | ChatHit::Fold(j) | ChatHit::Path(j) | ChatHit::ShowAll(j))
                    if j == i
            );
        // As wide as the column, or as a table reaching out of it.
        let (left, right) = (laid.bits.iter()).fold((0, w), |(l, r), (b, _)| {
            (l.min(b.loc.x), r.max(b.loc.x + b.size.w))
        });
        let ground = rect(
            at.x + left - ROW_INSET,
            at.y - STEP_GAP / 2,
            right - left + 2 * ROW_INSET,
            laid.h + STEP_GAP,
        );
        let hover = if hovered { 1.0 } else { 0.0 };
        self.row_highlight(c, ground, (view.picked == Some(i), hover), scale, p);
        self.laid_bits(c, view, (Some(i), laid), (at, pick), scale, p);
    }

    /// `laid`'s bits with its `(0, 0)` at `at`: of row `item`, or the
    /// asking card's (`None`), each code block's Copy lit while the pointer
    /// is on it (`ChatHit::CopyCode`); the ground of what `pick` selected
    /// under its words.
    fn laid_bits(
        &self,
        c: &mut Canvas,
        view: &ChatView,
        (item, laid): (Option<usize>, &Laid),
        (at, pick): (Point<i32, Logical>, Picked),
        scale: f64,
        p: &Palette,
    ) {
        let mut code = 0;
        let mut line = pick.map_or(0, |(first, _)| first);
        for (rect, bit) in &laid.bits {
            let rect = Rectangle::new(rect.loc + at, rect.size);
            if let Bit::Doc(piece) = bit
                && let Some(text) = doc_text(piece)
            {
                if let Some((_, (from, to))) = pick
                    && (from.line..=to.line).contains(&line)
                {
                    let start = if line == from.line { from.ch } else { 0 };
                    let end = if line == to.line {
                        to.ch
                    } else {
                        text.0.chars().count()
                    };
                    if start < end {
                        picked_ground(c, rect, text, start..end, scale, p);
                    }
                }
                line += 1;
            }
            match bit {
                Bit::Doc(DocPiece::CodeHead { lang, .. }) => {
                    let lit = view.hover == Some(ChatHit::CopyCode(item, code));
                    code += 1;
                    self.code_head(c, rect, lang, lit, scale, p);
                }
                // A step that runs blinks while its agent works; while it
                // waits, its node holds still in the colour of whose turn
                // it is.
                Bit::Node(NodeMark::Running) if !works(view) => {
                    let dot = match standing(view) {
                        Some(Standing::Yours) => Dot::Blocked,
                        _ => Dot::Idle,
                    };
                    status_dot(c, centred_dot(rect), dot, scale, p);
                }
                bit => self.chat_bit(c, rect, bit, scale, p),
            }
        }
    }

    fn chat_bit(&self, c: &mut Canvas, rect: Rect, bit: &Bit, scale: f64, p: &Palette) {
        let s = scale as f32;
        let ((x, end), b) = (phys(rect, scale), band(rect, scale));
        match bit {
            Bit::Bubble => cards::your_words(c, rect, cards::comment_ground(p), scale, p),
            Bit::Card => cards::card_frame(c, rect, scale, p),
            Bit::Doc(piece) => self.doc_piece(c, rect, piece, scale, p),
            Bit::Fold(open) => icon_sdf(c, rect, scale, p.muted, |x, y| match open {
                true => chevron_down(x, y, s),
                false => chevron_side(false, x, y, s),
            }),
            Bit::Label {
                text,
                face,
                size,
                mark,
                centred,
            } => {
                let color = mark.color(p);
                match (face, centred) {
                    (_, true) => self.centered(c, text, *size, rect, scale, color),
                    (Face::Bold, _) => {
                        self.bold_text(c, text, *size, x, end, b, scale, color);
                    }
                    (Face::Mono | Face::MonoBold, _) => {
                        self.mono_text(c, text, *size, x, end, b, scale, color);
                    }
                    (face @ (Face::Ui | Face::Italic), _) => {
                        self.face_text(*face, c, text, *size, x, end, b, scale, color);
                    }
                }
            }
            Bit::Diff(side, text) => {
                let (x, y, w, h) = rect_px(rect, scale);
                let tone = match side {
                    DiffSide::Added => Some(p.success),
                    DiffSide::Removed => Some(p.error),
                    DiffSide::Context => None,
                };
                if let Some(tone) = tone {
                    let (x, y, w, h) = (x as i32, y as i32, w as i32, h as i32);
                    c.fill(x, y, w, h, mix(p.elevated, tone, DIFF_TINT));
                    c.fill(x, y, (DIFF_BAR as f32 * s).round() as i32, h, tone);
                }
                let tx = x + (DIFF_INSET as f32 * s).round();
                let size = Font::Small.size();
                self.mono_text(c, text, size, tx, x + w, b, scale, p.text);
            }
            Bit::Node(NodeMark::Ok) => status_dot(c, centred_dot(rect), Dot::Unknown, scale, p),
            Bit::Node(NodeMark::Failed) => status_dot(c, centred_dot(rect), Dot::Failed, scale, p),
            Bit::Running
            | Bit::Node(NodeMark::Running)
            | Bit::Group
            | Bit::Spinner
            | Bit::Clock => {}
            Bit::Picked => self.row_highlight(c, rect, (true, 0.0), scale, p),
            Bit::Check => icon_sdf(c, rect, scale, p.success, |x, y| check(x, y, s)),
            Bit::Radio(on) => _ = self.radio(c, rect, *on, scale, p),
            Bit::Checkbox(on) => {
                let state = if *on { Check::On } else { Check::Off };
                // Never lit itself: its row is (as the quit dialog's).
                self.checkbox(c, rect, state, false, scale, p);
            }
            Bit::Field(line, focused) => {
                self.wrap_field(c, line, OTHER_HINT, rect, *focused, scale, p);
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::chat::{DiffLine, ToolOut};
    use crate::chrome::{Theme, inside};

    /// A chat of each kind of item, in a pane at `(200, 60)`.
    pub(in crate::chrome) fn items() -> Arc<Vec<Item>> {
        let tool = |id: &str, name: &str, gist: &str, out: Option<&str>| Item::Tool {
            id: id.into(),
            name: name.into(),
            gist: gist.into(),
            input: gist.into(),
            output: out.map(|text| ToolOut {
                text: text.into(),
                failed: false,
                ms: Some(4100),
            }),
        };
        let diff = |side, text: &str| DiffLine {
            side,
            text: text.into(),
        };
        Arc::new(vec![
            Item::User {
                id: "u1".into(),
                at: None,
                text: "Add a retry to the upload client".into(),
            },
            Item::Assistant {
                id: "a1".into(),
                at: None,
                blocks: Arc::new(crate::text::markdown::blocks(
                    "I'll read the client first, then wrap `send` in a **retry**.",
                )),
            },
            tool("t1", "Read", "src/upload.rs", Some("fn upload() {}\n")),
            Item::Thinking {
                id: "th".into(),
                text: "The client posts once; a retry with backoff fits here.".into(),
            },
            Item::Edit {
                id: "e1".into(),
                path: "src/upload.rs".into(),
                diff: vec![
                    diff(
                        DiffSide::Context,
                        "fn upload(client: &Client) -> Result<()> {",
                    ),
                    diff(
                        DiffSide::Removed,
                        "    let resp = client.post(url).send()?;",
                    ),
                    diff(
                        DiffSide::Added,
                        "    let resp = retry(3, || client.post(url).send())?;",
                    ),
                    diff(DiffSide::Context, "}"),
                ],
                output: Some(ToolOut {
                    text: String::new(),
                    failed: false,
                    ms: None,
                }),
            },
            tool(
                "t2",
                "Bash",
                "cargo test upload",
                Some("running 4 tests\ntest upload::retries ... ok\ntest result: ok. 4 passed"),
            ),
            tool(
                "t3",
                "Bash",
                "cargo clippy --all-targets -- -D warnings",
                None,
            ),
            Item::Note {
                id: "n1".into(),
                text: "Compacted the chat".into(),
            },
            Item::Assistant {
                id: "a2".into(),
                at: None,
                blocks: Arc::new(crate::text::markdown::blocks(
                    "Done. Retries 3 times with **backoff**:\n\n- 100 ms\n- 200 ms\n- 400 ms",
                )),
            },
        ])
    }

    pub(crate) fn view() -> ChatView {
        ChatView {
            rect: Rectangle::new((200, 60).into(), (640, 760).into()),
            label: "claude · api".into(),
            pick: None,
            cwd: None,
            status: AgentStatus::Working,
            paused: false,
            reading: Reading::Read,
            items: items(),
            unfolded: ["t2", "e1"].into_iter().map(String::from).collect(),
            picked: None,
            top: 0.0,
            pin_hid: 0,
            focus: ChatFocus::List,
            focused: true,
            draft: Line::default(),
            waiting: None,
            suggestion: None,
            hints: crate::chat::footer(ChatFocus::List, true, false, false, false, None),
            earlier: None,
            hover: None,
            running: Vec::new(),
            ask: None,
            since: Some(1_000),
            slash: None,
            attached: Vec::new(),
            modes: Vec::new(),
            mode: None,
            model: None,
            effort: None,
            auto_approve: None,
            zoomed: false,
            context: None,
            context_over: false,
            compact: false,
            compact_first: false,
            held: false,
            sides: Vec::new(),
            card: None,
            picker: None,
        }
    }

    /// A pane's screen rows of an approval menu, as herdr gives them.
    pub(in crate::chrome) fn screen() -> Arc<Waiting> {
        let ansi = "\x1b[1mBash command\x1b[0m\n\n  rm -rf target\n\n\x1b[33mDo you want to proceed?\x1b[0m\n\x1b[36m❯ 1. Yes\x1b[0m\n  2. Yes, and don't ask again\n  3. No\n\n\n";
        Arc::new(Waiting::of(crate::panes::scrollback::parse_ansi(ansi)))
    }

    /// Claude Code asking the second of its questions, as herdr reads the
    /// screen: the current tab in reverse.
    pub(in crate::chrome) fn question() -> Arc<Waiting> {
        let ansi = "←  ☒ Size  \x1b[7m☐ Where\x1b[27m  ✔ Submit  →\n\n\x1b[1mWhere should the size be changed from? The switcher has rows for it already, keys are quicker.\x1b[0m\n\n❯ 1. Switcher\n     Rows 'Bigger UI', 'Smaller UI' and 'Reset UI size' in the switcher, in steps of 10%.\n  2. Keys\n     Prefix keys only.\n  3. Type something.\n\nEnter to select · Tab/Arrow keys to navigate · Esc to cancel\n";
        Arc::new(Waiting::of(crate::panes::scrollback::parse_ansi(ansi)))
    }

    /// Claude asking three questions on its card: a size (one pick, with
    /// descriptions), where (one pick), and fruits (several).
    pub(in crate::chrome) fn question_ask() -> PendingAsk {
        use crate::chat::live::QuestionOption;
        let q = |header: &str, text: &str, options: &[(&str, &str)], multi| Question {
            question: text.into(),
            header: header.into(),
            options: (options.iter())
                .map(|(label, description)| QuestionOption {
                    label: (*label).into(),
                    description: (*description).into(),
                })
                .collect(),
            multi,
        };
        PendingAsk {
            ask: "q3".into(),
            tool: "AskUserQuestion".into(),
            gist: String::new(),
            input: String::new(),
            questions: vec![
                q(
                    "Size",
                    "How should the UI grow? The switcher has rows for it already, keys are quicker.",
                    &[
                        (
                            "Switcher rows + keys (Recommended)",
                            "Rows 'Bigger UI', 'Smaller UI' and 'Reset UI size', in steps of 10%, plus Prefix keys.",
                        ),
                        ("Switcher rows only", "Only the three rows, no new keys."),
                        ("Keys only", ""),
                    ],
                    false,
                ),
                q(
                    "",
                    "Where should it be saved?",
                    &[("config.toml", ""), ("state.json", "")],
                    false,
                ),
                q(
                    "Fruits",
                    "Which fruits do you want? Pick all that apply.",
                    &[
                        ("Apple", "Crisp and sweet"),
                        ("Banana", "Soft"),
                        ("Grape", "In bunches"),
                    ],
                    true,
                ),
            ],
            choices: Vec::new(),
            plan: false,
            tui_prompts: false,
            since: std::time::Instant::now(),
        }
    }

    /// Claude Code asking a question of several picks, as herdr read the
    /// user's screen: an edge at the end of every row, its arrow on the
    /// user's own answer.
    pub(in crate::chrome) fn ticks() -> Arc<Waiting> {
        let rule = "─".repeat(50);
        let rows = [
            "←  ☒ Languages  ☐ Fruits  ☐ Places  ✔ Submit  →".to_owned(),
            String::new(),
            "\x1b[1mWhich languages do you write code in? Pick all that apply.\x1b[0m".to_owned(),
            String::new(),
            "  1. [ ] Rust".to_owned(),
            "     Systems code".to_owned(),
            "  2. [✔] Python".to_owned(),
            "     Scripts and tooling".to_owned(),
            "❯ 3. [ ] Type something".to_owned(),
            "     Next".to_owned(),
            rule,
            "  4. Chat about this".to_owned(),
            String::new(),
        ];
        let ansi: String = rows.iter().map(|row| format!("{row:<70}│\n")).collect();
        Arc::new(Waiting::of(crate::panes::scrollback::parse_ansi(&ansi)))
    }

    fn middle(r: Rect) -> Point<f64, Logical> {
        (
            r.loc.x as f64 + r.size.w as f64 / 2.0,
            r.loc.y as f64 + r.size.h as f64 / 2.0,
        )
            .into()
    }

    /// Where item `i` of `view` is, in output coordinates.
    fn item_rect(view: &ChatView, i: usize) -> Rect {
        let parts = parts(view);
        let (items, content) = stacked(view, parts.column.1);
        let top = top_of(view, content, parts.list.size.h);
        let (y, laid) = &items[i];
        rect(
            parts.column.0,
            parts.list.loc.y + y - top,
            parts.column.1,
            laid.h,
        )
    }

    #[test]
    fn the_parts_stack_in_the_pane_and_the_reply_box_grows() {
        let v = view();
        let p = parts(&v);
        for part in [p.list, p.composer, p.send, p.hints] {
            assert!(inside(v.rect, part), "{part:?}");
        }
        // The pane bar heads it: the list starts at the top.
        assert_eq!(p.list.loc.y, v.rect.loc.y);
        assert!(p.list.loc.y + p.list.size.h < p.composer.loc.y);
        assert!(p.composer.loc.y + p.composer.size.h < p.hints.loc.y);
        // One card holds the words and, under them, Send at its right end.
        for part in [p.composer, p.send, p.attach] {
            assert!(inside(p.reply, part), "{part:?}");
        }
        assert!(p.send.loc.y >= p.composer.loc.y + p.composer.size.h);
        let right = |r: Rect| r.loc.x + r.size.w;
        assert!(right(p.send) < right(p.reply) && right(p.attach) < p.send.loc.x);
        // A press between its buttons goes to the words.
        let gap = Point::from((
            (p.attach.loc.x + p.attach.size.w + 2) as f64,
            middle(p.send).y,
        ));
        assert_eq!(chat_layout(&v).hit(gap), Some(ChatHit::Composer));
        assert!(p.waiting.is_none() && p.keys.is_empty());
        // Lines written make it taller, the list shorter.
        let mut long = v.clone();
        long.draft = Line {
            text: "one\ntwo\nthree".into(),
            ..Line::default()
        };
        let q = parts(&long);
        assert!(q.composer.size.h > p.composer.size.h);
        assert!(q.list.size.h < p.list.size.h);
        // Send stays at the card's bottom, right under the words.
        assert_eq!(q.send.loc.y, q.composer.loc.y + q.composer.size.h);
        assert_eq!(q.send.loc.y, p.send.loc.y);
    }

    #[test]
    fn the_waiting_panel_holds_the_screen_rows_and_the_keys() {
        let mut v = view();
        // No menu on it: a prompt asking for a word.
        let ansi = "\x1b[1mTrust this folder?\x1b[0m\n\n  /home/u/api\n\n  Type yes or no\n\n\n";
        let rows = crate::panes::scrollback::parse_ansi(ansi);
        v.waiting = Some(Arc::new(Waiting::of(rows)));
        let p = parts(&v);
        let panel = p.waiting.expect("a waiting panel");
        assert!(p.menu.is_none());
        assert!(panel.loc.y > p.list.loc.y + p.list.size.h);
        assert!(panel.loc.y + panel.size.h < p.composer.loc.y);
        // The rows up to the last with words on them.
        let shown = screen_rows(&v.waiting.as_deref().unwrap().rows);
        assert_eq!(shown.last().unwrap().0.trim(), "Type yes or no");
        assert_eq!(p.rows.size.h, shown.len() as i32 * styled_row());
        assert_eq!(p.keys.len(), WAIT_KEYS.len());
        for (_, key) in &p.keys {
            assert!(inside(panel, *key));
        }
        let layout = chat_layout(&v);
        let (esc, enter) = (p.keys[0].1, p.keys[6].1);
        assert_eq!(layout.hit(middle(esc)), Some(ChatHit::Key(WaitKey::Esc)));
        assert_eq!(
            layout.hit(middle(enter)),
            Some(ChatHit::Key(WaitKey::Enter))
        );
        assert_eq!(
            layout.hit(middle(p.keys[2].1)),
            Some(ChatHit::Key(WaitKey::Digit(2)))
        );
        // A short pane: the rows give way, but keep three; then the list
        // gives way.
        v.rect.size.h = 260;
        let p = parts(&v);
        assert_eq!(p.rows.size.h, 3 * styled_row(), "{:?}", p.list);
        assert!(p.list.size.h < 3 * card_row(), "{:?}", p.list);
        // Too narrow for all keys: those that fit.
        v.rect.size.w = 260;
        let p = parts(&v);
        assert!(!p.keys.is_empty() && p.keys.len() < WAIT_KEYS.len());
        assert!(
            p.keys
                .iter()
                .all(|(_, key)| inside(p.waiting.unwrap(), *key))
        );
    }

    /// Antigravity's model menu as `chat::model_menu` reads it off its
    /// screen: its effort slider shows, the arrow on the second row.
    pub(in crate::chrome) fn model_menu() -> Arc<Menu> {
        let ansi = include_str!("../chat/fixtures/model_menu/agy.ansi");
        let screen = crate::chat::screen::Screen::parse(ansi);
        let m = crate::chat::model_menu::read(crate::ai_work::AgentKind::Antigravity, &screen);
        Arc::new(m.expect("its model menu"))
    }

    #[test]
    fn an_agents_model_menu_takes_the_waiting_panels_place_its_rows_to_click() {
        let mut v = view();
        v.picker = Some(model_menu());
        let p = parts(&v);
        let panel = p.waiting.expect("the menu's panel");
        let (at, laid) = p.menu.clone().expect("its rows");
        assert!(inside(panel, at));
        // Every row is a click, by its place; no numbers drawn.
        let rows: Vec<WaitKey> = (laid.spots.iter())
            .filter_map(|(_, spot)| match spot {
                Spot::Key(key) => Some(*key),
                _ => None,
            })
            .collect();
        assert_eq!(rows, (1..=8).map(WaitKey::Row).collect::<Vec<_>>());
        assert!(
            !laid
                .bits
                .iter()
                .any(|(_, bit)| matches!(bit, Bit::Label { text, .. } if text == "1."))
        );
        let layout = chat_layout(&v);
        let second = Rectangle::new(laid.spots[1].0.loc + at.loc, laid.spots[1].0.size);
        assert_eq!(
            layout.hit(middle(second)),
            Some(ChatHit::Key(WaitKey::Row(2)))
        );
        // Its effort moves with Left and Right.
        let keys: Vec<WaitKey> = p.keys.iter().map(|(key, _)| *key).collect();
        assert!(keys.contains(&WaitKey::Left) && keys.contains(&WaitKey::Enter));
        let mut plain = Menu::clone(v.picker.as_deref().unwrap());
        plain.sideways = false;
        v.picker = Some(Arc::new(plain));
        let keys: Vec<WaitKey> = parts(&v).keys.iter().map(|(key, _)| *key).collect();
        assert!(!keys.contains(&WaitKey::Left));
        // A short pane shows the rows round the arrow's.
        v.rect.size.h = 420;
        let (_, laid) = parts(&v).menu.expect("some rows");
        let shown: Vec<WaitKey> = (laid.spots.iter())
            .filter_map(|(_, spot)| match spot {
                Spot::Key(key) => Some(*key),
                _ => None,
            })
            .collect();
        assert!(
            shown.len() < 8 && shown.contains(&WaitKey::Row(2)),
            "{shown:?}"
        );
        // It goes before what the agent waits on.
        v.waiting = Some(screen());
        assert_eq!(
            parts(&v).menu.map(|(_, l)| l.spots.len()),
            Some(shown.len())
        );
    }

    #[test]
    fn a_menu_on_the_screen_shows_as_choices_to_press() {
        let mut v = view();
        v.waiting = Some(screen());
        let p = parts(&v);
        let panel = p.waiting.expect("a waiting panel");
        let (at, laid) = p.menu.clone().expect("the menu, not the rows");
        assert!(inside(panel, at));
        // Its choices are its buttons: no digit keys, no tab keys.
        let keys: Vec<WaitKey> = p.keys.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            keys,
            [WaitKey::Esc, WaitKey::Up, WaitKey::Down, WaitKey::Enter]
        );
        // A press on a choice presses its number.
        let choices: Vec<Rect> = (laid.spots.iter())
            .map(|(r, _)| Rectangle::new(r.loc + at.loc, r.size))
            .collect();
        assert_eq!(choices.len(), 3);
        let layout = chat_layout(&v);
        for (n, choice) in (1..).zip(&choices) {
            assert_eq!(
                layout.hit(middle(*choice)),
                Some(ChatHit::Key(WaitKey::Digit(n)))
            );
        }
        // The list above it still takes presses: its folds and links.
        let x = (p.column.0 + 20) as f64;
        assert!(
            (layout.list.loc.y..panel.loc.y)
                .any(|y| layout.hit(Point::from((x, y as f64))).is_some())
        );
        // The one under the arrow is lit, its words bold.
        assert!(
            laid.bits.iter().any(|(r, bit)| *bit == Bit::Picked
                && Rectangle::new(r.loc + at.loc, r.size) == choices[0])
        );
        let said = |text: &str| {
            (laid.bits.iter())
                .any(|(_, bit)| matches!(bit, Bit::Label { text: t, .. } if t == text))
        };
        assert!(said("Yes") && said("No") && said("2."));
        // A pane too short for it shows the screen's rows.
        v.rect.size.h = 260;
        assert!(parts(&v).menu.is_none());
    }

    #[test]
    fn a_menu_with_questions_shows_their_tabs_and_the_tab_keys() {
        let mut v = view();
        v.waiting = Some(question());
        let p = parts(&v);
        let (_, laid) = p.menu.expect("a menu");
        let keys: Vec<WaitKey> = p.keys.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, MENU_KEYS);
        let labels: Vec<&str> = (laid.bits.iter())
            .filter_map(|(_, bit)| match bit {
                Bit::Label { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Size",
                "Where",
                "Submit",
                "1.",
                "Switcher",
                "2.",
                "Keys",
                "3.",
                "Type something."
            ]
        );
    }

    #[test]
    fn attached_files_sit_in_rows_over_the_reply_box_and_take_presses() {
        let long = "a-name-so-long-it-takes-more-than-the-whole-width-of-the-chat.pdf".repeat(3);
        let v = ChatView {
            attached: vec!["src/a.rs".into(), long, "b.txt".into()],
            ..view()
        };
        let p = parts(&v);
        assert_eq!(p.chips.len(), 3);
        // The long one is cut to the width, on a row of its own.
        let (a, long, b) = (p.chips[0], p.chips[1], p.chips[2]);
        assert!(long.size.w <= p.column.1);
        assert!(a.loc.y < long.loc.y && long.loc.y < b.loc.y);
        assert!(b.loc.y + b.size.h <= p.composer.loc.y);
        assert!(p.list.loc.y + p.list.size.h < a.loc.y);
        // The chips and Attach are in the reply's card, Attach left of Send.
        assert!([a, long, b, p.attach].iter().all(|r| inside(p.reply, *r)));
        assert!(p.attach.loc.x + p.attach.size.w < p.send.loc.x);
        let layout = chat_layout(&v);
        assert_eq!(layout.hit(middle(p.attach)), Some(ChatHit::Attach));
        assert_eq!(layout.hit(middle(b)), Some(ChatHit::Attached(2)));
        // None attached: no row, the list reaches down to the reply box.
        let none = parts(&view());
        assert!(none.chips.is_empty());
        assert!(none.list.size.h > p.list.size.h);
    }

    #[test]
    fn the_slash_menu_hangs_over_the_reply_box_and_its_rows_take_presses() {
        let rows = (0..3).map(|i| (format!("/c{i}"), String::new())).collect();
        let v = ChatView {
            focus: ChatFocus::Composer,
            slash: Some(SlashView {
                rows,
                first: 5,
                picked: 0,
            }),
            ..view()
        };
        let p = parts(&v);
        assert_eq!(p.slash.len(), 3);
        let last = p.slash[2];
        assert!(last.loc.y + last.size.h <= p.composer.loc.y);
        let layout = chat_layout(&v);
        assert_eq!(layout.hit(middle(p.slash[0])), Some(ChatHit::Command(5)));
        assert_eq!(layout.hit(middle(last)), Some(ChatHit::Command(7)));
        assert_eq!(layout.hit(middle(p.composer)), Some(ChatHit::Composer));
        // A pane too short for its rows shows those that fit.
        let short = ChatView {
            rect: Rect::new(v.rect.loc, (v.rect.size.w, 150).into()),
            ..v
        };
        let p = parts(&short);
        assert!(p.slash.len() < 3);
        assert_eq!(p.slash_skip, 0, "the picked first row shows");
        let short = ChatView {
            slash: Some(SlashView {
                picked: 2,
                ..short.slash.clone().unwrap()
            }),
            ..short
        };
        let p = parts(&short);
        assert_eq!(p.slash_skip + p.slash.len(), 3, "the picked last row shows");
        let last = *p.slash.last().unwrap();
        assert_eq!(
            chat_layout(&short).hit(middle(last)),
            Some(ChatHit::Command(7))
        );
        assert!(p.slash.iter().all(|r| r.loc.y >= v.rect.loc.y));
    }

    #[test]
    fn the_modes_sit_under_the_reply_box_as_many_as_fit() {
        let modes: Vec<String> = ["Agent", "Plan", "Debug", "Ask"].map(String::from).into();
        let v = ChatView {
            modes: modes.clone(),
            ..view()
        };
        let (layout, p) = (chat_layout(&v), parts(&v));
        assert_eq!(p.modes.len(), 4);
        let track = p.mode_track.unwrap();
        assert!(track.loc.y >= layout.composer.loc.y + layout.composer.size.h);
        assert!(track.loc.y + track.size.h <= p.hints.loc.y);
        for (i, rect) in &p.modes {
            assert_eq!(layout.hit(middle(*rect)), Some(ChatHit::Mode(*i)));
            assert_eq!(
                chat_layout(&v).mode_at(middle(*rect)).map(|(m, _)| m),
                Some(*i)
            );
        }
        // No modes, no track; the card's row holds the rest.
        let plain = parts(&view());
        assert!(plain.mode_track.is_none());
        assert_eq!(plain.composer.loc.y, layout.composer.loc.y);
        // A narrow pane shows those that fit beside Attach and Send.
        let narrow = ChatView {
            rect: Rectangle::new((0, 0).into(), (300, 500).into()),
            modes,
            ..view()
        };
        let shown = parts(&narrow).modes.len();
        assert!((1..4).contains(&shown), "{shown}");
    }

    #[test]
    fn side_questions_list_right_of_the_column_else_behind_a_button() {
        let sides: Vec<String> = ["why blue?", "why red?"].map(String::from).into();
        // A wide pane: listed right of the column, the latest first.
        let wide = ChatView {
            rect: Rectangle::new((0, 0).into(), (1500, 760).into()),
            sides: sides.clone(),
            ..view()
        };
        let (layout, p) = (chat_layout(&wide), parts(&wide));
        assert!(p.sides.is_none());
        let rows: Vec<usize> = p.side_rows.iter().map(|(n, _)| *n).collect();
        assert_eq!(rows, [1, 0]);
        let (_, first) = p.side_rows[0];
        assert!(first.loc.x >= p.column.0 + p.column.1);
        assert!(first.loc.x + first.size.w <= p.bar_x);
        assert_eq!(layout.hit(middle(first)), Some(ChatHit::Side(1)));
        // Tables reach out no further than the list.
        assert!(p.column.0 + p.column.1 + reach(&wide, p.column.1) <= first.loc.x);
        // A narrow one: its button under the reply box.
        let narrow = ChatView { sides, ..view() };
        let (layout, p) = (chat_layout(&narrow), parts(&narrow));
        assert!(p.side_rows.is_empty());
        let button = p.sides.expect("its button");
        assert_eq!(layout.hit(middle(button)), Some(ChatHit::Sides));
        assert_eq!(chat_layout(&narrow).sides_at(middle(button)), Some(button));
        // None asked: neither.
        let none = parts(&view());
        assert!(none.sides.is_none() && none.side_rows.is_empty());
        // Asked before the agent's first message: its card shows, not the
        // start's placeholder.
        let side = crate::chat::btw::Side::new("why?", 1);
        let early = ChatView {
            reading: Reading::Missing(NOT_YET.into()),
            status: AgentStatus::Idle,
            items: crate::chat::btw::with_sides(&Arc::new(Vec::new()), &[side]),
            ..view()
        };
        assert!(message(&early).is_none());
        let empty = ChatView {
            reading: Reading::Missing(NOT_YET.into()),
            status: AgentStatus::Idle,
            items: Arc::new(Vec::new()),
            ..view()
        };
        assert!(matches!(message(&empty), Some(Say::Start)));
        // A chat not found: its side card shows in the problem's place.
        let lost = ChatView {
            reading: Reading::Missing(crate::chat::source::NOT_FOUND.into()),
            ..early
        };
        assert!(message(&lost).is_none());
    }

    #[test]
    fn the_models_button_sits_right_of_the_modes() {
        let v = ChatView {
            modes: ["Auto", "Manual", "Edits", "Plan"].map(String::from).into(),
            model: Some("Opus 5.5".into()),
            ..view()
        };
        let (layout, p) = (chat_layout(&v), parts(&v));
        let model = p.model.expect("its button");
        assert_eq!(layout.hit(middle(model)), Some(ChatHit::Model));
        assert_eq!(chat_layout(&v).model_at(middle(model)), Some(model));
        let track = p.mode_track.unwrap();
        assert!(track.loc.x + track.size.w <= model.loc.x);
        assert_eq!(model.loc.y, track.loc.y);
        assert!(model.loc.y >= layout.composer.loc.y + layout.composer.size.h);
        // Alone, without modes, it starts the card's row.
        let alone = ChatView {
            model: Some("Model".into()),
            ..view()
        };
        let model = parts(&alone).model.expect("its button");
        assert_eq!(model.loc.x, parts(&alone).reply.loc.x + PART_GAP / 2);
    }

    /// The chats to check what the pointer is shown against what a press
    /// hits: each part they can show.
    fn every_chat() -> Vec<ChatView> {
        let mut out = vec![view()];
        let mut v = view();
        v.waiting = Some(screen());
        out.push(v.clone());
        v.waiting = Some(question());
        out.push(v);
        let mut v = view();
        v.waiting = Some(screen());
        v.ask = Some(question_ask());
        v.card = Some(CardView {
            answered: vec![false; 3],
            ..CardView::default()
        });
        out.push(v);
        for ask in [ask(), plan_ask()] {
            let mut v = view();
            v.ask = Some(ask);
            out.push(v);
        }
        out.push(ChatView {
            focus: ChatFocus::Composer,
            slash: Some(SlashView {
                rows: (0..3).map(|i| (format!("/c{i}"), String::new())).collect(),
                first: 5,
                picked: 0,
            }),
            attached: vec!["src/a.rs".into(), "b.txt".into()],
            ..view()
        });
        out.push(ChatView {
            rect: Rectangle::new((200, 60).into(), (1800, 760).into()),
            modes: ["Auto", "Manual", "Edits", "Plan"].map(String::from).into(),
            model: Some("Opus 5.5".into()),
            effort: Some("High".into()),
            context_over: false,
            compact: true,
            compact_first: false,
            held: false,
            context: Some("84k / 1M".into()),
            sides: vec!["Why?".into(), "And then?".into()],
            earlier: Some(false),
            ..view()
        });
        out.push(ChatView {
            rect: Rectangle::new((200, 60).into(), (640, 760).into()),
            sides: vec!["Why?".into()],
            ..view()
        });
        // Scrolled to the middle, and stuck to the end, of a short pane.
        for top in [400.0, 1e9] {
            out.push(ChatView {
                rect: Rectangle::new((200, 60).into(), (640, 360).into()),
                top,
                ..view()
            });
        }
        let mut lost = view();
        lost.reading = Reading::Failed("gone".into());
        out.push(lost);
        out
    }

    /// What the debug outlines show can be pressed (`ChatLayout::controls`)
    /// takes a press at its centre (ADR 0007).
    #[test]
    fn every_chat_control_takes_a_press() {
        for v in every_chat() {
            let layout = chat_layout(&v);
            let controls = layout.controls();
            assert!(!controls.is_empty());
            for rect in &controls {
                assert!(
                    layout.hit(middle(*rect)).is_some(),
                    "{rect:?} takes no press in {:?}",
                    v.rect
                );
            }
            // And what takes a press is outlined (the scrollbar reaches
            // past its track).
            let r = v.rect;
            for y in (r.loc.y..r.loc.y + r.size.h).step_by(3) {
                for x in (r.loc.x..r.loc.x + r.size.w).step_by(3) {
                    let pos = Point::from((x as f64, y as f64));
                    let Some(hit) = layout.hit(pos) else { continue };
                    let outlined = controls.iter().any(|c| c.to_f64().contains(pos));
                    assert!(
                        outlined || hit == ChatHit::Scrollbar,
                        "{hit:?} at {x},{y} isn't outlined in {:?}",
                        v.rect
                    );
                }
            }
        }
    }

    #[test]
    fn send_is_split_with_its_other_way_for_an_agent_that_compacts() {
        let mut v = view();
        assert!(chat_layout(&v).parts.send_more.is_none());
        v.compact = true;
        v.compact_first = true;
        let layout = chat_layout(&v);
        let more = layout.parts.send_more.expect("a ▾ right of Send");
        assert!(layout.send.loc.x + layout.send.size.w < more.loc.x);
        assert_eq!(layout.hit(middle(more)), Some(ChatHit::SendMore));
        assert_eq!(layout.hit(middle(layout.send)), Some(ChatHit::Send));
        assert!(layout.controls().contains(&more));
        assert_eq!(send_label(&v), "Compact and send");
        // Wider than Send, for its words.
        assert!(layout.send.size.w > button_width("Send"));
        // While a reply waits for the compact: Take back, and no ▾.
        v.held = true;
        assert!(chat_layout(&v).parts.send_more.is_none());
        assert_eq!(send_label(&v), "Take back");
    }

    #[test]
    fn presses_find_the_part_they_are_on() {
        let v = view();
        let layout = chat_layout(&v);
        assert_eq!(layout.hit(middle(layout.send)), Some(ChatHit::Send));
        assert_eq!(layout.hit(middle(layout.composer)), Some(ChatHit::Composer));
        // The user's words: the item. A steps row: its fold.
        assert_eq!(layout.hit(middle(item_rect(&v, 0))), Some(ChatHit::Item(0)));
        let steps = item_rect(&v, 2);
        let row = |r: Rect, x: i32| {
            Point::from(((r.loc.x + x) as f64, (r.loc.y + card_row() / 2) as f64))
        };
        assert_eq!(layout.hit(row(steps, 4)), Some(ChatHit::Fold(2)));
        // An edit's path, right of its name, opens the file.
        let edit = item_rect(&v, 3);
        let name = width_in("Edit", Face::Bold, font_size()).ceil() as i32;
        let on_path = CHEVRON_WIDTH + name + CARD_GAP + 4;
        assert_eq!(layout.hit(row(edit, on_path)), Some(ChatHit::Path(3)));
        // Its unfolded change is the item, not its fold.
        let low = Point::from((middle(edit).x, (edit.loc.y + edit.size.h - 4) as f64));
        assert_eq!(layout.hit(low), Some(ChatHit::Item(3)));
        // Between two items: nothing.
        let gap = Point::from((middle(edit).x, (edit.loc.y + edit.size.h + 2) as f64));
        assert_eq!(layout.hit(gap), None);
    }

    #[test]
    fn a_long_output_is_cut_with_a_show_all() {
        let mut v = view();
        let text: String = (0..250).map(|i| format!("line {i}\n")).collect();
        let long = Item::Tool {
            id: "long".into(),
            name: "Bash".into(),
            gist: "seq 250".into(),
            input: String::new(),
            output: Some(ToolOut {
                text,
                failed: false,
                ms: None,
            }),
        };
        v.items = Arc::new(vec![long]);
        v.unfolded = ["long".to_owned(), rows::steps_key("long")].into();
        let laid = laid(&v.items[0], (500, 0), 0, &v.unfolded, None);
        let code = laid
            .bits
            .iter()
            .filter(|(_, b)| matches!(b, Bit::Doc(DocPiece::CodeLine(..))));
        assert_eq!(code.count(), CHAT_CUT);
        let (spot, _) = laid
            .spots
            .iter()
            .find(|(_, s)| *s == Spot::ShowAll)
            .expect("Show all");
        assert!(
            laid.bits.iter().any(
                |(_, b)| matches!(b, Bit::Label { text, .. } if text == "Show all (250 lines)")
            )
        );
        assert_eq!(spot.loc.y + spot.size.h, laid.h);
        // Pressed where the list shows it: in its open steps, row 1.
        let mut parts_v = v.clone();
        parts_v.top = f64::MAX;
        // No working row under it.
        parts_v.status = AgentStatus::Idle;
        let layout = chat_layout(&parts_v);
        let list = layout.list;
        let p = parts(&parts_v);
        let (shown, _) = stacked(&parts_v, p.column.1);
        let (spot, _) = (shown[1].1.spots.iter())
            .find(|(_, s)| *s == Spot::ShowAll)
            .expect("Show all in the list");
        let at = Point::from((
            (p.column.0 + spot.loc.x + 4) as f64,
            (list.loc.y + list.size.h - PART_GAP - 4) as f64,
        ));
        assert_eq!(layout.hit(at), Some(ChatHit::ShowAll(1)));
    }

    /// A code block in the agent's words has "Copy" on its head, which
    /// copies its lines; a tool's output has no head.
    #[test]
    fn a_code_blocks_copy_copies_its_lines() {
        let mut v = view();
        let md = "Run:\n\n```sh\ncargo build\ncargo test\n```\n\nThen:\n\n```\nls\n```\n";
        v.items = Arc::new(vec![Item::Assistant {
            id: "said".into(),
            at: None,
            blocks: Arc::new(crate::text::markdown::blocks(md)),
        }]);
        v.top = f64::MAX;
        v.status = AgentStatus::Idle;
        let layout = chat_layout(&v);
        let p = parts(&v);
        let (shown, _) = stacked(&v, p.column.1);
        let (top, said) = &shown[0];
        assert_eq!(said.codes, ["cargo build\ncargo test", "ls"]);
        let (spot, _) = (said.spots.iter())
            .find(|(_, s)| *s == Spot::Copy(1))
            .expect("the second block's Copy");
        let content = stacked(&v, p.column.1).1;
        let scrolled = top_of(&v, content, layout.list.size.h);
        let at = Point::from((
            (p.column.0 + spot.loc.x + spot.size.w / 2) as f64,
            (layout.list.loc.y + top + spot.loc.y + spot.size.h / 2 - scrolled) as f64,
        ));
        let hit = layout.hit(at);
        assert_eq!(hit, Some(ChatHit::CopyCode(Some(0), 1)));
        assert_eq!(chat_layout(&v).code(Some(0), 1).as_deref(), Some("ls"));

        let tool = Item::Tool {
            id: "t".into(),
            name: "Bash".into(),
            gist: "ls".into(),
            input: String::new(),
            output: Some(ToolOut {
                text: "a\nb\n".into(),
                failed: false,
                ms: None,
            }),
        };
        let open = ["t".to_owned(), rows::steps_key("t")].into();
        let ran = laid(&tool, (500, 0), 0, &open, None);
        assert!(ran.codes.is_empty());
        assert!(!ran.spots.iter().any(|(_, s)| matches!(s, Spot::Copy(_))));
    }

    /// The agent's words select from where the pointer pressed to where it
    /// went: a wrapped paragraph copies joined by spaces, a new paragraph
    /// on a line of its own, code by its lines; and the selection goes once
    /// the words under it change.
    #[test]
    fn the_words_select_with_the_pointer_and_copy() {
        let mut v = view();
        let long = "word ".repeat(60);
        let md = format!("{}\n\nNext one.\n\n```\nls -l\n```\n", long.trim_end());
        v.items = Arc::new(vec![Item::Assistant {
            id: "said".into(),
            at: None,
            blocks: Arc::new(crate::text::markdown::blocks(&md)),
        }]);
        v.top = 0.0;
        v.status = AgentStatus::Idle;
        let layout = chat_layout(&v);
        let p = parts(&v);
        let (shown, _) = stacked(&v, p.column.1);
        let lines = text_lines(&shown);
        assert!(lines.len() >= 4, "the paragraph wraps");
        assert!(lines[1].2, "its second line goes on its first");
        let last = lines.len() - 1;
        assert_eq!(lines[last].1.0, "ls -l");
        // The pointer on the first line's first char finds it.
        let (r, ..) = lines[0];
        let at = Point::from((
            f64::from(p.column.0 + r.loc.x) + 1.0,
            f64::from(layout.list.loc.y + shown[0].0 + r.loc.y + r.size.h / 2),
        ));
        assert_eq!(
            chat_layout(&v).text_at(at, false),
            Some(TextSpot { line: 0, ch: 0 })
        );
        let said = |s: TextSpot| chat_layout(&v).line_text(s.line).expect("a line");
        let (from, to) = (TextSpot { line: 0, ch: 0 }, TextSpot { line: last, ch: 2 });
        v.pick = Some(TextPick {
            anchor: to,
            cursor: from,
            said: [said(to), said(from)],
        });
        let text = chat_layout(&v)
            .picked_text(v.pick.as_ref())
            .expect("text selected");
        assert_eq!(text, format!("{}\nNext one.\nls", long.trim_end()));
        // A line saying something else now: nothing selected.
        v.pick.as_mut().expect("a pick").said[0] = "gone".into();
        assert_eq!(chat_layout(&v).picked_text(v.pick.as_ref()), None);
    }

    /// A link in the agent's words is pressed where it is drawn: its
    /// page's or its file's.
    #[test]
    fn a_link_in_the_words_is_pressed_where_it_is() {
        let mut v = view();
        let md = "See [the client](src/upload.rs#L12) and <https://x.y>.";
        v.items = Arc::new(vec![Item::Assistant {
            id: "said".into(),
            at: None,
            blocks: Arc::new(crate::text::markdown::blocks(md)),
        }]);
        v.top = f64::MAX;
        v.status = AgentStatus::Idle;
        let layout = chat_layout(&v);
        let p = parts(&v);
        let (shown, content) = stacked(&v, p.column.1);
        let (top, said) = &shown[0];
        assert_eq!(said.links, ["src/upload.rs#L12", "https://x.y"]);
        let scrolled = top_of(&v, content, layout.list.size.h);
        let at = |spot: &Rect, dx: i32| {
            Point::from((
                (p.column.0 + spot.loc.x + dx) as f64,
                (layout.list.loc.y + top + spot.loc.y + spot.size.h / 2 - scrolled) as f64,
            ))
        };
        let (spot, _) = (said.spots.iter())
            .find(|(_, s)| *s == Spot::Link(0))
            .expect("the first link");
        assert_eq!(layout.hit(at(spot, 2)), Some(ChatHit::Link(Some(0), 0)));
        // Off it, the words pick their item.
        assert_eq!(layout.hit(at(spot, -4)), Some(ChatHit::Item(0)));
        assert_eq!(
            chat_layout(&v).link(Some(0), 1).as_deref(),
            Some("https://x.y")
        );
    }

    #[test]
    fn a_cards_gist_stops_before_its_state() {
        let gist = "a very long command ".repeat(20);
        let item = Item::Tool {
            id: "g".into(),
            name: "Bash".into(),
            gist,
            input: String::new(),
            output: Some(ToolOut {
                text: String::new(),
                failed: true,
                ms: Some(1500),
            }),
        };
        let laid = laid(&item, (400, 0), 0, &HashSet::new(), None);
        let labels: Vec<(Rect, &str, Mark)> = (laid.bits.iter())
            .filter_map(|(r, b)| match b {
                Bit::Label { text, mark, .. } => Some((*r, text.as_str(), *mark)),
                _ => None,
            })
            .collect();
        let (gist, state) = (labels[1], labels[2]);
        assert_eq!(state.1, "failed · 1.5 s");
        assert_eq!(state.2, Mark::Failed);
        assert!(
            gist.0.loc.x + gist.0.size.w < state.0.loc.x,
            "{gist:?} {state:?}"
        );
        assert!(state.0.loc.x + state.0.size.w <= 400);
        // Folded: one row.
        assert_eq!(laid.h, card_row());
    }

    #[test]
    fn the_users_words_fill_the_column_and_a_folded_edit_shows_its_first_lines() {
        let v = view();
        let p = parts(&v);
        let (shown, _) = stacked(&v, p.column.1);
        let bubble = (shown[0].1.bits.iter())
            .find_map(|(r, b)| (*b == Bit::Bubble).then_some(*r))
            .expect("a bubble");
        assert_eq!((bubble.loc.x, bubble.size.w), (0, p.column.1));
        let diff: Vec<DiffLine> = (0..20)
            .map(|i| DiffLine {
                side: DiffSide::Added,
                text: format!("line {i}"),
            })
            .collect();
        let edit = Item::Edit {
            id: "big".into(),
            path: "/w/src/a.rs".into(),
            diff,
            output: None,
        };
        let cwd = Some(Path::new("/w"));
        let folded = laid(&edit, (500, 0), 0, &HashSet::new(), cwd);
        let lines = |l: &Laid| {
            (l.bits.iter())
                .filter(|(_, b)| matches!(b, Bit::Diff(..)))
                .count()
        };
        assert_eq!(lines(&folded), EDIT_PEEK);
        let more = (folded.bits.iter())
            .any(|(_, b)| matches!(b, Bit::Label { text, .. } if text == "12 more lines"));
        assert!(more);
        assert!(
            folded
                .spots
                .iter()
                .filter(|(_, s)| *s == Spot::Fold)
                .count()
                == 2
        );
        // Its path from the agent's folder.
        let path = (folded.bits.iter())
            .any(|(_, b)| matches!(b, Bit::Label { text, .. } if text == "src/a.rs"));
        assert!(path);
        let open = laid(&edit, (500, 0), 0, &HashSet::from(["big".to_owned()]), cwd);
        assert_eq!(lines(&open), 20);
    }

    #[test]
    fn a_plans_peek_leaves_out_a_code_block_cut_before_its_lines() {
        let mut text: String = (0..PLAN_PEEK).map(|i| format!("- step {i}\n")).collect();
        text.push_str("\n```mermaid\nflowchart LR\n  a --> b\n```\n");
        let plan = Item::Plan {
            id: "plan".into(),
            path: None,
            blocks: Arc::new(crate::text::markdown::blocks(&text)),
            text,
            output: None,
        };
        let folded = laid(&plan, (500, 0), 0, &HashSet::new(), None);
        let heads = (folded.bits.iter())
            .filter(|(_, b)| matches!(b, Bit::Doc(DocPiece::CodeHead { .. })))
            .count();
        assert_eq!(heads, 0);
    }

    #[test]
    fn a_plan_shows_on_its_card_cut_until_unfolded() {
        let text: String = (0..20).map(|i| format!("- step {i}\n")).collect();
        let plan = Item::Plan {
            id: "plan".into(),
            path: Some("/h/.claude/plans/x.md".into()),
            blocks: Arc::new(crate::text::markdown::blocks(&text)),
            text,
            output: None,
        };
        let lines = |l: &Laid| {
            (l.bits.iter())
                .filter(|(_, b)| matches!(b, Bit::Doc(DocPiece::Text { .. })))
                .count()
        };
        let link = |l: &Laid| {
            (l.bits.iter()).find_map(|(_, b)| match b {
                Bit::Label {
                    text,
                    mark: Mark::Link,
                    ..
                } => Some(text.clone()),
                _ => None,
            })
        };
        let card = |l: &Laid| {
            (l.bits.iter())
                .find_map(|(r, b)| (*b == Bit::Card).then_some(*r))
                .expect("a card")
        };
        let folded = laid(&plan, (500, 0), 0, &HashSet::new(), None);
        assert_eq!(lines(&folded), PLAN_PEEK);
        assert_eq!(
            link(&folded).as_deref(),
            Some("Show whole plan (8 more lines)")
        );
        // The head and the link fold it.
        assert_eq!(
            (folded.spots.iter())
                .filter(|(_, s)| *s == Spot::Fold)
                .count(),
            2
        );
        // Every line shown is on the card.
        let ground = card(&folded);
        assert!(
            (folded.bits.iter())
                .filter(|(_, b)| matches!(b, Bit::Doc(_)))
                .all(|(r, _)| r.loc.y + r.size.h <= ground.loc.y + ground.size.h)
        );
        let open = laid(
            &plan,
            (500, 0),
            0,
            &HashSet::from(["plan".to_owned()]),
            None,
        );
        assert_eq!(lines(&open), 20);
        assert_eq!(link(&open).as_deref(), Some("Show less"));
        assert!(card(&open).size.h > ground.size.h);
        // Folded or open, "Review" is beside the fold link, on its row.
        for l in [&folded, &open] {
            let spot = |want: Spot| (l.spots.iter()).rfind(|(_, s)| *s == want).map(|(r, _)| *r);
            let (fold, review) = (spot(Spot::Fold).unwrap(), spot(Spot::Review).unwrap());
            assert_eq!(fold.loc.y, review.loc.y);
            assert!(review.loc.x >= fold.loc.x + fold.size.w + LINK_GAP);
        }
        // A short plan has "Review" alone.
        let short = Item::Plan {
            id: "s".into(),
            path: None,
            blocks: Arc::new(crate::text::markdown::blocks("- one\n")),
            text: "- one\n".into(),
            output: None,
        };
        let s = laid(&short, (500, 0), 0, &HashSet::new(), None);
        assert_eq!(link(&s).as_deref(), Some(REVIEW_PLAN));
        assert!(s.spots.iter().any(|(_, sp)| *sp == Spot::Review));
    }

    #[test]
    fn a_subagents_prompt_shows_its_first_lines_till_unfolded() {
        let text = (0..10)
            .map(|i| format!("Line {i}"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let user = Item::User {
            id: "p".into(),
            at: None,
            text,
        };
        let lines = |l: &Laid| {
            (l.bits.iter())
                .filter(|(_, b)| matches!(b, Bit::Doc(DocPiece::Text { .. })))
                .count()
        };
        let none = HashSet::new();
        // The chat's own words show whole.
        assert_eq!(lines(&laid(&user, (500, 0), 0, &none, None)), 10);
        let folded = laid(&user, (500, 0), NEST, &none, None);
        assert_eq!(lines(&folded), PROMPT_PEEK);
        let more = (folded.bits.iter())
            .any(|(_, b)| matches!(b, Bit::Label { text, .. } if text == "7 more lines"));
        assert!(more);
        let open = laid(
            &user,
            (500, 0),
            NEST,
            &HashSet::from(["p".to_owned()]),
            None,
        );
        assert_eq!(lines(&open), 10);
        assert!(open.spots.iter().any(|(_, s)| *s == Spot::Fold));
    }

    #[test]
    fn a_zoomed_narrow_column_keeps_clear_of_the_unzoom_button() {
        let mut v = view();
        v.rect.size.w = 430;
        v.zoomed = true;
        let p = parts(&v);
        let button = crate::chrome::unzoom_button_rect(v.rect).unwrap();
        assert!(
            p.column.0 + p.column.1 < button.loc.x,
            "{:?} {button:?}",
            p.column
        );
        // Wide, it stands in the middle.
        v.rect.size.w = 2000;
        let p = parts(&v);
        let left = p.column.0 - v.rect.loc.x;
        let right = v.rect.loc.x + v.rect.size.w - (p.column.0 + p.column.1);
        assert!((left - right).abs() <= 1, "{left} {right}");
    }

    #[test]
    fn the_column_stops_at_its_widest_and_stands_in_the_middle() {
        let mut v = view();
        v.rect.size.w = 2000;
        let p = parts(&v);
        assert_eq!(p.column.1, CHAT_MAX_W);
        let left = p.column.0 - v.rect.loc.x;
        let right = v.rect.loc.x + v.rect.size.w - (p.column.0 + p.column.1);
        assert!((left - right).abs() <= 1, "{left} {right}");
        assert!(p.bar_x > p.column.0 + p.column.1);
    }

    #[test]
    fn earlier_messages_sit_above_the_first_one_read() {
        let mut v = view();
        let below = item_rect(&v, 0).loc.y;
        v.earlier = Some(false);
        let layout = chat_layout(&v);
        let first = item_rect(&v, 0);
        assert_eq!(first.loc.y - below, card_row() + TURN_GAP);
        let p = parts(&v);
        let row = Point::from((
            (p.column.0 + p.column.1 / 2) as f64,
            (layout.list.loc.y + PART_GAP + card_row() / 2) as f64,
        ));
        assert_eq!(layout.hit(row), Some(ChatHit::Earlier));
        assert_eq!(layout.hit(middle(first)), Some(ChatHit::Item(0)));
        assert_eq!(earlier_words(true).0, "Reading earlier messages…");
    }

    #[test]
    fn a_step_in_an_open_subagent_folds_where_it_shows() {
        let mut v = view();
        let own = vec![
            Item::Assistant {
                id: "s1".into(),
                at: None,
                blocks: Arc::new(crate::text::markdown::blocks("Looking.")),
            },
            Item::Tool {
                id: "st1".into(),
                name: "Grep".into(),
                gist: "fn parse".into(),
                input: String::new(),
                output: None,
            },
        ];
        v.items = Arc::new(vec![Item::Subagent {
            id: "agent:t".into(),
            title: "Find it".into(),
            items: Arc::new(own),
            output: None,
        }]);
        v.unfolded = ["agent:t".to_owned()].into();
        v.status = AgentStatus::Idle;
        let layout = chat_layout(&v);
        // The card, its words, its steps: three rows, the steps in from it.
        let steps = item_rect(&v, 2);
        let at = |x: i32| {
            Point::from((
                (steps.loc.x + x) as f64,
                (steps.loc.y + card_row() / 2) as f64,
            ))
        };
        assert_eq!(layout.hit(at(NEST + 4)), Some(ChatHit::Fold(2)));
        let (shown, _) = stacked(&v, parts(&v).column.1);
        assert_eq!(shown.len(), 3);
        let node = (shown[2].1.bits.iter())
            .find_map(|(r, b)| matches!(b, Bit::Node(_)).then_some(r.loc.x))
            .unwrap();
        assert_eq!(node, NEST);
        // One frame round the card and the rows under it.
        let frames = groups(&shown);
        assert_eq!(frames.len(), 1, "{frames:?}");
        let (top, bottom) = (frames[0].loc.y, frames[0].loc.y + frames[0].size.h);
        assert!(top < shown[0].0 && bottom > shown[2].0 + shown[2].1.h);
        // Folded, none.
        let mut folded = v.clone();
        folded.unfolded.clear();
        assert!(groups(&stacked(&folded, parts(&folded).column.1).0).is_empty());
    }

    /// A turn's steps hang on one rail from node to node; words at their
    /// depth end it, and an open step's body runs beside it.
    #[test]
    fn a_turns_steps_hang_on_one_rail_and_words_break_it() {
        let v = view();
        let (items, _) = stacked(&v, parts(&v).column.1);
        let nodes: Vec<usize> = (0..items.len())
            .filter(|i| node_of(&items[*i].1).is_some())
            .collect();
        // Read, the edit, the commands, and the working row's spinner.
        assert_eq!(nodes, [2, 3, 4, 7], "{:?}", items.len());
        let lines = rails(&items);
        let x = (CHEVRON_WIDTH - RAIL) / 2;
        assert!(lines.iter().all(|l| l.loc.x == x && l.size.w == RAIL));
        let mid = |i: usize| items[i].0 + node_of(&items[i].1).unwrap().1;
        let joins = |a: usize, b: usize| {
            (lines.iter()).any(|l| l.loc.y > mid(a) && l.loc.y + l.size.h < mid(b))
        };
        // Read to the edit, past its change, to the commands.
        assert!(joins(2, 3) && joins(3, 4));
        // The note and the words between the commands and the working row
        // end the rail.
        assert!(!joins(4, 7));
        let ends = |l: &Rect| l.loc.y + l.size.h;
        assert!(lines.iter().all(|l| ends(l) <= mid(4) || l.loc.y >= mid(7)));
    }

    #[test]
    fn items_are_laid_out_once_until_they_change() {
        // Idle: no working row, which is laid out every time.
        let v = ChatView {
            status: AgentStatus::Idle,
            ..view()
        };
        let w = parts(&v).column.1;
        let count = || LAYS.with(|n| n.get());
        let _ = stacked(&v, w);
        let before = count();
        let (first, h) = stacked(&v, w);
        assert_eq!(count(), before, "nothing laid out again");
        // A new read of the same items, as the tail sends: still none.
        let mut again = v.clone();
        again.items = Arc::new(v.items.as_ref().clone());
        let (second, same) = stacked(&again, w);
        assert_eq!(count(), before);
        assert_eq!(h, same);
        assert!(Rc::ptr_eq(&first[0].1, &second[0].1));
        // Opening steps lays out their row and its two steps.
        again.unfolded.insert(rows::steps_key("t2"));
        let (third, taller) = stacked(&again, w);
        assert_eq!(count(), before + 3);
        assert!(taller > h);
        assert!(Rc::ptr_eq(&first[0].1, &third[0].1));
        assert!(!Rc::ptr_eq(&first[4].1, &third[4].1));
        // Another width lays them all out.
        let _ = stacked(&again, w - 40);
        assert_eq!(count(), before + 3 + third.len());
    }

    #[test]
    fn only_the_items_in_view_are_painted() {
        let mut v = view();
        let many: Vec<Item> = (0..400)
            .map(|i| Item::User {
                id: format!("u{i}"),
                at: None,
                text: format!("message {i}"),
            })
            .collect();
        v.items = Arc::new(many);
        let p = parts(&v);
        let (items, content) = stacked(&v, p.column.1);
        let shown = in_view(&items, 0, p.list.size.h);
        assert_eq!(shown.start, 0);
        assert!(shown.len() < 20, "{shown:?}");
        // Scrolled to the end, the last ones; past it, the same.
        let top = content - p.list.size.h;
        let end = in_view(&items, top, p.list.size.h);
        assert_eq!(end.end, items.len());
        v.top = f64::MAX;
        assert_eq!(top_of(&v, content, p.list.size.h), top);
        let (y, laid) = &items[end.start];
        assert!(y + laid.h > top);
        let (y, laid) = &items[end.start - 1];
        assert!(y + laid.h <= top);
        // The bar shows, at the bottom.
        let thumb = chat_thumb(&v).expect("a scrollbar");
        assert_eq!(
            thumb.top + thumb.h,
            (thumb.track.loc.y + thumb.track.size.h) as f64
        );
        assert_eq!(
            chat_layout(&v).hit(middle(thumb.track)),
            Some(ChatHit::Scrollbar)
        );
        // At the end, no button to go there; scrolled up, one at the foot.
        assert_eq!(bottom_button(&v, &p, content), None);
        v.top = 0.0;
        let button = bottom_button(&v, &p, content).expect("a button to the end");
        assert_eq!(
            button.loc.y + button.size.h + PART_GAP,
            p.list.loc.y + p.list.size.h
        );
        assert_eq!(chat_layout(&v).hit(middle(button)), Some(ChatHit::Bottom));
        assert_eq!(
            chat_layout(&v).bottom_button(),
            Some(button),
            "its tooltip's place"
        );
    }

    #[test]
    fn the_last_words_scrolled_past_stay_on_top() {
        let mut v = view();
        let answer = |i: usize| Item::Assistant {
            id: format!("a{i}"),
            at: None,
            blocks: Arc::new(vec![DocBlock::Para("an answer".into())]),
        };
        let said = |id: &str, text: String| Item::User {
            id: id.into(),
            at: None,
            text,
        };
        let long = (0..12).map(|i| format!("line {i}")).collect::<Vec<_>>();
        let mut all = vec![said("u0", long.join("\n\n"))];
        all.extend((0..80).map(answer));
        all.push(said("u1", "the last".into()));
        all.extend((100..140).map(answer));
        v.items = Arc::new(all);
        let p = parts(&v);
        let (items, content) = stacked(&v, p.column.1);
        // At the top and at the end, none.
        assert!(pinned(&v, &p, &items, content).is_none());
        v.top = f64::MAX;
        assert!(pinned(&v, &p, &items, content).is_none());
        // Among the answers to the first words: their first three lines.
        v.top = f64::from(items[40].0);
        let (i, bar, laid) = pinned(&v, &p, &items, content).expect("a bar");
        assert_eq!(i, 0);
        assert_eq!(bar.loc.y, p.list.loc.y + PART_GAP / 2);
        let texts: Vec<&str> = (laid.bits.iter())
            .filter_map(|(_, bit)| match bit {
                Bit::Doc(DocPiece::Text { text, .. }) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["line 0", "line 1", "line 2…"]);
        assert_eq!(chat_layout(&v).hit(middle(bar)), Some(ChatHit::Pinned(0)));
        assert_eq!(chat_layout(&v).pinned(), Some(bar), "its tooltip's place");
        // Slid up partway by scrolling down, it shows its rest; all the way, none.
        let full = chat_pin_full(&v);
        assert_eq!(full, bar.size.h + PART_GAP);
        v.pin_hid = 10;
        let slid = pinned(&v, &p, &items, content)
            .expect("a bar slid partway")
            .1;
        assert_eq!(slid.loc.y, bar.loc.y - 10);
        v.pin_hid = full;
        assert!(pinned(&v, &p, &items, content).is_none());
        assert_eq!(chat_pin_full(&v), full, "what it can come back by");
        v.pin_hid = 0;
        // Past the last words, those.
        v.top = f64::from(items[82].0);
        assert_eq!(pinned(&v, &p, &items, content).map(|(i, ..)| i), Some(81));
        // Gone to the last words: they show, uncovered.
        v.top = f64::from(items[81].0);
        assert!(pinned(&v, &p, &items, content).is_none());
    }

    #[test]
    fn an_empty_or_missing_chat_says_so() {
        let mut v = view();
        v.items = Arc::new(Vec::new());
        v.reading = Reading::Finding;
        // While it works, its working row shows instead.
        assert_eq!(message(&v), None);
        v.status = AgentStatus::Idle;
        assert_eq!(message(&v), Some(Say::Note("Reading the chat…")));
        v.reading = Reading::Read;
        assert_eq!(message(&v), Some(Say::Start));
        let layout = chat_layout(&v);
        assert_eq!(layout.content, 0);
        assert!(chat_thumb(&v).is_none());
        // Before the agent's first message: where to start, at the top, with
        // a link to the screen under it.
        v.reading = Reading::Missing(NOT_YET.into());
        assert_eq!(message(&v), Some(Say::Start));
        let list = parts(&v).list;
        let m = message_layout(&v, list).unwrap();
        assert!(m.start);
        assert_eq!(m.lines[0].0, START);
        assert_eq!(m.lines[1].0, START_NOTE);
        let link = m.screen.expect("Show screen");
        assert!(link.loc.y < list.loc.y + list.size.h / 3);
        assert_eq!(chat_layout(&v).hit(middle(link)), Some(ChatHit::ShowScreen));
        let why = "Couldn't find this agent's chat. Its screen still works.";
        v.reading = Reading::Missing(why.into());
        assert_eq!(message(&v), Some(Say::Problem(why)));
        let m = message_layout(&v, parts(&v).list).unwrap();
        assert!(!m.start);
        assert_eq!(m.lines.len(), 1);
        assert_eq!(m.lines[0].0, why);
        let button = m.screen.expect("Show screen");
        assert_eq!(
            chat_layout(&v).hit(middle(button)),
            Some(ChatHit::ShowScreen)
        );
        // A narrow pane wraps it.
        v.rect.size.w = 240;
        let m = message_layout(&v, parts(&v).list).unwrap();
        assert!(m.lines.len() > 1);
        assert_eq!(
            m.lines
                .iter()
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            why
        );
        // Items read before stay shown while it reads again.
        let mut v = view();
        v.reading = Reading::Finding;
        assert!(message(&v).is_none());
    }

    #[test]
    fn the_footer_says_the_keys_of_where_the_keys_are() {
        let mut v = view();
        let keys = |v: &ChatView| {
            chat_hints(v)
                .into_iter()
                .map(|(k, _)| k.to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(&v), ["J / K", "Space", "Y", "I"]);
        v.focus = ChatFocus::Composer;
        v.hints = crate::chat::footer(ChatFocus::Composer, true, false, false, false, None);
        assert_eq!(chat_hints(&v)[2], ("Esc", "back"));
        assert!(
            !keys(&v)
                .iter()
                .any(|k| k == crate::ui::text_field::DISCARD_KEY)
        );
        v.draft.text = "half a reply".into();
        v.hints = crate::chat::footer(ChatFocus::Composer, false, false, false, false, None);
        assert_eq!(chat_hints(&v)[2], ("Esc", "keep draft"));
        assert!(
            keys(&v)
                .iter()
                .any(|k| k == crate::ui::text_field::DISCARD_KEY)
        );
        let spots = hint_spots(&chat_hints(&v), parts(&v).hints);
        let (i, spot) = spots[0];
        assert_eq!(chat_layout(&v).hint_at(middle(spot)), Some(i));
        // The pointer lights it, as every footer's hints.
        assert_eq!(chat_layout(&v).hit(middle(spot)), Some(ChatHit::Hint(i)));
        let field = chat_layout(&v).field_spot(&v, 1.0).unwrap();
        assert_eq!(field.area, chat_layout(&v).composer);
        assert_eq!(field.line.text, "half a reply");
    }

    #[test]
    fn running_tools_blink_only_while_the_agent_works() {
        let mut v = view();
        let dots = chat_blinkers(&v);
        // That of the steps the clippy card runs in; the pane bar's mark
        // blinks for the agent.
        assert_eq!(dots.len(), 1, "{dots:?}");
        assert!(inside(item_rect(&v, 4), dots[0]));
        v.status = AgentStatus::Blocked;
        assert!(chat_blinkers(&v).is_empty());
        v.status = AgentStatus::Working;
        v.paused = true;
        assert!(chat_blinkers(&v).is_empty());
        assert_eq!(standing(&v), None);
    }

    fn running(call: &str) -> Running {
        Running {
            call: call.into(),
            name: "Bash".into(),
            gist: "cargo test".into(),
            since_ms: 0,
        }
    }

    #[test]
    fn a_running_tool_the_transcript_lacks_shows_at_the_end() {
        let mut v = view();
        let w = parts(&v).column.1;
        let before = stacked(&v, w).0.len();
        v.running = vec![running("c9")];
        v.top = 1e9;
        let (rows, _) = stacked(&v, w);
        assert_eq!(rows.len(), before + 1);
        // Above the working row, the list's last.
        let ran = before - 1;
        let last = item_rect(&v, ran);
        let running = Bit::Node(NodeMark::Running);
        assert!(rows[ran].1.bits.iter().any(|(_, b)| *b == running));
        // Its dot blinks while the agent works; a press there picks nothing.
        assert!(chat_blinkers(&v).iter().any(|dot| inside(last, *dot)));
        assert_eq!(chat_layout(&v).hit(middle(last)), None);
        // An empty chat shows it, not "Nothing said yet".
        v.items = Arc::new(Vec::new());
        assert!(message(&v).is_none());
        assert_eq!(stacked(&v, w).0.len(), 2);
    }

    #[test]
    fn the_working_row_spinner_and_clocks_show_only_while_it_works() {
        let mut v = view();
        v.top = 1e9;
        let w = parts(&v).column.1;
        let (rows, _) = stacked(&v, w);
        let last = &rows.last().expect("rows").1;
        assert!(last.bits.iter().any(|(_, b)| *b == Bit::Spinner));
        assert!(last.bits.iter().any(|(_, b)| *b == Bit::Clock));
        let row = item_rect(&v, rows.len() - 1);
        let spins = chat_spinners(&v);
        assert_eq!(spins.len(), 1, "{spins:?}");
        assert!(inside(row, spins[0]));
        // 72 s since the turn began, on the row (the pane bar has its own).
        let clocks = chat_clocks(&v, 1_000 + 72_000);
        assert_eq!(clocks.len(), 1, "{clocks:?}");
        assert!(clocks.iter().all(|(text, ..)| text == "1m 12s"));
        assert!(inside(row, clocks[0].1));
        // A press on the row picks nothing.
        assert_eq!(chat_layout(&v).hit(middle(row)), None);
        // In a short pane scrolled up, the row is out of view: no clock.
        let up = ChatView {
            rect: Rectangle::new(v.rect.loc, (v.rect.size.w, 360).into()),
            top: 0.0,
            ..v.clone()
        };
        assert!(chat_spinners(&up).is_empty());
        assert!(chat_clocks(&up, 73_000).is_empty());
        // None of it while it waits, is paused, asks or is idle.
        let still = |v: &ChatView| {
            let (rows, _) = stacked(v, w);
            let row = rows
                .last()
                .is_some_and(|(_, l)| l.bits.iter().any(|(_, b)| *b == Bit::Spinner));
            !row && chat_spinners(v).is_empty() && chat_clocks(v, 73_000).is_empty()
        };
        for status in [AgentStatus::Idle, AgentStatus::Blocked, AgentStatus::Done] {
            assert!(still(&ChatView { status, ..view() }), "{status:?}");
        }
        assert!(still(&ChatView {
            paused: true,
            ..view()
        }));
        assert!(still(&ChatView {
            ask: Some(ask()),
            ..view()
        }));
        // No turn start known: the row, no clocks.
        v.since = None;
        assert!(chat_clocks(&v, 73_000).is_empty());
        assert_eq!(chat_spinners(&v).len(), 1);
    }

    fn ask() -> PendingAsk {
        let input: Vec<String> = (0..30).map(|i| format!("line {i}")).collect();
        PendingAsk {
            ask: "q1".into(),
            tool: "Bash".into(),
            gist: "rm -rf target".into(),
            input: input.join("\n"),
            questions: Vec::new(),
            choices: Vec::new(),
            plan: false,
            tui_prompts: false,
            since: std::time::Instant::now(),
        }
    }

    fn labels(laid: &Laid) -> Vec<String> {
        (laid.bits.iter())
            .filter_map(|(_, bit)| match bit {
                Bit::Label { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// Plan mode asking to go ahead with a plan of 30 steps.
    pub(in crate::chrome) fn plan_ask() -> PendingAsk {
        let steps: String = (0..30).map(|i| format!("{}. step {i}\n", i + 1)).collect();
        PendingAsk {
            ask: "p1".into(),
            tool: "ExitPlanMode".into(),
            gist: String::new(),
            input: format!("# Retry the upload\n\n{steps}"),
            questions: Vec::new(),
            choices: Vec::new(),
            plan: true,
            tui_prompts: false,
            since: std::time::Instant::now(),
        }
    }

    #[test]
    fn a_row_scrolled_up_leaves_room_for_the_bar_of_the_users_words() {
        let mut v = view();
        let mut items = (*v.items).clone();
        let plan = crate::chat::parse::plan_item("pl".into(), None, "# Plan\n\nDo it.");
        items.push(plan);
        v.items = Arc::new(items);
        let rows = rows::rows(&v.items, &v.unfolded);
        // The user's words open the chat: nothing before them to pin.
        assert!(matches!(rows[0], Row::Item(0)) && matches!(v.items[0], Item::User { .. }));
        assert_eq!(chat_pin_room(&v, 0), 0);
        let plan = rows.len() - 1;
        let bar = lay_pinned("Add a retry to the upload client", parts(&v).column.1).h;
        assert_eq!(chat_pin_room(&v, plan), bar + PART_GAP);
    }

    #[test]
    fn a_plans_ask_shows_it_as_markdown_until_folded() {
        let mut v = view();
        v.ask = Some(plan_ask());
        let text = |laid: &Laid| -> Vec<String> {
            (laid.bits.iter())
                .filter_map(|(_, b)| match b {
                    Bit::Doc(DocPiece::Text { text, .. }) => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let p = parts(&v);
        let (_, laid) = p.card.as_ref().unwrap();
        let shown = text(laid);
        assert_eq!(shown.first().map(String::as_str), Some("Retry the upload"));
        assert!(shown.len() > 3 && shown.len() < 31, "{shown:?}");
        let more = format!("Show whole plan ({} more lines)", 31 - shown.len());
        assert!(labels(laid).contains(&more), "{:?}", labels(laid));
        // The link opens the plan's card in the list.
        let (at, _) = p.card.as_ref().unwrap();
        let (r, _) = (laid.spots.iter()).find(|(_, s)| *s == Spot::Plan).unwrap();
        let on = Point::from(((at.x + r.loc.x + 2) as f64, (at.y + r.loc.y + 2) as f64));
        assert_eq!(chat_layout(&v).hit(on), Some(ChatHit::AskPlan));
        // "Review" beside it opens the plan's review.
        assert!(labels(laid).contains(&REVIEW_PLAN.to_owned()));
        let (r, _) = (laid.spots.iter())
            .find(|(_, s)| *s == Spot::Review)
            .unwrap();
        let on = Point::from(((at.x + r.loc.x + 2) as f64, (at.y + r.loc.y + 2) as f64));
        assert_eq!(chat_layout(&v).hit(on), Some(ChatHit::AskReview));
        // Folded, as other input shows unfolded.
        v.unfolded.insert(ask_key("p1"));
        let q = parts(&v);
        assert!(text(&q.card.as_ref().unwrap().1).is_empty());
        assert!(q.waiting.unwrap().size.h < p.waiting.unwrap().size.h);
    }

    #[test]
    fn an_asks_card_takes_the_waiting_panels_place() {
        let mut v = view();
        v.waiting = Some(screen());
        v.ask = Some(ask());
        let p = parts(&v);
        let panel = p.waiting.expect("the card's panel");
        assert!(p.keys.is_empty() && p.rows.size.h == 0);
        assert!(panel.loc.y > p.list.loc.y + p.list.size.h);
        assert!(panel.loc.y + panel.size.h < p.composer.loc.y);
        let layout = chat_layout(&v);
        let hits: Vec<_> = (p.answers.iter())
            .map(|(_, b)| layout.hit(middle(*b)))
            .collect();
        assert_eq!(
            hits,
            [
                Some(ChatHit::Answer(AskReply::Allow)),
                Some(ChatHit::Answer(AskReply::Deny)),
                Some(ChatHit::ShowScreen),
            ]
        );
        assert!(p.answers.iter().all(|(_, b)| inside(panel, *b)));
        // Allow, the answer to give, at the right end.
        let right = |b: &Rect| b.loc.x + b.size.w;
        let ends: Vec<i32> = p.answers.iter().map(|(_, b)| right(b)).collect();
        assert!(ends.windows(2).all(|e| e[0] > e[1]), "{ends:?}");
        assert_eq!(ends[0], right(&panel) - PART_GAP);
        let (at, laid) = p.card.as_ref().unwrap();
        let head = Point::from(((at.x + 4) as f64, (at.y + card_row() / 2) as f64));
        assert_eq!(layout.hit(head), Some(ChatHit::AskFold));
        // Folded: the tool and its gist, not what it would run.
        let said = labels(laid);
        assert!(said.contains(&"Bash".to_owned()) && said.contains(&"rm -rf target".to_owned()));
        assert!(!said.contains(&"line 0".to_owned()));
        assert!(
            said.iter()
                .any(|t| t.starts_with("claude waits for your answer"))
        );
        // The pane bar says it is the user's turn, and nothing blinks.
        assert_eq!(standing(&v), Some(Standing::Yours));
        assert!(chat_blinkers(&v).is_empty());
        // Unfolded: its first lines, and how many more.
        v.unfolded.insert(ask_key("q1"));
        let q = parts(&v);
        let said = labels(&q.card.as_ref().unwrap().1);
        assert!(said.contains(&"line 11".to_owned()) && !said.contains(&"line 12".to_owned()));
        assert!(said.contains(&"18 more lines".to_owned()));
        assert!(q.waiting.unwrap().size.h > panel.size.h);
        // A shorter pane keeps its list three card rows: the lines give way.
        v.rect.size.h = 460;
        let q = parts(&v);
        assert!(q.list.size.h >= 3 * card_row(), "{:?}", q.list);
        let said = labels(&q.card.as_ref().unwrap().1);
        assert!(!said.contains(&"line 11".to_owned()));
    }

    #[test]
    fn a_questions_card_shows_one_question_at_a_time_with_its_rows() {
        let mut v = view();
        v.waiting = Some(screen());
        v.ask = Some(question_ask());
        let blank = CardView {
            answered: vec![false; 3],
            ..CardView::default()
        };
        v.card = Some(blank.clone());
        let p = parts(&v);
        let panel = p.waiting.expect("the card's panel");
        assert!(
            p.menu.is_none() && p.keys.is_empty(),
            "it beats the screen's menu"
        );
        let (at, laid) = p.card.as_ref().unwrap();
        let said = labels(laid);
        // A tab per question, a header or its first words; the first
        // question's options, none of the others'.
        assert_eq!(said[..3], ["Size", "Where should it be save…", "Fruits"]);
        assert!(said.contains(&"Keys only".to_owned()) && !said.contains(&"Apple".to_owned()));
        let radios = laid
            .bits
            .iter()
            .filter(|(_, b)| matches!(b, Bit::Radio(_)))
            .count();
        assert_eq!(radios, 4, "three options and Other");
        assert!(laid.bits.iter().any(|(_, b)| matches!(b, Bit::Field(..))));
        let layout = chat_layout(&v);
        let spot = |hit: CardHit| {
            let (r, _) = laid
                .spots
                .iter()
                .find(|(_, s)| *s == Spot::Card(hit))
                .unwrap();
            // Near its left: Other's row has its field at the right.
            let r = Rectangle::new(r.loc + *at, r.size);
            Point::from(((r.loc.x + 4) as f64, (r.loc.y + r.size.h / 2) as f64))
        };

        for hit in [
            CardHit::Tab(2),
            CardHit::Row(1),
            CardHit::Row(3),
            CardHit::Other,
        ] {
            assert_eq!(layout.hit(spot(hit)), Some(ChatHit::Card(hit)));
        }
        // Next, and the way back to the agent's own menu.
        let hits: Vec<_> = (p.answers.iter())
            .map(|(_, b)| layout.hit(middle(*b)))
            .collect();
        let pass = ChatHit::Answer(AskReply::Pass);
        assert_eq!(hits, [Some(ChatHit::Card(CardHit::Go)), Some(pass)]);
        assert!(p.answers.iter().all(|(_, b)| inside(panel, *b)));
        assert_eq!(ask_buttons(&v)[0].1, "Next");
        // The last: check boxes, Submit, the tabs of those answered checked.
        v.card = Some(CardView {
            at: 2,
            row: 3,
            other: Line {
                text: "Kiwi".into(),
                ..Line::default()
            },
            answered: vec![true, true, false],
            ..blank
        });
        assert_eq!(ask_buttons(&v)[0].1, "Submit");
        let p = parts(&v);
        let laid = &p.card.as_ref().unwrap().1;
        let boxes = laid
            .bits
            .iter()
            .filter(|(_, b)| matches!(b, Bit::Checkbox(_)))
            .count();
        assert_eq!(boxes, 4);
        assert_eq!(
            laid.bits.iter().filter(|(_, b)| *b == Bit::Check).count(),
            2
        );
        // The keys on Other: its field takes the pointer and the caret (O6).
        let field = chat_layout(&v).field_spot(&v, 1.0).expect("Other's field");
        assert_eq!(field.line.text, "Kiwi");
        assert!(inside(p.waiting.unwrap(), field.area));
        v.card.as_mut().unwrap().row = 0;
        assert!(chat_layout(&v).field_spot(&v, 1.0).is_none());
        // A short pane keeps its list: the descriptions go.
        v.card.as_mut().unwrap().at = 0;
        let tall = parts(&v).waiting.unwrap().size.h;
        v.rect.size.h = 420;
        let q = parts(&v);
        assert!(q.waiting.unwrap().size.h < tall, "{tall} {:?}", q.waiting);
        assert!(
            !labels(&q.card.unwrap().1)
                .iter()
                .any(|t| t.starts_with("Rows"))
        );
    }

    #[test]
    fn the_screens_menu_shows_its_check_boxes_and_no_edges() {
        let mut v = view();
        v.waiting = Some(ticks());
        let (_, laid) = parts(&v).menu.expect("a menu");
        let ticked: Vec<bool> = (laid.bits.iter())
            .filter_map(|(_, b)| match b {
                Bit::Checkbox(on) => Some(*on),
                _ => None,
            })
            .collect();
        assert_eq!(ticked, [false, true, false]);
        let said = labels(&laid);
        assert!(said.contains(&"Rust".to_owned()) && said.contains(&"Submit".to_owned()));
        let docs = (laid.bits.iter()).filter_map(|(_, b)| match b {
            Bit::Doc(DocPiece::Text { text, .. }) => Some(text.clone()),
            _ => None,
        });
        assert!(
            said.into_iter()
                .chain(docs)
                .all(|t| !t.contains('│') && !t.contains("[ ]")),
            "no edges, no [ ] in words"
        );
    }

    /// The marks and words in their colours read on the chat's ground and
    /// on a picked item's, in both themes (L3).
    #[test]
    fn the_cards_words_read_in_both_themes() {
        for theme in [Theme::Dark, Theme::Light] {
            let p = theme.page_palette();
            for ground in [p.elevated, p.selected] {
                for mark in [
                    Mark::Text,
                    Mark::Muted,
                    Mark::Added,
                    Mark::Removed,
                    Mark::Link,
                ] {
                    let ratio = super::super::contrast(mark.color(p), ground);
                    assert!(ratio >= 3.0, "{theme:?} {mark:?} {ratio}");
                }
            }
            // The rail's nodes, marks on the chat's ground and a picked row's.
            for ground in [p.elevated, p.selected] {
                for dot in [
                    Dot::Unknown,
                    Dot::Failed,
                    Dot::Working,
                    Dot::Blocked,
                    Dot::Idle,
                ] {
                    let ratio = super::super::contrast(dot.color(p), ground);
                    assert!(ratio >= 3.0, "{theme:?} {dot:?} node {ratio}");
                }
            }
            for ground in [cards::comment_ground(p), cards::comment_lit(p)] {
                let ratio = super::super::contrast(p.text, ground);
                assert!(ratio >= 4.5, "{theme:?} the user's words: {ratio}");
            }
        }
    }

    #[test]
    fn a_table_too_wide_for_the_column_reaches_out_of_it() {
        let wide = "a cell with words enough to be wider than the column";
        let item = Item::Assistant {
            id: "t".into(),
            at: None,
            blocks: Arc::new(vec![DocBlock::Table {
                align: Vec::new(),
                rows: vec![
                    vec!["Case".into(), "Reply".into()],
                    vec![wide.into(), wide.into()],
                ],
            }]),
        };
        let none = HashSet::new();
        let span = |l: &Laid| {
            (l.bits.iter()).fold((i32::MAX, i32::MIN), |(a, b), (r, _)| {
                (a.min(r.loc.x), b.max(r.loc.x + r.size.w))
            })
        };
        let kept = laid(&item, (300, 0), 0, &none, None);
        let (l, r) = span(&kept);
        assert!(l >= 0 && r <= 300, "{l}..{r}");
        let out = laid(&item, (300, 400), 0, &none, None);
        let (l, r) = span(&out);
        assert!(l < 0 && r > 300 && l >= -400 && r <= 700, "{l}..{r}");
        // Centred on the column, and shorter for the room.
        assert!((l + r - 300).abs() <= 2, "{l}..{r}");
        assert!(out.h < kept.h);
    }
}

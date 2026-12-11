//! The welcome screen covering everything while no project is shown.

#[cfg(feature = "desktop")]
mod desktop;

use super::{
    FieldSpot, HELP_MARGIN, ListBar, NOTE_GAP, PADDING, Rect, STATUS_WIDTH, Thumb,
    WELCOME_BUTTON_WIDTH, WELCOME_GAP, WELCOME_MIDDLE, WELCOME_ROWS, WELCOME_WIDTH, field_text,
    font_size, greeting_height, gutter_track, hints_height, label_font_size, line, note_height,
    small_font_size, subtitle_height, welcome_button, welcome_label_px,
};
use crate::geometry::{Logical, Rectangle, Size};
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// A project card: its name over its path and age (a row and the second
/// line), and the gap to the next.
pub(super) fn welcome_card() -> i32 {
    card_detail_top() + card_detail_height() + 6
}
pub(super) const WELCOME_CARD_GAP: i32 = 6;
/// The gap between the button (or the note under it) and the key hints.
pub(super) const HINTS_GAP: i32 = 24;
/// Where a card's two lines sit: the name's band and the detail's, from
/// the card's top.
const CARD_NAME_TOP: i32 = 10;
fn card_name_height() -> i32 {
    line(label_font_size(), 5)
}
fn card_detail_top() -> i32 {
    CARD_NAME_TOP + card_name_height()
}
fn card_detail_height() -> i32 {
    line(small_font_size(), 5)
}
/// How far right of the cards their scrollbar stands, besides the gutter's
/// own gap.
const WELCOME_BAR_GAP: i32 = 4;

/// What the welcome screen shows: a greeting, the projects, and the button
/// to start a new one.
#[derive(Clone, Debug, PartialEq)]
pub struct WelcomeView {
    /// "Good evening, lgal".
    pub greeting: String,
    pub subtitle: String,
    /// What was typed to filter the projects.
    pub query: Line,
    /// The projects in view, most recently used first.
    pub rows: Vec<ProjectRow>,
    /// Per row, the characters of "name detail" the query matched.
    pub hits: Vec<Vec<usize>>,
    /// The selected row; `None` when nothing matches or the button is.
    pub selected: Option<usize>,
    pub hover: Option<WelcomeHit>,
    /// How far the hover pill has faded in, 0 to 16.
    pub hover_alpha: u8,
    /// Set while naming a new project: the name typed so far.
    pub naming: Option<Line>,
    /// The row asking to be confirmed for forgetting.
    pub confirm_forget: Option<usize>,
    /// A line under the button, such as "herdr isn't installed".
    pub note: Option<String>,
    /// Opened over a project, which Esc goes back to.
    pub in_app: bool,
    /// The keys that quit gerdr ("Ctrl+B q"), for the bar at the bottom.
    pub quit_keys: Option<String>,
    /// Where the list stands, in rows, while not all projects show: its
    /// scrollbar says so.
    pub scroll: Option<ListBar>,
}

/// A project on the welcome screen.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectRow {
    pub name: String,
    /// "3 workspaces · ~/Work/aft".
    pub detail: String,
    /// "2h ago".
    pub ago: String,
    /// Whether its session runs; `None` until known.
    pub running: Option<bool>,
    /// It is the project shown behind the welcome screen.
    pub current: bool,
    /// It is the project shown, and its home is a home repository.
    pub home: bool,
}

/// What the pointer is over on the welcome screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeHit {
    Row(usize),
    Button,
    /// A key hint under the button, by index into `welcome_hints`.
    Hint(usize),
    /// The quit bar's key hint.
    Quit,
}

/// Where the parts of the welcome screen go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WelcomeLayout {
    pub greeting: Rect,
    pub subtitle: Rect,
    /// The "Recent projects" label over the list.
    pub label: Rect,
    pub list: Rect,
    pub rows: Vec<Rect>,
    /// The "New project" button, or the name field while naming.
    pub button: Rect,
    /// The note under the button; of no height without one.
    pub note: Rect,
    /// The key hints, under the button or its note.
    pub hints: Rect,
    /// The bar at the bottom with the keys that quit.
    pub bar: Rect,
    /// The key hints' spots and the quit keys', as a frame drew them (see
    /// `welcome_spots`); none from `welcome_layout`.
    pub spots: Vec<Rect>,
}

/// What the welcome screen makes room for.
#[derive(Clone, Copy, Debug, Default)]
pub struct WelcomeParts {
    /// The projects in view.
    pub rows: usize,
    /// The name field takes the button's place.
    pub naming: bool,
    /// A note sits under the button.
    pub note: bool,
}

impl WelcomeParts {
    /// What `view` shows.
    pub fn of(view: &WelcomeView) -> Self {
        Self {
            rows: view.rows.len(),
            naming: view.naming.is_some(),
            note: view.note.is_some(),
        }
    }
}

/// Where the welcome screen's parts go on an output of `size` with
/// `parts`: a column centred on it, its middle at `WELCOME_MIDDLE` of the
/// height as far as it fits, the quit bar at the bottom. While naming, the
/// name field takes the button's place, as wide as the column. With a
/// note, it sits between the button and the hints.
pub fn welcome_layout(size: Size<i32, Logical>, parts: WelcomeParts) -> WelcomeLayout {
    let WelcomeParts { rows, naming, note } = parts;
    let w = WELCOME_WIDTH.min(size.w - 2 * HELP_MARGIN).max(1);
    let x = (size.w - w) / 2;
    let rect = |y: i32, h: i32| Rectangle::new((x, y).into(), (w, h).into());
    let bar = rect(
        (size.h - HELP_MARGIN - hints_height()).max(0),
        hints_height(),
    );
    let list_h = list_height(rows);
    let note_h = if note { NOTE_GAP + note_height() } else { 0 };
    let block = welcome_fixed() - (NOTE_GAP + note_height()) + note_h + list_h;
    let middle = (size.h as f64 * WELCOME_MIDDLE).round() as i32;
    let top = (middle - block / 2)
        .min(bar.loc.y - HELP_MARGIN - block)
        .max(HELP_MARGIN.min(size.h / 2));

    let greeting = rect(top, greeting_height());
    let subtitle = rect(greeting.loc.y + greeting_height(), subtitle_height());
    let label = rect(
        subtitle.loc.y + subtitle_height() + WELCOME_GAP,
        welcome_label_px(),
    );
    let list = rect(label.loc.y + welcome_label_px(), list_h);
    let row_rects = (0..rows as i32)
        .map(|i| {
            rect(
                list.loc.y + i * (welcome_card() + WELCOME_CARD_GAP),
                welcome_card(),
            )
        })
        .collect();
    let button_y = list.loc.y + list_h + WELCOME_GAP;
    let button = if naming {
        rect(button_y, welcome_button())
    } else {
        let bw = WELCOME_BUTTON_WIDTH.min(w);
        Rectangle::new(
            ((size.w - bw) / 2, button_y).into(),
            (bw, welcome_button()).into(),
        )
    };
    let note = rect(
        button_y + welcome_button() + if note { NOTE_GAP } else { 0 },
        if note { note_height() } else { 0 },
    );
    let hints = rect(note.loc.y + note.size.h + HINTS_GAP, hints_height());
    WelcomeLayout {
        greeting,
        subtitle,
        label,
        list,
        rows: row_rects,
        button,
        note,
        hints,
        bar,
        spots: Vec::new(),
    }
}

/// The key hints under the welcome screen's button for `view`.
pub fn welcome_hints(view: &WelcomeView) -> Vec<(String, String)> {
    crate::projects::welcome::hints(view.naming.is_some(), view.in_app)
}

/// Where the mark of the project card in `row` goes, which says whether its
/// session runs.
pub fn welcome_mark(row: Rect) -> Rect {
    Rectangle::new(
        (row.loc.x + PADDING as i32, row.loc.y).into(),
        (STATUS_WIDTH, row.size.h).into(),
    )
}

/// What a project's mark says, by whether its session runs (`None` until
/// known).
pub fn running_label(running: Option<bool>) -> &'static str {
    match running {
        Some(true) => "Running",
        Some(false) => "Not running",
        None => "Finding out whether it runs",
    }
}

/// The scrollbar right of the welcome screen's cards in `layout`, while
/// not all of `view`'s projects show.
pub fn welcome_thumb(view: &WelcomeView, layout: &WelcomeLayout) -> Option<Thumb> {
    let list = layout.list;
    let track = gutter_track(list.loc.x + list.size.w + WELCOME_BAR_GAP, list);
    Thumb::of(track, view.rows.len() as f64, view.scroll?)
}

/// How far one project card is below the one before it: a wheel's row.
pub fn welcome_row_pitch() -> f64 {
    (welcome_card() + WELCOME_CARD_GAP) as f64
}

/// How high the list of `rows` cards is.
fn list_height(rows: usize) -> i32 {
    let rows = rows as i32;
    rows * welcome_card() + (rows - 1).max(0) * WELCOME_CARD_GAP
}

/// The welcome screen's height above the quit bar without its rows, with
/// a note.
pub(super) fn welcome_fixed() -> i32 {
    greeting_height()
        + subtitle_height()
        + WELCOME_GAP
        + welcome_label_px()
        + WELCOME_GAP
        + welcome_button()
        + NOTE_GAP
        + note_height()
        + HINTS_GAP
        + hints_height()
}

/// How many project rows fit on the welcome screen of an output of `size`.
pub fn welcome_page(size: Size<i32, Logical>) -> usize {
    let room = size.h - welcome_fixed() - 3 * HELP_MARGIN - hints_height();
    ((room + WELCOME_CARD_GAP) / (welcome_card() + WELCOME_CARD_GAP)).clamp(1, WELCOME_ROWS)
        as usize
}

/// The welcome screen's text field with the keyboard, laid out as
/// `layout`: the new project's name, while asked for. (The filter, typed
/// over the list, is no field to click in.)
pub fn welcome_field(view: &WelcomeView, layout: &WelcomeLayout, scale: f64) -> Option<FieldSpot> {
    let line = view.naming.clone()?;
    let area = layout.button;
    Some(FieldSpot {
        size: font_size(),
        area,
        text: field_text(area, scale),
        line,
    })
}

/// The label over the welcome screen's list: what stands in for the list
/// without rows, else the heading.
pub fn welcome_label(view: &WelcomeView) -> &'static str {
    match (view.rows.is_empty(), view.query.is_empty()) {
        (true, true) => "No projects yet",
        (true, false) => "Nothing matches",
        (false, _) => "RECENT PROJECTS",
    }
}

//! The key help panel shown while the prefix is armed, or pinned open
//! with the Shortcuts action: then it carries a title and a way out.

#[cfg(feature = "desktop")]
mod desktop;

use super::{HELP_MARGIN, Rect, font_size, help_title_height, line};
use crate::Action;
use crate::geometry::{Logical, Point, Rectangle, Size};

/// The pinned panel's title line, above the prefix line.
fn help_pinned_title() -> i32 {
    line(font_size(), 15)
}
/// The gap between the prefix keycap and the words after it, and between
/// the Esc keycap and its word.
const HELP_WORD_GAP: i32 = 10;
const HELP_ESC_GAP: i32 = 6;

/// How far a clickable row or key reaches past what it shows, sideways.
const HELP_SPOT_PAD: i32 = 6;
const HELP_KEY_PAD: i32 = 3;
/// How far the ground under a hovered row or key keeps from the row's
/// top and bottom.
const HELP_GROUND_INSET: i32 = 2;

/// What the help panel shows: the prefix, and the keys to press after it
/// as (keys, action). Alternative keys are split by " / ".
#[derive(Debug, PartialEq, Eq)]
pub struct Help {
    pub prefix: String,
    pub rows: Vec<(String, String)>,
    /// Per row, per key (as split by " / "), what a click on it does;
    /// `None` for a key that stands for several (`1–9`) or for one a
    /// click can't press.
    pub presses: Vec<Vec<Option<HelpPress>>>,
}

/// What a click on a key in the help panel does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpPress {
    Action(Action),
    /// Put the panel away.
    Close,
    /// Nothing: the key doesn't work over what has the keys now (a
    /// panel, the welcome screen). Its row is greyed out.
    NotHere,
}

/// What the pointer is over in the help panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpHit {
    /// A row whose keys all do the same, by index into `Help::rows`.
    Row(usize),
    /// A key of a row whose keys do different things (`n / p`): row, key.
    Key(usize, usize),
    /// The pinned panel's way out.
    Close,
    /// Inside the panel, on nothing to click.
    Panel,
}

/// How far the keys of a row that doesn't work here fade into the panel.
const HELP_GREY_FADE: f32 = 0.55;

/// The most columns the help panel splits into to fit the height it has.
const HELP_MAX_COLUMNS: usize = 3;

impl Help {
    /// The key for the action the panel calls `label` (in any case, or
    /// as it was called before its labels started with a verb), the
    /// `nth` of its alternatives, with the prefix before it: "Ctrl+B
    /// Shift+T". None for an action the panel does not list, or fewer
    /// alternatives. A key listed without the modifiers it shares with
    /// the first ("Alt+H / J") gets them back.
    pub fn key_for(&self, label: &str, nth: usize) -> Option<String> {
        let label = crate::keys::help_label(label);
        let (keys, _) = self
            .rows
            .iter()
            .find(|(_, l)| l.eq_ignore_ascii_case(label))?;
        self.nth_key(keys, nth)
    }

    /// The key that runs `action`, the `nth` of those that do, with the
    /// prefix before it: "Ctrl+B C". None when fewer keys run it.
    pub fn key_of(&self, action: Action, nth: usize) -> Option<String> {
        let wanted = Some(HelpPress::Action(action));
        self.rows
            .iter()
            .zip(&self.presses)
            .flat_map(|((keys, _), presses)| {
                let count = keys.split(" / ").count();
                (0..count)
                    .filter(move |k| presses.get(*k).copied().flatten() == wanted)
                    .map(move |k| (keys, k))
            })
            .nth(nth)
            .and_then(|(keys, k)| self.nth_key(keys, k))
    }

    /// The `nth` key of a row's `keys`, with the modifiers of the first
    /// it was written without, after the prefix.
    fn nth_key(&self, keys: &str, nth: usize) -> Option<String> {
        let mut all = keys.split(" / ");
        let first = all.clone().next()?;
        let key = all.nth(nth)?;
        // "Ctrl++" is Ctrl and "+": its modifiers run up to the last key.
        let mods = |key: &str| match key.strip_suffix('+') {
            Some(rest) if rest.is_empty() || rest.ends_with('+') => rest.len(),
            _ => key.rfind('+').map_or(0, |i| i + 1),
        };
        let shared = &first[..mods(first)];
        let key = if nth > 0 && mods(key) == 0 && !shared.is_empty() {
            format!("{shared}{key}")
        } else {
            key.to_owned()
        };
        Some(format!("{} {key}", self.prefix))
    }

    /// What a click on `hit` does, if anything.
    pub fn press(&self, hit: HelpHit) -> Option<HelpPress> {
        let at = |row: usize, key: usize| *self.presses.get(row)?.get(key)?;
        match hit {
            HelpHit::Row(row) => at(row, 0),
            HelpHit::Key(row, key) => at(row, key),
            HelpHit::Close => Some(HelpPress::Close),
            HelpHit::Panel => None,
        }
    }

    /// Whether row `row`'s keys all do one thing, so the row is clicked
    /// as a whole.
    fn one_press(&self, row: usize) -> bool {
        self.presses.get(row).is_some_and(|keys| {
            keys.first()
                .is_some_and(|first| first.is_some() && keys.iter().all(|k| k == first))
        })
    }

    /// Whether none of row `row`'s keys work where the prefix was
    /// pressed: it shows greyed out, and takes no click.
    pub fn greyed(&self, row: usize) -> bool {
        self.presses.get(row).is_some_and(|keys| {
            !keys.is_empty() && keys.iter().all(|k| *k == Some(HelpPress::NotHere))
        })
    }
}

/// Where the help panel of `layout` goes in the app `area`: centred at
/// its bottom.
pub fn help_rect(layout: &HelpLayout, area: Rect) -> Rect {
    Rectangle::new(
        (
            area.loc.x + (area.size.w - layout.size.w) / 2,
            (area.loc.y + area.size.h - layout.size.h - HELP_MARGIN).max(area.loc.y),
        )
            .into(),
        layout.size,
    )
}

/// The help panel as a frame drew it: where it is, and where it takes
/// clicks (see `Painter::help_spots`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpDrawn {
    pub panel: Rect,
    pub spots: Vec<(HelpHit, Rect)>,
}

impl HelpDrawn {
    /// What `pos` is over in the panel; `None` off it.
    pub fn hit(&self, pos: Point<f64, Logical>) -> Option<HelpHit> {
        if !self.panel.to_f64().contains(pos) {
            return None;
        }
        let hit = (self.spots.iter()).find(|(_, rect)| rect.to_f64().contains(pos));
        Some(hit.map_or(HelpHit::Panel, |(hit, _)| *hit))
    }
}

/// Help panel geometry, in logical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct HelpLayout {
    pub size: Size<i32, Logical>,
    /// Rows in a column.
    pub rows: i32,
    pub key_width: i32,
    pub column_width: i32,
    /// Pinned open: a title and an Esc hint over the prefix line.
    pub pinned: bool,
    /// How many of the help's rows show: all of them, unless even split
    /// into columns they don't fit the height there is. Then the last
    /// place says how many more there are.
    pub shown: usize,
    /// Per row, whether it is greyed out (see `Help::greyed`): a panel
    /// drawn for other rows greyed is another.
    pub greyed: Vec<bool>,
}

impl HelpLayout {
    /// How tall the panel's head is: the prefix line, with the title
    /// above it when pinned.
    fn head(&self) -> i32 {
        if self.pinned {
            help_pinned_title() + help_title_height()
        } else {
            help_title_height()
        }
    }
}

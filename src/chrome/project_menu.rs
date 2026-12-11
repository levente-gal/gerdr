//! The project menu under the sidebar header: its list, the new project
//! form.

#[cfg(feature = "desktop")]
mod desktop;

use super::{
    BROWSE_WIDTH, FIELD_GAP, FORM_BUTTONS, FORM_GAP, FORM_LABEL_WIDTH, FORM_PADDING, FieldSpot,
    HELP_MARGIN, KIND_CHOICES, MENU_MARK_GAP, MENU_MARK_WIDTH, PADDING, PROJECT_MENU_MAX_ROWS,
    PROJECT_MENU_MIN_ROWS, PROJECT_MENU_PADDING, PROJECT_MENU_TOP, ProjectRow, QUIT_BUTTON_GAP,
    RENAME_INSET, ROW_BUTTON_GAP, ROW_BUTTON_INSET, Rect, error_height, field_text, font_size,
    form_field, form_row, kind_height, project_menu_footer, project_menu_input, project_menu_row,
    project_menu_section, quit_button, rename_field_px, row_button, search::query_text,
    suggestion_row,
};
use crate::WorkspaceKind;
use crate::geometry::{Logical, Rectangle, Size};
use crate::projects::list::RowTops;
use crate::ui::text_field::Line;

#[cfg(feature = "desktop")]
pub use desktop::*;

/// What the project menu shows: in list mode the query, the entries in view
/// and the selection; in form mode the new project's form.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectMenuView {
    /// What was typed to filter the projects; empty in form mode.
    pub query: Line,
    /// The entries in view, scrolled.
    pub entries: Vec<MenuEntry>,
    /// The selected entry, by index into `entries`.
    pub selected: Option<usize>,
    pub hover: Option<MenuHit>,
    /// Set in form mode.
    pub form: Option<FormView>,
    /// The footer's key hints, as (key, what it does).
    pub hints: Vec<(String, String)>,
    /// How far the hover pill has faded in, 0 to 16.
    pub hover_alpha: u8,
    /// How far the entries are moved up from resting with the first one at
    /// the top, in logical pixels: part of the way to the next entry while
    /// scrolled, less than none while pulled down past the start, and more
    /// while pulled up past the end. The entries reach down past the list,
    /// and one may be shown in part at its bottom.
    pub part: f64,
    /// Where the list stands, for its scrollbar; none while it all shows,
    /// and in form mode.
    pub bar: Option<super::ListBar>,
}

/// An entry of the project menu's list.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    /// A section label ("Current", "Recent"); not selectable.
    Section(String),
    Project {
        row: ProjectRow,
        /// The Alt+digit that opens it, 1 to 9.
        digit: Option<u8>,
        /// Set while renaming it: the name typed so far.
        renaming: Option<Line>,
        /// Delete was pressed on it once.
        confirm_forget: bool,
        /// The characters of "name detail" the query matched.
        hits: Vec<usize>,
    },
    /// Start a new project: the label, as `New project "blo"…`.
    New(String),
    /// Start a new project in this folder ("~/Sites/blog").
    Folder(String),
}

/// The project menu's form for a new project.
#[derive(Clone, Debug, PartialEq)]
pub struct FormView {
    pub name: Line,
    /// The folder as typed; empty for none.
    pub folder: Line,
    /// Where the repository the folder field names is cloned, as typed;
    /// `None` when it names a folder. Shown in place of what it opens as.
    pub into: Option<Line>,
    /// What the folder opens as.
    pub kind: WorkspaceKind,
    pub focus: FormField,
    /// The folders offered for what was typed in the folder field, as
    /// "~/Sites/blog"; empty when the list is closed.
    pub suggestions: Vec<String>,
    pub suggestion: Option<usize>,
    /// Why the project can't be created as it is, under the field at fault
    /// (the name or the folder).
    pub error: Option<(FormField, String)>,
}

/// A part of the project menu's form that takes the keyboard, in Tab order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormField {
    Name,
    Folder,
    Browse,
    Kind,
    /// Where a repository is cloned, in `Kind`'s place.
    Into,
    /// A home repository for it, set up in its own form.
    Home,
    Cancel,
    Create,
}

/// A button shown on a project row of the menu under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowButton {
    /// Its settings (see `settings_panel`).
    Settings,
    /// Its file, to edit.
    ProjectFile,
    /// Its shared file in its home folder: written once, then opened.
    Share,
    Rename,
    /// Its home repository, set up (see `projects::home_setup`).
    SetUpHome,
    /// A repository added to its home repository.
    AddRepository,
    /// Its id, changed (see `project_rename`).
    ChangeId,
    Stop,
    Forget,
}

impl RowButton {
    /// What it does and the key that does the same, for its tooltip.
    pub fn tip(self) -> (&'static str, &'static str) {
        match self {
            RowButton::Settings => ("Project settings", "Ctrl+E"),
            RowButton::ProjectFile => ("Edit the project file", "Ctrl+O"),
            RowButton::Share => (
                "Share: write its shared file, or open it once there is one",
                "Ctrl+Alt+U",
            ),
            RowButton::SetUpHome => ("Set up home repository", "Ctrl+Alt+H"),
            RowButton::AddRepository => ("Add repository", "Ctrl+Alt+R"),
            RowButton::Rename => ("Rename", "F2"),
            RowButton::ChangeId => ("Change the id", "Shift+F2"),
            RowButton::Stop => ("Stop its session", "Ctrl+Q"),
            RowButton::Forget => ("Forget the project", "Del"),
        }
    }
}

/// Where the mark of the menu entry in `rect` goes: whether a project
/// runs, or what the entry is.
pub fn menu_mark(rect: Rect) -> Rect {
    Rectangle::new(
        (rect.loc.x + PADDING as i32, rect.loc.y).into(),
        (MENU_MARK_WIDTH, rect.size.h).into(),
    )
}

/// What the pointer is over in the project menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuHit {
    Query,
    /// An entry, by index into `ProjectMenuView::entries`.
    Entry(usize),
    /// A button on an entry's row.
    Button(usize, RowButton),
    Field(FormField),
    /// One of the form's two "Opens" choices.
    Kind(WorkspaceKind),
    Suggestion(usize),
    /// A key hint in the footer, by index into `ProjectMenuView::hints`.
    Hint(usize),
    /// Inside the panel, on nothing.
    Panel,
}

/// Where the project menu's parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectMenuLayout {
    pub panel: Rect,
    /// The query field (list mode) or the title (form mode).
    pub query: Rect,
    /// Per entry, its rect and its row buttons' (none when not hovered).
    /// A scrolled list's first and last entries reach out of `list`.
    pub entries: Vec<(Rect, Vec<(RowButton, Rect)>)>,
    /// Where the entries show (of no height in form mode).
    pub list: Rect,
    pub footer: Rect,
    /// The footer's key hints, by index into `ProjectMenuView::hints`.
    pub hints: Vec<(usize, Rect)>,
    /// Set in form mode.
    pub form: Option<FormLayout>,
}

/// Where the project menu's form parts go, in output coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormLayout {
    pub name: Rect,
    pub folder: Rect,
    pub browse: Rect,
    pub kinds: [(WorkspaceKind, Rect); 2],
    /// The field for where a repository is cloned, on the kinds' row; of
    /// no width while they show.
    pub into: Rect,
    pub suggestions: Vec<Rect>,
    /// The line saying why the project can't be created, under the field at
    /// fault; of no height without an error.
    pub error: Rect,
    pub home: Rect,
    pub cancel: Rect,
    pub create: Rect,
}

/// The footer: `project_menu_footer()` high with one row of key hints, which
/// has this much room above and below; a row more for every further row,
/// up to this many.
pub(super) const FOOTER_PAD: i32 = 4;
pub(super) fn footer_row() -> i32 {
    project_menu_footer() - 2 * FOOTER_PAD
}
pub(super) const FOOTER_ROWS: i32 = 2;

/// How many rows the footer's `hints` take: one up to four, two beyond.
pub fn footer_rows(hints: usize) -> i32 {
    if hints > 4 { FOOTER_ROWS } else { 1 }
}

/// How high the footer is with `hints`.
pub fn footer_height(hints: usize) -> i32 {
    project_menu_footer() + (footer_rows(hints) - 1) * footer_row()
}

/// The list's entries in a panel `w` wide at `x`, from `y` down (moved past
/// them), with the row buttons of the project row under the pointer. It
/// keeps room for one row without any.
pub(super) fn menu_entries(
    view: &ProjectMenuView,
    x: i32,
    w: i32,
    y: &mut i32,
) -> Vec<(Rect, Vec<(RowButton, Rect)>)> {
    let (x, w) = (
        x + PROJECT_MENU_PADDING,
        (w - 2 * PROJECT_MENU_PADDING).max(0),
    );
    let start = *y;
    let entries = entry_tops(view)
        .into_iter()
        .zip(&view.entries)
        .enumerate()
        .map(|(i, (top, entry))| {
            let h = entry_height(entry);
            let rect = Rectangle::new((x, start + top.round() as i32).into(), (w, h).into());
            let buttons = match entry {
                MenuEntry::Project { row, .. } if EntryLook::of(view, i).buttons() => {
                    row_button_rects(&row_buttons(row), rect)
                }
                _ => Vec::new(),
            };
            (rect, buttons)
        })
        .collect();
    let height: i32 = view.entries.iter().map(entry_height).sum();
    *y = start + height.max(project_menu_row());
    entries
}

/// How high `entry` is.
fn entry_height(entry: &MenuEntry) -> i32 {
    project_menu_entry_height(matches!(entry, MenuEntry::Section(_)))
}

/// How high an entry of the project menu is: a section's label, or a row.
pub fn project_menu_entry_height(section: bool) -> i32 {
    if section {
        project_menu_section()
    } else {
        project_menu_row()
    }
}

/// Where the entries of `view` go down its list, from its top: moved up by
/// its `part`.
fn entry_tops(view: &ProjectMenuView) -> Vec<f64> {
    let mut y = -view.part;
    view.entries
        .iter()
        .map(|entry| {
            let top = y;
            y += entry_height(entry) as f64;
            top
        })
        .collect()
}

/// The scrollbar of the project menu's list laid out as `layout`, in the
/// gutter right of its entries; none while they all show.
pub fn project_menu_thumb(
    view: &ProjectMenuView,
    layout: &ProjectMenuLayout,
) -> Option<super::Thumb> {
    let list = layout.list;
    let right = list.loc.x + list.size.w - PROJECT_MENU_PADDING;
    super::Thumb::of(
        super::gutter_track(right, list),
        list.size.h as f64,
        view.bar?,
    )
}

/// The places of the project menu's entries down its list, from whether
/// each is a section's label, in order.
pub fn project_menu_places(sections: impl IntoIterator<Item = bool>) -> RowTops {
    RowTops::new(sections.into_iter().map(project_menu_entry_height))
}

/// What an entry's pixels depend on besides the entry: whether it is
/// selected, whether the pointer is on it and on which of its buttons, and
/// how far its hover pill has faded in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct EntryLook {
    selected: bool,
    hovered: bool,
    button: Option<RowButton>,
    hover_alpha: u8,
}

impl EntryLook {
    /// How entry `i` of `view` looks.
    fn of(view: &ProjectMenuView, i: usize) -> Self {
        let hovered = matches!(
            view.hover,
            Some(MenuHit::Entry(j) | MenuHit::Button(j, _)) if j == i
        );
        Self {
            selected: view.selected == Some(i),
            hovered,
            button: match view.hover {
                Some(MenuHit::Button(j, button)) if j == i => Some(button),
                _ => None,
            },
            hover_alpha: if hovered { view.hover_alpha } else { 0 },
        }
    }

    /// Whether the entry shows its row buttons: when selected, so they
    /// follow the keyboard, and under the pointer.
    fn buttons(&self) -> bool {
        self.selected || self.hovered
    }
}

/// The buttons a project row shows, selected or under the pointer, left
/// to right:
/// settings, its file and rename always; its shared file and its home
/// repository on the current one (more buttons would reach over its name); unless it is the current project,
/// change its id, stop while its session may run, and forget.
pub(super) fn row_buttons(row: &ProjectRow) -> Vec<RowButton> {
    let mut buttons = vec![RowButton::Settings, RowButton::ProjectFile];
    if row.current {
        buttons.push(RowButton::Share);
        buttons.push(match row.home {
            true => RowButton::AddRepository,
            false => RowButton::SetUpHome,
        });
    }
    buttons.push(RowButton::Rename);
    if !row.current {
        buttons.push(RowButton::ChangeId);
    }
    if !row.current && row.running != Some(false) {
        buttons.push(RowButton::Stop);
    }
    if !row.current {
        buttons.push(RowButton::Forget);
    }
    buttons
}

/// Square `buttons` at the right end of a row in `rect`, vertically centred.
pub(super) fn row_button_rects(buttons: &[RowButton], rect: Rect) -> Vec<(RowButton, Rect)> {
    let n = buttons.len() as i32;
    let right = rect.loc.x + rect.size.w - ROW_BUTTON_INSET;
    let left = right - n * row_button() - (n - 1).max(0) * ROW_BUTTON_GAP;
    let top = rect.loc.y + (rect.size.h - row_button()) / 2;
    buttons
        .iter()
        .enumerate()
        .map(|(i, button)| {
            let x = left + i as i32 * (row_button() + ROW_BUTTON_GAP);
            (
                *button,
                Rectangle::new((x, top).into(), (row_button(), row_button()).into()),
            )
        })
        .collect()
}

/// How many rows the project menu's list holds at most on an output of
/// `size`: as many full rows as fit above its bottom margin, within bounds.
pub fn project_menu_page(size: Size<i32, Logical>) -> usize {
    (project_menu_fits(size) / project_menu_row())
        .clamp(PROJECT_MENU_MIN_ROWS, PROJECT_MENU_MAX_ROWS) as usize
}

/// How high the project menu's list may be on an output of `size`: as
/// high as `project_menu_page` rows, or as fits, a row at the least.
pub fn project_menu_room(size: Size<i32, Logical>) -> i32 {
    (project_menu_page(size) as i32 * project_menu_row())
        .min(project_menu_fits(size))
        .max(project_menu_row())
}

/// The room above the project menu's bottom margin for its list, with the
/// footer at its tallest.
fn project_menu_fits(size: Size<i32, Logical>) -> i32 {
    size.h
        - HELP_MARGIN
        - PROJECT_MENU_TOP
        - project_menu_input()
        - 2 * PROJECT_MENU_PADDING
        - footer_height(usize::MAX)
}

/// What `pos` is over in the project menu showing `view`, laid out as
/// `layout`; `None` outside its panel.
impl ProjectMenuLayout {
    /// What takes a press, for the debug outlines: its hints, then the
    /// form's parts, else the query and the entries with
    /// their buttons, as far as the list shows them.
    pub fn controls(&self) -> Vec<Rect> {
        let mut out: Vec<Rect> = self.hints.iter().map(|(_, rect)| *rect).collect();
        if let Some(f) = &self.form {
            out.extend([
                f.name, f.folder, f.browse, f.home, f.cancel, f.create, f.into,
            ]);
            out.extend(f.kinds.iter().map(|(_, rect)| *rect));
            out.extend(f.suggestions.iter().copied());
        } else {
            out.push(self.query);
            for (rect, buttons) in &self.entries {
                out.extend(rect.intersection(self.list));
                out.extend((buttons.iter()).filter_map(|(_, r)| r.intersection(self.list)));
            }
        }
        out
    }
}

/// The field a project menu entry in `rect` turns into while its project is
/// renamed: over the name, up to the row's `buttons` if it shows them.
pub(super) fn rename_field(rect: Rect, buttons: &[(RowButton, Rect)]) -> Rect {
    let x = rect.loc.x + PADDING as i32 + MENU_MARK_WIDTH + MENU_MARK_GAP - RENAME_INSET;
    let end = buttons
        .first()
        .map_or(rect.loc.x + rect.size.w - PADDING as i32, |(_, b)| {
            b.loc.x - FIELD_GAP
        });
    Rectangle::new(
        (x, rect.loc.y + (rect.size.h - rename_field_px()) / 2).into(),
        ((end - x).max(0), rename_field_px()).into(),
    )
}

/// The project menu's text field with the keyboard, laid out as `layout`.
pub fn project_menu_field(
    view: &ProjectMenuView,
    layout: &ProjectMenuLayout,
    scale: f64,
) -> Option<FieldSpot> {
    let boxed = |area: Rect, line: &Line| FieldSpot {
        size: font_size(),
        area,
        text: field_text(area, scale),
        line: line.clone(),
    };
    if let (Some(form), Some(rects)) = (&view.form, &layout.form) {
        return match form.focus {
            FormField::Name => Some(boxed(rects.name, &form.name)),
            FormField::Folder => Some(boxed(rects.folder, &form.folder)),
            FormField::Into => form.into.as_ref().map(|line| boxed(rects.into, line)),
            _ => None,
        };
    }
    let renamed = view
        .entries
        .iter()
        .zip(&layout.entries)
        .find_map(|(entry, (rect, buttons))| match entry {
            MenuEntry::Project {
                renaming: Some(name),
                ..
            } => Some(boxed(rename_field(*rect, buttons), name)),
            _ => None,
        });
    renamed.or_else(|| {
        Some(FieldSpot {
            size: font_size(),
            area: layout.query,
            text: query_text(layout.query, scale),
            line: view.query.clone(),
        })
    })
}

/// What the project menu's frame shows of the entries it leaves out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameOf {
    /// None is listed: "Nothing matches".
    empty: bool,
    /// One is being renamed: the query field isn't focused.
    renaming: bool,
}

impl FrameOf {
    fn of(view: &ProjectMenuView) -> Self {
        Self {
            empty: view.entries.is_empty(),
            renaming: renaming(view),
        }
    }
}

/// Whether an entry of `view` is being renamed.
fn renaming(view: &ProjectMenuView) -> bool {
    view.entries.iter().any(|e| {
        matches!(
            e,
            MenuEntry::Project {
                renaming: Some(_),
                ..
            }
        )
    })
}

/// Whether entry `i` of `view` starts the rows starting new projects, right
/// after a project: a line goes over it.
fn under_projects(view: &ProjectMenuView, i: usize) -> bool {
    let after_project = i
        .checked_sub(1)
        .is_some_and(|j| matches!(view.entries[j], MenuEntry::Project { .. }));
    matches!(view.entries[i], MenuEntry::New(_)) && after_project
}

/// What the project menu's frame is drawn from: its view without the
/// entries and what only they show, its layout without them, what it shows
/// of them, the theme and the scale.
type FrameKey = (
    ProjectMenuView,
    ProjectMenuLayout,
    FrameOf,
    super::Theme,
    f64,
);

/// What an entry's buffer is drawn from: the entry, its size, how it
/// looks, the theme and the scale.
type EntryKey = (MenuEntry, Size<i32, Logical>, EntryLook, super::Theme, f64);

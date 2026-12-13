//! The worktrees popup (prefix, w; or a click on a workspace's worktree
//! count): the worktrees of the workspace's repository, or (Tab) of every
//! repository the workspaces are in, a section per repository, to review,
//! squash into the main worktree and delete, as agents leave them behind.
//!
//! Typing filters them by name, path and repository. Up/Down (or Ctrl+J
//! and Ctrl+K) select, Enter shows its diff against the main
//! worktree's branch in place of the popup, in the repositories panel's
//! diff view (see `worktree_diff`); Esc there comes back. Ctrl+S checks
//! its branch out in the main worktree (switches main to it), Ctrl+Shift+S
//! squashes it into main, asking for the commit message first (git runs
//! off the event loop; a squash that conflicts is undone), Delete deletes
//! it (twice when that loses changes or commits), Shift+Delete deletes the repository's merged ones, Ctrl+O
//! opens a tab in it (Zed over a terminal), Ctrl+C copies its path,
//! Ctrl+R reads Git again, Esc clears the filter, then closes.

pub(crate) mod checkout;
#[cfg(feature = "desktop")]
mod desktop;
pub(crate) mod diff;

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Instant,
};

use xkeysym::Keysym;

use crate::{
    chrome::{
        self, LineState, WorktreeButton, WorktreeEntry, WorktreeLine, WorktreesHit, WorktreesView,
    },
    git::{Untracked, Worktree},
    keys::ModifiersState,
    sys::paths,
    text::fuzzy,
    ui::{
        key_table::{self, Binding, alias},
        scroll::{Bounds, Motion, Scroll},
        text_field::{Edit, TextField},
        toast::Level,
    },
};

/// The worktrees popup, while open, and the popup put aside while a
/// worktree's diff takes its place. It lives in `Ui` (ADR 0009).
#[derive(Default)]
pub struct WorktreesPanel {
    popup: Option<Popup>,
    /// The popup as it was when a worktree's diff took its place, to go
    /// back to.
    parked: Option<Popup>,
}

impl WorktreesPanel {
    /// Stop the popup's list flung; whether it was.
    pub fn stop_fling(&mut self) -> bool {
        self.popup.as_mut().is_some_and(Popup::stop_fling)
    }

    pub fn is_open(&self) -> bool {
        self.popup.is_some()
    }

    pub fn close(&mut self) {
        self.popup = None;
        self.parked = None;
    }

    /// The popup shown, as it opens.
    fn show(&mut self, popup: Popup) {
        self.popup = Some(popup);
    }

    /// The popup gone; one put aside for a diff stays.
    fn shut(&mut self) {
        self.popup = None;
    }

    /// Put the popup aside while a worktree's diff takes its place.
    pub fn park(&mut self) {
        if let Some(popup) = self.popup.take() {
            self.parked = Some(popup);
        }
    }

    /// The popup back as it was put aside, if it was.
    pub fn unpark(&mut self) {
        if let Some(popup) = self.parked.take() {
            self.popup = Some(popup);
        }
    }

    /// The filter field, while the popup is open.
    pub fn field_mut(&mut self) -> Option<&mut TextField> {
        self.popup.as_mut().map(|p| &mut p.query)
    }
}

/// What is being done to worktrees, off the event loop.
#[derive(Default)]
pub struct WorktreeJobs {
    /// The worktrees being deleted or checked out, by path, with what
    /// their rows say meanwhile.
    busy: HashMap<PathBuf, &'static str>,
    /// The worktrees squashed, by path, until they read as merged.
    merging: HashSet<PathBuf>,
}

/// What a key of the popup does (see `KEYS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Diff,
    Checkout,
    Merge,
    Delete,
    CleanUp,
    Open,
    Copy,
    Refresh,
    /// This workspace's worktrees, or every repository's.
    Scope,
    /// Clear the filter.
    Clear,
    Close,
}

/// What the keys read of the popup: whether it has a repository of its
/// own to scope to, and whether a filter is typed.
struct KeyCtx {
    scope: bool,
    query: bool,
}

/// The popup's keys, in the footer's order: the handler and the footer
/// read them (the filter's Tab and Esc first, in `Popup::filter_key`).
/// Moving the selection stays `Popup::key`'s.
const KEYS: &[Binding<KeyCtx, Key>] = &[
    Binding {
        chord: "Enter",
        does: |_| Some(Key::Diff),
        footer: true,
        f1: "Its diff",
    },
    Binding {
        chord: "Ctrl+S",
        does: |_| Some(Key::Checkout),
        footer: true,
        f1: "Check its branch out in main",
    },
    Binding {
        chord: "Ctrl+Shift+S",
        does: |_| Some(Key::Merge),
        footer: true,
        f1: "Squash it into main",
    },
    Binding {
        chord: "Del",
        does: |_| Some(Key::Delete),
        footer: true,
        f1: "Delete it, pressed twice",
    },
    Binding {
        chord: "Shift+Del",
        does: |_| Some(Key::CleanUp),
        footer: true,
        f1: "Delete the merged ones, pressed twice",
    },
    Binding {
        chord: "Ctrl+O",
        does: |_| Some(Key::Open),
        footer: true,
        f1: "Open it in a tab",
    },
    Binding {
        chord: "Ctrl+C",
        does: |_| Some(Key::Copy),
        footer: true,
        f1: "Copy its path",
    },
    Binding {
        chord: "Ctrl+R",
        does: |_| Some(Key::Refresh),
        footer: true,
        f1: "Read them again",
    },
    Binding {
        chord: "Tab",
        does: |c| c.scope.then_some(Key::Scope),
        footer: true,
        f1: "This workspace's worktrees, or every repository's",
    },
    Binding {
        chord: "Shift+Tab",
        does: |c| c.scope.then_some(Key::Scope),
        footer: false,
        f1: "This workspace's worktrees, or every repository's",
    },
    Binding {
        chord: "Esc",
        does: |c| c.query.then_some(Key::Clear),
        footer: true,
        f1: "Clear the filter, then close",
    },
    Binding {
        chord: "Esc",
        does: |_| Some(Key::Close),
        footer: true,
        f1: "",
    },
    // Aliases: presses the panel took before its keys were a table.
    alias("Shift+Esc", |c| {
        Some(if c.query { Key::Clear } else { Key::Close })
    }),
    alias("Ctrl+Esc", |c| {
        Some(if c.query { Key::Clear } else { Key::Close })
    }),
    alias("Alt+Esc", |c| c.query.then_some(Key::Clear)),
    alias("Shift+Enter", |_| Some(Key::Diff)),
    alias("Ctrl+Enter", |_| Some(Key::Diff)),
    alias("Ctrl+Shift+O", |_| Some(Key::Open)),
    alias("Ctrl+Shift+C", |_| Some(Key::Copy)),
    alias("Ctrl+Shift+R", |_| Some(Key::Refresh)),
];

/// The popup's state: what is selected and scrolled to, by path, as the
/// list changes under it with every Git status read.
#[derive(Debug, Default)]
struct Popup {
    selected: Option<PathBuf>,
    /// Where the list stands, in worktrees: its first in view (by index
    /// into the list; its repository's label stays above it) and the part
    /// of that one scrolled past.
    scroll: Scroll,
    hover: Option<WorktreesHit>,
    armed: Option<Armed>,
    /// The main worktree of the repository listed first.
    focus: Option<PathBuf>,
    /// Where the selected worktree was in the list: what is selected once
    /// it is gone.
    selected_at: usize,
    /// What the list is filtered by.
    query: TextField,
    /// Every repository's worktrees, not just the focused one's.
    all: bool,
}

/// What a second press confirms.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Armed {
    /// Deleting the worktree at this path, with what it loses.
    Delete(PathBuf),
    /// Deleting the merged worktrees of the repository whose main worktree
    /// is here.
    CleanUp(PathBuf),
}

/// A worktree as the popup lists it.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    /// Its repository, by index into the names.
    repo: usize,
    /// The repository's main worktree, where Git runs for it.
    main: PathBuf,
    /// The git folder its worktrees share: whose turn (`runner::Turn`)
    /// a delete or checkout takes, so the repositories panel's fetches
    /// and batches don't run at once.
    common: PathBuf,
    /// What its branch merges into: the main worktree's branch, else its
    /// commit.
    target: String,
    /// The workspace its tabs open in.
    workspace: usize,
    wt: Worktree,
}

/// A line of the list: a repository's label, or a worktree by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Repo(usize),
    Item(usize),
}

/// What the popup asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Close,
    Diff(PathBuf),
    /// Check the worktree's branch out in the main worktree.
    Checkout(PathBuf),
    Merge(PathBuf),
    Delete {
        path: PathBuf,
        force: bool,
    },
    /// The merged worktrees of the repository whose main worktree is here.
    CleanUp(PathBuf),
    Open(PathBuf),
    Copy(PathBuf),
    /// Read the repositories' Git status again.
    Refresh,
}

/// What deleting worktrees came to: per worktree, its name and path, and
/// why it failed.
pub(crate) type Deleted = Vec<(String, PathBuf, Result<(), String>)>;

/// What git work on worktrees came to (`git::work`).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum Done {
    /// The look before checking worktree `path`'s branch out in the main
    /// worktree: the untracked files it could bring along, or why it can't.
    CheckoutLooked {
        path: PathBuf,
        result: Result<Vec<Untracked>, String>,
    },
    /// The look before squashing worktree `path`'s branch: why it can't.
    SquashLooked {
        path: PathBuf,
        result: Result<(), String>,
    },
    Deleted(Deleted),
    /// Checking worktree `path`'s branch out in the main worktree, with
    /// what to say once it is, and how many untracked files came along
    /// with it.
    CheckedOut {
        path: PathBuf,
        said: String,
        result: Result<(), String>,
        brought: Result<usize, String>,
    },
    /// Squashing worktree `path`'s branch, called `name`, into `target`.
    Squashed {
        path: PathBuf,
        name: String,
        target: String,
        /// The commit message, kept for the next try when it fails.
        msg: String,
        result: Result<(), String>,
    },
}

/// The lines of `items`, a repository's label before its worktrees.
fn entries(items: &[Item]) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (k, item) in items.iter().enumerate() {
        if k == 0 || items[k - 1].repo != item.repo {
            entries.push(Entry::Repo(item.repo));
        }
        entries.push(Entry::Item(k));
    }
    entries
}

/// How high `entry` is in the list.
fn height(entry: Entry) -> i32 {
    match entry {
        Entry::Repo(_) => chrome::worktrees_label(),
        Entry::Item(_) => chrome::worktrees_row(),
    }
}

/// How high the list is with a view of `page` rows: all of it when it
/// fits, else the page, so it stays put as it scrolls.
fn list_height(items: &[Item], page: usize) -> i32 {
    let all = entries(items).into_iter().map(height).sum();
    room(page).min(all)
}

/// The room for a view of `page` rows.
fn room(page: usize) -> i32 {
    page.max(1) as i32 * chrome::worktrees_row()
}

/// The entries in a view of `page` rows from worktree `first`: its
/// repository's label on top, whatever is scrolled, then what fits; never
/// a label with no worktree under it.
fn shown(items: &[Item], first: usize, page: usize) -> Vec<Entry> {
    let Some(top) = items.get(first) else {
        return Vec::new();
    };
    let room = room(page);
    let mut shown = vec![Entry::Repo(top.repo)];
    let mut h = chrome::worktrees_label();
    for (k, item) in items.iter().enumerate().skip(first) {
        let label = k > first && items[k - 1].repo != item.repo;
        let need = chrome::worktrees_row() + if label { chrome::worktrees_label() } else { 0 };
        if h + need > room && shown.len() > 1 {
            break;
        }
        if label {
            shown.push(Entry::Repo(item.repo));
        }
        shown.push(Entry::Item(k));
        h += need;
    }
    shown
}

/// The entries under a view of `page` rows showing `shown` of `items`
/// that show in part: those reaching into the room its last rows leave,
/// and as far as scrolling part of its first worktree brings up.
fn under(items: &[Item], shown: &[Entry], page: usize) -> Vec<Entry> {
    let (Some(&Entry::Item(first)), Some(&Entry::Item(last))) = (
        shown.iter().find(|e| matches!(e, Entry::Item(_))),
        shown.last(),
    ) else {
        return Vec::new();
    };
    let reach = room(page) + step(items, first);
    let mut h: i32 = shown.iter().copied().map(height).sum();
    let mut under = Vec::new();
    for (k, item) in items.iter().enumerate().skip(last + 1) {
        if h >= reach {
            break;
        }
        if item.repo != items[k - 1].repo {
            under.push(Entry::Repo(item.repo));
            h += chrome::worktrees_label();
        }
        under.push(Entry::Item(k));
        h += chrome::worktrees_row();
    }
    under
}

/// How far scrolling past worktree `first` of `items` moves the list:
/// the next one comes up to its place, with its repository's label when it
/// has one.
fn step(items: &[Item], first: usize) -> i32 {
    match (items.get(first), items.get(first + 1)) {
        (Some(this), Some(next)) if next.repo != this.repo => {
            chrome::worktrees_row() + chrome::worktrees_label()
        }
        _ => chrome::worktrees_row(),
    }
}

/// How far down a list of `items` standing at `pos` (in worktrees, to the
/// fraction) is scrolled, in logical pixels: each worktree scrolled past
/// as far as it moves the list (see `step`).
fn scrolled_px(items: &[Item], pos: f64) -> f64 {
    let first = pos.max(0.0).floor() as usize;
    let past: i32 = (0..first.min(items.len())).map(|i| step(items, i)).sum();
    past as f64 + pos.max(0.0).fract() * step(items, first) as f64
}

/// Where a list of `items` scrolled `px` logical pixels down stands, in
/// worktrees (see `scrolled_px`).
fn standing_at(items: &[Item], px: f64) -> f64 {
    let mut down = 0.0;
    for i in 0..items.len() {
        let h = step(items, i) as f64;
        if px < down + h {
            return i as f64 + (px - down).max(0.0) / h;
        }
        down += h;
    }
    items.len() as f64
}

/// The furthest worktree a view of `page` rows scrolls to: the first from
/// which the rest all fit.
fn last_first(items: &[Item], page: usize) -> usize {
    let Some(last) = items.len().checked_sub(1) else {
        return 0;
    };
    (0..items.len())
        .find(|&f| shown(items, f, page).last() == Some(&Entry::Item(last)))
        .unwrap_or(last)
}

/// What can be done to `wt`, as its row's buttons.
fn buttons(wt: &Worktree) -> Vec<WorktreeButton> {
    let mut buttons = Vec::new();
    if !wt.gone {
        buttons.push(WorktreeButton::Diff);
    }
    if can_checkout(wt) {
        buttons.push(WorktreeButton::Checkout);
    }
    if can_merge(wt) {
        buttons.push(WorktreeButton::Merge);
    }
    if !wt.main {
        buttons.push(WorktreeButton::Delete);
    }
    buttons
}

fn can_merge(wt: &Worktree) -> bool {
    can_checkout(wt) && !wt.merged && !wt.fresh
}

fn can_checkout(wt: &Worktree) -> bool {
    !wt.main && !wt.gone && wt.branch.is_some()
}

/// Deleting `wt` loses nothing: it is clean and merged or without a
/// commit of its own, or its folder is gone.
fn safe_to_delete(wt: &Worktree) -> bool {
    done_with(wt) || (wt.fresh && !wt.dirty && wt.stranded.is_empty())
}

/// `wt` is done with, for a clean-up: merged and clean, or its folder
/// gone. Not a new one with no commit yet: work may be about to start in
/// it.
fn done_with(wt: &Worktree) -> bool {
    wt.gone || (wt.merged && !wt.dirty && wt.stranded.is_empty())
}

/// What deleting `wt` loses, for the second press to confirm.
fn loses(wt: &Worktree) -> String {
    let mut what = Vec::new();
    if wt.dirty {
        what.push("its changes".to_owned());
    }
    if !wt.merged && !wt.fresh {
        what.push("unmerged commits".into());
    }
    match wt.stranded.as_slice() {
        [] => {}
        [one] => what.push(format!("the commits found only in submodule {one}")),
        many => what.push(format!(
            "the commits found only in submodules {}",
            many.join(", ")
        )),
    }
    format!("Press Del again to delete, with {}", what.join(" and "))
}

/// The merged worktrees of the repository whose main worktree is at
/// `main`, which a clean-up deletes.
fn merged_ones<'a>(items: &'a [Item], main: &Path) -> Vec<&'a Item> {
    items
        .iter()
        .filter(|i| i.main == main && !i.wt.main && done_with(&i.wt))
        .collect()
}

/// What the popup lists of `items` (with their repositories' `names`):
/// only the worktrees of the repository whose main worktree is `focus`
/// unless `all`, and those `query` matches by name, path or repository,
/// the best matches first within each repository.
fn filter(
    items: Vec<Item>,
    names: &[String],
    focus: Option<&Path>,
    all: bool,
    query: &str,
) -> Vec<Item> {
    let mut kept: Vec<(Reverse<i32>, Item)> = items
        .into_iter()
        .filter(|i| all || focus.is_none_or(|f| i.main == f))
        .filter_map(|i| {
            let path = shown_path(&i.wt.path, &i.main);
            let text = format!("{} {path} {}", i.wt.name(), names[i.repo]);
            let (score, _) = fuzzy::score(query, &text)?;
            Some((Reverse(score), i))
        })
        .collect();
    kept.sort_by_key(|(score, i)| (i.repo, *score));
    kept.into_iter().map(|(_, i)| i).collect()
}

impl Popup {
    /// Every repository's worktrees when `all`, else the focused one's;
    /// whether that changed what it lists.
    fn scope(&mut self, all: bool) -> bool {
        if self.focus.is_none() || self.all == all {
            return false;
        }
        self.all = all;
        true
    }

    /// The pointer is over `hit`; what the popup takes as hovered.
    fn hovered(&mut self, hit: Option<WorktreesHit>, now: Instant) -> Option<WorktreesHit> {
        self.hover = hit;
        self.calm(now);
        self.hover
    }

    /// Stop the list flung; whether it was.
    pub fn stop_fling(&mut self) -> bool {
        self.scroll.stop_fling()
    }

    /// The selected worktree, by index into `items`.
    fn selected(&self, items: &[Item]) -> Option<usize> {
        let path = self.selected.as_ref()?;
        items.iter().position(|i| &i.wt.path == path)
    }

    /// Select worktree `k` of `items`, scrolling it into a view of `page`
    /// entries.
    fn select(&mut self, items: &[Item], k: usize, page: usize) {
        let Some(item) = items.get(k) else { return };
        self.selected = Some(item.wt.path.clone());
        self.selected_at = k;
        let mut first = self.first_shown(items, page);
        // The first worktree, partly scrolled past, is shown whole.
        if k <= first {
            self.scroll.jump(k as f64);
            return;
        }
        while !shown(items, first, page).contains(&Entry::Item(k)) {
            first += 1;
        }
        self.scroll.jump_row(first);
    }

    /// With the selected worktree gone from `items` (deleted), select the
    /// one that took its place.
    fn keep_selection(&mut self, items: &[Item], page: usize) {
        if self.selected(items).is_none() && !items.is_empty() {
            self.select(items, self.selected_at.min(items.len() - 1), page);
        }
    }

    /// The filter changed, and with it the list, now `items`: the best
    /// match selected while there is a query, else the selection kept when
    /// still listed.
    fn refilter(&mut self, items: &[Item], page: usize) {
        self.armed = None;
        self.scroll.jump(0.0);
        let kept = self.selected(items).filter(|_| self.query.is_empty());
        if let Some(k) = kept.or((!items.is_empty()).then_some(0)) {
            self.select(items, k, page);
        }
    }

    /// The list as it stands for `motion`s in a view of `page` rows of
    /// `items`: in worktrees, a notch one, as high as from its first to
    /// the next.
    fn bounds(&self, items: &[Item], page: usize) -> Bounds {
        let first = self.first_shown(items, page);
        let unit = step(items, first) as f64;
        Bounds {
            max: last_first(items, page) as f64,
            notch: 1.0,
            unit,
            next: step(items, first + 1) as f64,
            prev: first.checked_sub(1).map_or(unit, |i| step(items, i) as f64),
            view: list_height(items, page) as f64,
        }
    }

    /// The wheel or the touchpad moved the list of `items` at `now`.
    fn scroll_by(&mut self, motion: Motion, now: Instant, items: &[Item], page: usize) {
        let bounds = self.bounds(items, page);
        self.scroll.apply(motion, now, bounds);
        self.calm(now);
    }

    /// Stand the list of `items` `px` pixels down, as its scrollbar's
    /// thumb held there puts it.
    fn stand_at(&mut self, px: f64, items: &[Item], page: usize) {
        let max = last_first(items, page) as f64;
        self.scroll.jump(standing_at(items, px).clamp(0.0, max));
    }

    /// Move the list on to `now`; whether it still moves.
    fn tick(&mut self, now: Instant, items: &[Item], page: usize) -> bool {
        let bounds = self.bounds(items, page);
        let moving = self.scroll.tick(now, bounds);
        self.calm(now);
        moving
    }

    /// Nothing is under the pointer on the entries while they move under
    /// it: their highlight would flicker.
    fn calm(&mut self, now: Instant) {
        if self.scroll.moving(now)
            && matches!(
                self.hover,
                Some(WorktreesHit::Entry(_) | WorktreesHit::Button(..))
            )
        {
            self.hover = None;
        }
    }

    /// The first worktree in a view of `page` rows, as scrolled.
    fn first_shown(&self, items: &[Item], page: usize) -> usize {
        self.scroll.first().min(last_first(items, page))
    }

    /// The entries a view of `page` rows shows, then those under it shown
    /// in part, with the part of its first worktree scrolled past.
    /// Selection and keys keep to the view's own entries.
    fn in_view(&self, items: &[Item], page: usize) -> (Vec<Entry>, f64) {
        let first = self.first_shown(items, page);
        let mut shown = shown(items, first, page);
        // None once the list shows its end.
        let part = if first < last_first(items, page) {
            self.scroll.part()
        } else {
            0.0
        };
        let under = under(items, &shown, page);
        shown.extend(under);
        (shown, part)
    }

    /// A key for the filter, if it takes it: what it did to the filter
    /// (`Edit::Changed`: the list is to be filtered again). It edits the
    /// query; Tab flips the scope; Esc clears the query.
    fn filter_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) -> Option<Edit> {
        match self.query.key(mods, sym, typed) {
            Edit::Ignored => {}
            edit => {
                self.armed = None;
                return Some(edit);
            }
        }
        match key_table::press(KEYS, &self.key_ctx(), mods, sym) {
            Some(Key::Scope) => self.all = !self.all,
            Some(Key::Clear) => self.query.clear(),
            _ => return None,
        }
        Some(Edit::Changed)
    }

    /// What the keys read of the popup now.
    fn key_ctx(&self) -> KeyCtx {
        KeyCtx {
            scope: self.focus.is_some(),
            query: !self.query.is_empty(),
        }
    }

    /// A key, over `items` in a view of `page` entries; what to do, if
    /// anything. Any key but the one confirming it takes back what was
    /// armed.
    fn key(
        &mut self,
        mods: &ModifiersState,
        sym: Keysym,
        items: &[Item],
        page: usize,
    ) -> Option<Outcome> {
        let armed = self.armed.take();
        if mods.alt || mods.logo {
            return None;
        }
        let ctrl = mods.ctrl;
        self.keep_selection(items, page);
        let k = self.selected(items);
        let item = k.map(|k| &items[k]);
        let step = |by: isize| {
            let n = items.len() as isize;
            match k {
                _ if n == 0 => None,
                Some(k) => Some((k as isize + by).clamp(0, n - 1) as usize),
                None => Some(0),
            }
        };
        let path =
            |when: fn(&Worktree) -> bool| item.filter(|i| when(&i.wt)).map(|i| i.wt.path.clone());
        match key_table::press(KEYS, &self.key_ctx(), mods, sym) {
            Some(Key::Close) => return Some(Outcome::Close),
            Some(Key::Diff) => return path(|wt| !wt.gone).map(Outcome::Diff),
            Some(Key::Merge) => return path(can_merge).map(Outcome::Merge),
            Some(Key::Checkout) => return path(can_checkout).map(Outcome::Checkout),
            Some(Key::Open) => return path(|wt| !wt.gone).map(Outcome::Open),
            Some(Key::Copy) => return path(|_| true).map(Outcome::Copy),
            Some(Key::Refresh) => return Some(Outcome::Refresh),
            Some(Key::Delete) => return self.delete(item?, armed),
            Some(Key::CleanUp) => {
                let main = item?.main.clone();
                if merged_ones(items, &main).is_empty() {
                    return None;
                }
                if armed == Some(Armed::CleanUp(main.clone())) {
                    return Some(Outcome::CleanUp(main));
                }
                self.armed = Some(Armed::CleanUp(main));
                return None;
            }
            Some(Key::Scope | Key::Clear) | None => {}
        }
        match sym {
            Keysym::Down | Keysym::KP_Down => {
                let k = step(1)?;
                self.select(items, k, page);
            }
            Keysym::Up | Keysym::KP_Up => {
                let k = step(-1)?;
                self.select(items, k, page);
            }
            Keysym::j | Keysym::J if ctrl && !mods.shift => {
                let k = step(1)?;
                self.select(items, k, page);
            }
            Keysym::k | Keysym::K if ctrl && !mods.shift => {
                let k = step(-1)?;
                self.select(items, k, page);
            }
            Keysym::Page_Down | Keysym::KP_Page_Down => {
                let k = step(page.max(1) as isize)?;
                self.select(items, k, page);
            }
            Keysym::Page_Up | Keysym::KP_Page_Up => {
                let k = step(-(page.max(1) as isize))?;
                self.select(items, k, page);
            }
            Keysym::Home | Keysym::KP_Home if !items.is_empty() => self.select(items, 0, page),
            Keysym::End | Keysym::KP_End if !items.is_empty() => {
                self.select(items, items.len() - 1, page);
            }
            _ => {}
        }
        None
    }

    /// Delete `item`: at once when that loses nothing, else once asked
    /// twice (`armed` says what the press before asked).
    fn delete(&mut self, item: &Item, armed: Option<Armed>) -> Option<Outcome> {
        if item.wt.main {
            return None;
        }
        let path = item.wt.path.clone();
        if safe_to_delete(&item.wt) {
            return Some(Outcome::Delete { path, force: false });
        }
        if armed == Some(Armed::Delete(path.clone())) {
            return Some(Outcome::Delete { path, force: true });
        }
        self.armed = Some(Armed::Delete(path));
        None
    }

    /// A click on `hit`, over `items` in a view of `page` entries.
    fn click(&mut self, hit: WorktreesHit, items: &[Item], page: usize) -> Option<Outcome> {
        let (shown, _) = self.in_view(items, page);
        let at = |i: usize| match shown.get(i) {
            Some(Entry::Item(k)) => Some(*k),
            _ => None,
        };
        match hit {
            WorktreesHit::Panel
            | WorktreesHit::Query
            | WorktreesHit::Scope(_)
            | WorktreesHit::Hint(_) => {
                self.armed = None;
                None
            }
            WorktreesHit::Entry(i) => {
                let k = at(i)?;
                let keep = self.selected(items) == Some(k);
                if !keep {
                    self.armed = None;
                }
                self.select(items, k, page);
                None
            }
            WorktreesHit::Button(i, button) => {
                let k = at(i)?;
                self.select(items, k, page);
                let ctrl = ModifiersState {
                    ctrl: true,
                    ..ModifiersState::default()
                };
                let ctrl_shift = ModifiersState {
                    shift: true,
                    ..ctrl
                };
                let (mods, sym) = match button {
                    WorktreeButton::Diff => (ModifiersState::default(), Keysym::Return),
                    WorktreeButton::Checkout => (ctrl, Keysym::s),
                    WorktreeButton::Merge => (ctrl_shift, Keysym::S),
                    WorktreeButton::Delete => (ModifiersState::default(), Keysym::Delete),
                };
                self.key(&mods, sym, items, page)
            }
        }
    }

    /// What it shows of `items` in a view of `page` entries, with the
    /// repositories' `names`, the worktrees being worked on `busy`.
    fn view(
        &self,
        items: &[Item],
        names: &[String],
        busy: &HashMap<PathBuf, &'static str>,
        page: usize,
    ) -> WorktreesView {
        let (shown, part) = self.in_view(items, page);
        let selected = self.selected(items);
        let entries = shown
            .iter()
            .map(|entry| match *entry {
                Entry::Repo(r) => WorktreeEntry::Repo(names[r].clone()),
                Entry::Item(k) => {
                    let item = &items[k];
                    let wt = &item.wt;
                    let state = if let Some(doing) = busy.get(&wt.path) {
                        LineState::Busy((*doing).into())
                    } else if self.armed == Some(Armed::Delete(wt.path.clone())) {
                        LineState::Armed(loses(wt))
                    } else if self.armed == Some(Armed::CleanUp(item.main.clone()))
                        && !wt.main
                        && done_with(wt)
                    {
                        LineState::Armed("Press Shift+Del again to delete the merged ones".into())
                    } else if wt.needs_attention() {
                        LineState::Attention
                    } else {
                        LineState::Settled
                    };
                    WorktreeEntry::Worktree(WorktreeLine {
                        name: wt.name(),
                        path: shown_path(&wt.path, &item.main),
                        dirty: wt.dirty,
                        tag: wt.tag().into(),
                        state,
                        buttons: buttons(wt),
                    })
                }
            })
            .collect();
        let label = |key: &Key| {
            match key {
                Key::Diff => "diff",
                Key::Checkout => "check out in main",
                Key::Merge => "squash into main",
                Key::Delete => "delete",
                Key::CleanUp => "delete merged",
                Key::Open => "open in a tab",
                Key::Copy => "copy path",
                Key::Refresh => "refresh",
                Key::Scope if self.all => "this workspace",
                Key::Scope => "all workspaces",
                Key::Clear => "clear",
                Key::Close => "close",
            }
            .to_owned()
        };
        let hints = (key_table::hints(KEYS, &self.key_ctx(), label).into_iter())
            .map(|(k, w)| (k.to_owned(), w))
            .collect();
        let empty = if !self.query.is_empty() {
            "No worktrees match"
        } else {
            "No worktrees besides the main ones"
        };
        WorktreesView {
            entries,
            list_height: list_height(items, page),
            selected: shown
                .iter()
                .position(|e| selected.is_some_and(|k| *e == Entry::Item(k))),
            hover: self.hover,
            hints,
            query: self.query.line(),
            all: self.all,
            repo: self.focus.as_ref().map(|f| {
                f.file_name()
                    .map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().into())
            }),
            empty: empty.into(),
            part,
            overscroll: self.scroll.overscroll(),
            bar: {
                let max = last_first(items, page);
                (max > 0).then(|| {
                    let down = scrolled_px(items, self.scroll.pos().clamp(0.0, max as f64));
                    let total = scrolled_px(items, max as f64) + list_height(items, page) as f64;
                    chrome::ListBar { down, total }
                })
            },
        }
    }
}

/// Where worktree `path` is, from its repository's main worktree at `main`
/// (the main one by its own place).
fn shown_path(path: &Path, main: &Path) -> String {
    match path.strip_prefix(main) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
        _ => paths::display(path, crate::home_dir().as_deref(), 60),
    }
}

impl WorktreeJobs {
    /// The worktrees squashed that read as merged among `items`
    /// now, by name and path: no longer waited for. Those still unmerged
    /// are waited for on; those gone are not.
    fn squashed(&mut self, items: &[Item]) -> Vec<(String, PathBuf)> {
        let mut squashed = Vec::new();
        for path in std::mem::take(&mut self.merging) {
            match items.iter().find(|i| i.wt.path == path) {
                Some(item) if item.wt.merged => squashed.push((item.wt.name(), path)),
                Some(_) => {
                    self.merging.insert(path);
                }
                None => {}
            }
        }
        squashed
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct WorktreesPopup;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_table_agrees_with_itself() {
        let ctxs = [(false, false), (false, true), (true, false), (true, true)];
        key_table::check(KEYS, &ctxs.map(|(scope, query)| KeyCtx { scope, query }));
    }

    #[test]
    fn a_squashed_worktree_is_told_once_merged_and_waited_for_till_then() {
        let mut worktrees = WorktreeJobs::default();
        let mut merged = item(0, "done", false, true, false);
        merged.wt.path = "/wt/done".into();
        let mut open = item(0, "open", false, false, false);
        open.wt.path = "/wt/open".into();
        for path in ["/wt/done", "/wt/open", "/wt/gone"] {
            worktrees.merging.insert(path.into());
        }
        let told = worktrees.squashed(&[merged, open]);
        assert_eq!(told, [("done".to_owned(), PathBuf::from("/wt/done"))]);
        let waiting: Vec<_> = worktrees.merging.iter().collect();
        assert_eq!(waiting, [Path::new("/wt/open")]);
    }
    fn item(repo: usize, name: &str, main: bool, merged: bool, dirty: bool) -> Item {
        Item {
            repo,
            main: "/src/r".into(),
            common: "/src/r/.git".into(),
            target: "main".into(),
            workspace: 0,
            wt: Worktree {
                path: if main {
                    "/src/r".into()
                } else {
                    format!("/src/r/.wt/{name}").into()
                },
                branch: Some(name.into()),
                main,
                merged,
                dirty,
                ..Worktree::default()
            },
        }
    }

    pub(super) fn items() -> Vec<Item> {
        vec![
            item(0, "main", true, false, false),
            item(0, "wip", false, false, true),
            item(0, "done", false, true, false),
        ]
    }

    fn press(popup: &mut Popup, sym: Keysym, items: &[Item]) -> Option<Outcome> {
        popup.key(&ModifiersState::default(), sym, items, 10)
    }

    fn ctrl() -> ModifiersState {
        ModifiersState {
            ctrl: true,
            ..Default::default()
        }
    }

    fn ctrl_shift() -> ModifiersState {
        ModifiersState {
            shift: true,
            ..ctrl()
        }
    }

    #[test]
    fn a_delete_losing_work_is_asked_twice() {
        let items = items();
        let mut popup = Popup::default();
        popup.select(&items, 1, 10);
        assert_eq!(press(&mut popup, Keysym::Delete, &items), None);
        assert_eq!(popup.armed, Some(Armed::Delete("/src/r/.wt/wip".into())));
        assert_eq!(
            press(&mut popup, Keysym::Delete, &items),
            Some(Outcome::Delete {
                path: "/src/r/.wt/wip".into(),
                force: true
            })
        );
        // Any other key takes it back.
        press(&mut popup, Keysym::Delete, &items);
        press(&mut popup, Keysym::Down, &items);
        assert_eq!(popup.armed, None);
        // A merged, clean one goes at once.
        assert_eq!(
            press(&mut popup, Keysym::Delete, &items),
            Some(Outcome::Delete {
                path: "/src/r/.wt/done".into(),
                force: false
            })
        );
        // The main one stays.
        popup.select(&items, 0, 10);
        assert_eq!(press(&mut popup, Keysym::Delete, &items), None);
        assert_eq!(popup.armed, None);
    }

    #[test]
    fn a_new_worktree_goes_at_once_but_not_in_a_clean_up() {
        let mut items = items();
        let mut new = item(0, "new", false, false, false);
        new.wt.fresh = true;
        items.push(new);
        let mut popup = Popup::default();
        popup.select(&items, 3, 10);
        assert_eq!(
            press(&mut popup, Keysym::Delete, &items),
            Some(Outcome::Delete {
                path: "/src/r/.wt/new".into(),
                force: false
            })
        );
        let cleaned: Vec<_> = merged_ones(&items, Path::new("/src/r"))
            .iter()
            .map(|i| i.wt.name())
            .collect();
        assert_eq!(cleaned, ["done"]);
        // With changes, it asks twice, for those only.
        items[3].wt.dirty = true;
        assert_eq!(press(&mut popup, Keysym::Delete, &items), None);
        assert_eq!(
            loses(&items[3].wt),
            "Press Del again to delete, with its changes"
        );
        // Clean, but a submodule has commits found nowhere else.
        items[3].wt.dirty = false;
        items[3].wt.stranded = vec!["lib".into()];
        assert!(!safe_to_delete(&items[3].wt));
        assert_eq!(
            loses(&items[3].wt),
            "Press Del again to delete, with the commits found only in submodule lib"
        );
    }

    #[test]
    fn keys_ask_for_what_the_worktree_allows() {
        let items = items();
        let mut popup = Popup::default();
        popup.select(&items, 0, 10);
        assert_eq!(popup.key(&ctrl_shift(), Keysym::S, &items, 10), None);
        assert_eq!(popup.key(&ctrl(), Keysym::s, &items, 10), None);
        assert_eq!(
            press(&mut popup, Keysym::Return, &items),
            Some(Outcome::Diff("/src/r".into()))
        );
        // Ctrl+D is half a page down, as in a diff: Enter opens it.
        assert_ne!(
            popup.key(&ctrl(), Keysym::d, &items, 10),
            Some(Outcome::Diff("/src/r".into()))
        );
        // Letters alone are for the filter.
        assert_eq!(press(&mut popup, Keysym::d, &items), None);
        // Ctrl+J and Ctrl+K move the selection.
        popup.key(&ctrl(), Keysym::j, &items, 10);
        popup.key(&ctrl(), Keysym::j, &items, 10);
        popup.key(&ctrl(), Keysym::k, &items, 10);
        assert_eq!(popup.selected(&items), Some(1));
        assert_eq!(
            popup.key(&ctrl(), Keysym::r, &items, 10),
            Some(Outcome::Refresh)
        );
        assert_eq!(
            popup.key(&ctrl_shift(), Keysym::S, &items, 10),
            Some(Outcome::Merge("/src/r/.wt/wip".into()))
        );
        assert_eq!(
            popup.key(&ctrl(), Keysym::s, &items, 10),
            Some(Outcome::Checkout("/src/r/.wt/wip".into()))
        );
        press(&mut popup, Keysym::End, &items);
        assert_eq!(popup.key(&ctrl_shift(), Keysym::S, &items, 10), None);
        // A merged one is checked out still.
        assert_eq!(
            popup.key(&ctrl(), Keysym::s, &items, 10),
            Some(Outcome::Checkout("/src/r/.wt/done".into()))
        );
        assert_eq!(
            press(&mut popup, Keysym::Escape, &items),
            Some(Outcome::Close)
        );
        // Shift+Delete twice deletes the merged ones.
        let shift = ModifiersState {
            shift: true,
            ..Default::default()
        };
        popup.select(&items, 1, 10);
        assert_eq!(popup.key(&shift, Keysym::Delete, &items, 10), None);
        assert_eq!(popup.armed, Some(Armed::CleanUp("/src/r".into())));
        assert_eq!(
            popup.key(&shift, Keysym::Delete, &items, 10),
            Some(Outcome::CleanUp("/src/r".into()))
        );
        // The deleted one's place goes to the next.
        let rest = [items[0].clone(), items[2].clone()];
        assert_eq!(
            popup.key(&ctrl(), Keysym::c, &rest, 10),
            Some(Outcome::Copy("/src/r/.wt/done".into()))
        );
    }

    #[test]
    fn the_view_has_a_label_per_repository_and_scrolls() {
        let mut items = items();
        let mut other = item(1, "other", true, false, false);
        (other.main, other.wt.path) = ("/src/s".into(), "/src/s".into());
        items.push(other);
        assert_eq!(
            entries(&items),
            vec![
                Entry::Repo(0),
                Entry::Item(0),
                Entry::Item(1),
                Entry::Item(2),
                Entry::Repo(1),
                Entry::Item(3),
            ]
        );
        let names = vec!["r".to_owned(), "s".to_owned()];
        let mut popup = Popup::default();
        let view = |popup: &Popup| popup.view(&items, &names, &HashMap::new(), 3);
        let height = view(&popup).list_height;
        assert_eq!(height, 3 * chrome::worktrees_row());
        // Scrolled to the second worktree, its repository's label stays on top.
        popup.scroll.jump(1.0);
        let scrolled = view(&popup);
        assert_eq!(scrolled.entries[0], WorktreeEntry::Repo("r".into()));
        assert!(matches!(&scrolled.entries[1], WorktreeEntry::Worktree(l) if l.name == "wip"));
        assert_eq!(scrolled.list_height, height);
        // A label never comes without a worktree under it.
        assert!(matches!(
            scrolled.entries.last(),
            Some(WorktreeEntry::Worktree(_))
        ));
        popup.select(&items, 3, 3);
        let v = view(&popup);
        assert_eq!(v.entries[0], WorktreeEntry::Repo("s".into()));
        assert_eq!(v.selected, Some(1));
        assert_eq!(v.list_height, height);
        popup.select(&items, 0, 3);
        let v = view(&popup);
        assert_eq!(v.entries[0], WorktreeEntry::Repo("r".into()));
        assert_eq!(v.selected, Some(1));
    }

    #[test]
    fn the_scrollbar_thumb_stands_the_list_where_it_is_dragged() {
        let mut items = items();
        items.push(item(0, "a", false, false, false));
        items.push(item(0, "b", false, false, false));
        let mut other = item(1, "other", true, false, false);
        (other.main, other.wt.path) = ("/src/s".into(), "/src/s".into());
        items.push(other);
        let names = vec!["r".to_owned(), "s".to_owned()];
        let view = |popup: &Popup| popup.view(&items, &names, &HashMap::new(), 3);
        let (row, label) = (
            chrome::worktrees_row() as f64,
            chrome::worktrees_label() as f64,
        );
        // Past "b", the next repository's label comes up with "other".
        assert_eq!(scrolled_px(&items, 5.0), 5.0 * row + label);
        assert_eq!(scrolled_px(&items, 4.5), 4.0 * row + (row + label) / 2.0);
        assert_eq!(standing_at(&items, 4.0 * row + (row + label) / 2.0), 4.5);
        let mut popup = Popup::default();
        popup.select(&items, 0, 3);
        assert_eq!(view(&popup).bar.unwrap().down, 0.0);
        // Part of a row down.
        popup.stand_at(1.5 * row, &items, 3);
        let v = view(&popup);
        assert_eq!((v.part, v.bar.unwrap().down), (0.5, 1.5 * row));
        // No further than the end.
        popup.stand_at(1e6, &items, 3);
        let bar = view(&popup).bar.unwrap();
        assert_eq!(bar.down, bar.total - view(&popup).list_height as f64);
        // All shown, there is none.
        let few = &items[..2];
        let fits = popup.view(few, &names, &HashMap::new(), 3);
        assert_eq!(fits.bar, None);
    }

    #[test]
    fn a_touchpad_scrolls_by_parts_of_a_row() {
        let mut items = items();
        items.push(item(0, "a", false, false, false));
        items.push(item(0, "b", false, false, false));
        let mut other = item(1, "other", true, false, false);
        (other.main, other.wt.path) = ("/src/s".into(), "/src/s".into());
        items.push(other);
        let names = vec!["r".to_owned(), "s".to_owned()];
        let view = |popup: &Popup| popup.view(&items, &names, &HashMap::new(), 3);
        let shown = |popup: &Popup| -> Vec<String> {
            view(popup)
                .entries
                .iter()
                .map(|entry| match entry {
                    WorktreeEntry::Repo(name) => format!("# {name}"),
                    WorktreeEntry::Worktree(line) => line.name.clone(),
                })
                .collect()
        };
        let key = |popup: &mut Popup, sym: Keysym| {
            popup.key(&ModifiersState::default(), sym, &items, 3);
        };
        let (t, row) = (Instant::now(), chrome::worktrees_row() as f64);
        let finger = |popup: &mut Popup, rows: f64, time: u32| {
            let motion = Motion::Finger {
                px: rows * row,
                time,
            };
            popup.scroll_by(motion, t, &items, 3);
        };
        let mut popup = Popup::default();
        popup.select(&items, 0, 3);
        // Under the page, already at rest, what shows in its last rows'
        // room and as it scrolls part of a row.
        assert_eq!(shown(&popup), ["# r", "main", "wip", "done", "a"]);
        assert_eq!(view(&popup).part, 0.0);
        finger(&mut popup, 1.5, 0);
        assert_eq!(view(&popup).part, 0.5);
        assert_eq!(shown(&popup), ["# r", "wip", "done", "a", "b"]);
        assert_eq!(view(&popup).list_height, 3 * chrome::worktrees_row());
        // The next repository's label and worktree come with it.
        popup.scroll.jump(4.0);
        assert_eq!(shown(&popup), ["# r", "b", "# s", "other"]);
        // Up past the top holds the list whole, stretched down; so does
        // its end, stretched up.
        finger(&mut popup, -9.0, 8);
        assert_eq!(view(&popup).part, 0.0);
        assert!(view(&popup).overscroll > 0.0);
        assert_eq!(shown(&popup), ["# r", "main", "wip", "done", "a"]);
        popup.scroll.jump(0.0);
        finger(&mut popup, 9.5, 16);
        assert_eq!(view(&popup).part, 0.0);
        assert!(view(&popup).overscroll < 0.0);
        assert_eq!(shown(&popup), ["# s", "other"]);
        // Keys moving the list, or selecting the worktree scrolled past
        // in part, drop the part.
        popup.scroll.jump(2.5);
        assert_eq!(view(&popup).part, 0.5);
        key(&mut popup, Keysym::End);
        assert_eq!(view(&popup).part, 0.0);
        popup.scroll.jump(2.5);
        assert_eq!(view(&popup).part, 0.5);
        key(&mut popup, Keysym::Home);
        assert_eq!(view(&popup).part, 0.0);
        assert_eq!(shown(&popup), ["# r", "main", "wip", "done", "a"]);
        // Keys keep to the page: a worktree under it is scrolled in.
        key(&mut popup, Keysym::Down);
        key(&mut popup, Keysym::Down);
        assert_eq!(popup.first_shown(&items, 3), 1);
        assert_eq!(view(&popup).selected, Some(2));
        // So is one clicked.
        key(&mut popup, Keysym::Home);
        finger(&mut popup, 0.5, 24);
        popup.click(WorktreesHit::Entry(3), &items, 3);
        assert_eq!(popup.selected(&items), Some(2));
        assert_eq!(popup.first_shown(&items, 3), 1);
        assert_eq!(view(&popup).part, 0.0);
    }

    #[test]
    fn a_moving_list_glides_settles_and_shows_no_hover_meanwhile() {
        let mut items = items();
        items.push(item(0, "a", false, false, false));
        let mut other = item(1, "other", true, false, false);
        (other.main, other.wt.path) = ("/src/s".into(), "/src/s".into());
        items.push(other);
        let mut popup = Popup {
            hover: Some(WorktreesHit::Entry(2)),
            ..Popup::default()
        };
        // From the last worktree of a repository, a notch scrolls to the
        // next one's first, its label and all.
        popup.scroll.jump(3.0);
        assert_eq!(
            popup.bounds(&items, 3).unit,
            (chrome::worktrees_row() + chrome::worktrees_label()) as f64
        );
        let t = Instant::now();
        popup.scroll_by(Motion::Notches(1.0), t, &items, 3);
        assert_eq!(popup.hover, None);
        let mut now = t;
        let mut moving = true;
        for _ in 0..60 {
            now += std::time::Duration::from_millis(8);
            moving = popup.tick(now, &items, 3);
            if !moving {
                break;
            }
            assert!(popup.scroll.part() > 0.0);
        }
        assert!(!moving);
        assert_eq!((popup.scroll.first(), popup.scroll.part()), (4, 0.0));
        // At rest, the pointer finds the rows again.
        popup.hover = Some(WorktreesHit::Entry(1));
        popup.calm(now);
        assert_eq!(popup.hover, Some(WorktreesHit::Entry(1)));
    }

    #[test]
    fn the_popup_takes_the_hover_and_the_scope_it_is_given() {
        let now = Instant::now();
        let mut popup = Popup::default();
        let hit = Some(WorktreesHit::Entry(1));
        assert_eq!(popup.hovered(hit, now), hit);
        // A moving list shows no hover on its rows.
        let mut items = items();
        items.push(item(0, "a", false, false, false));
        let mut other = item(1, "other", true, false, false);
        (other.main, other.wt.path) = ("/src/s".into(), "/src/s".into());
        items.push(other);
        popup.scroll.jump(3.0);
        popup.scroll_by(Motion::Notches(1.0), now, &items, 3);
        assert_eq!(popup.hovered(hit, now), None);
        // With no repository of its own, it lists them all already.
        assert!(!popup.scope(true));
        popup.focus = Some("/src/r".into());
        assert!(popup.scope(true) && popup.all);
        assert!(!popup.scope(true));
        assert!(popup.scope(false) && !popup.all);
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn the_popup_is_open_as_the_ui_says() {
        use crate::overlay::Popup as _;
        let mut ui = crate::ui::Ui::default();
        assert_eq!(WorktreesPopup.open_in(&ui), Some(false));
        ui.overlays.worktrees.show(Popup::default());
        assert_eq!(WorktreesPopup.open_in(&ui), Some(true));
        // Put aside for a diff, it is not open till it comes back.
        ui.overlays.worktrees.park();
        assert_eq!(WorktreesPopup.open_in(&ui), Some(false));
        ui.overlays.worktrees.unpark();
        assert_eq!(WorktreesPopup.open_in(&ui), Some(true));
    }

    /// Two repositories: gerdr at /src/r (main, wip, done) and herdr at
    /// /src/s (its main, s, and feature).
    fn two_repos() -> (Vec<String>, Vec<Item>) {
        let mut items = items();
        for (name, main) in [("s", true), ("feature", false)] {
            let mut i = item(1, name, main, false, false);
            i.main = "/src/s".into();
            i.wt.path = if main {
                "/src/s".into()
            } else {
                format!("/src/s/.wt/{name}").into()
            };
            items.push(i);
        }
        (vec!["gerdr".into(), "herdr".into()], items)
    }

    fn names_of(items: &[Item]) -> Vec<String> {
        items.iter().map(|i| i.wt.name()).collect()
    }

    #[test]
    fn the_filter_scopes_and_searches() {
        let (names, items) = two_repos();
        let r = Some(Path::new("/src/r"));
        let scoped = filter(items.clone(), &names, r, false, "");
        assert_eq!(names_of(&scoped), ["main", "wip", "done"]);
        let all = filter(items.clone(), &names, r, true, "");
        assert_eq!(all.len(), 5);
        assert_eq!(
            names_of(&filter(items.clone(), &names, r, true, "wip")),
            ["wip"]
        );
        // The repository's name matches its rows.
        let by_repo = filter(items.clone(), &names, r, true, "herdr");
        assert_eq!(names_of(&by_repo), ["s", "feature"]);
        // Scoped, the other repository stays out whatever is typed.
        assert!(filter(items.clone(), &names, r, false, "feature").is_empty());
        // With no repository of its own, everything is listed.
        assert_eq!(filter(items, &names, None, false, "").len(), 5);
    }

    #[test]
    fn typing_filters_tab_scopes_and_esc_clears_then_closes() {
        let mut popup = Popup {
            focus: Some("/src/r".into()),
            ..Popup::default()
        };
        let none = ModifiersState::default();
        let typed = |popup: &mut Popup, c: char| {
            let sym = Keysym::from_char(c);
            popup.filter_key(&none, sym, sym)
        };
        assert_eq!(typed(&mut popup, 'w'), Some(Edit::Changed));
        assert_eq!(&*popup.query, "w");
        // Ctrl with a letter is left to the list.
        assert_eq!(popup.filter_key(&ctrl(), Keysym::m, Keysym::m), None);
        let tab = popup.filter_key(&none, Keysym::Tab, Keysym::Tab);
        assert_eq!(tab, Some(Edit::Changed));
        assert!(popup.all);
        let esc = popup.filter_key(&none, Keysym::Escape, Keysym::Escape);
        assert_eq!(esc, Some(Edit::Changed));
        assert!(popup.query.is_empty());
        // Esc with nothing typed is the list's: it closes.
        assert_eq!(
            popup.filter_key(&none, Keysym::Escape, Keysym::Escape),
            None
        );
        // Without a repository of its own there is no scope to flip.
        popup.focus = None;
        assert_eq!(popup.filter_key(&none, Keysym::Tab, Keysym::Tab), None);
    }

    #[test]
    fn a_new_filter_selects_the_best_match() {
        let (names, items) = two_repos();
        let mut popup = Popup::default();
        popup.select(&items, 1, 10);
        popup.query.set("feat");
        let kept = filter(items.clone(), &names, None, true, &popup.query);
        popup.refilter(&kept, 10);
        assert_eq!(
            popup.selected.as_deref(),
            Some(Path::new("/src/s/.wt/feature"))
        );
        // Cleared, the selection stays where it is.
        popup.query.clear();
        popup.refilter(&items, 10);
        assert_eq!(
            popup.selected.as_deref(),
            Some(Path::new("/src/s/.wt/feature"))
        );
    }
}

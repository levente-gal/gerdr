//! A feature stage's file in a tab of its own: flat across the tab, not a
//! popup. The tab (`TabKind::Review`) shows the file rendered, its review,
//! or the two side by side (`DocMode::choices`); it opens on the page, where
//! the file is read and commented on as drawn. The switch in the header and
//! Ctrl+Shift+V move between them. It is the same review as ever
//! (`WorktreeDiff`, painted by the repositories panel's own `ReposLayers`),
//! and the file's page (`doc_page`) is painted by gerdr where the flat panel
//! leaves a hole (`ReposLayout::page`).
//!
//! The review owns the keys, but in Preview, where the page scrolls by them
//! and only what acts on the file reaches the review (`page_key`). A click
//! on a block of the page puts the review's caret on the line clicked, and
//! the two scroll together, each standing with the line of the file the
//! other has at its top (`DiffView::top_line`); a caret moved off the page
//! moves the page as little as shows its block. The gap between them drags
//! their split, kept in `state.json`.
//!
//! The tab is saved and comes back on its file and mode; one whose feature
//! is gone doesn't. Esc goes back to the feature's tab and closes the
//! file's, but for one with a comment being written.

#[cfg(feature = "desktop")]
mod desktop;

use serde::{Deserialize, Serialize};

use crate::{
    chrome::{self, DOCK_SHARE_MAX, DOCK_SHARE_MIN, DocPageView, ModeSwitch, Rect},
    features::{
        file_page::{self, Page, Shows, Spot},
        page_search,
        stages::doc_review::DocFile,
    },
    git::{
        repos::review::{self, Review},
        worktrees::diff::{DocOf, WorktreeDiff},
    },
    text::doc_page::DocPage,
};

/// The key going round a file's tab's modes.
pub const PREVIEW_KEY: &str = "Ctrl+Shift+V";

/// How far, in lines, the review may move before its page follows.
const SCROLL_STILL: f64 = 0.01;

/// What a file's tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DocMode {
    /// The file rendered, with the page holding the keys.
    #[default]
    Preview,
    /// Its review across the tab.
    Review,
    /// The two side by side, the review holding the keys.
    Split,
}

impl DocMode {
    /// All of them, in the order the switch shows them.
    pub const ALL: [DocMode; 3] = [DocMode::Preview, DocMode::Review, DocMode::Split];

    /// What the switch calls it.
    pub fn label(self) -> &'static str {
        match self {
            DocMode::Preview => "Preview",
            DocMode::Review => "Review",
            DocMode::Split => "Split",
        }
    }

    /// What `file`'s tab can show, in the order the switch shows them: a
    /// file the user reads or comments on has all, a list of changes only
    /// its review.
    pub fn choices(file: DocFile) -> &'static [DocMode] {
        match file {
            DocFile::Stage(_)
            | DocFile::ChatPlan(_)
            | DocFile::Evidence
            | DocFile::Decisions
            | DocFile::BuildLog
            | DocFile::Research(_)
            | DocFile::Findings
            | DocFile::FixPlan
            | DocFile::ConflictPlan(_)
            | DocFile::Retro
            | DocFile::Proposal(_) => &DocMode::ALL,
            DocFile::PlanChanges | DocFile::DraftChanges(..) | DocFile::Suggestions => {
                &[DocMode::Review]
            }
        }
    }

    /// The next one round of `file`'s, on an output `wide` enough for Split
    /// or not.
    pub fn next(self, file: DocFile, wide: bool) -> DocMode {
        let round: Vec<DocMode> = (Self::choices(file).iter().copied())
            .filter(|m| wide || *m != DocMode::Split)
            .collect();
        let at = round.iter().position(|m| *m == self);
        at.map_or(round[0], |at| round[(at + 1) % round.len()])
    }

    /// What a new tab of `file` opens on: its page, read and commented on
    /// as it is drawn; a list of changes, its review.
    pub fn default_for(file: DocFile) -> DocMode {
        match file {
            DocFile::Stage(_)
            | DocFile::FixPlan
            | DocFile::ConflictPlan(_)
            | DocFile::Retro
            | DocFile::Proposal(_)
            | DocFile::ChatPlan(_)
            | DocFile::Evidence
            | DocFile::Decisions
            | DocFile::BuildLog
            | DocFile::Research(_)
            | DocFile::Findings => DocMode::Preview,
            DocFile::PlanChanges | DocFile::DraftChanges(..) | DocFile::Suggestions => {
                DocMode::Review
            }
        }
    }

    /// This one as `file`'s tab can show it: a tab saved on a mode it no
    /// longer has comes back on what it opens on.
    pub fn of(self, file: DocFile) -> DocMode {
        match Self::choices(file).contains(&self) {
            true => self,
            false => Self::default_for(file),
        }
    }
}

/// A file's tab, saved with the tabs (see `TabRecord`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocRecord {
    pub file: DocFile,
    pub mode: DocMode,
}

/// Which of a file's tab's panes has the keys in Split: the one pressed
/// on last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    Review,
    Page,
}

/// Where each block is down a page, top and bottom (`chrome::doc_page_spans`).
type Spans = std::rc::Rc<Vec<(i32, i32)>>;

/// What a file's tab holds beyond any tab's own.
pub struct ReviewTab {
    pub mode: DocMode,
    pub wd: WorktreeDiff,
    /// Where the file's page goes, as the view was laid out last: none in
    /// Review, where it hides.
    pub page: Option<Rect>,
    pub doc: DocPage,
    /// What the page kept in view last, the caret's block or card: the
    /// page shows one it moved to.
    pub(super) followed: Option<Spot>,
    /// Closed by the user: it goes with its panes (see `Gerdr::prune`).
    pub closing: bool,
    /// The line of the file to show first, once its page is laid out.
    pub goto: Option<f64>,
    /// What its page shows, worked out every frame (`file_page::project`):
    /// nothing in Review.
    pub(super) shows: Page,
    /// The pane with the keys, in Split.
    pub focus: Pane,
    /// The page's search, open: Review's is the review's own.
    pub search: Option<page_search::Search>,
}

impl ReviewTab {
    pub fn new(wd: WorktreeDiff, mode: DocMode) -> Self {
        ReviewTab {
            mode,
            wd,
            page: None,
            doc: DocPage::default(),
            followed: None,
            closing: false,
            goto: None,
            shows: Page::default(),
            focus: Pane::Review,
            search: None,
        }
    }

    /// Whether its page has the keys: in Preview, or in Split pressed on.
    pub(super) fn on_page(&self) -> bool {
        match self.mode {
            DocMode::Preview => true,
            DocMode::Split => self.focus == Pane::Page,
            DocMode::Review => false,
        }
    }

    /// How it shows its file now.
    pub(super) fn shows(&self) -> Shows {
        Shows {
            mode: self.mode,
            on_page: self.on_page(),
            only_read: self.wd.doc().is_some_and(DocOf::only_read),
        }
    }

    /// Its page as the chrome paints it: none in Review, where it hides.
    pub(crate) fn page_view(&self) -> Option<DocPageView> {
        let shows = &self.shows;
        Some(DocPageView {
            rect: self.page?,
            blocks: self.doc.blocks.clone(),
            was: self.doc.was.clone(),
            top: self.doc.top(),
            caret: shows.caret,
            caret_row: shows.caret_row,
            said: shows.said.iter().map(|(b, _)| *b).collect(),
            cards: shows.cards.clone(),
            chips: shows.chips.clone(),
            row_h: shows.row_h,
            focused: self.mode == DocMode::Split && self.focus == Pane::Page,
            find: (self.search.as_ref()).map(|s| (s.needle(), s.whole, s.at)),
        })
    }

    /// The diff rows Up and Down go between on its page.
    pub(super) fn page_stops(&self) -> Vec<(usize, usize)> {
        file_page::stops(&self.wd.diff, &self.doc, self.mode)
    }
}

// A diff is too much to print with a tab.
impl std::fmt::Debug for ReviewTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewTab")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

/// The review's share of the tab's width in `mode`: none in Preview, all
/// of it in Review or on an output too narrow for Split, `split` in Split.
pub fn detail_share(mode: DocMode, wide: bool, split: f64) -> f64 {
    match mode {
        DocMode::Preview => 0.0,
        DocMode::Review => 1.0,
        DocMode::Split if wide => split.clamp(DOCK_SHARE_MIN, DOCK_SHARE_MAX),
        DocMode::Split => 1.0,
    }
}

/// The switch of `file`'s tab: Split only on an output `wide` enough. None
/// with nothing to go to.
pub fn mode_switch(file: DocFile, mode: DocMode, wide: bool) -> Option<ModeSwitch> {
    let shown = (DocMode::choices(file).iter().copied())
        .filter(|m| wide || *m != DocMode::Split || mode == DocMode::Split);
    let shown: Vec<DocMode> = shown.collect();
    (shown.len() > 1).then(|| ModeSwitch {
        labels: shown.iter().map(|m| m.label().to_owned()).collect(),
        on: shown.iter().position(|m| *m == mode).unwrap_or(0),
    })
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct DocPopup;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::Stage;

    #[test]
    fn the_modes_go_round_split_only_on_a_wide_output() {
        let evidence = DocFile::Evidence;
        assert_eq!(DocMode::Preview.next(evidence, true), DocMode::Review);
        assert_eq!(DocMode::Review.next(evidence, true), DocMode::Split);
        assert_eq!(DocMode::Split.next(evidence, true), DocMode::Preview);
        assert_eq!(DocMode::Review.next(evidence, false), DocMode::Preview);
        assert_eq!(DocMode::Split.next(evidence, false), DocMode::Preview);
    }

    #[test]
    fn a_stage_files_modes_go_round_from_its_preview() {
        let plan = DocFile::Stage(Stage::Plan);
        assert_eq!(DocMode::Preview.next(plan, true), DocMode::Review);
        assert_eq!(DocMode::Review.next(plan, true), DocMode::Split);
        assert_eq!(DocMode::Split.next(plan, true), DocMode::Preview);
        // Too narrow for Split: it is left out of the round.
        assert_eq!(DocMode::Review.next(plan, false), DocMode::Preview);
    }

    #[test]
    fn a_tab_saved_on_any_mode_of_a_stage_file_comes_back_on_it() {
        let brief = DocFile::Stage(Stage::Discover);
        for mode in DocMode::ALL {
            assert_eq!(mode.of(brief), mode);
        }
        assert_eq!(DocMode::Preview.of(DocFile::PlanChanges), DocMode::Review);
    }

    #[test]
    fn a_new_tab_of_a_file_to_read_or_comment_on_opens_on_its_page() {
        for file in [
            DocFile::Stage(Stage::Discover),
            DocFile::Stage(Stage::Plan),
            DocFile::FixPlan,
            DocFile::ConflictPlan(1),
            DocFile::Retro,
            DocFile::ChatPlan(7),
            DocFile::Evidence,
        ] {
            assert_eq!(DocMode::choices(file), DocMode::ALL);
            assert_eq!(DocMode::default_for(file), DocMode::Preview);
        }
        assert_eq!(DocMode::default_for(DocFile::PlanChanges), DocMode::Review);
    }

    #[test]
    fn the_review_takes_its_share_by_mode() {
        assert_eq!(detail_share(DocMode::Preview, true, 0.4), 0.0);
        assert_eq!(detail_share(DocMode::Review, true, 0.4), 1.0);
        assert_eq!(detail_share(DocMode::Split, true, 0.4), 0.4);
        // Kept within its bounds, and whole on a narrow output.
        assert_eq!(detail_share(DocMode::Split, true, 0.99), DOCK_SHARE_MAX);
        assert_eq!(detail_share(DocMode::Split, true, 0.01), DOCK_SHARE_MIN);
        assert_eq!(detail_share(DocMode::Split, false, 0.4), 1.0);
    }

    /// An output wide enough for Split, and one too narrow.
    const WIDE: bool = true;
    const NARROW: bool = false;

    #[test]
    fn the_switch_says_what_can_be_had() {
        let evidence = DocFile::Evidence;
        let wide = mode_switch(evidence, DocMode::Review, WIDE).unwrap();
        assert_eq!(wide.labels, ["Preview", "Review", "Split"]);
        assert_eq!(wide.on, 1);
        // No room for Split, unless it is what shows.
        let narrow = mode_switch(evidence, DocMode::Preview, NARROW).unwrap();
        assert_eq!(narrow.labels, ["Preview", "Review"]);
        let still = mode_switch(evidence, DocMode::Split, NARROW).unwrap();
        assert_eq!(still.on, 2);
    }

    #[test]
    fn a_stage_files_switch_has_all_three_split_only_when_wide() {
        let brief = DocFile::Stage(Stage::Discover);
        let wide = mode_switch(brief, DocMode::Preview, WIDE).unwrap();
        assert_eq!(wide.labels, ["Preview", "Review", "Split"]);
        assert_eq!(wide.on, 0);
        let narrow = mode_switch(brief, DocMode::Review, NARROW).unwrap();
        assert_eq!(narrow.labels, ["Preview", "Review"]);
        // Split showing when the output narrowed: the way back stays.
        let still = mode_switch(brief, DocMode::Split, NARROW).unwrap();
        assert_eq!(still.labels, ["Preview", "Review", "Split"]);
        // A list of changes has its review only: no switch.
        assert_eq!(
            mode_switch(DocFile::PlanChanges, DocMode::Review, WIDE),
            None
        );
    }

    #[test]
    #[cfg(feature = "desktop")]
    fn a_tab_goes_by_what_it_holds() {
        let tab = |kind| crate::Tab {
            id: 0,
            layout: None,
            panes: Vec::new(),
            expected: Vec::new(),
            focused: None,
            recent: Vec::new(),
            label: None,
            zoom: None,
            kind,
            last_shown: None,
        };
        let panes = tab(crate::TabKind::Panes);
        assert!(panes.takes_panes() && !panes.is_feature() && panes.review().is_none());
        let feature = tab(crate::TabKind::Feature);
        assert!(!feature.takes_panes() && feature.is_feature() && feature.review().is_none());
        let review = ReviewTab::new(WorktreeDiff::default(), DocMode::Review);
        let file = tab(crate::TabKind::Review(Box::new(review)));
        assert!(!file.takes_panes() && !file.is_feature());
        assert_eq!(file.review().map(|r| r.mode), Some(DocMode::Review));
    }

    #[test]
    fn a_files_tab_is_saved_with_its_file_and_mode() {
        let record = DocRecord {
            file: DocFile::Stage(Stage::Plan),
            mode: DocMode::Split,
        };
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(serde_json::from_str::<DocRecord>(&json).unwrap(), record);
        assert!(json.contains("\"split\""));
    }
}

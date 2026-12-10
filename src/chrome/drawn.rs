//! What the last frame drew, and where: the layouts input answers from
//! (ADR 0007). Paint writes it whole every frame; a surface that frame
//! didn't draw is `None`. So what takes a click is what shows.

use super::*;

/// The layouts of the surfaces the last frame drew.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    pub welcome: Option<WelcomeLayout>,
    /// The repositories panel, and the review laid flat into a tab.
    pub repos: Option<ReposLayout>,
    pub doc: Option<ReposLayout>,
    /// A file's page, under the review laid flat into its tab.
    pub file_page: Option<DrawnPage>,
    /// The sidebar, scrolled as the pointer meets it.
    pub sidebar: Option<SidebarLayout>,
    /// The feature tab: the view it showed, its hover left out (its hits
    /// need it), and its layout in the tab's area.
    pub features: Option<(FeatureTabView, FeatureTabLayout)>,
    // ---- A: the dialogs
    pub quit: Option<QuitLayout>,
    pub restart: Option<RestartLayout>,
    pub checkout: Option<CheckoutLayout>,
    pub confirm: Option<ConfirmLayout>,
    pub new_feature: Option<NewFeatureLayout>,
    pub finding_dialog: Option<FindingDialogLayout>,
    pub identity: Option<IdentityLayout>,
    /// The one-machine dialog.
    pub machine: Option<MachineLayout>,
    pub home_setup: Option<HomeSetupLayout>,
    pub shot_viewer: Option<ShotViewerLayout>,
    // ---- end A

    // ---- B: the panels, the footer and the tasks
    pub worktrees: Option<WorktreesLayout>,
    pub inbox: Option<InboxLayout>,
    pub scrollback: Option<ScrollbackLayout>,
    pub stats: Option<StatsLayout>,
    /// The project settings panel, laid out as the stats panel.
    pub settings: Option<StatsLayout>,
    pub machines: Option<MachinesLayout>,
    /// The footer, in footer coordinates (its top at the output's
    /// bottom less its height).
    pub footer: Option<FooterLayout>,
    pub tasks: Option<TasksLayout>,
    pub project_menu: Option<ProjectMenuLayout>,
    pub switcher: Option<SwitcherLayout>,
    // ---- end B

    // ---- C: the menu, help, tooltip, toasts, criteria strip, tab strip,
    // pane bars, placeholders, unzoom button, chats
    /// The context menu: its panel and one rect per item.
    pub menu: Option<(Rect, Vec<Rect>)>,
    /// The key help: its panel and where it takes clicks.
    pub help: Option<HelpDrawn>,
    /// The toasts staying (not leaving), each by its id.
    pub toasts: Option<Vec<(u64, ToastLayout)>>,
    pub criteria_strip: Option<StripLayout>,
    pub tab_strip: Option<TabStripDrawn>,
    /// The pane bars, the button unzooming the zoomed pane, and the
    /// placeholders, each with its pane's rect. None drawn is empty.
    pub pane_bars: Vec<PaneBarDrawn>,
    pub unzoom: Option<Rect>,
    pub placeholders: Vec<(Rect, PlaceholderLayout)>,
    /// The chats, each with its pane's window rect.
    pub chats: Vec<(Rect, ChatLayout)>,
    // ---- end C
}

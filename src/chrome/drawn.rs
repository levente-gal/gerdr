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
    pub commands: Option<CommandsLayout>,
    pub shot_viewer: Option<ShotViewerLayout>,
    // ---- end A

    // ---- B: the panels, the footer and the tasks
    pub worktrees: Option<WorktreesLayout>,
    pub inbox: Option<InboxLayout>,
    pub scrollback: Option<ScrollbackLayout>,
    pub stats: Option<StatsLayout>,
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

    // ---- end C
}

//! gerdr's own UI: the workspace sidebar on the left (each workspace with
//! what its tabs show put together, and a card per coding agent herdr sees
//! in it), the tab strip above the apps
//! (each tab with what runs in it, as herdr reports;
//! the light/dark switch at its right end), a bar over each terminal pane
//! (what runs in it, and buttons to restart and stop it), a placeholder
//! over each pane whose window is still to come, and the key help
//! panel shown while the prefix is armed, the switcher, the project menu
//! under the sidebar header, the context menus, the tooltip and the
//! toasts over the apps; the welcome screen covering it all, and the quit
//! dialog over that. All are drawn on the CPU into memory buffers at
//! physical resolution (crisp at fractional scales) and only redrawn when
//! they change. The popups fade in and out (see `crate::ui::anim`): only a
//! part whose opacity moves is handed to the renderer anew.
//!
//! The look follows Zed's default themes, One Dark and One Light.

mod agent_chat;
mod badge;
mod canvas;
mod cards;
mod checkout;
mod confirm;
mod consts;
mod criteria_strip;
mod doc_layout;
mod doc_page;
mod drawn;
mod drop;
mod features;
mod finding_dialog;
mod footer;
mod glyphs;
#[cfg(test)]
mod golden;
mod help;
mod hints;
mod identity;
mod inbox;
mod layers;
mod machines;
mod machines_panel;
mod menu;
mod painter;
mod pane_bar;
mod placeholder;
mod project_commands;
mod project_menu;
mod quit;
mod repos;
mod restart;
mod scrollback;
mod search;
mod shapes;
mod shot_viewer;
mod sidebar;
mod stats;
mod switcher;
mod tabs;
mod theme;
mod thumb;
mod toast;
mod tooltip;
mod welcome;
mod worktrees;
mod wrap_field;

use std::time::Instant;

use smithay::{
    backend::renderer::{element::memory::MemoryRenderBuffer, gles::GlesRenderer},
    utils::{Logical, Point, Rectangle, Size},
};

use crate::{
    overlay::Overlay as Kind,
    ui::anim::{FAST, Fade, Hover, SLOW, phase},
};

// One surface per module; the rest of gerdr reaches all of it as
// `chrome::X`. The canvas and the shapes stay inside.
/// A chat view for tests out of `chrome`.
#[cfg(test)]
pub(crate) use agent_chat::tests::view as test_chat_view;
pub use agent_chat::*;
pub use badge::*;
use canvas::*;
pub use checkout::*;
pub use confirm::*;
pub use consts::*;
pub use criteria_strip::*;
pub use doc_page::*;
pub use drawn::Drawn;
pub use drop::*;
pub use features::*;
pub use finding_dialog::*;
pub use footer::*;
pub use help::*;
pub use hints::*;
pub use identity::*;
pub use inbox::*;
pub use layers::ChromeElement;
use layers::*;
pub use machines::*;
pub use machines_panel::*;
pub use menu::*;
pub use painter::*;
pub use pane_bar::*;
pub use placeholder::*;
pub use project_commands::*;
pub use project_menu::*;
pub use quit::*;
pub use repos::*;
pub use restart::*;
pub use scrollback::*;
pub use search::*;
use shapes::*;
pub use shot_viewer::*;
pub use sidebar::*;
pub use stats::*;
pub use switcher::*;
pub use tabs::*;
pub use theme::*;
pub use thumb::*;
pub use toast::*;
pub use tooltip::*;
pub use welcome::*;
pub use worktrees::*;
pub use wrap_field::*;

pub(crate) type Rect = Rectangle<i32, Logical>;

/// How far a popup rises as it fades in, in logical pixels.
const SLIDE: i32 = 4;
/// The environment variable that outlines every hit rect in red.
pub const DEBUG_HITS: &str = "GERDR_DEBUG_HITS";

/// What the tasks panel's drawing depends on: it, the output, the
/// footer's height, the theme and the scale.
type TasksKey = (TasksView, Size<i32, Logical>, i32, Theme, f64);

/// What a placeholder's drawing depends on: it, its button under the
/// pointer, the theme and the scale.
type PlaceholderKey = (PlaceholderView, Option<PlaceholderButton>, Theme, f64);

pub struct ChromeView {
    /// When the view was taken, for what moves with time.
    pub now: Instant,
    /// Where the pointer is (window coordinates): the toasts' buttons and
    /// "×"s and the placeholders' Retry and Close light up under it.
    pub pointer: Point<f64, Logical>,
    /// The help panel is pinned open, rather than up for the prefix: it
    /// then carries a title and an Esc hint.
    pub help_pinned: bool,
    /// What the pointer is on in the help panel.
    pub help_hover: Option<HelpHit>,
    /// The sidebar: its workspaces, their agents and what moves in it.
    pub sidebar: SidebarView,
    /// Where the blocked agents' pulse stands, 0 to 1 (see `anim::pulse`).
    pub pulse: f32,
    /// The tab strip of the active workspace.
    pub tab_strip: TabStripView,
    /// The focused pane's client rect in the active tab, whatever it shows.
    pub focused_pane: Option<Rect>,
    /// Where a pane held by its bar would land if dropped now: the part of
    /// the pane, or the tab, under the pointer.
    pub pane_drop: Option<Rect>,
    /// The panes of the active tab whose window is still to come.
    pub placeholders: Vec<PlaceholderView>,
    /// The panes of the active tab shown as chats (see `crate::chat`).
    pub chats: Vec<ChatView>,
    /// Set while a context menu is open.
    pub context_menu: Option<MenuView>,
    /// Set while a tooltip shows.
    pub tooltip: Option<TooltipView>,
    /// Set while the switcher is open.
    pub switcher: Option<SwitcherView>,
    /// Set while waiting for the key after the prefix, or while the help
    /// is pinned: the bindings to list.
    pub prefix: Option<std::sync::Arc<Help>>,
    /// Set while the welcome screen covers everything.
    pub welcome: Option<WelcomeView>,
    /// Set while the quit dialog is open, over everything.
    pub quit: Option<QuitView>,
    /// Set while a screenshot shows over everything but the dialogs.
    pub shot_viewer: Option<ShotViewerView>,
    /// Set while the restart dialog is open, over all but that.
    pub restart: Option<RestartView>,
    /// Set while the checkout dialog is open, over all but the quit dialog.
    pub checkout: Option<CheckoutView>,
    /// Set while the confirm dialog is open, over all but the quit dialog.
    pub confirm: Option<ConfirmView>,
    /// Set while the new feature dialog is open.
    pub new_feature: Option<NewFeatureView>,
    pub finding_dialog: Option<FindingDialogView>,
    /// Set while the name and email dialog is open.
    pub identity: Option<IdentityView>,
    pub machine: Option<MachineView>,
    /// Set while the project commands dialog is open.
    pub commands: Option<CommandsView>,
    /// Set while the feature panel is open.
    pub features: Option<FeatureTabView>,
    /// Set while the project menu is open.
    pub project_menu: Option<ProjectMenuView>,
    /// Set while the worktrees popup is open.
    pub worktrees: Option<WorktreesView>,
    /// Set while the repositories panel is open.
    pub repos: Option<ReposView>,
    /// Set while the inbox panel is open.
    pub inbox: Option<InboxView>,
    /// Set while the scrollback viewer is open over a terminal pane.
    pub scrollback: Option<ScrollbackView>,
    /// Set while the AI work's stats panel is open.
    pub stats: Option<StatsView>,
    /// Set while a project's settings panel is open, drawn as the stats
    /// panel's table.
    pub settings: Option<StatsView>,
    /// Set while a sandbox's app shows with criteria to try over it.
    pub criteria_strip: Option<CriteriaStripView>,
    /// The toasts showing, oldest first, such as "Switched to gerdr".
    pub toasts: Vec<ToastView>,
    /// The bars over the active tab's terminal panes.
    pub pane_bars: Vec<PaneBarView>,
    /// The footer along the bottom, unless the config file hides it.
    pub footer: Option<FooterView>,
    /// Set while the tasks panel is open over the footer.
    pub tasks: Option<TasksView>,
    /// Set while the machines panel is open.
    pub machines: Option<MachinesPanelView>,
    /// Where the button unzooming the zoomed pane floats, if one is.
    pub unzoom: Option<Rect>,
    pub theme: Theme,
    pub density: Density,
    pub sidebar_width: i32,
    pub size: Size<i32, Logical>,
    /// What the repositories panel is centred in: the output.
    pub repos_rect: Rect,
    /// The review tab showing, painted flat in the tab's own place (see
    /// `doc_tab`), whatever opens over it.
    pub doc_tab: Option<ReposView>,
    /// Where the review tab goes: the tab's place.
    pub doc_tab_rect: Rect,
    /// The file's page in the review tab, in the place its panel leaves it.
    pub doc_page: Option<DocPageView>,
    pub scale: f64,
}

pub struct Chrome {
    painter: Painter,
    /// When the chrome was made: what spins is timed from it.
    epoch: Instant,
    /// Outline every hit rect in red (`DEBUG_HITS` in the environment).
    debug_hits: bool,
    sidebar: SidebarLayers,
    tabs: Cached<(TabStripView, Theme, i32, f64)>,
    footer: Cached<(FooterView, Theme, i32, f64)>,
    tasks: Overlay<TasksKey>,
    machines: Overlay<(MachinesPanelView, Size<i32, Logical>, Theme, f64)>,
    help: Overlay<(HelpLayout, Option<HelpHit>, Theme, f64)>,
    menu: Overlay<(MenuView, Theme, f64)>,
    tooltip: Overlay<(TooltipView, i32, Theme, f64)>,
    switcher: SwitcherLayers,
    welcome: Overlay<(WelcomeView, Size<i32, Logical>, Theme, f64)>,
    quit: Overlay<(QuitView, Size<i32, Logical>, Theme, f64)>,
    shot_viewer: Overlay<(ShotViewerView, Size<i32, Logical>, Theme, f64)>,
    restart: Overlay<(RestartView, Size<i32, Logical>, Theme, f64)>,
    checkout: Overlay<(CheckoutView, Size<i32, Logical>, Theme, f64)>,
    confirm: Overlay<(ConfirmView, Size<i32, Logical>, Theme, f64)>,
    new_feature: Overlay<(NewFeatureView, Size<i32, Logical>, Theme, f64)>,
    finding_dialog: Overlay<(FindingDialogView, Size<i32, Logical>, Theme, f64)>,
    identity: Overlay<(IdentityView, Size<i32, Logical>, Theme, f64)>,
    machine: Overlay<(MachineView, Size<i32, Logical>, Theme, f64)>,
    commands: Overlay<(CommandsView, Size<i32, Logical>, Theme, f64)>,
    features: FeatureTabLayers,
    project_menu: ProjectMenuLayers,
    worktrees: WorktreesLayers,
    repos: ReposLayers,
    doc: ReposLayers,
    doc_page: Cached<(DocPageView, Theme, f64)>,
    inbox: InboxLayers,
    scrollback: ScrollbackLayers,
    stats: Overlay<(StatsView, Size<i32, Logical>, Theme, f64)>,
    settings: Overlay<(StatsView, Size<i32, Logical>, Theme, f64)>,
    criteria_strip: Overlay<(CriteriaStripView, Theme, f64)>,
    /// One per toast, by id, kept while it fades out.
    toasts: Vec<(u64, ToastOverlay)>,
    /// One per placeholder, and the spinner they share, a buffer per step.
    placeholders: Vec<Cached<PlaceholderKey>>,
    /// One per pane shown as a chat.
    chats: Vec<Cached<(ChatView, Theme, f64)>>,
    spinner: [Cached<(Theme, f64)>; SPINNER_STEPS as usize],
    /// What moves over the chats while their agents work, so the chats
    /// aren't drawn again for it: the working rows' spinner by how far it
    /// turned, and the clocks.
    chat_spinner: [Cached<(Theme, f64)>; SPINNER_STEPS as usize],
    chat_clocks: Vec<Cached<ClockKey>>,
    /// What the last frame drew where, for input (see `Drawn`), and
    /// whether it differs from the frame before.
    drawn: Drawn,
    drawn_changed: bool,
    /// The blinking dot of what runs, composed over every surface showing
    /// one (see `badge`).
    blink_dot: Cached<(Theme, f64)>,
    /// One per pane bar.
    pane_bars: Vec<Cached<(PaneBarView, Theme, f64)>>,
    /// The button over a zoomed pane: lit or not, theme, scale.
    unzoom: Cached<(bool, Theme, f64)>,
    /// How lit the unzoom button is: see-through at rest,
    /// and whole under the pointer, over a fade.
    unzoom_lit: Hover<()>,
    /// The strip along the focused pane's top edge.
    focus_strip: Cached<(Size<i32, Logical>, Theme, f64)>,
    /// The highlight where a held pane would land: its size, theme, scale.
    pane_drop: Cached<(Size<i32, Logical>, Theme, f64)>,
    /// The red outlines of every hit rect, while `debug_hits`.
    hits: Cached<(Vec<Rect>, Size<i32, Logical>, f64)>,
    /// The same, of what is under the popups: behind them, as it is.
    base_hits: Cached<(Vec<Rect>, Size<i32, Logical>, f64)>,
}

impl Chrome {
    /// The byte of `field`'s text nearest output x `x`, as it is drawn on
    /// an output of `scale`: where a click there puts the caret.
    pub fn caret_at(&self, field: &FieldSpot, x: f64, scale: f64) -> usize {
        self.painter.caret_at(
            &field.line,
            field.text,
            (x * scale) as f32,
            field.size,
            scale,
        )
    }

    /// The byte `field`'s view starts at as it is drawn on an output of
    /// `scale` (see `Line::scroll`); in a field of lines, its caret's
    /// line's. The field keeps it for the next frame.
    pub fn field_first(&self, field: &FieldSpot, scale: f64) -> usize {
        let room = field.text.1 - field.text.0;
        let lines = painter::sub_lines(&field.line);
        let Some(sub) = lines.iter().find(|sub| sub.has_caret) else {
            return 0;
        };
        sub.start + (self.painter).shown_from(&sub.line, room, field.size, scale)
    }

    pub fn new() -> Self {
        Self {
            painter: Painter::new(),
            epoch: Instant::now(),
            debug_hits: std::env::var_os(DEBUG_HITS).is_some_and(|v| v == "1"),
            sidebar: SidebarLayers::default(),
            tabs: Cached::default(),
            footer: Cached::default(),
            tasks: Overlay::default(),
            machines: Overlay::default(),
            help: Overlay::default(),
            menu: Overlay::default(),
            tooltip: Overlay::default(),
            switcher: SwitcherLayers::default(),
            welcome: Overlay::default(),
            quit: Overlay::default(),
            shot_viewer: Overlay::default(),
            restart: Overlay::default(),
            checkout: Overlay::default(),
            confirm: Overlay::default(),
            new_feature: Overlay::default(),
            finding_dialog: Overlay::default(),
            identity: Overlay::default(),
            machine: Overlay::default(),
            commands: Overlay::default(),
            features: FeatureTabLayers::default(),
            project_menu: ProjectMenuLayers::default(),
            worktrees: WorktreesLayers::default(),
            repos: ReposLayers::default(),
            doc: ReposLayers::default(),
            doc_page: Cached::default(),
            inbox: InboxLayers::default(),
            scrollback: ScrollbackLayers::default(),
            stats: Overlay::default(),
            settings: Overlay::default(),
            criteria_strip: Overlay::default(),
            toasts: Vec::new(),
            placeholders: Vec::new(),
            chats: Vec::new(),
            spinner: Default::default(),
            chat_spinner: Default::default(),
            chat_clocks: Vec::new(),
            drawn: Drawn::default(),
            drawn_changed: false,
            blink_dot: Cached::default(),
            pane_bars: Vec::new(),
            unzoom: Cached::default(),
            unzoom_lit: Hover::default(),
            focus_strip: Cached::default(),
            pane_drop: Cached::default(),
            hits: Cached::default(),
            base_hits: Cached::default(),
        }
    }

    /// What the last frame drew where.
    pub fn drawn(&self) -> &Drawn {
        &self.drawn
    }

    /// Whether the last frame drew anything somewhere else than the one
    /// before; asked once, after each frame.
    pub fn take_drawn_changed(&mut self) -> bool {
        std::mem::take(&mut self.drawn_changed)
    }

    /// How wide a toast's button labelled `label` is (see
    /// `Painter::toast_button_width`).
    pub fn toast_button_width(&self, label: &str) -> i32 {
        self.painter.toast_button_width(label)
    }

    /// Hide the tooltip at once, without its fade: a press did.
    pub fn drop_tooltip(&mut self) {
        self.tooltip = Overlay::default();
    }

    /// How far the spinner has turned at `now`, as a step of
    /// `SPINNER_STEPS`.
    fn spinner_step(&self, now: Instant) -> u32 {
        (phase(self.epoch, SPINNER_PERIOD, now) * SPINNER_STEPS as f32) as u32 % SPINNER_STEPS
    }

    /// The frame's elements for `view`, keeping what it drew where (see
    /// `drawn`).
    pub fn elements(
        &mut self,
        renderer: &mut GlesRenderer,
        view: ChromeView,
    ) -> Vec<ChromeElement> {
        let mut drawn = Drawn::default();
        let elements = self.elements_into(renderer, view, &mut drawn);
        self.drawn_changed |= drawn != self.drawn;
        self.drawn = drawn;
        elements
    }

    fn elements_into(
        &mut self,
        renderer: &mut GlesRenderer,
        mut view: ChromeView,
        drawn: &mut Drawn,
    ) -> Vec<ChromeElement> {
        let now = view.now;
        let scale = view.scale;
        let theme = view.theme;
        let sidebar_w = view.sidebar_width;
        let strip_h = tab_strip_height(view.density);
        let output: Size<i32, Logical> = (view.size.w.max(1), view.size.h.max(1)).into();
        let strip_size: Size<i32, Logical> = ((view.size.w - sidebar_w).max(1), strip_h).into();
        let footer_h = if view.footer.is_some() {
            status_bar_height(view.density)
        } else {
            0
        };
        // Over the footer: the sidebar's height, and the app area's bottom.
        let above: Size<i32, Logical> = (output.w, (output.h - footer_h).max(1)).into();
        // The app area, under the tab strip and right of the sidebar.
        let area = Rectangle::new(
            (sidebar_w, strip_h).into(),
            (strip_size.w, (view.size.h - strip_h - footer_h).max(1)).into(),
        );
        // Taken from the view before the feature tab is painted, while
        // toasts show: it lays the feature tab out.
        let toasts_area =
            (!view.toasts.is_empty()).then(|| toast_area(area, toast_floor(&view, area)));
        let pointer = view.pointer;
        let painter = &self.painter;
        let spinner_step = self.spinner_step(now);
        let blink = crate::ui::anim::blink(self.epoch, now);
        let dot = self.blink_dot.get((theme, scale), |_| {
            blink_dot(Dot::Working, scale, theme.palette())
        });
        // Overlays that faded out for good are let go of.
        self.toasts.retain(|(_, toast)| toast.lingers());

        // Front to back. Every surface is one block here; the popups fade
        // in and out through `Overlay`.
        let mut parts: Vec<Part> = Vec::new();

        // The hit rects, outlined for checking them against the drawing:
        // the last frame's, as this one is drawn below. The popups' in
        // front; what is under them goes under them (see `base_hits`).
        let (popup_rects, base_rects) = match self.debug_hits {
            true => hit_rects(&self.drawn, output, footer_h),
            false => Default::default(),
        };
        if self.debug_hits {
            let buffer = (self.hits).get((popup_rects, output, scale), |(rects, output, _)| {
                hit_outlines(rects, *output, scale)
            });
            parts.push(Part::new(buffer, Point::from((0, 0)), output, 1.0));
        }

        // The overlays, top first in their one order (see
        // `crate::overlay`): what takes a click is what shows on top.
        for kind in Kind::ORDER {
            match kind {
                // The tooltip, by what it is about, over all else: it is
                // offered only for what nothing covers, or by the popup it
                // is on.
                Kind::Tooltip => {
                    let tooltip = view.tooltip.take().map(|tip| {
                        let w = painter.tooltip_width(&tip, output.w - 2 * HELP_MARGIN, scale);
                        let size = (w, tip.height()).into();
                        let (loc, size) = shadowed(tooltip_layout(tip.anchor, size, output));
                        ((tip, w, theme, scale), loc, size)
                    });
                    parts.extend(self.tooltip.part(tooltip, now, true, |(tip, w, ..)| {
                        painter.tooltip(tip, *w, scale, theme.palette())
                    }));
                }
                // The quit dialog covers everything.
                Kind::Quit => {
                    let quit = view.quit.take().map(|quit| {
                        let layout = quit_layout(output, quit.rows.len(), quit.switch_to.is_some());
                        let (loc, size) = shadowed(layout.panel);
                        drawn.quit = Some(layout);
                        ((quit, output, theme, scale), loc, size)
                    });
                    let layout = drawn.quit.as_ref();
                    let part = self.quit.part(quit, now, true, |(quit, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.quit_dialog_in(quit, layout, scale, theme.palette())
                    });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                // The other dialogs cover all but the quit dialog.
                Kind::Restart => {
                    let restart = view.restart.take().map(|restart| {
                        let layout = restart_layout(output, restart.rows.len(), restart.action);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.restart = Some(layout);
                        ((restart, output, theme, scale), loc, size)
                    });
                    let layout = drawn.restart.as_ref();
                    let part = self.restart.part(restart, now, true, |(restart, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.restart_dialog_in(restart, layout, scale, theme.palette())
                    });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                Kind::Checkout => {
                    let checkout = view.checkout.take().map(|checkout| {
                        let layout = checkout_layout(output, checkout.rows.len());
                        let (loc, size) = shadowed(layout.panel);
                        drawn.checkout = Some(layout);
                        ((checkout, output, theme, scale), loc, size)
                    });
                    let layout = drawn.checkout.as_ref();
                    let part = self.checkout.part(checkout, now, true, |(checkout, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.checkout_dialog_in(checkout, layout, scale, theme.palette())
                    });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                Kind::NewFeature => {
                    let dialog = view.new_feature.take().map(|v| {
                        let layout =
                            new_feature_layout(output, v.slots, v.error.is_some(), &v.reviewers);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.new_feature = Some(layout);
                        ((v, output, theme, scale), loc, size)
                    });
                    let layout = drawn.new_feature.as_ref();
                    let part = self.new_feature.part(dialog, now, true, |(v, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.new_feature_dialog_in(v, layout, scale, theme.palette())
                    });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                Kind::FindingDialog => {
                    let dialog = view.finding_dialog.take().map(|v| {
                        let layout = finding_dialog_layout(&v, output);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.finding_dialog = Some(layout);
                        ((v, output, theme, scale), loc, size)
                    });
                    let layout = drawn.finding_dialog.as_ref();
                    let part = self
                        .finding_dialog
                        .part(dialog, now, true, |(v, output, ..)| {
                            let layout = layout.expect("laid out with its view");
                            painter.finding_dialog_in(v, *output, layout, scale, theme.palette())
                        });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                Kind::GitIdentity => {
                    let dialog = view.identity.take().map(|v| {
                        let layout = identity_layout(output, v.error.is_some());
                        let (loc, size) = shadowed(layout.panel);
                        drawn.identity = Some(layout);
                        ((v, output, theme, scale), loc, size)
                    });
                    let layout = drawn.identity.as_ref();
                    let part = self.identity.part(dialog, now, true, |(v, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.identity_dialog_in(v, layout, scale, theme.palette())
                    });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                Kind::ConnectMachine => {
                    let dialog = view.machine.take().map(|v| {
                        let layout = machine_layout(&v, output);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.machine = Some(layout);
                        ((v, output, theme, scale), loc, size)
                    });
                    let layout = drawn.machine.as_ref();
                    let part = self.machine.part(dialog, now, true, |(v, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.machine_dialog_in(v, layout, scale, theme.palette())
                    });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                Kind::ProjectCommands => {
                    let dialog = view.commands.take().map(|v| {
                        let layout = commands_layout(&v, output);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.commands = Some(layout);
                        ((v, output, theme, scale), loc, size)
                    });
                    let layout = drawn.commands.as_ref();
                    let part = self.commands.part(dialog, now, true, |(v, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.commands_dialog_in(v, layout, scale, theme.palette())
                    });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                Kind::Confirm => {
                    let confirm = view.confirm.take().map(|confirm| {
                        let lines = confirm_body_lines(&confirm.body, output);
                        let labels = confirm.labels();
                        let layout = confirm_lines_layout(output, &labels, lines);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.confirm = Some(layout);
                        ((confirm, output, theme, scale), loc, size)
                    });
                    let layout = drawn.confirm.as_ref();
                    let part = self
                        .confirm
                        .part(confirm, now, true, |(confirm, output, ..)| {
                            let layout = layout.expect("laid out with its view");
                            painter.confirm_dialog_in(
                                confirm,
                                *output,
                                layout,
                                scale,
                                theme.palette(),
                            )
                        });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                Kind::ShotViewer => {
                    let viewer = view.shot_viewer.take().map(|v| {
                        let layout = shot_viewer_layout(&v, output);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.shot_viewer = Some(layout);
                        ((v, output, theme, scale), loc, size)
                    });
                    let layout = drawn.shot_viewer.as_ref();
                    let part = self.shot_viewer.part(viewer, now, true, |(v, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.shot_viewer_in(v, layout, scale, theme.palette())
                    });
                    parts.extend(scrimmed(part, output, theme.palette()));
                }
                // The context menu, under its anchor: over the popups it
                // may open on.
                Kind::ContextMenu => {
                    let menu = view.context_menu.take().map(|menu| {
                        let layout = menu_layout(menu.anchor, &menu.rows, output);
                        let (loc, size) = shadowed(layout.0);
                        drawn.menu = Some(layout);
                        ((menu, theme, scale), loc, size)
                    });
                    let layout = drawn.menu.as_ref();
                    parts.extend(self.menu.part(menu, now, true, |(menu, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.menu_in(menu, layout, scale, theme.palette())
                    }));
                }
                // The toasts, stacked at the bottom right of the app area,
                // each fading on its own, over every popup but the menu and
                // the dialogs (the plan review's sheet is under them). One leaving fades where the stack has it,
                // which holds its place until it is gone.
                Kind::Toasts => {
                    let layouts = toast_layout(&view.toasts, toasts_area.unwrap_or(area));
                    drawn.toasts = toasts_area.map(|_| {
                        (view.toasts.iter().zip(&layouts))
                            .filter(|(toast, _)| !toast.leaving)
                            .map(|(toast, layout)| (toast.id, layout.clone()))
                            .collect()
                    });
                    for toast in view.toasts.iter().filter(|toast| !toast.leaving) {
                        if !self.toasts.iter().any(|(id, _)| *id == toast.id) {
                            self.toasts.push((toast.id, Overlay::default()));
                        }
                    }
                    for (id, overlay) in self.toasts.iter_mut() {
                        let i = view.toasts.iter().position(|toast| toast.id == *id);
                        if let Some(i) = i.filter(|&i| view.toasts[i].leaving) {
                            overlay.place = Some(shadowed(layouts[i].panel));
                        }
                        let shown = i.filter(|&i| !view.toasts[i].leaving).map(|i| {
                            let layout = &layouts[i];
                            let lit = layout.spot_at(pointer);
                            let (loc, size) = shadowed(layout.panel);
                            (
                                (
                                    view.toasts[i].clone(),
                                    layout.panel.size.w,
                                    lit,
                                    theme,
                                    scale,
                                ),
                                loc,
                                size,
                            )
                        });
                        parts.extend(overlay.part(shown, now, true, |(toast, w, lit, ..)| {
                            painter.toast_lit(toast, *w, *lit, scale, theme.palette())
                        }));
                    }
                }
                // The welcome screen covers all the rest; while it is fully
                // there, nothing under it is drawn.
                Kind::Welcome => {
                    let welcome = view.welcome.take().map(|welcome| {
                        drawn.welcome = Some(welcome::welcome_drawn(&welcome, output));
                        ((welcome, output, theme, scale), Point::from((0, 0)), output)
                    });
                    let layout = drawn.welcome.as_ref();
                    let welcome_part = self.welcome.part_over(
                        welcome,
                        now,
                        SLOW,
                        false,
                        |(welcome, output, ..)| {
                            let layout = layout.expect("laid out with its view");
                            painter.welcome_in(welcome, *output, layout, scale, theme.palette())
                        },
                    );
                    let covered = welcome_part.as_ref().is_some_and(|part| part.alpha >= 1.0);
                    parts.extend(welcome_part);
                    if covered {
                        return render_parts(renderer, parts, scale);
                    }
                }
                // The help panel, centred at the bottom of the app area,
                // over the panels it may be pinned over.
                Kind::Help => {
                    let pinned = view.help_pinned;
                    let help = view.prefix.as_deref().map(|help| {
                        let max = (area.size.w - 2 * HELP_MARGIN, area.size.h - 2 * HELP_MARGIN);
                        let layout = painter.help_layout_within(help, max.into(), pinned, scale);
                        let panel = help_rect(&layout, area);
                        let spots = painter.help_spots(help, &layout, panel.loc, scale);
                        drawn.help = Some(HelpDrawn { panel, spots });
                        let (loc, size) = shadowed(panel);
                        ((layout, view.help_hover, theme, scale), loc, size)
                    });
                    parts.extend(self.help.part(help, now, true, |(layout, hover, ..)| {
                        let help = view.prefix.as_deref().expect("the help the layout is of");
                        painter.help_panel(help, layout, *hover, scale, theme.palette())
                    }));
                }
                // The background tasks, over the footer.
                Kind::Tasks => {
                    let tasks = view.tasks.take().map(|tasks| {
                        let layout = tasks_layout(&tasks, output, footer_h);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.tasks = Some(layout);
                        ((tasks, output, footer_h, theme, scale), loc, size)
                    });
                    let layout = drawn.tasks.as_ref();
                    parts.extend(self.tasks.part(tasks, now, true, |(tasks, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.tasks_panel_in(tasks, layout, scale, theme.palette())
                    }));
                }
                // The feature tab, filling its tab's area: a part per
                // slice so a hover or a scroll draws only its own again,
                // and the current stage's glow and the dots at work over
                // them, so their motion draws none.
                Kind::Features => {
                    let tab = view.features.take();
                    drawn.features = tab.as_ref().map(|tab| {
                        let tab = FeatureTabView {
                            hover: None,
                            ..tab.clone()
                        };
                        let layout = feature_tab_layout(&tab, area);
                        (tab, layout)
                    });
                    parts.extend(self.features.parts(
                        tab,
                        area,
                        theme,
                        scale,
                        now,
                        painter,
                        view.pulse,
                        Some((dot, blink)),
                    ));
                }
                // The project menu reaches over the sidebar and the apps.
                Kind::ProjectMenu => {
                    parts.extend(self.project_menu.parts(
                        view.project_menu.take(),
                        output,
                        theme,
                        scale,
                        now,
                        painter,
                    ));
                    drawn.project_menu = self.project_menu.drawn.clone();
                }
                // The worktrees popup, over the sidebar and the apps.
                Kind::Worktrees => {
                    parts.extend(self.worktrees.parts(
                        view.worktrees.take(),
                        output,
                        theme,
                        scale,
                        now,
                        painter,
                    ));
                    drawn.worktrees = self.worktrees.drawn.clone();
                }
                // A file's tab, flat in the tab's place, under every popup;
                // its page under it, in the place it leaves.
                Kind::Doc => {
                    let page = view.doc_page.take().filter(|_| view.doc_tab.is_some());
                    let p = theme.page_palette();
                    parts.extend(self.doc.parts(
                        view.doc_tab.take(),
                        view.doc_tab_rect,
                        theme,
                        scale,
                        now,
                        painter,
                    ));
                    drawn.doc = self.doc.drawn.clone();
                    if let Some(page) = page.filter(|v| v.rect.size.w > 0 && v.rect.size.h > 0) {
                        let rect = page.rect;
                        drawn.file_page = Some(DrawnPage::of(page.clone()));
                        let buffer = (self.doc_page).get((page, theme, scale), |(v, ..)| {
                            painter.doc_page(v, scale, p)
                        });
                        parts.push(Part::new(buffer, rect.loc, rect.size, 1.0));
                    }
                }
                // The repositories panel, over nearly everything.
                Kind::Repos => {
                    // A diff popped up over a page dims it, as dialogs do:
                    // the panel laid flat into a tab doesn't.
                    let popup = (view.repos.as_ref()).is_some_and(|r| r.diff_only)
                        && view.repos_rect == repos_panel_rect(output);
                    let shown = self.repos.parts(
                        view.repos.take(),
                        view.repos_rect,
                        theme,
                        scale,
                        now,
                        painter,
                    );
                    drawn.repos = self.repos.drawn.clone();
                    let alpha = shown.iter().map(|part| part.alpha).fold(0.0, f32::max);
                    parts.extend(shown);
                    if popup && alpha > 0.0 {
                        parts.push(scrim(Rectangle::from_size(output), alpha, theme.palette()));
                    }
                }
                // The inbox panel, as high.
                Kind::Inbox => {
                    parts.extend(self.inbox.parts(
                        view.inbox.take(),
                        output,
                        theme,
                        scale,
                        now,
                        painter,
                        Some((dot, blink)),
                    ));
                    drawn.inbox = self.inbox.drawn.clone();
                }
                // The machines panel, centred on the output.
                Kind::Machines => {
                    let machines = view.machines.take().map(|view| {
                        let layout = machines_layout(&view, output);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.machines = Some(layout);
                        ((view, output, theme, scale), loc, size)
                    });
                    let layout = drawn.machines.as_ref();
                    parts.extend(self.machines.part(machines, now, true, |(view, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.machines_panel_in(view, layout, scale, theme.palette())
                    }));
                }
                // The stats panel on the AI work, centred on the output.
                Kind::AiStats => {
                    let stats = view.stats.take().map(|view| {
                        let layout = stats_layout(&view, output);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.stats = Some(layout);
                        ((view, output, theme, scale), loc, size)
                    });
                    let layout = drawn.stats.as_ref();
                    parts.extend(self.stats.part(stats, now, true, |(view, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.stats_panel_in(view, layout, scale, theme.palette())
                    }));
                }
                // A project's settings, as the stats panel is drawn.
                Kind::ProjectSettings => {
                    let settings = view.settings.take().map(|view| {
                        let layout = stats_layout(&view, output);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.settings = Some(layout);
                        ((view, output, theme, scale), loc, size)
                    });
                    let layout = drawn.settings.as_ref();
                    parts.extend(self.settings.part(settings, now, true, |(view, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.stats_panel_in(view, layout, scale, theme.palette())
                    }));
                }
                // The scrollback viewer, over its pane.
                Kind::Scrollback => {
                    parts.extend(self.scrollback.parts(
                        view.scrollback.take(),
                        theme,
                        scale,
                        now,
                        painter,
                    ));
                    drawn.scrollback = self.scrollback.drawn.clone();
                }
                // The criteria strip, at the bottom of the sandbox's app.
                Kind::Criteria => {
                    let strip = view.criteria_strip.take().map(|view| {
                        let layout = criteria_strip_layout(&view);
                        let (loc, size) = shadowed(layout.panel);
                        drawn.criteria_strip = Some(layout);
                        ((view, theme, scale), loc, size)
                    });
                    let layout = drawn.criteria_strip.as_ref();
                    parts.extend(self.criteria_strip.part(strip, now, false, |(view, ..)| {
                        let layout = layout.expect("laid out with its view");
                        painter.criteria_strip_in(view, layout, scale, theme.palette())
                    }));
                }
                // A name being typed is drawn where it is, by the sidebar or
                // the tab strip; a chat by its pane.
                Kind::Rename | Kind::Chat => {}
                // The switcher at the top of the app area.
                Kind::Switcher => {
                    parts.extend(self.switcher.parts(
                        view.switcher.take(),
                        area,
                        theme,
                        scale,
                        now,
                        painter,
                        Some((dot, blink)),
                    ));
                    drawn.switcher = self.switcher.drawn.clone();
                }
            }
        }
        if self.debug_hits {
            let buffer = (self.base_hits).get((base_rects, output, scale), |(rects, output, _)| {
                hit_outlines(rects, *output, scale)
            });
            parts.push(Part::new(buffer, Point::from((0, 0)), output, 1.0));
        }

        // The button unzooming the zoomed pane, over it and under the
        // toasts: see-through until the pointer comes.
        let hovered = view.unzoom.is_some_and(|b| b.to_f64().contains(pointer));
        self.unzoom_lit.track(hovered.then_some(()), now);
        drawn.unzoom = view.unzoom;
        if let Some(button) = view.unzoom {
            let buffer = self.unzoom.get((hovered, theme, scale), |(hovered, ..)| {
                painter.unzoom_button(*hovered, scale, theme.palette())
            });
            let (loc, size) = shadowed(button);
            let lit = self.unzoom_lit.alpha((), now);
            let rest = pane_bar::UNZOOM_REST;
            parts.push(Part::new(buffer, loc, size, rest + (1.0 - rest) * lit));
        }

        // The placeholders over the panes still waiting for their window,
        // and the spinner they share, turning with time.
        self.placeholders
            .resize_with(view.placeholders.len(), Cached::default);
        let spinner = self.spinner[spinner_step as usize].get((theme, scale), |_| {
            painter.spinner(spinner_step, scale, theme.palette())
        });
        for (cached, placeholder) in self.placeholders.iter_mut().zip(view.placeholders) {
            let rect = placeholder.rect;
            if rect.size.w <= 0 || rect.size.h <= 0 {
                continue;
            }
            let layout = placeholder_layout(rect, placeholder.timed_out);
            if let Some(spot) = layout.spinner {
                parts.push(Part::new(spinner, spot.loc, spot.size, 1.0));
            }
            let hovered = layout.button_at(pointer);
            drawn.placeholders.push((rect, layout));
            let buffer = cached.get(
                (placeholder, hovered, theme, scale),
                |(placeholder, hovered, ..)| {
                    painter.placeholder(placeholder, *hovered, scale, theme.palette())
                },
            );
            parts.push(Part::new(buffer, rect.loc, rect.size, 1.0));
        }

        // The panes shown as chats, each in its pane's place, and over them
        // what moves while their agents work: the dots of what works
        // blinking, the working row's spinner and the clocks of the turn.
        self.chats.resize_with(view.chats.len(), Cached::default);
        let spin = self.chat_spinner[spinner_step as usize].get((theme, scale), |_| {
            painter.running_spinner(spinner_step, scale, theme.palette())
        });
        let now_ms = crate::ai_work::now_ms();
        let mut clocks = 0;
        for (cached, chat) in self.chats.iter_mut().zip(view.chats) {
            let rect = chat.rect;
            if rect.size.w <= 0 || rect.size.h <= 0 {
                continue;
            }
            drawn.chats.push((rect, chat_layout(&chat)));
            push_dots(&mut parts, dot, chat_blinkers(&chat), blink);
            for spot in chat_spinners(&chat) {
                parts.push(Part::new(spin, spot.loc, spot.size, 1.0));
            }
            for (text, spot, font) in chat_clocks(&chat, now_ms) {
                if self.chat_clocks.len() <= clocks {
                    self.chat_clocks.push(Cached::default());
                }
                let key = ClockKey::new(&text, spot.size, font, theme.palette().muted, scale);
                let buffer = self.chat_clocks[clocks].get(key, |key| painter.clock(key));
                parts.push(Part::new(buffer, spot.loc, spot.size, 1.0));
                clocks += 1;
            }
            let buffer = cached.get((chat, theme, scale), |(chat, ..)| {
                painter.agent_chat(chat, scale, theme.page_palette())
            });
            parts.push(Part::new(buffer, rect.loc, rect.size, 1.0));
        }

        // The strip marking the focused pane, along the top of its bar.
        // Parts pushed first are on top: it goes before the bars.
        if let Some(pane) = view.focused_pane {
            let strip = focus_strip_rect(pane);
            if strip.size.w > 0 && strip.size.h > 0 {
                let buffer = self
                    .focus_strip
                    .get((strip.size, theme, scale), |(size, ..)| {
                        focus_strip(*size, scale, theme.palette())
                    });
                parts.push(Part::new(buffer, strip.loc, strip.size, 1.0));
            }
        }
        // The pane bars, each over its window and under everything else.
        self.pane_bars
            .resize_with(view.pane_bars.len(), Cached::default);
        for (cached, bar) in self.pane_bars.iter_mut().zip(view.pane_bars) {
            let Rectangle { loc, size } = bar.rect;
            if size.w > 0 && size.h > 0 {
                drawn.pane_bars.push(PaneBarDrawn::of(&bar));
                push_dots(&mut parts, dot, bar.blinker(), blink);
                // A chat's turn: its clock over the bar, which keeps still.
                if let Some((text, spot, font)) = bar.clock(now_ms) {
                    if self.chat_clocks.len() <= clocks {
                        self.chat_clocks.push(Cached::default());
                    }
                    let key = ClockKey::new(&text, spot.size, font, theme.palette().muted, scale);
                    let buffer = self.chat_clocks[clocks].get(key, |key| painter.clock(key));
                    parts.push(Part::new(buffer, spot.loc, spot.size, 1.0));
                    clocks += 1;
                }
                let buffer = cached.get((bar, theme, scale), |(bar, ..)| {
                    painter.pane_bar(bar, scale, theme.palette())
                });
                parts.push(Part::new(buffer, loc, size, 1.0));
            }
        }
        self.chat_clocks.truncate(clocks);
        // Where a pane held by its bar would land: over the apps and the
        // tab strip, after the bars so it goes under them.
        if let Some(rect) = view.pane_drop.filter(|r| r.size.w > 0 && r.size.h > 0) {
            let buffer = self.pane_drop.get((rect.size, theme, scale), |(size, ..)| {
                pane_drop_highlight(*size, scale, theme.palette())
            });
            parts.push(Part::new(buffer, rect.loc, rect.size, 1.0));
        }

        // The sidebar and the tab strip.
        // The tab strip's blinking dots, moved onto the output.
        let strip_dots: Vec<Rect> = tab_blinkers(&view.tab_strip, strip_size)
            .into_iter()
            .map(|dot| Rectangle::new(dot.loc + Point::from((sidebar_w, 0)), dot.size))
            .collect();
        let strip_drawn = TabStripDrawn::of(
            &view.tab_strip,
            Rectangle::new((sidebar_w, 0).into(), strip_size),
        );
        let strip = self.tabs.get(
            (view.tab_strip, theme, strip_size.w, scale),
            |(strip, ..)| {
                painter.tab_strip_in(strip, &strip_drawn.layout, theme, strip_size, scale)
            },
        );
        drawn.tab_strip = Some(strip_drawn);
        if let Some(footer) = view.footer {
            let size: Size<i32, Logical> = (output.w, footer_h).into();
            let top = output.h - footer_h;
            let layout = footer_layout(&footer, size);
            let dots = footer_blinkers(&footer, &layout)
                .into_iter()
                .map(|dot| Rectangle::new(dot.loc + Point::from((0, top)), dot.size));
            push_dots(&mut parts, dot, dots, blink);
            let buffer = self
                .footer
                .get((footer, theme, output.w, scale), |(footer, ..)| {
                    painter.footer_in(footer, size, &layout, scale, theme.palette())
                });
            drawn.footer = Some(layout);
            parts.push(Part::new(buffer, Point::from((0, top)), size, 1.0));
        }
        parts.extend(self.sidebar.parts(
            view.sidebar,
            sidebar_w,
            view.pulse,
            view.density,
            above,
            theme,
            scale,
            painter,
            Some((dot, blink)),
        ));
        drawn.sidebar = self.sidebar.drawn.clone();
        push_dots(&mut parts, dot, strip_dots, blink);
        parts.push(Part::new(
            strip,
            Point::from((sidebar_w, 0)),
            strip_size,
            1.0,
        ));
        render_parts(renderer, parts, scale)
    }
}

/// Where a popup's buffer goes for its `panel`: it reaches past the panel
/// by the shadow on every side.
fn shadowed(panel: Rect) -> (Point<i32, Logical>, Size<i32, Logical>) {
    (
        panel.loc - Point::from((SHADOW, SHADOW)),
        Size::from((panel.size.w + 2 * SHADOW, panel.size.h + 2 * SHADOW)),
    )
}

/// A modal dialog's `part`, if it shows, and the scrim dimming the
/// `output` under it, fading in and out with it.
fn scrimmed(part: Option<Part>, output: Size<i32, Logical>, p: &Palette) -> Vec<Part> {
    let Some(part) = part else {
        return Vec::new();
    };
    let dim = scrim(Rectangle::from_size(output), part.alpha, p);
    vec![part, dim]
}

/// The blinking `dot` at each of `rects` (output coordinates), `alpha`
/// opaque: in front of the surface they are on, so pushed before it.
fn push_dots(
    parts: &mut Vec<Part>,
    dot: &MemoryRenderBuffer,
    rects: impl IntoIterator<Item = Rect>,
    alpha: f32,
) {
    for rect in rects {
        if rect.size.w > 0 && rect.size.h > 0 {
            parts.push(Part::new(dot, rect.loc, rect.size, alpha));
        }
    }
}

/// A buffer plus the inputs it was drawn from, and the text size it was
/// drawn at (as `f32` bits).
struct Cached<K> {
    key: Option<K>,
    buffer: Option<MemoryRenderBuffer>,
    text: u32,
    /// Drawn while a picture was decoding: redrawn once the worker has done
    /// more than this many (`shot_images::drawing`).
    waits: Option<u64>,
}

impl<K> Default for Cached<K> {
    fn default() -> Self {
        Self {
            key: None,
            buffer: None,
            text: 0,
            waits: None,
        }
    }
}

impl<K: PartialEq> Cached<K> {
    fn get(&mut self, key: K, draw: impl FnOnce(&K) -> MemoryRenderBuffer) -> &MemoryRenderBuffer {
        let text = text_size().to_bits();
        let came = self
            .waits
            .is_some_and(|done| crate::features::stages::shot_images::done() != done);
        if self.key.as_ref() != Some(&key) || self.text != text || came {
            self.buffer = None;
        }
        let buffer = self.buffer.get_or_insert_with(|| {
            let (buffer, waits) = crate::features::stages::shot_images::drawing(|| draw(&key));
            self.waits = waits;
            buffer
        });
        self.key = Some(key);
        self.text = text;
        buffer
    }
}

/// A popup's cached buffer, faded in as its view appears and out as it
/// goes: the last buffer is kept and shown with falling opacity where it
/// was.
struct Overlay<K> {
    cached: Cached<K>,
    /// Where the part last went, to fade it out there.
    place: Option<(Point<i32, Logical>, Size<i32, Logical>)>,
    /// The fade running, if one is.
    fade: Option<Fade>,
    /// Whether the view was there the last time it was asked for.
    present: bool,
    /// The parts over it last worked out (see `parts`).
    more: Vec<Part>,
    /// It comes and goes at once, without a fade.
    instant: bool,
}

/// A toast's overlay: the toast, its width, what of it is lit (its
/// button or its "×"), the theme and the scale.
type ToastOverlay = Overlay<(ToastView, i32, Option<ToastSpot>, Theme, f64)>;

/// A popup's inputs while it is there: its cache key, where it goes and
/// the logical size it covers.
type Placed<K> = Option<(K, Point<i32, Logical>, Size<i32, Logical>)>;

impl<K> Default for Overlay<K> {
    fn default() -> Self {
        Self {
            cached: Cached::default(),
            place: None,
            fade: None,
            present: false,
            more: Vec::new(),
            instant: false,
        }
    }
}

impl<K: PartialEq> Overlay<K> {
    /// Whether there is still something to show: the view, or its fade out.
    fn lingers(&self) -> bool {
        self.present || self.fade.is_some()
    }

    /// The part to draw this frame, if any: `view` is the key, place and
    /// size while the view is there. A view that appears rises over `FAST`
    /// (and up by `SLIDE` when `slide`); one that goes fades at its last
    /// place. A fade turning around goes on from where it stands.
    fn part(
        &mut self,
        view: Placed<K>,
        now: Instant,
        slide: bool,
        draw: impl FnOnce(&K) -> MemoryRenderBuffer,
    ) -> Option<Part> {
        self.part_over(view, now, FAST, slide, draw)
    }

    /// `part`, fading over `dur`.
    fn part_over(
        &mut self,
        view: Placed<K>,
        now: Instant,
        dur: std::time::Duration,
        slide: bool,
        draw: impl FnOnce(&K) -> MemoryRenderBuffer,
    ) -> Option<Part> {
        self.fade_part(view, now, dur, slide, draw)
            .map(|(part, ..)| part)
    }

    /// `part`, and `more` parts over it (a list's rows, say: worked out
    /// only while the view is there), front to back, going up and fading
    /// with it. Those last worked out fade out with it.
    fn parts(
        &mut self,
        view: Placed<K>,
        now: Instant,
        slide: bool,
        draw: impl FnOnce(&K) -> MemoryRenderBuffer,
        more: impl FnOnce(&K) -> Vec<Part>,
    ) -> Vec<Part> {
        if let Some((key, ..)) = &view {
            self.more = more(key);
        }
        let Some((part, rise, alpha)) = self.fade_part(view, now, FAST, slide, draw) else {
            if !self.present {
                self.more.clear();
            }
            return Vec::new();
        };
        let mut parts: Vec<Part> = self
            .more
            .iter()
            .map(|p| p.clone().with(rise, alpha))
            .collect();
        parts.push(part);
        parts
    }

    /// `part_over`, and how far the part is moved down and its opacity.
    fn fade_part(
        &mut self,
        view: Placed<K>,
        now: Instant,
        dur: std::time::Duration,
        slide: bool,
        draw: impl FnOnce(&K) -> MemoryRenderBuffer,
    ) -> Option<(Part, i32, f32)> {
        let present = view.is_some();
        if present != self.present && self.instant {
            self.fade = None;
            self.present = present;
        }
        if present != self.present {
            let from = match self.fade {
                Some(fade) => fade.value(now),
                None if self.present => 1.0,
                None => 0.0,
            };
            self.fade = Some(Fade::from_value(now, dur, present, from));
            self.present = present;
        }
        let alpha = match self.fade {
            Some(fade) if fade.done(now) => {
                self.fade = None;
                if present { 1.0 } else { 0.0 }
            }
            Some(fade) => fade.value(now),
            None if present => 1.0,
            None => 0.0,
        };
        let (loc, size) = match &view {
            Some((_, loc, size)) => {
                self.place = Some((*loc, *size));
                (*loc, *size)
            }
            None => self.place?,
        };
        if alpha <= 0.0 {
            return None;
        }
        let buffer = match view {
            Some((key, ..)) => self.cached.get(key, draw),
            None => self.cached.buffer.as_ref()?,
        };
        let rise = if slide {
            ((1.0 - alpha) * SLIDE as f32).round() as i32
        } else {
            0
        };
        Some((
            Part::new(buffer, (loc.x, loc.y + rise).into(), size, alpha),
            rise,
            alpha,
        ))
    }
}

/// Every rect the chrome hit-tests, in window coordinates, for `view`.
/// What the toasts stack up above in the app area `area`: the button
/// unzooming a zoomed pane, else the feature tab's footer, so they cover
/// neither.
pub fn toast_floor(view: &ChromeView, area: Rect) -> Option<Rect> {
    let footer = || (view.features.as_ref()).map(|f| feature_toast_floor(f, area));
    view.unzoom.or_else(footer)
}

fn hit_rects(drawn: &Drawn, output: Size<i32, Logical>, footer_h: i32) -> (Vec<Rect>, Vec<Rect>) {
    let mut rects = Vec::new();
    let mut base = Vec::new();
    if let Some(layout) = &drawn.footer {
        let top = output.h - footer_h;
        base.extend(
            layout
                .chips
                .iter()
                .chain([&layout.count])
                .map(|r| Rectangle::new(r.loc + Point::from((0, top)), r.size)),
        );
    }
    if let Some(layout) = &drawn.tasks {
        rects.push(layout.panel);
        rects.extend(layout.rows.iter().copied());
        rects.extend(layout.controls());
    }
    if let Some(layout) = &drawn.machines {
        rects.push(layout.panel);
        rects.extend(layout.runs.iter().copied());
        rects.extend(layout.controls());
    }
    if let Some(sidebar) = &drawn.sidebar {
        base.extend([sidebar.header, sidebar.plus, sidebar.repos]);
        for row in &sidebar.rows {
            base.extend([row.rect, row.close]);
            base.extend(
                [row.chip, row.errors, row.fold, row.ci, row.worktrees]
                    .into_iter()
                    .flatten(),
            );
        }
        base.extend(sidebar.cards.iter().flatten().map(|(_, rect)| *rect));
        base.extend(sidebar.inbox_title);
        base.extend(sidebar.inbox.iter().map(|(_, _, rect)| *rect));
        base.extend(sidebar.features_title);
        base.extend(sidebar.features_plus);
        base.extend(sidebar.features_waiting);
        base.extend(sidebar.features.iter().copied());
    }
    if let Some(strip) = &drawn.tab_strip {
        let layout = &strip.layout;
        base.extend(
            (layout.tabs.iter().chain(&layout.closes))
                .filter(|r| r.size.w > 0)
                .map(|r| strip.anchor(*r)),
        );
        if layout.plus.size.w > 0 {
            base.push(strip.anchor(layout.plus));
        }
        base.extend(
            (layout.more.into_iter())
                .chain(layout.overflow)
                .chain(layout.prefix)
                .chain(layout.watch)
                .chain(layout.inbox)
                .chain(layout.problems)
                .chain([layout.toggle, layout.back, layout.forward])
                .chain(strip.zooms.iter().flatten().copied())
                .filter(|r| r.size.w > 0)
                .map(|r| strip.anchor(r)),
        );
    }
    for bar in &drawn.pane_bars {
        base.push(bar.bar);
        base.extend(bar.buttons.iter().map(|(_, rect)| *rect));
    }
    base.extend(drawn.unzoom);
    if let Some(strip) = &drawn.criteria_strip {
        rects.extend(strip.controls());
    }
    if let Some((_, items)) = &drawn.menu {
        rects.extend(items.iter().copied());
    }
    for (_, layout) in drawn.toasts.iter().flatten() {
        rects.push(layout.panel);
        rects.extend(layout.button);
    }
    for (_, layout) in &drawn.placeholders {
        base.extend(layout.retry.into_iter().chain(layout.close));
    }
    for (_, layout) in &drawn.chats {
        base.extend(layout.controls());
    }
    // A scrolled list's rows, as far as the list shows them.
    let within = |list: Rect| move |rect: Rect| rect.intersection(list);
    if let Some(layout) = &drawn.switcher {
        rects.extend(layout.rows.iter().copied().filter_map(within(layout.list)));
        rects.extend(layout.chips.iter().copied());
    }
    if let Some(layout) = &drawn.worktrees {
        rects.extend(layout.scope.iter().map(|(_, rect)| *rect));
        rects.extend(layout.hints.iter().map(|(_, rect)| *rect));
        for (rect, buttons) in &layout.entries {
            rects.extend(within(layout.list)(*rect));
            rects.extend((buttons.iter()).filter_map(|(_, rect)| within(layout.list)(*rect)));
        }
    }
    for layout in [&drawn.repos, &drawn.doc].into_iter().flatten() {
        rects.extend(
            layout
                .modes
                .iter()
                .flat_map(|(_, segments)| segments.iter().copied()),
        );
        for (line, check, expander) in &layout.lines {
            rects.extend(
                [*line, *check]
                    .into_iter()
                    .filter_map(within(layout.tree_list)),
            );
            rects.extend(expander.and_then(within(layout.tree_list)));
        }
        rects.extend(layout.buttons.iter().map(|(_, rect)| *rect));
        rects.extend(layout.detail_tabs.iter().map(|(_, rect)| *rect));
        rects.extend(layout.tree_tools.iter().map(|(_, rect)| *rect));
        rects.extend(layout.chips.iter().map(|(_, rect)| *rect));
        rects.extend(layout.more);
        rects.extend([layout.splitter, layout.field, layout.branch]);
        if let Some((menu, rows)) = &layout.branch_menu {
            rects.push(*menu);
            match layout.branch_list {
                Some(list) => rects.extend(rows.iter().copied().filter_map(within(list))),
                None => rects.extend(rows.iter().copied()),
            }
        }
    }
    if let Some(layout) = &drawn.inbox {
        for (rect, buttons) in &layout.rows {
            rects.extend(within(layout.window)(*rect));
            rects.extend(buttons.iter().copied().filter_map(within(layout.window)));
        }
        rects.extend(layout.scope.iter().map(|(_, rect)| *rect));
        rects.extend(layout.detail_buttons.iter().copied());
        rects.push(layout.query);
        rects.extend(layout.hints.iter().map(|(_, rect)| *rect));
    }
    if let Some(layout) = &drawn.scrollback {
        rects.push(layout.list);
        rects.extend(layout.hints.iter().map(|(_, rect)| *rect));
        rects.extend(layout.search.iter().copied());
    }
    if let Some(layout) = &drawn.welcome {
        rects.extend(
            layout
                .rows
                .iter()
                .chain([&layout.button])
                .chain(&layout.spots),
        );
    }
    if let Some(layout) = &drawn.project_menu {
        rects.extend(layout.controls());
    }
    if let Some(help) = &drawn.help {
        rects.extend(
            (help.spots.iter())
                .filter(|(hit, _)| *hit != HelpHit::Panel)
                .map(|(_, r)| *r),
        );
    }
    if let Some(layout) = &drawn.restart {
        rects.extend(layout.rows.iter().copied());
        rects.extend(layout.buttons.iter().copied());
    }
    if let Some(layout) = &drawn.checkout {
        rects.extend(layout.buttons.iter().copied());
    }
    if let Some(layout) = &drawn.confirm {
        rects.extend(layout.buttons.iter().copied());
    }
    if let Some(layout) = &drawn.quit {
        rects.extend(layout.rows.iter().copied());
        rects.extend(layout.buttons.iter().copied());
    }
    for layout in [&drawn.stats, &drawn.settings].into_iter().flatten() {
        rects.extend(stats_hit_rects(layout));
    }
    if let Some((view, layout)) = &drawn.features {
        base.extend(layout.controls(view));
    }
    // The dialogs: what their pointer is a hand over (`control_at`).
    rects.extend(drawn.identity.iter().flat_map(IdentityLayout::controls));
    rects.extend(
        drawn
            .finding_dialog
            .iter()
            .flat_map(FindingDialogLayout::controls),
    );
    rects.extend(drawn.commands.iter().flat_map(CommandsLayout::controls));
    rects.extend(
        drawn
            .new_feature
            .iter()
            .flat_map(NewFeatureLayout::controls),
    );
    rects.extend(drawn.machine.iter().flat_map(|l| l.buttons.iter().copied()));
    rects.extend(
        drawn
            .shot_viewer
            .iter()
            .flat_map(|l| l.buttons.iter().map(|(_, r)| *r)),
    );
    // A part not shown (a splitter with no tree) is laid out empty.
    let shown = |r: &Rect| r.size.w > 0 && r.size.h > 0;
    rects.retain(shown);
    base.retain(shown);
    (rects, base)
}

/// `rects` outlined in red, a pixel thick, on a clear buffer of `output`.
fn hit_outlines(rects: &[Rect], output: Size<i32, Logical>, scale: f64) -> MemoryRenderBuffer {
    let mut c = Canvas::new(physical(output, scale));
    let px = |v: i32| (v as f64 * scale).round() as i32;
    for rect in rects {
        c.outline(
            px(rect.loc.x),
            px(rect.loc.y),
            px(rect.size.w),
            px(rect.size.h),
            px(1).max(1),
            [0xe0, 0x30, 0x30],
        );
    }
    c.into_buffer(false)
}

#[cfg(test)]
pub(super) fn inside(outer: Rect, inner: Rect) -> bool {
    inner.loc.x >= outer.loc.x
        && inner.loc.y >= outer.loc.y
        && inner.loc.x + inner.size.w <= outer.loc.x + outer.size.w
        && inner.loc.y + inner.size.h <= outer.loc.y + outer.size.h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_dims_all_under_it_as_far_as_it_has_faded_in() {
        let p = Theme::Dark.palette();
        let output: Size<i32, Logical> = (1920, 1080).into();
        let dialog = Part::new(
            &MemoryRenderBuffer::default(),
            (700, 400).into(),
            (520, 280).into(),
            0.5,
        );
        let parts = scrimmed(Some(dialog), output, p);
        // The dialog in front, then the scrim over the whole output.
        assert_eq!(parts.len(), 2);
        assert!(!parts[0].stretched && parts[1].stretched);
        assert_eq!(parts[1].size, output);
        assert_eq!(parts[1].alpha, p.scrim * 0.5);
        assert!(scrimmed(None, output, p).is_empty());
    }
}

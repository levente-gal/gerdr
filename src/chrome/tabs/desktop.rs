//! What a gerdr with a window adds to `tabs`.

use super::super::{
    Canvas, Density, Painter, Palette, Rgb, STATUS_GAP, STATUS_WIDTH, STROKE, Theme, agent_icon,
    chevron_side, cross, eye, icon_sdf, label_font_size, mix, new_tab, no_restart, physical,
    rounded_rect, segment, stages_mark, status_dot, tab_strip_height, tray, zoom_corners,
};
use super::*;
use crate::chrome::{moon, sun};
use crate::panes::app_icons::github_icon;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;

/// Signed distance to a monitor icon centred on the origin: a screen on a
/// stand. The theme follows the system.
fn monitor(x: f32, y: f32, s: f32) -> f32 {
    let screen =
        rounded_rect(x, y, -7.0 * s, -6.0 * s, 14.0 * s, 10.0 * s, 1.5 * s).abs() - STROKE * s;
    let neck = segment(x, y, 0.0, 4.0 * s, 0.0, 6.5 * s) - STROKE * s;
    let foot = segment(x, y, -3.5 * s, 6.5 * s, 3.5 * s, 6.5 * s) - STROKE * s;
    screen.min(neck).min(foot)
}

/// Signed distance to a "!" in a ring centred on the origin: something
/// went wrong.
fn alert(x: f32, y: f32, s: f32) -> f32 {
    let ring = (x.hypot(y) - 7.0 * s).abs() - STROKE * s;
    let bar = segment(x, y, 0.0, -3.6 * s, 0.0, 0.8 * s) - 1.1 * s;
    let dot = x.hypot(y - 3.4 * s) - 1.2 * s;
    ring.min(bar).min(dot)
}

impl Painter {
    /// The tab strip: one line per tab that fits (status mark, or GitHub's
    /// on a tab showing a GitHub page; number for the first nine, title,
    /// "×" on the active tab and under the pointer), the "more tabs" chip
    /// while some don't fit, the "+" pill after them, and
    /// at the right end the watch button, the overflow chip, the PREFIX
    /// badge, the inbox button with its count and the theme switch. A strip
    /// lower than the comfortable height is compact.
    #[cfg(test)]
    pub(in crate::chrome) fn tab_strip_view(
        &self,
        view: &TabStripView,
        theme: Theme,
        size: Size<i32, Logical>,
        scale: f64,
    ) -> MemoryRenderBuffer {
        self.tab_strip_in(view, &view.layout(size), theme, size, scale)
    }

    /// The tab strip showing `view`, laid out as `layout`.
    pub(in crate::chrome) fn tab_strip_in(
        &self,
        view: &TabStripView,
        layout: &TabLayout,
        theme: Theme,
        size: Size<i32, Logical>,
        scale: f64,
    ) -> MemoryRenderBuffer {
        let p = theme.palette();
        let mut c = Canvas::new(physical(size, scale));
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        let pad = (PADDING * s).round();
        let line = px(1).max(1);
        let compact = size.h < tab_strip_height(Density::Comfortable);
        let font = if compact {
            font_size()
        } else {
            label_font_size()
        };
        let alpha = view.alpha();
        let lit = |hit: TabHit| view.hover == Some(hit) && alpha > 0.0;
        c.fill(0, 0, c.w, c.h, p.tab_bar);
        c.fill(0, c.h - line, c.w, line, p.border);

        // Back and forward at the left end, greyed with nowhere to go,
        // and the line between them and the first tab.
        for (button, hit, can, left) in [
            (layout.back, TabHit::Back, view.nav.0, true),
            (layout.forward, TabHit::Forward, view.nav.1, false),
        ] {
            let lit = can && lit(hit);
            if lit {
                let fill = mix(p.tab_bar, p.element, alpha);
                self.pill(&mut c, button, PILL_RADIUS, fill, scale);
            }
            // Greyed well below the muted icons: the placeholder colour
            // alone is too close to them to tell.
            let color = match (can, lit) {
                (false, _) => mix(p.tab_bar, p.placeholder, NAV_GREYED),
                (true, true) => p.text,
                (true, false) => p.muted,
            };
            icon_sdf(&mut c, button, scale, color, |x, y| {
                chevron_side(left, x, y, s)
            });
        }
        c.fill(px(NAV_WIDTH) - line, 0, line, c.h, p.border);
        let band = (0, c.h);
        for (i, (rect, tab)) in layout.tabs.iter().zip(&view.tabs).enumerate() {
            if rect.size.w == 0 {
                continue;
            }
            let (x, w) = (
                px(rect.loc.x),
                px(rect.loc.x + rect.size.w) - px(rect.loc.x),
            );
            let is_active = i == view.active;
            let hovered = lit(TabHit::Tab(i)) || lit(TabHit::Close(i)) || lit(TabHit::Unzoom(i));
            // Like Zed: the active tab opens into the editor below it; a
            // tab under the pointer lifts a little.
            if is_active {
                c.fill(x, 0, w - line, c.h, p.tab_active);
            } else if hovered {
                let fill = mix(p.tab_bar, p.element, alpha);
                c.fill(x, 0, w - line, c.h - line, fill);
            }
            c.fill(x + w - line, 0, line, c.h, p.border);

            // A feature's panel tab, the workspace's main one: tinted
            // toward the accent, an accent line along its top, the
            // Features stairs mark and the stage the feature is at.
            if tab.pinned {
                if !is_active && !hovered {
                    let tint = mix(p.tab_bar, p.accent, PINNED_TINT);
                    c.fill(x, 0, w - line, c.h - line, tint);
                }
                let edge = if is_active {
                    p.accent
                } else {
                    mix(p.tab_bar, p.accent, 0.5)
                };
                c.fill(x, 0, w - line, px(PINNED_LINE), edge);
                let icon = Rectangle::new(
                    (rect.loc.x + PADDING as i32, 0).into(),
                    (PINNED_ICON, size.h).into(),
                );
                icon_sdf(&mut c, icon, scale, p.accent, |x, y| stages_mark(x, y, s));
                let text_x = px(icon.loc.x + PINNED_ICON + STATUS_GAP) as f32;
                let right = px(rect.loc.x + rect.size.w - GAP) as f32 - pad;
                let label = tab.stage.unwrap_or(&tab.title);
                let color = if is_active { p.text } else { p.muted };
                self.text(&mut c, label, font, text_x, right, band, scale, color);
                continue;
            }

            if let Some((_, name)) = view.renaming.as_ref().filter(|(t, _)| *t == i)
                && let Some(field) = layout.rename_field(i)
            {
                self.field(&mut c, name, "Tab name", field, true, scale, p);
                continue;
            }

            let close = layout.closes[i];
            let show_close = close.size.w > 0 && (is_active || hovered);
            let mut right = if show_close {
                px(close.loc.x) as f32 - px(PLUS_GAP) as f32
            } else {
                px(rect.loc.x + rect.size.w - GAP) as f32 - pad
            };
            // Its agent's dot, before the "×" (where it goes, shown or not).
            let badge = tab_badge(tab);
            if let Some(kind) = tab_dot_kind(tab) {
                let dot = tab_dot(*rect, close, size.h);
                status_dot(&mut c, dot, kind, scale, p);
                right = right.min(px(dot_slot(tab_dot_line(*rect, close, size.h)).loc.x) as f32);
            }
            // A pane fills the tab: its mark, before the dot, unzooms it.
            if let Some(mark) = tab_zoom_mark(tab, *rect, close, size.h) {
                if lit(TabHit::Unzoom(i)) {
                    let behind = if is_active { p.tab_active } else { p.element };
                    self.pill(&mut c, mark, 4.0, mix(behind, p.selected, alpha), scale);
                }
                let color = if lit(TabHit::Unzoom(i)) {
                    p.text
                } else {
                    p.muted
                };
                icon_sdf(&mut c, mark, scale, color, |x, y| {
                    zoom_corners(true, x, y, s)
                });
                right = right.min(px(mark.loc.x) as f32);
            }
            // What runs in the tab won't run again after a reboot: say so
            // before the "×" and the dot.
            if tab.restart == Some(false) {
                let mark_w = px(STATUS_WIDTH) as f32;
                let mark = Rectangle::new(
                    (((right - mark_w) / s).round() as i32, 0).into(),
                    (STATUS_WIDTH, size.h).into(),
                );
                icon_sdf(&mut c, mark, scale, p.placeholder, |x, y| {
                    no_restart(x, y, s)
                });
                right = px(mark.loc.x) as f32 - px(STATUS_GAP) as f32;
            }
            // Before the number, a mark: its agent's icon when its status
            // says something, else GitHub's when the tab shows a GitHub page.
            let mut text_x = x as f32 + pad;
            let mark = Rectangle::new(
                (rect.loc.x + PADDING as i32, 0).into(),
                (STATUS_WIDTH, size.h).into(),
            );
            let github = tab.github.then(github_icon).flatten();
            if let Some(badge) = badge {
                let tint = if is_active { p.muted } else { p.placeholder };
                let icon = tab_icon_rect(*rect, size.h);
                agent_icon(&mut c, icon, TAB_ICON, badge.icon, tint, scale);
                text_x += ((TAB_ICON + STATUS_GAP) as f32 * s).round();
            } else if let Some(icon) = &github {
                let tint = if is_active { p.muted } else { p.placeholder };
                c.picture_sized(icon, mark, scale, tint, GITHUB_ICON_SIZE);
                text_x += ((STATUS_WIDTH + STATUS_GAP) as f32 * s).round();
            }
            // Only the tabs a key goes to have a number.
            let after = if i < NUMBERED_TABS {
                let number = (i + 1).to_string();
                let end = self.text(
                    &mut c,
                    &number,
                    font,
                    text_x,
                    right,
                    band,
                    scale,
                    if is_active { p.muted } else { p.placeholder },
                );
                end + px(8) as f32
            } else {
                text_x
            };
            self.text(
                &mut c,
                &tab.title,
                font,
                after,
                right,
                band,
                scale,
                if is_active { p.text } else { p.muted },
            );
            if show_close {
                if lit(TabHit::Close(i)) {
                    let behind = if is_active { p.tab_active } else { p.element };
                    self.pill(&mut c, close, 4.0, mix(behind, p.selected, alpha), scale);
                }
                let color = if lit(TabHit::Close(i)) {
                    p.text
                } else {
                    p.muted
                };
                icon_sdf(&mut c, close, scale, color, |x, y| cross(x, y, s));
            }
        }
        if let Some(chip) = layout.more {
            let fill = if lit(TabHit::More) {
                mix(p.element, p.selected, alpha)
            } else {
                p.element
            };
            self.pill(&mut c, chip, PILL_RADIUS, fill, scale);
            let arrow = Rectangle::new(chip.loc, (PILL - 8, PILL).into());
            icon_sdf(&mut c, arrow, scale, p.muted, |x, y| {
                chevron_side(false, x, y, s)
            });
            let count = Rectangle::new(
                (arrow.loc.x + arrow.size.w - 2, chip.loc.y).into(),
                (chip.size.w - arrow.size.w, chip.size.h).into(),
            );
            let hidden = layout.hidden().len().to_string();
            self.centered(&mut c, &hidden, small_font_size(), count, scale, p.text);
        }
        if layout.plus.size.w > 0 {
            // A soft rounded square with a large "+", centred in the strip.
            let fill = if lit(TabHit::Plus) {
                mix(p.element, p.selected, alpha)
            } else {
                p.element
            };
            self.pill(&mut c, layout.plus, PILL_RADIUS, fill, scale);
            icon_sdf(&mut c, layout.plus, scale, p.text, |x, y| new_tab(x, y, s));
        }

        if let Some(chip) = layout.overflow {
            let fill = if lit(TabHit::Overflow) {
                mix(p.element, p.selected, alpha)
            } else {
                p.element
            };
            self.pill(&mut c, chip, PILL_RADIUS, fill, scale);
            let dots = Rectangle::new(chip.loc, (PILL - 6, PILL).into());
            icon_sdf(&mut c, dots, scale, p.muted, |x, y| ellipsis(x, y, s));
            let count = Rectangle::new(
                (dots.loc.x + dots.size.w, chip.loc.y).into(),
                (chip.size.w - dots.size.w, chip.size.h).into(),
            );
            self.centered(
                &mut c,
                &view.elsewhere.0.to_string(),
                small_font_size(),
                count,
                scale,
                p.text,
            );
            // The warning dot, a badge on the chip's top right corner.
            let badge = Rectangle::new(
                (chip.loc.x + chip.size.w - 9, chip.loc.y + 1).into(),
                (8, 8).into(),
            );
            icon_sdf(&mut c, badge, scale, p.warning, |x, y| x.hypot(y) - 3.2 * s);
        }

        if let (Some(button), Some(watching)) = (layout.watch, view.watch) {
            let glow = lit(TabHit::Watch).then_some(alpha);
            self.watch_button(&mut c, button, watching, glow, scale, p);
        }

        if let (Some(button), Some(count)) = (layout.inbox, view.inbox) {
            self.inbox_button(&mut c, button, count, lit(TabHit::Inbox), alpha, scale, p);
        }

        if let (Some(button), Some(count)) = (layout.problems, view.problems) {
            let lit = lit(TabHit::Problems);
            self.problems_button(&mut c, button, count, lit, alpha, scale, p);
        }

        if let Some(badge) = layout.prefix {
            let (bx, by, bw, bh) = super::super::rect_px(badge, scale);
            c.rounded(bx, by, bw, bh, bh / 2.0, p.accent);
            self.centered(
                &mut c,
                "PREFIX",
                small_font_size(),
                badge,
                scale,
                p.on_accent,
            );
        }

        // The switch shows the mode in use: a monitor while following the
        // system, else the moon or the sun.
        if lit(TabHit::Toggle) {
            let fill = mix(p.tab_bar, p.element, alpha);
            self.pill(&mut c, layout.toggle, PILL_RADIUS, fill, scale);
        }
        let icon = mode_icon(view.mode);
        icon_sdf(&mut c, layout.toggle, scale, p.muted, |x, y| icon(x, y, s));
        c.into_buffer(true)
    }

    /// The button watching the CI of the pull request shown, at `rect`: an
    /// outlined pill saying "Watch CI", or while `watching` a filled one
    /// saying "Watching"; lighter while `lit`, fading in by its alpha.
    fn watch_button(
        &self,
        c: &mut Canvas,
        rect: Rect,
        watching: bool,
        lit: Option<f32>,
        scale: f64,
        p: &Palette,
    ) {
        let px = |v: i32| (v as f64 * scale).round() as i32;
        let s = scale as f32;
        let (label, content) = if watching {
            let fill = match lit {
                Some(alpha) => mix(p.accent, p.text, 0.15 * alpha),
                None => p.accent,
            };
            self.pill(c, rect, PILL_RADIUS, fill, scale);
            ("Watching", p.on_accent)
        } else {
            let b = px(1).max(1) as f32;
            let fill = match lit {
                Some(alpha) => mix(p.tab_bar, p.element, alpha),
                None => p.tab_bar,
            };
            let (x, y, w, h) = super::super::rect_px(rect, scale);
            let r = PILL_RADIUS * s;
            c.rounded(x, y, w, h, r, p.border);
            c.rounded(x + b, y + b, w - 2.0 * b, h - 2.0 * b, r - b, fill);
            ("Watch CI", if lit.is_some() { p.text } else { p.muted })
        };
        // The eye and the label, centred together.
        let text_w = self.text_width(label, small_font_size(), scale) / s;
        let content_w = (WATCH_ICON + WATCH_GAP) as f32 + text_w;
        let start = rect.loc.x + ((rect.size.w as f32 - content_w) / 2.0).round() as i32;
        let icon = Rectangle::new((start, rect.loc.y).into(), (WATCH_ICON, rect.size.h).into());
        icon_sdf(c, icon, scale, content, |x, y| eye(x, y, s));
        self.text(
            c,
            label,
            small_font_size(),
            px(start + WATCH_ICON + WATCH_GAP) as f32,
            px(rect.loc.x + rect.size.w) as f32,
            (px(rect.loc.y), px(rect.size.h)),
            scale,
            content,
        );
    }

    /// The inbox button at `rect`: a tray, lit while `lit` (fading in by
    /// `alpha`), and while `count` isn't 0 a badge with it on the top
    /// right corner.
    #[allow(clippy::too_many_arguments)]
    fn inbox_button(
        &self,
        c: &mut Canvas,
        rect: Rect,
        count: usize,
        lit: bool,
        alpha: f32,
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        if lit {
            self.pill(
                c,
                rect,
                PILL_RADIUS,
                mix(p.tab_bar, p.element, alpha),
                scale,
            );
        }
        let color = if lit { p.text } else { p.muted };
        icon_sdf(c, rect, scale, color, |x, y| tray(x, y, s));
        if count == 0 {
            return;
        }
        let colors = (p.tab_bar, p.accent, p.on_accent);
        self.count_badge(c, rect, count, 99, BADGE_OUT, colors, scale);
    }

    /// The problems button at `rect`: a "!" in a ring in the warning
    /// colour, lit while `lit` (fading in by `alpha`), with a badge saying
    /// how many there are (`count`) on its top right corner.
    #[allow(clippy::too_many_arguments)]
    fn problems_button(
        &self,
        c: &mut Canvas,
        rect: Rect,
        count: usize,
        lit: bool,
        alpha: f32,
        scale: f64,
        p: &Palette,
    ) {
        let s = scale as f32;
        if lit {
            let fill = mix(p.tab_bar, p.element, alpha);
            self.pill(c, rect, PILL_RADIUS, fill, scale);
        }
        icon_sdf(c, rect, scale, p.warning, |x, y| alert(x, y, s));
        let colors = (p.tab_bar, p.warning, p.on_accent);
        self.count_badge(c, rect, count, 99, BADGE_OUT, colors, scale);
    }

    /// A rounded pill filling `rect` (logical) with corners of `radius`.
    fn pill(&self, c: &mut Canvas, rect: Rect, radius: f32, color: Rgb, scale: f64) {
        let (x, y, w, h) = super::super::rect_px(rect, scale);
        c.rounded(x, y, w, h, radius * scale as f32, color);
    }
}

/// The theme mode's icon, as the switch shows it.
fn mode_icon(mode: ThemeMode) -> fn(f32, f32, f32) -> f32 {
    match mode {
        ThemeMode::System => monitor,
        ThemeMode::Dark => moon,
        ThemeMode::Light => sun,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CHIP_GAP, CLOSE, EDGE, NAV_WIDTH, PILL, PINNED_TAB_WIDTH, PINNED_TINT, PLUS_GAP,
        StripParts, TAB_MAX_WIDTH, TAB_MIN_WIDTH, TabHit, TabStripDrawn, TabStripView, TabView,
        WATCH_WIDTH, tab_blinkers, tab_layout, tab_layout_at, tab_rename_field, tab_slot,
        tab_zoom_rect,
    };
    use crate::agents::icons::AgentIcon;
    use crate::chrome::{
        Density, Painter, Rect, Rgb, Theme, ThemeMode, inside, mix, tab_strip_height,
    };
    use crate::geometry::{Logical, Point};
    use crate::panes::herdr::{
        AgentInfo, AgentStatus, PaneState, Process, ProcessInfo, TabDetail, TabInfo,
    };
    use crate::ui::text_field::Line;
    use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
    use std::path::PathBuf;

    fn pane(cwd: Option<&str>, focused: bool) -> PaneState {
        PaneState {
            pane_id: "p1".into(),
            terminal_id: "t1".into(),
            workspace_id: "w1".into(),
            tab_id: "tab1".into(),
            focused,
            cwd: cwd.map(PathBuf::from),
            foreground_cwd: None,
            agent: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: AgentStatus::Unknown,
            scroll: None,
            revision: 0,
            process: None,
            worktree: None,
            repo: None,
        }
    }

    fn process(pid: i32, name: &str, argv0: &str) -> Process {
        Process {
            pid,
            name: name.into(),
            argv: vec![argv0.into()],
            cmdline: argv0.into(),
            cwd: None,
        }
    }

    fn detail(panes: Vec<PaneState>, status: AgentStatus) -> TabDetail {
        TabDetail {
            tab: TabInfo {
                tab_id: "tab1".into(),
                number: 1,
                label: String::new(),
                focused: true,
                pane_count: panes.len() as u32,
                agent_status: status,
            },
            index: 0,
            panes,
        }
    }

    #[test]
    fn a_tab_is_titled_by_its_name_program_folder_or_window() {
        let title = |label: Option<&str>, window: Option<&str>, detail: Option<&TabDetail>| {
            TabView::derive(label, window, detail, &[]).title
        };
        // No herdr: the window's title, but never a terminal's app name.
        assert_eq!(title(None, Some("Alacritty"), None), "terminal");
        assert_eq!(
            title(None, Some("org.alacritty.Alacritty"), None),
            "terminal"
        );
        assert_eq!(
            title(None, Some("main.rs — gerdr"), None),
            "main.rs — gerdr"
        );
        assert_eq!(title(None, Some("✳ claude"), None), "claude");
        assert_eq!(title(None, None, None), "…");
        assert_eq!(title(Some("docs"), Some("Alacritty"), None), "docs");
        assert_eq!(title(Some("  "), Some("Alacritty"), None), "terminal");

        // With herdr: the focused pane's folder while its shell waits.
        let mut idle = pane(Some("/home/x/Personal/gerdr"), true);
        idle.process = Some(ProcessInfo {
            shell_pid: Some(10),
            foreground_process_group_id: Some(10),
            foreground_processes: vec![process(10, "bash", "-bash")],
        });
        let d = detail(
            vec![pane(Some("/tmp/other"), false), idle.clone()],
            AgentStatus::Unknown,
        );
        assert_eq!(title(None, Some("Alacritty"), Some(&d)), "gerdr");
        assert_eq!(title(Some("docs"), Some("Alacritty"), Some(&d)), "docs");

        // The program in front wins over the folder.
        let mut busy = idle.clone();
        busy.process = Some(ProcessInfo {
            shell_pid: Some(10),
            foreground_process_group_id: Some(20),
            foreground_processes: vec![process(20, "cargo", "/usr/bin/cargo")],
        });
        let d = detail(vec![busy.clone()], AgentStatus::Unknown);
        assert_eq!(title(None, Some("Alacritty"), Some(&d)), "cargo");
        // An agent by its name, ahead of its process.
        let mut agent = busy.clone();
        agent.agent = Some("claude".into());
        let d = detail(vec![agent], AgentStatus::Working);
        let view = TabView::derive(None, Some("Alacritty"), Some(&d), &[]);
        assert_eq!(view.title, "claude");
        assert_eq!(view.status, Some(AgentStatus::Working));
        assert_eq!(view.agent, Some(AgentIcon::Claude));
        // A pane with no folder yet falls back to the window.
        let d = detail(vec![pane(None, true)], AgentStatus::Unknown);
        assert_eq!(title(None, Some("Alacritty"), Some(&d)), "terminal");
        assert_eq!(title(None, Some("vim notes"), Some(&d)), "vim notes");
        // The root folder has a name too.
        let d = detail(vec![pane(Some("/"), true)], AgentStatus::Unknown);
        assert_eq!(title(None, None, Some(&d)), "/");
    }

    #[test]
    fn activity_folds_idle_shells_and_duplicates() {
        let shell = |pid| ProcessInfo {
            shell_pid: Some(pid),
            foreground_process_group_id: Some(pid),
            foreground_processes: vec![process(pid, "bash", "bash")],
        };
        let mut a = pane(Some("/w"), true);
        a.process = Some(shell(1));
        let mut b = pane(Some("/w"), false);
        b.process = Some(shell(2));
        let mut c = pane(Some("/w"), false);
        c.process = Some(ProcessInfo {
            shell_pid: Some(3),
            foreground_process_group_id: Some(4),
            foreground_processes: vec![process(4, "cargo", "cargo"), process(5, "rustc", "rustc")],
        });
        let d = detail(vec![a, b, c.clone(), c], AgentStatus::Unknown);
        let view = TabView::derive(None, None, Some(&d), &[]);
        assert_eq!(view.activity, "cargo | rustc");
        let mut agent = pane(Some("/w"), true);
        agent.agent = Some("claude".into());
        agent.agent_status = AgentStatus::Blocked;
        let mut info = agent_info();
        info.agent = Some("claude".into());
        info.name = Some("auth".into());
        info.agent_status = AgentStatus::Blocked;
        let agents = [info];
        let d = detail(vec![agent], AgentStatus::Blocked);
        let view = TabView::derive(None, None, Some(&d), &agents);
        assert_eq!(view.activity, "claude \"auth\" blocked");
        assert_eq!(view.tooltip(), "claude · /w");
    }

    #[test]
    fn a_tab_derived_again_follows_its_agents_and_label() {
        let mut agent = pane(Some("/w"), true);
        agent.agent = Some("claude".into());
        agent.agent_status = AgentStatus::Working;
        let d = detail(vec![agent], AgentStatus::Working);
        let mut info = agent_info();
        info.agent = Some("claude".into());
        info.name = Some("auth".into());
        info.agent_status = AgentStatus::Working;
        let first = TabView::derive(None, None, Some(&d), std::slice::from_ref(&info));
        assert!(first.activity.contains("\"auth\""), "{}", first.activity);
        // An agent of another pane changes nothing; its own name does.
        let mut other = info.clone();
        other.pane_id = "elsewhere".into();
        let again = TabView::derive(None, None, Some(&d), &[info.clone(), other]);
        assert_eq!(again, first);
        info.name = Some("billing".into());
        let renamed = TabView::derive(None, None, Some(&d), std::slice::from_ref(&info));
        assert!(renamed.activity.contains("billing"), "{}", renamed.activity);
        let named = TabView::derive(Some("mine"), None, Some(&d), std::slice::from_ref(&info));
        assert_eq!(named.title, "mine");
        let now = TabView::derive_now(Some("mine"), None, Some(&d), &[info]);
        assert_eq!(named, now);
    }

    fn agent_info() -> AgentInfo {
        serde_json::from_value(serde_json::json!({
            "pane_id": "p1",
            "terminal_id": "t1",
            "workspace_id": "w1",
            "tab_id": "tab1",
            "agent": null,
            "display_agent": null,
            "name": null,
            "agent_session": null,
            "cwd": null,
            "foreground_cwd": null,
            "title": null,
            "terminal_title": null,
            "terminal_title_stripped": null
        }))
        .expect("an agent with defaults")
    }

    fn strip(density: Density) -> crate::geometry::Size<i32, crate::geometry::Logical> {
        (900, tab_strip_height(density)).into()
    }

    #[test]
    fn the_strip_is_36_comfortable_and_30_compact() {
        assert_eq!(tab_strip_height(Density::Comfortable), 36);
        assert_eq!(tab_strip_height(Density::Compact), 30);
    }

    #[test]
    fn the_layout_tiles_the_strip_without_gaps_at_both_densities() {
        for density in [Density::Comfortable, Density::Compact] {
            let size = strip(density);
            let l = tab_layout(3, size, true, true, false, false);
            let h = size.h;
            // Tabs run from the left edge, each straight after the last,
            // the full height of the strip.
            assert_eq!(l.tabs[0].loc.x, NAV_WIDTH);
            for pair in l.tabs.windows(2) {
                assert_eq!(pair[1].loc.x, pair[0].loc.x + pair[0].size.w);
            }
            assert!(
                l.tabs
                    .iter()
                    .all(|t| t.size.h == h && t.size.w == TAB_MAX_WIDTH.min(t.size.w))
            );
            // The "+" is one pill, vertically centred, right after the tabs.
            let last = l.tabs[2];
            assert_eq!(l.plus.size, (PILL, PILL).into());
            assert_eq!(l.plus.loc.y, (h - PILL) / 2);
            assert_eq!(l.plus.loc.x, last.loc.x + last.size.w + PLUS_GAP);
            // The switch keeps the right end; the chips sit left of it,
            // none overlapping.
            assert_eq!(l.toggle.size, (PILL, PILL).into());
            assert_eq!(l.toggle.loc.x + l.toggle.size.w, size.w - EDGE);
            let prefix = l.prefix.unwrap();
            let overflow = l.overflow.unwrap();
            assert!(prefix.loc.x + prefix.size.w < l.toggle.loc.x);
            assert!(overflow.loc.x + overflow.size.w < prefix.loc.x);
            assert!(l.plus.loc.x + l.plus.size.w < overflow.loc.x);
            // Each "×" is inside its tab, and inside the hit rect of a
            // pointer over it.
            for (tab, close) in l.tabs.iter().zip(&l.closes) {
                assert_eq!(close.size, (CLOSE, CLOSE).into());
                assert!(inside(*tab, *close));
                let (cx, cy) = (close.loc.x + 1, close.loc.y + 1);
                assert!(matches!(l.hit(cx, cy), Some(TabHit::Close(_))));
            }
        }
    }

    #[test]
    fn a_zoomed_tab_has_a_mark_that_unzooms_it() {
        let size = strip(Density::Comfortable);
        let zoomed = TabView {
            title: "zsh".into(),
            zoomed: true,
            ..Default::default()
        };
        let view = TabStripView::plain(
            vec![TabView::default(), zoomed],
            1,
            false,
            ThemeMode::System,
        );
        let l = tab_layout(2, size, false, false, false, false);
        assert_eq!(tab_zoom_rect(&view, &l, 0, size.h), None);
        let mark = tab_zoom_rect(&view, &l, 1, size.h).unwrap();
        // Inside its tab, before the "×" and clear of it.
        assert!(inside(l.tabs[1], mark));
        assert!(mark.loc.x + mark.size.w <= l.closes[1].loc.x);
        let mid = |r: Rect| -> Point<i32, Logical> {
            (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2).into()
        };
        let drawn = TabStripDrawn::of(&view, Rect::new((0, 0).into(), size));
        assert_eq!(drawn.hit_at(mid(mark)), Some(TabHit::Unzoom(1)));
        assert_eq!(drawn.hit_at(mid(l.closes[1])), Some(TabHit::Close(1)));
        // The same place on a tab not zoomed is the tab.
        let shifted = mid(mark) - Point::from((l.tabs[1].loc.x - l.tabs[0].loc.x, 0));
        assert_eq!(drawn.hit_at(shifted), Some(TabHit::Tab(0)));
        // A tab too narrow for a "×" has no mark either.
        let narrow = tab_layout(20, (400, 36).into(), false, false, false, false);
        let many = TabStripView::plain(vec![view.tabs[1].clone(); 20], 0, false, ThemeMode::System);
        assert_eq!(tab_zoom_rect(&many, &narrow, 3, 36), None);
        let painter = Painter::new();
        for hover in [None, Some(TabHit::Unzoom(1))] {
            let view = TabStripView {
                hover,
                hover_alpha: 16,
                ..view.clone()
            };
            painter.tab_strip_view(&view, Theme::Dark, size, 1.5);
        }
    }

    #[test]
    fn squeezed_tabs_make_room_for_the_chips() {
        let size = strip(Density::Comfortable);
        let free = tab_layout(6, size, false, false, false, false);
        let chips = tab_layout(6, size, true, true, false, false);
        assert!(chips.tabs[0].size.w < free.tabs[0].size.w);
        assert_eq!(chips.more, None);
        let last = chips.tabs[5];
        assert!(chips.plus.loc.x + PILL < chips.overflow.unwrap().loc.x);
        assert_eq!(chips.plus.loc.x, last.loc.x + last.size.w + PLUS_GAP);
        // The PREFIX badge's room is kept while it doesn't show: pressing
        // the prefix moves nothing.
        let armed = tab_layout(6, size, true, false, false, false);
        let unarmed = tab_layout(6, size, false, false, false, false);
        assert_eq!((armed.tabs, armed.plus), (unarmed.tabs, unarmed.plus));
        assert_eq!(unarmed.prefix, None);
        // Nothing to hit without tabs but the "+" and the switch; without
        // a workspace, not even the "+".
        let none = tab_layout(0, size, false, false, false, false);
        assert!(none.tabs.is_empty());
        let (x, y) = (none.plus.loc.x + 2, none.plus.loc.y + 2);
        assert_eq!(none.hit(x, y), Some(TabHit::Plus));
        assert_eq!(none.hit(size.w - EDGE - 2, 10), Some(TabHit::Toggle));
        let bare = tab_layout_at(0, 0, size, StripParts::default());
        assert_eq!(bare.hit(x, y), None);
    }

    #[test]
    fn tabs_that_dont_fit_go_behind_the_more_chip_but_the_active_one() {
        let size = (400, 36).into();
        let plus = StripParts {
            plus: true,
            ..StripParts::default()
        };
        for active in [0, 1, 7, 19] {
            let l = tab_layout_at(20, active, size, plus);
            let shown: Vec<usize> = (0..20).filter(|&i| l.tabs[i].size.w > 0).collect();
            assert!(!shown.is_empty() && shown.contains(&active), "{active}");
            assert_eq!(l.hidden().len(), 20 - shown.len());
            // Each shown one keeps its "×", and they run on from the left.
            for &i in &shown {
                assert!(l.tabs[i].size.w >= TAB_MIN_WIDTH);
                assert!(l.closes[i].size.w > 0);
            }
            assert_eq!(l.tabs[shown[0]].loc.x, NAV_WIDTH);
            let mid = |r: Rect| (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2);
            assert_eq!(l.hit(mid(l.tabs[active]).0, 10), Some(TabHit::Tab(active)));
            // The chip after them, then the "+", clear of the switch.
            let more = l.more.expect("a more chip");
            let end = l.tabs[*shown.last().unwrap()];
            assert!(more.loc.x >= end.loc.x + end.size.w);
            assert_eq!(l.hit(mid(more).0, mid(more).1), Some(TabHit::More));
            assert!(more.loc.x + more.size.w < l.plus.loc.x);
            assert!(l.plus.loc.x + PILL < l.toggle.loc.x);
        }
        let painter = Painter::new();
        let tabs = vec![TabView::default(); 20];
        let mut view = TabStripView::plain(tabs, 12, true, ThemeMode::System);
        view.hover = Some(TabHit::More);
        view.hover_alpha = 16;
        painter.tab_strip_view(&view, Theme::Light, size, 1.5);
    }

    #[test]
    fn hits_map_every_part_of_the_strip() {
        let size = strip(Density::Comfortable);
        let l = tab_layout(2, size, true, true, false, false);
        let mid = |r: Rect| (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2);
        let at = |(x, y)| l.hit(x, y);
        assert_eq!(at(mid(l.tabs[0])), Some(TabHit::Tab(0)));
        assert_eq!(at(mid(l.tabs[1])), Some(TabHit::Tab(1)));
        // Back and forward at the left end, before the first tab.
        assert_eq!(at(mid(l.back)), Some(TabHit::Back));
        assert_eq!(at(mid(l.forward)), Some(TabHit::Forward));
        assert!(l.forward.loc.x + l.forward.size.w < l.tabs[0].loc.x);
        // The border pixel belongs to the tab on its left.
        assert_eq!(at((l.tabs[1].loc.x - 1, 1)), Some(TabHit::Tab(0)));
        assert_eq!(at(mid(l.closes[1])), Some(TabHit::Close(1)));
        assert_eq!(at(mid(l.plus)), Some(TabHit::Plus));
        assert_eq!(at(mid(l.overflow.unwrap())), Some(TabHit::Overflow));
        assert_eq!(at(mid(l.prefix.unwrap())), Some(TabHit::Prefix));
        assert_eq!(at(mid(l.toggle)), Some(TabHit::Toggle));
        // Just above the "+" pill is nothing.
        assert_eq!(at((l.plus.loc.x + 2, l.plus.loc.y - 1)), None);
        assert_eq!(at((l.plus.loc.x + 2, size.h - 1)), None);
    }

    #[test]
    fn a_drag_finds_the_slot_under_the_pointer() {
        let strip = |count| tab_layout(count, (900, PILL).into(), false, false, false, false);
        assert_eq!(tab_slot(&strip(3), -5.0), 0);
        assert_eq!(tab_slot(&strip(3), 10.0), 0);
        assert_eq!(tab_slot(&strip(3), 300.0), 1);
        assert_eq!(tab_slot(&strip(3), 890.0), 2);
        assert_eq!(tab_slot(&strip(0), 100.0), 0);
    }

    /// The pixel at `(x, y)` of `buffer`.
    fn pixel(mut buffer: MemoryRenderBuffer, w: i32, x: i32, y: i32) -> Rgb {
        let mut out = [0; 3];
        let _ = buffer.render().draw(|mem| {
            let i = ((y * w + x) * 4) as usize;
            out = [mem[i + 2], mem[i + 1], mem[i]];
            Ok::<_, ()>(Vec::new())
        });
        out
    }

    #[test]
    fn hover_pills_are_painted_exactly_on_the_hit_rects() {
        let painter = Painter::new();
        let p = Theme::Dark.palette();
        let size = strip(Density::Comfortable);
        let tabs = vec![TabView::default(), TabView::default()];
        let mut view = TabStripView::plain(tabs, 0, false, ThemeMode::System);
        view.elsewhere = (2, 1);
        view.hover_alpha = 16;
        let l = tab_layout(2, size, false, true, false, false);
        let paint = |view: &TabStripView| painter.tab_strip_view(view, Theme::Dark, size, 1.0);
        let at = |view: &TabStripView, x, y| pixel(paint(view), size.w, x, y);

        // The "+" pill: lit inside its rect, the strip just outside it.
        view.hover = Some(TabHit::Plus);
        let lit = mix(p.element, p.selected, 1.0);
        assert_eq!(at(&view, l.plus.loc.x + 2, l.plus.loc.y + 2), lit);
        assert_eq!(at(&view, l.plus.loc.x - 1, l.plus.loc.y + 10), p.tab_bar);
        assert_eq!(at(&view, l.plus.loc.x + 10, l.plus.loc.y - 1), p.tab_bar);
        assert_eq!(at(&view, l.plus.loc.x + 10, l.plus.loc.y + PILL), p.tab_bar);

        // An inactive tab under the pointer: lit from its left edge to the
        // border on its right, which stays the border.
        view.hover = Some(TabHit::Tab(1));
        let tab = l.tabs[1];
        let lit = mix(p.tab_bar, p.element, 1.0);
        assert_eq!(at(&view, tab.loc.x, 2), lit);
        assert_eq!(at(&view, tab.loc.x + tab.size.w - 2, 2), lit);
        assert_eq!(at(&view, tab.loc.x + tab.size.w - 1, 2), p.border);
        assert_eq!(at(&view, tab.loc.x - 1, 2), p.border);
        // The active tab stays its own colour.
        assert_eq!(at(&view, l.tabs[0].loc.x + 2, 2), p.tab_active);

        // The back button lights while it can go back, not while greyed.
        view.hover = Some(TabHit::Back);
        let b = l.back;
        assert_eq!(at(&view, b.loc.x + 3, b.loc.y + 3), p.tab_bar);
        view.nav = (true, false);
        assert_eq!(
            at(&view, b.loc.x + 3, b.loc.y + 3),
            mix(p.tab_bar, p.element, 1.0)
        );
        assert_eq!(at(&view, b.loc.x - 1, b.loc.y + 10), p.tab_bar);
        view.nav = (false, false);

        // The switch and the overflow chip light inside their rects only.
        view.hover = Some(TabHit::Toggle);
        let t = l.toggle;
        assert_eq!(
            at(&view, t.loc.x + 3, t.loc.y + 3),
            mix(p.tab_bar, p.element, 1.0)
        );
        assert_eq!(at(&view, t.loc.x - 1, t.loc.y + 10), p.tab_bar);
        view.hover = Some(TabHit::Overflow);
        let o = l.overflow.unwrap();
        assert_eq!(
            at(&view, o.loc.x + 3, o.loc.y + 10),
            mix(p.element, p.selected, 1.0)
        );
        assert_eq!(at(&view, o.loc.x - 1, o.loc.y + 10), p.tab_bar);
        // The warning dot sits on the chip.
        assert_eq!(at(&view, o.loc.x + o.size.w - 5, o.loc.y + 5), p.warning);

        // With no hover nothing is lit, at either scale or theme.
        view.hover = None;
        assert_eq!(at(&view, l.plus.loc.x + 2, l.plus.loc.y + 2), p.element);
        assert_eq!(at(&view, tab.loc.x, 2), p.tab_bar);
        painter.tab_strip_view(&view, Theme::Light, size, 2.0);
    }

    #[test]
    fn the_prefix_badge_and_rename_field_stay_off_the_tabs() {
        let painter = Painter::new();
        let p = Theme::Light.palette();
        let size = strip(Density::Compact);
        let tabs = vec![TabView::default(); 4];
        let mut view = TabStripView::plain(tabs, 1, true, ThemeMode::Light);
        let l = tab_layout(4, size, true, false, false, false);
        let badge = l.prefix.unwrap();
        let buffer = painter.tab_strip_view(&view, Theme::Light, size, 1.0);
        let at = |x, y| pixel(buffer.clone(), size.w, x, y);
        assert_eq!(
            at(badge.loc.x + badge.size.w / 2, badge.loc.y + 3),
            p.accent
        );
        assert_eq!(
            at(badge.loc.x - 2, badge.loc.y + badge.size.h / 2),
            p.tab_bar
        );
        let last = l.tabs[3];
        assert!(last.loc.x + last.size.w + PLUS_GAP + PILL < badge.loc.x);

        // Renaming tab 2 draws a field inside it, and clicks find it.
        view.renaming = Some((2, Line::from("docs")));
        let strip_rect = Rect::new((200, 0).into(), size);
        let drawn = TabStripDrawn::of(&view, strip_rect);
        let field = tab_rename_field(&view, &drawn, 1.0).unwrap();
        let mut inside_tab = l.tabs[2];
        inside_tab.loc.x += 200;
        assert!(inside(inside_tab, field.area));
        assert_eq!(field.line, Line::from("docs"));
        let buffer = painter.tab_strip_view(&view, Theme::Light, size, 1.0);
        let at = |x, y| pixel(buffer.clone(), size.w, x, y);
        let f = l.rename_field(2).unwrap();
        assert_eq!(at(f.loc.x + f.size.w / 2, f.loc.y + 2), p.element);
        assert_eq!(
            tab_rename_field(
                &TabStripView::plain(Vec::new(), 0, false, ThemeMode::Dark),
                &drawn,
                1.0
            ),
            None
        );
    }

    #[test]
    fn the_watch_button_takes_room_left_of_the_chips_off_the_tabs() {
        let size = strip(Density::Comfortable);
        let l = tab_layout(5, size, true, true, true, false);
        let without = tab_layout(5, size, true, true, false, false);
        assert_eq!(without.watch, None);
        let watch = l.watch.expect("a watch button");
        assert_eq!(watch.size, (WATCH_WIDTH, PILL).into());
        assert_eq!(watch.loc.y, l.plus.loc.y);
        assert_eq!(
            watch.loc.x + watch.size.w + CHIP_GAP,
            l.overflow.unwrap().loc.x
        );
        // The tabs and the "+" make room for it.
        assert!(l.tabs[0].size.w < without.tabs[0].size.w);
        assert!(l.plus.loc.x + PILL < watch.loc.x);
        let last = l.tabs[4];
        assert!(last.loc.x + last.size.w < watch.loc.x);
        let mid = |r: Rect| (r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2);
        let (x, y) = mid(watch);
        assert_eq!(l.hit(x, y), Some(TabHit::Watch));
        assert_eq!(l.hit(watch.loc.x, y), Some(TabHit::Watch));
        assert_eq!(l.hit(watch.loc.x - 1, y), None);
        assert_eq!(l.hit(x, watch.loc.y - 1), None);
        let (x, y) = mid(l.overflow.unwrap());
        assert_eq!(l.hit(x, y), Some(TabHit::Overflow));
    }

    #[test]
    fn the_problems_button_sits_left_of_the_inbox_while_there_are_some() {
        let painter = Painter::new();
        let size = strip(Density::Comfortable);
        let mut view = TabStripView::plain(vec![TabView::default(); 3], 0, false, ThemeMode::Dark);
        view.inbox = Some(0);
        assert_eq!(view.layout(size).problems, None);
        view.problems = Some(2);
        let l = view.layout(size);
        let (button, inbox) = (l.problems.expect("a problems button"), l.inbox.unwrap());
        assert_eq!(button.size, (PILL, PILL).into());
        assert_eq!(button.loc.x + PILL + CHIP_GAP, inbox.loc.x);
        let mid = (button.loc.x + PILL / 2, button.loc.y + PILL / 2);
        assert_eq!(l.hit(mid.0, mid.1), Some(TabHit::Problems));
        // The "!" in the warning colour, in both looks, at its bar.
        for theme in [Theme::Dark, Theme::Light] {
            let buffer = painter.tab_strip_view(&view, theme, size, 2.0);
            let at = pixel(buffer, 2 * size.w, 2 * mid.0, 2 * mid.1 - 4);
            assert_eq!(at, theme.palette().warning, "{theme:?}");
        }
    }

    #[test]
    fn the_inbox_button_sits_by_the_switch() {
        let size = (1200, PILL).into();
        let l = tab_layout(8, size, true, true, true, true);
        let without = tab_layout(8, size, true, true, true, false);
        assert_eq!(without.inbox, None);
        let inbox = l.inbox.expect("an inbox button");
        assert_eq!(inbox.size, (PILL, PILL).into());
        assert_eq!(inbox.loc.x + PILL + CHIP_GAP, l.toggle.loc.x);
        assert_eq!(
            l.prefix.unwrap().loc.x + l.prefix.unwrap().size.w + CHIP_GAP,
            inbox.loc.x
        );
        // It takes room from the tabs, not from the other chips.
        assert!(l.tabs[0].size.w <= without.tabs[0].size.w);
        let mid = (inbox.loc.x + PILL / 2, inbox.loc.y + PILL / 2);
        assert_eq!(l.hit(mid.0, mid.1), Some(TabHit::Inbox));
    }

    #[test]
    fn the_watch_button_lights_on_its_hit_rect_and_fills_while_watching() {
        let painter = Painter::new();
        let p = Theme::Dark.palette();
        let size = strip(Density::Comfortable);
        let mut view = TabStripView::plain(vec![TabView::default()], 0, false, ThemeMode::System);
        view.watch = Some(false);
        view.hover_alpha = 16;
        let w = tab_layout(1, size, false, false, true, false)
            .watch
            .unwrap();
        let at = |view: &TabStripView, x, y| {
            pixel(
                painter.tab_strip_view(view, Theme::Dark, size, 1.0),
                size.w,
                x,
                y,
            )
        };
        let y = w.loc.y + w.size.h / 2;
        // Not watching: an outline around the strip's colour, the
        // element's under the pointer, inside the rect only.
        assert_eq!(at(&view, w.loc.x + 3, y), p.tab_bar);
        assert_eq!(at(&view, w.loc.x, y), p.border);
        view.hover = Some(TabHit::Watch);
        assert_eq!(at(&view, w.loc.x + 3, y), p.element);
        assert_eq!(at(&view, w.loc.x + w.size.w - 3, y), p.element);
        assert_eq!(at(&view, w.loc.x - 1, y), p.tab_bar);
        assert_eq!(at(&view, w.loc.x + w.size.w, y), p.tab_bar);
        // Watching: filled with the accent.
        view.watch = Some(true);
        view.hover = None;
        assert_eq!(at(&view, w.loc.x + 3, y), p.accent);
        assert_eq!(at(&view, w.loc.x - 1, y), p.tab_bar);
        // Hidden: nothing there.
        view.watch = None;
        assert_eq!(at(&view, w.loc.x + 3, y), p.tab_bar);
        painter.tab_strip_view(&view, Theme::Light, size, 2.0);
    }

    #[test]
    fn a_github_tab_carries_githubs_mark_unless_its_status_shows() {
        use crate::chrome::{PADDING, STATUS_WIDTH};
        let painter = Painter::new();
        let p = Theme::Dark.palette();
        let size = strip(Density::Comfortable);
        let l = tab_layout(2, size, false, false, false, false);
        // The mark's slot of tab `i`, before its number, off the strip's
        // bottom border.
        let slot = |tabs: Vec<TabView>, i: usize| -> Vec<Rgb> {
            let view = TabStripView::plain(tabs, 0, false, ThemeMode::Dark);
            let buffer = painter.tab_strip_view(&view, Theme::Dark, size, 1.0);
            let x = l.tabs[i].loc.x + PADDING as i32;
            (x..x + STATUS_WIDTH)
                .flat_map(|x| (1..size.h - 1).map(move |y| (x, y)))
                .map(|(x, y)| pixel(buffer.clone(), size.w, x, y))
                .collect()
        };
        let github = TabView {
            title: "PR #42".into(),
            github: true,
            ..TabView::default()
        };
        // Active and not: the mark shows, the number moves past it.
        let tabs = vec![github.clone(), github.clone()];
        assert!(slot(tabs.clone(), 0).iter().any(|c| *c != p.tab_active));
        assert!(slot(tabs, 1).iter().any(|c| *c != p.tab_bar));
        // An agent's status takes the slot.
        let working = TabView {
            status: Some(AgentStatus::Working),
            ..github.clone()
        };
        let plain = TabView {
            github: false,
            ..working.clone()
        };
        assert_eq!(
            slot(vec![working.clone(), working.clone()], 1),
            slot(vec![plain.clone(), plain], 1)
        );
        // Painted at twice the scale and in the light look too.
        let view = TabStripView::plain(vec![github, working], 1, false, ThemeMode::Light);
        painter.tab_strip_view(&view, Theme::Light, size, 2.0);
    }

    #[test]
    fn a_working_tab_blinks_its_dot_but_not_while_renamed() {
        let size = (900, tab_strip_height(Density::Comfortable)).into();
        let working = TabView {
            title: "gerdr".into(),
            status: Some(AgentStatus::Working),
            agent: Some(AgentIcon::Codex),
            ..TabView::default()
        };
        let done = TabView {
            status: Some(AgentStatus::Done),
            ..working.clone()
        };
        let mut view = TabStripView::plain(
            vec![done, working.clone(), working],
            0,
            false,
            ThemeMode::Dark,
        );
        let dots = tab_blinkers(&view, size);
        let l = tab_layout(3, size, false, false, false, false);
        assert_eq!(dots.len(), 2);
        assert!(inside(l.tabs[1], dots[0]) && inside(l.tabs[2], dots[1]));
        // At the tab's right end, before its "×".
        assert!(dots[0].loc.x > l.tabs[1].loc.x + l.tabs[1].size.w / 2);
        assert!(dots[0].loc.x + dots[0].size.w <= l.closes[1].loc.x);
        view.renaming = Some((1, Line::default()));
        assert_eq!(tab_blinkers(&view, size).len(), 1);
    }

    #[test]
    fn a_tab_running_checks_blinks_its_dot_with_no_agent_icon() {
        let size = (900, tab_strip_height(Density::Comfortable)).into();
        let checks = TabView {
            title: "Checks".into(),
            running: true,
            ..TabView::default()
        };
        assert!(super::tab_badge(&checks).is_none());
        let view = TabStripView::plain(vec![TabView::default(), checks], 0, false, ThemeMode::Dark);
        let dots = tab_blinkers(&view, size);
        let l = tab_layout(2, size, false, false, false, false);
        assert_eq!(dots.len(), 1);
        assert!(inside(l.tabs[1], dots[0]));
    }

    #[test]
    fn a_feature_tab_is_narrow_first_and_always_shown() {
        let size = (500, 36).into();
        let mut tabs = vec![TabView::default(); 12];
        tabs[0].pinned = true;
        for active in [0, 1, 11] {
            let view = TabStripView::plain(tabs.clone(), active, false, ThemeMode::System);
            let l = view.layout(size);
            assert_eq!(l.tabs[0].loc.x, NAV_WIDTH);
            assert_eq!(l.tabs[0].size.w, PINNED_TAB_WIDTH, "{active}");
            assert_eq!(l.closes[0].size.w, 0);
            assert!(l.more.is_some() && !l.hidden().contains(&0));
            assert!(l.tabs[active].size.w > 0);
            // The others run on from it, without gaps.
            let shown: Vec<_> = (1..12).filter(|&i| l.tabs[i].size.w > 0).collect();
            let mut x = NAV_WIDTH + PINNED_TAB_WIDTH;
            for i in shown {
                assert_eq!(l.tabs[i].loc.x, x, "{active}: tab {i}");
                x += l.tabs[i].size.w;
            }
        }
        // With room for all, the others share it; the feature tab stays narrow.
        let view = TabStripView::plain(tabs[..3].to_vec(), 0, false, ThemeMode::System);
        let l = view.layout((1600, 36).into());
        assert_eq!(l.tabs[0].size.w, PINNED_TAB_WIDTH);
        assert!(l.tabs[1].size.w > PINNED_TAB_WIDTH && l.tabs[1].size.w == l.tabs[2].size.w);
    }

    #[test]
    fn a_feature_tab_reads_in_both_themes() {
        use crate::chrome::sidebar::contrast;
        for theme in [Theme::Dark, Theme::Light] {
            let p = theme.palette();
            let tinted = mix(p.tab_bar, p.accent, PINNED_TINT);
            for (what, back) in [("shown", p.tab_active), ("not shown", tinted)] {
                let mark = contrast(p.accent, back);
                assert!(mark >= 3.0, "{theme:?} {what}: mark {mark:.2}:1");
            }
            let text = contrast(p.text, p.tab_active);
            assert!(text >= 4.5, "{theme:?} shown: stage {text:.2}:1");
            let text = contrast(p.muted, tinted);
            assert!(text >= 4.5, "{theme:?} not shown: stage {text:.2}:1");
        }
    }
}

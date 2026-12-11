//! What a gerdr with a window adds to `config`.

use super::*;
use crate::{
    Gerdr, ZoomStep,
    ui::{menu::MenuAction, toast::Level},
};
use calloop::timer::{TimeoutAction, Timer};

impl Gerdr {
    /// Read the config file again whenever it is saved (see
    /// `reload_settings`): told by the kernel, else looking every
    /// `WATCH_INTERVAL`.
    pub fn watch_settings(&mut self) {
        use calloop::{Interest, Mode, PostAction, generic::Generic};
        let path = config_file();
        // Made now, so that a config file made later is seen.
        let watch = path.parent().and_then(|dir| {
            std::fs::create_dir_all(dir).ok()?;
            crate::sys::watch::FolderWatch::new(dir)
        });
        let Some(fd) = watch else {
            return self.poll_settings();
        };
        let source = Generic::new(fd, Interest::READ, Mode::Level);
        let inserted = self.loop_handle.insert_source(source, |_, fd, state| {
            let gone = fd.drain();
            state.settings_maybe_saved();
            if gone {
                state.poll_settings();
                return Ok(PostAction::Remove);
            }
            Ok(PostAction::Continue)
        });
        if let Err(err) = inserted {
            tracing::warn!("watching the settings: {err}");
            self.poll_settings();
        }
    }

    /// Look whether the config file was saved every `WATCH_INTERVAL`.
    fn poll_settings(&mut self) {
        let timer = Timer::from_duration(WATCH_INTERVAL);
        let look = |_, _: &mut (), state: &mut Gerdr| {
            state.settings_maybe_saved();
            TimeoutAction::ToDuration(WATCH_INTERVAL)
        };
        if let Err(err) = self.loop_handle.insert_source(timer, look) {
            tracing::warn!("watching the settings: {err}");
        }
    }

    /// Read the config file again if it changed since it was last read.
    fn settings_maybe_saved(&mut self) {
        let modified = modified();
        if modified != self.settings.settings_modified {
            self.settings.settings_modified = modified;
            self.reload_settings();
        }
    }

    /// Read the config file again and use what it says now (see
    /// `apply_settings`). Says so, with what is wrong with it.
    pub fn reload_settings(&mut self) {
        let problems = self.apply_settings();
        self.settings_problems(&problems, true);
    }

    /// Read the config file again and use what it says now: the keys,
    /// apps, look, git, inbox, kept apps, agents, notifications, how the
    /// services' errors are found and whether new terminals reload their
    /// config.
    /// What is wrong with it.
    pub fn apply_settings(&mut self) -> Vec<String> {
        self.settings.settings_modified = modified();
        let settings = load();
        self.ui.keys.keymap = settings.keymap;
        self.launcher.apps = settings.apps;
        self.settings.density = settings.ui.density;
        self.set_zoom(settings.ui.zoom);
        // Cached drawings see the new size; `arrange` below lays out again.
        self.set_text_size(settings.ui.text_size);
        self.settings.needs_you = settings.ui.needs_you;
        // Turned on again: added again, now.
        if settings.ui.agent_hooks && !self.settings.agent_hooks {
            self.chats.live.installed = false;
        }
        self.settings.agent_hooks = settings.ui.agent_hooks;
        // The panes take the footer's room, or give it back (`arrange`).
        self.settings.show_footer = settings.ui.footer;
        if !self.settings.show_footer {
            self.ui.hover.footer = None;
            self.ui.overlays.tasks_panel = None;
        }
        crate::ui::anim::set_motion(settings.ui.motion);
        if let Some(mode) = settings
            .ui
            .theme
            .filter(|mode| *mode != self.settings.theme_mode)
        {
            self.set_theme_mode(mode);
        }
        self.repos.same_branches = settings.git.same_branches;
        self.repos.top_branches = settings.git.top_branches;
        self.inbox.linear = settings.linear;
        self.view.linear = self.inbox.linear.clone();
        self.keep.apps = settings.keep;
        self.launcher.cli_agents = crate::agents::cli::installed(&settings.agents);
        self.view.cli_agents = self.launcher.cli_agents.clone();
        self.settings.agent_config = settings.agents;
        self.set_saved_machines(settings.machines);
        if let Some(notifier) = &mut self.notices.notifier {
            notifier.set_settings(settings.notifications);
        }
        self.settings.sounds = settings.sounds;
        self.view.skills = settings.skills.clone();
        self.settings.skills = settings.skills;
        crate::feature::agents::set_effort_defaults(settings.effort);
        if settings.notifications.enabled != self.settings.notify {
            self.settings.notify = settings.notifications.enabled;
            // The bus source lets go once the notifier is gone.
            match self.settings.notify {
                true => self.connect_notifier(),
                false => self.notices.notifier = None,
            }
        }
        self.set_service_settings(settings.services);
        // Terminals read it when they start: only new ones change.
        self.settings.live_config_reload = settings.terminal.live_config_reload;
        self.settings.fixes = settings.fixes;
        self.view.fixes = settings.fixes;
        self.settings.chat = settings.chat;
        self.arrange();
        settings.problems
    }

    /// Say what is wrong with the config file, `problems`, in an error
    /// toast with a button opening it; once `reloaded`, that it was read
    /// again, either way.
    pub fn settings_problems(&mut self, problems: &[String], reloaded: bool) {
        let read = if reloaded {
            "Settings reloaded"
        } else {
            "Settings"
        };
        let text = match problems {
            [] if reloaded => return self.show_success(read.into()),
            [] => return,
            [one] => format!("{read}: {one}"),
            [first, rest @ ..] => {
                format!("{read}: {first} \u{b7} {} more in the log", rest.len())
            }
        };
        let open = ("Open settings".to_owned(), MenuAction::OpenSettings);
        self.toast_with(text, Level::Error, Some(open));
    }

    /// Draw at `zoom` percent from now on; `arrange` tells the panes.
    fn set_zoom(&mut self, zoom: u16) {
        if zoom != self.settings.zoom {
            self.settings.zoom = zoom;
            self.rescale();
        }
    }

    /// Set the chrome's text at `px`: the sidebar keeps its width in
    /// characters, growing or shrinking with it.
    fn set_text_size(&mut self, px: u16) {
        let chars = crate::chrome::from_text(self.sidebar_width);
        crate::chrome::set_text_size(f32::from(px));
        let max = crate::chrome::at_text(crate::chrome::SIDEBAR_MAX_WIDTH)
            .min(self.output_size().w - crate::MIN_PANE);
        let min = crate::chrome::at_text(crate::chrome::SIDEBAR_MIN_WIDTH);
        self.sidebar_width = crate::chrome::at_text(chars).min(max).max(min);
    }

    /// Draw everything a step bigger or smaller, or at the monitor's own
    /// size, kept as `[ui] zoom` in the config file.
    pub fn step_zoom(&mut self, step: ZoomStep) {
        let zoom = match step {
            ZoomStep::In => self.settings.zoom + ZOOM_STEP,
            ZoomStep::Out => self.settings.zoom.saturating_sub(ZOOM_STEP),
            ZoomStep::Reset => 100,
        }
        .clamp(ZOOM_MIN, ZOOM_MAX);
        if let Err(err) = write_zoom(zoom) {
            let text = format!("Couldn't change the zoom in Settings: {err}");
            let open = ("Open settings".to_owned(), MenuAction::OpenSettings);
            return self.toast_with(text, Level::Error, Some(open));
        }
        // Read again whole, as `toggle_terminal_reload` does.
        let _ = self.apply_settings();
        let text = format!(
            "Drawn at {}% \u{b7} [ui] zoom in Settings",
            self.settings.zoom
        );
        self.show_success(text);
    }

    /// Set gerdr's own text a px bigger or smaller, or back to the default,
    /// kept as `[ui] text_size` in the config file. The panes keep theirs.
    pub fn step_text_size(&mut self, step: ZoomStep) {
        let now = crate::chrome::text_size() as u16;
        let px = match step {
            ZoomStep::In => now + 1,
            ZoomStep::Out => now.saturating_sub(1),
            ZoomStep::Reset => DEFAULT_TEXT as u16,
        }
        .clamp(TEXT_MIN as u16, TEXT_MAX as u16);
        if let Err(err) = write_text_size(px) {
            let text = format!("Couldn't change the text size in Settings: {err}");
            let open = ("Open settings".to_owned(), MenuAction::OpenSettings);
            return self.toast_with(text, Level::Error, Some(open));
        }
        let _ = self.apply_settings();
        let px = crate::chrome::text_size();
        self.show_success(format!("Text at {px} px \u{b7} [ui] text_size in Settings"));
    }
}

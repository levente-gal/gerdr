//! What a gerdr with a window adds to `shared`.

use super::*;

impl crate::Gerdr {
    /// Write project `id`'s shared file in its home folder (see `home`);
    /// once there is one, open it in Zed (ADR 0008). What differs from it
    /// is listed apart (`open_shared_review`).
    pub fn share_project(&mut self, id: &str) {
        use calloop::channel;
        if self.project.as_deref() == Some(id) && self.record_tabs() {
            self.projects.save();
        }
        let Some(project) = self.projects.project(id).cloned() else {
            return tracing::warn!("no project {id} to share");
        };
        let home = super::super::home::of(&project);
        let path = home.as_ref().map(|home| home.join(FILE));
        let file = (path.as_ref()).map(|p| crate::sys::paths::tilde(p, crate::home_dir().as_deref()));
        let there = path.as_ref().is_some_and(|p| p.is_file());
        let plan = super::super::press::share(&project.name, file.as_deref().map(|f| (f, there)));
        if let super::super::press::Press::Refused(why) = plan {
            self.show_warning(why);
            // One there opens, to change it.
            if let Some(path) = path.filter(|_| there) {
                self.open_in_zed(&path, crate::panes::launch::Place::Tab, "the shared file");
            }
            return;
        }
        let Some(home) = home else {
            return;
        };
        let agents = self.settings.agent_config.clone();
        let (tx, rx) = channel::channel::<Result<Written, String>>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(done) = event {
                state.shared_written(done);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!("sharing project {id}: {err}");
            return self.show_error(format!("Couldn't write {}'s shared file", project.name));
        }
        std::thread::spawn(move || {
            // The loop is gone only as gerdr quits.
            let _ = tx.send(write_export(&project, &home, &agents));
        });
    }

    /// A shared file was written, or why not.
    fn shared_written(&mut self, done: Result<Written, String>) {
        match done {
            Ok(Written { path, left_out }) => {
                let file = crate::sys::paths::tilde(&path, crate::home_dir().as_deref());
                let text = super::super::press::wrote(&file, left_out);
                tracing::info!("{text}");
                // Workspaces outside the home are sides now.
                self.forget_sides_home();
                self.prune();
                self.toast_with(
                    text,
                    crate::ui::toast::Level::Success,
                    Some((
                        "Open".into(),
                        crate::ui::menu::MenuAction::OpenSharedFile(path),
                    )),
                );
            }
            Err(err) => {
                tracing::warn!("{err}");
                self.show_error(err);
            }
        }
    }
}

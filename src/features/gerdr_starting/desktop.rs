//! What a gerdr with a window adds to `gerdr_starting`.

use super::*;
use crate::ui::toast::Level;

impl Gerdr {
    /// The workspace of feature `slug` being made, if it is open.
    pub(crate) fn starting_workspace(&self, slug: &str) -> Option<usize> {
        (self.workspaces.iter()).position(|ws| ws.starting.as_deref() == Some(slug))
    }

    /// Feature `slug`'s start began (`Effect::OpenStarting`): it goes back
    /// to the workspace shown now when it ends, and its own opens.
    pub(crate) fn open_starting(&mut self, project: &str, slug: &str, title: &str, focus: bool) {
        let back = (self.workspaces.get(self.active_workspace)).map(|ws| ws.record.clone());
        if let Some(back) = back {
            self.desktop.starting_back.insert(slug.to_owned(), back);
        }
        self.open_starting_workspace(project, slug, title, focus);
    }

    /// Open feature `slug`'s workspace, being made, on its Starting page: in
    /// the shown project only, as workspaces are its.
    fn open_starting_workspace(&mut self, project: &str, slug: &str, title: &str, focus: bool) {
        if self.project.as_deref() != Some(project) {
            return;
        }
        // Opened already, as the daemon's view came first: shown if asked.
        if let Some(w) = self.starting_workspace(slug) {
            if focus {
                self.switch_workspace(w);
                self.switch_tab(0);
                self.sync_feature_panel();
            }
            return;
        }
        // Its folder isn't there yet: where it is made, in the first
        // workspace's folder, till it is.
        let home = (self.projects.project(project))
            .and_then(|p| p.workspaces.first())
            .map(|w| w.dir.clone());
        let Some(home) = home else {
            return;
        };
        let dir = home.join(layout::FEATURES_DIR).join(slug);
        let mut ws = crate::Workspace::new(dir, crate::WorkspaceKind::Terminal);
        ws.name = title.to_owned();
        ws.starting = Some(slug.to_owned());
        // No record is kept of it till its folder is there; an id of its own
        // still, as closing marks its record, and one shared would mark the
        // next start's closing too.
        let n = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
            .map_or(0, |d| d.as_nanos());
        ws.record = format!("starting:{slug}:{n}");
        self.workspaces.push(ws);
        self.pin_feature_tabs();
        if focus {
            self.switch_workspace(self.workspaces.len() - 1);
            self.switch_tab(0);
        }
        self.sync_feature_panel();
    }

    /// The starts the flow daemon sent: one of the shown project begun
    /// elsewhere (another desktop, the phone, a web client) gets its
    /// workspace here too, behind what shows.
    pub(crate) fn starts_came(&mut self) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let new: Vec<(String, String)> = (self.view.mirror.starting.iter())
            .filter(|((p, s), _)| *p == project && self.starting_workspace(s).is_none())
            .filter(|((p, s), _)| self.feature(p, s).is_none())
            .map(|((_, s), start)| (s.clone(), start.title.clone()))
            .collect();
        for (slug, title) in new {
            self.open_starting_workspace(&project, &slug, &title, false);
        }
        self.starts_cut_off(&project);
        // Made as its daemon was killed: no one said so.
        let made: Vec<String> = (self.workspaces.iter())
            .filter_map(|ws| ws.starting.clone())
            .filter(|s| self.view.starting(&project, s).is_none())
            .collect();
        for slug in made {
            self.starting_made(&project, &slug);
        }
    }

    /// Tell the user of each start of `project` found cut off, once: its
    /// page waits on them.
    fn starts_cut_off(&mut self, project: &str) {
        let cut: BTreeSet<(String, String)> = (self.view.mirror.starting.iter())
            .filter(|(_, s)| s.cut)
            .map(|(key, _)| key.clone())
            .collect();
        (self.desktop.cut_told).retain(|key| cut.contains(key));
        for (p, slug) in cut.into_iter().filter(|(p, _)| p == project) {
            let told = !(self.desktop.cut_told).insert((p.clone(), slug.clone()));
            if told || self.starting_shown(&slug) {
                continue;
            }
            let title = (self.view.starting(&p, &slug)).map_or(String::new(), |s| s.title.clone());
            let text = format!("Making \u{201c}{title}\u{201d} was cut off");
            let go = MenuAction::OpenStarting(p, slug);
            self.toast_with(text, Level::Warning, Some(("Show".into(), go)));
        }
    }

    /// Feature `old`'s start, begun before its slug was known (an issue's,
    /// before its dialog), goes on as feature `new` (`Effect::StartingRekeyed`).
    pub(crate) fn rekey_starting(&mut self, old: &str, new: &str, title: &str) {
        if let Some(back) = self.desktop.starting_back.remove(old) {
            self.desktop.starting_back.insert(new.to_owned(), back);
        }
        if let Some(w) = self.starting_workspace(old) {
            let ws = &mut self.workspaces[w];
            ws.starting = Some(new.to_owned());
            ws.name = title.to_owned();
            if let Some(dir) = ws.dir.parent().map(|p| p.join(new)) {
                ws.dir = dir;
            }
        }
        self.sync_feature_panel();
    }

    /// Show feature `slug`'s Starting page, or the feature once made.
    pub(crate) fn show_starting(&mut self, project: &str, slug: &str) {
        if self.feature(project, slug).is_some() {
            return self.open_feature(project, slug);
        }
        let Some(w) = self
            .starting_workspace(slug)
            .filter(|_| self.view.starting(project, slug).is_some())
        else {
            return self.show_warning("That feature is gone".into());
        };
        self.switch_workspace(w);
        self.switch_tab(0);
        self.sync_feature_panel();
    }

    /// Whether feature `slug`'s Starting page shows now.
    fn starting_shown(&self, slug: &str) -> bool {
        self.starting_workspace(slug).is_some_and(|w| {
            w == self.active_workspace && self.tab().is_some_and(crate::Tab::is_feature)
        })
    }

    /// Feature `slug` of `project` is made: its Starting workspace becomes
    /// its own, on its folder, and its page the feature's where it showed.
    /// Whether it showed: gerdr never takes the user back to it.
    pub(crate) fn starting_made(&mut self, project: &str, slug: &str) -> bool {
        let Some(w) = self.starting_workspace(slug) else {
            return false;
        };
        let shown = self.starting_shown(slug);
        let Some(f) = self.feature(project, slug) else {
            return false;
        };
        let (dir, title) = (f.dir.clone(), f.title.clone());
        let dir = crate::sys::fs::canonical(&dir).unwrap_or(dir);
        let kind = crate::WorkspaceKind::Terminal;
        let record = self.remember_workspace(&title, kind, &dir, None);
        let ws = &mut self.workspaces[w];
        ws.dir = dir;
        ws.name = title;
        ws.starting = None;
        ws.record = record;
        self.link_feature_docs();
        if shown {
            self.open_feature(project, slug);
        } else {
            self.sync_feature_panel();
        }
        shown
    }

    /// Feature `slug` was made and kept (`Effect::StartingMade`): its
    /// Starting page turns into its own where it shows, else a toast's Go
    /// takes the user there.
    pub(crate) fn feature_started(&mut self, project: &str, slug: &str, text: String) {
        if self.starting_made(project, slug) {
            self.show_success(text);
        } else {
            let go = MenuAction::OpenFeature(project.to_owned(), slug.to_owned());
            self.toast_with(text, Level::Success, Some(("Go".into(), go)));
        }
    }

    /// Feature `slug`'s start ended (`Effect::EndStarting`): its workspace
    /// goes, and the user is back on `back`'s if they were on its page.
    pub(crate) fn starting_ended(&mut self, slug: &str) {
        let back = self.desktop.starting_back.remove(slug);
        let back = back.as_deref();
        let shown = self.starting_shown(slug);
        if let Some(w) = self.starting_workspace(slug) {
            self.close_workspace_now(w);
        }
        let back = back.and_then(|r| self.workspaces.iter().position(|ws| ws.record == r));
        if shown && let Some(w) = back {
            self.switch_workspace(w);
        }
    }

    /// Making feature `slug` failed (`Effect::StartFailed`): behind, the
    /// user hears of it.
    pub(crate) fn start_failed(&mut self, project: &str, slug: &str) {
        if self.starting_shown(slug) {
            return;
        }
        let title = self.view.starting(project, slug).map(|s| s.title.clone());
        let text = format!(
            "Couldn't create \u{201c}{}\u{201d}",
            title.unwrap_or_default()
        );
        let go = MenuAction::OpenStarting(project.to_owned(), slug.to_owned());
        self.toast_with(text, Level::Error, Some(("Show".into(), go)));
    }

    /// Do `act` on feature `slug`'s start: Stop and Discard ask first.
    pub(crate) fn starting_act(&mut self, project: &str, slug: &str, act: Act) {
        let Some(s) = self.view.starting(project, slug) else {
            return;
        };
        let then = crate::ui::confirm::Then::EndStarting {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        match s.asks(act) {
            None => self.flow_act::<()>(project, slug, crate::flow::Act::Starting { act }),
            Some((title, body, go)) => self.ask(title, body, go, then),
        }
    }

    /// What the feature tab shows for feature `slug` being made.
    pub(crate) fn starting_view(
        &self,
        project: &str,
        slug: &str,
    ) -> Option<chrome::FeatureTabView> {
        Some(self.view.starting(project, slug)?.view(Instant::now()))
    }

    /// The Starting page shown, if the feature tab shows one: its project
    /// and slug.
    fn starting_on_tab(&self) -> Option<(String, String)> {
        let panel = self.ui.overlays.feature_tab.panel.as_ref()?;
        self.view.starting(&panel.project, &panel.slug)?;
        Some((panel.project.clone(), panel.slug.clone()))
    }

    /// A key on a Starting page: Enter retries, Ctrl+Shift+Q stops or
    /// discards. Whether it was the page's; Esc does nothing there.
    pub(crate) fn starting_key(
        &mut self,
        mods: &crate::keys::ModifiersState,
        sym: xkeysym::Keysym,
    ) -> Option<Option<(String, String, Act)>> {
        use xkeysym::Keysym;
        let (project, slug) = self.starting_on_tab()?;
        let s = self.view.starting(&project, &slug)?;
        let plain = !mods.ctrl && !mods.alt && !mods.shift && !mods.logo;
        let stop = mods.ctrl && mods.shift && !mods.alt && matches!(sym, Keysym::q | Keysym::Q);
        let act = match sym {
            Keysym::Return | Keysym::KP_Enter if plain => s.act_of(true),
            _ if stop => s.act_of(false),
            _ => None,
        };
        Some(act.map(|a| (project, slug, a)))
    }

    /// A press on a Starting page's button. Whether it was on one.
    pub(crate) fn starting_press(&mut self, pos: Point<f64, Logical>) -> bool {
        let Some((project, slug)) = self.starting_on_tab() else {
            return false;
        };
        let hit = self.feature_tab_drawn().and_then(|(view, layout)| {
            let (pos, view) = (pos.to_i32_round(), &view);
            layout.hit(view, pos)
        });
        if let Some(chrome::FeatureTabHit::PageButton(i)) = hit
            && let Some(act) = self
                .view
                .starting(&project, &slug)
                .and_then(|s| s.acts().get(i).copied())
        {
            self.starting_act(&project, &slug, act);
        }
        true
    }
}

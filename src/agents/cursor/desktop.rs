//! What a gerdr with a window adds to `cursor`.

use super::*;

impl crate::Gerdr {
    /// Stop hearing Cursor's hooks: gerdr quits.
    pub fn close_cursor_socket(&mut self) {
        self.cursor.close_socket();
    }

    /// Follow what gerdr's Cursor's chats do: read its database off the
    /// event loop, hear its hooks, and look again every `DB_INTERVAL`, for
    /// a hook's word gets old.
    pub fn watch_cursor_agents(&mut self) {
        use calloop::{
            channel,
            timer::{TimeoutAction, Timer},
        };
        let Some(db) = crate::panes::launch::cursor_profile()
            .map(|profile| profile.join("User/globalStorage/state.vscdb"))
        else {
            return;
        };
        let (tx, rx) = channel::channel();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(rows) = event {
                state.cursor.reads.set_rows(rows);
                if state
                    .projects
                    .cursor_history
                    .update(&state.cursor.reads.rows)
                {
                    state.cursor_history_changed();
                }
                state.cursor_changed();
            }
        });
        if let Err(err) = inserted {
            return tracing::warn!("cursor's agents: {err}");
        }
        let keep = self.projects.cursor_history.ids();
        self.cursor.poke = Some(watch_db(db, keep, move |rows| tx.send(rows).is_ok()));
        match hook_socket(&self.socket_name) {
            Some(path) => {
                if self.listen_cursor_hooks(&path).is_some() {
                    self.cursor.socket = Some(path);
                }
            }
            None => tracing::warn!("cursor's hooks: no {}", crate::sys::dirs::RUNTIME_VAR),
        }
        let timer = Timer::from_duration(DB_INTERVAL);
        let tick = |_, _: &mut (), state: &mut crate::Gerdr| {
            if state.cursor.reads.ageing() {
                state.cursor_changed();
            }
            TimeoutAction::ToDuration(DB_INTERVAL)
        };
        if let Err(err) = self.loop_handle.insert_source(timer, tick) {
            tracing::warn!("cursor's agents: {err}");
        }
    }

    /// Hear Cursor's hooks at `path` (see `hook_socket`): gerdr's own, or
    /// a server's of apps kept running (see `keep`). `None` if it can't.
    pub fn listen_cursor_hooks(&mut self, path: &Path) -> Option<calloop::RegistrationToken> {
        use calloop::{Interest, Mode, PostAction, generic::Generic};
        let socket = bind_hook_socket(path)
            .inspect_err(|err| tracing::warn!("cursor's hooks, {}: {err}", path.display()))
            .ok()?;
        let source = Generic::new(socket, Interest::READ, Mode::Level);
        self.loop_handle
            .insert_source(source, |_, socket, state| {
                for event in take_events(socket) {
                    state.cursor.reads.hear(event);
                }
                state.cursor_changed();
                state.cursor.read_db(&state.projects);
                Ok(PostAction::Continue)
            })
            .inspect_err(|err| tracing::warn!("cursor's hooks: {err}"))
            .ok()
    }

    /// Take in what Cursor's chats do now, and notify of what is news.
    fn cursor_changed(&mut self) {
        let all = self.cursor.reads.all(now_ms());
        let history = &mut self.projects.cursor_history;
        if history.settle(&all, &self.cursor.reads.hooks) {
            self.projects.save();
        }
        let (idle, live): (Vec<CursorChat>, Vec<CursorChat>) = all
            .into_iter()
            .partition(|chat| chat.status == AgentStatus::Idle);
        let (history, hooks) = (&self.projects.cursor_history, &self.cursor.reads.hooks);
        self.cursor.chats = live
            .into_iter()
            .filter(|chat| !history.hides(chat, hooks.get(&chat.row.id)))
            .collect();
        // A chat only hooks know of goes once idle: there is nothing to
        // show it by.
        self.cursor.idle = idle
            .into_iter()
            .filter(|chat| self.cursor.reads.rows.contains_key(&chat.row.id))
            .collect();
        self.notify_agents();
    }

    /// Save what changed in the history and read the chats it keeps.
    fn cursor_history_changed(&mut self) {
        self.projects.save();
        self.cursor.read_db(&self.projects);
    }

    /// Delete Cursor chat `id` from gerdr: its card goes, until the chat
    /// changes again. One that runs goes now, and is deleted as its run
    /// leaves it.
    pub fn delete_cursor_chat(&mut self, id: &str) {
        let Some(chat) = self
            .cursor
            .idle
            .iter()
            .chain(&self.cursor.chats)
            .find(|chat| chat.row.id == id && self.cursor.reads.rows.contains_key(id))
        else {
            return;
        };
        let history = &mut self.projects.cursor_history;
        match chat.status {
            AgentStatus::Working | AgentStatus::Blocked => history.close(&chat.row),
            _ => history.delete(&chat.row),
        }
        self.cursor_history_changed();
        self.cursor_changed();
    }

    /// The workspace of the shown project Cursor chat `chat` goes under
    /// (see `place`).
    pub fn cursor_chat_place(&self, chat: &CursorChat) -> Option<usize> {
        let spots: Vec<Spot> = self
            .workspaces
            .iter()
            .map(|ws| Spot {
                dir: &ws.dir,
                worktrees: self.git.status.get(&ws.dir).map_or_else(Vec::new, |git| {
                    git.worktrees.iter().map(|w| w.path.as_path()).collect()
                }),
                fallback: ws.kind == crate::WorkspaceKind::Cursor,
            })
            .collect();
        let records = self
            .project
            .as_deref()
            .and_then(|id| self.projects.project(id));
        let mut dirs: Vec<&Path> = records
            .into_iter()
            .flat_map(|p| p.workspaces.iter().map(|r| r.dir.as_path()))
            .collect();
        dirs.extend(self.workspaces.iter().map(|ws| ws.dir.as_path()));
        place(&chat.row.paths, &spots, &dirs, crate::home_dir().as_deref())
    }

    /// The idle Cursor chats under workspace `w` as history (see
    /// `History::pick`): those shown, and the kept ones that don't fit.
    pub fn cursor_history(&self, w: usize) -> (Vec<&CursorChat>, Vec<&CursorChat>) {
        let idle: Vec<&CursorChat> = self
            .cursor
            .idle
            .iter()
            .filter(|chat| self.cursor_chat_place(chat) == Some(w))
            .collect();
        self.projects.cursor_history.pick(&idle)
    }

    /// The cards of the Cursor chats under workspace `w`: those doing
    /// something, then its history; those in the database can be deleted.
    pub fn cursor_cards(&self, w: usize) -> Vec<crate::chrome::AgentView> {
        let live = self
            .cursor
            .chats
            .iter()
            .filter(|chat| self.cursor_chat_place(chat) == Some(w))
            .map(|chat| {
                let mut card = crate::chrome::AgentView::cursor(chat);
                card.closable = self.cursor.reads.rows.contains_key(&chat.row.id);
                card
            });
        let history = self.cursor_history(w).0.into_iter().map(|chat| {
            let mut card = crate::chrome::AgentView::cursor(chat);
            card.closable = true;
            card
        });
        live.chain(history).collect()
    }

    /// Cursor's chats as notifications see them: seen while gerdr's
    /// window has the keyboard and shows the project's Cursor.
    pub fn cursor_watched(&self) -> Vec<crate::agents::Watched> {
        let shown = self
            .workspaces
            .iter()
            .enumerate()
            .find_map(|(w, ws)| {
                ws.tabs
                    .iter()
                    .position(|t| t.panes.iter().any(|p| is_cursor(p.app_command.as_deref())))
                    .map(|t| (w, t))
            })
            .is_some_and(|(w, t)| self.is_visible(w, t));
        self.cursor
            .chats
            .iter()
            .filter_map(|chat| {
                let w = self.cursor_chat_place(chat)?;
                let card = crate::chrome::AgentView::cursor(chat);
                let mut body = vec![self.workspaces[w].name.as_str()];
                body.extend(card.title());
                Some(crate::agents::Watched {
                    key: card.key.clone(),
                    status: chat.status,
                    label: card.label(),
                    body: body.join(" · "),
                    seen: self.notices.host_focused && shown,
                    finished: None,
                })
            })
            .collect()
    }
}

impl crate::state::CursorWatch {
    /// Ask for Cursor's database to be read now.
    pub(crate) fn read_db(&self, projects: &crate::projects::Store) {
        if let Some(poke) = &self.poke {
            let _ = poke.send(projects.cursor_history.ids());
        }
    }

    /// Stop hearing Cursor's hooks: gerdr quits.
    pub fn close_socket(&mut self) {
        if let Some(path) = self.socket.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

//! What a gerdr with a window adds to `view`.

use super::super::{
    drive::Driver,
    model_menu,
    rows::unread,
    screen::{self, Effect, Screen},
    tail::Tail,
};
use super::*;
use crate::{
    Gerdr, Pane,
    agents::integrations::PickedFor,
    ai_work::locate::Homes,
    chrome::FieldSpot,
    geometry::{Logical, Point},
    ui::pointer::{Grab, Owner},
};
use crate::{Workspace, chrome::ChatLayout};
use calloop::channel;
use smithay::desktop::Window;

impl Gerdr {
    /// herdr's agent in pane `pane_id`, if it found one there.
    pub(crate) fn chat_agent(&self, pane_id: &str) -> Option<&AgentInfo> {
        self.session.agents.iter().find(|a| a.pane_id == pane_id)
    }

    /// Whether `pane` shows its chat in its place: it was asked to, and herdr
    /// still finds its agent. One that quit leaves its shell: the screen.
    pub(crate) fn chat_shown(&self, pane: &Pane) -> bool {
        pane.chat.as_ref().is_some_and(|c| c.shown)
            && (pane.herdr.as_ref()).is_some_and(|h| self.chat_agent(&h.pane_id).is_some())
    }

    /// Whether `window`'s pane shows its chat in its place.
    pub(crate) fn window_shows_chat(&self, window: &Window) -> bool {
        (self.workspaces.iter().flat_map(|ws| &ws.tabs))
            .flat_map(|tab| &tab.panes)
            .find(|p| &p.window == window)
            .is_some_and(|p| self.chat_shown(p))
    }

    /// Show the focused agent pane as a chat, or its screen again.
    pub(crate) fn toggle_chat(&mut self) {
        match self.tab().and_then(|tab| tab.focused_id()) {
            Some(id) => self.toggle_pane_chat(id),
            None => self.show_notice("No agent runs in this pane".into()),
        }
    }

    /// Show pane `id` of the active tab as its agent's chat, or its screen
    /// again (the prefix key, its bar's button, its bar's menu). Hiding the
    /// chat never stops the agent. A pane herdr finds no agent in has no
    /// chat: nothing changes.
    pub(crate) fn toggle_pane_chat(&mut self, id: u32) {
        let pane_id = (self.tab())
            .and_then(|tab| tab.herdr_pane(id))
            .map(|p| p.pane_id.clone());
        if !pane_id.is_some_and(|p| self.chat_agent(&p).is_some()) {
            return self.show_notice("No agent runs in this pane".into());
        }
        let (w, t) = match self.workspace() {
            Some(ws) => (self.active_workspace, ws.active_tab),
            None => return,
        };
        let Some(pane) = (self.workspaces[w].tabs[t].panes.iter_mut()).find(|p| p.id == id) else {
            return;
        };
        flip(&mut pane.chat);
        // Its window off screen or back, the chat followed or not.
        self.arrange();
        // The keys go to the chat, or to the window again.
        self.focus_pane(|_| Some(id));
    }

    /// The chats shown and followed brought in line with what shows and with
    /// herdr's agents, after a round of them: a chat whose agent came or
    /// went shows or hides.
    pub(crate) fn chats_refresh(&mut self) {
        // herdr and the hooks may name a side question's own conversation
        // the pane's (see `with_live_session`).
        for agent in &mut self.session.agents {
            if let Some(sides) = self.chats.sides.get_mut(&agent.pane_id) {
                btw::note_own(sides, agent.agent_session.as_ref());
                btw::note_own(sides, self.chats.live.sessions.get(&agent.pane_id));
                btw::main_of(sides, &mut agent.agent_session);
            }
        }
        self.chats_held_step();
        self.chats_held_sync();
        let shown: HashSet<String> = (self.workspaces.iter().flat_map(|ws| &ws.tabs))
            .flat_map(|tab| &tab.panes)
            .filter(|p| self.chat_shown(p))
            .filter_map(|p| Some(p.herdr.as_ref()?.pane_id.clone()))
            .collect();
        if shown == self.chat_jobs.shown {
            return self.chats_sync();
        }
        // `arrange` syncs them.
        self.arrange();
        // The keys go to the chat that came, or to the window again.
        if let Some(window) = self.tab().and_then(|tab| tab.focused.clone()) {
            self.focus(Some(window));
        }
    }

    /// Follow the chats shown in sight, and only those (checklist C6: a
    /// closed pane's, a hidden one's, one in a tab out of sight stop), and
    /// read the screens of those whose agent waits on the user.
    pub(crate) fn chats_sync(&mut self) {
        let mut shown = HashSet::new();
        let mut wanted = Vec::new();
        for (w, ws) in self.workspaces.iter().enumerate() {
            for (t, tab) in ws.tabs.iter().enumerate() {
                for pane in tab.panes.iter().filter(|p| self.chat_shown(p)) {
                    let Some(agent) =
                        (pane.herdr.as_ref()).and_then(|h| self.chat_agent(&h.pane_id))
                    else {
                        continue;
                    };
                    shown.insert(agent.pane_id.clone());
                    if self.is_visible(w, t) {
                        wanted.push(self.with_live_session(agent));
                    }
                }
            }
        }
        if !shown.is_empty() {
            self.install_live_hooks();
        }
        self.chat_jobs.shown = shown;
        let (follow, stop) = follow_plan(&self.chat_jobs.followed, &wanted);
        let follow: Vec<AgentInfo> = follow.into_iter().cloned().collect();
        if !(follow.is_empty() && stop.is_empty())
            && self.start_chat_tail()
            && let Some(tail) = self.chat_jobs.tail.as_ref()
        {
            for pane_id in stop {
                tail.stop(&pane_id);
                self.chat_jobs.followed.remove(&pane_id);
            }
            for agent in follow {
                (self.chat_jobs.followed)
                    .insert(agent.pane_id.clone(), agent.agent_session.clone());
                tail.follow(agent);
            }
        }
        // When each agent's turn began, as this round of herdr's sees it.
        let now = crate::ai_work::now_ms();
        let agents = &self.session.agents;
        let turns = &mut self.chats.turns;
        turns.retain(|id, _| agents.iter().any(|a| a.pane_id == *id));
        (self.chats.sides).retain(|id, _| agents.iter().any(|a| a.pane_id == *id));
        for agent in agents {
            let turn = turns.entry(agent.pane_id.clone()).or_default();
            turn.note(agent.agent_status, now);
        }
        // Side questions asked before `/clear` or `/new` go with that session.
        let agents: Vec<AgentInfo> = (self.session.agents.iter())
            .map(|a| self.with_live_session(a))
            .collect();
        let homes = Homes::here();
        let mut left = Vec::new();
        for (pane_id, sides) in &mut self.chats.sides {
            let Some(agent) = agents.iter().find(|a| a.pane_id == *pane_id) else {
                continue;
            };
            // Asked in a session with no chat, a side question's own that
            // gerdr didn't follow, it is the next one's: a `/clear` leaves one.
            if let (Some(now), Some(homes)) = (&agent.agent_session, &homes) {
                for side in sides.iter_mut().filter(|s| !s.going()) {
                    let Some(was) = side.session.clone().filter(|was| was != now) else {
                        continue;
                    };
                    let asked_in = AgentInfo {
                        agent_session: Some(was),
                        ..agent.clone()
                    };
                    if super::super::source::find(&asked_in, homes).is_err() {
                        side.session = Some(now.clone());
                    }
                }
            }
            if btw::drop_left(sides, agent.agent_session.as_ref()) {
                left.push(pane_id.clone());
            }
        }
        for pane_id in left {
            self.chat_put_sides(&pane_id);
        }
        // What is kept of chats gone with their panes.
        let kept: HashSet<String> = chats_mut(&mut self.workspaces)
            .map(|(id, _)| id.to_owned())
            .collect();
        self.chat_jobs.read_at.retain(|id, _| kept.contains(id));
        self.chats_read_rows(&wanted);
        self.live_due();
    }

    /// Start the thread following the chats, the first time one shows;
    /// whether it runs.
    fn start_chat_tail(&mut self) -> bool {
        if self.chat_jobs.tail.is_none() {
            let (tx, rx) = channel::channel::<Event>();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg(event) = event {
                    state.chat_event(event);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("agent chats: {err}");
                self.show_error("Couldn't start reading the agents' chats".into());
                return false;
            }
            let socket = (self.session.herdr.as_ref()).map(|h| h.socket().to_path_buf());
            self.chat_jobs.tail = Some(Tail::spawn(tx, socket));
        }
        true
    }

    /// What the tail read of a pane's chat, or why it couldn't.
    fn chat_event(&mut self, event: Event) {
        // The chat says it too, in its place (checklist E7).
        if let Event::Failed { pane_id, error } = &event {
            tracing::warn!("the chat of pane {pane_id}: {error}");
        }
        let items_of = match &event {
            Event::Items { pane_id, .. } => Some(pane_id.clone()),
            _ => None,
        };
        let place = items_of.as_deref().and_then(|p| self.chat_place_of(p));
        // A pane closed meanwhile: nothing waits for it.
        take_event(chats_mut(&mut self.workspaces), event);
        if let Some(pane_id) = &items_of {
            self.chat_put_sides(pane_id);
        }
        if let (Some(pane_id), Some(place)) = (items_of, place) {
            self.chat_keep_place(&pane_id, place);
        }
    }

    /// Where pane `pane_id`'s chat stands, to stay there as earlier
    /// messages come in above.
    fn chat_place_of(&self, pane_id: &str) -> Option<Place> {
        let (_, _, view) = (self.chat_places().into_iter()).find(|(_, p, _)| p == pane_id)?;
        let first = view.items.first()?.id().to_owned();
        let (y, _) = chrome::chat_item_span(&view, 0)?;
        Some(Place {
            first,
            y,
            top: view.top,
        })
    }

    /// Earlier messages came in above pane `pane_id`'s chat, which stood
    /// at `place`: the same messages stay in view, and the same one picked.
    fn chat_keep_place(&mut self, pane_id: &str, place: Place) {
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| p == pane_id)
        else {
            return;
        };
        let Some(i) = (view.items.iter()).position(|item| item.id() == place.first) else {
            return;
        };
        let shown = rows(&view.items, &view.unfolded);
        let Some(r) = shown.iter().position(|row| row.holds(i)) else {
            return;
        };
        let Some((y, _)) = chrome::chat_item_span(&view, r).filter(|(y, _)| *y != place.y) else {
            return;
        };
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        chat.picked = chat
            .picked
            .map(|p| (p + r).min(shown.len().saturating_sub(1)));
        if !chat.stick {
            self.chat_scroll_to(pane_id, Some(place.top + f64::from(y - place.y)));
        }
    }

    /// Ask for the messages before those read of pane `pane_id`'s chat,
    /// once until they come.
    fn chat_earlier(&mut self, pane_id: &str) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        if !chat.earlier || chat.reading_earlier {
            return;
        }
        if let Some(tail) = self.chat_jobs.tail.as_ref() {
            chat.reading_earlier = true;
            tail.earlier(pane_id);
        }
    }

    /// Read the screens of the chats in `wanted` whose agent waits on the
    /// user, once a `WAITING_EVERY` at most; the others show none. Those of
    /// idle Claude Codes are read too, until their suggestion shows or
    /// `SUGGEST_READS` found none; it goes as the agent works again.
    fn chats_read_rows(&mut self, wanted: &[AgentInfo]) {
        let blocked: HashSet<&str> = (wanted.iter())
            .filter(|a| a.agent_status == AgentStatus::Blocked)
            .map(|a| a.pane_id.as_str())
            .collect();
        let idle: HashSet<&str> = (wanted.iter())
            .filter(|a| suggests(a))
            .map(|a| a.pane_id.as_str())
            .collect();
        let mut suggesting = Vec::new();
        let mut picking = HashSet::new();
        for (pane_id, chat) in chats_mut(&mut self.workspaces) {
            if chat.picker.is_some() {
                picking.insert(pane_id.to_owned());
            }
            if !blocked.contains(pane_id) {
                chat.waiting = None;
            }
            if !idle.contains(pane_id) {
                (chat.suggestion, chat.suggest_reads) = (None, 0);
            } else if chat.suggestion.is_none() && chat.suggest_reads < SUGGEST_READS {
                suggesting.push(pane_id.to_owned());
            }
        }
        // The others with modes, for the one they are in.
        let moded = (wanted.iter())
            .filter(|a| !blocked.contains(a.pane_id.as_str()))
            .filter(|a| super::super::source::kind(a).is_some_and(|k| caps(k).modes))
            .map(|a| (a.pane_id.as_str(), MODE_EVERY));
        // Those that pick their model in a menu of their own, for the model
        // they are on; often while the menu shows or was just asked for.
        let asked = |id: &str| {
            (self.chat_jobs.model_asked.get(id)).is_some_and(|at| at.elapsed() < MENU_TAKES)
        };
        let menus = (wanted.iter())
            .filter(|a| {
                super::super::source::kind(a).is_some_and(|k| caps(k).model == ModelSwitch::OwnMenu)
            })
            .map(|a| a.pane_id.as_str())
            .map(|id| match picking.contains(id) || asked(id) {
                true => (id, WAITING_EVERY),
                false => (id, MODE_EVERY),
            });
        let due: Vec<String> = (blocked.iter().map(|id| (*id, WAITING_EVERY)))
            .chain(suggesting.iter().map(|id| (id.as_str(), WAITING_EVERY)))
            .chain(moded)
            .chain(menus)
            .filter(|(id, every)| {
                (self.chat_jobs.read_at.get(*id)).is_none_or(|at| at.elapsed() >= *every)
            })
            .map(|(id, _)| id.to_owned())
            .collect();
        for pane_id in due {
            self.read_rows(pane_id, Duration::ZERO);
        }
    }

    /// Read pane `pane_id`'s screen rows on a thread of its own, `after`
    /// from now; not while they are being read already.
    fn read_rows(&mut self, pane_id: String, after: Duration) {
        if self.chat_jobs.reading.contains(&pane_id) {
            return;
        }
        let Some(socket) = (self.session.herdr.as_ref()).map(|h| h.socket().to_path_buf()) else {
            return;
        };
        let Some(tx) = self.rows_sender() else {
            return;
        };
        self.chat_jobs.reading.insert(pane_id.clone());
        self.chat_jobs
            .read_at
            .insert(pane_id.clone(), Instant::now());
        let id = pane_id.clone();
        let spawned = std::thread::Builder::new()
            .name("chat rows".into())
            .spawn(move || {
                std::thread::sleep(after);
                let screen = Screen::read(&mut Herdr::on_socket(socket), &id);
                // The loop is gone only as gerdr quits.
                let _ = tx.send((id, screen));
            });
        if let Err(err) = spawned {
            tracing::warn!("reading the screen of pane {pane_id}: {err}");
            self.chat_jobs.reading.remove(&pane_id);
        }
    }

    /// Where the reads of screen rows come back; set up the first time.
    fn rows_sender(&mut self) -> Option<channel::Sender<(String, Result<Screen, String>)>> {
        if self.chat_jobs.rows_tx.is_none() {
            let (tx, rx) = channel::channel();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg((pane_id, rows)) = event {
                    state.take_rows(pane_id, rows);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("agent chats' screens: {err}");
                return None;
            }
            self.chat_jobs.rows_tx = Some(tx);
        }
        self.chat_jobs.rows_tx.clone()
    }

    /// Pane `pane_id`'s screen rows as read, for its waiting panel, for
    /// the suggestion of its idle agent, and for its agent's mode while it
    /// doesn't wait (a menu then covers it).
    fn take_rows(&mut self, pane_id: String, rows: Result<Screen, String>) {
        self.chat_jobs.reading.remove(&pane_id);
        let Some(agent) = self.chat_agent(&pane_id) else {
            return;
        };
        let (status, kind) = (Some(agent.agent_status), super::super::source::kind(agent));
        let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) else {
            return;
        };
        for effect in screen::apply(chat, kind, status, rows) {
            match effect {
                Effect::Waits => {
                    self.mark_agent_statuses();
                    self.notify_agents();
                }
                Effect::WaitsNoMore => {
                    let agents = self.session.agents.iter_mut();
                    if let Some(agent) = agents.into_iter().find(|a| a.pane_id == pane_id)
                        && agent.agent_status == AgentStatus::Blocked
                    {
                        agent.agent_status = AgentStatus::Idle;
                    }
                }
                Effect::MenuShown => _ = self.chat_jobs.model_asked.remove(&pane_id),
                Effect::AutoUnknown => self.show_warning(
                    "Couldn't read whether the agent auto-approves; its screen says why".into(),
                ),
                // A toast a second would drown the rest.
                Effect::Unread { err, quiet: true } => {
                    tracing::debug!("the screen of pane {pane_id}: {err}")
                }
                Effect::Unread { err, quiet: false } => {
                    tracing::warn!("the screen of pane {pane_id}: {err}")
                }
            }
        }
    }

    /// The focused pane of the active tab while it shows its chat in sight.
    fn focused_chat(&self) -> Option<&Pane> {
        let tab = self.tab()?;
        if tab.review().is_some_and(|review| review.page.is_none()) {
            return None;
        }
        let id = tab.focused_id()?;
        (tab.panes.iter()).find(|p| p.id == id && self.chat_shown(p))
    }

    /// Whether the keys go to the focused pane's chat: it shows one, and
    /// nothing over it takes them. The prefix works as everywhere.
    pub(crate) fn chat_has_keys(&self) -> bool {
        self.key_overlay() == Some(crate::overlay::Overlay::Chat)
    }

    /// The herdr pane of the focused chat, and the chat.
    fn focused_chat_mut(&mut self) -> Option<(String, &mut PaneChat)> {
        let pane_id = self.focused_chat()?.herdr.as_ref()?.pane_id.clone();
        let chat = chat_mut(&mut self.workspaces, &pane_id)?;
        Some((pane_id, chat))
    }

    /// The field of the focused chat with the keys: its reply box, or its
    /// questions' card's Other.
    pub(crate) fn chat_field_mut(&mut self) -> Option<&mut TextField> {
        let pane_id = self.focused_chat()?.herdr.as_ref()?.pane_id.clone();
        let chat = chat_mut(&mut self.workspaces, &pane_id)?;
        if chat.focus == ChatFocus::Composer {
            return Some(&mut chat.draft);
        }
        let ask = self.chats.live.asks.shown(&pane_id)?;
        (chat.card.ask == ask.ask && chat.card.on_other(&ask.questions))
            .then(|| chat.card.field())
            .flatten()
    }

    /// Where the focused chat's field with the keys is (`chat_field_mut`).
    pub(crate) fn chat_field_spot(&self) -> Option<FieldSpot> {
        let (_, _, view) = self.chat_places().into_iter().find(|(_, _, v)| v.focused)?;
        self.chat_drawn(view.rect)?.field_spot(&view, self.scale())
    }

    /// A key for the focused chat (see `chat_key`). Lays a chat out for
    /// a page key's scroll bounds.
    pub(crate) fn chat_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) {
        let Some((pane_id, _)) = self.focused_chat_mut() else {
            return;
        };
        if self.chat_pick_key(&pane_id, mods, sym) {
            return;
        }
        let ask = self.chats.live.asks.shown(&pane_id).cloned();
        let Some((pane_id, chat)) = self.focused_chat_mut() else {
            return;
        };
        let picked = chat.picked;
        match chat_key(chat, ask.as_ref(), mods, sym, typed) {
            None => self.chat_show_picked(&pane_id, picked),
            Some(act) => self.chat_do(&pane_id, act),
        }
        self.chat_slash_sync(&pane_id);
    }

    /// Do what pane `pane_id`'s chat asks of gerdr (`ChatDo`), after a key
    /// or a press. Lays the chat out for a page's scroll bounds.
    fn chat_do(&mut self, pane_id: &str, act: ChatDo) {
        match act {
            ChatDo::Send => self.chat_send_as(pane_id, false),
            ChatDo::SendOther => self.chat_send_as(pane_id, true),
            ChatDo::SendMenu => self.chat_open_send_list(pane_id),
            ChatDo::TakeBack => {
                if self.held_take_back(pane_id, false).is_some() {
                    self.show_success("Took the reply back; nothing was sent".into());
                }
            }
            ChatDo::Answer(reply) => self.chat_answer(pane_id, reply, None),
            ChatDo::Choices => self.chat_open_choice_list(pane_id),
            ChatDo::Answers(answers) => self.chat_answer(pane_id, AskReply::Allow, Some(answers)),
            ChatDo::Copy(text) => {
                let lines = text.lines().count().max(1);
                let s = if lines == 1 { "" } else { "s" };
                self.copy_text(text);
                self.show_success(format!("Copied {lines} line{s}"));
            }
            ChatDo::CopyCode(text) => {
                let note = crate::features::page_text::copied_note(&text);
                self.copy_text(text);
                self.show_success(note);
            }
            ChatDo::NextMode => self.chat_next_mode(pane_id),
            ChatDo::PickMode(want) => self.chat_pick_mode(pane_id, &want),
            ChatDo::PickModel => self.chat_open_model_picker(pane_id),
            ChatDo::PickEffort => self.chat_open_effort_picker(pane_id),
            ChatDo::Compact => self.chat_compact(pane_id),
            ChatDo::AutoApprove => self.chat_auto_approve(pane_id),
            ChatDo::Sides => self.chat_open_side_list(pane_id),
            ChatDo::ShowSide(n) => self.chat_show_side(pane_id, n),
            ChatDo::Review(item_id) => self.open_chat_plan(pane_id, &item_id),
            ChatDo::PickFiles => self.chat_pick_files(pane_id),
            ChatDo::MenuKey(key) => self.chat_menu_press(pane_id, Press::Key(key)),
            ChatDo::MenuText(text) => self.chat_menu_press(pane_id, Press::Text(&text)),
            ChatDo::Top => self.chat_scroll_to(pane_id, Some(0.0)),
            ChatDo::Bottom => self.chat_scroll_to(pane_id, None),
            ChatDo::ScrollTo(top) => self.chat_scroll_to(pane_id, Some(top)),
            ChatDo::Page(by) => {
                let page = (self.chat_places().into_iter())
                    .find(|(_, p, _)| p == pane_id)
                    .map(|(_, _, view)| chrome::chat_layout(&view));
                if let Some(layout) = page
                    && let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
                {
                    chat.page(by, chat_bounds(&layout), Instant::now());
                }
            }
            ChatDo::OpenPath(i) => self.chat_open_path(pane_id, i),
            ChatDo::OpenLink(url) => self.chat_open_link(pane_id, url),
            ChatDo::Earlier => self.chat_earlier(pane_id),
            ChatDo::WaitKey(key) => self.chat_wait_key(pane_id, key),
            ChatDo::Warn(text) => self.show_warning(text.into()),
            // The press's own, done where it knows the pane and the field
            // (`chat_press`).
            ChatDo::Field | ChatDo::ShowScreen | ChatDo::BarDrag => {}
        }
    }

    /// Open, filter or close pane `pane_id`'s `/` menu for its reply.
    fn chat_slash_sync(&mut self, pane_id: &str) {
        let agent = self.session.agents.iter().find(|a| a.pane_id == pane_id);
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        let root = agent.and_then(|a| a.cwd.as_deref());
        slash_sync(chat, root, || {
            let kind = agent.and_then(super::super::source::kind);
            let cwd = agent.and_then(|a| a.cwd.as_deref());
            match (kind, cwd) {
                (Some(kind), Some(cwd)) => commands::here(kind, cwd),
                _ => Vec::new(),
            }
        });
    }

    /// Stand pane `pane_id`'s chat at `top` pixels down, or at its bottom
    /// following new items (`None`).
    fn chat_scroll_to(&mut self, pane_id: &str, top: Option<f64>) {
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
            chat.scroll_to(top);
        }
    }

    /// Take the files listed for the `@` menus still waiting on them: a
    /// menu opened in a big folder shows them once they come.
    pub(crate) fn chats_files_poll(&mut self) {
        for (_, chat) in chats_mut(&mut self.workspaces) {
            if let Some(menu) = chat.slash.as_mut() {
                menu.take_loaded(Duration::ZERO);
            }
        }
    }

    /// Open the file picker for pane `pane_id`'s chat: the files picked
    /// are attached to its reply (`chat_attach`).
    pub(crate) fn chat_pick_files(&mut self, pane_id: &str) {
        let start = self.chat_agent(pane_id).and_then(|a| a.cwd.clone());
        self.pick_files(start, crate::PickFor::ChatFiles(pane_id.to_owned()));
    }

    /// Attach `paths` to pane `pane_id`'s reply, its chips over the reply
    /// box; the reply box gets the keys.
    pub(crate) fn chat_attach(&mut self, pane_id: &str, paths: Vec<PathBuf>) {
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
            attach(chat, paths);
            chat.focus = ChatFocus::Composer;
        }
    }

    /// Attach `paths` to the focused chat's reply: files copied in a file
    /// manager and pasted, or an image pasted.
    pub(crate) fn chat_attach_focused(&mut self, paths: Vec<PathBuf>) {
        if let Some((pane_id, _)) = self.focused_chat_mut() {
            self.chat_attach(&pane_id, paths);
        }
    }

    /// Send pane `pane_id`'s reply as its Send does (`other`: the other
    /// way, as its ▾ offers): compacting first where its context is past
    /// `[chat] compact_above`, else plainly. Refused while a reply waits
    /// for the compact.
    fn chat_send_as(&mut self, pane_id: &str, other: bool) {
        if self.chats.after_compact.contains_key(pane_id) {
            return self.show_warning("A reply waits for the compact; Esc takes it back".into());
        }
        let compacts = (self.chat_agent(pane_id))
            .and_then(super::super::source::kind)
            .and_then(commands::compact_line)
            .is_some();
        let first = self.chat_compact_first(pane_id);
        match (other, first) {
            (true, _) if !compacts => {}
            (false, true) | (true, false) => self.chat_compact_send(pane_id),
            (false, false) | (true, true) => self.chat_send(pane_id),
        }
    }

    /// Open the list behind pane `pane_id`'s Send's ▾: Send, or Compact and
    /// send, the one Send does now marked.
    fn chat_open_send_list(&mut self, pane_id: &str) {
        let now = match self.chat_compact_first(pane_id) {
            true => "compact",
            false => "send",
        };
        self.chat_show_list(
            pane_id,
            pick::List::new(pick::What::Send, pick::sends(), Some(now.into())),
        );
    }

    /// Send the focused chat's reply to its agent, as if typed in its pane,
    /// with the paths of the files attached to it. A reply refused keeps
    /// its draft and its files.
    fn chat_send(&mut self, pane_id: &str) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        // Its line breaks stay: herdr pastes the text, and every agent
        // turns paste mode on (probed 2026-11-28), so they don't send it.
        let line = files::reply(&chat.draft, &chat.attached);
        if line.is_empty() {
            return;
        }
        // A bare `/model` typed opens the model button's picker instead, and
        // the agent's effort line its effort's.
        let kind = self
            .chat_agent(pane_id)
            .and_then(super::super::source::kind);
        let models = kind.is_some_and(|kind| caps(kind).model != ModelSwitch::None);
        let effort = kind.is_some_and(|kind| effort_typed(kind, line.trim()));
        if (models && line.trim() == model_menu::LINE) || effort {
            if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                chat.draft.clear();
            }
            return match effort {
                true => self.chat_open_effort_picker(pane_id),
                false => self.chat_open_model_picker(pane_id),
            };
        }
        match self.send_line(pane_id, &line) {
            Ok(()) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                    chat.draft.clear();
                    chat.attached.clear();
                    chat.stick = true;
                    // Spent: none is read again until the turn it starts.
                    (chat.suggestion, chat.suggest_reads) = (None, SUGGEST_READS);
                }
            }
            Err(why) => {
                tracing::warn!("a reply to the agent in pane {pane_id}: {why}");
                self.show_error(format!("Couldn't send the reply: {why}"));
            }
        }
    }

    /// Send `line` to pane `pane_id`'s agent, from its chat or the phone: a
    /// side question (`/btw …`) to an agent that takes them is followed for
    /// its answer. Nothing goes while its side panel shows: that would take
    /// the keys (Cursor's closes on any).
    pub(crate) fn send_line(&mut self, pane_id: &str, line: &str) -> Result<(), String> {
        let facts = self.chat_facts(pane_id);
        self.type_with(pane_id, line, LineFor::Chat, facts)
    }

    /// What gerdr knows of pane `pane_id`'s agent, for the agent driver's
    /// guard: whether it is paused, and answering a side question.
    pub(crate) fn chat_facts(&self, pane_id: &str) -> Facts {
        let sides = self
            .chats
            .sides
            .get(pane_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        Facts {
            paused: Some(self.pane_paused(pane_id)),
            aside: Some((sides.iter()).any(|side| side.state == SideState::Answering)),
        }
    }

    /// What pane `pane_id`'s chat offers now, for an agent gerdr knows; with
    /// `lists`, its models and effort levels too (which may read the
    /// agent's files).
    pub(crate) fn chat_offers(&self, pane_id: &str, lists: bool) -> Option<Offers> {
        let kind = self
            .chat_agent(pane_id)
            .and_then(super::super::source::kind)?;
        let offers = offers::of(kind, &chat_of(&self.workspaces, pane_id)?.said);
        Some(match lists {
            true => {
                let agent = crate::agents::integrations::of(kind);
                let listed = self.desktop.listed_models.of(agent.label());
                let listed = listed.map_or(&[][..], |l| &l.offers);
                offers.listed(kind, listed, |model| agent.efforts(model))
            }
            false => offers,
        })
    }

    /// The side question `line` asks pane `pane_id`'s agent, if it is one
    /// and the agent's side panel can be read, with the agent's kind.
    fn side_asked<'a>(&self, pane_id: &str, line: &'a str) -> Option<(AgentKind, &'a str)> {
        let kind = (self.session.agents.iter())
            .find(|a| a.pane_id == pane_id)
            .and_then(super::super::source::kind)
            .filter(|kind| caps(*kind).side)?;
        Some((kind, btw::question(line)?))
    }

    /// Follow side question `question`, just sent to pane `pane_id`'s agent
    /// of kind `kind`, on a thread of its own; its rows show in the chat
    /// meanwhile.
    fn ask_side(&mut self, pane_id: &str, kind: AgentKind, question: &str) {
        let mut side = Side::new(question, crate::ai_work::now_ms());
        side.session =
            (self.chat_agent(pane_id)).and_then(|a| self.with_live_session(a).agent_session);
        let list = self.chats.sides.entry(pane_id.to_owned()).or_default();
        list.push(side.clone());
        let n = list.len() - 1;
        let socket = (self.session.herdr.as_ref()).map(|h| h.socket().to_path_buf());
        let tx = self.sides_sender();
        let started = match (socket, tx) {
            (Some(socket), Some(tx)) => {
                let id = pane_id.to_owned();
                let follow = Follow::new(side, Instant::now());
                std::thread::Builder::new()
                    .name("side question".into())
                    .spawn(move || {
                        let mut herdr = Herdr::on_socket(socket);
                        // The loop is gone only as gerdr quits.
                        let put = |side| tx.send((id.clone(), n, side)).is_ok();
                        follow_side(&mut herdr, &id, kind, follow, put);
                    })
                    .map(drop)
                    .map_err(|err| err.to_string())
            }
            _ => Err("herdr isn't connected".into()),
        };
        if let Err(why) = started {
            tracing::warn!("following a side question in pane {pane_id}: {why}");
            let side = &mut self.chats.sides.get_mut(pane_id).expect("just pushed")[n];
            side.state = SideState::Failed(format!("gerdr couldn't read it: {why}"));
        }
        self.chat_put_sides(pane_id);
    }

    /// Where followed side questions come back; set up the first time.
    fn sides_sender(&mut self) -> Option<channel::Sender<(String, usize, Side)>> {
        if self.chat_jobs.sides_tx.is_none() {
            let (tx, rx) = channel::channel();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
                if let channel::Event::Msg((pane_id, n, side)) = event {
                    state.take_side(pane_id, n, side);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("agent side questions: {err}");
                return None;
            }
            self.chat_jobs.sides_tx = Some(tx);
        }
        self.chat_jobs.sides_tx.clone()
    }

    /// Side question `n` of pane `pane_id` as followed now.
    fn take_side(&mut self, pane_id: String, n: usize, side: Side) {
        // Its chat says why too (checklist E7).
        if let SideState::Failed(why) = &side.state {
            tracing::warn!("the side question in pane {pane_id}: {why}");
        }
        // Too late: its pane's agent is gone.
        let Some(slot) = self
            .chats
            .sides
            .get_mut(&pane_id)
            .and_then(|l| l.get_mut(n))
        else {
            return;
        };
        // Its follower doesn't know the conversation it got.
        let own = std::mem::take(&mut slot.own);
        *slot = Side { own, ..side };
        self.chat_put_sides(&pane_id);
    }

    /// Pane `pane_id`'s chat with its side questions' rows as they stand.
    fn chat_put_sides(&mut self, pane_id: &str) {
        let sides = self
            .chats
            .sides
            .get(pane_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
            chat.items = btw::with_sides(&chat.items, sides);
        }
    }

    /// What this desktop's chat holds of each agent pane of its session,
    /// for a web client (`PaneFacts::chats`): the ask its card shows, its
    /// side questions, whether a reply waits for its compact, the tools its
    /// hooks say run, its chat as found and its session heard. Only the
    /// panes with any of it.
    pub(crate) fn web_chats(&self) -> std::collections::BTreeMap<String, serde_json::Value> {
        let mut chats = std::collections::BTreeMap::new();
        for agent in &self.session.agents {
            let pane = agent.pane_id.as_str();
            let ask = self.chats.live.asks.shown(pane);
            let sides = self.chats.sides.get(pane).filter(|s| !s.is_empty());
            let held = self.chats.after_compact.contains_key(pane);
            let chat = chat_of(&self.workspaces, pane);
            let running = chat.map_or(&[][..], |c| &c.live.running[..]);
            let source = chat.and_then(|c| c.source.as_ref());
            let session = self.chats.live.sessions.get(pane);
            let nothing = ask.is_none() && sides.is_none() && !held && running.is_empty();
            if nothing && source.is_none() && session.is_none() {
                continue;
            }
            let mut entry = serde_json::json!({
                "ask": ask.map(crate::chat::live::ask_json),
                "held": held,
                "running": running,
                "source": source,
                "session": session,
            });
            if let Some(sides) = sides {
                entry["sides"] = btw::sides_json(sides);
            }
            chats.insert(pane.to_owned(), entry);
        }
        chats
    }

    /// Type `line` into the agent CLI in herdr pane `pane_id`, then Enter,
    /// off this thread (`lines_sender`): Ok once it is on its way. A failure,
    /// the agent driver's guard refusing it too, comes later, as an error
    /// said for `then`.
    pub(crate) fn type_to_agent(
        &mut self,
        pane_id: &str,
        line: &str,
        then: LineFor,
    ) -> Result<(), String> {
        self.type_with(pane_id, line, then, Facts::default())
    }

    /// `type_to_agent`, with what gerdr knows of the agent for the guard.
    fn type_with(
        &mut self,
        pane_id: &str,
        line: &str,
        then: LineFor,
        facts: Facts,
    ) -> Result<(), String> {
        self.drive(pane_id, facts, Act::Line(line.to_owned()), then)
    }

    /// Do `act` on pane `pane_id`'s agent through the agent driver, off
    /// this thread (`lines_sender`): Ok once it is on its way. How it went
    /// comes back to `lines_done`; `then` says what a line was for.
    pub(crate) fn drive(
        &mut self,
        pane_id: &str,
        facts: Facts,
        act: Act,
        then: LineFor,
    ) -> Result<(), String> {
        let herdr = (self.session.herdr.as_ref()).ok_or("herdr isn't connected")?;
        let socket = herdr.socket().to_path_buf();
        let lines = self
            .lines_sender()
            .ok_or("gerdr couldn't start typing to agents")?;
        // The offers its chat shows: the driver acts only on them.
        let offers = self
            .chat_offers(pane_id, matches!(act, Act::Effort(_)))
            .map(Box::new);
        let job = LineJob::Act {
            socket,
            pane: pane_id.to_owned(),
            facts,
            offers,
            act,
            then,
        };
        (lines.send(job)).map_err(|_| "gerdr stopped typing to agents".to_owned())
    }

    /// Have the agent driver look at the lines it typed that agents haven't
    /// taken yet (`Driver::tick`): one left in its input box gets its Enter
    /// again. A paused agent takes the line once it goes on.
    pub(crate) fn agent_lines_tick(&mut self) {
        if self.chat_jobs.lines_watched.is_empty() {
            return;
        }
        let paused = (self.chat_jobs.lines_watched.iter())
            .filter(|pane| self.pane_paused(pane))
            .cloned()
            .collect();
        if let Some(lines) = self.chat_jobs.lines_tx.as_ref() {
            // A worker gone said why when it went.
            let _ = lines.send(LineJob::Tick { paused });
        }
    }

    /// Pane `pane`'s agent never took the line typed to it: the user's to see.
    fn line_ignored(&mut self, pane: &str) {
        tracing::warn!("pane {pane} never took the line typed to it");
        let place = (self.herdr_pane_place(pane))
            .and_then(|(w, _)| self.workspaces.get(w))
            .map_or_else(
                || "a tab".to_owned(),
                |ws| format!("\u{201c}{}\u{201d}", ws.name),
            );
        self.show_warning(format!(
            "An agent in {place} didn't take the line typed to it: press Enter in its tab"
        ));
    }

    /// Where lines for agents are typed, set up the first time: off this
    /// thread, as leaving a plan menu and waiting to press Enter would hold
    /// up the compositor. One thread, with one agent driver, for every pane
    /// keeps the lines to each in order.
    fn lines_sender(&mut self) -> Option<std::sync::mpsc::Sender<LineJob>> {
        if self.chat_jobs.lines_tx.is_none() {
            let (done_tx, done_rx) = channel::channel();
            let inserted = self.loop_handle.insert_source(done_rx, |event, _, state| {
                if let channel::Event::Msg(done) = event {
                    state.lines_done(done);
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("typing to agents: {err}");
                return None;
            }
            let (tx, rx) = std::sync::mpsc::channel::<LineJob>();
            let spawned =
                (std::thread::Builder::new().name("agent lines".into())).spawn(move || {
                    let mut driver: Option<(PathBuf, Driver<Herdr>)> = None;
                    for job in rx {
                        let done = match job {
                            LineJob::Act {
                                socket,
                                pane,
                                facts,
                                offers,
                                act,
                                then,
                            } => {
                                if driver.as_ref().is_none_or(|(on, _)| *on != socket) {
                                    let herdr = Herdr::on_socket(socket.clone());
                                    driver = Some((socket, Driver::new(herdr)));
                                }
                                let Some((_, driver)) = driver.as_mut() else {
                                    continue;
                                };
                                let sent = driver.act(&pane, facts, offers.as_deref(), act.clone());
                                let sent = sent.map_err(|refusal| refusal.said);
                                let watched = driver.watched();
                                LinesDone::Acted {
                                    pane,
                                    act,
                                    then: Box::new(then),
                                    sent,
                                    watched,
                                }
                            }
                            LineJob::Tick { paused } => {
                                let Some((_, driver)) = driver.as_mut() else {
                                    continue;
                                };
                                let now = Instant::now();
                                let gave_up = driver.tick(now, |pane| paused.contains(pane));
                                let watched = driver.watched();
                                LinesDone::Ticked { gave_up, watched }
                            }
                        };
                        // No loop to hear it: gerdr is stopping.
                        if done_tx.send(done).is_err() {
                            return;
                        }
                    }
                });
            if let Err(err) = spawned {
                tracing::warn!("typing to agents: {err}");
                return None;
            }
            self.chat_jobs.lines_tx = Some(tx);
        }
        self.chat_jobs.lines_tx.clone()
    }

    /// What the agent lines' thread did.
    fn lines_done(&mut self, done: LinesDone) {
        match done {
            LinesDone::Acted {
                pane,
                act,
                then,
                sent,
                watched,
            } => {
                self.chat_jobs.lines_watched = watched.into_iter().collect();
                self.acted(pane, act, *then, sent);
            }
            LinesDone::Ticked { gave_up, watched } => {
                self.chat_jobs.lines_watched = watched.into_iter().collect();
                for pane in gave_up {
                    self.line_ignored(&pane);
                }
            }
        }
    }

    /// How `act` on pane `pane`'s agent went, on the agent lines' thread.
    fn acted(&mut self, pane: String, act: Act, then: LineFor, done: Result<Done, String>) {
        let failed = match (act, done) {
            (Act::Line(line), done) => return self.line_typed(pane, line, then, done.map(drop)),
            (Act::Mode { want, .. }, done) => {
                return self.mode_switched(pane, want, done.map(drop));
            }
            (Act::AutoApprove(on), Ok(Done::Sent)) => {
                return self.show_success(match on {
                    true => "Asked the agent to auto-approve every tool".into(),
                    false => "Asked the agent to stop auto-approving tools".into(),
                });
            }
            (_, Ok(Done::WriteIt)) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, &pane) {
                    chat.focus = ChatFocus::Composer;
                }
                return;
            }
            (Act::Answer(_) | Act::Pick(_) | Act::Search { .. }, Ok(Done::Sent)) => {
                // Its menu moved.
                return self.read_rows(pane, mode::READ_EVERY);
            }
            (_, Ok(Done::Sent)) => return,
            (Act::Effort(to), Err(why)) => {
                // Its button said the pick: what the agent is on is read again.
                if let Some(chat) = chat_mut(&mut self.workspaces, &pane) {
                    chat.said.picked.effort = None;
                }
                format!("Couldn't switch the agent's effort to {to}: {why}")
            }
            (Act::Model(to), Err(why)) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, &pane) {
                    chat.said.picked.model = None;
                }
                format!("Couldn't switch the agent to {to}: {why}")
            }
            (Act::Compact, Err(why)) => match self.held_compact_failed(&pane) {
                Some(went) => format!("Couldn't compact: {why}; {went}"),
                None => format!("Couldn't compact: {why}"),
            },
            (Act::Open(_), Err(why)) => format!("Couldn't open the agent's menu: {why}"),
            (Act::AutoApprove(_), Err(why)) => format!("Couldn't switch auto-approve: {why}"),
            (Act::Pick(label), Err(why)) => format!("Couldn't pick {label}: {why}"),
            (Act::Answer(_) | Act::Search { .. }, Err(why)) => {
                format!("Couldn't press the key in the agent's pane: {why}")
            }
        };
        tracing::warn!("pane {pane}: {failed}");
        self.show_error(failed);
        self.read_rows(pane, Duration::ZERO);
    }

    /// Line `line`, typed to pane `pane_id`'s agent off this thread, as it
    /// went.
    fn line_typed(
        &mut self,
        pane_id: String,
        line: String,
        then: LineFor,
        sent: Result<(), String>,
    ) {
        let side = matches!(then, LineFor::Chat)
            .then(|| self.side_asked(&pane_id, &line))
            .flatten();
        let Err(why) = sent else {
            if let LineFor::Said {
                log,
                done,
                success,
                doc,
                ..
            } = then
            {
                if let Some((project, slug)) = log {
                    if let Some(file) = doc {
                        self.doc_done(&project, &slug, file);
                    }
                    self.log_line_went(&project, &slug, done);
                }
                if let Some(success) = success {
                    self.show_success(success);
                }
            }
            // Followed once typed: its panel can't show before.
            if let Some((kind, question)) = side {
                self.ask_side(&pane_id, kind, question);
            }
            return;
        };
        tracing::warn!("a line to the agent in pane {pane_id}: {why}");
        // Said on its row too, which the phone shows when it asked.
        if let Some((_, question)) = side {
            let mut failed = Side::new(question, crate::ai_work::now_ms());
            failed.state = SideState::Failed(format!("Couldn't type it to the agent: {why}"));
            (self.chats.sides.entry(pane_id.clone()).or_default()).push(failed);
            self.chat_put_sides(&pane_id);
        }
        match then {
            // Its words aren't lost: back in its chat's draft, if that is empty.
            LineFor::Chat => {
                let chat = chat_mut(&mut self.workspaces, &pane_id);
                if let Some(chat) = chat.filter(|c| c.draft.is_empty()) {
                    chat.draft = line.into();
                }
            }
            LineFor::Told(told) => {
                (self.ai_work).told_failed(&told, crate::ai_work::Via::Pane, &why)
            }
            LineFor::Said {
                log: Some((project, slug)),
                failed,
                ..
            } => self.log_line_went(&project, &slug, format!("{failed}: {why}")),
            LineFor::Said { log: None, .. } => {}
        }
        self.show_error(format!("Couldn't type to the agent: {why}"));
    }

    /// Log `what` with feature `slug` of `project`, if it is still there.
    fn log_line_went(&mut self, project: &str, slug: &str, what: String) {
        let change = crate::features::record_change::RecordChange::Log { line: what };
        self.flow_do(project, slug, crate::flow::Act::Record { change });
    }

    /// Switch pane `pane_id`'s agent to mode `want`, picked in its chat:
    /// by the agent driver, a press of its mode key at a time till its
    /// screen shows it. One switch per pane at a time.
    fn chat_pick_mode(&mut self, pane_id: &str, want: &str) {
        let was = self.chat_offers(pane_id, false).and_then(|o| o.modes.on);
        if self.chat_jobs.switching.contains(pane_id) || was.as_deref() == Some(want) {
            return;
        }
        let act = Act::Mode {
            want: want.to_owned(),
        };
        let facts = self.chat_facts(pane_id);
        match self.drive(pane_id, facts, act, LineFor::Chat) {
            Ok(()) => _ = self.chat_jobs.switching.insert(pane_id.to_owned()),
            Err(why) => self.chat_mode_failed(pane_id, want, &why),
        }
    }

    /// Pane `pane_id`'s agent was switched to `want`, or `went` says why not.
    fn mode_switched(&mut self, pane_id: String, want: String, went: Result<(), String>) {
        self.chat_jobs.switching.remove(&pane_id);
        match went {
            Ok(()) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) {
                    chat.said.picked.mode = Some(want);
                }
            }
            Err(why) => {
                self.chat_mode_failed(&pane_id, &want, &why);
                // What it is in now.
                self.read_rows(pane_id, Duration::ZERO);
            }
        }
    }

    /// Step pane `pane_id`'s agent to its next mode, as its own key does;
    /// nothing for an agent without modes, where the key means another
    /// thing (pi's thinking level), or while one is being switched.
    fn chat_next_mode(&mut self, pane_id: &str) {
        let kind = self
            .chat_agent(pane_id)
            .and_then(super::super::source::kind);
        if kind.is_none_or(|kind| !caps(kind).modes) || self.chat_jobs.switching.contains(pane_id) {
            return;
        }
        // The one after the mode shown, as its key would step to.
        let modes = self
            .chat_offers(pane_id, false)
            .map(|o| o.modes)
            .unwrap_or_default();
        let at = (modes.list.iter()).position(|m| Some(m) == modes.on.as_ref());
        let next = at.map(|at| modes.list[(at + 1) % modes.list.len()].clone());
        let Some(next) = next else {
            return self.show_error(
                "Couldn't switch the agent's mode: its screen doesn't show its mode".into(),
            );
        };
        self.chat_pick_mode(pane_id, &next);
    }

    /// Have pane `pane_id`'s agent compact its context: its own command,
    /// typed as a reply is. Refused while it works or waits on an answer:
    /// the line would join its turn or answer its menu.
    pub(crate) fn chat_compact(&mut self, pane_id: &str) {
        let Some(now) = self.chat_agent(pane_id).map(commands::compact_now) else {
            return;
        };
        let facts = self.chat_facts(pane_id);
        let sent = match now {
            Ok(_) => self.drive(pane_id, facts, Act::Compact, LineFor::Chat),
            Err(why) => Err(why.into()),
        };
        match sent {
            Ok(()) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                    chat.stick = true;
                }
                self.show_success("Compacting the agent's context".into());
            }
            Err(why) => {
                tracing::warn!("compacting the agent in pane {pane_id}: {why}");
                self.show_error(format!("Couldn't compact: {why}"));
            }
        }
    }

    /// Turn pane `pane_id`'s agent's own approving of every tool on, or
    /// off; off where it isn't known to be off. The chip says what the
    /// agent says once the line is taken (`acp::AUTO`).
    pub(crate) fn chat_auto_approve(&mut self, pane_id: &str) {
        let Some(now) = self
            .chat_offers(pane_id, false)
            .and_then(|o| o.auto_approve)
        else {
            return;
        };
        let on = now == "off";
        let facts = self.chat_facts(pane_id);
        // Its toast comes once the line is typed (`acted`): the agent
        // driver may still refuse it.
        match self.drive(pane_id, facts, Act::AutoApprove(on), LineFor::Chat) {
            Ok(()) => {}
            Err(why) => {
                tracing::warn!("switching auto-approve in pane {pane_id}: {why}");
                self.show_error(format!("Couldn't switch auto-approve: {why}"));
            }
        }
    }

    /// Open the picker of pane `pane_id`'s agent's model, on the one its
    /// chat says it is on: its own menu, or gerdr's list of them for one
    /// that takes it on a typed line; nothing for one gerdr can't switch.
    pub(crate) fn chat_open_model_picker(&mut self, pane_id: &str) {
        let Some(kind) = self
            .chat_agent(pane_id)
            .and_then(super::super::source::kind)
        else {
            return;
        };
        match caps(kind).model {
            ModelSwitch::None => {}
            ModelSwitch::OwnMenu => self.chat_open_own_menu(pane_id, OwnMenu::Model),
            ModelSwitch::Typed => {
                if model::read(kind) {
                    self.read_listed_models(model::base(kind));
                }
                let Some(offers) = self.chat_offers(pane_id, true) else {
                    return;
                };
                let picked = offers.model_id();
                let mut list = pick::List::new(pick::What::Model, offers.models.list, picked);
                list.note = self.chat_models_note(kind);
                // Where its `/model` keeps the pick as its default too.
                let hint = crate::agents::integrations::of(kind).model_hint(PickedFor::Chat);
                list.hint = hint.map(|h| h.trim_end_matches('…').to_owned());
                self.chat_show_list(pane_id, list);
            }
        }
    }

    /// Open the picker of pane `pane_id`'s agent's effort: gerdr's list of
    /// the levels its model has, for every agent that has any. A pick is
    /// typed as its `/effort`, or picked in its own effort menu.
    pub(crate) fn chat_open_effort_picker(&mut self, pane_id: &str) {
        use crate::agents::integrations::effort;
        let Some(kind) = self
            .chat_agent(pane_id)
            .and_then(super::super::source::kind)
        else {
            return;
        };
        if caps(kind).effort == ModelSwitch::None {
            return;
        }
        let Some(offers) = self.chat_offers(pane_id, true) else {
            return;
        };
        let now = (offers.efforts.on).and_then(|e| effort::named(&e).map(str::to_owned));
        let levels = offers.efforts.list;
        let list = pick::List::new(pick::What::Effort, pick::levels(&levels), now);
        self.chat_show_list(pane_id, list);
    }

    /// Why a list of agent `kind`'s models shows none: they are being read,
    /// or the read failed.
    fn chat_models_note(&self, kind: AgentKind) -> Option<String> {
        use crate::features::stages::models::Reading;
        let name = model::name(kind);
        match self.desktop.listed_models.of(name).map(|l| l.reading) {
            Some(Reading::Failed) => Some(format!("Couldn't read {name}'s models")),
            _ if model::read(kind) => Some(format!("Reading {name}'s models…")),
            _ => None,
        }
    }

    /// Show gerdr's list `list` in pane `pane_id`'s chat, in its agent's
    /// own menu's place, with the keys.
    fn chat_show_list(&mut self, pane_id: &str, list: pick::List) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        if chat.picker.is_some() && chat.list.is_none() {
            return; // The agent's own menu shows.
        }
        chat.picker = Some(Arc::new(list.menu()));
        chat.list = Some(list);
    }

    /// Open the list of the side questions asked of pane `pane_id`'s agent
    /// in its session, the latest first and picked.
    fn chat_open_side_list(&mut self, pane_id: &str) {
        let sides = self
            .chats
            .sides
            .get(pane_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let offers = (sides.iter().enumerate().rev())
            .map(|(n, side)| crate::features::stages::models::Offer {
                id: n.to_string(),
                name: side.question.clone(),
            })
            .collect::<Vec<_>>();
        if offers.is_empty() {
            return self.show_notice("No side questions asked in this session yet".to_owned());
        }
        self.chat_show_list(pane_id, pick::List::new(pick::What::Side, offers, None));
    }

    /// Show side question `n` of pane `pane_id`: its card in the chat,
    /// picked and scrolled into sight.
    fn chat_show_side(&mut self, pane_id: &str, n: usize) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        let Some(row) = btw::row_of(&chat.items, &chat.unfolded, n) else {
            return;
        };
        chat.picked = Some(row);
        chat.focus = ChatFocus::List;
        self.chat_show_picked(pane_id, None);
    }

    /// Bring the chats' lists of models up to date, after a read of them.
    pub(crate) fn refresh_chat_lists(&mut self) {
        let mut kinds = Vec::new();
        for (pane_id, chat) in chats_mut(&mut self.workspaces) {
            if (chat.list.as_ref()).is_some_and(|l| l.what == pick::What::Model) {
                kinds.push(pane_id.to_owned());
            }
        }
        for pane_id in kinds {
            let Some(kind) = self
                .chat_agent(&pane_id)
                .and_then(super::super::source::kind)
            else {
                continue;
            };
            let offers =
                (self.chat_offers(&pane_id, true)).map_or_else(Vec::new, |o| o.models.list);
            let note = self.chat_models_note(kind);
            if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id)
                && let Some(list) = chat.list.as_mut()
            {
                list.refresh(offers);
                list.note = note;
                chat.picker = Some(Arc::new(list.menu()));
            }
        }
    }

    /// Open pane `pane_id`'s agent's own model or effort menu, by the agent
    /// driver: the chat shows it once its screen does (`model_menu`).
    fn chat_open_own_menu(&mut self, pane_id: &str, menu: OwnMenu) {
        if chat_mut(&mut self.workspaces, pane_id).is_some_and(|chat| chat.picker.is_some()) {
            return;
        }
        let facts = self.chat_facts(pane_id);
        if let Err(why) = self.drive(pane_id, facts, Act::Open(menu), LineFor::Chat) {
            tracing::warn!("opening the menu of the agent in pane {pane_id}: {why}");
            return self.show_error(format!("Couldn't open the agent's menu: {why}"));
        }
        (self.chat_jobs.model_asked).insert(pane_id.to_owned(), Instant::now());
        self.read_rows(pane_id.to_owned(), MENU_SHOWS);
    }

    /// Press `press` in pane `pane_id`'s agent's model menu, from its
    /// chat's keys; its screen is read again soon, as the menu moves.
    /// gerdr's own list takes it itself.
    fn chat_menu_press(&mut self, pane_id: &str, press: Press) {
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
            && let Some(list) = chat.list.as_mut()
        {
            let step = match press {
                Press::Key(key) => list.press(key),
                Press::Text(text) => {
                    list.typed(text);
                    pick::Step::Stay
                }
            };
            return self.chat_list_step(pane_id, step);
        }
        let act = match press {
            Press::Key("backspace") => Act::Search {
                erase: 1,
                typed: String::new(),
            },
            Press::Key(key) => match super::super::drive::key_named(key) {
                Some(key) => Act::Answer(key),
                None => return,
            },
            Press::Text(text) => Act::Search {
                erase: 0,
                typed: text.to_owned(),
            },
        };
        self.chat_on_screen(pane_id, act);
    }

    /// Have the agent driver do `act`, a key or a pick, in what pane
    /// `pane_id`'s agent shows: its screen is read again once it went.
    fn chat_on_screen(&mut self, pane_id: &str, act: Act) {
        let facts = self.chat_facts(pane_id);
        if let Err(why) = self.drive(pane_id, facts, act, LineFor::Chat) {
            tracing::warn!("pressing a key in pane {pane_id}: {why}");
            self.show_error(format!("Couldn't press the key in the agent's pane: {why}"));
        }
    }

    /// What a key or a pick did to pane `pane_id`'s gerdr list: it stays
    /// (drawn again), closes, or types its line to the agent and closes.
    /// A line refused keeps the list open.
    fn chat_list_step(&mut self, pane_id: &str, step: pick::Step) {
        let close = |me: &mut Self| {
            if let Some(chat) = chat_mut(&mut me.workspaces, pane_id) {
                (chat.list, chat.picker) = (None, None);
            }
        };
        match step {
            pick::Step::Stay => {
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
                    && let Some(list) = &chat.list
                {
                    chat.picker = Some(Arc::new(list.menu()));
                }
            }
            pick::Step::Close => close(self),
            pick::Step::Side(n) => {
                close(self);
                self.chat_show_side(pane_id, n);
            }
            pick::Step::Choice(i) => {
                close(self);
                self.chat_answer(pane_id, AskReply::Choice(i), None);
            }
            pick::Step::Send { compact } => {
                close(self);
                match compact {
                    true => self.chat_compact_send(pane_id),
                    false => self.chat_send(pane_id),
                }
            }
            pick::Step::Pick { act, name } => {
                let effort = matches!(act, Act::Effort(_));
                let in_menu = self
                    .chat_agent(pane_id)
                    .and_then(super::super::source::kind)
                    .is_some_and(|k| {
                        crate::agents::integrations::caps(k).effort == ModelSwitch::OwnMenu
                    });
                let facts = self.chat_facts(pane_id);
                if let Err(why) = self.drive(pane_id, facts, act, LineFor::Chat) {
                    tracing::warn!("switching the agent in pane {pane_id} to {name}: {why}");
                    return self.show_error(format!("Couldn't switch the agent to {name}: {why}"));
                }
                close(self);
                if effort && in_menu {
                    self.show_notice(format!("Switching the agent's effort to {name}"));
                }
                // Its button says it till its chat says what it is on.
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                    match effort {
                        true => chat.said.picked.effort = Some(name),
                        false => chat.said.picked.model = Some(name),
                    }
                }
            }
        }
    }

    /// Pick row `n` (from 1) of pane `pane_id`'s agent's model menu, as the
    /// chat shows it: its arrow moved onto it on the screen as it is now,
    /// then Enter. gerdr's own list types its line.
    fn chat_pick_row(&mut self, pane_id: &str, n: u8) {
        if let Some(list) = chat_mut(&mut self.workspaces, pane_id).and_then(|c| c.list.as_ref()) {
            let step = list.pick(usize::from(n).wrapping_sub(1));
            return self.chat_list_step(pane_id, step);
        }
        let chat = chat_of(&self.workspaces, pane_id);
        let (picking, waiting) = chat.map_or((false, false), |c| {
            (c.picker.is_some(), c.waiting.is_some())
        });
        if !picking && waiting {
            return self.chat_pick_waiting(pane_id, n);
        }
        let shown = chat_mut(&mut self.workspaces, pane_id).and_then(|chat| chat.picker.clone());
        let Some(label) = (shown.as_ref())
            .and_then(|shown| shown.choices.get(usize::from(n).wrapping_sub(1)))
            .map(|c| c.label.clone())
        else {
            return;
        };
        self.chat_on_screen(pane_id, Act::Pick(label));
    }

    /// Pick choice `n` of the menu pane `pane_id`'s agent waits on, one
    /// picked with its arrow (`Menu::arrows`): as its screen is now, the
    /// arrow moved onto it. The user's own answer is written in the reply
    /// box.
    fn chat_pick_waiting(&mut self, pane_id: &str, n: u8) {
        self.chat_on_screen(pane_id, Act::Answer(WaitKey::Row(n)));
    }

    /// Switching pane `pane_id`'s agent to mode `want` failed for `why`.
    fn chat_mode_failed(&mut self, pane_id: &str, want: &str, why: &str) {
        tracing::warn!("switching the agent in pane {pane_id} to {want}: {why}");
        self.show_error(format!("Couldn't switch the agent to {want}: {why}"));
    }

    /// Answer what pane `pane_id`'s agent asks, from its chat's card, with
    /// `answers` to its questions. One that waits no more (its hook gone,
    /// its time up) just loses its card.
    /// An answer that refuses once, where the agent asks what to do
    /// instead, gives the keys to the reply box.
    fn chat_answer(&mut self, pane_id: &str, reply: AskReply, answers: Option<Answers>) {
        let ask = self.chats.live.asks.shown(pane_id);
        let Some((ask, choices)) = ask.map(|ask| (ask.ask.clone(), ask.choices.clone())) else {
            return;
        };
        match answers {
            Some(answers) => self.live_answers(&ask, answers),
            None => self.live_answer(&ask, reply),
        }
        let picked = choice_of(&choices, reply).map(|i| &choices[i]);
        if picked.is_some_and(Choice::rejects_once)
            && let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
        {
            chat.focus = ChatFocus::Composer;
        }
    }

    /// Open the list of the choices pane `pane_id`'s ask offers, as its
    /// card has them from the left ("›").
    fn chat_open_choice_list(&mut self, pane_id: &str) {
        let Some(ask) = self.chats.live.asks.shown(pane_id) else {
            return;
        };
        let offers = (chrome::choice_order(&ask.choices).into_iter())
            .map(|i| crate::features::stages::models::Offer {
                id: i.to_string(),
                name: ask.choices[i].label.clone(),
            })
            .collect();
        self.chat_show_list(pane_id, pick::List::new(pick::What::Answer, offers, None));
    }

    /// Press `key` in pane `pane_id`, from its waiting panel's button, by the
    /// agent driver: a digit picks a menu's choice, without Enter.
    fn chat_wait_key(&mut self, pane_id: &str, key: WaitKey) {
        match key {
            WaitKey::Row(n) => self.chat_pick_row(pane_id, n),
            key => self.chat_on_screen(pane_id, Act::Answer(key)),
        }
    }

    /// Open the file edit or plan `i` of pane `pane_id`'s chat wrote, in the
    /// workspace's Zed.
    fn chat_open_path(&mut self, pane_id: &str, i: usize) {
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        let shown = rows(&chat.items, &chat.unfolded);
        let path = match shown.get(i).and_then(|row| row.item(&chat.items)) {
            Some(
                Item::Edit { path, .. }
                | Item::Plan {
                    path: Some(path), ..
                },
            ) => path,
            _ => return,
        };
        let mut file = PathBuf::from(path);
        if file.is_relative()
            && let Some(cwd) = self.chat_agent(pane_id).and_then(|a| a.cwd.clone())
        {
            file = cwd.join(file);
        }
        self.open_in_zed(&file, crate::panes::launch::Place::Tab, "the file");
    }

    /// Open link `url` in agent pane `pane_id`'s chat: a web page in a tab
    /// of the workspace, a file in its Zed, a relative path in the
    /// agent's folder.
    fn chat_open_link(&mut self, pane_id: &str, url: String) {
        if crate::is_web_link(&url) {
            return self.open_page(self.active_workspace, url);
        }
        let cwd = self.chat_agent(pane_id).and_then(|a| a.cwd.clone());
        if let Some(file) = crate::text::markdown::file_target(&url, cwd.as_deref()) {
            self.open_linked_file(file);
        }
    }

    /// Whether herdr pane `pane_id`'s own screen can be seen: painted in the
    /// active tab, not as its chat, and no panel or dialog over it (the
    /// feature panel, the repositories, the inbox…). An ask its TUI doesn't
    /// show beside the wait goes back to it then, to be answered there.
    pub(crate) fn screen_in_sight(&self, pane_id: &str) -> bool {
        let Some(tab) = self.tab() else {
            return false;
        };
        if tab.review().is_some_and(|review| review.page.is_none()) {
            return false;
        }
        (tab.shown_rects(self.content_rect()).into_iter()).any(|(id, rect)| {
            let screen = (tab.panes.iter()).any(|p| {
                p.id == id
                    && !self.chat_shown(p)
                    && p.herdr.as_ref().is_some_and(|h| h.pane_id == pane_id)
            });
            let r = tab.window_rect(id, rect).to_f64();
            let middle = Point::from((r.loc.x + r.size.w / 2.0, r.loc.y + r.size.h / 2.0));
            screen && !covers_chat(self.overlay_at(middle))
        })
    }

    /// What the bar over `pane` says while it shows its chat, in its
    /// command's place: the chat's label, where its agent stands, and when
    /// its turn began while it works.
    pub(crate) fn chat_head(
        &self,
        pane: &crate::Pane,
    ) -> Option<(String, Option<chrome::Standing>, Option<u64>)> {
        if !self.chat_shown(pane) {
            return None;
        }
        let pane_id = &pane.herdr.as_ref()?.pane_id;
        let agent = self.chat_agent(pane_id)?;
        let chat = pane.chat.as_ref()?;
        let standing = chrome::chat_standing(
            self.pane_paused(pane_id),
            self.chats.live.asks.waits(pane_id),
            agent.agent_status,
        );
        let since = (standing == Some(chrome::Standing::Working))
            .then(|| self.chats.turns.get(pane_id)?.since(&chat.items))
            .flatten();
        Some((chat_label(agent, chat), standing, since))
    }

    /// The chats of the active tab, each by its pane: view building, so
    /// it lays each out for the hover it draws.
    fn chat_places(&self) -> Vec<(u32, String, ChatView)> {
        let Some(tab) = self.tab() else {
            return Vec::new();
        };
        if tab.review().is_some_and(|review| review.page.is_none()) {
            return Vec::new();
        }
        let focused = tab.focused_id().filter(|_| self.chat_has_keys());
        let pointer = Some(self.ui.mouse.pos).filter(|pos| self.overlay_at(*pos).is_none());
        (tab.shown_rects(self.content_rect()).into_iter())
            .filter_map(|(id, rect)| {
                let pane = (tab.panes.iter()).find(|p| p.id == id && self.chat_shown(p))?;
                let pane_id = &pane.herdr.as_ref()?.pane_id;
                let agent = self.chat_agent(pane_id)?;
                let chat = pane.chat.as_ref()?;
                let label = chat_label(agent, chat);
                let offers =
                    (super::super::source::kind(agent)).map(|kind| offers::of(kind, &chat.said));
                let offers = offers.as_ref();
                // Its model's button, and its effort's right of it: the one
                // its chat offers it is on.
                let button = |how: ModelSwitch, on: &Option<String>, none: &str| {
                    (how != ModelSwitch::None)
                        .then(|| on.clone().unwrap_or_else(|| none.to_owned()))
                };
                let model = offers.and_then(|o| button(o.models.how, &o.models.on, "Model"));
                let effort = offers.and_then(|o| button(o.efforts.how, &o.efforts.on, "Effort"));
                let compact = offers.is_some_and(|o| o.compact.is_some());
                let modes = offers.map_or_else(Vec::new, |o| o.modes.list.clone());
                let mode_on = offers.and_then(|o| o.modes.on.clone());
                let auto_approve = offers.and_then(|o| o.auto_approve.clone());
                let context_now = offers.and_then(|o| o.context);
                // Send compacts first past the limit; while a reply waits
                // for the compact, the context's place says so.
                let limit = self.settings.chat.compact_above;
                let draft = chat.draft.line();
                let compact_first = super::super::compact_send::compact_first(
                    context_now.as_ref(),
                    limit,
                    compact,
                    &draft.text,
                );
                let context = match chat.held {
                    true => Some(super::super::compact_send::HELD_SAID.to_owned()),
                    false => context_now.map(|c| c.said_over(limit)),
                };
                let over = !chat.held && context_now.is_some_and(|c| c.over(limit));
                let ask = self.chats.live.asks.shown(pane_id).cloned();
                let mut view = ChatView {
                    rect: tab.window_rect(id, rect),
                    label,
                    cwd: agent.cwd.clone(),
                    status: agent.agent_status,
                    paused: self.pane_paused(pane_id),
                    reading: chat.reading.clone(),
                    items: chat.items.clone(),
                    unfolded: chat.unfolded.clone(),
                    picked: chat.picked,
                    top: chat.top,
                    pin_hid: chat.pin_hid,
                    focus: chat.focus,
                    focused: focused == Some(id),
                    draft,
                    // The agent's model menu takes the waiting panel's place.
                    waiting: chat.waiting.clone().filter(|_| chat.picker.is_none()),
                    suggestion: chat.suggestion.clone(),
                    hints: chat_footer(
                        chat,
                        ask.as_ref(),
                        !modes.is_empty(),
                        model.is_some(),
                        effort.is_some(),
                        compact,
                        compact_first,
                    ),
                    slash: (chat.slash.as_ref())
                        .filter(|slash| slash.open())
                        .map(chrome::SlashView::of),
                    attached: (chat.attached.iter())
                        .map(|path| files::label(path, agent.cwd.as_deref()))
                        .collect(),
                    earlier: match (chat.earlier, chat.reading_earlier) {
                        (false, _) => None,
                        (true, reading) => Some(reading),
                    },
                    hover: None,
                    running: unread(&chat.items, &chat.live.running),
                    card: (ask.as_ref())
                        .filter(|ask| !ask.questions.is_empty())
                        .map(|ask| chat.card.view(ask)),
                    ask,
                    since: (self.chats.turns.get(pane_id)).and_then(|t| t.since(&chat.items)),
                    modes,
                    mode: mode_on,
                    model,
                    effort,
                    auto_approve,
                    zoomed: tab.zoomed() == Some(id),
                    context,
                    context_over: over,
                    compact,
                    compact_first,
                    held: chat.held,
                    sides: (self.chats.sides.get(pane_id).into_iter().flatten())
                        .map(|side| side.question.clone())
                        .collect(),
                    picker: chat.picker.clone(),
                    pick: chat.pick.clone(),
                };
                view.hover = pointer
                    .filter(|pos| view.rect.to_f64().contains(*pos))
                    .and_then(|pos| chrome::chat_layout(&view).hit(pos));
                Some((id, pane_id.clone(), view))
            })
            .collect()
    }

    /// The layout of the chat in the window at `rect`, as the last frame
    /// drew it.
    fn chat_drawn(&self, rect: chrome::Rect) -> Option<chrome::ChatLayout> {
        let mut drawn = self.chrome.drawn().chats.iter();
        drawn
            .find(|(at, _)| *at == rect)
            .map(|(_, layout)| layout.clone())
    }

    /// What the chats of the active tab are painted from.
    pub(crate) fn chat_views(&self) -> Vec<ChatView> {
        (self.chat_places().into_iter())
            .map(|(_, _, view)| view)
            .collect()
    }

    /// Whether a pane shown as a chat is at `pos`.
    pub(crate) fn chat_at(&self, pos: Point<f64, Logical>) -> bool {
        self.chat_place_at(pos).is_some()
    }

    /// The chat at `pos`, if one is painted there.
    fn chat_place_at(&self, pos: Point<f64, Logical>) -> Option<(u32, String, ChatView)> {
        (self.chat_places().into_iter()).find(|(_, _, view)| view.rect.to_f64().contains(pos))
    }

    /// Whether a chat's control is under `pos`: the pointer is a hand over
    /// it (see `ChatHit::is_control`).
    pub(crate) fn chat_control_at(&self, pos: Point<f64, Logical>) -> bool {
        let Some(layout) =
            (self.chat_place_at(pos)).and_then(|(_, _, view)| self.chat_drawn(view.rect))
        else {
            return false;
        };
        layout.hint_at(pos).is_some() || layout.hit(pos).is_some_and(chrome::ChatHit::is_control)
    }

    /// Whether a chat's text field is under `pos`: its reply box or the
    /// Other field of its card. The pointer is an I-beam there.
    pub(crate) fn chat_field_at(&self, pos: Point<f64, Logical>) -> bool {
        let hit = (self.chat_place_at(pos))
            .and_then(|(_, _, view)| self.chat_drawn(view.rect))
            .and_then(|layout| layout.hit(pos));
        matches!(
            hit,
            Some(ChatHit::Composer | ChatHit::Card(chrome::CardHit::Other))
        )
    }

    /// The tooltip of a chat's part under `pos`: its button to the end's.
    pub(crate) fn chat_tip(&self, pos: Point<f64, Logical>) -> Option<crate::ui::tooltip::Tooltip> {
        let (_, _, view) = self.chat_place_at(pos)?;
        let layout = self.chat_drawn(view.rect)?;
        if let Some((i, rect)) = layout.mode_at(pos) {
            let tip = format!(
                "Switch the agent to {}, or to its next mode with",
                view.modes[i]
            );
            return Some(crate::ui::tooltip::Tooltip::new(&tip, rect).key(MODE_KEYS[0].chord));
        }
        if let Some(bar) = layout.pinned().filter(|bar| bar.to_f64().contains(pos)) {
            return Some(crate::ui::tooltip::Tooltip::new("Go to your message", bar));
        }
        if let Some(rect) = layout.model_at(pos) {
            let tip = "Pick the model the agent runs on";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(MODEL_KEYS[0].chord));
        }
        if let Some(rect) = layout.effort_at(pos) {
            let tip = "Pick the effort the agent reasons with";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(EFFORT_KEYS[0].chord));
        }
        if let Some(rect) = layout.auto_at(pos) {
            let tip = "Have the agent run every tool without asking, or ask again";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(AUTO_KEYS[0].chord));
        }
        if let Some(rect) = layout.compact_at(pos) {
            let tip = "Have the agent compact its context, keeping a summary";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(COMPACT_KEYS[0].chord));
        }
        if let Some(rect) = layout.sides_at(pos) {
            let tip = "List the side questions asked in this session";
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key(SIDES_KEYS[0].chord));
        }
        if view.compact && layout.send.to_f64().contains(pos) {
            let (tip, key) = match (view.held, view.compact_first) {
                (true, _) => ("Take the reply back; nothing was sent", "Esc"),
                (false, true) => (
                    "Have the agent compact its context, then send this reply",
                    "Enter",
                ),
                (false, false) => ("Send this reply", "Enter"),
            };
            return Some(crate::ui::tooltip::Tooltip::new(tip, layout.send).key(key));
        }
        if let Some(rect) = layout.send_more_at(pos) {
            let tip = match view.compact_first {
                true => "Send without compacting",
                false => "Compact the agent's context first, then send",
            };
            return Some(crate::ui::tooltip::Tooltip::new(tip, rect).key("Alt+Enter"));
        }
        let button = layout.bottom_button()?;
        (button.to_f64().contains(pos))
            .then(|| crate::ui::tooltip::Tooltip::new("Go to the end", button).key("Shift+G"))
    }

    /// `button` went down at `pos` over a chat: its pane takes the focus, and
    /// a left press (only: checklist O2) does what is under it. Whether a
    /// chat was there. A press in the reply box gives it the keys; the caret
    /// is then placed by `field` (the text fields' own press).
    pub(crate) fn chat_press(
        &mut self,
        pos: Point<f64, Logical>,
        button: u32,
        field: impl FnOnce(&mut Self),
    ) -> bool {
        let Some((id, pane_id, view)) = self.chat_place_at(pos) else {
            return false;
        };
        self.focus_pane(|_| Some(id));
        if button != crate::input::BTN_LEFT {
            return true;
        }
        let Some(layout) = self.chat_drawn(view.rect) else {
            return true;
        };
        // A key hint does what its key does (checklist K3).
        if let Some(i) = layout.hint_at(pos) {
            let keys = view.hints[i].0.clone();
            self.press_hint(crate::overlay::Overlay::Chat, &keys, pos);
            return true;
        }
        let on_panel = layout
            .waiting
            .is_some_and(|panel| panel.to_f64().contains(pos));
        if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id)
            && press_off_list(chat, on_panel, layout.hit(pos))
        {
            return true;
        }
        let Some(hit) = layout.hit(pos) else {
            return true;
        };
        // A press on the words selects from there.
        if matches!(hit, ChatHit::Item(_)) {
            self.chat_press_text(&pane_id, &layout, pos);
        }
        let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) else {
            return true;
        };
        match press_hit(chat, hit, &view, &layout) {
            None => {}
            Some(ChatDo::Field) => field(self),
            Some(ChatDo::ShowScreen) => self.toggle_pane_chat(id),
            Some(ChatDo::BarDrag) => {
                self.ui.mouse.grab = Some(Grab::ChatBar(pane_id));
                self.chat_drag(pos);
            }
            Some(act) => self.chat_do(&pane_id, act),
        }
        true
    }

    /// A press at `pos` on pane `pane_id`'s chat laid out as `layout`, on
    /// an item: on its words, it starts selecting there, by chars; a second
    /// in a row by words and a third by lines; with Shift, what was
    /// selected reaches there instead (`page_text::press_pick`). Off them,
    /// what was selected goes.
    fn chat_press_text(
        &mut self,
        pane_id: &str,
        layout: &chrome::ChatLayout,
        pos: Point<f64, Logical>,
    ) {
        let spot =
            (layout.text_at(pos, false)).and_then(|at| Some((at, layout.line_text(at.line)?)));
        let shift = (self.seat.get_keyboard()).is_some_and(|k| k.modifier_state().shift);
        let count = self.ui.mouse.press_count;
        let Some(chat) = chat_mut(&mut self.workspaces, pane_id) else {
            return;
        };
        if chat.press_text(spot, shift, count) {
            self.ui.mouse.grab = Some(Grab::Text(Owner::Chat(pane_id.to_owned(), None)));
        }
    }

    /// The pointer moved to `pos` holding a press on a chat's words: the
    /// selection reaches the char nearest it in view. Past the list's top
    /// or bottom the list scrolls on (`chat_text_edge_tick`).
    pub(crate) fn chat_text_drag(&mut self, pos: Point<f64, Logical>) {
        let Some(Grab::Text(Owner::Chat(pane_id, _))) = self.ui.mouse.grab.clone() else {
            return;
        };
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| *p == pane_id)
        else {
            self.ui.mouse.grab = None;
            return;
        };
        let Some(layout) = self.chat_drawn(view.rect) else {
            return;
        };
        let list = layout.list;
        let mut at = pos;
        at.y = at.y.clamp(
            f64::from(list.loc.y),
            f64::from(list.loc.y + list.size.h - 1),
        );
        let Some(spot) = layout.text_at(at, true) else {
            return;
        };
        let Some(said) = layout.line_text(spot.line) else {
            return;
        };
        if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id)
            && let (Some(pick), Some(by)) = (chat.pick.as_mut(), chat.pick_by)
        {
            crate::features::page_text::drag_pick(pick, by, spot, said);
        }
    }

    /// The press selecting pane `pane_id`'s chat's words is let go: a
    /// click that went nowhere selects nothing.
    pub(crate) fn chat_text_release(&mut self, pane_id: &str) {
        if let Some(chat) = chat_mut(&mut self.workspaces, pane_id)
            && chat.pick.as_ref().is_some_and(|p| p.anchor == p.cursor)
        {
            (chat.pick, chat.pick_by) = (None, None);
        }
    }

    /// Every frame: a press selecting a chat's words held past its list's
    /// top or bottom scrolls it on that way, faster the further past, and
    /// the selection with it. Whether it is past. Lays out: it runs
    /// before a frame, for scroll bounds.
    pub(crate) fn chat_text_edge_tick(&mut self, now: Instant) -> bool {
        let Some(Grab::Text(Owner::Chat(pane_id, _))) = self.ui.mouse.grab.clone() else {
            return false;
        };
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| *p == pane_id)
        else {
            return false;
        };
        let layout = chrome::chat_layout(&view);
        let (top, bottom) = (
            f64::from(layout.list.loc.y),
            f64::from(layout.list.loc.y + layout.list.size.h),
        );
        let edge = match self.ui.mouse.pos.y {
            y if y < top => y - top,
            y if y > bottom => y - bottom,
            _ => 0.0,
        };
        let Some(held) = self.ui.mouse.grab.as_mut().and_then(Grab::edge) else {
            return false;
        };
        let by = crate::ui::scrolling::edge_steps(held, now, edge);
        if by != 0 {
            let max = chat_bounds(&layout).max;
            let to = (view.top + (by * i64::from(chrome::body_line())) as f64).clamp(0.0, max);
            if to != view.top {
                self.chat_scroll_to(&pane_id, Some(to));
                self.chat_text_drag(self.ui.mouse.pos);
            }
        }
        edge != 0.0
    }

    /// A key for the words selected in the focused chat: Ctrl+C and `y`
    /// copy them, Esc lets them go (`page_text::PICK_KEYS`). False when
    /// none are selected or the key isn't one of those.
    fn chat_pick_key(&mut self, pane_id: &str, mods: &ModifiersState, sym: Keysym) -> bool {
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| p == pane_id)
        else {
            return false;
        };
        if view.pick.is_none() || view.focus != ChatFocus::List {
            return false;
        }
        let picked = (self.chat_drawn(view.rect)).and_then(|l| l.picked_text(view.pick.as_ref()));
        let ctx = crate::features::page_text::PickCtx {
            picked: picked.is_some(),
            search: false,
        };
        match key_table::press(crate::features::page_text::PICK_KEYS, &ctx, mods, sym) {
            Some(crate::features::page_text::PickKey::Copy) => {
                if let Some(text) = picked {
                    let note = crate::features::page_text::copied_note(&text);
                    self.copy_text(text);
                    self.show_success(note);
                }
                true
            }
            Some(crate::features::page_text::PickKey::Unselect) => {
                if let Some(chat) = chat_mut(&mut self.workspaces, pane_id) {
                    (chat.pick, chat.pick_by) = (None, None);
                }
                true
            }
            _ => false,
        }
    }

    /// The pointer moved to `pos` holding a chat's scrollbar: its list
    /// stands where the pointer is along it.
    pub(crate) fn chat_drag(&mut self, pos: Point<f64, Logical>) {
        let Some(Grab::ChatBar(pane_id)) = self.ui.mouse.grab.clone() else {
            return;
        };
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| *p == pane_id)
        else {
            self.ui.mouse.grab = None;
            return;
        };
        let Some(layout) = self.chat_drawn(view.rect) else {
            return;
        };
        let b = chat_bounds(&layout);
        let list = layout.list;
        let along = (pos.y - f64::from(list.loc.y)) / f64::from(list.size.h.max(1));
        let top = along.clamp(0.0, 1.0) * b.max;
        self.chat_scroll_to(&pane_id, (top < b.max).then_some(top));
    }

    /// The list of pane `pane_id`'s chat scrolled for its picked item to
    /// show, when the keys moved it from `was`. Lays out: scrolling into
    /// view after a key.
    fn chat_show_picked(&mut self, pane_id: &str, was: Option<usize>) {
        let Some((_, _, view)) = (self.chat_places().into_iter()).find(|(_, p, _)| p == pane_id)
        else {
            return;
        };
        let Some(i) = view.picked.filter(|_| view.picked != was) else {
            return;
        };
        let Some((y, h)) = chrome::chat_item_span(&view, i) else {
            return;
        };
        // Above, it shows under the bar of the user's words.
        let room = chrome::chat_pin_room(&view, i);
        let (y, h, shown) = (
            f64::from(y - room),
            f64::from(h + room),
            f64::from(chrome::chat_layout(&view).list.size.h),
        );
        let to = match () {
            _ if y < view.top => y,
            _ if y + h > view.top + shown => (y + h - shown).min(y),
            _ => return,
        };
        self.chat_scroll_to(pane_id, Some(to));
    }

    /// The wheel or fingers moved over a chat at `pos`: its list moves, and
    /// stops following new items once moved up. Whether a chat was there.
    /// Lays out for its scroll bounds.
    pub(crate) fn chat_scroll(&mut self, pos: Point<f64, Logical>, motion: Option<Motion>) -> bool {
        let Some((_, pane_id, view)) = self.chat_place_at(pos) else {
            return false;
        };
        let Some(motion) = motion else {
            return true;
        };
        let b = chat_bounds(&chrome::chat_layout(&view));
        if let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) {
            chat.wheel(motion, Instant::now(), b);
        }
        true
    }

    /// Move each chat shown on to `now`: one following new items stands at
    /// its bottom; one scrolled back to its bottom follows them again.
    /// Lays out: it runs before a frame, for scroll bounds.
    pub(crate) fn chat_scroll_tick(&mut self, now: Instant) {
        let mut at_top = Vec::new();
        for (_, pane_id, view) in self.chat_places() {
            let b = chat_bounds(&chrome::chat_layout(&view));
            let Some(chat) = chat_mut(&mut self.workspaces, &pane_id) else {
                continue;
            };
            if chat.scroll_tick(now, b, || chrome::chat_pin_full(&view)) {
                at_top.push(pane_id);
            }
        }
        for pane_id in at_top {
            self.chat_earlier(&pane_id);
        }
    }
}

impl crate::overlay::Popup for ChatPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts {
            name: "the chat",
            class: crate::overlay::Class::Inline,
            grabs: false,
            keys: crate::overlay::Keys::AfterPrefix,
            over: crate::overlay::Over::Everything,
            toggled_by: None,
            outside: crate::overlay::Outside::Nothing,
            field: true,
            all_buttons: false,
        }
    }

    fn is_open(&self, g: &Gerdr) -> bool {
        g.focused_chat().is_some()
    }

    /// The chat takes its presses and wheel in the panes' own way (see
    /// `chat_press`, `chat_scroll`), not as a popup.
    fn covers(&self, _g: &Gerdr, _pos: Point<f64, Logical>) -> bool {
        false
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        g.chat_key(mods, sym, typed);
        None
    }

    fn field_spot(&self, g: &Gerdr) -> Option<FieldSpot> {
        g.chat_field_spot()
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.chat_field_mut()
    }

    /// Its reply box holds lines wrapped to it.
    fn field_wraps(&self, _g: &Gerdr) -> bool {
        true
    }
}

fn press_hit(
    chat: &mut PaneChat,
    hit: ChatHit,
    view: &ChatView,
    layout: &ChatLayout,
) -> Option<ChatDo> {
    if !matches!(hit, ChatHit::Item(_)) {
        (chat.pick, chat.pick_by) = (None, None);
    }
    match hit {
        ChatHit::Item(i) => {
            chat.picked = Some(i);
            chat.focus = ChatFocus::List;
        }
        ChatHit::Fold(i) => {
            chat.picked = Some(i);
            let row = rows(&chat.items, &chat.unfolded).get(i).cloned();
            if let Some(id) = row.and_then(|row| row.fold_key(&chat.items))
                && !chat.unfolded.remove(&id)
            {
                chat.unfolded.insert(id);
            }
        }
        ChatHit::ShowAll(i) => {
            chat.picked = Some(i);
            let shown = rows(&chat.items, &chat.unfolded);
            if let Some(id) = shown.get(i).and_then(|row| row.fold_key(&chat.items)) {
                chat.unfolded.insert(chrome::whole_key(&id));
                chat.unfolded.insert(id);
            }
        }
        ChatHit::Path(i) => return Some(ChatDo::OpenPath(i)),
        ChatHit::CopyCode(item, k) => return layout.code(item, k).map(ChatDo::CopyCode),
        ChatHit::Link(item, k) => return layout.link(item, k).map(ChatDo::OpenLink),
        ChatHit::Earlier => return Some(ChatDo::Earlier),
        ChatHit::Key(key) => return Some(ChatDo::WaitKey(key)),
        ChatHit::Composer => {
            chat.focus = ChatFocus::Composer;
            return Some(ChatDo::Field);
        }
        ChatHit::Command(i) if chat.slash.as_ref().is_some_and(|s| s.files.is_some()) => {
            attach_from_menu(chat, i);
        }
        ChatHit::Attach => return Some(ChatDo::PickFiles),
        ChatHit::Attached(i) => {
            if i < chat.attached.len() {
                chat.attached.remove(i);
            }
        }
        ChatHit::Command(i) => {
            let line = (chat.slash.as_ref())
                .and_then(|slash| slash.shown.get(i).map(|c| slash.all[*c].line()));
            if let Some(line) = line {
                chat.draft.set(&format!("{line} "));
                chat.focus = ChatFocus::Composer;
                chat.slash = None;
            }
        }
        ChatHit::Send if view.held => return Some(ChatDo::TakeBack),
        ChatHit::Send => return Some(ChatDo::Send),
        ChatHit::SendMore => return Some(ChatDo::SendMenu),
        ChatHit::Bottom => return Some(ChatDo::Bottom),
        ChatHit::Pinned(i) => {
            chat.picked = Some(i);
            chat.focus = ChatFocus::List;
            let to = chrome::chat_item_span(view, i).map_or(0, |(y, _)| y);
            return Some(ChatDo::ScrollTo(f64::from(to)));
        }
        ChatHit::Mode(i) => return view.modes.get(i).cloned().map(ChatDo::PickMode),
        ChatHit::Model => return Some(ChatDo::PickModel),
        ChatHit::Effort => return Some(ChatDo::PickEffort),
        ChatHit::Compact => return Some(ChatDo::Compact),
        ChatHit::AutoApprove => return Some(ChatDo::AutoApprove),
        ChatHit::Sides => return Some(ChatDo::Sides),
        ChatHit::Side(n) => return Some(ChatDo::ShowSide(n)),
        ChatHit::Answer(reply) => return Some(ChatDo::Answer(reply)),
        ChatHit::AskMore => return Some(ChatDo::Choices),
        ChatHit::Card(hit) => {
            let answers = card_press(chat, view.ask.as_ref(), hit);
            if hit == CardHit::Other {
                return Some(ChatDo::Field);
            }
            return answers.filter(|act| matches!(act, ChatDo::Answers(_)));
        }
        ChatHit::AskFold => {
            if let Some(ask) = &view.ask {
                let key = chrome::ask_key(&ask.ask);
                if !chat.unfolded.remove(&key) {
                    chat.unfolded.insert(key);
                }
            }
        }
        ChatHit::AskPlan => {
            let i = show_plan(chat, view.ask.as_ref())?;
            let to = chrome::chat_item_span(view, i).map_or(0, |(y, _)| y)
                - chrome::chat_pin_room(view, i);
            return Some(ChatDo::ScrollTo(f64::from(to)));
        }
        ChatHit::AskReview => {
            return Some(
                match crate::chat::plan_review::asked_plan(chat, view.ask.as_ref()) {
                    Some(item_id) => ChatDo::Review(item_id.to_owned()),
                    None => ChatDo::Warn("The plan isn't in the chat yet"),
                },
            );
        }
        ChatHit::ReviewPlan(i) => {
            chat.picked = Some(i);
            let shown = rows(&chat.items, &chat.unfolded);
            if let Some(Item::Plan { id, .. }) = shown.get(i).and_then(|row| row.item(&chat.items))
            {
                return Some(ChatDo::Review(id.clone()));
            }
        }
        ChatHit::ShowScreen => return Some(ChatDo::ShowScreen),
        // Pressed before, as its key.
        ChatHit::Hint(_) => {}
        ChatHit::Scrollbar => return Some(ChatDo::BarDrag),
    }
    None
}

/// Whether `over`, the overlay on top at a chat's middle, hides it: the
/// small ones that come and go over everything don't.
fn covers_chat(over: Option<crate::overlay::Overlay>) -> bool {
    use crate::overlay::Overlay;
    over.is_some_and(|o| !matches!(o, Overlay::Tooltip | Overlay::Toasts | Overlay::Help))
}

/// How a chat's list scrolls: in pixels, from its top to as far as its
/// items are higher than it.
fn chat_bounds(layout: &ChatLayout) -> Bounds {
    let view = f64::from(layout.list.size.h);
    Bounds {
        max: (f64::from(layout.content) - view).max(0.0),
        notch: NOTCH_PX,
        unit: 1.0,
        next: 1.0,
        prev: 1.0,
        view,
    }
}

/// The chat of herdr pane `pane_id`, among `workspaces`' panes and those
/// whose window is still to come.
pub(crate) fn chat_mut<'a>(
    workspaces: &'a mut [Workspace],
    pane_id: &str,
) -> Option<&'a mut PaneChat> {
    chats_mut(workspaces).find_map(|(id, chat)| (id == pane_id).then_some(chat))
}

/// The chat of pane `pane_id` among `workspaces`' panes and those whose
/// window is still to come.
pub(crate) fn chat_of<'a>(workspaces: &'a [Workspace], pane_id: &str) -> Option<&'a PaneChat> {
    let tabs = workspaces.iter().flat_map(|ws| &ws.tabs);
    tabs.flat_map(|tab| {
        let panes = (tab.panes.iter())
            .filter_map(|p| Some((p.herdr.as_ref()?.pane_id.as_str(), p.chat.as_deref()?)));
        let expected = (tab.expected.iter())
            .filter_map(|e| Some((e.herdr.as_ref()?.pane_id.as_str(), e.chat.as_deref()?)));
        panes.chain(expected)
    })
    .find_map(|(id, chat)| (id == pane_id).then_some(chat))
}

/// Every chat of `workspaces`, by herdr pane id.
fn chats_mut(workspaces: &mut [Workspace]) -> impl Iterator<Item = (&str, &mut PaneChat)> {
    workspaces
        .iter_mut()
        .flat_map(|ws| &mut ws.tabs)
        .flat_map(|tab| {
            let panes = (tab.panes.iter_mut())
                .filter_map(|p| Some((p.herdr.as_ref()?.pane_id.as_str(), p.chat.as_deref_mut()?)));
            let expected = (tab.expected.iter_mut())
                .filter_map(|e| Some((e.herdr.as_ref()?.pane_id.as_str(), e.chat.as_deref_mut()?)));
            panes.chain(expected)
        })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{user, with_items};
    use super::*;

    #[test]
    fn a_panel_over_a_chat_hides_it_but_toasts_and_help_dont() {
        use crate::overlay::Overlay;
        assert!(!covers_chat(None));
        assert!(covers_chat(Some(Overlay::Features)));
        assert!(covers_chat(Some(Overlay::Repos)));
        assert!(covers_chat(Some(Overlay::Confirm)));
        assert!(!covers_chat(Some(Overlay::Toasts)));
        assert!(!covers_chat(Some(Overlay::Help)));
        assert!(!covers_chat(Some(Overlay::Tooltip)));
    }

    #[test]
    fn a_press_changes_the_chat_or_says_what_gerdr_does() {
        let mut view = crate::chrome::test_chat_view();
        view.modes = vec!["Plan".into()];
        let layout = chrome::chat_layout(&view);
        let mut chat = with_items(vec![user("u1", "one"), user("u2", "two")]);
        chat.attached = vec!["a.txt".into()];
        let press = |chat: &mut PaneChat, hit| press_hit(chat, hit, &view, &layout);
        // In the chat itself: a fold opens and closes, a chip goes.
        assert_eq!(press(&mut chat, ChatHit::Fold(0)), None);
        assert!(chat.unfolded.contains("u1"));
        assert_eq!(chat.picked, Some(0));
        assert_eq!(press(&mut chat, ChatHit::Fold(0)), None);
        assert!(!chat.unfolded.contains("u1"));
        assert_eq!(press(&mut chat, ChatHit::Attached(0)), None);
        assert!(chat.attached.is_empty());
        // Asked of gerdr.
        assert_eq!(press(&mut chat, ChatHit::Composer), Some(ChatDo::Field));
        assert_eq!(chat.focus, ChatFocus::Composer);
        assert_eq!(press(&mut chat, ChatHit::Send), Some(ChatDo::Send));
        assert_eq!(press(&mut chat, ChatHit::Scrollbar), Some(ChatDo::BarDrag));
        assert_eq!(
            press(&mut chat, ChatHit::ShowScreen),
            Some(ChatDo::ShowScreen)
        );
        assert_eq!(
            press(&mut chat, ChatHit::Mode(0)),
            Some(ChatDo::PickMode("Plan".into()))
        );
        assert_eq!(press(&mut chat, ChatHit::Mode(1)), None);
        assert_eq!(
            press(&mut chat, ChatHit::Side(2)),
            Some(ChatDo::ShowSide(2))
        );
        assert_eq!(
            press(&mut chat, ChatHit::AskReview),
            Some(ChatDo::Warn("The plan isn't in the chat yet"))
        );
        // The bar of the user's words picks its item and scrolls to it.
        assert!(matches!(
            press(&mut chat, ChatHit::Pinned(1)),
            Some(ChatDo::ScrollTo(_))
        ));
        assert_eq!((chat.picked, chat.focus), (Some(1), ChatFocus::List));
    }
}

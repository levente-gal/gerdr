//! `Gerdr`'s side of the feature tab: pointer, menus, scrolling, its view and sidebar rows.

use super::*;
use crate::features::stages::agents::PickKind;

impl Gerdr {
    /// The feature tab as the last frame drew it, while it shows: its
    /// view (no hover) and layout, what a press or the pointer is on.
    pub(crate) fn feature_tab_drawn(
        &self,
    ) -> Option<(chrome::FeatureTabView, chrome::FeatureTabLayout)> {
        self.ui.overlays.feature_tab.panel.as_ref()?;
        self.chrome.drawn().features.clone()
    }

    /// The feature tab's view and its layout in the tab's area, as the
    /// next frame will lay it out: for keys and scrolling, before it is
    /// drawn.
    pub(crate) fn feature_tab_parts(
        &self,
    ) -> Option<(chrome::FeatureTabView, chrome::FeatureTabLayout)> {
        let view = self.feature_tab_view()?;
        let layout = chrome::feature_tab_layout(&view, self.content_rect());
        Some((view, layout))
    }

    /// What is at `pos` on the feature tab.
    fn feature_tab_hit(&self, pos: Point<f64, Logical>) -> Option<FeatureTabHit> {
        let (view, layout) = self.feature_tab_drawn()?;
        layout.hit(&view, pos.to_i32_round())
    }

    /// Whether a press of `hit` at `pos` is the second of a double click on
    /// the page's bar, there on another button than the first press took:
    /// the bar's buttons change under the pointer as the page does, and
    /// that one was not aimed at. Any other press of the bar is kept as the
    /// last one.
    fn bar_press_again(&mut self, hit: FeatureTabHit, pos: Point<f64, Logical>) -> bool {
        let label = self.feature_tab_drawn().and_then(|(view, layout)| {
            let at = pos.to_i32_round();
            match hit {
                FeatureTabHit::PageButton(i) => (layout.bar_buttons.iter())
                    .any(|(b, r)| *b == i && r.contains(at))
                    .then(|| view.page.buttons.get(i).map(|b| b.label.clone()))?,
                FeatureTabHit::ReviewButton(i) => {
                    Some(view.review_switch?.buttons.get(i)?.label.clone())
                }
                _ => None,
            }
        });
        let (Some(label), Some(panel)) = (label, self.ui.overlays.feature_tab.panel.as_mut())
        else {
            return false;
        };
        panel.press_bar(pos, label)
    }

    /// What a click on `hit` of `feature`'s tab needs to know that the
    /// panel doesn't hold (`FeaturePanel::click`).
    fn click_facts(&self, feature: &Feature, hit: FeatureTabHit, ctx: RowCtx) -> ClickFacts {
        let mut facts = ClickFacts::default();
        let key = (feature.project.clone(), feature.slug.clone());
        let probe = (self.engine.view.features.probes.get(&key)).and_then(|p| p.last.as_ref());
        let drawn_cards = || {
            (self.feature_tab_drawn()).map_or_else(Vec::new, |(view, _)| {
                (view.page.sections.into_iter())
                    .filter_map(|s| match s {
                        PageSection::Finding(card) => Some(card),
                        _ => None,
                    })
                    .collect()
            })
        };
        match hit {
            FeatureTabHit::Fold(_) => {
                facts.cards = drawn_cards();
                facts.rows_open = (self.criterion_rows(feature).iter())
                    .map(|r| r.open)
                    .collect();
            }
            FeatureTabHit::Jump(_) | FeatureTabHit::Finding(_) => {
                facts.notes = notes_of(probe).to_vec();
            }
            FeatureTabHit::Prev | FeatureTabHit::Next => {
                facts.slugs = self.listed_slugs(&feature.project);
            }
            FeatureTabHit::AgentPick(stage, _) => {
                let chips = self.chips_of(&feature.project, &feature.slug, stage);
                facts.chips = chips.into_iter().map(|c| c.name).collect();
            }
            FeatureTabHit::Running(_) | FeatureTabHit::RunningButton(..) => {
                let (rows, _) =
                    self.engine
                        .running_of(&feature.project, &feature.slug, &feature.title);
                facts.running = rows.into_iter().map(|(row, job)| (row.node, job)).collect();
            }
            FeatureTabHit::ShipRoute(..) | FeatureTabHit::ShipRow(_) => {
                facts.ship = ship_rows(feature, probe);
            }
            FeatureTabHit::PageButton(_) => {
                facts.cards = drawn_cards();
                if let Some(panel) = self.ui.overlays.feature_tab.panel.as_ref() {
                    let stage = panel.page_stage(feature);
                    let actions = self.page_button_actions(feature, stage, ctx);
                    facts.actions = actions.into_iter().map(|(_, o)| o).collect();
                }
            }
            _ => {}
        }
        facts
    }

    /// A left click in the feature tab: a stage's node shows its page, a
    /// repository takes the keyboard, a button does what it says.
    pub fn feature_panel_click(&mut self, pos: Point<f64, Logical>) {
        let Some(feature) = self
            .ui
            .overlays
            .feature_tab
            .panel_feature(&self.engine.view.features)
            .cloned()
        else {
            return;
        };
        // A press on the header or the rail: the page it leaves on has the
        // keys, the review if that is what shows.
        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
            panel.keys_to_review();
        }
        let ctx = self.row_ctx(&feature);
        let Some(hit) = self.feature_tab_hit(pos) else {
            return;
        };
        if self.bar_press_again(hit, pos) {
            return;
        }
        // A card selected opens, and the one left closes: the card clicked
        // stays under the pointer.
        let top = |this: &Self, i: usize| {
            let (_, layout) = this.feature_tab_parts()?;
            Some(layout.finding_cards.get(i)?.loc.y)
        };
        let before = match hit {
            FeatureTabHit::Finding(i) => top(self, i),
            _ => None,
        };
        let facts = self.click_facts(&feature, hit, ctx);
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return;
        };
        let (outcome, effects) = panel.click(hit, &feature, facts);
        for effect in &effects {
            match effect {
                TabEffect::Search(part) => self.page_search_click(*part),
                TabEffect::ReviewButton(i) => {
                    let button = (self.feature_tab_drawn())
                        .and_then(|(view, _)| Some(view.review_switch?.buttons.get(*i)?.button));
                    if let Some(button) = button {
                        let hit = chrome::ReposHit::Button(button);
                        self.worktree_diff_hit(
                            hit,
                            crate::git::worktrees::diff::DiffClick::default(),
                        );
                    }
                }
                TabEffect::Copy(k) => {
                    let text = (self.feature_tab_drawn())
                        .and_then(|(_, layout)| layout.code_text(*k).map(str::to_owned));
                    if let Some(text) = text {
                        let note = crate::features::page_text::copied_note(&text);
                        self.copy_text(text);
                        self.show_success(note);
                    }
                }
                TabEffect::PressHint(i) => {
                    let keys = (self.feature_tab_view()).and_then(|v| v.hints.get(*i).cloned());
                    if let Some((keys, _)) = keys {
                        self.press_hint(crate::overlay::Overlay::Features, &keys, pos);
                    }
                }
                TabEffect::OpenMenu => self.open_feature_menu(&feature, ctx),
                TabEffect::FindSources => self.find_repo_sources(),
                TabEffect::RevealFinding => {
                    self.sync_feature_page();
                    self.reveal_feature_finding();
                }
            }
        }
        if effects.iter().any(TabEffect::ends) {
            return;
        }
        if let FeatureTabHit::Finding(i) = hit
            && let (Some(before), Some(after)) = (before, top(self, i))
            && before != after
        {
            self.shift_feature_page(f64::from(after - before));
        }
        self.sync_feature_page();
        // A note being written: a click in it goes on writing, as does its own
        // card's button; one anywhere else keeps it first, and if it can't be
        // kept yet it waits.
        if self.writing_criterion_note() {
            // Its own Save and Discard act on it as they say.
            if let Some(o @ (PanelOutcome::NoteSave | PanelOutcome::NoteDiscard)) = &outcome {
                return self.apply_feature_panel(o.clone());
            }
            let spot = (self.feature_tab_view())
                .zip(self.feature_tab_drawn())
                .and_then(|(view, (_, layout))| {
                    chrome::feature_tab_field(&view, &layout, self.scale())
                });
            let in_it = spot.is_some_and(|field| field.area.to_f64().contains(pos));
            let at = (self.ui.overlays.feature_tab.panel.as_ref())
                .and_then(|p| p.note.as_ref().map(|n| &n.0));
            let own = (outcome.as_ref())
                .zip(at)
                .is_some_and(|(o, at)| note_owns(o, at));
            let picked = (self.ui.overlays.feature_tab.panel.as_ref()).map(|p| p.finding);
            if in_it || own || !self.keep_criterion_note() {
                return;
            }
            // Keeping it selects its card: the click was for another.
            if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut()
                && matches!(hit, FeatureTabHit::Finding(_))
                && let Some(picked) = picked
            {
                panel.keep_card(picked);
            }
        }
        if let Some(outcome) = outcome {
            self.apply_feature_panel(outcome);
        }
        self.see_selected_criterion();
    }

    /// Finding `id` of the page's stage has the keyboard, and shows.
    pub(crate) fn select_panel_finding(&mut self, id: &str) {
        self.select_panel_item(ItemOf::Finding, id);
    }

    /// Item `id` of kind `of` on the page's stage has the keyboard, and
    /// shows.
    pub(crate) fn select_panel_item(&mut self, of: ItemOf, id: &str) {
        let at = self
            .ui
            .overlays
            .feature_tab
            .with_review_cards(&self.engine.view.features, |cards, _| {
                (cards.iter()).position(|c| c.item().is_some_and(|i| i.of() == of && i.id() == id))
            })
            .flatten();
        if let Some(at) = at {
            self.select_criterion(at);
        }
    }

    pub(crate) fn sent_notes(&self, project: &str, slug: &str) -> Vec<Comment> {
        self.engine.view.features.sent_notes(project, slug)
    }

    /// The comments feature `slug`'s diff holds are `notes` now, without
    /// waiting for its next probe.
    pub(crate) fn notes_are(&mut self, project: &str, slug: &str, notes: Vec<Comment>) {
        let key = (project.to_owned(), slug.to_owned());
        if let Some(counts) = self.code_reviews.get_mut(&key) {
            counts.comments = notes.len();
        }
        let last = (self.engine.view.features.probes.get_mut(&key)).and_then(|p| p.last.as_mut());
        if let Some(probe) = last {
            probe.docs.comments = notes.len();
            // Those that went to Build stay, after them.
            let sent = probe
                .docs
                .notes
                .iter()
                .filter(|c| c.flag.is_some())
                .cloned();
            let sent: Vec<Comment> = sent.collect();
            probe.docs.notes = notes;
            probe.docs.notes.extend(sent);
        }
    }

    pub(crate) fn selected_review_card(&self) -> Option<CardId> {
        self.ui
            .overlays
            .feature_tab
            .selected_review_card(&self.engine.view.features)
    }

    pub(crate) fn reselect_review_card(&mut self, id: Option<CardId>) {
        self.ui
            .overlays
            .feature_tab
            .reselect_review_card(&self.engine.view.features, id)
    }

    /// The card the keyboard goes to once item `id` of kind `of`, left to
    /// decide, is decided: the next one left to decide, coming round, else
    /// that card itself, which moves among the decided. Read before the
    /// decision changes the list.
    pub(crate) fn after_decided_card(&self, of: ItemOf, id: &str) -> Option<CardId> {
        self.ui
            .overlays
            .feature_tab
            .with_review_cards(&self.engine.view.features, |cards, _| {
                let at = (cards.iter())
                    .position(|c| c.item().is_some_and(|i| i.of() == of && i.id() == id))?;
                Some(cards[next_open_card(cards, at)].id())
            })
            .flatten()
    }

    /// The keyboard goes to card `next` (`after_decided_card`) once its list
    /// changed, in view.
    pub(crate) fn go_to_decided_card(&mut self, next: Option<CardId>) {
        if next.is_some() {
            self.reselect_review_card(next);
            self.sync_feature_page();
            self.reveal_feature_finding();
        }
    }

    /// Scroll the feature tab's page `by` further, within what it can.
    fn shift_feature_page(&mut self, by: f64) {
        let Some((_, layout)) = self.feature_tab_parts() else {
            return;
        };
        let room = f64::from(layout.scroll_room(TabColumn::Page));
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return;
        };
        panel.jump_by(TabColumn::Page, by, room);
    }

    /// The header's `⋯` menu: the page's rare buttons (`StagePage::menu`), then
    /// what acts on the feature as a whole, removing it last.
    /// The key of the `⋯` menu's row asking `outcome`, shown at its right:
    /// the tab's key asking it now, as on the rail.
    fn menu_chord(
        &self,
        feature: &Feature,
        ctx: RowCtx,
        outcome: &PanelOutcome,
    ) -> Option<&'static str> {
        if *outcome == PanelOutcome::Stats {
            // The prefix's key (`keys::ACTIONS`), not the tab's.
            return Some("Prefix, then U");
        }
        let panel = self.ui.overlays.feature_tab.panel.as_ref()?;
        let slugs = self.listed_slugs(&panel.project);
        let plan = self.planned_checks(feature);
        let key = (feature.project.clone(), feature.slug.clone());
        let probe = (self.engine.view.features.probes.get(&key)).and_then(|p| p.last.as_ref());
        let ships = ship_rows(feature, probe);
        let stage = panel.page_stage(feature);
        let notes = notes_of(probe);
        let t = keys::TabCtx::new(
            panel, feature, stage, &slugs, ctx, &plan, &ships, notes, None,
        );
        t.on_rail().chord_of(outcome)
    }

    pub(super) fn open_feature_menu(&mut self, feature: &Feature, ctx: RowCtx) {
        use crate::ui::menu::{MenuAction, MenuItem, MenuSpec};
        let Some((view, layout)) = self.feature_tab_parts() else {
            return;
        };
        let Some(anchor) = layout.buttons.first().copied() else {
            return;
        };
        let item = |label: &str, outcome: PanelOutcome| {
            MenuItem::new(label, MenuAction::FeatureOutcome(Box::new(outcome)))
        };
        let mut items = Vec::new();
        let stage = (self.ui.overlays.feature_tab.panel.as_ref()).map(|p| p.page_stage(feature));
        let actions = stage.map_or_else(Vec::new, |stage| {
            self.page_button_actions(feature, stage, ctx)
        });
        let menu_key = |outcome: &PanelOutcome| self.menu_chord(feature, ctx, outcome);
        for i in &view.page.menu {
            if let (Some(b), Some((_, outcome))) = (view.page.buttons.get(*i), actions.get(*i)) {
                let on = b.style != ButtonStyle::Off;
                let mut row = item(&b.label, outcome.clone()).enabled(on);
                if let Some(key) = menu_key(outcome) {
                    row = row.hint(key);
                }
                items.push(row);
            }
        }
        if !view.remove.is_empty() {
            let outcomes = [
                PanelOutcome::Open(feature.dir.clone()),
                PanelOutcome::CopyPath,
                PanelOutcome::Stats,
                PanelOutcome::New,
                PanelOutcome::Remove,
            ];
            let last = chrome::FEATURE_BUTTONS.len();
            let labels = chrome::FEATURE_BUTTONS.iter().copied().chain([view.remove]);
            for (i, (label, o)) in labels.zip(outcomes).enumerate() {
                // A rule sets the page's rows apart, and the one removing
                // the feature from those that only open something.
                if (i == 0 && !items.is_empty()) || i == last {
                    items.push(MenuItem::note(""));
                }
                let key = menu_key(&o);
                let mut row = item(label, o);
                if let Some(key) = key {
                    row = row.hint(key);
                }
                // Abandon loses work; removing a shipped feature's
                // worktrees doesn't, so that row is plain.
                if i == last && label == "Abandon" {
                    row = row.danger();
                }
                items.push(row);
            }
        }
        if !items.is_empty() {
            self.open_menu(MenuSpec { anchor, items });
        }
    }

    /// The pointer moved while the feature tab shows: what is under it
    /// lights up, and a stage's node tells what is done in it.
    /// The buttons of `stage`'s page of `feature`, in the order the page
    /// lays them out, with what each asks.
    pub(super) fn page_button_actions(
        &self,
        feature: &Feature,
        stage: Stage,
        ctx: RowCtx,
    ) -> Vec<(PageButton, PanelOutcome)> {
        let plan = self.planned_checks(feature);
        let rows = self.criterion_rows(feature);
        let key = (feature.project.clone(), feature.slug.clone());
        let probe = (self.engine.view.features.probes.get(&key)).and_then(|p| p.last.as_ref());
        let notes = notes_of(probe);
        let mut actions = stage_actions(feature, stage, ctx, &plan, &rows, notes);
        actions.retain(|(_, o)| !undoes_merged(o, probe));
        actions.extend(round_plan_actions(feature, stage, probe));
        let place = self.place_label(feature, stage);
        let fix_place = self.place_label(feature, Stage::Build);
        actions.extend(agent_card_actions(
            feature,
            stage,
            ctx,
            place.as_deref(),
            fix_place.as_deref(),
        ));
        with_pull_actions(&mut actions, feature, stage, ctx, probe);
        let writing = (self.ui.overlays.feature_tab.panel.as_ref())
            .is_some_and(|p| p.note.is_some() && !p.keys);
        actions.extend(editing_actions(writing));
        actions
    }

    /// What page button `i` of Ship's page does and its key, while a key
    /// presses it as things stand.
    fn ship_button_tip(&self, i: usize) -> Option<String> {
        let panel = self.ui.overlays.feature_tab.panel.as_ref()?;
        let feature = self.feature(&panel.project, &panel.slug)?;
        if panel.keys || panel.page_stage(feature) != Stage::Ship {
            return None;
        }
        let ctx = self.row_ctx(feature);
        let outcome = self
            .page_button_actions(feature, Stage::Ship, ctx)
            .get(i)?
            .1
            .clone();
        let key = (feature.project.clone(), feature.slug.clone());
        let probe = (self.engine.view.features.probes.get(&key)).and_then(|p| p.last.as_ref());
        let repo = ship_row_repo(panel, &ship_rows(feature, probe));
        let keys = ship_keys(feature, ctx, probe, repo.as_deref());
        let key = keys.into_iter().find(|k| k.outcome == outcome)?;
        let mut what = key.what.chars();
        let first = what.next()?.to_uppercase();
        Some(format!("{}{} ({})", first, what.as_str(), key.chord))
    }

    pub fn feature_panel_hover(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        if let Some(wd) = self.inline_wd_mut() {
            wd.hover = None;
        }
        let (view, layout) = self.feature_tab_drawn()?;
        let hit = layout.hit(&view, pos.to_i32_round());
        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
            panel.hover(hit);
        }
        let hit = hit?;
        let spot = tip_spot(hit, &view, &layout, pos.to_i32_round())?;
        let panel = self.ui.overlays.feature_tab.panel.as_ref()?;
        let feature = self
            .ui
            .overlays
            .feature_tab
            .panel_feature(&self.engine.view.features)?;
        let rows = match hit {
            FeatureTabHit::Shot(..) | FeatureTabHit::Fold(_) => self.criterion_rows(feature),
            _ => Vec::new(),
        };
        let ship = || match hit {
            FeatureTabHit::PageButton(i) => self.ship_button_tip(i),
            _ => None,
        };
        let text = panel.tip(hit, feature, &view, &rows, ship)?;
        Some(Tooltip::new(&text, spot))
    }

    /// Whether something that acts is at `pos` on the feature tab: the
    /// pointer is a hand over it.
    pub fn feature_tab_control_at(&self, pos: Point<f64, Logical>) -> bool {
        !matches!(
            self.feature_tab_hit(pos),
            None | Some(
                FeatureTabHit::Tab
                    | FeatureTabHit::Column(_)
                    | FeatureTabHit::AgentPickOff(..)
                    | FeatureTabHit::Finding(_)
            )
        )
    }

    /// The column of the feature tab at `pos`, as laid out now, and what
    /// it scrolls within.
    fn feature_tab_column(&self, pos: Point<f64, Logical>) -> Option<(TabColumn, Bounds)> {
        let (_, layout) = self.feature_tab_drawn()?;
        let col = layout.column_at(pos.to_i32_round())?;
        Some((col, tab_bounds(&layout, col)))
    }

    /// The wheel or the touchpad over the feature tab: the column under
    /// the pointer moves.
    /// Over the narrow tab's row of repository chips, the wheel steps
    /// through the repositories instead. What is under the pointer is
    /// found again once the column stops (see `tick_scrolls`).
    pub fn feature_panel_scroll(&mut self, motion: Motion) {
        self.sync_feature_page();
        let pos = self.ui.mouse.pos.to_i32_round();
        let on_strip = (self.feature_tab_drawn()).is_some_and(|(_, l)| {
            l.columns[TabColumn::Repos as usize].is_none() && l.strip.contains(pos)
        });
        if on_strip {
            return self.feature_strip_scroll(motion);
        }
        if let Some((col, bounds)) = self.feature_tab_column(self.ui.mouse.pos)
            && let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut()
        {
            panel.scroll_by(col, motion, bounds);
        }
        // What is under the pointer is found again now, and once the
        // column stops (see `tick_scrolls`): a tooltip left goes.
        self.ui.mouse.scrolling = true;
        let time = self.start_time.elapsed().as_millis() as u32;
        self.pointer_moved(self.ui.mouse.pos, time);
    }

    /// The wheel over the narrow tab's repository chips: the next one down
    /// (or up) takes the keyboard.
    fn feature_strip_scroll(&mut self, motion: Motion) {
        let sources =
            (self.ui.overlays.feature_tab.panel.as_ref()).map_or(&[][..], |p| p.sources.as_slice());
        let Some(repos) = self
            .ui
            .overlays
            .feature_tab
            .panel_feature(&self.engine.view.features)
            .map(|f| repo_entries(f, sources, false).len())
        else {
            return;
        };
        let rows = self.motion_rows(motion, TAB_NOTCH);
        if rows == 0 || repos == 0 {
            return;
        }
        if let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() {
            panel.select_row(strip_step(panel.repo, rows, repos));
        }
        let time = self.start_time.elapsed().as_millis() as u32;
        self.pointer_moved(self.ui.mouse.pos, time);
    }

    /// Move the feature tab's columns on to `now` if they move on their
    /// own; whether one still does.
    pub fn feature_tab_scroll_tick(&mut self, now: Instant) -> bool {
        // Every frame: a page shown afresh (picked, or the feature moved
        // on) starts at its top.
        self.sync_feature_page();
        let moving = (self.ui.overlays.feature_tab.panel.as_ref()).is_some_and(|p| {
            p.scroll
                .iter()
                .any(|s| s.moving(now) || s.overscroll() != 0.0)
        });
        if !moving {
            return false;
        }
        let Some((_, layout)) = self.feature_tab_parts() else {
            return false;
        };
        let Some(panel) = self.ui.overlays.feature_tab.panel.as_mut() else {
            return false;
        };
        panel.tick_scrolls(now, |col| tab_bounds(&layout, col))
    }

    pub fn feature_tab_stop_fling(&mut self) -> bool {
        self.ui.overlays.feature_tab.feature_tab_stop_fling()
    }

    /// The feature tab's view, while a feature's tab shows.
    pub fn feature_tab_view(&self) -> Option<chrome::FeatureTabView> {
        self.feature_tab_view_of(self.ui.overlays.feature_tab.panel.as_ref()?)
    }

    /// The feature tab `panel` would show: the open one, or one the phone
    /// view asks about (see `phone_page`).
    pub(crate) fn feature_tab_view_of(
        &self,
        panel: &FeaturePanel,
    ) -> Option<chrome::FeatureTabView> {
        let Some(feature) = self.feature(&panel.project, &panel.slug) else {
            return self.starting_view(&panel.project, &panel.slug);
        };
        let slugs = self.listed_slugs(&panel.project);
        let mine = || {
            (self.engine.all_busy()).filter(|b| b.project == panel.project && b.slug == panel.slug)
        };
        let busy: Vec<&str> = mine().filter_map(|b| b.repo.as_deref()).collect();
        let shipping = mine().any(|b| b.job == Job::Ship);
        let doing = |job: Job| mine().find(|b| b.job == job).map(|b| b.what.as_str());
        let key = (panel.project.clone(), panel.slug.clone());
        let probe = self
            .engine
            .view
            .features
            .probes
            .get(&key)
            .and_then(|p| p.last.as_ref());
        let now = feature::now();
        let current = feature.current().filter(|s| needs(*s).is_some());
        let run = current.and_then(|stage| Some((stage, feature.runs.get(&stage)?)));
        let agent_status =
            run.and_then(|(_, run)| self.engine.stage_run_state(&feature.project, run).0);
        let mut agent_read = false;
        let agent = run.map(|(stage, run)| {
            let watch_key = (panel.project.clone(), panel.slug.clone(), stage);
            let watch = self.engine.watch_view(&watch_key);
            let run = crate::features::stages::agents::as_read(feature, stage, run);
            agent_read = crate::features::stages::agents::gerdr_reads(watch.as_ref(), &run);
            crate::features::stages::agents::agent_line(
                &run,
                stage,
                agent_status,
                watch.as_ref(),
                now,
            )
        });
        let manual_counts = self.manual_counts(feature);
        let pane = run.and_then(|(_, run)| run.pane.as_deref());
        let tail = (self.desktop.tail.as_ref())
            .filter(|t| Some(t.pane.as_str()) == pane)
            .map_or(&[][..], |t| t.lines.as_slice());
        let state = PanelState {
            busy: &busy,
            names: self.engine.projects.names(feature),
            probe,
            fixes: self.settings.fixes,
            shipping,
            agent,
            agent_status,
            agent_standing: self.engine.agent_standing_of(feature),
            own_status: (feature.own_agents.iter())
                .filter_map(|a| {
                    let key = crate::agents::AgentKey::Herdr(a.pane.clone()?);
                    Some((a.n, self.engine.agent_key_state(&feature.project, &key).0))
                })
                .collect(),
            research_status: (feature.research.iter())
                .filter_map(|r| {
                    let key = crate::agents::AgentKey::Herdr(r.pane.clone()?);
                    Some((r.id, self.engine.agent_key_state(&feature.project, &key).0))
                })
                .collect(),
            resolving_status: (feature.shipping.resolving.as_ref())
                .and_then(|r| r.pane.clone())
                .map_or((None, false), |pane| {
                    self.engine
                        .agent_key_state(&feature.project, &crate::agents::AgentKey::Herdr(pane))
                }),
            agent_read,
            tail,
            ctx: self.row_ctx(feature),
            setup: doing(Job::Setup),
            sandbox: doing(Job::Sandbox),
            verify: doing(Job::Verify),
            plan: self.planned_checks(feature),
            check_tails: Some(&self.desktop.check_tails),
            code_review: self.code_review_line(&panel.project, &panel.slug),
            code_counts: self
                .code_reviews
                .get(&(panel.project.clone(), panel.slug.clone()))
                .copied(),
            picks: self.chips_of(&panel.project, &panel.slug, panel.page_stage(feature)),
            model: self
                .slot_of(
                    &panel.project,
                    &panel.slug,
                    panel.page_stage(feature),
                    PickKind::Model,
                )
                .map(|slot| model_label(slot.picked.as_deref())),
            fix_picks: match keys::fix_page(feature, panel.page_stage(feature)) {
                true => self.chips_of(&panel.project, &panel.slug, Stage::Build),
                false => Vec::new(),
            },
            fix_model: (self.slot_of(&panel.project, &panel.slug, Stage::Build, PickKind::Model))
                .filter(|_| keys::fix_page(feature, panel.page_stage(feature)))
                .map(|slot| model_label(slot.picked.as_deref())),
            effort: self
                .slot_of(
                    &panel.project,
                    &panel.slug,
                    panel.page_stage(feature),
                    PickKind::Effort,
                )
                .map(|slot| effort_label(slot.picked.as_deref())),
            fix_effort: (self.slot_of(&panel.project, &panel.slug, Stage::Build, PickKind::Effort))
                .filter(|_| keys::fix_page(feature, panel.page_stage(feature)))
                .map(|slot| effort_label(slot.picked.as_deref())),
            place: self.place_label(feature, panel.page_stage(feature)),
            machine_line: self.machine_line(feature, panel.page_stage(feature)),
            fix_place: self.place_label(feature, Stage::Build),
            fix_machine_line: self.machine_line(feature, Stage::Build),
            seen_note: self.seen_note(feature),
            setup_on: (feature.setup.as_ref())
                .and_then(|s| s.machine.as_deref())
                .map(|id| self.machine_name(id)),
            sandbox_seen: self.sandbox_seen(feature),
            sandbox_lan: self.sandbox_lan(&feature.project, &feature.slug),
            manual: manual_counts.map(crate::features::stages::manual_test::counts_text),
            criteria: self.criterion_rows(feature),
            manual_gate: manual_counts.map(manual_gate),
            rounds_open: panel.rounds_open.clone(),
            fix_rounds_flipped: panel.fix_rounds_flipped.clone(),
        };
        let mut view = tab_view(panel, feature, &slugs, &state, now);
        let (running, more) = self
            .engine
            .running_of(&panel.project, &panel.slug, &feature.title);
        view.running = running.into_iter().map(|(row, _)| row).collect();
        view.running_more = more;
        // Under a dialog or a panel the page takes no keys: its footer
        // offers none.
        if self.grabbing_overlay().is_some() {
            view.hints.clear();
        }
        // Page search counts what it finds with every card open, and opens
        // the one its match gone to is in.
        if !view.marks.needle.is_empty() {
            let mut open = view.clone();
            crate::features::page_search::open_every_card(&mut open);
            let layout = chrome::feature_tab_layout(&open, self.content_rect());
            let keys = chrome::match_keys(&layout.matches);
            if let (Some(bar), Some(search)) = (view.search.as_mut(), panel.search.as_ref()) {
                *bar = search.bar(&keys, panel.note.is_some());
            }
            crate::features::page_search::open_found_card(&mut view);
        }
        Some(view)
    }

    /// The sidebar's rows for the shown project's open features.
    pub fn feature_rows(&self) -> Vec<chrome::FeatureRowView> {
        self.sidebar_listed()
            .into_iter()
            .map(|f| chrome::FeatureRowView {
                title: self.row_title(f),
                card: self.feature_card(f),
            })
            .collect()
    }

    /// What `f`'s card says, on its row or its workspace's header.
    pub(crate) fn feature_card(&self, f: &Feature) -> chrome::FeatureCard {
        let mine = || {
            let busy = self.engine.all_busy();
            busy.filter(|b| b.project == f.project && b.slug == f.slug)
        };
        let doing = |job: Job| mine().find(|b| b.job == job).map(|b| b.what.as_str());
        let key = (f.project.clone(), f.slug.clone());
        let manual = self.manual_counts(f).map(manual_gate);
        let ctx = self.row_ctx(f);
        let machine = f.current().and_then(|stage| self.machine_line(f, stage));
        let line = LineState {
            machine,
            probe: (self.engine.view.features.probes.get(&key)).and_then(|p| p.last.as_ref()),
            shipping: mine().any(|b| b.job == Job::Ship),
            checks: ctx.checks,
            setup: doing(Job::Setup),
            verify: doing(Job::Verify),
            manual_gate: manual,
            code_counts: self.code_reviews.get(&key).copied(),
            agent: self.engine.agent_standing_of(f),
        };
        let gate = crate::features::stages::agents::gate_of(f, |_| manual).is_some();
        let busy = mine().next().is_some();
        let hold = CardHold { gate, busy };
        let back = rework(f, ctx);
        let (stage, text, tone) = card_status(f, &line, hold, back, feature::now());
        // What another machine writes says which, first as the end may not fit.
        let text = match f.writer.as_deref() {
            Some(id) => format!("{}: {text}", self.machine_name(id)),
            None => text,
        };
        // A review's CI is its Verify: its failing says so first.
        let text = match crate::features::status_lines::pr_ci_failed(f) {
            true => format!("CI failed \u{b7} {text}"),
            false => text,
        };
        chrome::FeatureCard {
            marks: (Stage::ALL.iter())
                .map(|s| node_mark(f, *s, ctx, &line))
                .collect(),
            stage,
            line: text,
            tone,
            gate,
            repos: f.repos.len(),
        }
    }

    /// A sidebar row's title for `f`: another project's feature (one
    /// spanning the shown project) says whose it is.
    pub(crate) fn row_title(&self, f: &Feature) -> String {
        if self.project.as_deref() == Some(f.project.as_str()) {
            return f.title.clone();
        }
        format!("{} \u{b7} in {}", f.title, self.home_name(f))
    }

    /// The name of `f`'s home project.
    pub(crate) fn home_name<'a>(&'a self, f: &'a Feature) -> &'a str {
        (self.engine.projects.project(&f.project)).map_or(f.project.as_str(), |p| &p.name)
    }

    /// Feature `i` of the sidebar's rows.
    pub fn sidebar_feature(&self, i: usize) -> Option<&Feature> {
        self.sidebar_listed().get(i).copied()
    }

    /// The features the sidebar's Features section lists, in order: the
    /// shown project's open ones with no workspace open (their own
    /// workspace's header shows them instead), then other projects' open
    /// features that span the shown project too.
    fn sidebar_listed(&self) -> Vec<&Feature> {
        let Some(project) = self.project.as_deref() else {
            return Vec::new();
        };
        let dirs: Vec<&Path> = self.workspaces.iter().map(|ws| ws.dir.as_path()).collect();
        let own = self
            .engine
            .view
            .features
            .all
            .get(project)
            .map(|all| sidebar_features(all));
        let mut features = own.unwrap_or_default();
        features.extend(sidebar_features(self.viewed_of(project)));
        let mut listed = crate::features::workspace::without_workspace(features, &dirs);
        listed.extend(
            linked_in(&self.engine.view.features.all, project)
                .into_iter()
                .map(|(_, f)| f),
        );
        listed
    }
}

/// Where the tooltip over `hit` of the feature tab, drawn as `view` laid
/// out as `layout`, points, the pointer at `at`: none where it has none.
fn tip_spot(
    hit: FeatureTabHit,
    view: &chrome::FeatureTabView,
    layout: &chrome::FeatureTabLayout,
    at: Point<i32, Logical>,
) -> Option<chrome::Rect> {
    let page_scroll = view.scroll[TabColumn::Page as usize].round() as i32;
    let scrolled = |mut spot: chrome::Rect, by: i32| {
        spot.loc.y -= by;
        spot
    };
    // On Code review's bar, unscrolled; else on the page.
    let on_bar = |stage: Stage| stage == Stage::Build && view.review_page;
    let point = smithay::utils::Rectangle::new(at, (1, 1).into());
    Some(match hit {
        FeatureTabHit::Node(i) => *layout.nodes.get(i)?,
        FeatureTabHit::Button(i) => *layout.buttons.get(i)?,
        FeatureTabHit::Jump(_)
        | FeatureTabHit::ShotDelete(..)
        | FeatureTabHit::Shot(..)
        | FeatureTabHit::Fold(_) => point,
        FeatureTabHit::Search(part) => layout.search_part(part)?,
        // On the page's bar, not scrolled; a card may show it too, so the
        // one under the pointer.
        FeatureTabHit::PageButton(i) => {
            let bar = (layout.bar_buttons.iter()).find(|(b, r)| *b == i && r.contains(at));
            match (bar, layout.page_buttons.get(i).copied().flatten()) {
                (Some((_, spot)), _) => *spot,
                (None, Some(spot)) => scrolled(spot, page_scroll),
                (None, None) => (layout.bar_buttons.iter().find(|(b, _)| *b == i))?.1,
            }
        }
        FeatureTabHit::ToggleRepos => layout.repos_toggle,
        FeatureTabHit::RepoButton(i, b) => {
            let by = view.scroll[TabColumn::Repos as usize].round() as i32;
            scrolled(*layout.repo_buttons.get(i)?.get(b)?, by)
        }
        FeatureTabHit::AgentPick(stage, i) | FeatureTabHit::AgentPickOff(stage, i) => {
            let bar = (layout.review_switch.as_ref())
                .and_then(|s| s.picks.as_ref())
                .filter(|_| on_bar(stage));
            match bar {
                Some((_, chips)) => *chips.get(i)?,
                None => {
                    let (_, _, chips) = layout.agent_picks.iter().find(|(s, ..)| *s == stage)?;
                    scrolled(*chips.get(i)?, page_scroll)
                }
            }
        }
        FeatureTabHit::AgentModel(stage) => {
            let bar = (layout.review_switch.as_ref()).and_then(|s| s.model);
            match bar.filter(|_| on_bar(stage)) {
                Some(spot) => spot,
                None => {
                    let (_, spot) = *layout.agent_model.iter().find(|(s, _)| *s == stage)?;
                    scrolled(spot, page_scroll)
                }
            }
        }
        FeatureTabHit::AgentEffort(stage) => {
            let bar = (layout.review_switch.as_ref()).and_then(|s| s.effort);
            match bar.filter(|_| on_bar(stage)) {
                Some(spot) => spot,
                None => {
                    let (_, spot) = *layout.agent_effort.iter().find(|(s, _)| *s == stage)?;
                    scrolled(spot, page_scroll)
                }
            }
        }
        FeatureTabHit::ReviewView(i) => *layout.review_switch.as_ref()?.segments.get(i)?,
        FeatureTabHit::ReviewButton(i) => (*layout.review_switch.as_ref()?.buttons.get(i)?)?,
        FeatureTabHit::MilestoneMode(i) => {
            let (_, segments) = layout.milestone_mode.as_ref()?;
            scrolled(*segments.get(i)?, page_scroll)
        }
        FeatureTabHit::ShipRoute(row, segment) => {
            let (_, _, segments) = (layout.ship.routes.iter()).find(|r| r.0 == row)?;
            scrolled(*segments.get(segment)?, page_scroll)
        }
        FeatureTabHit::Prev => layout.switch?.1,
        FeatureTabHit::Next => layout.switch?.2,
        _ => return None,
    })
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct FeaturesPopup;

impl crate::overlay::Popup for FeaturesPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::tab("the feature panel", true)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.feature_tab.panel.is_some())
    }

    /// It takes what lands in its tab.
    fn covers(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.content_rect().to_f64().contains(pos)
    }

    /// A click on the tab; on its page, a press on text selects from there.
    fn press(&self, g: &mut crate::Gerdr, pos: Point<f64, Logical>, _button: u32) {
        if g.starting_press(pos) {
            return;
        }
        g.feature_panel_click(pos);
        g.press_page_text(pos);
    }

    fn control_at(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.feature_tab_control_at(pos)
    }

    fn text_cursor(&self, g: &crate::Gerdr, pos: Point<f64, Logical>) -> bool {
        g.on_page_text(pos)
    }

    fn hover(
        &self,
        g: &mut crate::Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.feature_panel_hover(pos)
    }

    fn unhover(&self, g: &mut crate::Gerdr) {
        if let Some(panel) = g.ui.overlays.feature_tab.panel.as_mut() {
            panel.hover(None);
        }
    }

    /// Over the tab, its repositories move.
    fn scroll(&self, g: &mut crate::Gerdr, motion: Option<crate::ui::scroll::Motion>) {
        if let Some(motion) = motion {
            g.feature_panel_scroll(motion);
        }
    }

    fn key(
        &self,
        g: &mut crate::Gerdr,
        mods: &smithay::input::keyboard::ModifiersState,
        sym: smithay::input::keyboard::Keysym,
        typed: smithay::input::keyboard::Keysym,
    ) -> Option<crate::overlay::Later> {
        // A Starting page has its own few keys, and no other.
        if let Some(act) = g.starting_key(mods, sym) {
            let (project, slug, act) = act?;
            return Some(crate::overlay::later(move |g| {
                g.starting_act(&project, &slug, act)
            }));
        }
        let outcome = g.feature_panel_key(mods, sym, typed)?;
        Some(crate::overlay::later(move |g| {
            g.apply_feature_panel(outcome)
        }))
    }

    /// Code review's diff, its search while it has the keys; else a
    /// criterion's note, while one is written, or their search while it
    /// has the keys.
    fn field_spot(&self, g: &crate::Gerdr) -> Option<crate::chrome::FieldSpot> {
        let scale = g.scale();
        if (g.inline_wd()).is_some_and(|wd| wd.diff.search_focused()) {
            let view = g.repos_view()?;
            return Some(crate::chrome::repos_field(&view, g.repos_drawn()?, scale));
        }
        let panel = g.ui.overlays.feature_tab.panel.as_ref()?;
        let typing = (panel.search.as_ref()).is_some_and(|s| s.typing);
        if panel.note.is_none() && !typing {
            return None;
        }
        let (_, layout) = g.feature_tab_drawn()?;
        crate::chrome::feature_tab_field(&g.feature_tab_view()?, &layout, scale)
    }

    fn field_mut<'g>(
        &self,
        g: &'g mut crate::Gerdr,
    ) -> Option<&'g mut crate::ui::text_field::TextField> {
        if (g.inline_wd()).is_some_and(|wd| wd.diff.search_focused()) {
            return g.inline_wd_mut()?.diff.search_field_mut();
        }
        g.ui.overlays.feature_tab.panel.as_mut()?.typed_field_mut()
    }

    /// A card's note holds lines wrapped to it; Code review's search is one
    /// line.
    fn field_wraps(&self, g: &crate::Gerdr) -> bool {
        !(g.inline_wd()).is_some_and(|wd| wd.diff.search_focused())
            && (g.ui.overlays.feature_tab.panel.as_ref()).is_some_and(|p| p.note.is_some())
    }
}

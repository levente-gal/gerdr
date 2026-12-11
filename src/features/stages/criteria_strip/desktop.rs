//! What a gerdr with a window adds to `criteria_strip`.

use super::*;
use crate::{
    Gerdr,
    chrome::{CriteriaStripView, StripTag},
    feature::Stage,
    features::{criterion_details, marks_criteria},
    geometry::{Logical, Point},
    ui::tooltip::Tooltip,
};
use calloop::timer::{TimeoutAction, Timer};

impl Gerdr {
    /// Where the strip shows now, if it does: on the shown tab's web pane at
    /// a sandbox's page (the focused one first), in a feature's workspace at
    /// Manual test with criteria.
    fn criteria_target(&self) -> Option<Target> {
        let tab = self.tab()?;
        if tab.is_feature() {
            return None;
        }
        let project = self.project.clone()?;
        let feature = self.workspace_feature(self.active_workspace)?;
        if !marks_criteria(feature, Stage::ManualTest)
            || self
                .view
                .features
                .criteria(&project, &feature.slug)
                .is_empty()
        {
            return None;
        }
        let set = (self.projects.project(&project)).and_then(|p| p.workflow.sandbox_url.clone());
        let sandbox = |id: u32| {
            (tab.panes.iter())
                .find(|p| p.id == id)
                .and_then(|p| p.app_command.as_deref())
                .is_some_and(|url| crate::is_web_link(url) && sandbox_page(url, set.as_deref()))
        };
        let rects = tab.shown_rects(self.content_rect());
        let focused = tab.focused_id();
        let (pane, rect) = (rects.iter())
            .find(|(id, _)| Some(*id) == focused && sandbox(*id))
            .or_else(|| rects.iter().find(|(id, _)| sandbox(*id)))
            .copied()?;
        Some(Target {
            pane,
            rect,
            project,
            slug: feature.slug.clone(),
        })
    }

    /// Whether the strip shows over a page of feature `slug` of `project`.
    pub(crate) fn strip_shows(&self, project: &str, slug: &str) -> bool {
        (self.criteria_target()).is_some_and(|t| t.project == project && t.slug == slug)
    }

    /// The strip of feature `slug` of `project` shows its row `i`, the next
    /// time it shows.
    pub(crate) fn show_on_strip(&mut self, project: &str, slug: &str, i: usize) {
        let key = (project.to_owned(), slug.to_owned());
        self.criteria_strip.at.insert(key, i);
    }

    /// Take a screenshot of the page under feature `slug`'s strip, for the
    /// row it shows (a comment just added, by `show_on_strip`).
    pub(crate) fn strip_shot(&mut self, project: &str, slug: &str) {
        match self.criteria_target() {
            Some(t) if t.project == project && t.slug == slug => self.criterion_shot(&t),
            _ => self.show_warning("The app's page is gone: no screenshot taken".into()),
        }
    }

    /// The rows of the strip's feature, and the one it shows.
    fn strip_rows(&self, target: &Target) -> Option<(Vec<Row>, usize)> {
        let feature = self.feature(&target.project, &target.slug)?;
        let rows = self.criterion_rows(feature);
        if rows.is_empty() {
            return None;
        }
        let at = (self.criteria_strip.at.get(&target.key()).copied())
            .unwrap_or_else(|| first_untried(&rows))
            .min(rows.len() - 1);
        Some((rows, at))
    }

    /// What the strip shows, if it does.
    pub(crate) fn criteria_strip_view(&self) -> Option<CriteriaStripView> {
        let target = self.criteria_target()?;
        let (rows, i) = self.strip_rows(&target)?;
        let row = &rows[i];
        let strip = &self.criteria_strip;
        let draft = (strip.drafts.get(&target.key())).filter(|d| d.criterion.id == row.id);
        let saved = row.shots.len();
        let waiting = (strip.shot.as_ref()).is_some_and(|w| w.feature == target.key());
        let shots = match waiting {
            true => "taking a screenshot\u{2026}".to_owned(),
            false => shots_text(draft.map_or(saved, |d| saved + d.shots.len())),
        };
        let sends = self
            .feature(&target.project, &target.slug)
            .is_some_and(|f| !f.posts_review());
        let state = match (row.made, row.sent) {
            (true, _) => "fix made: try again",
            (false, true) => crate::feature::review_import::sent_word(false, row.planning),
            // The next fixes send it (`manual::unsent`).
            (false, false) if sends && row.found == Some(Verdict::Fail) => "to fix",
            (false, false) => "",
        };
        let keys = self.criteria_strip_has_keys();
        let selecting = self.strip_selecting(&target);
        let hints = match (keys, draft.is_some()) {
            (false, _) => Vec::new(),
            (true, true) => key_table::joined(key_table::hints(NOTE_KEYS, &(), |k| {
                note_hint(k).to_owned()
            })),
            (true, false) => {
                let ctx = StripCtx {
                    i,
                    comment: row.comment,
                    found: row.found.is_some(),
                };
                let buttons = strip_buttons(i, row, selecting);
                let passed = self.projects.criteria_passed;
                key_table::joined(key_table::hints(STRIP_KEYS, &ctx, |k| {
                    strip_hint(k, row, &buttons, passed)
                }))
            }
        };
        Some(CriteriaStripView {
            pane: target.rect,
            folded: self.projects.criteria_folded && draft.is_none(),
            open: strip.open || keys,
            place: format!("{} \u{b7} {}/{}", row.id, i + 1, rows.len()),
            title: row.title.clone(),
            tag: match row.found {
                None => StripTag::NotRun,
                Some(Verdict::Pass) => StripTag::Passed,
                Some(Verdict::Fail) => StripTag::Failed,
            },
            state: state.to_owned(),
            // A one-line comment's text is its title: not said twice.
            steps: criterion_details(row)
                .lines()
                .filter(|l| !l.is_empty() && *l != row.title)
                .map(str::to_owned)
                .collect(),
            note: row.note.clone(),
            field: draft.map(|d| d.field.line()),
            shots,
            buttons: (strip_buttons(i, row, selecting).into_iter())
                .map(|(button, _)| (button.label, button.style))
                .collect(),
            steps_through: rows.len() > 1,
            passed: self.projects.criteria_passed,
            hover: strip.hover,
            keys,
            hints,
        })
    }

    /// Whether a selection on a page waits for `target`'s feature.
    fn strip_selecting(&self, target: &Target) -> bool {
        (self.criteria_strip.select.as_ref()).is_some_and(|w| w.feature == target.key())
    }

    /// The strip as the last frame drew it, while it shows.
    fn criteria_strip_drawn(&self) -> Option<&chrome::StripLayout> {
        let drawn = self.chrome.drawn().criteria_strip.as_ref();
        drawn.filter(|_| self.criteria_strip_view().is_some())
    }

    /// What of the strip is at `pos`, if it is there.
    pub(crate) fn criteria_strip_hit(&self, pos: Point<f64, Logical>) -> Option<StripHit> {
        self.criteria_strip_drawn()?.hit(pos)
    }

    /// Whether the strip has the keys: given them, over the pane it was
    /// given them on.
    pub(crate) fn criteria_strip_has_keys(&self) -> bool {
        let Some(pane) = self.criteria_strip.keys else {
            return false;
        };
        self.criteria_target().is_some_and(|t| t.pane == pane)
    }

    /// The keys go back to the app from the strip, if it had them. A note
    /// being written stays, to go on with.
    pub(crate) fn drop_criteria_keys(&mut self) {
        self.criteria_strip.keys = None;
    }

    /// Give the strip the keys, unfolded, or give them back to the app.
    pub(crate) fn toggle_criteria_keys(&mut self) {
        if self.criteria_strip_has_keys() {
            return self.drop_criteria_keys();
        }
        let Some(target) = self.criteria_target() else {
            return self.show_warning(
                "No sandbox app with criteria to try shows here: open it from Manual test".into(),
            );
        };
        self.set_criteria_folded(false);
        self.criteria_strip.keys = Some(target.pane);
        self.stop_key_repeat();
    }

    /// Fold the strip to its chip, or unfold it; kept in `state.json`.
    fn set_criteria_folded(&mut self, folded: bool) {
        if self.projects.criteria_folded != folded {
            self.projects.criteria_folded = folded;
            self.projects.save();
        }
        if folded {
            self.drop_criteria_keys();
        }
    }

    /// The note being written on the strip shown, while one is.
    pub(crate) fn criteria_field_mut(&mut self) -> Option<&mut TextField> {
        let key = self.criteria_target()?.key();
        Some(&mut self.criteria_strip.drafts.get_mut(&key)?.field)
    }

    /// The pointer moved to `pos` over the strip: what is under it lights up,
    /// with its tooltip.
    pub(crate) fn criteria_strip_hover(&mut self, pos: Point<f64, Logical>) -> Option<Tooltip> {
        let layout = self.criteria_strip_drawn()?.clone();
        let hit = layout.hit(pos);
        self.criteria_strip.hover = hit;
        let hit = hit?;
        let rect = layout.rect_of(hit)?;
        let (text, key): (String, &str) = match hit {
            StripHit::Prev | StripHit::Next => {
                let next = hit == StripHit::Next;
                let text = match (next, self.projects.criteria_passed) {
                    (false, true) => "Previous criterion",
                    (true, true) => "Next criterion",
                    (false, false) => "Previous criterion not passed",
                    (true, false) => "Next criterion not passed",
                };
                (
                    text.into(),
                    strip_chord(&StripKey::Step(if next { 1 } else { -1 })),
                )
            }
            StripHit::Passed => (
                match self.projects.criteria_passed {
                    true => "Skip passed criteria",
                    false => "Step through passed criteria too",
                }
                .into(),
                strip_chord(&StripKey::Passed),
            ),
            StripHit::Title => ("Show its steps, or hide them".into(), ""),
            StripHit::Page => (
                "Show it on Manual test's page".into(),
                strip_chord(&StripKey::OnPage),
            ),
            StripHit::Fold => (
                "Fold the criteria to a chip".into(),
                strip_chord(&StripKey::Fold),
            ),
            StripHit::Chip => ("Unfold the criteria".into(), ""),
            StripHit::Shot => (
                "Add a screenshot of the page to the note".into(),
                strip_chord(&StripKey::Shot),
            ),
            StripHit::Done => (
                "Save the note".into(),
                chord_of(NOTE_KEYS, &[()], |k| *k == StripKey::Save),
            ),
            StripHit::Button(b) => {
                let target = self.criteria_target()?;
                let (rows, i) = self.strip_rows(&target)?;
                let selecting = self.strip_selecting(&target);
                let (button, does) = strip_buttons(i, &rows[i], selecting).into_iter().nth(b)?;
                match does {
                    StripKey::Do(outcome) => {
                        let (text, key) = button_tip(&outcome, &button.label);
                        (text.into(), key)
                    }
                    StripKey::Shot => (
                        "Add a screenshot of the page to the issue".into(),
                        strip_chord(&StripKey::Shot),
                    ),
                    StripKey::Select if selecting => {
                        ("Stop selecting".into(), strip_chord(&StripKey::Select))
                    }
                    StripKey::Select => (
                        "Select an area of the app to add an issue on".into(),
                        strip_chord(&StripKey::Select),
                    ),
                    _ => (
                        "Add an issue of your own: what should change".into(),
                        strip_chord(&StripKey::AddComment),
                    ),
                }
            }
            StripHit::Field | StripHit::Panel | StripHit::Hint(_) => return None,
        };
        if text.is_empty() {
            return None;
        }
        let mut tip = Tooltip::new(&text, rect);
        tip.key = (!key.is_empty()).then(|| key.to_owned());
        Some(tip)
    }

    /// A left click at `pos` on the strip.
    pub(crate) fn criteria_strip_click(&mut self, pos: Point<f64, Logical>) {
        let Some(hit) = self.criteria_strip_hit(pos) else {
            return;
        };
        // A key hint presses its key.
        if let StripHit::Hint(i) = hit {
            let keys = (self.criteria_strip_view()).and_then(|v| v.hints.get(i).cloned());
            if let Some((keys, _)) = keys {
                self.press_hint(crate::overlay::Overlay::Criteria, &keys, pos);
            }
            return;
        }
        self.criteria_strip_press(hit);
    }

    /// What `hit` on the strip does when pressed.
    fn criteria_strip_press(&mut self, hit: StripHit) {
        let Some(target) = self.criteria_target() else {
            return;
        };
        match hit {
            StripHit::Prev => self.step_criterion(&target, -1),
            StripHit::Next => self.step_criterion(&target, 1),
            StripHit::Title => self.criteria_strip.open = !self.criteria_strip.open,
            StripHit::Button(b) => {
                let Some((rows, i)) = self.strip_rows(&target) else {
                    return;
                };
                let selecting = self.strip_selecting(&target);
                let outcome = match strip_buttons(i, &rows[i], selecting).into_iter().nth(b) {
                    Some((_, StripKey::Do(outcome))) => outcome,
                    Some((_, StripKey::AddComment)) => {
                        if self.keep_strip_note(&target) {
                            self.ask_add_comment(&target.project, &target.slug);
                        }
                        return;
                    }
                    Some((_, StripKey::Shot)) => return self.criterion_shot(&target),
                    Some((_, StripKey::Select)) => {
                        if self.keep_strip_note(&target) {
                            self.strip_select(&target);
                        }
                        return;
                    }
                    _ => return,
                };
                // A note being written is saved before what changes the
                // criterion's result; Fail… goes on with it.
                if !matches!(outcome, Outcome::Write(_)) && !self.keep_strip_note(&target) {
                    return;
                }
                self.strip_outcome(&target, outcome);
            }
            StripHit::Page => {
                if self.keep_strip_note(&target) {
                    self.criterion_on_page(&target);
                }
            }
            StripHit::Fold => {
                if self.keep_strip_note(&target) {
                    self.set_criteria_folded(true);
                }
            }
            StripHit::Chip => self.set_criteria_folded(false),
            StripHit::Passed => self.toggle_criteria_passed(),
            // The caret goes where the click is (see `press_field`).
            StripHit::Field => self.criteria_strip.keys = Some(target.pane),
            StripHit::Shot => self.criterion_shot(&target),
            StripHit::Done => _ = self.keep_strip_note(&target),
            StripHit::Panel | StripHit::Hint(_) => {}
        }
    }

    /// Show criterion `by` from the one shown, going round; a note being
    /// written is saved first.
    fn step_criterion(&mut self, target: &Target, by: isize) {
        if !self.keep_strip_note(target) {
            return;
        }
        let Some((rows, i)) = self.strip_rows(target) else {
            return;
        };
        let n = rows.len() as isize;
        let to = (!self.projects.criteria_passed)
            .then(|| step_open(&rows, i, by))
            .flatten()
            .unwrap_or_else(|| (i as isize + by).rem_euclid(n) as usize);
        self.criteria_strip.at.insert(target.key(), to);
    }

    /// The strip's arrows step through passed criteria too, or skip them
    /// again; kept in `state.json`.
    fn toggle_criteria_passed(&mut self) {
        self.projects.criteria_passed = !self.projects.criteria_passed;
        self.projects.save();
    }

    /// Show the criterion shown on Manual test's page.
    fn criterion_on_page(&mut self, target: &Target) {
        let Some((_, i)) = self.strip_rows(target) else {
            return;
        };
        self.drop_criteria_keys();
        self.open_feature_at(&target.project, &target.slug, Stage::ManualTest);
        if (self.ui.overlays.feature_tab.panel.as_ref())
            .is_some_and(|p| p.project == target.project && p.slug == target.slug)
        {
            self.select_criterion(i);
        }
    }

    /// List every key on the feature tab (its F1 page), where the strip's
    /// are under Manual test's criteria.
    fn strip_keys_page(&mut self, target: &Target) {
        self.drop_criteria_keys();
        self.open_feature_at(&target.project, &target.slug, Stage::ManualTest);
        if let Some(panel) = (self.ui.overlays.feature_tab).on_mut(&target.project, &target.slug) {
            panel.show_keys();
        }
    }

    /// Whether the strip's feature can be changed here: one another machine
    /// writes is taken over first, which a press then waits for.
    fn strip_writes(&mut self, target: &Target) -> bool {
        if self.feature_writer(&target.project, &target.slug).is_some() {
            self.take_feature(&target.project, &target.slug, None);
            return false;
        }
        if self
            .feature_reading(&target.project, &target.slug)
            .is_none()
        {
            let title = (self.feature(&target.project, &target.slug)).map(|f| f.title.clone());
            self.probe_feature(&target.project, &target.slug);
            self.show_warning(format!(
                "Still reading the code of \u{201c}{}\u{201d}; try again in a moment",
                title.unwrap_or_default()
            ));
            return false;
        }
        true
    }

    /// Do what a criterion's button on the strip asked.
    fn strip_outcome(&mut self, target: &Target, outcome: Outcome) {
        let key = target.key();
        match outcome {
            Outcome::Write(i) => {
                let Some(c) = self
                    .view
                    .features
                    .criteria(&target.project, &target.slug)
                    .get(i)
                    .cloned()
                else {
                    return;
                };
                if !self.strip_writes(target) {
                    return;
                }
                self.write_strip_note(target, c);
            }
            Outcome::Toggle(i) => {
                if !self.strip_writes(target) {
                    return;
                }
                self.apply_manual_test_on(&target.project, &target.slug, Outcome::Toggle(i));
                // Passed, the next not passed is up: not tried or failed.
                if let Some((rows, _)) = self.strip_rows(target)
                    && rows.get(i).is_some_and(|r| r.found == Some(Verdict::Pass))
                    && let Some(next) = step_open(&rows, i, 1)
                {
                    self.criteria_strip.at.insert(key, next);
                }
            }
            Outcome::Clear(i) => {
                if self.strip_writes(target) {
                    self.apply_manual_test_on(&target.project, &target.slug, Outcome::Clear(i));
                }
            }
            // A comment's Not done; editing it opens its dialog.
            outcome @ (Outcome::Fail(..) | Outcome::EditComment(_)) => {
                if self.strip_writes(target) {
                    self.apply_manual_test_on(&target.project, &target.slug, outcome);
                }
            }
            Outcome::MarkPassed
            | Outcome::SendFailures
            | Outcome::MakeFixes
            | Outcome::DeleteComment(_) => {}
        }
    }

    /// Start writing the note of criterion `c` on the strip, from what went
    /// wrong as saved; one being written goes on.
    fn write_strip_note(&mut self, target: &Target, c: Criterion) {
        let key = target.key();
        if (self.criteria_strip.drafts.get(&key)).is_some_and(|d| d.criterion == c) {
            self.criteria_strip.keys = Some(target.pane);
            return;
        }
        // One on another criterion is saved first, never dropped.
        if !self.keep_strip_note(target) {
            return;
        }
        if (self.criteria_strip.parked.get(&key)).is_some_and(|d| d.criterion == c)
            && let Some(mut draft) = self.criteria_strip.parked.remove(&key)
        {
            draft.had_keys = self.criteria_strip_has_keys();
            self.criteria_strip.drafts.insert(key, draft);
            self.criteria_strip.keys = Some(target.pane);
            self.stop_key_repeat();
            return;
        }
        let note = (self.feature(&target.project, &target.slug))
            .and_then(|f| manual::check(f.manual.as_ref(), &c))
            .filter(|k| k.state == Verdict::Fail)
            .map(|k| k.note.clone())
            .unwrap_or_default();
        let field = TextField::multiline(&note);
        let had_keys = self.criteria_strip_has_keys();
        self.criteria_strip.drafts.insert(
            key,
            Draft {
                criterion: c,
                field,
                shots: Vec::new(),
                had_keys,
            },
        );
        self.criteria_strip.keys = Some(target.pane);
        self.stop_key_repeat();
    }

    /// Esc on the strip's note: put away unsaved, for the next note on the
    /// same criterion; with nothing written or taken, it just closes.
    fn park_strip_note(&mut self, target: &Target) {
        let key = target.key();
        let Some(draft) = self.criteria_strip.drafts.remove(&key) else {
            return;
        };
        if !draft.had_keys {
            self.drop_criteria_keys();
        }
        if !draft.field.trim().is_empty() || !draft.shots.is_empty() {
            self.criteria_strip.parked.insert(key, draft);
        }
    }

    /// Stop writing the strip's note, saving it as the criterion's failure if
    /// one was written; false when it can't be yet, and goes on being
    /// written. With nothing written and no screenshot, the criterion stays
    /// as it was.
    fn keep_strip_note(&mut self, target: &Target) -> bool {
        let key = target.key();
        let Some(draft) = self.criteria_strip.drafts.get(&key) else {
            return true;
        };
        let note = draft.field.trim().to_owned();
        if note.is_empty() && !draft.shots.is_empty() {
            self.show_warning("Say what went wrong first: the screenshot goes with it".into());
            return false;
        }
        if !note.is_empty() && !self.strip_writes(target) {
            return false;
        }
        let Some(draft) = self.criteria_strip.drafts.remove(&key) else {
            return true;
        };
        if !draft.had_keys {
            self.drop_criteria_keys();
        }
        if note.is_empty() {
            return true;
        }
        let i = (self
            .view
            .features
            .criteria(&target.project, &target.slug)
            .iter())
        .position(|c| *c == draft.criterion);
        let Some(i) = i else {
            // The brief changed under it: the note isn't lost.
            self.criteria_strip.drafts.insert(key, draft);
            self.show_warning("That criterion changed in the brief; copy the note over".into());
            return false;
        };
        self.apply_manual_test_on(&target.project, &target.slug, Outcome::Fail(i, note));
        if !draft.shots.is_empty() {
            let change = crate::features::stages::manual_test::ManualChange::AddShots {
                id: draft.criterion.id.clone(),
                shots: draft.shots.clone(),
            };
            let added = self.manual_change::<bool>(&target.project, &target.slug, change);
            if !added {
                tracing::warn!(
                    "screenshots of {} in {}/{} kept on no failure",
                    draft.criterion.id,
                    target.project,
                    target.slug
                );
            }
        }
        true
    }

    /// Ask the strip's page for a screenshot, for the note of the criterion
    /// shown: one is started if none is written. A comment says what is
    /// wrong itself: the screenshot goes to it, while it is open.
    fn criterion_shot(&mut self, target: &Target) {
        if self.criteria_strip.shot.is_some() {
            return self.show_warning("Still taking the last screenshot".into());
        }
        let Some((_, i)) = self.strip_rows(target) else {
            return;
        };
        let Some(c) = self
            .view
            .features
            .criteria(&target.project, &target.slug)
            .get(i)
            .cloned()
        else {
            return;
        };
        let open = (self.feature(&target.project, &target.slug))
            .and_then(|f| manual::check(f.manual.as_ref(), &c))
            .is_some_and(|k| k.state == Verdict::Fail);
        if c.comment && !open {
            return self.show_warning(format!(
                "{} is done: press Not done to add a screenshot to it",
                c.id
            ));
        }
        if !self.strip_writes(target) {
            return;
        }
        if !self.capture_web_pane(target.pane) {
            return self.show_warning(
                "This page can't be captured: its browser runs without gerdr's extension".into(),
            );
        }
        if !c.comment {
            self.write_strip_note(target, c.clone());
        }
        let since = Instant::now();
        self.criteria_strip.shot = Some(ShotWait {
            pane: target.pane,
            feature: target.key(),
            criterion: c,
            since,
        });
        let wait = move |_, _: &mut (), gerdr: &mut Gerdr| {
            if (gerdr.criteria_strip.shot.as_ref()).is_some_and(|w| w.since == since) {
                gerdr.criteria_strip.shot = None;
                tracing::warn!("no screenshot came in {SHOT_WAIT:?}");
                gerdr.show_warning("The page sent no screenshot; try again".into());
            }
            TimeoutAction::Drop
        };
        if let Err(err) = self
            .loop_handle
            .insert_source(Timer::from_duration(SHOT_WAIT), wait)
        {
            tracing::warn!("screenshot wait: {err}");
        }
    }

    /// What `pane`'s page showed came back, as a PNG or why there is none.
    /// One nobody waits for any more (it came after `SHOT_WAIT`, said then)
    /// is dropped.
    pub(crate) fn web_pane_shot(&mut self, pane: u32, shot: Result<Vec<u8>, String>) {
        let Some(wait) = (self.criteria_strip.shot.take()).filter(|w| w.pane == pane) else {
            return;
        };
        let png = match shot {
            Ok(png) => png,
            Err(why) => {
                tracing::warn!("screenshot of pane {pane}: {why}");
                return self.show_error(format!("The screenshot failed: {why}"));
            }
        };
        let (project, slug) = &wait.feature;
        let name = match save_manual_shot(project, slug, &wait.criterion.id, &png) {
            Ok(name) => name,
            Err(why) => return self.show_error(why),
        };
        let id = wait.criterion.id.clone();
        match self.criteria_strip.drafts.get_mut(&wait.feature) {
            Some(draft) if draft.criterion == wait.criterion => draft.shots.push(name),
            // Its note was saved meanwhile: it goes with the failure.
            _ => {
                let change = crate::features::stages::manual_test::ManualChange::AddShots {
                    id: id.clone(),
                    shots: vec![name],
                };
                let (project, slug) = (project.clone(), slug.clone());
                if !self.manual_change::<bool>(&project, &slug, change) {
                    return self.show_warning(format!(
                        "The screenshot of {id} is saved, but {id} isn't failed to keep it"
                    ));
                }
            }
        }
        self.show_success(format!("Screenshot added to {id}"));
    }

    /// Select on page, pressed on the strip: let the user select an area of
    /// its page, by its browser's extension; or, while a selection waits,
    /// stop it.
    fn strip_select(&mut self, target: &Target) {
        if let Some(wait) = self.criteria_strip.select.take() {
            // The page says `cancelled`, which nobody waits for now.
            self.unselect_web_pane(wait.pane);
            if wait.feature == target.key() {
                return;
            }
        }
        if !self.strip_writes(target) {
            return;
        }
        if !self.select_web_pane(target.pane) {
            return self.show_warning(
                "This page can't be selected on: its browser runs without gerdr's extension".into(),
            );
        }
        self.criteria_strip.select = Some(SelectWait {
            pane: target.pane,
            feature: target.key(),
        });
        // Esc and the pointer go to the page while it selects.
        self.drop_criteria_keys();
        self.focus_pane(|_| Some(target.pane));
    }

    /// The user selected an area of `pane`'s page, at `url`: the comment
    /// dialog opens with it, and its PNG, `shot`, or says why there is none.
    pub(crate) fn page_selected(
        &mut self,
        pane: u32,
        url: String,
        rect: manual::Area,
        elements: Vec<manual::Picked>,
        shot: Result<Vec<u8>, String>,
    ) {
        // Nobody waits for one stopped here (Cancel selecting, its tab
        // closed) that the page sent before it heard: dropped (E7).
        let Some(wait) = (self.criteria_strip.select).take_if(|w| w.pane == pane) else {
            return tracing::warn!("a selection on pane {pane} came unasked: dropped");
        };
        let (project, slug) = wait.feature;
        let Some(feature) = self.feature(&project, &slug) else {
            return tracing::warn!("a selection for {project}/{slug}, gone: dropped");
        };
        let (title, dir) = (feature.title.clone(), feature.dir.clone());
        if !marks_criteria(feature, Stage::ManualTest) {
            tracing::warn!("a selection for {project}/{slug}, not at Manual test: dropped");
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} isn't at Manual test now: the selection isn't kept"
            ));
        }
        let png = match shot {
            Ok(png) => png,
            Err(why) => {
                tracing::warn!("the selection's screenshot on pane {pane}: {why}");
                return self.show_error(format!("The selection's screenshot failed: {why}"));
            }
        };
        let place = manual::Place {
            url,
            rect,
            elements,
        }
        .kept(&dir);
        // One open on something else keeps what it holds as its draft.
        if self.ui.overlays.finding.is_some() {
            self.apply_finding_dialog(
                crate::features::stages::finding_dialog::FindingDialogOutcome::Cancel,
            );
        }
        self.ask_add_comment(&project, &slug);
        if let Some(dialog) =
            (self.ui.overlays.finding.as_mut()).filter(|d| d.project == project && d.slug == slug)
        {
            dialog.pick = Some(Box::new(Pick { place, png }));
            // The area's PNG is its screenshot.
            dialog.shot = None;
        }
    }

    /// Selecting on `pane`'s page stopped with nothing selected, for
    /// `reason`: `cancelled` by the user, `navigated` away, or `error: …`.
    pub(crate) fn page_unselected(&mut self, pane: u32, reason: &str) {
        if (self.criteria_strip.select)
            .take_if(|w| w.pane == pane)
            .is_none()
        {
            return;
        }
        match reason {
            "cancelled" => {}
            "navigated" => self.show_warning("Selecting stopped: the page changed".into()),
            _ => {
                let why = reason.strip_prefix("error: ").unwrap_or(reason);
                tracing::warn!("selecting on pane {pane}: {why}");
                self.show_error(format!("Selecting failed: {why}"));
            }
        }
    }

    /// `pane`'s tab closed: a selection it was asked for won't come.
    pub(crate) fn page_closed(&mut self, pane: u32) {
        (self.criteria_strip.select).take_if(|w| w.pane == pane);
    }

    /// A selection waiting on a page stops once its feature left Manual test,
    /// or is gone from here: the page drops its overlay, and its `cancelled`
    /// finds nothing waiting (C6). Run with the stage agents' tick.
    pub(crate) fn select_tick(&mut self) {
        let Some(wait) = &self.criteria_strip.select else {
            return;
        };
        let (project, slug) = &wait.feature;
        let feature = self.feature(project, slug);
        if feature.is_some_and(|f| marks_criteria(f, Stage::ManualTest)) {
            return;
        }
        let title = feature.map(|f| f.title.clone());
        let Some(wait) = self.criteria_strip.select.take() else {
            return;
        };
        self.unselect_web_pane(wait.pane);
        let (project, slug) = wait.feature;
        tracing::info!(
            "selecting on pane {} stopped: {project}/{slug} left Manual test",
            wait.pane
        );
        if let Some(title) = title {
            self.show_warning(format!(
                "Selecting stopped: \u{201c}{title}\u{201d} isn't at Manual test now"
            ));
        }
    }

    /// Keep `pick` on comment `id` of feature `slug`, just added: where on
    /// the page it is, and its PNG as the comment's screenshot. One that
    /// can't be written is said, the place kept still.
    pub(crate) fn keep_pick(&mut self, project: &str, slug: &str, id: &str, pick: Pick) {
        let shot = save_manual_shot(project, slug, id, &pick.png);
        let change = crate::features::stages::manual_test::ManualChange::Place {
            id: id.to_owned(),
            place: pick.place,
            shot: shot.as_ref().ok().cloned(),
        };
        self.manual_change::<()>(project, slug, change);
        self.sync_feature_page();
        if let Err(why) = shot {
            self.show_error(why);
        }
    }

    /// A key while the strip has the keys.
    pub(crate) fn criteria_strip_key(&mut self, mods: &ModifiersState, sym: Keysym, typed: Keysym) {
        let Some(target) = self.criteria_target() else {
            return self.drop_criteria_keys();
        };
        if self.criteria_strip.drafts.contains_key(&target.key()) {
            match key_table::press(NOTE_KEYS, &(), mods, sym) {
                Some(StripKey::Save) => _ = self.keep_strip_note(&target),
                Some(StripKey::Newline) => {
                    if let Some(field) = self.criteria_field_mut() {
                        field.newline();
                    }
                }
                Some(StripKey::Park) => self.park_strip_note(&target),
                Some(StripKey::Discard) => {
                    self.criteria_strip.parked.remove(&target.key());
                    let draft = self.criteria_strip.drafts.remove(&target.key());
                    if draft.is_some_and(|d| !d.had_keys) {
                        self.drop_criteria_keys();
                    }
                }
                Some(StripKey::Shot) => self.criterion_shot(&target),
                _ => {
                    if let Some(field) = self.criteria_field_mut() {
                        field.key(mods, sym, typed);
                    }
                }
            }
            return;
        }
        let Some((rows, i)) = self.strip_rows(&target) else {
            return;
        };
        let ctx = StripCtx {
            i,
            comment: rows[i].comment,
            found: rows[i].found.is_some(),
        };
        match key_table::press(STRIP_KEYS, &ctx, mods, sym) {
            Some(StripKey::Do(outcome)) => self.strip_outcome(&target, outcome),
            Some(StripKey::AddComment) => self.ask_add_comment(&target.project, &target.slug),
            Some(StripKey::Close) => self.drop_criteria_keys(),
            Some(StripKey::OnPage) => self.criterion_on_page(&target),
            Some(StripKey::Fold) => self.set_criteria_folded(true),
            Some(StripKey::Passed) => self.toggle_criteria_passed(),
            Some(StripKey::Shot) => self.criterion_shot(&target),
            Some(StripKey::Select) => self.strip_select(&target),
            Some(StripKey::Step(by)) => self.step_criterion(&target, by),
            Some(StripKey::Keys) => self.strip_keys_page(&target),
            Some(_) | None => {}
        }
    }

    /// The sandbox's app of feature `slug` opened: the strip over it reads
    /// the feature's criteria and code.
    pub(crate) fn sandbox_shown(&mut self, project: &str, slug: &str) {
        self.probe_feature(project, slug);
    }
}

impl crate::overlay::Popup for CriteriaPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::tab("the criteria strip", true)
    }

    fn is_open(&self, g: &Gerdr) -> bool {
        g.criteria_strip_view().is_some()
    }

    /// Only once given the keys.
    fn has_keys(&self, g: &Gerdr) -> bool {
        g.criteria_strip_has_keys()
    }

    fn covers(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        g.criteria_strip_hit(pos).is_some()
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.criteria_strip_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        !matches!(g.criteria_strip_hit(pos), None | Some(StripHit::Panel))
    }

    fn hover(&self, g: &mut Gerdr, pos: Point<f64, Logical>) -> Option<Tooltip> {
        g.criteria_strip_hover(pos)
    }

    fn unhover(&self, g: &mut Gerdr) {
        g.criteria_strip.hover = None;
    }

    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        g.criteria_strip_key(mods, sym, typed);
        None
    }

    fn field_spot(&self, g: &Gerdr) -> Option<chrome::FieldSpot> {
        chrome::criteria_strip_field(
            &g.criteria_strip_view()?,
            g.criteria_strip_drawn()?,
            g.scale(),
        )
    }

    fn field_mut<'g>(&self, g: &'g mut Gerdr) -> Option<&'g mut TextField> {
        g.criteria_field_mut()
    }

    /// Its note holds lines wrapped to it.
    fn field_wraps(&self, _g: &Gerdr) -> bool {
        true
    }
}

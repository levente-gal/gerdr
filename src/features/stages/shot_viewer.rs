//! The screenshot viewer: a Manual test criterion's screenshots one at a
//! time over everything, opened from its row on Manual test's page (a click
//! on one, or Alt+I for its first). Left / Right go through them (also its
//! Previous and Next buttons); Del (its Delete button) asks to delete the
//! one showing; Esc, Alt+I, its Close button or a press off its buttons
//! close it.

use std::path::{Path, PathBuf};

use smithay::{
    input::keyboard::{Keysym, ModifiersState},
    utils::{Logical, Point},
};

use crate::{
    Gerdr,
    chrome::{self, ShotViewerHit},
};

/// The viewer, while it is open.
pub struct ShotViewer {
    /// The criterion's screenshots.
    shots: Vec<PathBuf>,
    /// The one showing.
    at: usize,
    /// The feature they are of, by project and slug, and the criterion's id.
    feature: (String, String),
    id: String,
    /// What they are of: the criterion's id and title.
    title: String,
    hover: Option<ShotViewerHit>,
}

/// What a key or a press asked of the viewer, beyond stepping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Ask to delete this screenshot, the one showing.
    AskDelete(PathBuf),
    Close,
}

impl ShotViewer {
    /// A key: Left / Right (`h` / `l`) step through the screenshots, going
    /// round; Del asks to delete the one showing; Esc and Alt+I close it.
    pub fn key(&mut self, mods: &ModifiersState, sym: Keysym) -> Option<Outcome> {
        let bare = !(mods.ctrl || mods.alt || mods.shift || mods.logo);
        let hit = match sym {
            Keysym::Left | Keysym::h if bare => ShotViewerHit::Prev,
            Keysym::Right | Keysym::l if bare => ShotViewerHit::Next,
            Keysym::Delete if bare => ShotViewerHit::Delete,
            Keysym::Escape => ShotViewerHit::Close,
            Keysym::i | Keysym::I if mods.alt => ShotViewerHit::Close,
            _ => return None,
        };
        self.press(Some(hit))
    }

    /// A press on `hit` (`None`: off its buttons, which closes it).
    pub fn press(&mut self, hit: Option<ShotViewerHit>) -> Option<Outcome> {
        match hit {
            Some(ShotViewerHit::Prev) => self.step(-1),
            Some(ShotViewerHit::Next) => self.step(1),
            Some(ShotViewerHit::Delete) => {
                return self.shots.get(self.at).cloned().map(Outcome::AskDelete);
            }
            Some(ShotViewerHit::Close) | None => return Some(Outcome::Close),
        }
        None
    }

    /// Show the screenshot `by` from the one showing, going round.
    fn step(&mut self, by: isize) {
        let n = self.shots.len() as isize;
        self.at = (self.at as isize + by).rem_euclid(n.max(1)) as usize;
    }

    /// Screenshot `path` was deleted: the viewer goes on with the others.
    /// Whether none is left.
    pub fn dropped(&mut self, path: &Path) -> bool {
        self.shots.retain(|p| p != path);
        self.at = self.at.min(self.shots.len().saturating_sub(1));
        self.shots.is_empty()
    }
}

impl Gerdr {
    /// Open the viewer on screenshot `n` of criterion `i` of the feature on
    /// the tab.
    pub(crate) fn open_shot_viewer(&mut self, i: usize, n: usize) {
        let Some((feature, row)) = (self
            .ui
            .overlays
            .feature_tab
            .panel_feature(&self.engine.view.features))
        .and_then(|f| {
            let row = self.criterion_rows(f).into_iter().nth(i)?;
            Some(((f.project.clone(), f.slug.clone()), row))
        }) else {
            return;
        };
        if row.shots.is_empty() {
            return self.show_warning(format!("{} has no screenshots", row.id));
        }
        self.select_criterion(i);
        self.ui.overlays.shot_viewer = Some(ShotViewer {
            at: n.min(row.shots.len() - 1),
            shots: row.shots,
            title: format!("{} \u{b7} {}", row.id, row.title),
            feature,
            id: row.id,
            hover: None,
        });
    }

    pub(crate) fn close_shot_viewer(&mut self) {
        self.ui.overlays.shot_viewer = None;
    }

    /// What the viewer shows, while it is open.
    pub(crate) fn shot_viewer_view(&self) -> Option<chrome::ShotViewerView> {
        let viewer = self.ui.overlays.shot_viewer.as_ref()?;
        let path = viewer.shots.get(viewer.at)?.clone();
        Some(chrome::ShotViewerView {
            size: crate::features::stages::shot_images::size(&path),
            path,
            title: viewer.title.clone(),
            at: viewer.at,
            of: viewer.shots.len(),
            hover: viewer.hover,
        })
    }

    /// The viewer as the last frame drew it, while it is open.
    fn shot_viewer_drawn(&self) -> Option<&chrome::ShotViewerLayout> {
        let drawn = self.chrome.drawn().shot_viewer.as_ref();
        drawn.filter(|_| self.ui.overlays.shot_viewer.is_some())
    }

    /// The pointer moved to `pos`: the button under it lights up.
    pub(crate) fn shot_viewer_hover(&mut self, pos: Point<f64, Logical>) {
        let hit = (self.shot_viewer_drawn()).and_then(|l| chrome::shot_viewer_hit(l, pos));
        if let Some(viewer) = self.ui.overlays.shot_viewer.as_mut() {
            viewer.hover = hit;
        }
    }

    /// A press at `pos`: what its button says, else it closes.
    pub(crate) fn shot_viewer_click(&mut self, pos: Point<f64, Logical>) {
        // Not drawn yet: nothing to press.
        let Some(layout) = self.shot_viewer_drawn() else {
            return;
        };
        let hit = chrome::shot_viewer_hit(layout, pos);
        let outcome = (self.ui.overlays.shot_viewer.as_mut()).and_then(|v| v.press(hit));
        self.apply_shot(outcome);
    }

    /// A key while it is open (see `ShotViewer::key`).
    pub(crate) fn shot_viewer_key(&mut self, mods: &ModifiersState, sym: Keysym) {
        let outcome = (self.ui.overlays.shot_viewer.as_mut()).and_then(|v| v.key(mods, sym));
        self.apply_shot(outcome);
    }

    /// Do what the viewer asked: deleting a screenshot asks first; its file
    /// goes, and it goes from its criterion's failure.
    fn apply_shot(&mut self, outcome: Option<Outcome>) {
        match outcome {
            Some(Outcome::AskDelete(path)) => {
                let Some(viewer) = self.ui.overlays.shot_viewer.as_ref() else {
                    return;
                };
                let (project, slug) = viewer.feature.clone();
                let id = viewer.id.clone();
                self.ask_delete_shot_of(project, slug, id, &path);
            }
            Some(Outcome::Close) => self.close_shot_viewer(),
            None => {}
        }
    }

    /// Ask to delete screenshot `n` of criterion row `i` of the feature on
    /// the tab (its × on the page).
    pub(crate) fn ask_delete_row_shot(&mut self, i: usize, n: usize) {
        let Some((project, slug, id, path)) = (self
            .ui
            .overlays
            .feature_tab
            .panel_feature(&self.engine.view.features))
        .and_then(|f| {
            let row = self.criterion_rows(f).into_iter().nth(i)?;
            let path = row.shots.get(n)?.clone();
            Some((f.project.clone(), f.slug.clone(), row.id, path))
        }) else {
            return;
        };
        self.select_criterion(i);
        self.ask_delete_shot_of(project, slug, id, &path);
    }

    /// Ask to delete screenshot `path` of criterion `id` of feature `slug`
    /// of `project`.
    fn ask_delete_shot_of(&mut self, project: String, slug: String, id: String, path: &Path) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let Some(name) = name else { return };
        self.ask(
            "Delete this screenshot?".into(),
            format!("{name} goes from {id}'s failure and from disk. This can't be undone."),
            "Delete",
            crate::ui::confirm::Then::DeleteShot {
                project,
                slug,
                id,
                name,
            },
        );
    }

    /// Delete screenshot `name` of criterion `id` of feature `slug` of
    /// `project`: off its failure, then its file; the viewer goes on with
    /// the others, or closes when none is left.
    pub(crate) fn delete_shot(&mut self, project: &str, slug: &str, id: &str, name: &str) {
        if self.feature_writer(project, slug).is_some() {
            return self.take_feature(project, slug, None);
        }
        let (id_, name_) = (id.to_owned(), name.to_owned());
        let act = crate::flow::Act::DeleteShot {
            id: id_,
            name: name_,
        };
        if !self.flow_act::<bool>(project, slug, act) {
            return;
        }
        let path = shot_path(project, slug, name);
        if (self.ui.overlays.shot_viewer.as_mut()).is_some_and(|v| v.dropped(&path)) {
            self.close_shot_viewer();
        }
    }
}

/// Its glue to the popup router (see `crate::overlay::Popup`).
pub(crate) struct ShotViewerPopup;

/// Where screenshot `name` of feature `slug` is kept.
fn shot_path(project: &str, slug: &str, name: &str) -> std::path::PathBuf {
    let dir = crate::feature::store::dir(None, project, slug);
    dir.join(crate::feature::manual::SHOTS_DIR).join(name)
}

impl crate::flow::engine::Engine {
    /// Delete screenshot `name` of criterion `id` of feature `slug`: off its
    /// failure, then its file. Whether it was on it; why not is said.
    pub(crate) fn delete_shot(&mut self, project: &str, slug: &str, id: &str, name: &str) -> bool {
        let dropped = (self.feature_mut(project, slug))
            .is_some_and(|f| crate::feature::manual::drop_shot(&mut f.manual, id, name));
        if !dropped {
            self.show_warning(format!("{id} no longer has {name}"));
            return false;
        }
        self.save_feature(project, slug);
        let path = shot_path(project, slug, name);
        match std::fs::remove_file(&path) {
            // A file already gone is as good as deleted.
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!("deleting screenshot {}: {err}", path.display());
                self.show_error(format!(
                    "{name} is off {id}, but gerdr couldn't delete its file: {err}"
                ));
            }
            _ => self.show_success(format!("Screenshot {name} deleted")),
        }
        true
    }
}

impl crate::overlay::Popup for ShotViewerPopup {
    fn facts(&self) -> crate::overlay::Facts {
        crate::overlay::Facts::dialog("the screenshot viewer", false)
    }

    fn open_in(&self, ui: &crate::ui::Ui) -> Option<bool> {
        Some(ui.overlays.shot_viewer.is_some())
    }

    fn panel(&self, g: &Gerdr) -> Option<chrome::Rect> {
        Some(g.shot_viewer_drawn()?.panel)
    }

    fn press(&self, g: &mut Gerdr, pos: Point<f64, Logical>, _button: u32) {
        g.shot_viewer_click(pos);
    }

    fn control_at(&self, g: &Gerdr, pos: Point<f64, Logical>) -> bool {
        (g.shot_viewer_drawn()).is_some_and(|l| chrome::shot_viewer_hit(l, pos).is_some())
    }

    fn hover(
        &self,
        g: &mut Gerdr,
        pos: Point<f64, Logical>,
    ) -> Option<crate::ui::tooltip::Tooltip> {
        g.shot_viewer_hover(pos);
        None
    }

    /// Done right away, as it always was: it asks for nothing later.
    fn key(
        &self,
        g: &mut Gerdr,
        mods: &ModifiersState,
        sym: Keysym,
        _typed: Keysym,
    ) -> Option<crate::overlay::Later> {
        g.shot_viewer_key(mods, sym);
        None
    }

    fn close(&self, g: &mut Gerdr) {
        g.close_shot_viewer();
    }

    /// A dialog without a field never repeated a held key.
    fn repeats(&self, _sym: Keysym, _took: bool) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewer(n: usize) -> ShotViewer {
        ShotViewer {
            shots: (0..n)
                .map(|i| PathBuf::from(format!("/s/{i}.png")))
                .collect(),
            at: 0,
            feature: ("shop".into(), "csv".into()),
            id: "C1".into(),
            title: "C1 · Exports".into(),
            hover: None,
        }
    }

    fn mods(alt: bool, shift: bool) -> ModifiersState {
        ModifiersState {
            alt,
            shift,
            ..Default::default()
        }
    }

    #[test]
    fn left_and_right_step_round_and_only_bare() {
        let mut v = viewer(3);
        let bare = mods(false, false);
        assert_eq!(v.key(&bare, Keysym::Left), None);
        assert_eq!(v.at, 2);
        assert_eq!(v.key(&bare, Keysym::l), None);
        assert_eq!(v.key(&bare, Keysym::Right), None);
        assert_eq!(v.at, 1);
        assert_eq!(v.key(&bare, Keysym::h), None);
        assert_eq!(v.at, 0);
        // With Shift they do nothing.
        assert_eq!(v.key(&mods(false, true), Keysym::Right), None);
        assert_eq!(v.at, 0);
        assert_eq!(v.press(Some(ShotViewerHit::Next)), None);
        assert_eq!(v.at, 1);
    }

    #[test]
    fn delete_asks_for_the_one_showing_and_leaves_it_there() {
        let mut v = viewer(2);
        v.at = 1;
        let bare = mods(false, false);
        let asked = Some(Outcome::AskDelete("/s/1.png".into()));
        assert_eq!(v.key(&bare, Keysym::Delete), asked);
        assert_eq!(v.press(Some(ShotViewerHit::Delete)), asked);
        assert_eq!(v.shots.len(), 2);
        assert_eq!(v.key(&mods(true, false), Keysym::Delete), None);
    }

    #[test]
    fn esc_alt_i_close_and_a_press_off_the_buttons_too() {
        let mut v = viewer(1);
        let close = Some(Outcome::Close);
        assert_eq!(v.key(&mods(false, false), Keysym::Escape), close);
        assert_eq!(v.key(&mods(true, false), Keysym::i), close);
        assert_eq!(v.key(&mods(false, false), Keysym::i), None);
        assert_eq!(v.press(Some(ShotViewerHit::Close)), close);
        assert_eq!(v.press(None), close);
    }

    #[test]
    fn a_deleted_shot_leaves_the_others_and_the_last_one_closes_it() {
        let mut v = viewer(3);
        v.at = 2;
        assert!(!v.dropped(Path::new("/s/2.png")));
        assert_eq!((v.shots.len(), v.at), (2, 1));
        assert!(!v.dropped(Path::new("/s/9.png")));
        assert!(!v.dropped(Path::new("/s/0.png")));
        assert_eq!(v.at, 0);
        assert!(v.dropped(Path::new("/s/1.png")));
    }
}

//! What a gerdr with a window adds to `shot_viewer`.

use super::*;
use crate::{
    Gerdr, chrome,
    geometry::{Logical, Point},
};

impl Gerdr {
    /// Open the viewer on screenshot `n` of criterion `i` of the feature on
    /// the tab.
    pub(crate) fn open_shot_viewer(&mut self, i: usize, n: usize) {
        let Some((feature, row)) = (self
            .ui
            .overlays
            .feature_tab
            .panel_feature(&self.view.features))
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
            .panel_feature(&self.view.features))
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

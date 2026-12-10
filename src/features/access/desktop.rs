//! What a gerdr with a window adds to `access`.

use super::*;

impl Features {
    /// Why feature `slug` can't change its repositories now, said; `false`
    /// when it can.
    pub(crate) fn repos_locked(
        &mut self,
        ui: &mut crate::ui::toast::Ui,
        busy: bool,
        project: &str,
        slug: &str,
    ) -> bool {
        let Some(feature) = self.feature(project, slug) else {
            ui.show_warning("That feature is gone".into());
            return true;
        };
        let title = feature.title.clone();
        if !linkable(feature) {
            ui.show_warning(format!(
                "\u{201c}{title}\u{201d} has shipped; its repositories can't change now"
            ));
            return true;
        }
        if busy {
            ui.show_warning(format!(
                "\u{201c}{title}\u{201d} is busy; try again once it is done"
            ));
            return true;
        }
        false
    }

    /// Whether the Ship page's ticks of feature `slug` can change now; else
    /// says why not.
    pub(crate) fn ship_plan_open(
        &mut self,
        ui: &mut crate::ui::toast::Ui,
        busy: bool,
        project: &str,
        slug: &str,
    ) -> bool {
        if !busy {
            return true;
        }
        let title = (self.feature(project, slug)).map_or(String::new(), |f| f.title.clone());
        ui.show_warning(format!(
            "\u{201c}{title}\u{201d} is busy; try again once it is done"
        ));
        false
    }
}

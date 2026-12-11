//! What a gerdr with a window adds to `fix`.

use crate::Gerdr;

impl Gerdr {
    /// Say `text`, why shipping feature `slug` stopped, with a way to have
    /// an agent plan its fix.
    pub(crate) fn ship_failed(&mut self, project: &str, slug: &str, text: String) {
        let action =
            crate::ui::menu::MenuAction::FixShipProblem(project.to_owned(), slug.to_owned());
        let fix = Some(("Plan fix".to_owned(), action));
        self.toast_with(text, crate::ui::toast::Level::Error, fix);
    }

    /// Have an agent fix why shipping feature `slug` stopped (see the
    /// flow's own): its tab opens in the feature's workspace.
    pub(crate) fn fix_ship_problem(&mut self, project: &str, slug: &str, planning: bool) {
        if self.ensure_feature_workspace(project, slug).is_none() {
            return;
        }
        let run = crate::features::shipping::run::ShipRun::FixProblem { planning };
        self.ship_run(project, slug, run);
    }
}

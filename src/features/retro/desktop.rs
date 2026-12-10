//! What a gerdr with a window adds to `retro`.

use super::*;

impl Gerdr {
    /// Start done feature `slug`'s retro as its page's button asks: its
    /// retro agent still there is closed first, once asked; it waits while
    /// that one works.
    pub(crate) fn ask_retro(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return self.show_warning("That feature is gone".into());
        };
        if live_retro(feature).is_none() {
            return self.retro_with_skills(project, slug);
        }
        if self.view.retro_agent(feature).busy() {
            return self.show_warning(WRITING.into());
        }
        self.ask_retro_again(project, slug);
    }

    /// Start done feature `slug`'s retro again, as the user said: its quiet
    /// retro agent closes only once the new one starts (`start_retro`), so
    /// cancelling the skills question keeps it.
    pub(crate) fn retro_again(&mut self, project: &str, slug: &str) {
        self.retro_with_skills(project, slug);
    }

    /// Start done feature `slug`'s retro: first asking to install the
    /// skills it works by where they aren't.
    fn retro_with_skills(&mut self, project: &str, slug: &str) {
        let wanted: Vec<String> = (super::super::project_run::RETRO_SKILLS.iter())
            .map(|n| (*n).to_owned())
            .collect();
        let without = crate::ui::confirm::Then::StartRetro {
            project: project.to_owned(),
            slug: slug.to_owned(),
        };
        if !self.ask_skills(&wanted, "retro", without) {
            self.flow_act::<()>(project, slug, crate::flow::Act::StartRetro { sent: None });
        }
    }
}

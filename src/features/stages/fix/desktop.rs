//! What a gerdr with a window adds to `fix`.

use super::*;
use crate::{Gerdr, ui::confirm::Then};

impl Gerdr {
    /// Start the fix round `start` of feature `slug` again.
    fn start_fixes(&mut self, project: &str, slug: &str, start: FixStart) {
        match start {
            FixStart::CodeReview { text, unplanned } => self.feature_send_back(text, unplanned),
            FixStart::ShipProblem { planning } => self.fix_ship_problem(project, slug, planning),
            start => {
                if let FixStart::Findings { .. } = start {
                    self.feature_save_review();
                }
                self.flow_act::<()>(project, slug, start.act());
            }
        }
    }

    /// The user picked the agent of the fix round `again` of feature `slug`
    /// (`ask_fix_agent`): a fresh one each round or the open one, as the
    /// page's switch picks it, and the round starts again without asking.
    pub(crate) fn fix_agent_picked(
        &mut self,
        project: &str,
        slug: &str,
        fresh: bool,
        again: FixStart,
    ) {
        let picked = crate::flow::Act::FreshFixes {
            fresh,
            picked: true,
        };
        self.flow_act::<()>(project, slug, picked);
        self.start_fixes(project, slug, again);
    }

    /// Send the fixes of feature `slug`'s last round, over, once more: its
    /// boxes in the build log are unticked, so it is over only once the agent
    /// ticks each again. The user asks for it by its name, with nothing new
    /// to send from where the feature is.
    pub(crate) fn resend_fixes(&mut self, project: &str, slug: &str) {
        if self.flow_act::<bool>(project, slug, crate::flow::Act::FixesGo { go: Go::Again }) {
            self.show_build_agent(project, slug);
        }
    }

    /// Ask before dropping the open round of feature `slug`.
    pub(crate) fn ask_drop_fix_plan(&mut self, project: String, slug: String) {
        let planned = (self.feature(&project, &slug))
            .and_then(|f| f.fix_round.as_ref())
            .is_none_or(FixRound::has_plan);
        let (question, body, action) = match planned {
            true => (
                "Drop this fix plan?",
                format!(
                    "What it was to fix comes back where it was, and its agent isn't stopped.\n{} stays in its folder until the next round.",
                    fix_round::FILE
                ),
                "Drop plan",
            ),
            false => (
                "Drop this fix round?",
                "What it was to fix comes back where it was, and its agent isn't stopped."
                    .to_owned(),
                "Drop round",
            ),
        };
        self.ask(
            question.to_owned(),
            body,
            action,
            Then::DropFixPlan { project, slug },
        );
    }
}

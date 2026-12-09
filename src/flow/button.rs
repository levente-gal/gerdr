//! What a button the flow puts on a toast or an ask does, in words every
//! client reads (ADR 0018): no desktop type goes over the wire. Each client
//! does it its own way (`Gerdr::engine_said` on a desktop).

use serde::{Deserialize, Serialize};

use crate::features::stages::{doc_review::DocFile, fix::FixStart};

use super::Act;

/// What pressing a flow button does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    /// Have the flow do `act` to feature `slug` of `project`.
    Act {
        project: String,
        slug: String,
        act: Act,
    },
    /// Show `target`.
    Open(Target),
    /// Pause the agents, or resume them.
    PauseAgents,
    /// Send feature `slug`'s fixes to a fresh Build agent or to the open one
    /// (`fresh`), and start them again (`again`).
    FixAgent {
        project: String,
        slug: String,
        fresh: bool,
        again: FixStart,
    },
}

/// What a flow button shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// Feature `slug`'s file `file`, to review.
    Doc {
        project: String,
        slug: String,
        file: DocFile,
    },
    SetupLog {
        project: String,
        slug: String,
    },
    SandboxLog {
        project: String,
        slug: String,
    },
    Feature {
        project: String,
        slug: String,
    },
    /// Where feature `slug`'s Verify checks are set.
    Checks {
        project: String,
        slug: String,
    },
}

impl Button {
    pub fn act(project: &str, slug: &str, act: Act) -> Self {
        Self::Act {
            project: project.to_owned(),
            slug: slug.to_owned(),
            act,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_go_over_the_wire_and_back() {
        let (project, slug) = ("p".to_owned(), "f".to_owned());
        let buttons = [
            Button::act("p", "f", Act::FindingsGo { unplanned: true }),
            Button::Open(Target::Doc {
                project: project.clone(),
                slug: slug.clone(),
                file: DocFile::FixPlan,
            }),
            Button::Open(Target::Feature { project, slug }),
            Button::PauseAgents,
            Button::FixAgent {
                project: "p".into(),
                slug: "f".into(),
                fresh: true,
                again: FixStart::Verify { unplanned: false },
            },
        ];
        for button in buttons {
            let json = serde_json::to_string(&button).unwrap();
            assert_eq!(
                serde_json::from_str::<Button>(&json).unwrap(),
                button,
                "{json}"
            );
        }
    }
}

//! The new feature and review dialogs, and the sidebar's feature cards.

use super::*;
use crate::github::ci::CiState;

/// The new feature and review dialogs, and the sidebar's feature cards.
pub(super) fn feature_cases() -> Vec<Case> {
    let dialogs: [Named<crate::chrome::NewFeatureView>; 4] = [
        ("new_feature", new_feature),
        ("new_feature_bases", new_feature_bases),
        ("new_review", new_review),
        ("new_review_pulls", new_review_pulls),
    ];
    let sidebars: [Named<SidebarView>; 4] = [
        ("sidebar_features", features_sidebar),
        ("sidebar_feature_workspace", feature_workspace_sidebar),
        ("sidebar_needs_you", needs_you_sidebar),
        ("sidebar_no_features", no_features_sidebar),
    ];
    let dialogs = dialogs.map(|(name, view)| {
        case(name, move |painter, theme, scale| {
            let size = FEATURE_OUTPUT.into();
            let panel = crate::chrome::new_feature_layout(size, 3, false, &[]).panel;
            let buffer = painter.new_feature_dialog(&view(), size, scale, theme.palette());
            (buffer, shadowed(panel.size.w, scale))
        })
    });
    let sidebars = sidebars.map(|(name, view)| {
        case(name, move |painter, theme, scale| {
            let size = (SIDEBAR_W, 520).into();
            let buffer = painter.sidebar_view(&view(), size, scale, theme.palette());
            (buffer, px(SIDEBAR_W, scale))
        })
    });
    dialogs.into_iter().chain(sidebars).collect()
}

/// The new feature dialog over three repositories, the second unticked,
/// and a linked project's one, the keyboard on the title.
pub(super) fn new_feature() -> crate::chrome::NewFeatureView {
    let repo = |name: &str, base: &str, touched: bool| crate::chrome::NewFeatureRepo {
        name: name.into(),
        place: if touched { "linked" } else { "left out" }.into(),
        touched,
        fixed: false,
        base: Some(format!("from {base}")),
        ci: None,
    };
    crate::chrome::NewFeatureView {
        heading: "New feature in \u{201c}aft\u{201d}".into(),
        title: Line::from("Bulk export of invoices"),
        hint: crate::chrome::TITLE_HINT,
        field_focus: true,
        focus: None,
        slots: 4,
        root: "~/Work/aft".into(),
        root_failed: false,
        projects: "Projects: aft (home) \u{b7} billing".into(),
        link: crate::chrome::LINK_BUTTON[0],
        repos: vec![
            repo("api", "dev", true),
            repo("shared", "main", false),
            repo("web", "feature/a-branch-name-too-long-for-its-button", true),
            repo("billing: ledger", "main", false),
        ],
        top: 0,
        error: None,
        hover: Some(crate::chrome::NewFeatureHit::Button(1)),
        keys: vec![
            ("Tab", "next"),
            ("Space", "tick"),
            ("Alt+B", "base branch"),
            ("Ctrl+Shift+L", "link project"),
            ("Esc", "clear"),
        ],
        create: crate::chrome::NEW_FEATURE_BUTTONS[crate::chrome::CREATE],
        choosing: false,
        reviewers: Vec::new(),
        reviewer_focus: false,
    }
}

/// The new feature dialog's list of a repository's branches, filtered, the
/// keyboard on the one it starts from.
pub(super) fn new_feature_bases() -> crate::chrome::NewFeatureView {
    let row = |name: &str, place: &str, touched| crate::chrome::NewFeatureRepo {
        name: name.into(),
        place: place.into(),
        touched,
        fixed: false,
        base: None,
        ci: None,
    };
    crate::chrome::NewFeatureView {
        title: Line::from("de"),
        hint: "Filter branches",
        focus: Some(0),
        slots: 4,
        heading: "Base branch of \u{201c}assettag-mobile\u{201d}".into(),
        root: "Pick the branch assettag-mobile starts from".into(),
        choosing: true,
        repos: vec![
            row("dev", "default", true),
            row("feature/decode", "", false),
        ],
        hover: None,
        keys: vec![
            ("Tab", "next"),
            ("Enter", "use branch"),
            ("Ctrl+Shift+L", "link project"),
            ("Esc", "clear"),
        ],
        ..new_feature()
    }
}

/// The new feature dialog picking pull requests to review: two picked, the
/// same branch's suggested, one repository with none; Claude Code reviews.
pub(super) fn new_review() -> crate::chrome::NewFeatureView {
    let repo = |name: &str, place: &str, button: &str, touched| crate::chrome::NewFeatureRepo {
        name: name.into(),
        place: place.into(),
        touched,
        fixed: false,
        base: Some(button.into()),
        ci: None,
    };
    crate::chrome::NewFeatureView {
        heading: "Review pull requests in \u{201c}aft\u{201d}".into(),
        title: Line::default(),
        hint: crate::chrome::REVIEW_TITLE_HINT,
        root: "#31 of web picked too: same branch fix-login".into(),
        repos: vec![
            repo("api", "Fix the login redirect \u{b7} @bob", "#12", true),
            repo("shared", "no open pull request", "Pick\u{2026}", false),
            repo("web", "Login page shows the error \u{b7} @bob", "#31", true),
            repo("billing: ledger", "left out", "Pick\u{2026}", false),
        ],
        keys: vec![
            ("Tab", "next"),
            ("Space", "pick or leave out"),
            ("Alt+B", "pull request"),
            ("Ctrl+Shift+L", "link project"),
            ("Esc", "close"),
        ],
        reviewers: agent_chips(0, false),
        ..new_feature()
    }
    .with_ci(&[Some(CiState::Passed), None, Some(CiState::Running), None])
}

/// The review dialog's list of a repository's open pull requests, the
/// keyboard on the one picked.
pub(super) fn new_review_pulls() -> crate::chrome::NewFeatureView {
    let row = |name: &str, place: &str, touched| crate::chrome::NewFeatureRepo {
        name: name.into(),
        place: place.into(),
        touched,
        fixed: false,
        base: None,
        ci: None,
    };
    crate::chrome::NewFeatureView {
        title: Line::default(),
        hint: "Filter pull requests",
        focus: Some(0),
        choosing: true,
        root: "Open pull requests of web".into(),
        repos: vec![
            row(
                "#31 Login page shows the error",
                "@bob \u{b7} fix-login",
                true,
            ),
            row(
                "#29 Bump the date library",
                "@renovate \u{b7} renovate/date-fns \u{b7} draft",
                false,
            ),
        ],
        hover: None,
        keys: vec![
            ("Tab", "next"),
            ("Enter", "pick"),
            ("Ctrl+Shift+L", "link project"),
            ("Esc", "back"),
        ],
        ..new_review()
    }
    .with_ci(&[Some(CiState::Passed), Some(CiState::Failed)])
}

impl crate::chrome::NewFeatureView {
    /// Its rows' CI marks, `ci` in order.
    fn with_ci(mut self, ci: &[Option<CiState>]) -> Self {
        for (repo, ci) in self.repos.iter_mut().zip(ci) {
            repo.ci = *ci;
        }
        self
    }
}

/// A mark per stage, the first `done` of them done.
pub(super) fn stage_marks(done: usize) -> Vec<NodeMark> {
    (0..crate::feature::Stage::ALL.len())
        .map(|i| match i {
            i if i < done => NodeMark::Done,
            i if i == done => NodeMark::Current,
            _ => NodeMark::Later,
        })
        .collect()
}

/// A feature's card at `stage`, the ones before it done.
pub(super) fn card(stage: Stage, line: &str, tone: CardTone) -> FeatureCard {
    let done = Stage::ALL.iter().position(|s| *s == stage).unwrap_or(0);
    FeatureCard {
        marks: stage_marks(done),
        stage: Some(stage),
        line: line.into(),
        tone,
        gate: tone == CardTone::Waits,
        repos: 1,
    }
}

/// The sidebar with a feature's own workspace, its header showing the
/// feature's title and stage marks (the pointer on them), and another
/// feature with none open under the workspaces.
pub(super) fn feature_workspace_sidebar() -> SidebarView {
    use crate::chrome::FeatureRowView;
    let mut workspaces = workspaces();
    let feature = &mut workspaces[1];
    feature.name = "Bulk export of invoices".into();
    feature.feature = Some(FeatureCard {
        repos: 3,
        ..card(Stage::Verify, "Verify \u{b7} running", CardTone::Working)
    });
    SidebarView {
        workspaces,
        agents: agents(),
        active: Some(1),
        project: Some("aft".into()),
        header_lit: false,
        features: vec![FeatureRowView {
            title: "Faster search".into(),
            card: card(
                Stage::PlanReview,
                "Plan review \u{b7} 3d ago",
                CardTone::Idle,
            ),
        }],
        state: SidebarState {
            rows: vec![
                RowState::default(),
                RowState {
                    hover: 16,
                    stage: Some(3),
                    ..RowState::default()
                },
            ],
            ..SidebarState::default()
        },
    }
}

/// The sidebar with three open features under its workspaces, the second
/// under the pointer, the third turned back to Build as the rail draws it.
pub(super) fn features_sidebar() -> SidebarView {
    use crate::chrome::FeatureRowView;
    SidebarView {
        workspaces: workspaces(),
        agents: agents(),
        active: Some(0),
        project: Some("aft".into()),
        header_lit: false,
        features: vec![
            FeatureRowView {
                title: "Bulk export of invoices".into(),
                card: FeatureCard {
                    repos: 3,
                    ..card(Stage::Build, "Build \u{b7} milestone 2/5", CardTone::Waits)
                },
            },
            FeatureRowView {
                title: "A feature with a title far too long to fit".into(),
                card: card(
                    Stage::ManualTest,
                    "Manual test \u{b7} 1 of 12 passed, far too long",
                    CardTone::Failed,
                ),
            },
            FeatureRowView {
                title: "Turned back".into(),
                card: FeatureCard {
                    marks: Stage::ALL
                        .iter()
                        .map(|stage| match *stage {
                            Stage::Build => NodeMark::Waiting,
                            Stage::Verify => NodeMark::Ran,
                            Stage::AiReview => NodeMark::Paused,
                            s if s < Stage::Build => NodeMark::Done,
                            _ => NodeMark::Later,
                        })
                        .collect(),
                    ..card(
                        Stage::Build,
                        "Build \u{b7} waiting to send",
                        CardTone::Waits,
                    )
                },
            },
        ],
        state: SidebarState {
            features: vec![0, 16, 0],
            feature_dot: Some((1, 2)),
            ..SidebarState::default()
        },
    }
}

/// The features sidebar with its second workspace the active one: the
/// first one's blocked agent goes up into the "Needs you" list.
pub(super) fn needs_you_sidebar() -> SidebarView {
    let mut view = SidebarView {
        active: Some(1),
        ..features_sidebar()
    };
    view.agents[0].iter_mut().for_each(|card| card.inbox = true);
    view
}

/// The sidebar of a project with no feature yet: the Features heading
/// offers to start one, the pointer on its "+".
pub(super) fn no_features_sidebar() -> SidebarView {
    SidebarView {
        features: Vec::new(),
        state: SidebarState {
            features_plus: 16,
            ..SidebarState::default()
        },
        ..features_sidebar()
    }
}

pub(super) const FEATURE_OUTPUT: (i32, i32) = (870, 720);
/// The sidebars' width: gerdr's default, the tightest fit a card has to
/// read in.
pub(super) const SIDEBAR_W: i32 = crate::chrome::SIDEBAR_WIDTH;

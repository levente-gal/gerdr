//! Features made up for tests, with a window or without.

use super::*;
use crate::feature::Mark;

pub(crate) fn repo(name: &str, touched: bool) -> Repo {
    Repo {
        name: name.into(),
        main: PathBuf::from(format!("/work/{name}")),
        base: "main".into(),
        base_commit: "abc123".into(),
        worktree: PathBuf::from(format!("/work/.features/bulk/{name}")),
        touched,
        branch: touched.then(|| "feature/bulk".into()),
        project: None,
    }
}

/// A feature over `repos`, its first `done` stages marked.
pub(crate) fn feature(slug: &str, repos: Vec<Repo>, done: usize) -> Feature {
    Feature {
        version: feature::VERSION,
        kind: Default::default(),
        writer: None,
        slug: slug.into(),
        title: format!("Feature {slug}"),
        project: "acme".into(),
        created: 1_000,
        root: "/work".into(),
        dir: format!("/work/.features/{slug}").into(),
        multi: repos.len() > 1,
        repos,
        links: Vec::new(),
        status: Status::Open,
        run_counts: BTreeMap::new(),
        context: Vec::new(),
        removed: Vec::new(),
        marks: Stage::ALL
            .iter()
            .take(done)
            .map(|s| {
                let mark = Mark {
                    at: 2_000,
                    by: "you".into(),
                    note: String::new(),
                    patch: None,
                };
                (*s, mark)
            })
            .collect(),
        history: Vec::new(),
        shipping: Default::default(),
        ship_plan: Default::default(),
        runs: Default::default(),
        own_agents: Vec::new(),
        research: Vec::new(),
        stage_agents: Default::default(),
        stage_machines: Default::default(),
        setups_elsewhere: Vec::new(),
        came_from: None,
        epoch: 0,
        stage_models: Default::default(),
        stage_efforts: Default::default(),
        effort_defaults: false,
        retro_into: None,
        retro_filed: Vec::new(),
        skills: Vec::new(),
        issue: None,
        fresh_milestones: false,
        milestone_tokens: Vec::new(),
        fresh_fixes: false,
        setup: None,
        checks: Default::default(),
        skip_checks: Default::default(),
        verify: None,
        sandbox: None,
        sandbox_picks: Default::default(),
        review: None,
        plan_review: None,
        viewed: Default::default(),
        manual: None,
        fix_round: None,
        last_fix_round: None,
        verify_fixes: Vec::new(),
        verify_failed: Vec::new(),
        fix_asked: Default::default(),
        comment_fixes: Vec::new(),
        ran_once: Default::default(),
        fix_rounds: 0,
        past_rounds: Vec::new(),
        drafts: Vec::new(),
        carry: None,
        unverified: None,
        checks_due: false,
        back_from: None,
    }
}

pub(crate) fn in_round(mut f: Feature, stage: Stage, phase: FixPhase) -> Feature {
    f.fix_round = Some(FixRound {
        n: 1,
        what: "Verify failures".into(),
        input: "/d/a.md".into(),
        stage,
        phase,
        sent_back: 0,
        asked: 1_000,
        ready: (phase == FixPhase::Ready).then_some(1_100),
        stalled: None,
        give_back: Default::default(),
        items: Vec::new(),
        done: 0,
        groups: Vec::new(),
        group: 0,
        asking: None,
        ended: None,
        trail: Default::default(),
    });
    f
}

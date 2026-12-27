//! The web feature tab's HTML for made-up features, every page of each and
//! some of their files, kept in `golden/feature-tab.html`: a change to how
//! the tab is built that changes what it draws shows as a changed byte.
//! `GERDR_GOLDEN=write` writes the file again.

use std::path::Path;

use super::shell::{Look, Place, Tab};
use super::*;
use crate::feature::agents::{ResearchRun, StageRun};
use crate::feature::fix_round::FixPhase;
use crate::feature::plan_review::{Evidence, PlanReview, Suggestion};
use crate::feature::review_import::{AiReview, Finding, FindingState};
use crate::feature::{Event, RepoPlan, Route};
use crate::features::fixtures::{in_round, repo};
use crate::features::page_state::ClientPage;
use crate::features::starting;
use crate::flow::view::View;

const GOLDEN: &str = "src/phone/golden/feature-tab.html";
/// When the made-up features' times start: ten days ago, so what the
/// pages say of them reads the same each day.
fn t0() -> u64 {
    static T0: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *T0.get_or_init(|| crate::sys::clock::now_secs() - 10 * 86_400)
}

/// `x` seconds after `t0`.
fn t(x: u64) -> u64 {
    t0() + x
}

/// Feature `slug` over `repos`, its first `done` stages marked, dated
/// from `t0`.
fn feature(slug: &str, repos: Vec<crate::feature::Repo>, done: usize) -> Feature {
    let mut f = crate::features::fixtures::feature(slug, repos, done);
    f.created = t(1_000);
    for mark in f.marks.values_mut() {
        mark.at = t(2_000);
    }
    f
}

/// Feature `slug`'s tab as the web draws it from `view`, at `look`.
fn render(
    view: &View,
    store: &projects::Store,
    project: &Project,
    slug: &str,
    look: Look,
) -> String {
    let mut tab = feature_tab::built(
        view,
        store,
        project,
        slug,
        look.stage,
        ClientPage::default(),
    );
    if let feature_tab::FeatureTab::Page(page) = &mut tab {
        feature_tab::add_files(page, &project.id, slug);
        feature_tab::add_reviews(view, &project.id, slug, page);
        page.now = t(2_100);
    }
    let place = Place {
        project: project.id.clone(),
        workspace: None,
        feature: Some(slug.to_owned()),
        tab: Some(Tab::Feature(slug.to_owned())),
        look,
        client: "c".into(),
        mobile: false,
    };
    let doc = |name: &str| {
        let review = view.web_doc_review(&project.id, slug, name);
        feature_tab::doc_read(&project.id, slug, name, Ok(review))
    };
    shell_feature::tab_of(&place, slug, &tab, &doc).into_string()
}

fn run(agent: &str, pane: Option<&str>, ready: Option<u64>) -> StageRun {
    StageRun {
        n: 1,
        agent: agent.into(),
        pane: pane.map(str::to_owned),
        started: t(2_000),
        phase: crate::feature::run::Phase::gate_if(ready),
        ..StageRun::default()
    }
}

fn history(f: &mut Feature, lines: &[&str]) {
    for (i, what) in lines.iter().enumerate() {
        f.history.push(Event {
            at: t(2_000 + i as u64 * 30),
            what: (*what).into(),
        });
    }
}

/// The made-up features, each at another stage, and the files they have.
fn features() -> (Vec<Feature>, Vec<(&'static str, &'static str, String)>) {
    let api = || vec![repo("api", true)];
    let mut files = Vec::new();
    let mut file = |slug, name, text: &str| files.push((slug, name, text.to_owned()));

    let mut discover = feature("discover", api(), 0);
    discover.runs.insert(
        Stage::Discover,
        run("Claude Code", Some("p9"), Some(t(2_050))),
    );
    let research = |id, pane: Option<&str>, done| ResearchRun {
        id,
        question: format!("Which {id}?"),
        why: Some("It picks the store <b>".into()),
        agent: "claude".into(),
        pane: pane.map(Into::into),
        started: Some(t(1_500)),
        done,
        ..ResearchRun::default()
    };
    discover.research = vec![
        research(1, Some("p7"), None),
        research(2, None, Some(t(1_600))),
    ];
    history(&mut discover, &["Started", "Brief <written>"]);
    file(
        "discover",
        "brief.md",
        "# Brief\n\nMake it **dark**.\n\n## Acceptance criteria\n\n- [ ] It is dark\n",
    );
    file("discover", "idea.md", "An idea.\n");
    file("discover", "research-R2.md", "# R2\n\nRedis.\n");

    let mut plan = feature("plan", api(), 1);
    plan.runs
        .insert(Stage::Plan, run("Codex", Some("p2"), Some(t(2_060))));
    file(
        "plan",
        "plan.md",
        "# Plan\n\n1. Do this\n2. Then <that>\n\n```rust\nfn main() {}\n```\n",
    );
    file("plan", "brief.md", "# Brief\n");

    let mut plan_review = feature("plan-review", api(), 2);
    plan_review
        .runs
        .insert(Stage::PlanReview, run("Codex", None, Some(t(2_070))));
    let suggestion = |id: &str, title: &str| Suggestion {
        id: id.into(),
        run: 1,
        title: title.into(),
        why: "Because.".into(),
        change: "Change it.".into(),
        plan_quote: "- Store it in Redis".into(),
        evidence: vec![Evidence {
            repo: "api".into(),
            file: "src/cache.rs".into(),
            line: 40,
            quote: "fn put(k: &str) {}".into(),
            found: Some(false),
        }],
        ..Suggestion::default()
    };
    plan_review.plan_review = Some(PlanReview {
        suggestions: vec![
            suggestion("r1-1", "Use a map"),
            suggestion("r1-2", "Name it <well>"),
        ],
        ..PlanReview::default()
    });
    file("plan-review", "plan.md", "# Plan\n");

    let mut build = feature("build", api(), 3);
    build
        .runs
        .insert(Stage::Build, run("Claude Code", Some("p1"), None));
    // Its worktree is there, so it may be abandoned; its sandbox's Prepare failed.
    build.repos[0].worktree = std::env::temp_dir();
    let log = crate::feature::sandbox_run::prepare_log(
        &crate::features::stages::gerdr_sandbox::sandbox_dir("acme", "build"),
    );
    build.sandbox = Some(crate::feature::sandbox_run::SandboxRun {
        started: t(2_000),
        failed: Some("npm ci failed".into()),
        failed_step: Some(Box::new(crate::feature::sandbox_run::FailedStep {
            shown: "npm ci".into(),
            line: "npm ci".into(),
            log,
            ..Default::default()
        })),
        ..Default::default()
    });
    history(&mut build, &["Plan approved", "Build started"]);
    file(
        "build",
        "plan.md",
        "# Plan\n\n## Milestones\n\n- [x] One\n- [ ] Two\n",
    );
    file("build", "setup.log", "npm install\nok\n");

    let mut verify = in_round(
        feature("verify", api(), 4),
        Stage::Verify,
        FixPhase::Planning,
    );
    if let Some(round) = &mut verify.fix_round {
        round.asked = t(1_900);
        round.plan_ready(Vec::new(), t(2_000));
    }
    verify
        .runs
        .insert(Stage::Build, run("Claude Code", Some("p1"), None));
    file("verify", "fix-plan.md", "# Fix plan\n\n- Fix the test\n");
    file("verify", "evidence.md", "# Evidence\n");

    let mut ai_review = feature("ai-review", api(), 5);
    ai_review
        .runs
        .insert(Stage::AiReview, run("Codex", Some("p3"), Some(t(2_050))));
    let states = [
        FindingState::Open,
        FindingState::Fix,
        FindingState::Sent,
        FindingState::Dismissed,
    ];
    let findings = (states.iter().enumerate())
        .map(|(i, state)| Finding {
            id: format!("r1-{}", i + 1),
            state: *state,
            title: format!("Finding <{i}>"),
            file: format!("src/{i}.rs"),
            placed: true,
            ..Finding::default()
        })
        .collect();
    ai_review.review = Some(AiReview {
        n: 1,
        findings,
        ..AiReview::default()
    });

    let code_review = feature("code-review", api(), 6);
    let manual = feature("manual", api(), 7);

    let mut ship = feature("ship", api(), 8);
    ship.ship_plan
        .repos
        .insert("api".into(), RepoPlan::new(Route::Pr));
    file("ship", "summary.md", "# Summary\n");

    let mut shipped = feature("shipped", api(), Stage::ALL.len());
    shipped.status = Status::Done;

    let mut elsewhere = feature("elsewhere", api(), 3);
    elsewhere.writer = Some("laptop".into());

    let all = vec![
        discover,
        plan,
        plan_review,
        build,
        verify,
        ai_review,
        code_review,
        manual,
        ship,
        shipped,
        elsewhere,
    ];
    (all, files)
}

fn write_files(root: &Path, files: &[(&str, &str, String)]) {
    for (slug, name, text) in files {
        let dir = store::dir(Some(root), "acme", slug);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
    }
}

/// Every page of each made-up feature, a feature being made, one gerdr has
/// not, and some of their files, as the web's feature tab draws them.
#[test]
fn the_feature_tab_draws_as_it_did() {
    let root = std::env::temp_dir().join(format!("gerdr-golden-tab-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (all, files) = features();
    write_files(&root, &files);
    // Line comments on the plan waiting for review: on a line, on the file.
    let quoted = |number, text: &str| crate::git::repos::review::Quoted {
        kind: Default::default(),
        number,
        text: text.into(),
    };
    let comment = |lines, text: &str| crate::git::repos::review::Comment {
        lines,
        text: text.into(),
        ..Default::default()
    };
    let comments = crate::git::repos::review::Review {
        comments: vec![
            comment(vec![quoted(3, "1. Do this")], "Why <this>?"),
            comment(Vec::new(), "All of it"),
        ],
        ..Default::default()
    };
    let plan_dir = store::dir(Some(&root), "acme", "plan");
    let at = crate::features::stages::doc_review::DocFile::Stage(Stage::Plan).comments(&plan_dir);
    crate::git::repos::review::save_file(&at, &comments).unwrap();
    store::TEST_ROOT.with_borrow_mut(|r| *r = Some(root.clone()));
    let mut view = View::default();
    let slugs: Vec<String> = all.iter().map(|f| f.slug.clone()).collect();
    view.features.all.insert("acme".into(), all);
    view.mirror.panes.insert(
        "acme".into(),
        crate::features::Panes {
            agents: [
                ("p1".to_owned(), AgentStatus::Working),
                ("p7".to_owned(), AgentStatus::Working),
            ]
            .into(),
            here: ["p1".to_owned(), "p7".to_owned(), "p9".to_owned()].into(),
        },
    );
    let t = std::time::Instant::now();
    let mut s = starting::Starting::new(
        "Dark <mode>".into(),
        &[starting::Step::ReadIssue, starting::Step::Worktrees],
        starting::Then::Plain,
        t,
    );
    s.end(starting::Step::ReadIssue, t);
    s.fail("no network".into());
    view.mirror
        .starting
        .push((("acme".into(), "new-one".into()), s));
    let store = projects::Store::default();
    let project = Project::new("acme".into(), "Acme".into());

    let mut out = String::new();
    let mut page = |slug: &str, look: Look| {
        let html = render(&view, &store, &project, slug, look.clone());
        out.push_str(&format!("<!-- {slug} {look:?} -->\n{html}\n"));
    };
    for slug in &slugs {
        page(slug, Look::default());
        for i in 0..Stage::ALL.len() {
            page(
                slug,
                Look {
                    stage: Some(i),
                    ..Look::default()
                },
            );
        }
    }
    page("new-one", Look::default());
    page("nope", Look::default());
    let doc = |name: &str, stage| Look {
        stage,
        doc: Some(name.into()),
        ..Look::default()
    };
    for (slug, name) in [
        ("plan", "plan.md"),
        ("plan", "brief.md"),
        ("discover", "brief.md"),
        ("verify", "fix-plan.md"),
        ("build", "setup.log"),
        ("build", "missing.md"),
    ] {
        page(slug, doc(name, None));
    }
    page("plan", doc("plan.md", Some(0)));
    store::TEST_ROOT.with_borrow_mut(|r| *r = None);
    let _ = std::fs::remove_dir_all(&root);

    if std::env::var("GERDR_GOLDEN").as_deref() == Ok("write") {
        std::fs::write(GOLDEN, &out).unwrap();
    }
    let kept = std::fs::read_to_string(GOLDEN).unwrap_or_default();
    if kept != out {
        let at = (kept.lines().zip(out.lines()))
            .position(|(a, b)| a != b)
            .unwrap_or(kept.lines().count().min(out.lines().count()));
        let line = |s: &str| s.lines().nth(at).unwrap_or_default().to_owned();
        panic!(
            "The feature tab draws otherwise from line {}:\nkept: {}\nnow:  {}",
            at + 1,
            line(&kept),
            line(&out)
        );
    }
}

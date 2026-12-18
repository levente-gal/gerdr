//! What a feature's tab in the wide shell shows, as data: built from the
//! flow view under its lock, its files read after, then drawn by
//! `shell_feature`. Nothing between the two goes through JSON (ADR 0027).

use std::path::Path;
use std::sync::Arc;

use super::{
    FOLDED, HISTORY, Project, doc_html, doc_name_ok, docs, file_stage, fix_plan_waits, flow_link,
    inside, log_block, markdown_html, projects, removal, setup, stage_files, store,
};
use crate::feature::{Event, Feature, Stage};
use crate::features::phone_page::{DocReview, WebCard, WebDoc, WebPage, WebSection};
use crate::features::starting::StartingPage;
use crate::flow::view::View;
use crate::panes::herdr::AgentStatus;

/// A feature's tab: the page of a feature being made, its page, or why
/// it has none.
pub(super) enum FeatureTab {
    Starting(StartingPage),
    Page(Box<TabPage>),
    Missing(String),
}

/// A feature's page: what the list shows of it, the page of a stage, and
/// its history.
pub(super) struct TabPage {
    pub(super) card: FeatureCard,
    pub(super) removal: removal::Offer,
    /// Its last events, the last first.
    pub(super) history: Vec<Event>,
    /// The stage's page, or why gerdr gave none.
    pub(super) web: Result<WebPage, String>,
    /// Its fix plan waits for the user: it shows open.
    fix_plan_waits: bool,
    pub(super) now: u64,
}

#[cfg(test)]
impl FeatureCard {
    /// Feature `slug` of project `p`, called `title`, at no stage, with no
    /// agents and no card.
    pub(super) fn bare(slug: &str, title: &str) -> Self {
        Self {
            project: "p".into(),
            project_name: "P".into(),
            slug: slug.into(),
            title: title.into(),
            stage: "",
            stages: Vec::new(),
            waits: None,
            agents: Vec::new(),
            updated: 0,
            card: None,
        }
    }

    /// Working on `line`: Discover done, Plan current and blinking.
    pub(super) fn working(mut self, line: &str) -> Self {
        use crate::chrome::{CardTone, NodeMark};
        self.card = Some(WebCard {
            line: line.into(),
            tone: CardTone::Working,
            marks: vec![NodeMark::Done, NodeMark::Current],
            big: Some(1),
            running: true,
        });
        self
    }

    pub(super) fn agent(mut self, label: &str, pane: &str, status: &'static str) -> Self {
        self.agents.push(FeatureAgent {
            label: label.into(),
            pane: pane.into(),
            status,
        });
        self
    }
}

#[cfg(test)]
impl TabPage {
    /// A page of `card` showing `web`, its files read.
    pub(super) fn of(card: FeatureCard, web: WebPage) -> Self {
        Self {
            card,
            removal: removal::Offer {
                remove: None,
                restore: false,
            },
            history: Vec::new(),
            web: Ok(web),
            fix_plan_waits: false,
            now: 0,
        }
    }
}

/// A feature as the lists show it: the home list, the sidebar, the head
/// of its tab.
#[derive(Clone, Debug)]
pub(super) struct FeatureCard {
    pub(super) project: String,
    pub(super) project_name: String,
    pub(super) slug: String,
    pub(super) title: String,
    /// The stage it is at, by name: "Shipped" past the last.
    pub(super) stage: &'static str,
    pub(super) stages: Vec<StageDot>,
    pub(super) waits: Option<Waits>,
    pub(super) agents: Vec<FeatureAgent>,
    /// When it last changed.
    pub(super) updated: u64,
    /// Its sidebar card as gerdr draws it, if the flow view has it.
    pub(super) card: Option<WebCard>,
}

/// A stage of a feature, as a list's dots show it.
#[derive(Clone, Debug)]
pub(super) struct StageDot {
    pub(super) label: &'static str,
    pub(super) done: bool,
    pub(super) now: bool,
}

/// What a feature waits on the user for: its gate's words, since when.
#[derive(Clone, Debug)]
pub(super) struct Waits {
    /// What to do: "review the plan".
    pub(super) next: String,
    pub(super) since: u64,
}

/// One of a feature's agents still in a pane here.
#[derive(Clone, Debug)]
pub(super) struct FeatureAgent {
    pub(super) label: String,
    pub(super) pane: String,
    pub(super) status: &'static str,
}

/// The home's list: every open feature, those waiting for the user first,
/// and each project's agents in workspaces of no feature.
pub(super) struct HomeList {
    pub(super) features: Vec<FeatureCard>,
    pub(super) agents: Vec<ProjectAgents>,
    pub(super) now: u64,
}

/// A project's agents in workspaces of no feature, as herdr has them here.
pub(super) struct ProjectAgents {
    pub(super) project: String,
    pub(super) project_name: String,
    pub(super) agents: Vec<HomeAgent>,
}

/// An agent in a workspace of no feature.
pub(super) struct HomeAgent {
    pub(super) pane: String,
    pub(super) workspace: Option<String>,
    pub(super) name: String,
    pub(super) title: Option<String>,
    pub(super) status: &'static str,
}

/// A file of a feature's folder as its own page: read, with why its
/// review isn't shown, if it isn't.
pub(super) struct DocPage {
    pub(super) doc: WebDoc,
    pub(super) review_error: Option<String>,
}

impl FeatureCard {
    /// What the list shows of feature `f`; `status`: how its agent in a
    /// pane does, while there. No card yet: see `View::web_card`.
    pub(super) fn of(
        project: &Project,
        f: &Feature,
        status: &dyn Fn(&str) -> Option<AgentStatus>,
    ) -> Self {
        let current = f.current();
        let stages = (Stage::ALL.into_iter())
            .map(|s| StageDot {
                label: s.label(),
                done: f.is_done(s),
                now: Some(s) == current,
            })
            .collect();
        // shortcut: no manual test counts here (they need the criteria read),
        // so a Manual test gate isn't shown; read them if that one is missed.
        let waits = super::agents::gate_of(f, |_| None).map(|(stage, since, kind)| {
            let gate = super::Gate {
                project: project.id.clone(),
                slug: f.slug.clone(),
                title: f.title.clone(),
                stage,
                since,
                kind,
            };
            let (_, next, _) = super::sources::gate_words(&gate);
            Waits { next, since }
        });
        let agents = (super::agent_panes(f))
            .filter_map(|(label, pane, _)| {
                Some(FeatureAgent {
                    status: super::status_word(status(pane)?),
                    label,
                    pane: pane.to_owned(),
                })
            })
            .collect();
        let last = f.history.last();
        FeatureCard {
            project: project.id.clone(),
            project_name: project.name.clone(),
            slug: f.slug.clone(),
            title: f.title.clone(),
            stage: current.map_or("Shipped", Stage::label),
            stages,
            waits,
            agents,
            updated: last.map_or(f.created, |e| e.at),
            card: None,
        }
    }

    /// The stage it is at: its card's big one, else the current.
    pub(super) fn at_stage(&self) -> Option<usize> {
        (self.card.as_ref().and_then(|c| c.big)).or_else(|| self.stages.iter().position(|s| s.now))
    }
}

/// Feature `slug`'s tab: its page of `stage` (by its place in
/// `Stage::ALL`, else the one it is at) as gerdr's feature tab says it,
/// with that stage's files; a feature being made, its start's steps.
pub(super) fn feature_tab(project: &str, slug: &str, stage: Option<usize>) -> FeatureTab {
    let Ok(project) = super::project_of(project) else {
        return FeatureTab::Missing("No such project".into());
    };
    let store = projects::Store::load().0;
    // shortcut: no tail of the stage agent's pane on its card (a desktop
    // shows one only for the feature its tab shows); read it here if missed.
    let code_counts = super::code_counts(&project.id, slug, stage);
    let client = crate::features::page_state::ClientPage {
        code_review: code_counts
            .as_ref()
            .and_then(crate::features::stages::code_review::line),
        code_counts,
        ..Default::default()
    };
    let built = flow_link::with_view(|view| built(view, &store, &project, slug, stage, client));
    let mut tab = match built {
        Ok(tab) => tab,
        Err(why) => return FeatureTab::Missing(why),
    };
    if let FeatureTab::Page(page) = &mut tab {
        add_files(page, &project.id, slug);
        let reviews = flow_link::with_view(|v| add_reviews(v, &project.id, slug, page));
        if let Err(why) = reviews {
            tracing::warn!(
                "web: {}/{slug}: its file's line comments: {why}",
                project.id
            );
        }
        page.now = crate::sys::clock::now_secs();
    }
    tab
}

/// Feature `slug`'s tab as the flow view has it, under its lock: its
/// files not read yet.
pub(super) fn built(
    view: &View,
    store: &projects::Store,
    project: &Project,
    slug: &str,
    stage: Option<usize>,
    client: crate::features::page_state::ClientPage,
) -> FeatureTab {
    let Some(f) = view.feature(&project.id, slug) else {
        return match view.starting(&project.id, slug) {
            Some(s) => FeatureTab::Starting(s.web_page(std::time::Instant::now())),
            None => FeatureTab::Missing("No such feature".into()),
        };
    };
    let web = view.web_page(store, &project.id, slug, stage, client);
    let mut web = web.ok_or_else(|| "gerdr has no such feature".to_owned());
    if let Ok(page) = &mut web {
        // Code review's page opens its code (`#/review`), once there is some.
        let touched = f.touched().next().is_some();
        page.review_code = touched && Stage::ALL.get(page.stage) == Some(&Stage::CodeReview);
    }
    let status = |pane: &str| super::pane_status(view, &project.id, pane);
    let mut card = FeatureCard::of(project, f, &status);
    card.card = view.web_card(store, &project.id, slug);
    FeatureTab::Page(Box::new(TabPage {
        card,
        removal: removal::offer(f),
        history: f.history.iter().rev().take(HISTORY).cloned().collect(),
        web,
        fix_plan_waits: fix_plan_waits(f),
        now: 0,
    }))
}

/// Put the files of `page`'s stage on it, from feature `slug`'s folder:
/// the one to read in its doc section, rendered, where gerdr's page has
/// one; else the stage's first, after all else, unless the page already
/// says what it holds (Build's milestones, Ship's recap). The others go
/// under Latest files: the fix plan and evidence there rendered, folded,
/// the plan open while it waits; the rest named, to open: the stage's
/// others and those of no stage.
pub(super) fn add_files(page: &mut TabPage, project: &str, slug: &str) {
    let waits = page.fix_plan_waits;
    if let Ok(web) = &mut page.web {
        files_of(
            web,
            &store::dir(None, project, slug),
            waits,
            (project, slug),
        );
    }
}

fn files_of(page: &mut WebPage, dir: &Path, waits: bool, (project, slug): (&str, &str)) {
    use crate::chrome::PageSection as S;
    let stage = Stage::ALL.get(page.stage).copied();
    let names = docs(dir);
    let mine_too = |n: &str| stage.is_some_and(|s| stage_files(s).contains(&n));
    let mut mine: Vec<&String> = names
        .iter()
        .filter(|n| {
            stage.is_some_and(|s| file_stage(n) == Some(s))
                || file_stage(n).is_none()
                || mine_too(n)
        })
        .collect();
    let order = |n: &str| (stage.map(stage_files).unwrap_or_default().iter()).position(|x| *x == n);
    let first = |n: &str| (FOLDED.iter().position(|x| *x == n)).unwrap_or(usize::MAX);
    mine.sort_by_key(|n| (first(n), order(n).unwrap_or(usize::MAX)));
    let sections = &mut page.sections;
    // Code review's fix plan goes with the files, as on the other pages.
    sections.retain(|s| !s.doc_name().is_some_and(|n| FOLDED.contains(&n)));
    // Verify's and AI review's files are what a check or a fix round left:
    // under Latest files, not shown as the page's.
    let said = matches!(stage, Some(Stage::Verify | Stage::AiReview))
        || (sections.iter()).any(|s| matches!(s.section, S::Milestones { .. } | S::Recap(_)));
    if !said && !sections.iter().any(|s| s.doc_name().is_some()) {
        let first = (mine.iter()).find(|n| order(n).is_some() && !FOLDED.contains(&n.as_str()));
        sections.extend(first.map(|n| {
            WebSection::of(S::Doc {
                name: (*n).clone(),
                blocks: Arc::new(Vec::new()),
                here: false,
            })
        }));
    }
    let read = |name: &str| {
        let text = (doc_name_ok(name))
            .then(|| inside(dir, name))
            .flatten()
            .and_then(|path| std::fs::read_to_string(path).ok());
        match text {
            Some(text) => Ok(doc_html(project, slug, &text)),
            None => Err(format!("Couldn't read {name}")),
        }
    };
    let mut done = Vec::new();
    for s in sections.iter_mut() {
        let Some(name) = s.doc_name().map(str::to_owned) else {
            continue;
        };
        s.doc = Some(WebDoc {
            read: Some(read(&name)),
            name: name.clone(),
            ..WebDoc::default()
        });
        done.push(name);
    }
    mine.retain(|n| !done.contains(n));
    let mut files: Vec<WebDoc> = (mine.into_iter())
        .map(|n| {
            let folded = FOLDED.contains(&n.as_str());
            WebDoc {
                name: n.clone(),
                read: folded.then(|| read(n)),
                review: None,
                open: folded && waits && n == crate::feature::fix_round::FILE,
            }
        })
        .collect();
    // What setup printed, where a failed one is set up again.
    if matches!(stage, Some(Stage::Build | Stage::Verify)) && dir.join(setup::LOG).is_file() {
        files.push(WebDoc {
            name: setup::LOG.to_owned(),
            ..WebDoc::default()
        });
    }
    page.files = files;
}

/// The file waiting for review takes line comments where it shows on
/// `page`, as the flow view has them.
pub(super) fn add_reviews(view: &View, project: &str, slug: &str, page: &mut TabPage) {
    let Ok(web) = &mut page.web else {
        return;
    };
    let shown = (web.sections.iter_mut().filter_map(|s| s.doc.as_mut())).chain(&mut web.files);
    for d in shown.filter(|d| matches!(d.read, Some(Ok(_)))) {
        if let Some(review) = view.web_doc_review(project, slug, &d.name) {
            d.review = Some(review);
        }
    }
}

/// Markdown file `name` of a feature, rendered, with its line comments if
/// it takes them now; its setup log, as code.
pub(super) fn doc(project: &str, slug: &str, name: &str) -> Result<DocPage, String> {
    if name == crate::features::SANDBOX_LOG {
        return sandbox_log(project, slug);
    }
    if !doc_name_ok(name) && name != setup::LOG {
        return Err("No such file".into());
    }
    let project = super::project_of(project).map_err(|_| "No such project".to_owned())?;
    if !flow_link::with_view(|v| v.feature(&project.id, slug).is_some())? {
        return Err("No such feature".into());
    }
    let review = flow_link::with_view(|v| v.web_doc_review(&project.id, slug, name));
    doc_read(&project.id, slug, name, review)
}

/// File `name` of feature `slug`'s folder, read, with `review`, the flow
/// view's line comments on it (or why it couldn't be asked).
pub(super) fn doc_read(
    project: &str,
    slug: &str,
    name: &str,
    review: Result<Option<DocReview>, String>,
) -> Result<DocPage, String> {
    // Not through a link out of the folder, as an image isn't.
    let Some(path) = inside(&store::dir(None, project, slug), name) else {
        return Err(format!("Couldn't read {name}: no such file"));
    };
    let text =
        std::fs::read_to_string(path).map_err(|err| format!("Couldn't read {name}: {err}"))?;
    let shown = |html: String, review| WebDoc {
        name: name.to_owned(),
        read: Some(Ok(html)),
        review,
        open: false,
    };
    if name == setup::LOG {
        let html = markdown_html::render(&log_block(&text));
        return Ok(DocPage {
            doc: shown(html, None),
            review_error: None,
        });
    }
    let html = doc_html(project, slug, &text);
    Ok(match review {
        Ok(review) => DocPage {
            doc: shown(html, review),
            review_error: None,
        },
        Err(why) => DocPage {
            doc: shown(html, None),
            review_error: Some(format!(
                "Can't reach the flow daemon, so its review isn't shown: {why}"
            )),
        },
    })
}

/// The output of feature `slug`'s sandbox's failed Prepare step, as the
/// desktop's Show log has it: read only from its own sandbox folder.
fn sandbox_log(project: &str, slug: &str) -> Result<DocPage, String> {
    let (path, line) = flow_link::with_view(|v| v.web_sandbox_log(project, slug))??;
    match std::fs::read(&path) {
        Ok(raw) => {
            let text = String::from_utf8_lossy(&raw);
            let text = crate::feature::sandbox_run::last_step_output(&text, &line);
            Ok(DocPage {
                doc: WebDoc {
                    name: crate::features::SANDBOX_LOG.to_owned(),
                    read: Some(Ok(markdown_html::render(&log_block(text)))),
                    ..WebDoc::default()
                },
                review_error: None,
            })
        }
        Err(err) => {
            tracing::warn!("reading {}: {err}", path.display());
            Err(format!("Couldn't read the sandbox's log: {err}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::PageSection as S;

    /// A page of stage `stage` (by its place) with `sections`, nothing else.
    fn page(stage: usize, sections: Vec<S>) -> WebPage {
        WebPage {
            stage,
            label: "",
            own: true,
            about: String::new(),
            status: None,
            sections: sections.into_iter().map(WebSection::of).collect(),
            sandbox: None,
            buttons: Vec::new(),
            menu: Vec::new(),
            send_back: None,
            elsewhere: None,
            rail: Vec::new(),
            back: None,
            review_code: false,
            files: Vec::new(),
            asks: None,
        }
    }

    fn doc(name: &str) -> S {
        S::Doc {
            name: name.into(),
            blocks: Arc::new(Vec::new()),
            here: false,
        }
    }

    fn names(docs: &[WebDoc]) -> Vec<&str> {
        docs.iter().map(|d| d.name.as_str()).collect()
    }

    fn html(d: &WebDoc) -> &str {
        match &d.read {
            Some(Ok(html)) => html,
            _ => "",
        }
    }

    #[test]
    fn a_stage_page_reads_its_first_file_and_names_the_rest() {
        let dir = std::env::temp_dir().join(format!("gerdr-phone-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        for name in [
            "brief.md",
            "brief-written.md",
            "research-R1.md",
            "decisions.md",
            "plan.md",
            "notes.md",
        ] {
            std::fs::write(dir.join(name), "# Hi").expect("file");
        }
        let mut p = page(0, Vec::new());
        files_of(&mut p, &dir, false, ("p", "s"));
        let shown = p.sections[0].doc.as_ref().expect("brief.md read");
        assert_eq!(shown.name, "brief.md");
        assert!(html(shown).contains("Hi"));
        assert_eq!(
            names(&p.files),
            ["decisions.md", "notes.md", "research-R1.md"]
        );
        assert!(p.files.iter().all(|f| f.read.is_none()));
        // Build's milestones say what its log holds: the log is only named.
        let milestones = S::Milestones {
            label: "Build".into(),
            state: None,
            done: 0,
            total: 0,
            items: Vec::new(),
            running: Vec::new(),
            buttons: Vec::new(),
        };
        let mut p = page(3, vec![milestones]);
        files_of(&mut p, &dir, false, ("p", "s"));
        assert_eq!(p.sections.len(), 1);
        // Manual test's evidence folds under the fix plan, open while it waits.
        std::fs::write(dir.join("evidence.md"), "# Ev").expect("file");
        std::fs::write(dir.join("fix-plan.md"), "# Fix").expect("file");
        let mut p = page(7, Vec::new());
        files_of(&mut p, &dir, true, ("p", "s"));
        assert!(p.sections.is_empty());
        assert_eq!(names(&p.files)[..2], ["fix-plan.md", "evidence.md"]);
        assert_eq!((p.files[0].open, p.files[1].open), (true, false));
        assert!(html(&p.files[1]).contains("Ev"));
        // Code review's fix plan leaves the page for the files, folded once made.
        let mut p = page(6, vec![doc("fix-plan.md")]);
        files_of(&mut p, &dir, false, ("p", "s"));
        assert!(p.sections.is_empty());
        assert_eq!(
            (p.files[0].name.as_str(), p.files[0].open),
            ("fix-plan.md", false)
        );
        std::fs::remove_dir_all(&dir).expect("clean");
    }

    #[cfg(unix)]
    #[test]
    fn a_doc_linked_out_of_the_feature_folder_is_not_read() {
        let root = std::env::temp_dir().join(format!("gerdr-web-doclink-{}", std::process::id()));
        let dir = root.join("feature");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(root.join("secret.md"), "SECRET").expect("file");
        std::os::unix::fs::symlink(root.join("secret.md"), dir.join("brief.md")).expect("link");
        assert_eq!(inside(&dir, "brief.md"), None);
        let mut p = page(0, vec![doc("brief.md")]);
        files_of(&mut p, &dir, false, ("p", "s"));
        let read = p.sections[0].doc.as_ref().and_then(|d| d.read.clone());
        assert_eq!(read, Some(Err("Couldn't read brief.md".into())));
        std::fs::remove_dir_all(&root).expect("clean");
    }
}

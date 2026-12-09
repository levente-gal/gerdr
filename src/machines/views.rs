//! Features other machines' gerdrs write, shown here (see `feature::view`).
//!
//! The flow daemon views them: a link that is up has one more thread, which
//! keeps a copy of what that machine has of each project, and tells what
//! changed. The flow daemon there says when anything did, and how the panes of
//! its features stand (`flow::Request::View`): only then is the copy brought
//! up to date. The features it tells of stay apart from this machine's own
//! (`Features::viewed`), so nothing that walks those runs for them: no agent is
//! started or judged, no check waited for, and no record saved. The desktops
//! show them as the daemon mirrors them; what is pressed on one goes through
//! `PanelOutcome::reads_only`.
//!
//! This also says how this machine's own panes stand, for the flow daemons
//! looking from elsewhere (`live_of`).

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    Gerdr,
    feature::{
        self, Feature, Status,
        lease::{self, Rival},
        remote::{self, Paths, Reach, Side, Trouble},
        sandbox_run, store,
        view::{self, Live, LivePane, Placed, PlacedRepo, SeenPane},
    },
    flow::engine::{Effect, Engine},
    machines::{
        flow_link::Peer,
        work::{WorkEvent, split_pane},
    },
};

/// How often a machine's copy is brought up to date.
const VIEW_EVERY: Duration = Duration::from_secs(3);
/// How long the flow daemon there gets to say how its panes stand.
const VIEW_WAIT: Duration = Duration::from_secs(10);

/// What the flow daemon wants of a machine now, by project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewAsk {
    pub projects: BTreeMap<String, ProjectAsk>,
}

/// What the flow daemon wants of a machine's features of one project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectAsk {
    /// Its folders there to here, where they don't follow the home.
    pub folders: BTreeMap<String, String>,
    /// The features whose code is wanted here now.
    pub code: Vec<String>,
    /// The features being taken over: what's here of them isn't to be touched,
    /// even with their record gone there.
    pub holding: Vec<String>,
    /// Tabs of the gerdr there that this machine's features name: those of
    /// sandboxes that went on there when their features moved here.
    pub panes: Vec<String>,
}

/// What the machine told, once it changed.
#[derive(Debug)]
pub struct ViewNews {
    pub project: String,
    pub features: Vec<Feature>,
    pub panes: BTreeMap<String, SeenPane>,
    pub names: BTreeMap<String, String>,
    /// The features that went to another machine, with its id.
    pub moved: BTreeMap<String, String>,
}

/// Where a feature's code here stands.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CodeHere {
    /// Asked for: the first time, all its history comes.
    Coming,
    Here,
    /// Why it isn't.
    Failed(String),
}

/// What a machine's view needs to know of it.
#[derive(Clone)]
pub struct ViewPlace {
    pub id: String,
    pub reach: Reach,
    /// Its flow daemon.
    pub(crate) peer: Peer,
    pub there: Side,
    pub home: String,
    /// What's kept of it here.
    pub root: PathBuf,
}

/// Bring machine `place`'s features of the projects asked for here, until told
/// to stop. What can't be read now changes nothing: what was read last still
/// shows. Their code comes on a thread of its own: a first fetch can take long,
/// and how things stand goes on coming meanwhile.
pub fn watch_views(
    place: ViewPlace,
    ask: Arc<Mutex<ViewAsk>>,
    stop: Arc<AtomicBool>,
    tell: impl Fn(WorkEvent) + Clone + Send + 'static,
) {
    let latest: Arc<Mutex<BTreeMap<String, Latest>>> = Arc::default();
    let code = {
        let (place, ask, latest, stop, tell) = (
            place.clone(),
            ask.clone(),
            latest.clone(),
            stop.clone(),
            tell.clone(),
        );
        move || watch_code(place, ask, latest, stop, tell)
    };
    if let Err(err) = std::thread::Builder::new()
        .name("machine code".into())
        .spawn(code)
    {
        tracing::warn!("machine {}: bringing code here: {err}", place.id);
    }
    let mut rounds = Rounds::default();
    // Connecting just left word of this gerdr there.
    let mut touched = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if touched.elapsed() >= crate::machines::reach::TOUCH_EVERY {
            touched = Instant::now();
            let touch = own_id()
                .and_then(|own| crate::machines::reach::touch_script(&place.there.data, &own));
            if let Some(Err(why)) = touch.map(|script| place.reach.script(&script, &stop)) {
                tracing::warn!(
                    "machine {}: touching what says this gerdr is around: {why:?}",
                    place.id
                );
            }
        }
        let asked = ask.lock().map(|a| a.clone()).unwrap_or_default();
        let mut trouble = None;
        for (project, pask) in &asked.projects {
            match view_round(&place, project, pask, &mut rounds, &latest, &stop, &tell) {
                Ok(()) => {}
                // The link says for itself that it is lost.
                Err(Trouble::Link(why)) => {
                    tracing::debug!("machine {}: {why}", place.id);
                    break;
                }
                Err(Trouble::Work(why)) => {
                    trouble.get_or_insert(why);
                }
            }
        }
        match trouble {
            None => {
                if let Some(over) = rounds.said.take() {
                    tell(WorkEvent::ViewTroubleOver(over));
                }
            }
            Some(why) if rounds.said.as_ref() != Some(&why) => {
                if let Some(over) = rounds.said.replace(why.clone()) {
                    tell(WorkEvent::ViewTroubleOver(over));
                }
                tell(WorkEvent::ViewTrouble(why));
            }
            Some(_) => {}
        }
        rest(VIEW_EVERY, &stop);
    }
}

/// Wait `time`, or until told to stop.
fn rest(time: Duration, stop: &AtomicBool) {
    let until = Instant::now() + time;
    while Instant::now() < until && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The features a machine's project has, as last read: those read and the
/// folders that hold a record, and those that moved where.
type Latest = (Vec<Feature>, Vec<String>, BTreeMap<String, String>);

/// Bring the code of the features asked for here, and take away that of those
/// over, until told to stop.
fn watch_code(
    place: ViewPlace,
    ask: Arc<Mutex<ViewAsk>>,
    latest: Arc<Mutex<BTreeMap<String, Latest>>>,
    stop: Arc<AtomicBool>,
    tell: impl Fn(WorkEvent),
) {
    let mut code = CodeRounds::default();
    while !stop.load(Ordering::Relaxed) {
        let asked = ask.lock().map(|a| a.clone()).unwrap_or_default();
        let read = latest.lock().map(|l| l.clone()).unwrap_or_default();
        for (project, pask) in &asked.projects {
            let Some((features, with, moved)) = read.get(project) else {
                continue;
            };
            let told = Told {
                features,
                with,
                moved,
            };
            code_round(&place, pask, project, told, &mut code, &stop, &tell);
        }
        rest(VIEW_EVERY, &stop);
    }
}

/// What's kept from one round of bringing code to the next.
#[derive(Default)]
struct CodeRounds {
    /// Where each feature's repositories stood when last brought here.
    heads: HashMap<(String, String), BTreeMap<String, (String, String)>>,
    /// Why each feature's code last didn't come.
    failed: HashMap<(String, String), String>,
}

/// What a machine last said of a project's features.
#[derive(Clone, Copy)]
struct Told<'a> {
    features: &'a [Feature],
    with: &'a [String],
    moved: &'a BTreeMap<String, String>,
}

fn code_round(
    place: &ViewPlace,
    asked: &ProjectAsk,
    project: &str,
    told: Told,
    rounds: &mut CodeRounds,
    cancel: &AtomicBool,
    tell: &impl Fn(WorkEvent),
) {
    let Told {
        features,
        with,
        moved,
    } = told;
    // What's over there, or gone, goes here. A record that couldn't be read says
    // nothing of that.
    let over = |slug: &String| {
        !with.contains(slug)
            || (features.iter()).any(|f| f.slug == *slug && f.status != Status::Open)
    };
    for slug in view::placed_slugs(&place.root, project) {
        if asked.holding.contains(&slug) {
            continue;
        }
        // Looked at from where it went from now on, which may be this machine.
        if let Some(to) = moved.get(&slug) {
            rounds.heads.remove(&(project.to_owned(), slug.clone()));
            let machines = place.root.parent().unwrap_or(&place.root);
            view::move_placed(&place.root, &machines.join(to), project, &slug);
            continue;
        }
        if over(&slug) {
            rounds.heads.remove(&(project.to_owned(), slug.clone()));
            if let Err(why) = view::unplace(&place.root, project, &slug, cancel) {
                tracing::warn!("taking away the code of {project}/{slug}: {why}");
            }
        }
    }
    for slug in &asked.code {
        let Some(feature) = (features.iter())
            .find(|f| f.slug == *slug)
            .filter(|f| f.status == Status::Open)
        else {
            continue;
        };
        let key = (project.to_owned(), slug.clone());
        let known = rounds.heads.entry(key.clone()).or_default();
        let state = match bring_code(place, feature, known, asked, cancel) {
            Ok(false) => continue,
            Ok(true) => {
                rounds.failed.remove(&key);
                CodeHere::Here
            }
            Err(Trouble::Link(why)) => {
                tracing::debug!("machine {}: {why}", place.id);
                return;
            }
            Err(Trouble::Work(why)) => {
                if rounds.failed.get(&key) == Some(&why) {
                    continue;
                }
                rounds.failed.insert(key, why.clone());
                CodeHere::Failed(why)
            }
        };
        tell(WorkEvent::ViewCode {
            project: project.to_owned(),
            slug: slug.clone(),
            state,
        });
    }
}

/// The folders of a project there that hold a record, those that don't,
/// and those that moved where.
type Listed = (Vec<String>, Vec<String>, BTreeMap<String, String>);

/// What's kept from one round to the next.
#[derive(Default)]
struct Rounds {
    /// Each record as it came, how the files beside it stood, and as it reads
    /// here.
    records: HashMap<(String, String), (Vec<u8>, store::Stamp, Feature)>,
    /// By project: what was told of it last.
    told: HashMap<String, (Vec<Feature>, BTreeMap<String, SeenPane>)>,
    /// By project: what the flow daemon there last said of it, and when.
    live: HashMap<String, (u64, Live)>,
    /// By project: the folders that hold a record, those that don't, and those
    /// that moved where, as last listed.
    listed: HashMap<String, Listed>,
    /// The trouble last said.
    said: Option<String>,
}

fn view_round(
    place: &ViewPlace,
    project: &str,
    asked: &ProjectAsk,
    rounds: &mut Rounds,
    latest: &Mutex<BTreeMap<String, Latest>>,
    cancel: &AtomicBool,
    tell: &impl Fn(WorkEvent),
) -> Result<(), Trouble> {
    let there = format!("{}/features/{project}", place.there.data);
    let local = store::project_dir(Some(&place.root), project);
    // The flow daemon there says whether anything changed since.
    let known = rounds.live.get(project).map_or(0, |(stamp, _)| *stamp);
    let view = crate::flow::Request::View {
        project: project.to_owned(),
        known,
    };
    let fresh = match place.peer.ask(&view, VIEW_WAIT) {
        Ok(crate::flow::Reply::View {
            stamp,
            live: Some(live),
        }) => {
            rounds.live.insert(project.to_owned(), (stamp, *live));
            true
        }
        Ok(crate::flow::Reply::View { live: None, .. }) => false,
        Ok(other) => return Err(Trouble::Work(format!("its gerdr answered {other:?}"))),
        Err(why) => return Err(Trouble::Link(why)),
    };
    if fresh || !rounds.listed.contains_key(project) {
        let listed = place.reach.script(&view::list_script(&there), cancel)?;
        let (with, without) = view::parse_list(&listed);
        let moved = view::parse_moved(&listed);
        if with.is_empty() {
            // That machine has none now: none is kept.
            if let Err(err) = std::fs::remove_dir_all(&local)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("removing {}: {err}", local.display());
            }
        } else {
            std::fs::create_dir_all(&local).map_err(|err| Trouble::Work(err.to_string()))?;
            place.reach.mirror(&there, &local, &without, cancel)?;
            // What's left out above stays as it was: a record that isn't there any
            // more would read as one next time.
            for slug in &without {
                let gone = local.join(slug);
                if let Err(err) = std::fs::remove_dir_all(&gone)
                    && err.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!("removing {}: {err}", gone.display());
                }
            }
            // Kept with the copy: it shows as it was with the machine away.
            if let Some((_, live)) = rounds.live.get(project) {
                let kept = serde_json::to_vec(live)
                    .map_err(std::io::Error::other)
                    .and_then(|bytes| {
                        crate::projects::write_atomic(&local.join(view::LIVE), &bytes)
                    });
                if let Err(err) = kept {
                    tracing::warn!("keeping how the panes of {project} stand there: {err}");
                }
            }
        }
        rounds
            .listed
            .insert(project.to_owned(), (with, without, moved));
    }
    let (with, _, moved) = rounds.listed.get(project).cloned().unwrap_or_default();
    let here = view::side_here(&place.home, &place.root);
    let mut features = Vec::with_capacity(with.len());
    for slug in &with {
        let key = (project.to_owned(), slug.clone());
        let kept = match view::read_record(&place.root, project, slug) {
            Ok(kept) => kept,
            Err(err) => {
                tracing::debug!("reading the copy of {project}/{slug}: {err}");
                continue;
            }
        };
        if let Some((same, stamp, feature)) = rounds.records.get(&key)
            && (same, stamp) == (&kept.raw, &kept.stamp)
        {
            features.push(feature.clone());
            continue;
        }
        let view::Kept { raw, dir, stamp } = kept;
        match read_copy(&raw, &dir, &place.there, &here, &asked.folders, &place.id) {
            Ok(feature) => {
                rounds.records.insert(key, (raw, stamp, feature.clone()));
                features.push(feature);
            }
            Err(why) => tracing::warn!("reading the copy of {project}/{slug}: {why}"),
        }
    }
    features.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.slug.cmp(&b.slug)));
    ask_sandboxes(place, &mut features, cancel)?;
    let live = rounds.live.get(project).map(|(_, live)| live);
    let mut panes = view::seen_panes(&features, live, &place.id);
    let tabs = asked.panes.iter().map(String::as_str);
    panes.extend(view::seen_of(tabs, live, &place.id));
    let news = (rounds.told.get(project)).is_none_or(|(f, s)| (f, s) != (&features, &panes));
    if news {
        rounds
            .told
            .insert(project.to_owned(), (features.clone(), panes.clone()));
        tell(WorkEvent::Viewed(Box::new(ViewNews {
            project: project.to_owned(),
            features: features.clone(),
            panes,
            names: live.map(|l| l.names.clone()).unwrap_or_default(),
            moved: moved.clone(),
        })));
    }
    if let Ok(mut mine) = latest.lock() {
        mine.insert(project.to_owned(), (features, with, moved));
    }
    Ok(())
}

/// Ask the machine how the sandboxes of `features` stand. Its own `/proc` says,
/// with its gerdr open or not: a sandbox goes on without it.
fn ask_sandboxes(
    place: &ViewPlace,
    features: &mut [Feature],
    cancel: &AtomicBool,
) -> Result<(), Trouble> {
    // One on another machine isn't this one's to say.
    let running = |f: &&Feature| {
        f.status == Status::Open
            && (f.sandbox.as_ref()).is_some_and(|run| {
                sandbox_run::to_ask_there(run) && run.machine.as_deref() == Some(place.id.as_str())
            })
    };
    if !features.iter().any(|f| running(&f)) {
        return Ok(());
    }
    let asked = (features.iter().filter(running))
        .filter_map(|f| Some((f.slug.as_str(), f.sandbox.as_ref()?)));
    let said = place
        .reach
        .script(&sandbox_run::there_script(asked), cancel)?;
    for feature in features {
        let here = Some(place.id.as_str());
        if let Some(run) = (feature.sandbox.as_mut())
            .filter(|r| sandbox_run::to_ask_there(r) && r.machine.as_deref() == here)
        {
            run.elsewhere = Some(sandbox_run::read_there(&said, &feature.slug, run));
        }
    }
    Ok(())
}

/// A record kept of machine `id`, as it reads here, with what is kept beside
/// it in its folder `dir`.
pub fn read_copy(
    raw: &[u8],
    dir: &Path,
    there: &Side,
    here: &Side,
    folders: &BTreeMap<String, String>,
    id: &str,
) -> Result<Feature, String> {
    let mut feature: Feature = serde_json::from_slice(raw).map_err(|err| err.to_string())?;
    store::attach_sides(dir, &mut feature);
    // Not saved: only what is read now is brought up to date.
    feature.migrate(feature::now());
    let paths = Paths::new(there, here, folders, Some(&feature));
    view::rebased(&feature, &paths, id)
}

/// Bring what's new of `feature`'s code here. Whether anything came.
fn bring_code(
    place: &ViewPlace,
    feature: &Feature,
    known: &mut BTreeMap<String, (String, String)>,
    asked: &ProjectAsk,
    cancel: &AtomicBool,
) -> Result<bool, Trouble> {
    let here = view::side_here(&place.home, &place.root);
    let back = Paths::new(&here, &place.there, &flipped(&asked.folders), Some(feature));
    let places = remote::places(feature, &back);
    let came = place.reach.view_code(feature, &places, known, cancel)?;
    if came {
        let repos = (places.iter())
            .filter_map(|p| {
                let worktree = p.local_worktree.clone()?;
                let mut refs = vec![remote::view_head_ref(&feature.slug, &p.key)];
                refs.extend(p.branch.as_deref().map(remote::view_base_ref));
                Some(PlacedRepo {
                    main: p.local_main.clone(),
                    worktree,
                    refs,
                })
            })
            .collect();
        let note = Placed {
            dir: feature.dir.clone(),
            repos,
        };
        if let Err(err) = view::note_placed(&place.root, &feature.project, &feature.slug, &note) {
            tracing::warn!("noting what came of {}: {err}", feature.slug);
        }
    }
    Ok(came)
}

/// What's said of machine `name` when its features don't come.
pub fn view_trouble_text(name: &str, why: &str) -> String {
    format!("{name}'s features can't be shown here: {why}")
}

/// The same translation read the other way.
pub fn flipped(folders: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    (folders.iter())
        .map(|(from, to)| (to.clone(), from.clone()))
        .collect()
}

impl Gerdr {
    /// Which machine writes feature `slug` of `project`, when it is shown here
    /// and written on another.
    pub(crate) fn feature_writer(&self, project: &str, slug: &str) -> Option<&str> {
        self.feature(project, slug)?.writer.as_deref()
    }

    /// This project's features other machines write.
    pub(crate) fn viewed_of(&self, project: &str) -> &[Feature] {
        self.view.viewed_of(project)
    }

    /// Whether this machine is `id`.
    pub(crate) fn is_this_machine(id: &str) -> bool {
        own_id().as_deref() == Some(id)
    }

    /// How pane `pane` of a feature another machine writes stands, unless it is
    /// no such pane: what can't be told is taken to be there, as ever.
    pub(crate) fn seen_pane_state(
        &self,
        pane: &str,
    ) -> Option<(Option<crate::panes::herdr::AgentStatus>, bool)> {
        let seen = self.view.features.seen.get(pane)?;
        let known = seen.stands(feature::now()) && self.machines.work_of(&seen.writer).is_some();
        Some(match known {
            true => (seen.status, seen.alive),
            false => (Some(crate::panes::herdr::AgentStatus::Unknown), true),
        })
    }

    /// Whether what pane `pane`'s writer says can't be told now.
    pub(crate) fn seen_out_of_reach(&self, pane: &str) -> Option<bool> {
        let seen = self.view.features.seen.get(pane)?;
        Some(!seen.stands(feature::now()) || self.machines.work_of(&seen.writer).is_none())
    }

    /// The line showing pane `pane` of a feature another machine writes, in a
    /// terminal here, or why there is none. One in its writer's own session shows
    /// in that machine's gerdr: it is only looked at. One on a worker goes to
    /// whoever asks last, as there nothing is taken from anyone's screen.
    pub(crate) fn seen_pane_line(&self, pane: &str) -> Option<Result<String, String>> {
        let seen = self.view.features.seen.get(pane)?;
        let (id, _) = split_pane(pane)?;
        let writer = self.machines.machine_name(&seen.writer);
        let Some(terminal) = seen.terminal.as_deref().filter(|_| seen.alive) else {
            return Some(Err(format!("That terminal is gone from {writer}")));
        };
        if !seen.stands(feature::now()) {
            return Some(Err(format!(
                "gerdr on {writer} isn't saying how its work stands: open it there"
            )));
        }
        if Self::is_this_machine(id) {
            return Some(Ok(crate::machines::work::attach_here(terminal)));
        }
        let name = self.machines.machine_name(id);
        let Some(work) = self.machines.work_of(id) else {
            return Some(Err(format!("Connect {name} to show what runs there")));
        };
        Some(Ok(match &seen.session {
            Some(session) => work.observe_line(terminal, session, seen.rows, &name),
            None => work.attach_line(terminal, &name),
        }))
    }

    /// What the flow daemon views of other machines came as it mirrors it:
    /// the workspaces of those gone with no word close.
    pub(crate) fn viewed_came(&mut self, mirror: &crate::features::Mirror) {
        for (id, name) in &mirror.names {
            (self.machines.names)
                .entry(id.clone())
                .or_insert_with(|| name.clone());
        }
        self.view.features.seen = mirror.seen.clone();
        self.view.features.code_here = mirror.code_here.iter().cloned().collect();
        let mut viewed = mirror.viewed.clone();
        for f in viewed.values_mut().flatten() {
            f.writer = (mirror.writers.iter())
                .find(|((p, s), _)| *p == f.project && *s == f.slug)
                .map(|(_, writer)| writer.clone());
        }
        if self.view.features.viewed == viewed {
            return;
        }
        self.view.features.viewed = viewed;
        self.seen_folders_changed();
        self.prune();
        self.sync_feature_panel();
        self.sync_feature_page();
    }

    /// The viewed features whose code this desktop wants here: those shown or
    /// with a workspace.
    pub(crate) fn code_wanted(&self) -> BTreeSet<(String, String)> {
        (self.view.features.viewed.values().flatten())
            .filter(|f| {
                let shown = (self.ui.overlays.feature_tab.panel.as_ref())
                    .is_some_and(|p| p.project == f.project && p.slug == f.slug);
                shown || self.feature_workspace(&f.project, &f.slug).is_some()
            })
            .map(|f| (f.project.clone(), f.slug.clone()))
            .collect()
    }

    /// Close feature `slug`'s workspace here and say `closed`, unless what the user
    /// started runs in it: then only say `running`. Views of what ran elsewhere
    /// aren't that.
    pub(crate) fn close_feature_workspace(
        &mut self,
        project: &str,
        slug: &str,
        running: String,
        closed: String,
    ) {
        let Some(w) = self.feature_workspace(project, slug) else {
            return;
        };
        let panes: Vec<_> = (self.workspaces[w].tabs.iter())
            .flat_map(|tab| &tab.panes)
            .filter(|p| {
                let herdr = p.herdr.as_ref().map(|h| h.pane_id.as_str());
                !herdr.is_some_and(|pane| self.machines.is_machine_view(pane))
            })
            .filter_map(|p| self.running_in(p))
            .collect();
        if !panes.is_empty() {
            return self.show_warning(running);
        }
        self.close_workspace_now(w);
        self.show_warning(closed);
    }

    /// Everything reading a feature's files finds those of the ones shown here.
    pub(crate) fn seen_folders_changed(&self) {
        self.view.seen_folders_changed();
    }
}

impl crate::flow::view::View {
    /// What the page of feature `f`, written on another machine, says of that.
    pub(crate) fn seen_note(&self, f: &Feature) -> Option<(String, bool)> {
        // A feature being taken over says that first.
        if let Some((_, from, step)) =
            (self.mirror.taking.iter()).find(|((p, s), _, _)| *p == f.project && *s == f.slug)
        {
            let name = self.machine_name(from);
            return Some((format!("Taking it over from {name}: {step}"), false));
        }
        let id = f.writer.as_deref()?;
        let name = self.machine_name(id);
        if !self.machine_reached(id) {
            return Some((
                format!(
                    "Written on {name}, which can't be reached: this is how it last was. Changing it here asks first"
                ),
                true,
            ));
        }
        let key = (f.project.clone(), f.slug.clone());
        match self.features.code_here.get(&key) {
            Some(CodeHere::Failed(why)) => {
                return Some((
                    format!("Written on {name}. Its code didn't come: {why}"),
                    true,
                ));
            }
            Some(CodeHere::Coming) => {
                return Some((format!("Written on {name}. Its code is on its way"), false));
            }
            _ => {}
        }
        let stands = view::panes_of(f)
            .into_iter()
            .filter_map(|pane| self.features.seen.get(pane))
            .all(|seen| seen.stands(feature::now()));
        if !stands {
            return Some((
                format!("Written on {name}, whose gerdr isn't open: agents there keep running"),
                true,
            ));
        }
        Some((
            format!("Written on {name}: changing it here moves it here. Only its commits show"),
            false,
        ))
    }
}

impl Engine {
    /// What a machine told of its features: they replace what it told before.
    pub(crate) fn machine_viewed(&mut self, id: &str, news: ViewNews) {
        let ViewNews {
            project,
            features,
            panes,
            names,
            moved,
        } = news;
        for (machine, name) in names {
            self.machines.names.entry(machine).or_insert(name);
        }
        let mut features = self.rivals(id, &project, features);
        // One running on this very machine: its numbers mean what they say here.
        for feature in &mut features {
            if let Some(run) = feature
                .sandbox
                .as_mut()
                .filter(|run| run.machine.as_deref().is_some_and(Self::is_this_machine))
            {
                run.machine = None;
                run.elsewhere = None;
                // Kept here when it moved: its tabs are this gerdr's own.
                if run.kept {
                    for pane in &mut run.panes {
                        if let Some(bare) = split_pane(pane).map(|(_, bare)| bare.to_owned()) {
                            *pane = bare;
                        }
                    }
                }
            }
        }
        let own: Vec<String> = (self.view.features.all.get(&project).into_iter().flatten())
            .map(|f| f.slug.clone())
            .collect();
        let others: Vec<String> = (self.viewed_of(&project).iter())
            .filter(|f| f.writer.as_deref() != Some(id))
            .map(|f| f.slug.clone())
            .collect();
        let (kept, clashing): (Vec<Feature>, Vec<Feature>) = (features.into_iter())
            .partition(|f| !own.contains(&f.slug) && !others.contains(&f.slug));
        for feature in clashing {
            if (self.view.features.clashes).insert((id.to_owned(), feature.slug.clone())) {
                let name = self.machines.machine_name(id);
                self.show_warning(format!(
                    "\u{201c}{}\u{201d} on {name} isn't shown: a feature here has its name",
                    feature.title
                ));
            }
        }
        self.set_machine_viewed(id, &project, kept, panes, &moved);
    }

    /// The features machine `id` tells of, without those that lost to a record
    /// seen here of the same feature. A record of this machine's that lost goes,
    /// and that machine is told of one of its own.
    fn rivals(&mut self, id: &str, project: &str, features: Vec<Feature>) -> Vec<Feature> {
        let me = own_id().unwrap_or_default();
        let mut kept = Vec::with_capacity(features.len());
        for feature in features {
            let mine = (self.view.features.all.get(project).into_iter().flatten())
                .find(|f| f.slug == feature.slug);
            match mine.map(|mine| lease::rival(mine, &me, &feature, id)) {
                Some(Rival::IWin) => {
                    self.claim_feature(id, project, &feature.slug);
                    continue;
                }
                Some(Rival::TheyWin) => self.lost_feature(project, &feature.slug, id),
                Some(Rival::Clash) | None => {}
            }
            // Two others having it, the higher shows.
            let shown = (self.viewed_of(project).iter())
                .find(|f| f.slug == feature.slug && f.writer.as_deref() != Some(id))
                .map(|f| (f.created, f.writer.clone().unwrap_or_default(), f.clone()));
            if let Some((created, writer, other)) = shown
                && created == feature.created
                && (other.epoch != 0 || feature.epoch != 0)
            {
                if lease::rival(&other, &writer, &feature, id) == Rival::IWin {
                    continue;
                }
                if let Some(list) = self.view.features.viewed.get_mut(project) {
                    list.retain(|f| f.slug != feature.slug);
                }
            }
            kept.push(feature);
        }
        kept
    }

    /// Machine `id`'s features of `project` are `features` now.
    fn set_machine_viewed(
        &mut self,
        id: &str,
        project: &str,
        mut features: Vec<Feature>,
        panes: BTreeMap<String, SeenPane>,
        moved: &BTreeMap<String, String>,
    ) {
        // While it is being taken over it shows as it was, whatever that machine
        // has of it by now, and so does one that moved to a machine connected here,
        // until that one tells of it: its workspace would go with it. Said to have
        // moved here, it is what that machine kept from an earlier move, while it
        // takes the feature back.
        let holds = |slug: &str| {
            let key = (project.to_owned(), slug.to_owned());
            self.jobs.taking.contains_key(&key)
                || moved.get(slug).is_some_and(|to| {
                    self.machines.work_of(to).is_some() || Self::is_this_machine(to)
                })
        };
        let held: Vec<Feature> = (self.viewed_of(project).iter())
            .filter(|f| f.writer.as_deref() == Some(id) && holds(&f.slug))
            .cloned()
            .collect();
        features.retain(|f| !holds(&f.slug));
        features.extend(held);
        // Over there, or not open any more: its code here goes the same. What only
        // moved to another machine shows from there.
        let gone: Vec<(String, String)> = (self.viewed_of(project).iter())
            .filter(|f| f.writer.as_deref() == Some(id) && f.status == Status::Open)
            .filter(|f| {
                !(features.iter()).any(|new| new.slug == f.slug && new.status == Status::Open)
            })
            .map(|f| (f.slug.clone(), f.title.clone()))
            .collect();
        for (slug, title) in gone {
            match moved.get(&slug) {
                Some(to) => self.say_moved(project, &slug, &title, to, false),
                None => {
                    let name = self.machines.machine_name(id);
                    self.out.push(Effect::LeftHere {
                        project: project.to_owned(),
                        slug: slug.clone(),
                        running: format!(
                            "\u{201c}{title}\u{201d} is over on {name}: its folder here goes, and something runs in it"
                        ),
                        closed: format!("\u{201c}{title}\u{201d} is over on {name}"),
                    });
                }
            }
            (self.view.features.code_here).remove(&(project.to_owned(), slug));
        }
        let list = self
            .view
            .features
            .viewed
            .entry(project.to_owned())
            .or_default();
        let before: Vec<Feature> = (list.iter())
            .filter(|f| f.writer.as_deref() == Some(id))
            .cloned()
            .collect();
        let changed = before != features;
        list.retain(|f| f.writer.as_deref() != Some(id));
        list.extend(features);
        list.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.slug.cmp(&b.slug)));
        self.view.features.seen.retain(|_, s| s.writer != id);
        self.view.features.seen.extend(panes);
        if changed {
            self.seen_folders_changed();
        }
    }

    /// Read what's kept of other machines, from before: their features show with
    /// the machines away too. Only the machines saved: a copy of one taken out of
    /// the settings by hand stays where it is, shown once it is back.
    pub(crate) fn load_viewed(&mut self) {
        let data = crate::projects::data_dir();
        let Some(home) = crate::home_dir().map(|h| h.to_string_lossy().into_owned()) else {
            return;
        };
        let projects: Vec<String> = (self.projects.projects.iter())
            .map(|p| p.id.clone())
            .collect();
        for id in view::kept_ids(&data) {
            let root = view::root(&data, &id);
            let Some(place) = view::read_place(&root) else {
                continue;
            };
            if !self.machines.saved.contains_key(&place.name) {
                continue;
            }
            self.machines
                .names
                .entry(id.clone())
                .or_insert_with(|| place.name.clone());
            for project in &projects {
                let (features, panes, names) = self.read_kept(&root, &place, &id, project, &home);
                if features.is_empty() {
                    continue;
                }
                let news = ViewNews {
                    project: project.clone(),
                    features,
                    panes,
                    names,
                    moved: BTreeMap::new(),
                };
                self.machine_viewed(&id, news);
            }
        }
    }

    /// What's kept of machine `id`'s features of `project`.
    fn read_kept(
        &self,
        root: &Path,
        place: &view::Place,
        id: &str,
        project: &str,
        home: &str,
    ) -> (
        Vec<Feature>,
        BTreeMap<String, SeenPane>,
        BTreeMap<String, String>,
    ) {
        let here = view::side_here(home, root);
        let folders = self.folders_from(&place.name, project);
        let dir = store::project_dir(Some(root), project);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Default::default();
        };
        let mut features: Vec<Feature> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let dir = entry.path();
                Some((std::fs::read(dir.join(store::FILE)).ok()?, dir))
            })
            .filter_map(|(raw, dir)| {
                read_copy(&raw, &dir, &place.side(), &here, &folders, id)
                    .inspect_err(|why| tracing::warn!("reading a copy of {project}: {why}"))
                    .ok()
            })
            .collect();
        features.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.slug.cmp(&b.slug)));
        let live = view::read_live(root, project);
        let panes = view::seen_panes(&features, live.as_ref(), id);
        (features, panes, live.map(|l| l.names).unwrap_or_default())
    }

    /// `project`'s folders on machine `name` to here: its file says them the
    /// other way, as work goes there.
    pub(crate) fn folders_from(&self, name: &str, project: &str) -> BTreeMap<String, String> {
        (self.projects.project(project))
            .and_then(|p| p.workflow.machine_folders.get(name))
            .map(flipped)
            .unwrap_or_default()
    }

    /// Say what's wanted of each machine: every project's features, and the
    /// code of those a desktop shows (`Features::code_wanted`).
    pub(crate) fn views_tick(&mut self) {
        let projects: Vec<String> = (self.projects.projects.iter())
            .map(|p| p.id.clone())
            .collect();
        let names: Vec<String> = self.machines.links.keys().cloned().collect();
        for name in names {
            let Some(id) = (self.machines.links.get(&name))
                .and_then(|l| l.work.as_ref())
                .map(|work| work.id.clone())
            else {
                continue;
            };
            let mut ask = ViewAsk::default();
            for project in &projects {
                let holding: Vec<String> = (self.jobs.taking.keys())
                    .filter(|(p, _)| p == project)
                    .map(|(_, slug)| slug.clone())
                    .collect();
                let code: Vec<String> = (self.viewed_of(project).iter())
                    .filter(|f| f.writer.as_deref() == Some(id.as_str()))
                    .filter(|f| !holding.contains(&f.slug))
                    .filter(|f| {
                        (self.view.features.code_wanted)
                            .contains(&(project.clone(), f.slug.clone()))
                    })
                    .map(|f| f.slug.clone())
                    .collect();
                for slug in &code {
                    (self.view.features.code_here)
                        .entry((project.clone(), slug.clone()))
                        .or_insert(CodeHere::Coming);
                }
                let panes: Vec<String> =
                    (self.view.features.all.get(project).into_iter().flatten())
                        .filter(|f| f.status == Status::Open)
                        .filter_map(|f| f.sandbox.as_ref())
                        .filter(|run| run.kept && run.machine.as_deref() == Some(id.as_str()))
                        .flat_map(|run| run.panes.clone())
                        .collect();
                let asked = ProjectAsk {
                    folders: self.folders_from(&name, project),
                    code,
                    holding,
                    panes,
                };
                ask.projects.insert(project.clone(), asked);
            }
            if let Some(work) = (self.machines.links.get(&name)).and_then(|l| l.work.as_ref()) {
                work.ask_views(ask);
            }
        }
    }

    /// How the panes of this machine's own features of `project` stand, for
    /// the flow daemons of other machines: they can't ask them themselves, and
    /// may have no link to the machines they are on. Said anew when that
    /// changed or it has been a while (`view::LIVE_EVERY`).
    pub(crate) fn live_of(&mut self, project: &str) -> Live {
        let all = self
            .view
            .features
            .all
            .get(project)
            .map_or(&[][..], Vec::as_slice);
        // Sandboxes running here for features written elsewhere now: their
        // writers show the tabs by what this says.
        let kept: Vec<&lease::Kept> = (self.jobs.kept.values())
            .filter(|k| k.project == project)
            .collect();
        let session = (self.projects.project(project))
            .map(|p| p.session.clone())
            .unwrap_or_default();
        let terminals = (self.seen.get(&session)).map(|seen| &seen.terminals);
        let here = |pane: &str| {
            let key = crate::agents::AgentKey::Herdr(pane.to_owned());
            let (status, alive) = self.agent_key_state(project, &key);
            LivePane {
                terminal: terminals.and_then(|t| t.get(pane).cloned()),
                status,
                alive,
                rows: None,
                session: None,
            }
        };
        let mut panes = BTreeMap::new();
        for feature in all.iter().filter(|f| f.status == Status::Open) {
            let tabs_there = (feature.sandbox.as_ref())
                .filter(|run| run.kept)
                .map_or(&[][..], |run| run.panes.as_slice());
            for pane in view::panes_of(feature) {
                // A tab of the gerdr its sandbox runs on, as that one says.
                if tabs_there.iter().any(|tab| tab == pane) {
                    let seen = self.view.features.seen.get(pane);
                    let shown = LivePane {
                        terminal: seen.and_then(|s| s.terminal.clone()),
                        status: seen.and_then(|s| s.status),
                        alive: seen.is_some_and(|s| s.alive),
                        rows: seen.and_then(|s| s.rows),
                        session: seen.and_then(|s| s.session.clone()),
                    };
                    panes.insert(pane.to_owned(), shown);
                    continue;
                }
                let shown = match split_pane(pane) {
                    Some((id, bare)) => {
                        let key = crate::agents::AgentKey::Herdr(pane.to_owned());
                        let (status, alive) = self.agent_key_state(project, &key);
                        LivePane {
                            terminal: (self.machines.work_of(id))
                                .and_then(|w| w.panes.as_ref())
                                .and_then(|p| p.get(bare))
                                .map(|l| l.terminal.clone()),
                            status,
                            alive,
                            rows: None,
                            session: None,
                        }
                    }
                    None => here(pane),
                };
                panes.insert(pane.to_owned(), shown);
            }
        }
        for pane in kept.iter().flat_map(|k| &k.panes) {
            panes.insert(pane.clone(), here(pane));
        }
        let names = (self.machines.names.iter())
            .map(|(id, name)| (id.clone(), name.clone()))
            .collect();
        let mut live = Live {
            at: 0,
            session,
            names,
            panes,
        };
        let now = feature::now();
        let last = self.view.features.live_last.get(project);
        let due = last.is_none_or(|(last, at)| {
            *last != live || (!live.panes.is_empty() && now.saturating_sub(*at) >= view::LIVE_EVERY)
        });
        if !due && let Some((_, at)) = last {
            live.at = *at;
            return live;
        }
        (self.view.features.live_last).insert(project.to_owned(), (live.clone(), now));
        live.at = now;
        live
    }

    /// The machine called `name` is taken away: every id seen under that name,
    /// as a machine set up anew gets another.
    pub(crate) fn forget_viewed_of(&mut self, name: &str) {
        let ids: Vec<String> = (self.machines.names.iter())
            .filter(|(_, called)| called.as_str() == name)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.machines.left_there_forgotten(&id);
            self.machines.names.remove(&id);
            self.forget_viewed(&id);
        }
    }

    /// Machine `id` is taken away: what was kept of it goes, off the thread, and
    /// its features no longer show.
    fn forget_viewed(&mut self, id: &str) {
        let projects: Vec<String> = self.view.features.viewed.keys().cloned().collect();
        for project in projects {
            self.set_machine_viewed(id, &project, Vec::new(), BTreeMap::new(), &BTreeMap::new());
        }
        let root = view::root(&crate::projects::data_dir(), id);
        let spawned = std::thread::Builder::new()
            .name("forget a machine".into())
            .spawn(move || {
                view::forget_machine(
                    &root,
                    &[crate::machines::remote_sandbox::LEFT],
                    &AtomicBool::new(false),
                )
            });
        if let Err(err) = spawned {
            tracing::warn!("removing what's kept of a machine: {err}");
        }
    }
}

/// This machine's id, if it has one: it has once another connected to it.
pub(crate) fn own_id() -> Option<String> {
    // Once it is there it stays; until then, asking again costs a failed open.
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(id) = ID.get() {
        return Some(id.clone());
    }
    let raw = std::fs::read_to_string(crate::projects::data_dir().join("machine-id")).ok()?;
    let id = raw.trim().to_owned();
    (!id.is_empty()).then(|| ID.get_or_init(|| id).clone())
}

impl crate::flow::view::View {
    /// This project's features other machines write.
    pub(crate) fn viewed_of(&self, project: &str) -> &[Feature] {
        self.features.viewed.get(project).map_or(&[], Vec::as_slice)
    }

    /// Everything reading a feature's files finds those of the ones shown here.
    pub(crate) fn seen_folders_changed(&self) {
        let data = crate::projects::data_dir();
        let own = |project: &str, slug: &str| {
            (self.features.all.get(project).into_iter().flatten()).any(|f| f.slug == slug)
        };
        let seen = (self.features.viewed.iter())
            .flat_map(|(project, all)| all.iter().map(move |f| (project, f)))
            .filter(|(project, f)| !own(project, &f.slug))
            .filter_map(|(project, f)| {
                let root = view::root(&data, f.writer.as_deref()?);
                let dir = store::dir(Some(&root), project, &f.slug);
                // Just moved away, its copy isn't here yet: its files still are.
                dir.is_dir()
                    .then(|| ((project.clone(), f.slug.clone()), dir))
            })
            .collect();
        store::set_seen(seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_read_the_other_way() {
        let there = BTreeMap::from([("/here/app".to_owned(), "/there/work/app".to_owned())]);
        assert_eq!(
            flipped(&there),
            BTreeMap::from([("/there/work/app".to_owned(), "/here/app".to_owned())])
        );
    }

    #[test]
    fn a_copy_reads_with_this_machines_paths() {
        let there = Side {
            home: "/home/ana".into(),
            data: "/home/ana/.local/share/gerdr".into(),
        };
        let here = Side {
            home: "/home/lg".into(),
            data: "/home/lg/.local/share/gerdr/machines/m1".into(),
        };
        let mut f = crate::feature::tests::feature("a", 5);
        f.root = "/home/ana/app".into();
        f.dir = "/home/ana/app/.features/a".into();
        let raw = serde_json::to_vec(&f).unwrap();
        let none = Path::new("/nowhere");
        let out = read_copy(&raw, none, &there, &here, &BTreeMap::new(), "m1").unwrap();
        assert_eq!(out.root, Path::new("/home/lg/app"));
        assert_eq!(out.writer.as_deref(), Some("m1"));
        // A folder named in the project's file goes where it says.
        let moved = BTreeMap::from([("/home/ana/app".to_owned(), "/src/app".to_owned())]);
        let out = read_copy(&raw, none, &there, &here, &moved, "m1").unwrap();
        assert_eq!(out.dir, Path::new("/src/app/.features/a"));
    }

    #[test]
    fn a_copy_reads_with_the_history_beside_it() {
        let t = std::env::temp_dir().join(format!("gerdr-views-copy-{}", std::process::id()));
        let dir = t.join("features/p/a");
        let mut f = crate::feature::tests::feature("a", 5);
        f.log(1, "created");
        f.log(2, "Brief ticked");
        store::save_at(&dir, &f).unwrap();
        let raw = std::fs::read(dir.join(store::FILE)).unwrap();
        let side = Side {
            home: "/home/ana".into(),
            data: "/home/ana/.local/share/gerdr".into(),
        };
        let out = read_copy(&raw, &dir, &side, &side, &BTreeMap::new(), "m1").unwrap();
        assert_eq!(out.history, f.history);
        // The record alone has none.
        let bare = read_copy(
            &raw,
            Path::new("/nowhere"),
            &side,
            &side,
            &BTreeMap::new(),
            "m1",
        );
        assert!(bare.unwrap().history.is_empty());
        // What is beside it changes without the record: the stamp tells.
        let kept = view::read_record(&t, "p", "a").unwrap();
        assert_eq!((kept.raw.as_slice(), &kept.dir), (raw.as_slice(), &dir));
        f.log(3, "Plan ticked");
        store::save_at(&dir, &f).unwrap();
        let again = view::read_record(&t, "p", "a").unwrap();
        assert_eq!(again.raw, kept.raw);
        assert_ne!(again.stamp, kept.stamp);
        std::fs::remove_dir_all(&t).unwrap();
    }
}

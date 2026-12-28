//! One opening of a project: which one, what opens in it once it shows,
//! and what the questions on the way said. It moves into whatever waits
//! (the switch dialog, the question about its commands, its start
//! commands), so a cancelled one leaves nothing behind.
//!
//! What it does next is decided here (`Opening::next`), once for every
//! entry point; the window carries it out (`Gerdr::open`).

use std::{ffi::OsString, path::PathBuf};

use super::{
    Stops,
    hooks::Hook,
    press::{self, Press, Run},
};
use crate::WorkspaceKind;

/// An opening of project `id`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opening {
    pub id: String,
    /// The project was made for this: the switch dialog's Cancel lets it
    /// go, and it is said to be made once shown.
    pub created: bool,
    /// Ask for a folder when it shows without workspaces.
    pub pick: bool,
    /// Show it although another gerdr has it open, as `--attach` does for
    /// every project: the refusal's "Join here".
    pub attach: bool,
    /// The project left for it, by id, and what of it to stop: the switch
    /// dialog's answer.
    pub left: Option<(String, Stops)>,
    /// Whether its start commands went through, once they were run for it.
    pub started: Option<bool>,
    /// What to do in it once shown, in order.
    pub work: Vec<Work>,
}

/// What an opening does in its project once shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    /// Open the folder as a workspace of its kind; Cursor needs none.
    Open(Option<PathBuf>, WorkspaceKind),
    /// Show the feature, by its slug.
    Feature(String),
    /// Have the agent CLI of this command draft its home's `AGENTS.md`.
    Draft(String),
    /// Clone its home repository `url` into `folder`, in a terminal.
    Clone { url: String, folder: PathBuf },
}

/// What a window sees of the project an opening is about.
pub(crate) struct Sees<'a> {
    /// The project shown, by id.
    pub shown: Option<&'a str>,
    /// Another gerdr has it open.
    pub elsewhere: bool,
    /// It is being stopped, by any gerdr.
    pub stopping: bool,
    /// Its start commands run.
    pub starting: bool,
    /// An earlier opening of it waits for them, or for the stop.
    pub waiting: bool,
    /// As its press plan sees it; none for one that is gone.
    pub project: Option<press::Sees<'a>>,
}

/// What an opening does next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Nothing: another gerdr has the project open.
    Refuse,
    /// Join the opening waiting already (`Opening::join`).
    Join,
    /// Ask what to stop of the project shown.
    AskSwitch,
    /// Wait until it is stopped, then open it anew: its session is going
    /// down, and its start commands don't run while its stop commands do.
    WaitStop,
    /// Do what the press plan says: ask about its commands.
    Press(Press),
    /// Wait for its start commands, which run already.
    Wait,
    /// Run its start commands, then show it; its commands trusted first
    /// when `trust`.
    Start { trust: bool },
    /// Show it, and do its work.
    Show { trust: bool },
}

impl Opening {
    /// Showing project `id`, asking for a folder if it has no workspaces.
    pub fn of(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            pick: true,
            ..Self::default()
        }
    }

    /// Project `id` with `work` to do in it.
    pub fn with(id: &str, work: Vec<Work>) -> Self {
        Self {
            id: id.to_owned(),
            work,
            ..Self::default()
        }
    }

    /// The same, of a project made for it.
    pub fn created(self) -> Self {
        Self {
            created: true,
            ..self
        }
    }

    /// What it does next, `yes` being the `seen` of the question about its
    /// project's commands said yes to (see `projects::press`).
    pub(crate) fn next(&self, sees: &Sees, yes: Option<&str>) -> Step {
        if sees.shown == Some(self.id.as_str()) {
            return Step::Show { trust: false };
        }
        // Not even its start commands: they belong to the gerdr it is open in.
        if sees.elsewhere && !self.attach {
            return Step::Refuse;
        }
        // What to stop was asked for the first.
        if sees.waiting {
            return Step::Join;
        }
        let answered = |shown| self.left.as_ref().is_some_and(|(left, _)| left == shown);
        if sees.shown.is_some_and(|shown| !answered(shown)) {
            return Step::AskSwitch;
        }
        if sees.stopping {
            return Step::WaitStop;
        }
        let Some(project) = (sees.project.as_ref()).filter(|_| self.started.is_none()) else {
            return Step::Show { trust: false };
        };
        // Its start, run and stop commands may come from a shared file.
        let press = press::Sees {
            runs: project.runs || sees.starting,
            unreadable: project.unreadable.clone(),
            ..*project
        };
        let trust = match press::runs(&press, Run::Open, yes) {
            Press::Go { trust } => trust,
            press => return Step::Press(press),
        };
        if sees.starting {
            return Step::Wait;
        }
        match project.runs || Hook::BeforeStart.line(project.project).is_empty() {
            true => Step::Show { trust },
            false => Step::Start { trust },
        }
    }

    /// Take in `other`, asked for while this one waits: what it was to do
    /// comes after, but for what this one does already.
    pub fn join(&mut self, other: Self) {
        for work in other.work {
            if !self.work.contains(&work) {
                self.work.push(work);
            }
        }
        // One of them that wants no folder has its own.
        self.pick &= other.pick;
        self.attach |= other.attach;
    }

    /// What a new gerdr is started with to do it instead: its project and
    /// folders. None when it has work the command line can't say. A
    /// feature is left out: the project opens without it.
    pub fn new_gerdr_args(&self) -> Option<Vec<OsString>> {
        let mut args: Vec<OsString> = vec!["--project".into(), self.id.clone().into(), "--".into()];
        for work in &self.work {
            match work {
                Work::Open(Some(folder), WorkspaceKind::Project) => args.push(folder.into()),
                Work::Feature(_) => {}
                Work::Open(..) | Work::Draft(_) | Work::Clone { .. } => return None,
            }
        }
        Some(args)
    }

    /// Project `old` is `new` now.
    pub fn renamed(&mut self, old: &str, new: &str) {
        let ids = std::iter::once(&mut self.id).chain(self.left.as_mut().map(|(id, _)| id));
        for id in ids.filter(|id| *id == old) {
            *id = new.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::Project;

    fn shop(start: &str) -> Project {
        let mut p = Project::new("shop".into(), "Shop".into());
        p.before_start = start.into();
        p
    }

    /// Stopped, with nothing in the way.
    fn sees(project: &Project, trusted: bool) -> Sees<'_> {
        Sees {
            shown: None,
            elsewhere: false,
            stopping: false,
            starting: false,
            waiting: false,
            project: Some(press::Sees {
                project,
                trusted,
                runs: false,
                window: false,
                stopping: false,
                cloning: false,
                edited: false,
                unreadable: None,
            }),
        }
    }

    fn folder(dir: &str) -> Work {
        Work::Open(Some(dir.into()), WorkspaceKind::Project)
    }

    #[test]
    fn it_asks_about_the_switch_then_its_commands_then_starts_and_shows() {
        let shop = shop("make up");
        let mut o = Opening::of("shop");
        let mut sees = sees(&shop, false);
        sees.shown = Some("aft");
        assert_eq!(o.next(&sees, None), Step::AskSwitch);
        o.left = Some(("aft".into(), Stops::default()));
        let Step::Press(Press::Ask { seen, .. }) = o.next(&sees, None) else {
            panic!("no question about its commands");
        };
        assert_eq!(o.next(&sees, Some(&seen)), Step::Start { trust: true });
        // A yes to what it no longer runs asks again.
        assert!(matches!(o.next(&sees, Some("old")), Step::Press(_)));
        for started in [true, false] {
            o.started = Some(started);
            assert_eq!(o.next(&sees, None), Step::Show { trust: false });
        }
        // Another project shown since: what to stop of it was not asked.
        sees.shown = Some("web");
        assert_eq!(o.next(&sees, None), Step::AskSwitch);
    }

    #[test]
    fn one_shown_or_running_only_shows() {
        let shop = shop("make up");
        let mut sees = sees(&shop, false);
        sees.shown = Some("shop");
        // Even one another gerdr has open too.
        sees.elsewhere = true;
        let o = Opening::of("shop");
        assert_eq!(o.next(&sees, None), Step::Show { trust: false });
        sees.shown = None;
        sees.elsewhere = false;
        sees.project.as_mut().unwrap().runs = true;
        assert_eq!(o.next(&sees, None), Step::Show { trust: false });
    }

    #[test]
    fn one_open_elsewhere_is_refused_before_any_question() {
        let shop = shop("make up");
        let mut sees = sees(&shop, false);
        sees.shown = Some("aft");
        sees.elsewhere = true;
        sees.waiting = true;
        let mut o = Opening::of("shop");
        assert_eq!(o.next(&sees, None), Step::Refuse);
        // "Join here": on with it, its questions too.
        o.attach = true;
        sees.waiting = false;
        assert_eq!(o.next(&sees, None), Step::AskSwitch);
    }

    #[test]
    fn while_it_starts_a_second_opening_joins_the_first() {
        let shop = shop("make up");
        let mut sees = sees(&shop, true);
        sees.starting = true;
        // Run by hand: nothing waits for them yet.
        assert_eq!(Opening::of("shop").next(&sees, None), Step::Wait);
        sees.shown = Some("aft");
        sees.waiting = true;
        let mut first = Opening::with("shop", vec![folder("/api")]);
        first.left = Some(("aft".into(), Stops::ALL));
        let second = Opening::with("shop", vec![folder("/api"), folder("/web")]);
        assert_eq!(second.next(&sees, None), Step::Join);
        first.join(second);
        assert_eq!(first.work, [folder("/api"), folder("/web")]);
        assert_eq!(first.left, Some(("aft".into(), Stops::ALL)));
        // One without a folder doesn't have the first ask for one.
        first.join(Opening::of("shop"));
        assert!(!first.pick);
    }

    #[test]
    fn one_being_stopped_is_waited_for_once_what_to_stop_here_is_said() {
        let shop = shop("make up");
        let mut sees = sees(&shop, true);
        sees.stopping = true;
        sees.shown = Some("aft");
        let mut o = Opening::of("shop");
        assert_eq!(o.next(&sees, None), Step::AskSwitch);
        o.left = Some(("aft".into(), Stops::default()));
        assert_eq!(o.next(&sees, None), Step::WaitStop);
        // Started for it before the stop: they run again.
        o.started = Some(true);
        assert_eq!(o.next(&sees, None), Step::WaitStop);
        sees.waiting = true;
        assert_eq!(o.next(&sees, None), Step::Join);
        o.started = None;
        sees.waiting = false;
        sees.stopping = false;
        assert_eq!(o.next(&sees, None), Step::Start { trust: false });
    }

    #[test]
    fn a_new_gerdr_takes_folders_and_nothing_it_cant_be_told() {
        let args = |work| Opening::with("shop", work).new_gerdr_args();
        let says = |words: &[&str]| Some(words.iter().map(OsString::from).collect());
        assert_eq!(args(vec![]), says(&["--project", "shop", "--"]));
        let work = vec![Work::Feature("cart".into()), folder("/api"), folder("/web")];
        assert_eq!(
            args(work),
            says(&["--project", "shop", "--", "/api", "/web"])
        );
        let clone = Work::Clone {
            url: "git@host:shop.git".into(),
            folder: "/shop".into(),
        };
        for work in [
            Work::Open(Some("/api".into()), WorkspaceKind::Terminal),
            Work::Open(None, WorkspaceKind::Cursor),
            Work::Draft("claude".into()),
            clone,
        ] {
            assert_eq!(args(vec![folder("/web"), work]), None);
        }
    }

    #[test]
    fn a_new_id_goes_for_the_project_and_the_one_left() {
        let mut o = Opening::of("shop");
        o.left = Some(("aft".into(), Stops::ALL));
        o.renamed("shop", "store");
        o.renamed("aft", "after");
        assert_eq!(o.id, "store");
        assert_eq!(o.left, Some(("after".into(), Stops::ALL)));
    }
}

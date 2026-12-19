//! The one way lines reach a feature's stage agents: its prompt, comments
//! sent back, nudges, fix rounds. Each goes through `tell_stage_agent`, so
//! what was typed can be kept with the feature's AI work (see `ai_work`).

#[cfg(feature = "desktop")]
mod desktop;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::{
    ai_work::{self, BlobRef, Event, Line, SendKind, Via},
    feature::{Stage, agents::StageRun, store},
};

/// A line typed into a stage's agent, as the AI work keeps it. It goes
/// along to where it can still fail later: another machine.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Told {
    pub project: String,
    pub slug: String,
    pub stage: Stage,
    /// The run of the stage it went to.
    pub n: u32,
    pub kind: SendKind,
    /// The line as gerdr has it, its paths as they read here.
    pub text: String,
}

impl ai_work::Live {
    /// Keep `told`, gone `via`, with its feature's AI work: what it was and
    /// the files it names, or why it couldn't go.
    pub(crate) fn keep_told(&self, told: &Told, via: Via, sent: &Result<(), String>) {
        let Some(dir) = self.dir(&told.project, &told.slug) else {
            return;
        };
        let event = match sent {
            Ok(()) => {
                let data = store::dir(None, &told.project, &told.slug);
                let files = keep_files(&dir, &files_named(&told.text, &data));
                sent_event(told, via, files)
            }
            Err(why) => failed_event(told, via, why, false),
        };
        self.keep_told_line(told, &dir, event);
    }

    /// `told`, which went at once, didn't reach the agent `via`: `why`.
    pub(crate) fn told_failed(&self, told: &Told, via: Via, why: &str) {
        if let Some(dir) = self.dir(&told.project, &told.slug) {
            self.keep_told_line(told, &dir, failed_event(told, via, why, true));
        }
    }

    /// Append `event`, of `told`, to the AI work in feature folder `dir`,
    /// for the stats soon. One that can't be kept is said as the feature's
    /// problem, as the rest of its AI work says it.
    fn keep_told_line(&self, told: &Told, dir: &Path, event: Event) {
        let at = format!("{}/{}", told.project, told.slug);
        match ai_work::write::append(dir, &Line::now(event)) {
            Ok(()) => {
                crate::problems::clear_at("ai-work", &at);
                self.send(ai_work::thread::Job::Index {
                    project: told.project.clone(),
                    slug: told.slug.clone(),
                });
            }
            Err(err) => crate::problems::report_at(
                "ai-work",
                &at,
                format!(
                    "Couldn't keep a line typed into {}'s agent: {err}",
                    told.stage.label()
                ),
            ),
        }
    }
}

/// How a line reaches the agent of `run` (see `send_told`).
pub(crate) fn via(run: Option<&StageRun>) -> Via {
    run.and_then(StageRun::agent_pane).map_or(Via::Pane, |pane| pane.via())
}

/// `told` went `via`, naming `files`.
fn sent_event(told: &Told, via: Via, files: BTreeMap<String, BlobRef>) -> Event {
    Event::Sent {
        stage: told.stage,
        n: told.n,
        send: told.kind,
        text: told.text.clone(),
        files,
        via,
    }
}

/// `told` couldn't go `via`: `why`; `went`: it was taken at once first.
fn failed_event(told: &Told, via: Via, why: &str, went: bool) -> Event {
    Event::SendFailed {
        stage: told.stage,
        n: told.n,
        send: told.kind,
        text: told.text.clone(),
        via,
        why: why.to_owned(),
        went,
    }
}

/// The paths under data folder `data` that `text` names, each once, in
/// the order named. A path ends where the text around it starts: a space,
/// a quote, a closing bracket, or a full stop or colon at its end.
fn files_named(text: &str, data: &Path) -> Vec<PathBuf> {
    let Some(data) = data.to_str().filter(|d| !d.is_empty()) else {
        return Vec::new();
    };
    let ends = |c: char| c.is_whitespace() || "\"'`)]>,;".contains(c);
    let mut found: Vec<PathBuf> = Vec::new();
    for (at, _) in text.match_indices(data) {
        let rest = &text[at..];
        let path = rest[..rest.find(ends).unwrap_or(rest.len())].trim_end_matches(['.', ':']);
        let below = path.len() > data.len() + 1 && path[data.len()..].starts_with('/');
        let path = PathBuf::from(path);
        if below && !found.contains(&path) {
            found.push(path);
        }
    }
    found
}

/// The files of `paths` kept as blobs in feature folder `dir`, by their
/// path. What isn't a file is left out.
fn keep_files(dir: &Path, paths: &[PathBuf]) -> BTreeMap<String, BlobRef> {
    let mut kept = BTreeMap::new();
    for path in paths.iter().filter(|p| p.is_file()) {
        let blob = std::fs::read(path).and_then(|bytes| ai_work::blobs::put(dir, &bytes));
        match blob {
            Ok(blob) => {
                kept.insert(path.display().to_string(), blob);
            }
            Err(err) => tracing::warn!("keeping {} with the AI work: {err}", path.display()),
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(kind: SendKind) -> Told {
        Told {
            project: "p".into(),
            slug: "s".into(),
            stage: Stage::Build,
            n: 3,
            kind,
            text: format!("{kind:?} line"),
        }
    }

    #[test]
    fn every_kind_is_kept_as_sent_with_its_files() {
        use SendKind::*;
        let kinds = [
            Start,
            SendBack,
            PlanReviewBack,
            Nudge,
            Compact,
            FixPlan,
            FixOn,
            FixGo,
            BuildCheck,
            Continue,
        ];
        for kind in kinds {
            let files = BTreeMap::from([("/d/a.md".to_owned(), BlobRef::of(b"a"))]);
            let event = sent_event(&told(kind), Via::Machine, files.clone());
            assert_eq!(
                event,
                Event::Sent {
                    stage: Stage::Build,
                    n: 3,
                    send: kind,
                    text: format!("{kind:?} line"),
                    files,
                    via: Via::Machine,
                },
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_failure_now_or_later_is_kept_with_why() {
        let event = failed_event(
            &told(SendKind::FixGo),
            Via::Machine,
            "the machine didn't answer",
            true,
        );
        assert_eq!(
            event,
            Event::SendFailed {
                stage: Stage::Build,
                n: 3,
                send: SendKind::FixGo,
                text: "FixGo line".into(),
                via: Via::Machine,
                why: "the machine didn't answer".into(),
                went: true,
            }
        );
        let line = serde_json::to_string(&Line::now(event)).unwrap();
        assert!(line.contains(r#""kind":"send_failed""#), "{line}");
        assert!(line.contains(r#""send":"fix_go""#), "{line}");
    }

    #[test]
    fn files_named_are_those_under_the_data_folder() {
        let data = Path::new("/data/features/p/s");
        let text = "Read /data/features/p/s/prompts/build-1.md, then `/data/features/p/s/fix-plan.md`. \
                    Not /data/features/p/sx/a.md nor /data/features/p/s nor /elsewhere/b.md; \
                    again /data/features/p/s/prompts/build-1.md:";
        assert_eq!(
            files_named(text, data),
            [
                PathBuf::from("/data/features/p/s/prompts/build-1.md"),
                PathBuf::from("/data/features/p/s/fix-plan.md"),
            ]
        );
        assert!(files_named("no paths here", data).is_empty());
    }

    #[test]
    fn only_files_are_kept() {
        let dir = std::env::temp_dir().join(format!("gerdr-told-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.md");
        std::fs::write(&file, "abc").unwrap();
        let kept = keep_files(&dir, &[file.clone(), dir.join("gone.md"), dir.clone()]);
        assert_eq!(
            kept,
            BTreeMap::from([(file.display().to_string(), BlobRef::of(b"abc"))])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_line_goes_where_its_agent_is() {
        let pane = |p: &str| StageRun {
            pane: Some(p.into()),
            ..StageRun::default()
        };
        assert_eq!(via(Some(&pane("p1"))), Via::Pane);
        assert_eq!(via(Some(&pane("m/p1"))), Via::Machine);
        assert_eq!(via(None), Via::Pane);
    }
}

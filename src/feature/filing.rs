//! What became of the proposals of a retro or a project run, the same steps
//! for both: approved, they are filed as issues for the team, those of a run
//! under its umbrella issue, or made features. Filing stops at the first
//! issue that fails; approved again, it skips those filed and files the rest,
//! then the umbrella issue if it is missing.
//!
//! Each kind keeps this on disk its own way (`Feature::retro_filed` and
//! `retro_into`, a run's `run.json`) and turns it into a `Filing` and back.
//! Making a feature stays each kind's own; what it made is kept here.

use std::collections::BTreeMap;

use super::proposals::{self, Proposal};
use crate::{features::project_run::RunKind, inbox::tracker::Filed};

/// What became of a retro's or a project run's proposals so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filing {
    /// The issues the first proposals not made features were filed as, in
    /// order.
    pub filed: Vec<String>,
    /// The umbrella issue, filed once all the proposals were.
    pub umbrella: Option<String>,
    /// The features made one from each proposal (counted from 0): those
    /// aren't filed, nor offered again.
    pub made: BTreeMap<usize, String>,
    /// The feature, or features, all the proposals became: none is left.
    pub made_all: Option<String>,
}

/// Whose proposals: a shipped feature's retro or a project run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Retro {
        project: String,
        slug: String,
        /// The feature's title, for its issues' footer.
        title: String,
    },
    Run {
        kind: RunKind,
        id: u64,
    },
}

/// What Approve does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approve {
    /// Nothing is left: all filed, or made features.
    Done,
    /// Some were filed before one failed: the rest are filed, no question
    /// asked.
    Resume,
    /// Nothing filed yet: ask whether to file them or make a feature.
    Ask,
}

/// What filing came to: the issues filed this time, the umbrella if it was,
/// and why it stopped if it did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Went {
    pub filed: Vec<Filed>,
    pub umbrella: Option<String>,
    pub failed: Option<String>,
}

impl Origin {
    /// What each of its issues' bodies ends with.
    pub fn footer(&self) -> String {
        match self {
            Origin::Retro { title, .. } => {
                format!("From the retro of feature \u{201c}{title}\u{201d} (gerdr).")
            }
            Origin::Run { kind, id } => {
                format!("From gerdr's {} (run {id}).", kind.what().to_lowercase())
            }
        }
    }

    /// The label of its umbrella issue; `None`: it files none.
    pub fn umbrella_label(&self) -> Option<&'static str> {
        match self {
            Origin::Retro { .. } => None,
            Origin::Run { kind, .. } => Some(kind.label()),
        }
    }

    /// Whether its file may say `proposals::NONE`: a run's umbrella issue
    /// is filed even when it proposes nothing.
    pub fn accepts_none(&self) -> bool {
        matches!(self, Origin::Run { .. })
    }

    /// Its proposals, as messages name them after "the".
    pub fn proposals(&self) -> &'static str {
        match self {
            Origin::Retro { .. } => "retro's proposals",
            Origin::Run { .. } => "proposals",
        }
    }

    /// Why its proposals can't change: filed or made a feature.
    pub fn made(&self) -> &'static str {
        match self {
            Origin::Retro { .. } => crate::features::retro::MADE,
            Origin::Run { .. } => crate::features::project_run::MADE,
        }
    }

    /// Why Approve does nothing: none of its proposals is left to file.
    pub fn all_made(&self) -> &'static str {
        match self {
            Origin::Retro { .. } => crate::features::retro::ALL_MADE,
            Origin::Run { .. } => crate::features::project_run::ALL_MADE,
        }
    }

    /// Why it can't be filed: its feature or run is gone.
    pub fn gone(&self) -> &'static str {
        match self {
            Origin::Retro { .. } => "That feature is gone",
            Origin::Run { .. } => "That run is gone",
        }
    }

    /// Why it can't be read: its agent hasn't written it.
    pub fn none_yet(&self) -> &'static str {
        match self {
            Origin::Retro { .. } => crate::features::retro::NONE_YET,
            Origin::Run { .. } => "Its agent hasn't written the proposals yet",
        }
    }

    /// What its file says, or what is wrong with it.
    pub fn read(&self, text: &str) -> Result<Vec<Proposal>, String> {
        if self.accepts_none() && text.trim() == proposals::NONE {
            return Ok(Vec::new());
        }
        proposals::parse(text).map_err(|lacks| {
            format!(
                "The {} aren't whole yet: {}",
                self.proposals(),
                lacks.join(", ")
            )
        })
    }

    /// The Approve confirm's question and text, for `n` proposals left and
    /// the team's ready label `ready`.
    pub fn ask(&self, n: usize, ready: &str) -> (String, String) {
        let kind = match self {
            Origin::Run { kind, .. } if n == 0 => {
                let why = match kind {
                    RunKind::Retro => {
                        "Its agent proposes nothing. The umbrella issue says what the run read, \
                         so the next one starts after it."
                    }
                    RunKind::Architecture => {
                        "Its agent proposes nothing. The next review falls due counted from the \
                         umbrella issue."
                    }
                };
                let title = format!("File the {} umbrella issue?", kind.what().to_lowercase());
                return (title, why.to_owned());
            }
            Origin::Run { .. } => {
                ", with an umbrella issue saying what the run read. Make feature makes one of \
                 them a feature here instead."
            }
            Origin::Retro { .. } => ". Make feature makes them one feature here instead.",
        };
        (
            format!("File {} for the team?", proposals::issues(n)),
            format!(
                "Each proposal becomes an issue labelled {ready}, for any teammate to start{kind}"
            ),
        )
    }
}

impl super::Feature {
    /// What became of its retro's proposals: filed, or made one feature.
    pub fn retro_filing(&self) -> Filing {
        Filing {
            filed: self.retro_filed.clone(),
            made_all: self.retro_into.clone(),
            ..Filing::default()
        }
    }

    /// Its retro's origin, for the steps of filing.
    pub fn retro_origin(&self) -> Origin {
        Origin::Retro {
            project: self.project.clone(),
            slug: self.slug.clone(),
            title: self.title.clone(),
        }
    }

    /// Keep `filing` as its retro's: a retro files no umbrella issue and
    /// makes no feature of one proposal alone.
    pub fn keep_retro_filing(&mut self, filing: &Filing) {
        self.retro_filed = filing.filed.clone();
        self.retro_into = filing.made_all.clone();
    }
}

impl Filing {
    /// No more of its proposals can be made features: some filed, or all
    /// gone.
    pub fn locked(&self) -> bool {
        self.made_all.is_some() || self.umbrella.is_some() || !self.filed.is_empty()
    }

    /// Its proposals can't be written again: locked, or one made a feature.
    pub fn kept(&self) -> bool {
        self.locked() || !self.made.is_empty()
    }

    /// Of `found` its proposals, those not made features, with their place
    /// among them all.
    pub fn open(&self, found: Vec<Proposal>) -> Vec<(usize, Proposal)> {
        (found.into_iter().enumerate())
            .filter(|(n, _)| !self.made.contains_key(n))
            .collect()
    }

    /// What Approve does with `open` proposals not made features: done once
    /// all are filed with the umbrella `origin` files, or all made features.
    pub fn approve(&self, origin: &Origin, open: usize) -> Approve {
        let umbrella = self.umbrella.is_some() || origin.umbrella_label().is_none();
        if self.made_all.is_some() || (self.filed.len() >= open && umbrella) {
            Approve::Done
        } else if !self.filed.is_empty() {
            Approve::Resume
        } else {
            Approve::Ask
        }
    }

    /// All the proposals became feature `slug`.
    pub fn made_into(&mut self, slug: &str) {
        self.made_all = Some(slug.to_owned());
    }

    /// Proposal `n` became feature `slug`; `found`: all the proposals, as
    /// read now. Once none is left, all are made: those it can't read stay
    /// open.
    pub fn made_one(&mut self, n: usize, slug: &str, found: Option<Vec<Proposal>>) {
        self.made.insert(n, slug.to_owned());
        if found.is_some_and(|found| self.open(found).is_empty()) {
            let all: Vec<String> = self.made.values().cloned().collect();
            self.made_all = Some(all.join(", "));
        }
    }

    /// Keep what filing came to, after those filed before.
    pub fn went(&mut self, went: &Went) {
        (self.filed).extend(went.filed.iter().map(|f| f.key.clone()));
        if went.umbrella.is_some() {
            self.umbrella = went.umbrella.clone();
        }
    }

    /// What is said once filing came to `failed` (`None`: it all went), all
    /// filed so far kept already: a success, or a warning.
    pub fn said(&self, origin: &Origin, failed: Option<&str>) -> Result<String, String> {
        let all = self.filed.join(", ");
        match failed {
            None => {
                let under =
                    (self.umbrella.as_ref()).map_or(String::new(), |u| format!(" under {u}"));
                Ok(match self.filed.is_empty() {
                    true => format!("Filed the umbrella issue{under}: nothing was proposed"),
                    false => format!("Filed {all}{under} for the team"),
                })
            }
            Some(why) if self.filed.is_empty() => {
                Err(format!("Couldn't file the {}: {why}", origin.proposals()))
            }
            Some(why) => Err(format!(
                "Filed {all}, then couldn't file the rest: {why}. Approve files the rest"
            )),
        }
    }
}

/// How many issues filing `found` files now, those filed before skipped:
/// as the toast says it ("2 issues", "its umbrella issue").
pub fn filing_what(before: &Filing, origin: &Origin, found: &[Proposal]) -> String {
    let open = before.open(found.to_vec()).len();
    match open.saturating_sub(before.filed.len()) {
        0 if origin.umbrella_label().is_some() => "its umbrella issue".to_owned(),
        n => proposals::issues(n),
    }
}

/// Issues `keys` as a header says them: "issue #4", "issues #4, #5".
pub fn issues_named(keys: &[String]) -> String {
    let word = if keys.len() == 1 { "issue" } else { "issues" };
    format!("{word} {}", keys.join(", "))
}

/// Features `slugs`, joined by ", " as `made_all` keeps them, as a header
/// says them: "feature a", "features a, b".
pub fn features_named(slugs: &str) -> String {
    let word = if slugs.contains(", ") {
        "features"
    } else {
        "feature"
    };
    format!("{word} {slugs}")
}

/// File the proposals of `found` not made features and not filed `before`,
/// each an issue labelled `ready` with `origin`'s footer, then its umbrella
/// issue, assigned to me, if it files one and hasn't: `umbrella` gives its
/// title and body from every issue filed (key, title). `file_one` files one
/// issue (title, body, labels, assigned to me). Stops at the first that
/// fails.
pub fn file(
    origin: &Origin,
    before: &Filing,
    found: &[Proposal],
    ready: &str,
    umbrella: impl FnOnce(&[(String, String)]) -> (String, String),
    mut file_one: impl FnMut(&str, &str, &[&str], bool) -> Result<Filed, String>,
) -> Went {
    let open: Vec<Proposal> = before
        .open(found.to_vec())
        .into_iter()
        .map(|(_, p)| p)
        .collect();
    let skip = before.filed.len().min(open.len());
    let footer = origin.footer();
    let mut went = Went::default();
    for p in &open[skip..] {
        match file_one(&p.title, &p.issue_body(&footer), &[ready], false) {
            Ok(one) => went.filed.push(one),
            Err(why) => {
                went.failed = Some(why);
                return went;
            }
        }
    }
    let Some(label) = origin
        .umbrella_label()
        .filter(|_| before.umbrella.is_none())
    else {
        return went;
    };
    let keys = (before.filed.iter().cloned()).chain(went.filed.iter().map(|f| f.key.clone()));
    let titled: Vec<(String, String)> = keys.zip(open.iter().map(|p| p.title.clone())).collect();
    let (title, body) = umbrella(&titled);
    match file_one(&title, &body, &[label], true) {
        Ok(u) => went.umbrella = Some(u.key),
        Err(why) => went.failed = Some(format!("the umbrella issue: {why}")),
    }
    went
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal(title: &str) -> Proposal {
        Proposal {
            title: title.into(),
            body: "### Outcome\n\nx".into(),
        }
    }

    fn run() -> Origin {
        Origin::Run {
            kind: RunKind::Architecture,
            id: 7,
        }
    }

    fn retro() -> Origin {
        Origin::Retro {
            project: "shop".into(),
            slug: "csv".into(),
            title: "CSV export".into(),
        }
    }

    /// A tracker that files the issue titled `A` as `#A` and fails the
    /// titles in `fail`; it notes each title it was asked to file.
    fn tracker<'a>(
        fail: &'a [&'a str],
        asked: &'a mut Vec<String>,
    ) -> impl FnMut(&str, &str, &[&str], bool) -> Result<Filed, String> + 'a {
        move |title, _, _, _| {
            asked.push(title.to_owned());
            if fail.contains(&title) {
                return Err("tracker down".into());
            }
            Ok(Filed {
                key: format!("#{title}"),
                url: String::new(),
                created: String::new(),
            })
        }
    }

    fn umbrella(titled: &[(String, String)]) -> (String, String) {
        let lines: Vec<String> = titled.iter().map(|(k, t)| format!("{k} {t}")).collect();
        ("Umbrella".into(), lines.join("\n"))
    }

    #[test]
    fn a_header_names_one_issue_or_feature_singular() {
        assert_eq!(issues_named(&["#4".into()]), "issue #4");
        assert_eq!(issues_named(&["#4".into(), "#5".into()]), "issues #4, #5");
        assert_eq!(features_named("csv"), "feature csv");
        assert_eq!(features_named("a, b"), "features a, b");
    }

    #[test]
    fn filing_stopped_at_a_proposal_resumes_with_the_rest_only() {
        let found = [proposal("A"), proposal("B"), proposal("C")];
        let (o, mut filing) = (retro(), Filing::default());
        assert_eq!(filing.approve(&o, 3), Approve::Ask);
        let mut asked = Vec::new();
        let went = file(
            &o,
            &filing,
            &found,
            "ready",
            umbrella,
            tracker(&["B"], &mut asked),
        );
        filing.went(&went);
        assert_eq!(filing.filed, ["#A"]);
        assert_eq!(went.failed.as_deref(), Some("tracker down"));
        assert_eq!(
            filing.said(&o, went.failed.as_deref()).unwrap_err(),
            "Filed #A, then couldn't file the rest: tracker down. Approve files the rest"
        );
        // Locked now: no feature from it, its file kept as it is.
        assert!(filing.locked() && filing.kept());
        assert_eq!(filing.approve(&o, 3), Approve::Resume);
        assert_eq!(filing_what(&filing, &o, &found), "2 issues");
        let mut asked = Vec::new();
        let went = file(
            &o,
            &filing,
            &found,
            "ready",
            umbrella,
            tracker(&[], &mut asked),
        );
        assert_eq!(asked, ["B", "C"]);
        filing.went(&went);
        // The toast lists all filed so far, not this time's only.
        assert_eq!(
            filing.said(&o, None).unwrap(),
            "Filed #A, #B, #C for the team"
        );
        assert_eq!(filing.approve(&o, 3), Approve::Done);
    }

    #[test]
    fn an_umbrella_that_failed_is_filed_alone_after() {
        let found = [proposal("A"), proposal("B")];
        let (o, mut filing) = (run(), Filing::default());
        let mut asked = Vec::new();
        let went = file(
            &o,
            &filing,
            &found,
            "ready",
            umbrella,
            tracker(&["Umbrella"], &mut asked),
        );
        assert_eq!(asked, ["A", "B", "Umbrella"]);
        filing.went(&went);
        assert_eq!(filing.filed, ["#A", "#B"]);
        assert_eq!(
            went.failed.as_deref(),
            Some("the umbrella issue: tracker down")
        );
        assert_eq!(filing.approve(&o, 2), Approve::Resume);
        assert_eq!(filing_what(&filing, &o, &found), "its umbrella issue");
        let mut asked = Vec::new();
        let mut bodies = Vec::new();
        let went = file(
            &o,
            &filing,
            &found,
            "ready",
            |titled| {
                bodies.push(titled.to_vec());
                umbrella(titled)
            },
            tracker(&[], &mut asked),
        );
        assert_eq!(asked, ["Umbrella"]);
        // The umbrella still lists the issues filed the first time.
        assert_eq!(
            bodies[0],
            [("#A".into(), "A".into()), ("#B".into(), "B".into())]
        );
        filing.went(&went);
        assert_eq!(filing.umbrella.as_deref(), Some("#Umbrella"));
        assert_eq!(
            filing.said(&o, None).unwrap(),
            "Filed #A, #B under #Umbrella for the team"
        );
        assert_eq!(filing.approve(&o, 2), Approve::Done);
    }

    #[test]
    fn a_run_that_proposes_nothing_files_its_umbrella_only() {
        let (o, mut filing) = (run(), Filing::default());
        assert_eq!(o.read(proposals::NONE), Ok(Vec::new()));
        assert!(retro().read(proposals::NONE).is_err());
        assert_eq!(filing.approve(&o, 0), Approve::Ask);
        assert_eq!(
            o.ask(0, "ready").0,
            "File the architecture review umbrella issue?"
        );
        assert_eq!(filing_what(&filing, &o, &[]), "its umbrella issue");
        let mut asked = Vec::new();
        let went = file(
            &o,
            &filing,
            &[],
            "ready",
            umbrella,
            tracker(&[], &mut asked),
        );
        assert_eq!(asked, ["Umbrella"]);
        filing.went(&went);
        assert_eq!(
            filing.said(&o, None).unwrap(),
            "Filed the umbrella issue under #Umbrella: nothing was proposed"
        );
        assert_eq!(filing.approve(&o, 0), Approve::Done);
    }

    #[test]
    fn a_run_proposal_made_a_feature_leaves_the_rest_to_file_or_make() {
        let found = vec![proposal("A"), proposal("B"), proposal("C")];
        let (o, mut filing) = (run(), Filing::default());
        filing.made_one(1, "merge-readers", Some(found.clone()));
        let left: Vec<usize> = filing.open(found.clone()).iter().map(|(n, _)| *n).collect();
        assert_eq!(left, [0, 2]);
        // The rest can still be made features or filed, not written again.
        assert!(!filing.locked() && filing.kept());
        assert_eq!(filing.approve(&o, 2), Approve::Ask);
        let mut asked = Vec::new();
        let went = file(
            &o,
            &filing,
            &found,
            "ready",
            umbrella,
            tracker(&[], &mut asked),
        );
        assert_eq!(asked, ["A", "C", "Umbrella"]);
        filing.went(&went);
        assert_eq!(filing.approve(&o, 2), Approve::Done);
        // Made one by one, the last leaves none: all made.
        let mut made = Filing::default();
        made.made_one(0, "a", Some(found.clone()));
        made.made_one(2, "c", None);
        assert_eq!(made.made_all, None);
        made.made_one(1, "b", Some(found.clone()));
        assert_eq!(made.made_all.as_deref(), Some("a, b, c"));
        assert_eq!(made.approve(&o, 0), Approve::Done);
    }

    #[test]
    fn a_retro_made_a_feature_locks_everything() {
        let o = retro();
        let mut filing = Filing::default();
        assert!(!filing.kept());
        filing.made_into("retro-csv");
        assert!(filing.locked() && filing.kept());
        assert_eq!(filing.approve(&o, 2), Approve::Done);
        assert_eq!(
            o.footer(),
            "From the retro of feature \u{201c}CSV export\u{201d} (gerdr)."
        );
        assert_eq!(run().footer(), "From gerdr's architecture review (run 7).");
    }
}

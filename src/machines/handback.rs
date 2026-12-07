//! Handing a feature back to the machine it was taken over from.
//!
//! A feature moves to a machine when something is pressed on it there
//! (`machines::lease`). The way back is the same take, started by the machine it
//! came from: the flow daemon writing it now asks that one's, over the
//! machines' link (`lease::LeaseAsk::HandBack`), and that one takes it, as if
//! pressed, with nothing more to do once it has it. Its sandbox, still running
//! there, is its own again (`lease::KEPT`).
//!
//! Nothing is left behind for later: with the flow daemon there out of reach,
//! the hand back is refused at once.

use crate::{
    Gerdr,
    feature::{Status, lease},
    features::{Busy, Done, Job},
    flow::{Reply, engine::Engine},
    machines::{
        flow_link::Peer,
        lease::{own_id_made, this_machines_name},
    },
};

/// What a thread needs to ask the machine a feature came from to take it back.
struct HandBackJob {
    peer: Peer,
    project: String,
    slug: String,
    /// The machine asked, by name.
    name: String,
    request: lease::HandBack,
}

impl HandBackJob {
    /// Ask, and wait to see that the flow daemon there took it up. `Err`: why not.
    fn go(&self) -> Result<(), String> {
        let ask = crate::flow::Request::Lease {
            project: self.project.clone(),
            slug: self.slug.clone(),
            ask: lease::LeaseAsk::HandBack(self.request.clone()),
        };
        match self.peer.ask(&ask, lease::ASK_FOR) {
            Ok(Reply::Leased { refused: None }) => Ok(()),
            Ok(Reply::Leased { refused: Some(why) }) => Err(why),
            Ok(other) => Err(format!("gerdr on {} answered {other:?}", self.name)),
            Err(why) => Err(format!(
                "gerdr on {} can't be reached ({why}): the feature stays here",
                self.name
            )),
        }
    }
}

/// Why a hand back from machine `asking` (`request`) of a feature written by
/// `writer` at `epoch`, as machine `here` has it, isn't one to take: another
/// machine, it moved since, or `here` hasn't had its copy since it moved.
fn stale(
    request: &lease::HandBack,
    writer: Option<&str>,
    epoch: u64,
    here: &str,
) -> Option<String> {
    if writer != Some(request.machine.as_str()) {
        return Some(format!("It isn't written on {} any more", request.name));
    }
    match epoch.cmp(&request.epoch) {
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Less => Some(format!(
            "{here} has had no news of it from {name}: connect {name} on {here}, then hand it back again",
            name = request.name
        )),
        std::cmp::Ordering::Greater => {
            Some("It changed just before: hand it back again".to_owned())
        }
    }
}

impl Gerdr {
    /// Hand feature `slug` back to the machine it was taken over from: the
    /// flow daemon asks the one there to take it.
    pub(crate) fn hand_back(&mut self, project: &str, slug: &str) {
        self.flow_act::<()>(project, slug, crate::flow::Act::HandBack);
    }
}

impl Engine {
    /// Hand feature `slug` back to the machine it was taken over from, off the
    /// thread: the flow daemon there takes it.
    pub(crate) fn hand_back(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug).cloned() else {
            return;
        };
        let title = feature.title.clone();
        let Some(id) = feature
            .came_from
            .clone()
            .filter(|_| feature.writer.is_none())
        else {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} wasn't taken over from another machine"
            ));
        };
        let name = self.machines.machine_name(&id);
        if feature.status != Status::Open {
            return self.show_warning(format!("\u{201c}{title}\u{201d} is over: it stays here"));
        }
        if self.jobs.busy_with(project, slug, Job::HandBack).is_some() {
            return self.show_warning(format!(
                "\u{201c}{title}\u{201d} is being handed back to {name}"
            ));
        }
        if let Some(why) = self.keeps_feature(&feature) {
            return self.show_warning(why);
        }
        let Some(work) = self.machines.work_of(&id) else {
            return self.show_warning(format!(
                "Connect {name} here to hand \u{201c}{title}\u{201d} back"
            ));
        };
        let Some(me) = own_id_made() else {
            return self.show_error("gerdr couldn't save this machine's id".to_owned());
        };
        let job = HandBackJob {
            peer: work.peer.clone(),
            project: project.to_owned(),
            slug: slug.to_owned(),
            name: name.clone(),
            request: lease::HandBack {
                machine: me,
                name: this_machines_name(),
                epoch: feature.epoch,
            },
        };
        let busy = Busy {
            project: project.to_owned(),
            slug: slug.to_owned(),
            job: Job::HandBack,
            repo: None,
            what: format!("Handing \u{201c}{title}\u{201d} back to {name}"),
        };
        self.show_notice(format!(
            "Handing \u{201c}{title}\u{201d} back to {name}\u{2026}"
        ));
        let (project, slug) = (project.to_owned(), slug.to_owned());
        self.feature_work(Some(busy), move |_| Done::HandBack {
            result: job.go(),
            project,
            slug,
        });
    }

    /// A hand back of feature `slug` ended: taken up there, it moves there in a
    /// moment, as any take does; refused, the user hears why.
    pub(crate) fn handed_back(&mut self, project: &str, slug: &str, result: Result<(), String>) {
        self.jobs.unbusy(project, slug, Job::HandBack);
        if let Err(why) = result {
            tracing::warn!("{project}/{slug}: handing it back: {why}");
            self.show_warning(why);
        }
    }

    /// The machine writing feature `slug` hands it back (`request`): take it,
    /// or say why not.
    pub(crate) fn answer_hand_back(
        &mut self,
        project: &str,
        slug: &str,
        request: &lease::HandBack,
    ) -> Option<String> {
        if let Some(why) = self.hand_back_refusal(project, slug, request) {
            return Some(why);
        }
        let key = (project.to_owned(), slug.to_owned());
        if self.jobs.taking.contains_key(&key) {
            return None;
        }
        if let Some(title) = self.feature(project, slug).map(|f| f.title.clone()) {
            self.show_notice(format!(
                "{} hands \u{201c}{title}\u{201d} back",
                request.name
            ));
        }
        self.jobs.taking_back.insert(key.clone());
        let started = self.start_take(project, slug, false);
        // Still there: it didn't start.
        self.jobs.taking_back.remove(&key);
        started.err()
    }

    /// Why feature `slug` isn't taken back as `request` asks; none: it is.
    fn hand_back_refusal(
        &self,
        project: &str,
        slug: &str,
        request: &lease::HandBack,
    ) -> Option<String> {
        let here = this_machines_name();
        let Some(feature) = self.feature(project, slug) else {
            return Some(format!("{here} doesn't show it"));
        };
        if feature.status != Status::Open {
            return Some(format!("It is over on {here}"));
        }
        if let Some(why) = stale(request, feature.writer.as_deref(), feature.epoch, &here) {
            return Some(why);
        }
        if self.machines.work_of(&request.machine).is_none() {
            return Some(format!(
                "{here} isn't connected to {}: connect it there first",
                request.name
            ));
        }
        if (self.jobs.taking).contains_key(&(project.to_owned(), slug.to_owned())) {
            return None;
        }
        let Some(me) = own_id_made() else {
            return Some(format!("gerdr on {here} couldn't save its machine's id"));
        };
        self.take_blocker(feature, &me).map(|blocker| blocker.why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(epoch: u64) -> lease::HandBack {
        lease::HandBack {
            machine: "lap".into(),
            name: "Laptop".into(),
            epoch,
        }
    }

    #[test]
    fn only_a_hand_back_from_the_writer_of_the_record_as_it_is_is_taken() {
        assert_eq!(stale(&request(3), Some("lap"), 3, "Desk"), None);
        assert_eq!(
            stale(&request(3), Some("other"), 3, "Desk").as_deref(),
            Some("It isn't written on Laptop any more")
        );
        assert!(stale(&request(3), None, 3, "Desk").is_some());
        assert_eq!(
            stale(&request(2), Some("lap"), 3, "Desk").as_deref(),
            Some("It changed just before: hand it back again")
        );
        // Shown as it left, with no copy from the laptop since.
        assert_eq!(
            stale(&request(1), Some("lap"), 0, "Desk").as_deref(),
            Some(
                "Desk has had no news of it from Laptop: connect Laptop on Desk, then hand it back again"
            )
        );
    }
}

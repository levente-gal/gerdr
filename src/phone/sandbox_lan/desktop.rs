//! What a gerdr with a window adds to `sandbox_lan`.

use super::*;
use crate::{Gerdr, feature::Status};

impl Gerdr {
    /// The sandbox of feature `slug` is open on the network: how it stands.
    pub(crate) fn sandbox_lan(&self, project: &str, slug: &str) -> Option<LanSeen> {
        self.desktop.lan_seen(project, slug)
    }

    /// Open feature `slug`'s sandbox to the network, asking first, as anything
    /// there can then reach it; close it again at once if it is open.
    pub(crate) fn ask_sandbox_lan(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        if self.desktop.sandbox_lan.remove(&key).is_some() {
            return self.show_success("The sandbox is closed to the network".into());
        }
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let Some(run) = feature.sandbox.as_ref().filter(|run| run.alive()) else {
            return self.show_warning("The sandbox isn't running".into());
        };
        if run.on_another_machine() || feature.writer.is_some() {
            return self.show_warning(
                "Only a sandbox on this machine opens to the network from here".into(),
            );
        }
        let Some(ip) = lan_ip() else {
            return self.show_error(NO_ADDRESS.into());
        };
        let ports: Vec<String> = run.listening_wide().iter().map(u16::to_string).collect();
        let what = match ports.is_empty() {
            true => "what it listens on".to_owned(),
            false => format!("ports {}", ports.join(", ")),
        };
        let mut body = format!(
            "Phones and anything else on your network can then reach its app at {ip}, {what}, and its copy of the data. It closes when the sandbox stops, or on Ctrl+Shift+N."
        );
        if let Some(local) = local_only(run) {
            body.push_str(&format!(" {local}."));
        }
        self.ask(
            "Open the sandbox to your network?".into(),
            body,
            "Open",
            crate::ui::confirm::Then::OpenSandboxLan(project.to_owned(), slug.to_owned()),
        );
    }

    /// Open feature `slug`'s sandbox to the network, as asked.
    pub(crate) fn open_sandbox_lan(&mut self, project: &str, slug: &str) {
        let Some(feature) = self.feature(project, slug) else {
            return;
        };
        let title = feature.title.clone();
        let Some(holder) = (feature.sandbox.as_ref())
            .filter(|run| run.alive() && !run.on_another_machine())
            .and_then(|run| run.holder.as_ref().map(|h| h.pid))
        else {
            return self.show_warning("The sandbox isn't running".into());
        };
        let Some(ip) = lan_ip() else {
            return self.show_error(NO_ADDRESS.into());
        };
        let key = (project.to_owned(), slug.to_owned());
        let open = LanOpen {
            title,
            holder,
            ip,
            relays: BTreeMap::new(),
            taken: BTreeMap::new(),
            missing: Missing::default(),
            said_missing: false,
        };
        self.desktop.sandbox_lan.insert(key, open);
        self.follow_sandbox_lan(project, slug);
        if let Some(seen) = self.desktop.lan_seen(project, slug)
            && !seen.open.is_empty()
        {
            let ports: Vec<String> = seen.open.iter().map(u16::to_string).collect();
            self.show_success(format!(
                "The sandbox is open to your network at {}: {}",
                seen.ip,
                ports.join(", ")
            ));
        } else if let Some(local) = (self.feature(project, slug))
            .and_then(|f| f.sandbox.as_ref())
            .and_then(local_only)
        {
            self.show_warning(local);
        }
    }

    /// Keep what is open on the network in line with what each sandbox
    /// listens on, and close it for a sandbox gone or started again.
    pub(crate) fn sandbox_lan_tick(&mut self) {
        if self.desktop.sandbox_lan.is_empty() {
            return;
        }
        let keys: Vec<(String, String)> = self.desktop.sandbox_lan.keys().cloned().collect();
        for (project, slug) in keys {
            self.follow_sandbox_lan(&project, &slug);
        }
    }

    fn follow_sandbox_lan(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        let run = (self.feature(project, slug))
            .filter(|f| f.status == Status::Open)
            .and_then(|f| f.sandbox.clone())
            .filter(|run| run.alive() && !run.on_another_machine());
        let holder = run
            .as_ref()
            .and_then(|run| run.holder.as_ref().map(|h| h.pid));
        let same =
            (self.desktop.sandbox_lan.get(&key)).is_some_and(|open| Some(open.holder) == holder);
        let (Some(run), true) = (run, same) else {
            // Its namespace went: what reached it goes, said once.
            if self.desktop.sandbox_lan.remove(&key).is_some() {
                self.show_notice("The sandbox closed to the network as it stopped".into());
            }
            return;
        };
        let ports = run.listening_wide();
        let Some(open) = self.desktop.sandbox_lan.get_mut(&key) else {
            return;
        };
        let newly = open.follow(&ports);
        let missing =
            open.missing.0.load(std::sync::atomic::Ordering::Relaxed) && !open.said_missing;
        open.said_missing |= missing;
        for (_, text) in newly {
            crate::problems::report(gerdr_sandbox::PROBLEMS, text.clone());
            self.show_warning(text);
        }
        if missing {
            let text =
                "A phone can't reach the sandbox: this machine needs bash and nsenter for that"
                    .to_owned();
            tracing::warn!("{text}");
            self.show_error(text);
        }
    }
}

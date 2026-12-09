//! The flow view (ADR 0016): what a client holds of the flow, and what the
//! flow daemon's engine keeps current for it.

use crate::features::{Features, Mirror};

/// The records, the mirror and the flow settings, as the flow daemon has
/// them. A client reads it and changes the flow only by commands.
#[derive(Default)]
pub struct View {
    /// The features, by project.
    pub features: Features,
    /// What the flow daemon's flow has under way, as it last said: the
    /// daemon's own engine keeps it empty until it keeps it current.
    pub mirror: Mirror,
    /// The agent CLIs installed, as the launcher found them.
    pub cli_agents: Vec<crate::agents::cli::CliAgent>,
    /// The skills feature stages name, from the config file's `[skills]`.
    pub skills: crate::feature::skills::Settings,
    /// Which agent fix rounds suggest, from the config file's `[fixes]`.
    pub fixes: crate::config::FixesSettings,
    /// Linear, if set up: issues are taken and given back there.
    pub linear: Option<crate::config::Linear>,
}

impl View {
    /// Take the flow settings from the settings file as it is now: the rest
    /// of it is the caller's.
    pub(crate) fn take_settings(&mut self) -> crate::config::Settings {
        let mut settings = crate::config::load();
        self.cli_agents = crate::agents::cli::installed(&settings.agents);
        self.skills = std::mem::take(&mut settings.skills);
        self.fixes = std::mem::take(&mut settings.fixes);
        self.linear = settings.linear.take();
        settings
    }
}

//! What a gerdr with a window adds to `lease`.

use super::*;
use crate::{
    Gerdr,
    chrome::Dot,
    features::PanelOutcome,
    ui::{confirm::Then, menu::MenuAction, tasks::Task},
};

impl Gerdr {
    /// The user pressed `press` on a feature another machine writes, or asked
    /// for it as such: the flow daemon starts moving it here, and the press
    /// goes on once it is (`take_ended_here`).
    pub(crate) fn take_feature(&mut self, project: &str, slug: &str, press: Option<PanelOutcome>) {
        self.take_or_ask(project, slug, press, false);
    }

    /// The user said to take it over all the same.
    pub(crate) fn take_feature_anyway(&mut self, project: &str, slug: &str) {
        let key = (project.to_owned(), slug.to_owned());
        let press = self.desktop.take_asked.remove(&key).flatten();
        self.take_or_ask(project, slug, press, true);
    }

    fn take_or_ask(
        &mut self,
        project: &str,
        slug: &str,
        press: Option<PanelOutcome>,
        forced: bool,
    ) {
        let key = (project.to_owned(), slug.to_owned());
        let answer: Option<TakeAnswer> =
            self.flow_act(project, slug, crate::flow::Act::Take { forced });
        match answer {
            Some(TakeAnswer::Started) => {
                self.desktop.take_presses.insert(key, press);
            }
            Some(TakeAnswer::Not(why)) => self.show_warning(why),
            Some(TakeAnswer::Ask { title, body }) => {
                self.desktop.take_asked.insert(key, press);
                self.ask(
                    title,
                    body,
                    "Take over",
                    Then::TakeOver(project.to_owned(), slug.to_owned()),
                );
            }
            // Refused: the flow daemon said why.
            None => {}
        }
        self.sync_feature_page();
    }

    /// Taking feature `slug` over ended (`Effect::TakeEnded`): the press of
    /// this desktop waiting on it goes on, or the user is asked.
    pub(crate) fn take_ended_here(&mut self, project: &str, slug: &str, end: TakeOutcome) {
        let key = (project.to_owned(), slug.to_owned());
        // Another desktop's, or none's (a hand back): nothing waits here.
        let Some(press) = self.desktop.take_presses.remove(&key) else {
            return self.sync_feature_page();
        };
        match end {
            TakeOutcome::Over => self.sync_feature_page(),
            TakeOutcome::Ask { title, body } => {
                self.desktop.take_asked.insert(key, press);
                self.ask(
                    title,
                    body,
                    "Take over",
                    Then::TakeOver(project.to_owned(), slug.to_owned()),
                );
            }
            TakeOutcome::Taken { same } => {
                self.sync_feature_panel();
                self.sync_feature_page();
                self.find_repo_sources();
                let Some(press) = press else {
                    return;
                };
                if !same {
                    let title = (self.feature(project, slug))
                        .map_or_else(|| slug.to_owned(), |f| f.title.clone());
                    let name = (self.feature(project, slug))
                        .and_then(|f| f.came_from.clone())
                        .map_or_else(String::new, |id| self.machines.machine_name(&id));
                    return self.show_warning(format!(
                        "\u{201c}{title}\u{201d} changed on {name} just before: look, then press again"
                    ));
                }
                let on_it = (self.ui.overlays.feature_tab.panel.as_ref())
                    .is_some_and(|p| p.project == project && p.slug == slug);
                if on_it {
                    self.apply_feature_panel(press);
                }
            }
        }
    }

    /// Stop taking this feature over (the tasks panel).
    pub(crate) fn stop_take(&mut self, project: &str, slug: &str) {
        self.flow_act::<()>(project, slug, crate::flow::Act::StopTake);
    }

    /// The features the flow daemon takes over: by project and slug, where
    /// from and what it does now.
    fn takes(&self) -> &[((String, String), String, String)] {
        &self.view.mirror.taking
    }

    /// Features being taken over, for the tasks panel.
    pub fn take_tasks(&self) -> Vec<Task> {
        (self.takes().iter())
            .map(|((project, slug), from, step)| {
                let name = self.machines.machine_name(from);
                let title = (self.feature(project, slug)).map_or(slug.as_str(), |f| &f.title);
                Task {
                    title: format!("Taking over \u{201c}{title}\u{201d} from {name}"),
                    chip: "taking over".to_owned(),
                    detail: step.clone(),
                    dot: Dot::Working,
                    actions: vec![(
                        "Stop",
                        MenuAction::StopTakeOver(project.clone(), slug.clone()),
                    )],
                }
            })
            .collect()
    }
}

//! The stage flow of `features::stages::shot_viewer`: its `Engine` half,
//! the flow daemon's (ADR 0034).

use crate::features::stages::shot_viewer::*;

impl crate::flow::engine::Engine {
    /// Delete screenshot `name` of criterion `id` of feature `slug`: off its
    /// failure, then its file. Whether it was on it; why not is said.
    pub(in crate::flow) fn delete_shot(
        &mut self,
        project: &str,
        slug: &str,
        id: &str,
        name: &str,
    ) -> bool {
        let dropped = (self.feature_mut(project, slug))
            .is_some_and(|f| crate::feature::manual::drop_shot(&mut f.manual, id, name));
        if !dropped {
            self.show_warning(format!("{id} no longer has {name}"));
            return false;
        }
        self.save_feature(project, slug);
        let path = shot_path(project, slug, name);
        match std::fs::remove_file(&path) {
            // A file already gone is as good as deleted.
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!("deleting screenshot {}: {err}", path.display());
                self.show_error(format!(
                    "{name} is off {id}, but gerdr couldn't delete its file: {err}"
                ));
            }
            _ => self.show_success(format!("Screenshot {name} deleted")),
        }
        true
    }
}

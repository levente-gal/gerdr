//! What a gerdr with a window adds to `profile_import`.

use super::*;
use crate::{Gerdr, home_dir, sys::paths::tilde, ui::toast::Level};
use calloop::channel;
use std::sync::atomic::Ordering;

impl Gerdr {
    /// Take in what imports of profiles (see `import_profile`) end with.
    pub fn watch_profile_imports(&mut self) {
        let (tx, rx) = channel::channel::<Imported>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg((source, done)) = event {
                state.profile_imported(&source, done);
            }
        });
        match inserted {
            Ok(_) => self.launcher.profile_imports = Some(tx),
            Err(err) => tracing::warn!("profile imports: {err}"),
        }
    }

    /// Bring `source` into gerdr's shared profile of its app: while the
    /// app runs, after asking to close it and start it again.
    pub fn import_profile(&mut self, source: Source) {
        if closable(&source) {
            return self.ask_import_closing(source);
        }
        self.start_import(source, false);
    }

    /// Import `source` off the event loop (a profile can be large):
    /// `closing` its app first if it runs (see `import_closing`).
    pub fn start_import(&mut self, source: Source, closing: bool) {
        let (Some(tx), Some(home)) = (self.launcher.profile_imports.clone(), home_dir()) else {
            return;
        };
        if IMPORTING.swap(true, Ordering::AcqRel) {
            return self.toast("A profile is being imported already".into(), Level::Warning);
        }
        self.toast(format!("Importing {}'s profile…", source.name), Level::Info);
        set_importing(Some((source.name, closing)));
        let spawned = std::thread::Builder::new()
            .name("import profile".into())
            .spawn(move || {
                let done = if closing {
                    import_closing(&home, &source)
                } else {
                    import(&home, &source)
                };
                set_importing(None);
                IMPORTING.store(false, Ordering::Release);
                let _ = tx.send((source, done));
            });
        if let Err(err) = spawned {
            set_importing(None);
            IMPORTING.store(false, Ordering::Release);
            self.toast(format!("Couldn't import: {err}"), Level::Error);
        }
    }

    /// Tell how the import of `source` went.
    fn profile_imported(&mut self, source: &Source, done: Result<Option<PathBuf>, String>) {
        let name = source.name;
        let aside = match done {
            Ok(aside) => aside,
            Err(why) => return self.toast(why, Level::Error),
        };
        let mut text = match source.kind {
            Kind::Chromium | Kind::Firefox => format!(
                "Imported {name}'s profile: projects without a {name} profile of their own start from it"
            ),
            Kind::VsCode | Kind::Zed => format!("Imported {name}'s profile into gerdr's {name}"),
        };
        if let Some(aside) = aside {
            let aside = tilde(&aside, home_dir().as_deref());
            text.push_str(&format!(". The old one is in {aside}"));
        }
        self.toast(text, Level::Success);
    }
}

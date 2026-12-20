//! gerdr's live hooks added for a web client, with no window to add them
//! (ADR 0018): the web asks the user once, the flow daemon adds them, and
//! what it changed is kept on disk so Undo stays.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::install::{Changed, dry};

/// What a web client asks of the live hooks (`Request::LiveHooks`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Where they are missing, and what the daemon added: changes nothing.
    Look,
    /// Add them, keeping what each file held before.
    Add,
    /// Put back the files the daemon changed, and add no more.
    Undo,
    /// Add none, now or later: `[ui] agent_hooks = false`.
    Decline,
}

/// A file the daemon changed: what it held before and after.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    path: PathBuf,
    before: Option<String>,
    after: String,
    /// Whether gerdr took its hooks out of it, not put them in.
    #[serde(default)]
    took_out: bool,
}

/// Answer `ask`: a look (`look`), or why it couldn't be done.
pub fn answer(ask: Ask) -> Result<Value, String> {
    let home = crate::home_dir().ok_or("No home folder")?;
    let kept = crate::projects::data_dir().join("live-hooks.json");
    let wanted = crate::config::load().ui.agent_hooks;
    match ask {
        Ask::Look => {}
        Ask::Add => add(&home, &kept, &all_install)?,
        // Even when a file stays: no more added, nor asked for.
        Ask::Undo => {
            let undone = undo(&kept);
            decline()?;
            undone?;
        }
        Ask::Decline => decline()?,
    }
    let wanted = wanted && !matches!(ask, Ask::Undo | Ask::Decline);
    Ok(look(&home, &kept, wanted, &all_install))
}

/// Every agent's hooks added under `home`.
fn all_install(home: &Path) -> Vec<Result<Option<Changed>, String>> {
    (super::ALL.iter())
        .flat_map(|agent| agent.install_live(home))
        .collect()
}

type Install<'a> = &'a dyn Fn(&Path) -> Vec<Result<Option<Changed>, String>>;

/// `{ask, missing, leaving, added, took_out}`: whether to ask (they are
/// `wanted` and a file would change), the files they'd go in, the files
/// gerdr's old ones would come out of, and the files the daemon changed,
/// by which it did.
fn look(home: &Path, kept: &Path, wanted: bool, install: Install) -> Value {
    let shown = |path: &Path| crate::sys::paths::tilde(path, Some(home));
    let (leaving, missing): (Vec<Changed>, Vec<Changed>) = (dry(|| install(home)).into_iter())
        .filter_map(|r| r.ok().flatten())
        .partition(|c| c.took_out);
    let (took_out, added): (Vec<Kept>, Vec<Kept>) =
        read(kept).into_iter().partition(|k| k.took_out);
    let changed = |cs: &[Changed]| cs.iter().map(|c| shown(&c.path)).collect::<Vec<_>>();
    let kept = |ks: &[Kept]| ks.iter().map(|k| shown(&k.path)).collect::<Vec<_>>();
    json!({
        "ask": wanted && !(missing.is_empty() && leaving.is_empty()),
        "missing": changed(&missing),
        "leaving": changed(&leaving),
        "added": kept(&added),
        "took_out": kept(&took_out),
    })
}

/// Add the hooks, keeping each changed file's first `before`.
fn add(home: &Path, kept: &Path, install: Install) -> Result<(), String> {
    let mut all = read(kept);
    let mut failed = Vec::new();
    for result in install(home) {
        match result {
            Ok(Some(changed)) => {
                let after = std::fs::read_to_string(&changed.path).unwrap_or_default();
                match all.iter_mut().find(|k| k.path == changed.path) {
                    Some(k) => k.after = after,
                    None => all.push(Kept {
                        path: changed.path,
                        before: changed.before,
                        after,
                        took_out: changed.took_out,
                    }),
                }
            }
            Ok(None) => {}
            Err(err) => failed.push(err),
        }
    }
    write(kept, &all)?;
    match failed.first() {
        Some(err) => Err(format!("Couldn't add gerdr's hooks: {err}")),
        None => Ok(()),
    }
}

/// Put back what the kept files held, unless one changed since: that one
/// stays as it is, named in the error, and kept for another try.
fn undo(kept: &Path) -> Result<(), String> {
    let mut left = Vec::new();
    let mut failed = Vec::new();
    for k in read(kept) {
        let now = std::fs::read_to_string(&k.path).ok();
        let put_back = if now.as_deref() != Some(k.after.as_str()) {
            Err(format!(
                "{} changed since gerdr {} its hooks",
                k.path.display(),
                if k.took_out { "took out" } else { "added" }
            ))
        } else {
            super::common::install::undo(&Changed {
                path: k.path.clone(),
                before: k.before.clone(),
                took_out: k.took_out,
            })
        };
        if let Err(err) = put_back {
            failed.push(err);
            left.push(k);
        }
    }
    write(kept, &left)?;
    match failed.first() {
        Some(err) => Err(format!("Couldn't put back what gerdr changed: {err}")),
        None => Ok(()),
    }
}

fn decline() -> Result<(), String> {
    crate::config::write_bool("ui", "agent_hooks", false)
        .map_err(|err| format!("Couldn't save that gerdr adds no hooks: {err}"))
}

fn read(kept: &Path) -> Vec<Kept> {
    (std::fs::read(kept).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write(kept: &Path, all: &[Kept]) -> Result<(), String> {
    if all.is_empty() {
        return match std::fs::remove_file(kept) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.to_string()),
            _ => Ok(()),
        };
    }
    if let Some(dir) = kept.parent() {
        std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    }
    let text = serde_json::to_vec_pretty(all).map_err(|err| err.to_string())?;
    crate::projects::write_atomic(kept, &text).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::integrations::common::install::install;
    use crate::chat::live::tests::TempDir;

    fn fake(home: &Path) -> Vec<Result<Option<Changed>, String>> {
        vec![install(&home.join(".agent/settings.json"), |_| {
            Ok("{\"hooks\": 1}".into())
        })]
    }

    /// One file gerdr's hooks go in, one its old ones come out of.
    fn both(home: &Path) -> Vec<Result<Option<Changed>, String>> {
        let out = install(&home.join(".old/hooks.json"), |_| Ok("{}".into()));
        vec![
            install(&home.join(".agent/settings.json"), |_| Ok("{\"hooks\": 1}".into())),
            out.map(|c| c.map(|c| Changed { took_out: true, ..c })),
        ]
    }

    #[test]
    fn took_out_is_told_apart_from_added() {
        let dir = TempDir::new();
        let (home, kept) = (dir.path().join("home"), dir.path().join("data/live-hooks.json"));
        for (file, text) in [(".agent/settings.json", "{}"), (".old/hooks.json", "{\"old\": 1}")] {
            std::fs::create_dir_all(home.join(file).parent().unwrap()).unwrap();
            std::fs::write(home.join(file), text).unwrap();
        }
        let before = look(&home, &kept, true, &both);
        assert_eq!(before["missing"].as_array().unwrap().len(), 1);
        assert!(before["leaving"][0].as_str().unwrap().ends_with(".old/hooks.json"));

        add(&home, &kept, &both).unwrap();
        let after = look(&home, &kept, true, &both);
        assert_eq!(after["ask"], false);
        assert!(after["added"][0].as_str().unwrap().ends_with(".agent/settings.json"));
        assert!(after["took_out"][0].as_str().unwrap().ends_with(".old/hooks.json"));

        undo(&kept).unwrap();
        assert_eq!(std::fs::read_to_string(home.join(".old/hooks.json")).unwrap(), "{\"old\": 1}");
    }

    #[test]
    fn added_once_then_undone_unless_changed_since() {
        let dir = TempDir::new();
        let (home, kept) = (
            dir.path().join("home"),
            dir.path().join("data/live-hooks.json"),
        );
        let file = home.join(".agent/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{}").unwrap();

        let before = look(&home, &kept, true, &fake);
        assert_eq!(before["ask"], true);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "{}",
            "a look writes nothing"
        );
        assert_eq!(look(&home, &kept, false, &fake)["ask"], false, "declined");

        add(&home, &kept, &fake).unwrap();
        let after = look(&home, &kept, true, &fake);
        assert_eq!(after["ask"], false);
        assert_eq!(after["added"].as_array().unwrap().len(), 1);

        std::fs::write(&file, "{\"hooks\": 1, \"mine\": 2}").unwrap();
        assert!(undo(&kept).unwrap_err().contains("changed since"));
        assert!(kept.exists(), "kept for another try");

        std::fs::write(&file, "{\"hooks\": 1}").unwrap();
        undo(&kept).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
        assert!(!kept.exists());
    }
}

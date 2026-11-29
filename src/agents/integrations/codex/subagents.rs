//! Codex's subagents (`spawn_agent`): each a thread with a rollout of its
//! own, `rollout-<time>-<thread>.jsonl`, read under the call that started it.

use std::path::{Path, PathBuf};

use super::find::{codex_days, rollouts};
use crate::{
    chat::{Source, parse::Reader},
    agents::integrations::common::files::SubFiles,
};

/// What Codex's subagents wrote since the last read: the threads the
/// chat's `SubAgentActivity` events named, each in its own rollout.
pub(super) fn read(
    chat: &Source,
    reader: &mut Reader,
    files: &mut SubFiles,
    chunk: u64,
) -> std::io::Result<()> {
    for child in reader.subagents() {
        let Some(path) = rollout(&chat.path, files, &child) else {
            continue;
        };
        if let Err(err) = files.read(reader, &path, &child, "", chunk) {
            // One subagent unread leaves the chat as it is.
            tracing::warn!("agent chat: can't read {}: {err}", path.display());
        }
    }
    Ok(())
}

/// Thread `child`'s rollout, in the date folders of when it began (its
/// id is a UUIDv7: its first 48 bits are that time in ms), beside chat
/// `chat`'s; noted in `files` once found.
fn rollout(chat: &Path, files: &mut SubFiles, child: &str) -> Option<PathBuf> {
    if let Some((path, _)) = files.noted.iter().find(|(_, id)| *id == child) {
        return Some(path.clone());
    }
    let ms = u64::from_str_radix(child.replace('-', "").get(..12)?, 16).ok()?;
    // `<home>/sessions/<y>/<m>/<d>/<rollout>`.
    let sessions = chat.ancestors().nth(4)?;
    let end = format!("-{child}.jsonl");
    let path = (codex_days(ms / 1000).iter())
        .flat_map(|day| rollouts(&sessions.join(day)))
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(&end))
        })?;
    files.noted.insert(path.clone(), child.to_owned());
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_rollout_is_found_by_the_time_in_its_id() {
        let home = std::env::temp_dir().join(format!("codex-subs-{}", std::process::id()));
        let day = home.join("sessions/2026/11/27");
        std::fs::create_dir_all(&day).unwrap();
        let child = "01a21e70-4063-7df3-91b5-d4b67abe2ac3";
        let chat =
            day.join("rollout-2026-11-27T21-16-37-01a21e70-27ee-7513-8776-6a111dc44f8a.jsonl");
        let own = day.join(format!("rollout-2026-11-27T21-16-42-{child}.jsonl"));
        std::fs::write(&own, "").unwrap();
        let mut files = SubFiles::default();
        assert_eq!(rollout(&chat, &mut files, child), Some(own.clone()));
        assert_eq!(files.noted.get(&own).map(String::as_str), Some(child));
        assert_eq!(
            rollout(&chat, &mut files, "01a21e70-0000-7000-8000-000000000000"),
            None
        );
        _ = std::fs::remove_dir_all(&home);
    }
}

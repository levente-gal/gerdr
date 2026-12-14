//! Codex asks once whether to trust a repository it hasn't seen, and keeps
//! the answer in `config.toml` under `[projects."<root>"]`. A stage agent
//! gerdr starts in a feature's folder would wait on that question.

use std::path::{Path, PathBuf};

use crate::agents::integrations::common::install::{self, Changed};

/// What Codex keys its trust of `cwd` by: the repository's root, the main
/// checkout's for a worktree, else `cwd` itself (as Codex 0.171 resolves it).
pub fn root(cwd: &Path) -> PathBuf {
    let real = |p: &Path| crate::sys::fs::canonical(p).unwrap_or_else(|_| p.to_owned());
    let Some(repo) = cwd.ancestors().find(|dir| dir.join(".git").exists()) else {
        return real(cwd);
    };
    let dot_git = repo.join(".git");
    let main = std::fs::read_to_string(&dot_git).ok().and_then(|text| {
        let git_dir = repo.join(text.trim().strip_prefix("gitdir:")?.trim());
        let worktrees = real(&git_dir).parent()?.to_owned();
        if worktrees.file_name()? != "worktrees" {
            return None;
        }
        worktrees.parent()?.parent().map(Path::to_owned)
    });
    real(&main.unwrap_or_else(|| repo.to_owned()))
}

/// Trust `cwd`'s root in `codex_home`'s `config.toml`, unless it already
/// says either way.
pub fn trust(codex_home: &Path, cwd: &Path) -> Result<Option<Changed>, String> {
    let key = root(cwd).to_string_lossy().into_owned();
    install::install(&codex_home.join("config.toml"), |text| {
        with_trust(text, &key)
    })
}

/// `existing`, the text of `config.toml`, with project `key` trusted; one
/// it already has an answer for, and all else, kept as it was.
fn with_trust(existing: Option<&str>, key: &str) -> Result<String, String> {
    let text = existing.unwrap_or_default();
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|err: toml_edit::TomlError| err.to_string())?;
    if !doc.contains_key("projects") {
        let mut new = toml_edit::Table::new();
        new.set_implicit(true);
        doc.insert("projects", toml_edit::Item::Table(new));
    }
    let projects = doc["projects"]
        .as_table_mut()
        .ok_or("\"projects\" isn't a table")?;
    if projects
        .get(key)
        .and_then(|p| p.get("trust_level"))
        .is_some()
    {
        return Ok(text.to_owned());
    }
    let mut project = toml_edit::Table::new();
    project["trust_level"] = toml_edit::value("trusted");
    projects.insert(key, toml_edit::Item::Table(project));
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_project_is_trusted_and_an_answered_one_kept() {
        let out = with_trust(Some("model = \"o3\"\n"), "/r/shop").unwrap();
        assert_eq!(
            out,
            "model = \"o3\"\n\n[projects.\"/r/shop\"]\ntrust_level = \"trusted\"\n"
        );
        assert_eq!(with_trust(Some(&out), "/r/shop").unwrap(), out);
        let no = "[projects.\"/r/shop\"]\ntrust_level = \"untrusted\"\n";
        assert_eq!(with_trust(Some(no), "/r/shop").unwrap(), no);
        assert!(with_trust(Some("projects = 1"), "/r/shop").is_err());
    }

    #[test]
    fn a_worktree_is_trusted_by_its_main_checkout() {
        let dir = crate::ai_work::write::tests::scratch("codex-trust");
        let main = dir.join("shop");
        std::fs::create_dir_all(main.join(".git/worktrees/f")).unwrap();
        let tree = dir.join("f");
        std::fs::create_dir_all(tree.join("sub")).unwrap();
        let pointer = format!("gitdir: {}\n", main.join(".git/worktrees/f").display());
        std::fs::write(tree.join(".git"), pointer).unwrap();
        let real = |p: &Path| crate::sys::fs::canonical(p).unwrap();
        assert_eq!(root(&tree.join("sub")), real(&main));
        assert_eq!(root(&main), real(&main));
        let plain = dir.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        // The scratch folder may sit in a repository: only check one outside.
        if !dir.ancestors().any(|d| d.join(".git").exists()) {
            assert_eq!(root(&plain), real(&plain));
        }
    }
}

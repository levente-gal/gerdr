//! Cloning a shared file's repositories: which are missing under the home,
//! and the script that clones one and sets it up. A window runs the scripts
//! in a Clone tab (`shared_clone`), the web server with no terminal.

use std::path::Path;

use super::shared::Repo;
use crate::sys::shell::quote;

/// `repos` whose folder isn't under `home`.
pub fn missing<'a>(home: &Path, repos: &'a [Repo]) -> Vec<&'a Repo> {
    repos
        .iter()
        .filter(|r| !home.join(&r.folder).exists())
        .collect()
}

/// The script that clones `repo` into the folder it runs in, sets it up
/// with `setup` and writes its exit status to `status`.
pub fn script(repo: &Repo, setup: &[String], status: &Path) -> String {
    let folder = quote(&repo.folder.to_string_lossy());
    let mut steps = vec![format!("git clone -- {} {folder}", quote(&repo.url))];
    steps.push(format!("cd {folder}"));
    steps.extend(
        setup
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            // A subshell each: `test -d venv || make it` must not run
            // when the clone failed.
            .map(|s| format!("(\n{s}\n)")),
    );
    format!(
        "set -x\n{}\n{{ status=$?; set +x; }} 2>/dev/null\necho \"$status\" > {}\n",
        steps.join(" &&\n"),
        quote(&status.to_string_lossy()),
    )
}

/// A status file's word: `Some(true)` for a script that went through.
pub fn went_through(status: &Path) -> Option<bool> {
    let text = std::fs::read_to_string(status).ok()?;
    Some(text.trim() == "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(folder: &str, url: &str) -> Repo {
        Repo {
            folder: folder.into(),
            url: url.into(),
        }
    }

    #[test]
    fn a_script_clones_sets_up_and_says_how_it_went() {
        let r = repo("services/api", "git@github.com:o/api.git");
        let text = script(
            &r,
            &["uv sync".into(), " ".into(), "npm ci".into()],
            Path::new("/d/s"),
        );
        assert_eq!(
            text,
            "set -x\ngit clone -- git@github.com:o/api.git services/api &&\ncd services/api &&\n\
             (\nuv sync\n) &&\n(\nnpm ci\n)\n{ status=$?; set +x; } 2>/dev/null\necho \"$status\" > /d/s\n"
        );
    }

    #[test]
    fn a_script_runs_and_writes_its_status() {
        let t = crate::chat::live::tests::TempDir::new();
        let status = t.path().join("s");
        // No such url: git fails, and the status says so.
        let r = repo("x", &t.path().join("none").to_string_lossy());
        let path = t.path().join("c.sh");
        let setup = ["test -d nope || touch made".to_owned()];
        std::fs::write(&path, script(&r, &setup, &status)).unwrap();
        let ok = std::process::Command::new("sh")
            .arg(&path)
            .current_dir(t.path())
            .output()
            .unwrap();
        assert!(ok.status.success());
        assert_eq!(went_through(&status), Some(false));
        assert!(!t.path().join("made").exists());
        std::fs::write(&status, "0\n").unwrap();
        assert_eq!(went_through(&status), Some(true));
        assert_eq!(went_through(&t.path().join("no")), None);
    }

    #[test]
    fn only_repos_not_there_are_missing() {
        let t = crate::chat::live::tests::TempDir::new();
        std::fs::create_dir(t.path().join("a")).unwrap();
        let repos = [repo("a", "u"), repo("b", "v")];
        let m = missing(t.path(), &repos);
        assert_eq!(m, [&repos[1]]);
    }
}

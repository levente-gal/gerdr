//! The shell gerdr runs its scripts and command lines in, and how a word is
//! written for it. Scripts gerdr writes are for a POSIX `sh`; this seam owns
//! that dialect, so another system can pick its own `sh` (Git Bash, say).
//!
//! The OS seam for the shell (ADR 0017).

#![allow(dead_code, reason = "wave 1 of the OS seams moves the callers here")]

use std::path::PathBuf;
use std::process::Command;

#[cfg_attr(unix, path = "unix.rs")]
#[cfg_attr(windows, path = "windows.rs")]
mod imp;

/// The shell's program, for a script or a line that names it (`exec sh -c …`).
pub const NAME: &str = imp::NAME;

/// The shell, with no arguments yet: `-c <line>`, `-s` for a script on its
/// input, or a script file follow.
pub fn command() -> Command {
    Command::new(NAME)
}

/// The shell running `line`: `sh -c <line>`. Arguments added after it are
/// `$0`, `$1`…
pub fn line(line: &str) -> Command {
    let mut cmd = command();
    cmd.arg("-c").arg(line);
    cmd
}

/// The shell reading its script on its input: `sh -s`.
pub fn script() -> Command {
    let mut cmd = command();
    cmd.arg("-s");
    cmd
}

/// `arg` as one word for the shell.
pub fn quote(arg: &str) -> String {
    let plain = !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./=:,+@%".contains(c));
    if plain {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

/// The user's login shell: `$SHELL`, else the shell.
pub fn login() -> PathBuf {
    imp::login()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_quoted_only_when_they_need_it() {
        assert_eq!(quote("plain-word_1.txt"), "plain-word_1.txt");
        assert_eq!(quote(""), "''");
        assert_eq!(quote("it's done"), r"'it'\''s done'");
    }

    #[test]
    fn a_line_runs_in_the_shell_with_its_arguments() {
        let out = line(r#"printf '%s|%s' "$0" "$1""#)
            .args(["zero", "one two"])
            .output()
            .expect("the shell runs");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "zero|one two");
    }
}

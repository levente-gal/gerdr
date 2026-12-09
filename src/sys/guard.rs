//! Every OS call goes through `sys` (ADR 0017): code outside `src/sys`
//! names no OS type, `/proc` file, XDG variable or system tool. The files
//! that still do are listed in `allowed.txt`, each with why; the list only
//! shrinks.

use std::collections::BTreeMap;
use std::path::Path;

/// What marks an OS call. `os::unix` covers `std::os::unix` and the nested
/// `use std::{os::unix::…}` alike.
const PATTERNS: &[&str] = &[
    "libc::",
    "os::unix",
    "os::fd::",
    "\"/proc/",
    "XDG_",
    "cfg(target_os",
    "cfg(unix",
    "cfg(windows",
    "UnixStream",
    "UnixListener",
    "dbus::",
    "Command::new(\"sh\")",
    "Command::new(\"bash\")",
    "\"systemd-run\"",
    "\"systemctl\"",
    "\"unshare\"",
    "\"nsenter\"",
    "\"pasta\"",
    "\"xdg-open\"",
    "\"pw-play\"",
    "\"paplay\"",
    "\"sudo\"",
    "\"pkexec\"",
    // `cp`'s clones.
    "--reflink",
];

/// The lines of `text` that make an OS call, by number: test modules (an
/// inline `mod … {` under `#[cfg(test)]`, to its closing brace) and
/// comments aside.
fn calls(text: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut calls = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let next = lines.get(i + 1).copied().unwrap_or("");
        let module = next.trim_start();
        let module = (module.strip_prefix("pub(crate) "))
            .or_else(|| module.strip_prefix("pub "))
            .unwrap_or(module);
        if line.trim() == "#[cfg(test)]" && module.starts_with("mod ") && next.ends_with('{') {
            // Its closing brace stands alone, as indented as `mod`.
            let end = format!("{}}}", &next[..next.len() - next.trim_start().len()]);
            i += 2;
            while i < lines.len() && lines[i] != end {
                i += 1;
            }
            i += 1;
            continue;
        }
        if !line.trim_start().starts_with("//") && PATTERNS.iter().any(|p| line.contains(p)) {
            calls.push((i + 1, line.trim().to_owned()));
        }
        i += 1;
    }
    calls
}

/// The files of `src` outside `src/sys` and test code that make an OS call,
/// with those calls.
fn found(root: &Path) -> BTreeMap<String, Vec<(usize, String)>> {
    let mut found = BTreeMap::new();
    let mut dirs = vec![root.join("src")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let tests = rel.contains("/tests/") || rel.ends_with("tests.rs");
            if path.extension().is_none_or(|e| e != "rs") || rel.starts_with("src/sys/") || tests {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let calls = calls(&text);
            if !calls.is_empty() {
                found.insert(rel, calls);
            }
        }
    }
    found
}

/// The allowed files, from `allowed.txt`: `path  # why` a line.
fn allowed(root: &Path) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(root.join("src/sys/allowed.txt")).unwrap();
    (text.lines())
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (path, why) = line.split_once('#').expect("each line says why after a #");
            assert!(!why.trim().is_empty(), "no reason given: {line}");
            (path.trim().to_owned(), why.trim().to_owned())
        })
        .collect()
}

#[test]
fn every_os_call_goes_through_sys() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let found = found(root);
    let allowed = allowed(root);
    let new: Vec<String> = (found.iter())
        .filter(|(path, _)| !allowed.contains_key(*path))
        .flat_map(|(path, calls)| {
            calls
                .iter()
                .map(move |(n, line)| format!("{path}:{n}: {line}"))
        })
        .collect();
    assert!(
        new.is_empty(),
        "OS calls outside src/sys (use a seam there, see ADR 0017):\n{}",
        new.join("\n")
    );
    let gone: Vec<&String> = allowed
        .keys()
        .filter(|path| !found.contains_key(*path))
        .collect();
    assert!(
        gone.is_empty(),
        "these files make no OS call now: remove their lines from src/sys/allowed.txt:\n{}",
        gone.iter()
            .map(|p| p.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn test_modules_and_comments_are_left_out() {
    let text = "use std::os::unix::fs;\n// libc::kill\n#[cfg(test)]\nmod tests {\n    libc::x;\n}\nfn after() { libc::y(); }\n";
    let found: Vec<usize> = calls(text).into_iter().map(|(n, _)| n).collect();
    assert_eq!(found, [1, 7]);
    let declared = "#[cfg(test)]\nmod tests;\nfn f() { libc::getpid(); }\n";
    assert_eq!(calls(declared).len(), 1);
}

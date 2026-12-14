//! Add a repository to a home: its clone, and the edits of the home's files the user commits.

use std::{
    io::ErrorKind,
    path::{Component, Path},
};

use crate::{
    machines::repos::same_url,
    projects::{shared, write_atomic},
};

/// The line of a `.gitignore` at the home's top for `name` right under it,
/// a file or a folder.
pub fn ignore_line(name: &str) -> String {
    let mut line = String::from("/");
    for c in name.chars() {
        match c {
            // A line can't hold these (the last: what isn't UTF-8, of any
            // length): anything.
            '\n' | '\r' | '\u{FFFD}' => line.push('*'),
            '\\' | '*' | '?' | '[' => line.extend(['\\', c]),
            c => line.push(c),
        }
    }
    // git drops spaces at a line's end unless escaped.
    let end = line.trim_end_matches(' ').len();
    let spaces = line.len() - end;
    line.truncate(end);
    line + &"\\ ".repeat(spaces)
}

/// Make the home's files know the repository put in `<home>/<folder>`, for
/// the user to commit: ignored by git and graphify, and listed in the
/// shared file, with `url` to clone it from. Done again, it changes nothing.
pub fn edit(home: &Path, folder: &str, url: Option<&str>) -> Result<(), String> {
    let one = matches!(
        Path::new(folder).components().collect::<Vec<_>>()[..],
        [Component::Normal(_)]
    );
    if !one || folder.contains('/') || folder == ".git" {
        return Err(format!("{folder:?} isn't a folder right under the home"));
    }
    let line = format!("{}/", ignore_line(folder));
    let mut edits = Vec::new();
    let text = read(home, ".gitignore")?.unwrap_or_default();
    edits.push((".gitignore", with_line(&text, &line), text));
    if let Some(text) = read(home, ".graphifyignore")? {
        edits.push((".graphifyignore", with_line(&text, &line), text));
    }
    if let Some(text) = read(home, shared::FILE)? {
        let new =
            with_repo(&text, folder, url).map_err(|err| format!("{}: {err}", shared::FILE))?;
        edits.push((shared::FILE, new, text));
    }
    for (name, new, old) in edits {
        if new != old {
            write_atomic(&home.join(name), new.as_bytes())
                .map_err(|err| format!("Couldn't write {name}: {err}"))?;
        }
    }
    Ok(())
}

fn read(home: &Path, name: &str) -> Result<Option<String>, String> {
    match std::fs::read_to_string(home.join(name)) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("Couldn't read {name}: {err}")),
    }
}

/// `text` with the line `line`, at its end unless it has it.
fn with_line(text: &str, line: &str) -> String {
    if text.lines().any(|l| l == line) {
        return text.to_owned();
    }
    let gap = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{text}{gap}{line}\n")
}

/// The shared file `text` with the repository in `folder`, when it has a
/// `url`, and without `home`, which says there is none.
fn with_repo(text: &str, folder: &str, url: Option<&str>) -> Result<String, String> {
    use toml_edit::{ArrayOfTables, DocumentMut, Item, value};
    let text = without_home(text)?;
    let listed = shared::parse(&text)?;
    let Some(url) = url else {
        return Ok(text);
    };
    let here =
        |r: &&shared::Repo| r.folder.strip_prefix(".").unwrap_or(&r.folder) == Path::new(folder);
    if let Some(repo) = listed.repos.iter().find(here) {
        if same_url(&repo.url) == same_url(url) {
            return Ok(text);
        }
        return Err(format!("{folder} is listed already, with another url"));
    }
    let mut doc: DocumentMut = text.parse().map_err(|err| format!("{err}"))?;
    let mut table = toml_edit::Table::new();
    table["folder"] = value(folder);
    table["url"] = value(url);
    match doc
        .entry("repo")
        .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
    {
        Item::ArrayOfTables(repos) => repos.push(table),
        Item::Value(toml_edit::Value::Array(repos)) => repos.push(table.into_inline_table()),
        _ => return Err("repo isn't a list of tables".into()),
    }
    let text = doc.to_string();
    shared::parse(&text)?;
    Ok(text)
}

/// The shared file `text` without its top-level `home` key. Its lines are
/// cut out: removed with toml_edit, the comments above it would go too.
fn without_home(text: &str) -> Result<String, String> {
    let doc = toml_edit::ImDocument::parse(text).map_err(|err| err.message().to_owned())?;
    let spans = doc
        .get_key_value("home")
        .and_then(|(key, item)| Some((key.span()?, item.as_value()?.span()?)));
    let Some((key, value)) = spans else {
        return Ok(text.to_owned());
    };
    let start = text[..key.start].rfind('\n').map_or(0, |at| at + 1);
    let end = text[value.end..]
        .find('\n')
        .map_or(text.len(), |at| value.end + at + 1);
    Ok(format!("{}{}", &text[..start], &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::runner::tests::{Temp, run};

    const URL: &str = "git@github.com:o/api.git";

    fn put(home: &Path, name: &str, text: &str) {
        std::fs::create_dir_all(home.join(".gerdr")).unwrap();
        std::fs::write(home.join(name), text).unwrap();
    }

    fn got(home: &Path, name: &str) -> String {
        std::fs::read_to_string(home.join(name)).unwrap()
    }

    #[test]
    fn the_first_repository_takes_the_home_key_away_and_nothing_else() {
        let t = Temp::new();
        put(&t.0, ".gitignore", "# private\n/Timesheets/");
        put(&t.0, ".graphifyignore", "out/\n");
        let toml = "# Ours.\n\nhome = true # none yet\n# Its name.\nname = \"p\"  # short\n\n\
                    [workflow]\nignore = [ 'a',  'b' ] # kept\n\n\
                    # Opened first.\n[[workspace]]\nlabel = \"\"\ndir = \".\"\n# the end\n";
        put(&t.0, shared::FILE, toml);
        edit(&t.0, "api", Some(URL)).unwrap();
        assert_eq!(got(&t.0, ".gitignore"), "# private\n/Timesheets/\n/api/\n");
        assert_eq!(got(&t.0, ".graphifyignore"), "out/\n/api/\n");
        let once = got(&t.0, shared::FILE);
        assert!(!once.contains("home ="));
        // Every other line is there as it was, in order.
        let mut lines = once.lines();
        for line in toml.lines().filter(|l| !l.starts_with("home")) {
            assert!(lines.any(|l| l == line), "{line:?} in {once}");
        }
        let repos = shared::parse(&once).unwrap().repos;
        assert_eq!((repos.len(), repos[0].url.as_str()), (1, URL));

        edit(&t.0, "api", Some("https://github.com/o/api")).unwrap();
        assert_eq!(got(&t.0, shared::FILE), once);
        assert_eq!(got(&t.0, ".gitignore").matches("/api/").count(), 1);

        edit(&t.0, "app", Some("u")).unwrap();
        let twice = got(&t.0, shared::FILE);
        assert!(
            twice.contains("[[repo]]\nfolder = \"app\"\nurl = \"u\"\n"),
            "{twice}"
        );
        assert_eq!(shared::parse(&twice).unwrap().repos.len(), 2);
    }

    #[test]
    fn without_a_url_or_a_shared_file_there_is_less_to_edit() {
        let t = Temp::new();
        edit(&t.0, "api", Some(URL)).unwrap();
        assert_eq!(got(&t.0, ".gitignore"), "/api/\n");
        assert!(!t.0.join(".graphifyignore").exists());
        assert!(!t.0.join(".gerdr").exists());
        put(&t.0, shared::FILE, "name = \"p\"\nhome = true");
        edit(&t.0, "api", None).unwrap();
        assert_eq!(got(&t.0, shared::FILE), "name = \"p\"\n");
    }

    #[test]
    fn repositories_listed_inline_stay_so() {
        let text = "name = \"p\"\nrepo = [\n  { folder = \"a\", url = \"u\" }, # one\n]\n";
        let new = with_repo(text, "b", Some("v")).unwrap();
        assert_eq!(shared::parse(&new).unwrap().repos.len(), 2, "{new}");
        assert!(new.contains("# one"));
    }

    #[test]
    fn what_cant_be_edited_leaves_every_file_as_it_was() {
        let t = Temp::new();
        let other = "name = \"p\"\n[[repo]]\nfolder = \"./api\"\nurl = \"x\"\n";
        for toml in ["name = ", "name = \"p\"\nhom = true\n", other] {
            put(&t.0, shared::FILE, toml);
            assert!(edit(&t.0, "api", Some(URL)).is_err(), "{toml}");
            assert_eq!(got(&t.0, shared::FILE), toml);
            assert!(!t.0.join(".gitignore").exists());
        }
        for folder in ["", ".", "..", "a/b", "api/", "/api", ".git"] {
            assert!(edit(&t.0, folder, None).is_err(), "{folder}");
        }
    }

    // Windows refuses some of these file names.
    #[cfg(unix)]
    #[test]
    fn git_ignores_what_a_line_names_and_only_that() {
        let t = Temp::new();
        let home = t.repo("home", "main");
        let names = ["#a", "!b", "c*", "d[x]", "e?", "f\\g", "h ", "i\nj", "k l"];
        let mut text = String::new();
        for name in names {
            text = with_line(&text, &ignore_line(name));
            std::fs::write(home.join(name), "").unwrap();
        }
        for name in ["cc", "dx", "ee", "h", "sub"] {
            std::fs::create_dir_all(home.join(name)).unwrap();
            std::fs::write(home.join(name).join("x"), "").unwrap();
        }
        std::fs::write(home.join("sub/k l"), "").unwrap();
        std::fs::write(home.join(".git/info/exclude"), text).unwrap();
        let left = run(&home, &["ls-files", "-z", "--others", "--exclude-standard"]);
        let left: Vec<&str> = left.split_terminator('\0').collect();
        assert_eq!(left, ["cc/x", "dx/x", "ee/x", "h/x", "sub/k l", "sub/x"]);
    }
}

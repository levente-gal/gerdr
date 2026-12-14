//! The skills a stage's agent is told to work by: named per stage in the
//! project's `workflow.skills`, else the config file's `[skills]`, else
//! `DEFAULTS`. Gerdr installs them itself, cloning `[skills]`' `source` (a
//! git repository) into a folder of its own (`home`), and looks for them
//! nowhere else: not in the agent CLIs' own skills folders, which the user
//! never pointed it at. A prompt names each one by its `SKILL.md` there, for
//! the agent to read, so every CLI works by them alike; gerdr never copies
//! a skill's text, and one renamed or gone upstream is simply left out. Each
//! run is stamped with the commit its skills came from.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use super::Stage;

/// The skills a stage names when its project names none for it.
pub const DEFAULTS: &[(Stage, &[&str])] = &[
    (Stage::Discover, &["grilling", "domain-modeling"]),
    (Stage::Plan, &["codebase-design"]),
    (Stage::Build, &["tdd", "diagnosing-bugs"]),
    (Stage::AiReview, &["codebase-design"]),
];

/// Where "Install skills" gets the skills from when `[skills]` names no
/// `source`: a GitHub repository, `owner/repo`.
pub const SOURCE: &str = "mattpocock/skills";

/// How deep under `home` a skill's folder may be (`skills/engineering/tdd`).
const DEPTH: usize = 6;

/// The config file's `[skills]`: where they are installed from, and the
/// skills each stage names, `DEFAULTS`' for a stage it gives none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub source: String,
    pub stages: BTreeMap<Stage, Vec<String>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self::with(None, BTreeMap::new())
    }
}

impl Settings {
    /// `source` (else `SOURCE`), and `stages` over `DEFAULTS`.
    pub fn with(source: Option<String>, stages: BTreeMap<Stage, Vec<String>>) -> Self {
        let mut all: BTreeMap<Stage, Vec<String>> = (DEFAULTS.iter())
            .map(|(stage, names)| (*stage, names.iter().map(|n| (*n).to_owned()).collect()))
            .collect();
        all.extend(stages);
        Self {
            source: source.unwrap_or_else(|| SOURCE.to_owned()),
            stages: all,
        }
    }
}

/// The skills `stage` names: the project's `set` for it where it has an
/// entry (an empty one for none), else `settings`'; then the feature's
/// `own` (`Feature::skills`), each once.
pub fn wanted(
    set: &BTreeMap<Stage, Vec<String>>,
    settings: &Settings,
    stage: Stage,
    own: &[String],
) -> Vec<String> {
    let mut names = (set.get(&stage).or_else(|| settings.stages.get(&stage)))
        .cloned()
        .unwrap_or_default();
    for name in own {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    names
}

/// The folder gerdr keeps `source`'s skills in, under data folder `data`:
/// `<data>/skills/mattpocock-skills`.
pub fn home(data: &Path, source: &str) -> PathBuf {
    data.join("skills").join(dir_name(source))
}

/// The name of `source`'s folder under `skills`.
fn dir_name(source: &str) -> String {
    let name: String = (source.chars())
        .map(
            |c| match c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                true => c,
                false => '-',
            },
        )
        .collect();
    let name = name.trim_matches(|c| c == '-' || c == '.');
    let name = if name.is_empty() { "skills" } else { name };
    name.to_owned()
}

/// What `git clone` takes for `source`: a GitHub `owner/repo` as its URL,
/// anything else (a URL, a path) as it is, `~/` read as the home folder.
pub fn clone_url(source: &str) -> String {
    if let Some(rest) = source.strip_prefix("~/")
        && let Some(home) = crate::home_dir()
    {
        return home.join(rest).display().to_string();
    }
    let github = source.split('/').count() == 2
        && !source.starts_with(['.', '/'])
        && !source.contains(':')
        && source.split('/').all(plain);
    match github {
        true => format!("https://github.com/{source}.git"),
        false => source.to_owned(),
    }
}

/// A skill found under `home`: its name, and its `SKILL.md` relative to it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Found {
    pub name: String,
    pub rel: PathBuf,
}

impl Found {
    /// Its `SKILL.md` under `home`.
    pub fn file(&self, home: &Path) -> PathBuf {
        home.join(&self.rel)
    }
}

/// Those of `names` that one of `files` (`SKILL.md`s relative to a home)
/// is the skill of, in their order: the first by path where two are.
fn pick(names: &[String], files: &[PathBuf]) -> Vec<Found> {
    let mut files: Vec<&PathBuf> = files.iter().collect();
    files.sort();
    (names.iter())
        .filter(|name| plain(name))
        .filter_map(|name| {
            let rel = files.iter().find(|file| {
                let skill = file.parent().and_then(Path::file_name);
                file.file_name().is_some_and(|f| f == "SKILL.md")
                    && skill.is_some_and(|s| s == name.as_str())
            })?;
            Some(Found {
                name: name.clone(),
                rel: (*rel).clone(),
            })
        })
        .collect()
}

/// The `SKILL.md`s under `home`, relative to it, `DEPTH` folders down at
/// most: none in a hidden folder (`.git`).
fn files_under(home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![(home.to_path_buf(), 0)];
    while let Some((dir, depth)) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() && depth < DEPTH {
                dirs.push((path, depth + 1));
            } else if kind.is_file() && name == "SKILL.md" && depth > 0 {
                out.extend(path.strip_prefix(home).ok().map(Path::to_path_buf));
            }
        }
    }
    out
}

/// Those of `names` installed in `home`, on this machine.
pub fn found(home: &Path, names: &[String]) -> Vec<Found> {
    if names.is_empty() {
        return Vec::new();
    }
    pick(names, &files_under(home))
}

/// The commit `home`'s clone is at, its first 7 digits: read from its
/// `.git` files, no git run. None for a folder that isn't a clone.
pub fn commit(home: &Path) -> Option<String> {
    let git = home.join(".git");
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let head = head.trim();
    let sha = match head.strip_prefix("ref: ") {
        None => head.to_owned(),
        Some(name) => match std::fs::read_to_string(git.join(name)) {
            Ok(sha) => sha.trim().to_owned(),
            Err(_) => {
                let packed = std::fs::read_to_string(git.join("packed-refs")).ok()?;
                (packed.lines()).find_map(|l| {
                    let (sha, at) = l.split_once(' ')?;
                    (at == name).then(|| sha.to_owned())
                })?
            }
        },
    };
    let short = sha.get(..7)?;
    (short.chars().all(|c| c.is_ascii_hexdigit())).then(|| short.to_owned())
}

/// Another machine a stage's agent runs on, as the skills check reaches
/// it: its id and name, its link's SSH target and master socket, and its
/// gerdr data folder.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Remote {
    pub id: String,
    pub name: String,
    pub target: String,
    pub control: PathBuf,
    pub data: String,
}

/// A stage's agent, for the skills check: the skills it names, and the
/// machine it runs on.
#[derive(Clone, Debug)]
pub struct Ask {
    pub names: Vec<String>,
    pub on: On,
}

/// The machine a stage's agent runs on, for the skills check.
#[derive(Clone, Debug)]
pub enum On {
    Here,
    /// Another, which is up.
    There(Remote),
    /// Another, by its name, which isn't up: it can't be asked.
    Away(String),
}

/// Skills a feature's stages name that gerdr's folder doesn't hold, on
/// this machine or on the one `there`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Missing {
    pub names: Vec<String>,
    pub there: Option<Remote>,
}

/// What the skills check found: those `missing`; by machine id, those
/// found on other machines (their stages' prompts name only those); and why
/// a machine wasn't checked, a sentence each.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Checked {
    pub missing: Vec<Missing>,
    pub there: BTreeMap<String, Vec<Found>>,
    pub unchecked: Vec<String>,
}

/// Of `asks`, the skills `source`'s folder under data folder `data` doesn't
/// hold, by machine, this one first. Each machine is looked at once. A
/// name that isn't a plain folder name is left out. A machine that isn't
/// up or couldn't be asked is in `unchecked`.
pub fn check(data: &Path, source: &str, asks: &[Ask]) -> Checked {
    let mut out = Checked::default();
    let mut here: Option<Vec<PathBuf>> = None;
    let mut there: BTreeMap<String, Option<Vec<PathBuf>>> = BTreeMap::new();
    let mut missing: Vec<Missing> = Vec::new();
    let unchecked = |out: &mut Checked, why: String| {
        if !out.unchecked.contains(&why) {
            out.unchecked.push(why);
        }
    };
    for ask in asks {
        let (files, on) = match &ask.on {
            On::Away(name) => {
                unchecked(
                    &mut out,
                    format!("Not checked on {name}: it isn't connected"),
                );
                continue;
            }
            On::Here => (
                &*here.get_or_insert_with(|| files_under(&home(data, source))),
                None,
            ),
            On::There(remote) => {
                let asked = there.entry(remote.id.clone()).or_insert_with(|| {
                    files_there(remote, &home(Path::new(&remote.data), source))
                        .map_err(|why| {
                            unchecked(&mut out, format!("Couldn't check {}: {why}", remote.name))
                        })
                        .ok()
                });
                let Some(files) = asked else {
                    continue;
                };
                (&*files, Some(remote.clone()))
            }
        };
        let found = pick(&ask.names, files);
        if let Some(remote) = &on {
            let kept = out.there.entry(remote.id.clone()).or_default();
            for f in &found {
                if !kept.contains(f) {
                    kept.push(f.clone());
                }
            }
        }
        let gone = (ask.names.iter()).filter(|n| plain(n) && !found.iter().any(|f| &f.name == *n));
        let at = match missing.iter().position(|m| m.there == on) {
            Some(at) => at,
            None => {
                missing.push(Missing {
                    names: Vec::new(),
                    there: on,
                });
                missing.len() - 1
            }
        };
        for name in gone {
            if !missing[at].names.contains(name) {
                missing[at].names.push(name.clone());
            }
        }
    }
    missing.retain(|m| !m.names.is_empty());
    missing.sort_by_key(|m| m.there.is_some());
    Checked { missing, ..out }
}

/// The `SKILL.md`s under `home` on `remote`, relative to it, asked over its
/// link's master.
fn files_there(remote: &Remote, home: &Path) -> Result<Vec<PathBuf>, String> {
    let reach = super::remote::Reach {
        target: remote.target.clone(),
        control: remote.control.clone(),
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let said = (reach.script(&there_script(home), &cancel))
        .map_err(|trouble| trouble.text().to_owned())?;
    Ok(files_in(&said))
}

/// The `sh` script printing the `SKILL.md`s under `home`, relative to it,
/// a line each, as `files_under` finds them; nothing where there is none.
fn there_script(home: &Path) -> String {
    format!(
        "cd {} 2>/dev/null && find . -mindepth 2 -maxdepth {} -name SKILL.md -not -path '*/.*/*'; true\n",
        crate::panes::desktop::shell_quote(&home.to_string_lossy()),
        DEPTH + 1,
    )
}

/// The files `said` (`there_script`'s output) names.
fn files_in(said: &str) -> Vec<PathBuf> {
    (said.lines())
        .map(str::trim)
        .filter_map(|l| l.strip_prefix("./"))
        .filter(|l| !l.split('/').any(|part| part == ".."))
        .map(PathBuf::from)
        .collect()
}

/// What the page says of `missing`: "Not installed: grilling, tdd · on
/// desk: tdd".
pub fn missing_words(missing: &[Missing]) -> String {
    let each: Vec<String> = (missing.iter())
        .map(|m| match &m.there {
            None => m.names.join(", "),
            Some(remote) => format!("on {}: {}", remote.name, m.names.join(", ")),
        })
        .collect();
    format!("Not installed: {}", each.join(" \u{b7} "))
}

/// What the page says of `checked`: its `missing_words`, then each machine
/// not checked. Empty when there is nothing to say.
pub fn checked_words(checked: &Checked) -> String {
    let mut said = Vec::new();
    if !checked.missing.is_empty() {
        said.push(missing_words(&checked.missing));
    }
    said.extend(checked.unchecked.iter().cloned());
    said.join(". ")
}

/// The lines that install `source` into gerdr's folder of it, one per
/// machine of `missing`, this one (data folder `data`) first: a shallow
/// clone, or a pull where it is cloned already. Another machine's runs
/// over SSH in a login shell there, which finds `git` as its terminals do.
pub fn install_lines(data: &Path, source: &str, missing: &[Missing]) -> Vec<String> {
    let mut machines: Vec<Option<&Remote>> = Vec::new();
    for m in missing {
        if !machines.contains(&m.there.as_ref()) {
            machines.push(m.there.as_ref());
        }
    }
    machines.sort_by_key(Option::is_some);
    let quote = crate::panes::desktop::shell_quote;
    (machines.into_iter())
        .map(|on| match on {
            None => fetch_line(&home(data, source), source),
            Some(remote) => {
                // The other machine writes `/`, whatever this one does.
                let there = format!(
                    "{}/skills/{}",
                    remote.data.trim_end_matches('/'),
                    dir_name(source)
                );
                let line = fetch_line(Path::new(&there), source);
                format!(
                    "ssh -t -S {} -o ControlMaster=no {} {}",
                    quote(&remote.control.to_string_lossy()),
                    quote(&remote.target),
                    quote(&format!("exec \"$SHELL\" -ilc {}", quote(&line))),
                )
            }
        })
        .collect()
}

/// The line that clones `source` into `home`, or pulls it there.
fn fetch_line(home: &Path, source: &str) -> String {
    let quote = crate::panes::desktop::shell_quote;
    let h = quote(&home.to_string_lossy());
    let parent = quote(&home.parent().unwrap_or(home).to_string_lossy());
    let url = quote(&clone_url(source));
    format!(
        "if [ -d {h}/.git ]; then git -C {h} pull --ff-only; else mkdir -p {parent} && git clone --depth 1 {url} {h}; fi"
    )
}

/// Whether `name` can be a skill's folder.
pub fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && (name.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

/// The prompt's list of `found` under `home`, one `` - `name`: <file> ``
/// line each.
pub fn listed(home: &Path, found: &[Found]) -> String {
    (found.iter())
        .map(|f| format!("- `{}`: {}", f.name, f.file(home).display()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `found` stamped with the commit of `home` they came from, where it is
/// a clone: ` skills:tdd,pr@667dbdd`. Empty for none.
pub fn stamp(found: &[Found], home: &Path) -> String {
    if found.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
    let at = commit(home).map(|c| format!("@{c}")).unwrap_or_default();
    format!(" skills:{}{at}", names.join(","))
}

/// The values of the `method` partial for skill `name` in `home`: none
/// where it isn't there, so the prompt goes without.
pub fn method(home: &Path, name: &str) -> Vec<(String, String)> {
    match found(home, &[name.to_owned()]).first() {
        Some(f) => vec![
            ("method.name".into(), name.to_owned()),
            ("method.path".into(), f.file(home).display().to_string()),
        ],
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(of: &[&str]) -> Vec<String> {
        of.iter().map(|n| (*n).to_owned()).collect()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gerdr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn skill(home: &Path, rel: &str) {
        let dir = home.join(rel);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), "---\nname: x\n---\n").unwrap();
    }

    #[test]
    fn a_stage_names_the_projects_skills_else_the_config_files_else_the_defaults() {
        let mut set = BTreeMap::new();
        let config = Settings::with(None, BTreeMap::from([(Stage::Plan, names(&["mine"]))]));
        assert_eq!(config.source, SOURCE);
        assert_eq!(
            wanted(&set, &config, Stage::Build, &[]),
            names(&["tdd", "diagnosing-bugs"])
        );
        assert_eq!(wanted(&set, &config, Stage::Plan, &[]), names(&["mine"]));
        assert!(wanted(&set, &config, Stage::Verify, &[]).is_empty());
        set.insert(Stage::Build, names(&["tests-first"]));
        set.insert(Stage::Discover, Vec::new());
        assert_eq!(
            wanted(&set, &config, Stage::Build, &[]),
            names(&["tests-first"])
        );
        // An empty entry names none, over the defaults.
        assert!(wanted(&set, &config, Stage::Discover, &[]).is_empty());
        // The feature's own come after, each once, on every stage.
        let own = names(&["writing-for-agents", "tests-first"]);
        assert_eq!(
            wanted(&set, &config, Stage::Build, &own),
            names(&["tests-first", "writing-for-agents"])
        );
        assert_eq!(wanted(&set, &config, Stage::Discover, &own), own);
    }

    #[test]
    fn skills_live_in_gerdrs_folder_of_their_source() {
        let data = Path::new("/d");
        assert_eq!(
            home(data, "mattpocock/skills"),
            Path::new("/d/skills/mattpocock-skills")
        );
        assert_eq!(
            home(data, "/srv/my skills/"),
            Path::new("/d/skills/srv-my-skills")
        );
        assert_eq!(home(data, "../.."), Path::new("/d/skills/skills"));
        assert_eq!(
            clone_url("mattpocock/skills"),
            "https://github.com/mattpocock/skills.git"
        );
        for as_is in [
            "https://x.org/a/b.git",
            "git@github.com:a/b.git",
            "/srv/skills",
            "./a",
        ] {
            assert_eq!(clone_url(as_is), as_is);
        }
    }

    #[test]
    fn a_skill_is_found_anywhere_under_its_home_and_nowhere_else() {
        let home = scratch("skills-home");
        skill(&home, "skills/engineering/tdd");
        skill(&home, "skills/b/grilling");
        skill(&home, "skills/a/grilling");
        skill(&home, ".git/hooks/pr");
        let found = found(&home, &names(&["grilling", "tdd", "pr", "gone", "../tdd"]));
        assert_eq!(
            found,
            [
                Found {
                    name: "grilling".into(),
                    rel: "skills/a/grilling/SKILL.md".into(),
                },
                Found {
                    name: "tdd".into(),
                    rel: "skills/engineering/tdd/SKILL.md".into(),
                },
            ]
        );
        assert_eq!(
            listed(&home, &found[1..]).replace('\\', "/"),
            format!(
                "- `tdd`: {}/skills/engineering/tdd/SKILL.md",
                home.display()
            )
            .replace('\\', "/")
        );
        assert_eq!(
            method(&home, "tdd"),
            [
                ("method.name".to_owned(), "tdd".to_owned()),
                (
                    "method.path".to_owned(),
                    found[1].file(&home).display().to_string()
                ),
            ]
        );
        assert!(method(&home, "gone").is_empty());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_skill_is_missing_on_each_machine_whose_folder_lacks_it() {
        let data = scratch("skills-missing");
        skill(&home(&data, SOURCE), "skills/tdd");
        let gone = "gerdr-no-such-skill";
        let ask = |of: &[&str], on: On| Ask {
            names: names(of),
            on,
        };
        let asks = [
            ask(&["tdd", gone], On::Here),
            ask(&[gone, "../x"], On::Here),
            // On a machine that isn't up: not checked, twice said once.
            ask(&[gone], On::Away("desk".into())),
            ask(&["tdd"], On::Away("desk".into())),
        ];
        let checked = check(&data, SOURCE, &asks);
        assert_eq!(
            checked.missing,
            [Missing {
                names: names(&[gone]),
                there: None,
            }]
        );
        assert!(checked.there.is_empty());
        assert_eq!(
            checked_words(&checked),
            format!("Not installed: {gone}. Not checked on desk: it isn't connected")
        );
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn another_machines_skills_are_found_by_a_script_run_there() {
        let home = scratch("skills-there");
        skill(&home, "skills/b/grilling");
        skill(&home, ".git/x/tdd");
        let run = |home: &Path| {
            (std::process::Command::new("sh")
                .arg("-c")
                .arg(there_script(home)))
            .output()
            .unwrap()
        };
        let out = run(&home);
        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            files_in(&said),
            [PathBuf::from("skills/b/grilling/SKILL.md")]
        );
        assert!(files_in("./a/../../x/SKILL.md\nnope\n").is_empty());
        let out = run(&scratch("skills-none"));
        assert!(out.status.success() && out.stdout.is_empty());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn missing_skills_install_by_one_clone_per_machine() {
        let desk = Remote {
            id: "m1".into(),
            name: "desk".into(),
            target: "ana@desk".into(),
            control: PathBuf::from("/run/c/desk"),
            data: "/h/ana/.local/share/gerdr".into(),
        };
        let missing = [
            Missing {
                names: names(&["tdd"]),
                there: Some(desk),
            },
            Missing {
                names: names(&["tdd", "grilling"]),
                there: None,
            },
        ];
        let lines = install_lines(Path::new("/d"), SOURCE, &missing);
        // Here as this system writes paths; there always with `/`.
        let here = home(Path::new("/d"), SOURCE);
        let q = |p: &Path| crate::panes::desktop::shell_quote(&p.to_string_lossy());
        assert_eq!(
            lines[0],
            format!(
                "if [ -d {h}/.git ]; then git -C {h} pull --ff-only; else mkdir -p {p} && git \
                 clone --depth 1 https://github.com/mattpocock/skills.git {h}; fi",
                h = q(&here),
                p = q(here.parent().unwrap()),
            )
        );
        assert!(lines[1].starts_with("ssh -t -S /run/c/desk -o ControlMaster=no ana@desk "));
        assert!(lines[1].contains("/h/ana/.local/share/gerdr/skills/mattpocock-skills"));
        assert_eq!(lines.len(), 2);
        assert_eq!(
            missing_words(&missing),
            "Not installed: on desk: tdd \u{b7} tdd, grilling"
        );
    }

    #[test]
    fn a_run_is_stamped_with_the_commit_its_skills_came_from() {
        let home = scratch("skills-commit");
        std::fs::create_dir_all(home.join(".git/refs/heads")).unwrap();
        std::fs::write(home.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let tdd = Found {
            name: "tdd".into(),
            rel: "tdd/SKILL.md".into(),
        };
        let pr = Found {
            name: "pr".into(),
            ..tdd.clone()
        };
        // Packed only, then loose.
        let packed = "# pack-refs\n667dbdd00c11aa refs/heads/main\n";
        std::fs::write(home.join(".git/packed-refs"), packed).unwrap();
        assert_eq!(stamp(&[tdd.clone(), pr], &home), " skills:tdd,pr@667dbdd");
        std::fs::write(home.join(".git/refs/heads/main"), "abcdef1234\n").unwrap();
        assert_eq!(commit(&home).as_deref(), Some("abcdef1"));
        assert_eq!(stamp(&[], &home), "");
        assert_eq!(stamp(&[tdd], Path::new("/nope")), " skills:tdd");
        std::fs::remove_dir_all(home).unwrap();
    }
}

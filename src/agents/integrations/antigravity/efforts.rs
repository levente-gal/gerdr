//! The effort levels the Antigravity CLI's models take. `agy models` lists
//! one id per model and level (`gemini-4-hydrogen-high`); it asks over the
//! network (~1.7 s), so it runs on a thread of its own when they are
//! asked, a minute apart at most (the phone asks on each look), and they
//! are those of the last list it gave.

use std::{
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{
    feature::agents::program, features::stages::models::Offer, sys::process::output_within,
};

/// How long `agy models` may take.
const READ_LIMIT: Duration = Duration::from_secs(3);

/// What `agy models` last listed: each row's id and name.
static LISTED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
/// Whether `agy models` runs now.
static READING: AtomicBool = AtomicBool::new(false);
/// When `agy models` last started.
static STARTED: Mutex<Option<Instant>> = Mutex::new(None);
/// How long its last list stands before it runs again.
const READ_EVERY: Duration = Duration::from_secs(60);

/// The levels model `model` takes (none: any of its models), as `agy
/// models` last listed them; else those of the models it has had.
pub(super) fn of(model: Option<&str>) -> Vec<&'static str> {
    read_again();
    let listed = LISTED.lock().map(|l| l.clone()).unwrap_or_default();
    match levels(&listed, model) {
        levels if levels.is_empty() => vec!["low", "medium", "high", "xhigh"],
        levels => levels,
    }
}

/// Run `agy models` on a thread, unless it runs already or ran lately.
fn read_again() {
    let Ok(mut started) = STARTED.lock() else {
        return;
    };
    if started.is_some_and(|at| at.elapsed() < READ_EVERY) || READING.swap(true, Ordering::SeqCst) {
        return;
    }
    *started = Some(Instant::now());
    drop(started);
    let spawned = std::thread::Builder::new()
        .name("agy models".into())
        .spawn(|| {
            let mut cmd = Command::new("agy");
            cmd.arg("models");
            match output_within(cmd, READ_LIMIT) {
                Ok(out) if out.status.success() => {
                    let rows = rows(&String::from_utf8_lossy(&out.stdout));
                    if let Ok(mut listed) = LISTED.lock() {
                        *listed = rows;
                    }
                }
                Ok(out) => tracing::info!(
                    "agy models: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
                Err(why) => tracing::info!("agy models: {why}"),
            }
            READING.store(false, Ordering::SeqCst);
        });
    if let Err(err) = spawned {
        tracing::warn!("agy models: {err}");
        READING.store(false, Ordering::SeqCst);
    }
}

/// How long `agy models` may take for a picker, which waits for it off the
/// event loop.
const LIST_LIMIT: Duration = Duration::from_secs(30);

/// The models its CLI `base` lists, for this account.
pub(super) fn list_models(base: &str) -> Result<Vec<Offer>, String> {
    let mut cmd = Command::new(program(base));
    cmd.arg("models");
    let out = output_within(cmd, LIST_LIMIT)?;
    let offers = models(&rows(&String::from_utf8_lossy(&out.stdout)));
    if out.status.success() && !offers.is_empty() {
        return Ok(offers);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let why = stderr.lines().map(str::trim).find(|line| !line.is_empty());
    Err(why.unwrap_or("it listed none").to_owned())
}

/// The models of `rows`, each once: its effort is picked beside it, and
/// `--model` takes the id without its level (1.6.4).
fn models(rows: &[(String, String)]) -> Vec<Offer> {
    let mut offers: Vec<Offer> = Vec::new();
    for (id, name) in rows {
        let leveled = (id.rsplit_once('-'))
            .filter(|(_, level)| super::super::effort::named(level).is_some());
        let (id, name) = match leveled {
            Some((model, _)) => (model, name.split(" (").next().unwrap_or(name)),
            None => (id.as_str(), name.as_str()),
        };
        if !offers.iter().any(|o| o.id == id) {
            offers.push(Offer {
                id: id.to_owned(),
                name: name.to_owned(),
            });
        }
    }
    offers
}

/// The rows of what `agy models` printed: id, a tab, its name.
fn rows(text: &str) -> Vec<(String, String)> {
    (text.lines())
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, name)| (id.trim().to_owned(), name.trim().to_owned()))
        .collect()
}

/// The levels of `model` in `rows`: its ids' last words (its name, as its
/// screen shows it, before " (High)", or its id's start); all rows' for
/// none, or a model they don't name.
fn levels(rows: &[(String, String)], model: Option<&str>) -> Vec<&'static str> {
    let of = |(id, name): &&(String, String)| {
        model.is_some_and(|m| {
            let name = name.split(" (").next().unwrap_or(name);
            name.eq_ignore_ascii_case(m) || id.starts_with(&format!("{m}-"))
        })
    };
    let mine: Vec<_> = rows.iter().filter(of).collect();
    let rows = match mine.is_empty() {
        true => rows.iter().collect(),
        false => mine,
    };
    super::super::effort::levels(rows.iter().filter_map(|(id, _)| id.rsplit('-').next()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_offered_once_without_its_level() {
        let listed = rows(
            "gemini-4-hydrogen-high\tGemini Hydrogen (High)\n\
             gemini-4-hydrogen-low\tGemini Hydrogen (Low)\n\
             gemini-next\tGemini Next\n",
        );
        let offers = models(&listed);
        let ids: Vec<_> = (offers.iter())
            .map(|o| (o.id.as_str(), o.name.as_str()))
            .collect();
        let hydrogen = ("gemini-4-hydrogen", "Gemini Hydrogen");
        assert_eq!(ids, [hydrogen, ("gemini-next", "Gemini Next")]);
    }

    #[test]
    fn a_models_levels_are_the_last_words_of_its_ids() {
        let listed = rows(
            "Fetching available models...\n\
             gemini-4-hydrogen-high\tGemini 4 Hydrogen (High)\n\
             gemini-4-hydrogen-xhigh\tGemini 4 Hydrogen (XHigh)\n\
             gemini-4-hydrogen-low\tGemini 4 Hydrogen (Low)\n\
             gemini-4-flash-max\tGemini 4 Flash (Max)\n",
        );
        let hydrogen = ["low", "high", "xhigh"];
        assert_eq!(levels(&listed, Some("Gemini 4 Hydrogen")), hydrogen);
        assert_eq!(levels(&listed, Some("gemini-4-hydrogen")), hydrogen);
        assert_eq!(levels(&listed, None), ["low", "high", "xhigh", "max"]);
        assert!(levels(&[], None).is_empty());
    }
}

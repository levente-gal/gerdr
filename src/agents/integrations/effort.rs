//! Effort levels under one set of names for every agent: an integration
//! says which of them its agent offers (`Integration::efforts`), spelled
//! here, and words each in its own spelling as it starts or switches it.
//! A level an agent lacks is fitted to its nearest (`fit`), so no agent is
//! ever told one it doesn't take.

/// Every effort level, least first.
pub const LEVELS: [&str; 8] = [
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// Where `level` stands in `LEVELS`.
pub fn rank(level: &str) -> Option<usize> {
    LEVELS.iter().position(|l| *l == level)
}

/// The level an agent's word `word` names: its own spelling of one of
/// `LEVELS` (pi's `off`, older GPT models' `extra-high` in Grok) or one of
/// them itself, as a menu row says it (" (current)", " (default)" after it
/// dropped).
pub fn named(word: &str) -> Option<&'static str> {
    let word = word.trim();
    let word = match word.rsplit_once(" (") {
        Some((word, note)) if note.ends_with(')') => word.trim(),
        _ => word,
    };
    let word = word.to_ascii_lowercase();
    let word = match word.as_str() {
        "off" => "none",
        "extra-high" | "extra high" | "x-high" => "xhigh",
        other => other,
    };
    rank(word).map(|at| LEVELS[at])
}

/// The level of `have` nearest to `want`, the higher one on a tie: `want`
/// itself when it is there. None when `have` is empty or `want` isn't a
/// level.
pub fn fit(want: &str, have: &[&'static str]) -> Option<&'static str> {
    let want = rank(want)?;
    (have.iter().copied())
        .filter_map(|l| Some((rank(l)?, l)))
        .min_by_key(|(at, _)| (at.abs_diff(want), std::cmp::Reverse(*at)))
        .map(|(_, l)| l)
}

/// The levels of `LEVELS` that `words` name, least first, each once.
pub fn levels<'a>(words: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = words.into_iter().filter_map(named).collect();
    found.sort_by_key(|l| rank(l));
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_fits_to_the_nearest_the_higher_on_a_tie() {
        let have = ["low", "medium", "high", "xhigh"];
        assert_eq!(fit("high", &have), Some("high"));
        assert_eq!(fit("max", &have), Some("xhigh"));
        assert_eq!(fit("ultra", &have), Some("xhigh"));
        assert_eq!(fit("none", &have), Some("low"));
        assert_eq!(fit("medium", &["low", "high"]), Some("high"));
        assert_eq!(fit("high", &[]), None);
        assert_eq!(fit("huge", &have), None);
    }

    #[test]
    fn an_agents_words_name_the_shared_levels() {
        assert_eq!(named("off"), Some("none"));
        assert_eq!(named("extra-high"), Some("xhigh"));
        assert_eq!(named("high (current)"), Some("high"));
        assert_eq!(named("Low (default)"), Some("low"));
        assert_eq!(named("Default"), None);
        assert_eq!(levels(["max", "low", "off", "low"]), ["none", "low", "max"]);
    }
}

//! The effort levels each Codex model takes, as Codex keeps them in its
//! `models_cache.json`, and the model it starts on.

use std::path::Path;

use crate::ai_work::locate::Homes;

/// The effort words model `model` takes (none: `model` in Codex's
/// `config.toml`), as its `models_cache.json` lists them.
pub(super) fn words(model: Option<&str>) -> Result<Vec<String>, String> {
    let home = Homes::here().ok_or("no home folder")?.codex;
    let model = match model {
        Some(model) => model.to_owned(),
        None => default_model(&home.join("config.toml"))?,
    };
    let cache = home.join("models_cache.json");
    let text = read(&cache)?;
    in_cache(&text, &model)
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The model `model` names in Codex's config file `path`.
fn default_model(path: &Path) -> Result<String, String> {
    let config: toml::Value =
        toml::from_str(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))?;
    (config.get("model").and_then(toml::Value::as_str))
        .map(str::to_owned)
        .ok_or_else(|| format!("{} names no model", path.display()))
}

/// The effort words of model `model` (its slug or its name) in
/// `models_cache.json` text `text`.
fn in_cache(text: &str, model: &str) -> Result<Vec<String>, String> {
    let cache: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let models = cache["models"].as_array().ok_or("it lists no models")?;
    let named = |m: &&serde_json::Value| {
        [&m["slug"], &m["display_name"]]
            .iter()
            .any(|n| n.as_str().is_some_and(|n| n.eq_ignore_ascii_case(model)))
    };
    let found = models
        .iter()
        .find(named)
        .ok_or_else(|| format!("no model {model}"))?;
    let levels = found["supported_reasoning_levels"].as_array();
    Ok((levels.into_iter().flatten())
        .filter_map(|l| l["effort"].as_str().map(str::to_owned))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_efforts_are_its_supported_reasoning_levels() {
        let cache = r#"{"models": [
            {"slug": "gpt-6.2-sol", "display_name": "GPT-6.2-Sol",
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "ultra"}]},
            {"slug": "gpt-reserve", "supported_reasoning_levels": [{"effort": "max"}]}
        ]}"#;
        assert_eq!(in_cache(cache, "gpt-6.2-sol").unwrap(), ["low", "ultra"]);
        assert_eq!(in_cache(cache, "gpt-6.2-Sol").unwrap(), ["low", "ultra"]);
        assert_eq!(in_cache(cache, "gpt-reserve").unwrap(), ["max"]);
        assert!(in_cache(cache, "o3").is_err());
    }
}

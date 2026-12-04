//! The thinking levels each pi model takes, as pi keeps its models in
//! `~/.pi/agent/models-store.json`, and the model it starts on.

use std::path::Path;

use serde_json::Value;

use crate::ai_work::locate::Homes;

/// pi's levels for a model that reasons; `thinkingLevelMap` adds `xhigh` and
/// `max` and drops any it maps to null (pi 1.6.0).
const BASE: [&str; 5] = ["off", "minimal", "low", "medium", "high"];

/// The thinking words model `model` takes (none: `defaultModel` in pi's
/// `settings.json`), as its `models-store.json` lists them.
pub(super) fn words(model: Option<&str>) -> Result<Vec<String>, String> {
    let homes = Homes::here().ok_or("no home folder")?;
    let agent = homes.pi.parent().ok_or("no pi folder")?;
    let settings = read(&agent.join("settings.json")).ok();
    let settings: Value = (settings.as_deref())
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let model = match model {
        Some(model) => model.to_owned(),
        None => (settings["defaultModel"].as_str())
            .ok_or("pi's settings name no model")?
            .to_owned(),
    };
    let store = read(&agent.join("models-store.json"))?;
    in_store(&store, &model, settings["defaultProvider"].as_str())
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The thinking words of model `model` (its id, `provider/id` or its name)
/// in `models-store.json` text `text`, provider `first` looked in first.
fn in_store(text: &str, model: &str, first: Option<&str>) -> Result<Vec<String>, String> {
    let store: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let providers = store.as_object().ok_or("it lists no providers")?;
    let (wanted_provider, model) = match model.split_once('/') {
        Some((provider, id)) => (Some(provider), id),
        None => (first, model),
    };
    let named = |m: &&Value| {
        [&m["id"], &m["name"]]
            .iter()
            .any(|n| n.as_str().is_some_and(|n| n.eq_ignore_ascii_case(model)))
    };
    let mut order: Vec<_> = providers.iter().collect();
    order.sort_by_key(|(name, _)| Some(name.as_str()) != wanted_provider);
    let found = (order.iter())
        .filter_map(|(_, p)| p["models"].as_array())
        .find_map(|models| models.iter().find(named))
        .ok_or_else(|| format!("no model {model}"))?;
    if found["reasoning"] == Value::Bool(false) {
        return Ok(vec!["off".to_owned()]);
    }
    let map = found["thinkingLevelMap"].as_object();
    let given = |word: &str| map.and_then(|m| m.get(word));
    let words = (BASE.iter().chain(&["xhigh", "max"]))
        .filter(|w| match given(w) {
            Some(to) => !to.is_null(),
            None => BASE.contains(w),
        })
        .map(|w| (*w).to_owned())
        .collect();
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_levels_are_the_base_ones_as_its_map_changes_them() {
        let store = r#"{
            "anthropic": {"models": [
                {"id": "claude-opus-5-5", "name": "Claude Opus 5.5", "reasoning": true,
                 "thinkingLevelMap": {"minimal": null, "xhigh": "xhigh", "max": "max", "off": null}},
                {"id": "claude-opus-4-5", "reasoning": true}
            ]},
            "openai": {"models": [
                {"id": "gpt-4o", "reasoning": false},
                {"id": "grok-4.7", "reasoning": true, "thinkingLevelMap": {"max": "max"}}
            ]},
            "xai": {"models": [
                {"id": "grok-4.7", "reasoning": true,
                 "thinkingLevelMap": {"off": null, "minimal": null, "xhigh": "xhigh", "max": null}}
            ]}
        }"#;
        let words = |model, first| in_store(store, model, first).unwrap();
        assert_eq!(
            words("claude-opus-5-5", None),
            ["low", "medium", "high", "xhigh", "max"]
        );
        assert_eq!(words("Claude Opus 5.5", None).len(), 5);
        assert_eq!(
            words("claude-opus-4-5", None),
            ["off", "minimal", "low", "medium", "high"]
        );
        assert_eq!(words("gpt-4o", None), ["off"]);
        assert_eq!(
            words("grok-4.7", Some("xai")),
            ["low", "medium", "high", "xhigh"]
        );
        assert_eq!(words("openai/grok-4.7", Some("xai")).last().unwrap(), "max");
        assert!(in_store(store, "o3", None).is_err());
    }
}

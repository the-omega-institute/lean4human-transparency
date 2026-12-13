use crate::policy;
use anyhow::{ensure, Result};
use reqwest::Url;
use serde_json::Value;

// verus-boundary ae9702e6d665f72e7217582e82bd07371a4fd29e55619d32fbeba8da2bb0f117 Parse URL origins and source key names for source_setting.
pub fn valid(value: &Value) -> bool {
    value.as_object().is_some_and(|entries| {
        entries.iter().all(|(key, value)| {
            let Some(raw) = value.as_str() else {
                return false;
            };
            let Ok(url) = Url::parse(raw) else {
                return false;
            };
            let source_key = key == "SOURCE_URL"
                || key.strip_suffix("_SOURCE_URL").is_some_and(|prefix| {
                    prefix.starts_with(|ch: char| ch.is_ascii_uppercase())
                        && prefix
                            .bytes()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
                });
            policy::source_setting(
                source_key,
                url.scheme() == "https",
                raw == url.origin().ascii_serialization(),
            )
        })
    })
}

// verus-boundary dc31eab308cc5942a5365d1040c398bb8768b46830d2449df37bb5da8c4929a2 Read the registered settings for the branch and check every entry with valid.
pub fn settings(production: bool) -> Result<Value> {
    let mut config: Value = serde_json::from_str(include_str!("../../plugins/sources.json"))?;
    let sources = config[if production { "production" } else { "staging" }].take();
    ensure!(valid(&sources), "invalid source configuration");
    Ok(sources)
}

/// None rejects drift outside the deployment's image and source bindings.
// verus-boundary b88328127da975c89887af4e513edde93ae59e810e211000ab6cc55fa5878669 Separate mutable service settings from fixed JSON before settings_match.
pub fn compare(live: &Value, desired: &Value) -> Option<bool> {
    let mut service = live.as_object()?.clone();
    let image = service.remove("image")?;
    let env = service.remove("env")?;
    service.remove("image_digest");
    let mut wanted = desired.as_object()?.clone();
    let wanted_image = wanted.remove("image")?;
    let wanted_env = wanted.remove("env")?;
    policy::settings_match(
        valid(&env) && valid(&wanted_env),
        service == wanted,
        image == wanted_image && env == wanted_env,
    )
}

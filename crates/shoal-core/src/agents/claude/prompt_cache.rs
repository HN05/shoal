//! How long Claude Code keeps its main conversation's prompt cache, from the
//! sources it reads, ranked as it ranks them.
use std::{ffi::OsString, path::Path, time::Duration};

const FIVE_MINUTES: Duration = Duration::from_secs(5 * 60);
const ONE_HOUR: Duration = Duration::from_secs(60 * 60);

/// The lifetime for a Claude Code that runs in the environment `variable`
/// reads, with its user settings under `home` unless `CLAUDE_CONFIG_DIR`
/// moves them. A claude.ai login past its usage limits keeps 5 minutes,
/// which Shoal cannot see, so it counts as within them.
pub(super) fn lifetime(variable: &dyn Fn(&str) -> Option<OsString>, home: &Path) -> Duration {
    let on = |name: &str| variable(name).is_some_and(|value| super::settings::enabled(&value));
    let settings = super::settings::user(variable, home);
    if on("FORCE_PROMPT_CACHING_5M") {
        return FIVE_MINUTES;
    }
    let chosen = variable("CLAUDE_CODE_PROMPT_CACHE_TTL")
        .and_then(|value| parse(value.to_str()?))
        .or_else(|| parse(settings.get("promptCacheTtl")?.as_str()?));
    if let Some(lifetime) = chosen {
        return lifetime;
    }
    if on(super::PROMPT_CACHE_1H) {
        return ONE_HOUR;
    }
    let credential = super::CREDENTIALS
        .iter()
        .any(|name| variable(name).is_some_and(|value| !value.is_empty()));
    if credential
        || super::settings::OTHER_PROVIDERS.iter().any(|name| on(name))
        || settings.get("apiKeyHelper").is_some()
    {
        FIVE_MINUTES
    } else {
        ONE_HOUR
    }
}

fn parse(text: &str) -> Option<Duration> {
    match text {
        "5m" => Some(FIVE_MINUTES),
        "1h" => Some(ONE_HOUR),
        _ => None,
    }
}

#[cfg(test)]
mod tests;

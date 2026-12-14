use std::{ffi::OsString, path::Path};

use serde_json::Value;
use shoal_protocol::usage::{Account, Login};

use super::{ANTHROPIC_API, AUTH_TOKEN, AgentEnvironment, BASE_URL, settings};

pub(super) fn of(
    command: &[OsString],
    directory: &Path,
    environment: &AgentEnvironment,
) -> Option<Account> {
    let variable = |name: &str| environment.variable(name);
    let ranked = settings::ranked(command, directory, &variable, environment.home).ok()?;
    let path = crate::agents::trust::claude_config(environment).ok()?;
    let config = settings::read_file(&path);
    resolve(&config, &ranked, &variable)
}

fn resolve(
    config: &Value,
    ranked: &[Value],
    variable: &dyn Fn(&str) -> Option<OsString>,
) -> Option<Account> {
    let effective = |name: &str| {
        settings::effective(name, ranked, variable).filter(|value| !value.trim().is_empty())
    };
    if settings::OTHER_PROVIDERS
        .iter()
        .any(|name| effective(name).is_some_and(|value| settings::enabled(value.as_ref())))
    {
        return None;
    }
    let gateway = effective(BASE_URL).is_some_and(|url| url.trim_end_matches('/') != ANTHROPIC_API);
    if let Some(token) = effective(AUTH_TOKEN) {
        return Account::new(Login::Gateway, &token);
    }
    if let Some(key) = effective("ANTHROPIC_API_KEY") {
        return api_key(&key, gateway);
    }
    if ranked
        .iter()
        .any(|settings| settings.get("apiKeyHelper").is_some())
        || effective("CLAUDE_CODE_OAUTH_TOKEN").is_some()
    {
        return None;
    }
    saved(config, gateway)
}

fn api_key(key: &str, gateway: bool) -> Option<Account> {
    let login = if gateway {
        Login::Gateway
    } else {
        Login::ApiKey
    };
    Account::new(login, key)
}

fn saved(config: &Value, gateway: bool) -> Option<Account> {
    if let Some(key) = config["primaryApiKey"].as_str() {
        return api_key(key, gateway);
    }
    let oauth = &config["oauthAccount"];
    ["accountUuid", "emailAddress"]
        .into_iter()
        .find_map(|field| Account::new(Login::Subscription, oauth[field].as_str()?))
}

#[cfg(test)]
mod tests;

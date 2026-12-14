use std::{ffi::OsString, path::Path};

use serde_json::Value;
use shoal_protocol::{
    transcripts::AgentEnvironment,
    usage::{Account, Login},
};

use super::{Flags, OPENAI_API, OPENAI_BASE_URL, selected};

pub(in crate::agents::codex) fn of(
    command: &[OsString],
    directory: &Path,
    environment: &AgentEnvironment,
) -> Option<Account> {
    let variable = |name: &str| environment.variable(name);
    let home = crate::agents::trust::codex_home(&variable, environment.home).ok()?;
    let provider = selected(&Flags::of(command), &home, directory).ok()?;
    if provider.provider != "openai"
        && let Some(name) = &provider.env_key
    {
        return Account::new(Login::Gateway, variable(name)?.to_str()?);
    }
    if !uses_auth_file(&provider) {
        return None;
    }
    let base_url = variable(OPENAI_BASE_URL);
    let gateway = provider.provider != "openai"
        || base_url
            .as_deref()
            .and_then(|url| url.to_str())
            .is_some_and(custom_url);
    saved(&auth(&home)?, gateway)
}

fn uses_auth_file(provider: &super::Selected) -> bool {
    (provider.provider == "openai" || provider.requires_openai_auth)
        && provider
            .credentials_store
            .as_deref()
            .is_none_or(|store| store == "file")
}

fn custom_url(url: &str) -> bool {
    !url.trim().is_empty() && url.trim_end_matches('/') != OPENAI_API
}

pub(super) fn auth(home: &Path) -> Option<Value> {
    let bytes = std::fs::read(home.join("auth.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(super) fn uses_api_key(auth: &Value) -> bool {
    match auth["auth_mode"].as_str() {
        Some(mode) => mode.eq_ignore_ascii_case("apikey"),
        None => auth["OPENAI_API_KEY"].is_string(),
    }
}

fn saved(auth: &Value, gateway: bool) -> Option<Account> {
    if uses_api_key(auth) {
        let login = if gateway {
            Login::Gateway
        } else {
            Login::ApiKey
        };
        return Account::new(login, auth["OPENAI_API_KEY"].as_str()?);
    }
    match auth["auth_mode"].as_str() {
        None | Some("chatgpt" | "chatgptAuthTokens") => {
            Account::new(Login::Subscription, auth["tokens"]["account_id"].as_str()?)
        }
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests;

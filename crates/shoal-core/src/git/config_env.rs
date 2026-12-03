//! The Git settings a command hands the Git it runs through the
//! `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>` and `GIT_CONFIG_VALUE_<n>`
//! variables.
use std::ffi::{OsStr, OsString};

use crate::env::Environment;

/// Pass `settings` to `command`'s Git after the ones this process inherited
/// in `env`, so they take precedence over every Git config file. Inherited
/// author and committer variables would override an identity in `settings`,
/// so they are dropped for each identity setting it names.
pub fn append(
    command: &mut std::process::Command,
    settings: &[(String, String)],
    env: &Environment,
) {
    if settings.is_empty() {
        return;
    }
    let inherited = (env.var("GIT_CONFIG_COUNT"))
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or(0);
    for (index, (key, value)) in settings.iter().enumerate() {
        let index = inherited + index;
        command
            .env(format!("GIT_CONFIG_KEY_{index}"), key)
            .env(format!("GIT_CONFIG_VALUE_{index}"), value);
        for field in ["name", "email"] {
            if key.eq_ignore_ascii_case(&format!("user.{field}")) {
                let field = field.to_ascii_uppercase();
                command
                    .env_remove(format!("GIT_AUTHOR_{field}"))
                    .env_remove(format!("GIT_COMMITTER_{field}"));
            }
        }
    }
    command.env("GIT_CONFIG_COUNT", (inherited + settings.len()).to_string());
}

/// Keep only the Git settings `command` passes on, from those it sets and
/// `env`, that `keep` accepts, as `(key, value)`; the others keep their
/// order.
pub fn retain(
    command: &mut tokio::process::Command,
    keep: impl Fn(&(OsString, OsString)) -> bool,
    env: &Environment,
) {
    let entries = passed_on(command, env);
    let kept: Vec<_> = entries.iter().filter(|entry| keep(entry)).collect();
    if kept.len() == entries.len() {
        return;
    }
    for index in 0..entries.len() {
        command
            .env_remove(format!("GIT_CONFIG_KEY_{index}"))
            .env_remove(format!("GIT_CONFIG_VALUE_{index}"));
    }
    for (index, (key, value)) in kept.iter().enumerate() {
        command
            .env(format!("GIT_CONFIG_KEY_{index}"), key)
            .env(format!("GIT_CONFIG_VALUE_{index}"), value);
    }
    command.env("GIT_CONFIG_COUNT", kept.len().to_string());
}

/// Pass the setting `key` = `value` to `command`'s Git after those it passes
/// on already, from those it sets and `env`, so it takes precedence over
/// every Git config file.
pub fn add(command: &mut tokio::process::Command, (key, value): (&str, &str), env: &Environment) {
    let index = passed_on(command, env).len();
    command
        .env(format!("GIT_CONFIG_KEY_{index}"), key)
        .env(format!("GIT_CONFIG_VALUE_{index}"), value)
        .env("GIT_CONFIG_COUNT", (index + 1).to_string());
}

/// The Git settings `command` passes on, as `(key, value)`: those it sets,
/// else those this process inherited in `env`.
pub fn passed_on(
    command: &tokio::process::Command,
    env: &Environment,
) -> Vec<(OsString, OsString)> {
    let read = |name: &str| variable(command, name, env);
    let count = read("GIT_CONFIG_COUNT")
        .and_then(|count| count.into_string().ok())
        .and_then(|count| count.parse::<usize>().ok())
        .unwrap_or(0);
    (0..count)
        .map(|index| {
            (
                read(&format!("GIT_CONFIG_KEY_{index}")).unwrap_or_default(),
                read(&format!("GIT_CONFIG_VALUE_{index}")).unwrap_or_default(),
            )
        })
        .collect()
}

/// The value `command` passes on for the variable `name`: the one it sets,
/// none where it removes it, else the one this process inherited in `env`.
pub fn variable(
    command: &tokio::process::Command,
    name: &str,
    env: &Environment,
) -> Option<OsString> {
    set(command, name).unwrap_or_else(|| env.var_os(name).map(ToOwned::to_owned))
}

/// What `command` itself does with the variable `name`: sets it, removes
/// it as `None`, or, as `None` outside, leaves it as this process has it.
pub fn set(command: &tokio::process::Command, name: &str) -> Option<Option<OsString>> {
    let mut set = command.as_std().get_envs();
    set.find(|(set, _)| *set == name)
        .map(|(_, value)| value.map(OsStr::to_owned))
}

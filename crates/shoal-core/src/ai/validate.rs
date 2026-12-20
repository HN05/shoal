use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use super::{Agent, Agents};
use crate::named_commands::{self, Commands};

pub(crate) fn layer(agents: &Agents) -> Result<()> {
    for name in agents.profiles.keys() {
        crate::config_error::at(
            &["agents", "profiles", name],
            crate::validate::name("AI tool", name).and_then(|()| not_every_tool(name)),
        )?;
    }
    for (path, agent) in agents.entries() {
        crate::config_error::key(&path, entry(&path, agent))?;
    }
    for (name, agent) in &agents.profiles {
        if agent.command.is_some() || agent.base.is_some() || agent.resume_command.is_some() {
            agent_name(name).with_context(|| {
                crate::config_error::context(&format!("agents.profiles.{name}"))
            })?;
        }
        ensure_no_cycle(agents, name).with_context(|| {
            crate::config_error::context(&format!("agents.profiles.{name}.base"))
        })?;
    }
    Ok(())
}

pub(crate) fn validate(agents: &Agents) -> Result<()> {
    layer(agents)?;
    for (path, agent) in agents.entries() {
        if let Some(base) = &agent.base {
            crate::config_error::ensure(
                &format!("{path}.base"),
                agents.runs_as_agent(base),
                format_args!(
                    "{path}.base: {base:?} is not a built-in AI tool or one configured with a command or base"
                ),
            )?;
        }
    }
    for (name, agent) in &agents.profiles {
        if agents.runs_as_agent(name) {
            continue;
        }
        ensure!(
            agent.env.is_empty() && agent.env_remove.as_ref().is_none_or(Vec::is_empty),
            "agents.profiles.{name}: env and env_remove need a command or base, or a built-in AI tool"
        );
        ensure!(
            agent.retry.is_none(),
            "agents.profiles.{name}.retry needs a command or base, or a built-in AI tool"
        );
        ensure!(
            agent.model.is_none() && agent.effort.is_none(),
            "agents.profiles.{name}: model and effort need a command or base, or a built-in AI tool"
        );
        ensure!(
            agent.proxy.is_none(),
            "agents.profiles.{name}.proxy needs a command or base, or a built-in AI tool"
        );
        ensure!(
            agent.prompt_cache_minutes.is_none(),
            "agents.profiles.{name}.prompt_cache_minutes needs a command or base, or a built-in AI tool"
        );
    }
    Ok(())
}

fn entry(path: &str, agent: &Agent) -> Result<()> {
    if let Some(base) = &agent.base {
        agent_name(base).with_context(|| crate::config_error::context(&format!("{path}.base")))?;
    }
    for (key, command) in [
        ("command", &agent.command),
        ("resume_command", &agent.resume_command),
    ] {
        if let Some(argv) = command {
            named_commands::validate(&Commands::from([("agent".to_owned(), argv.clone())]))
                .with_context(|| crate::config_error::context(&format!("{path}.{key}")))?;
        }
    }
    crate::config_error::ensure(
        &format!("{path}.prompt_cache_minutes"),
        agent.prompt_cache_minutes != Some(0),
        format_args!("{path}.prompt_cache_minutes must be at least 1"),
    )?;
    environment(agent).with_context(|| path.to_owned())?;
    for (key, written) in [
        ("skill_dir", &agent.skill_dir),
        ("instructions_file", &agent.instructions_file),
    ] {
        if let Some(written) = written {
            written_tool_path(key, written)
                .with_context(|| crate::config_error::context(&format!("{path}.{key}")))?;
        }
    }
    crate::agent::ModelChoice {
        model: agent.model.clone(),
        effort: agent.effort.clone(),
    }
    .validate(path)?;
    for (key, argv, placeholders) in [
        (
            "instructions",
            &agent.instructions,
            &["{instructions}", "{instructions_toml}"][..],
        ),
        ("resume", &agent.resume, &["{session}"][..]),
        ("resume_latest", &agent.resume_latest, &[][..]),
        ("fork", &agent.fork, &["{session}"][..]),
        ("model_args", &agent.model_args, &["{model}"][..]),
        ("effort_args", &agent.effort_args, &["{effort}"][..]),
    ] {
        if let Some(argv) = argv {
            validate_arguments(argv, placeholders)
                .with_context(|| crate::config_error::context(&format!("{path}.{key}")))?;
        }
    }
    let schema = ["{schema}", "{schema_json}"];
    for (key, argv, resumes) in [
        ("gate", &agent.gate, false),
        ("gate_resume", &agent.gate_resume, true),
    ] {
        let Some(argv) = argv else {
            continue;
        };
        validate_arguments(argv, &["{prompt}"])
            .and_then(|()| validate_arguments(argv, &schema))
            .and_then(|()| match resumes {
                true => validate_arguments(argv, &["{session}"]),
                false => Ok(()),
            })
            .with_context(|| crate::config_error::context(&format!("{path}.{key}")))?;
    }
    // An empty `add_dir` turns the built-in one off.
    if let Some(argv) = agent.add_dir.as_ref().filter(|argv| !argv.is_empty()) {
        validate_arguments(argv, &["{directory}"])
            .with_context(|| crate::config_error::context(&format!("{path}.add_dir")))?;
    }
    Ok(())
}

/// A source's `all.md` holds the instructions of every tool, so no tool
/// can take the name for its own file.
fn not_every_tool(name: &str) -> Result<()> {
    ensure!(
        name != crate::instructions::EVERY_TOOL,
        "{name:?} names every AI tool's instructions; give the tool another name"
    );
    Ok(())
}

fn agent_name(name: &str) -> Result<()> {
    ensure!(
        name.parse::<crate::agent::Agent>().is_ok(),
        "{name:?} cannot name an agent; use lowercase letters, digits, '-' or '_'"
    );
    Ok(())
}

fn ensure_no_cycle(agents: &Agents, name: &str) -> Result<()> {
    let mut seen = BTreeSet::from([name]);
    let mut next = agents.base(name);
    while let Some(tool) = next {
        ensure!(
            seen.insert(tool),
            "bases of {name:?} form a cycle through {tool:?}"
        );
        next = agents.base(tool);
    }
    Ok(())
}

/// Shoal reads where an agent keeps its config from the variables it sets, so
/// those can be set, not removed.
fn environment(agent: &Agent) -> Result<()> {
    for (variable, value) in &agent.env {
        crate::env::validate_configured_name("env", variable)?;
        ensure!(
            !value.contains('\0'),
            "env value for {variable} contains NUL"
        );
    }
    for variable in agent.env_remove.iter().flatten() {
        crate::env::validate_configured_name("env_remove", variable)?;
        ensure!(
            !crate::env::AGENT_CONFIG_VARIABLES.contains(&variable.as_str()),
            "env_remove cannot remove {variable}; set it in env to the directory instead"
        );
    }
    for variable in crate::env::AGENT_CONFIG_VARIABLES {
        if let Some(directory) = agent.env.get(variable) {
            ensure!(
                directory.starts_with('/') || directory.starts_with("~/"),
                "env {variable} must be an absolute path or start with ~/"
            );
        }
    }
    Ok(())
}

fn validate_arguments(argv: &[String], placeholders: &[&str]) -> Result<()> {
    ensure!(
        placeholders.is_empty()
            || argv
                .iter()
                .any(|arg| placeholders.iter().any(|field| arg.contains(field))),
        "use {}",
        placeholders.join(" or ")
    );
    ensure!(
        !argv.iter().any(|arg| arg.contains('\0')),
        "arguments must not contain NUL"
    );
    Ok(())
}

/// `key` names the option `path` comes from, for errors.
pub(super) fn tool_path(key: &str, path: &Path, home: &Path) -> Result<PathBuf> {
    written_tool_path(key, path)?;
    Ok(crate::fsutil::home::expand_home(path, home))
}

/// `path` names the same place whatever the home directory, which
/// replaces a leading `~`.
fn written_tool_path(key: &str, path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() || path.starts_with("~"),
        "{key} must be an absolute path or start with ~/"
    );
    ensure!(
        !path.as_os_str().as_encoded_bytes().contains(&0),
        "{key} must not contain NUL"
    );
    Ok(())
}

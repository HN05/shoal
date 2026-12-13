use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use super::{Agent, Agents, resolve::runs_as_agent};
use crate::named_commands::{self, Commands};

pub(crate) fn validate(agents: &Agents) -> Result<()> {
    for (name, agent) in agents {
        entry(name, agent)?;
        if let Some(argv) = &agent.command {
            validate_command(name, argv)
                .with_context(|| format!("agents.profiles.{name}.command"))?;
        }
        if let Some(base) = &agent.base {
            agent_name(name).with_context(|| format!("agents.profiles.{name}"))?;
            validate_base(agents, name, base)
                .with_context(|| format!("agents.profiles.{name}.base"))?;
        }
        ensure!(
            (agent.env.is_empty() && agent.env_remove.is_empty()) || runs_as_agent(agents, name),
            "agents.profiles.{name}: env and env_remove need a command or base, or a built-in AI tool"
        );
        ensure!(
            agent.retry.is_none() || runs_as_agent(agents, name),
            "agents.profiles.{name}.retry needs a command or base, or a built-in AI tool"
        );
        ensure!(
            (agent.model.is_none() && agent.effort.is_none()) || runs_as_agent(agents, name),
            "agents.profiles.{name}: model and effort need a command or base, or a built-in AI tool"
        );
        ensure!(
            agent.proxy.is_none() || runs_as_agent(agents, name),
            "agents.profiles.{name}.proxy needs a command or base, or a built-in AI tool"
        );
        ensure!(
            agent.prompt_cache_minutes.is_none() || runs_as_agent(agents, name),
            "agents.profiles.{name}.prompt_cache_minutes needs a command or base, or a built-in AI tool"
        );
    }
    Ok(())
}

/// The check reads no other tool, so a single layer can be checked before it is
/// saved.
pub(crate) fn entry(name: &str, agent: &Agent) -> Result<()> {
    crate::validate::name("AI tool", name)?;
    ensure!(
        agent.prompt_cache_minutes != Some(0),
        "agents.profiles.{name}.prompt_cache_minutes must be at least 1"
    );
    environment(agent).with_context(|| format!("agents.profiles.{name}"))?;
    if let Some(directory) = &agent.skill_dir {
        written_skill_dir(directory)
            .with_context(|| format!("agents.profiles.{name}.skill_dir"))?;
    }
    crate::agent::ModelChoice {
        model: agent.model.clone(),
        effort: agent.effort.clone(),
    }
    .validate(&format!("agents.profiles.{name}"))?;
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
                .with_context(|| format!("agents.profiles.{name}.{key}"))?;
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
            .with_context(|| format!("agents.profiles.{name}.{key}"))?;
    }
    // An empty `add_dir` turns the built-in one off.
    if let Some(argv) = agent.add_dir.as_ref().filter(|argv| !argv.is_empty()) {
        validate_arguments(argv, &["{directory}"])
            .with_context(|| format!("agents.profiles.{name}.add_dir"))?;
    }
    Ok(())
}

fn validate_command(name: &str, argv: &[String]) -> Result<()> {
    agent_name(name)?;
    named_commands::validate(&Commands::from([(name.to_owned(), argv.to_vec())]))
}

pub(crate) fn agent_name(name: &str) -> Result<()> {
    ensure!(
        name.parse::<crate::agent::Agent>().is_ok(),
        "{name:?} cannot name an agent; use lowercase letters, digits, '-' or '_'"
    );
    Ok(())
}

fn validate_base(agents: &Agents, name: &str, base: &str) -> Result<()> {
    ensure!(
        runs_as_agent(agents, base),
        "{base:?} is not a built-in AI tool or one configured with a command or base"
    );
    let mut seen = BTreeSet::from([name]);
    let mut next = Some(base);
    while let Some(tool) = next {
        ensure!(
            seen.insert(tool),
            "bases of {name:?} form a cycle through {tool:?}"
        );
        next = agents.get(tool).and_then(|agent| agent.base.as_deref());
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
    for variable in &agent.env_remove {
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

pub(super) fn skill_dir(directory: &Path, home: &Path) -> Result<PathBuf> {
    written_skill_dir(directory)?;
    Ok(crate::fsutil::home::expand_home(directory, home))
}

/// `directory` names the same place whatever the home directory, which
/// replaces a leading `~`.
fn written_skill_dir(directory: &Path) -> Result<()> {
    ensure!(
        directory.is_absolute() || directory.starts_with("~"),
        "skill_dir must be an absolute path or start with ~/"
    );
    ensure!(
        !directory.as_os_str().as_encoded_bytes().contains(&0),
        "skill_dir must not contain NUL"
    );
    Ok(())
}

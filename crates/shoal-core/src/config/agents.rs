use std::{collections::BTreeMap, path::PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::options::Options;

#[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = AgentTool)]
pub(crate) struct AgentToolConfig {
    pub(crate) command: Option<Vec<String>>,
    pub(crate) resume_command: Option<Vec<String>>,
    pub(crate) enabled: Option<bool>,
    pub(crate) base: Option<String>,
    pub(crate) instructions: Option<Vec<String>>,
    pub(crate) resume: Option<Vec<String>>,
    pub(crate) resume_latest: Option<Vec<String>>,
    pub(crate) fork: Option<Vec<String>>,
    pub(crate) add_dir: Option<Vec<String>>,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) model_args: Option<Vec<String>>,
    pub(crate) effort_args: Option<Vec<String>>,
    pub(crate) gate: Option<Vec<String>>,
    pub(crate) gate_resume: Option<Vec<String>>,
    #[option(named)]
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) env_remove: Option<Vec<String>>,
    pub(crate) retry: Option<bool>,
    pub(crate) prompt_cache_minutes: Option<u64>,
    pub(crate) transport: Option<crate::ai::Transport>,
    pub(crate) skill_dir: Option<PathBuf>,
    pub(crate) proxy: Option<crate::proxy::Choice>,
}

/// One layer's agents on their own: each entry's names, commands, argument
/// templates and variables. Bases and the rest resolve across layers, which
/// [`crate::ai::validate`] checks once they combine.
pub(crate) fn validate(agents: &BTreeMap<String, AgentToolConfig>) -> Result<()> {
    for (name, agent) in agents {
        if agent.command.is_some() || agent.base.is_some() {
            crate::ai::validate::agent_name(name)
                .with_context(|| format!("agents.profiles.{name}"))?;
        }
        if let Some(base) = &agent.base {
            crate::ai::validate::agent_name(base)
                .with_context(|| format!("agents.profiles.{name}.base"))?;
        }
        for argv in [&agent.command, &agent.resume_command]
            .into_iter()
            .flatten()
        {
            let command = BTreeMap::from([(name.clone(), argv.clone())]);
            crate::named_commands::validate(&command)
                .with_context(|| format!("agents.profiles.{name}"))?;
        }
    }
    for name in agents.keys() {
        ensure_no_cycle(agents, name)?;
    }
    let resolved = crate::config::options::resolve_sections(agents.clone(), "agents.profiles")?;
    for (name, agent) in describe(&resolved) {
        crate::ai::validate::entry(&name, &agent)?;
    }
    Ok(())
}

/// Following bases within this layer from `name` never comes back to it; a
/// base in another layer ends the walk, and the combined layers check it.
fn ensure_no_cycle(agents: &BTreeMap<String, AgentToolConfig>, name: &str) -> Result<()> {
    let mut seen = std::collections::BTreeSet::from([name]);
    let mut next = agents.get(name).and_then(|agent| agent.base.as_deref());
    while let Some(base) = next {
        anyhow::ensure!(
            seen.insert(base),
            "agents.profiles.{name}.base: bases of {name:?} form a cycle through {base:?}"
        );
        next = agents.get(base).and_then(|agent| agent.base.as_deref());
    }
    Ok(())
}

pub(crate) fn built_in() -> BTreeMap<String, AgentToolConfig> {
    crate::ai::default_commands()
        .into_iter()
        .map(|(name, command)| {
            let agent = AgentToolConfig {
                command: Some(command),
                ..Default::default()
            };
            (name, agent)
        })
        .collect()
}

pub(crate) fn describe(agents: &BTreeMap<String, AgentTool>) -> crate::ai::Agents {
    agents
        .iter()
        .map(|(name, agent)| {
            let described = crate::ai::Agent {
                skill_dir: agent.skill_dir.clone(),
                proxy: agent.proxy.clone(),
                command: agent.command.clone(),
                instructions: agent.instructions.clone(),
                resume: agent.resume.clone(),
                resume_latest: agent.resume_latest.clone(),
                fork: agent.fork.clone(),
                add_dir: agent.add_dir.clone(),
                model: agent.model.clone(),
                effort: agent.effort.clone(),
                model_args: agent.model_args.clone(),
                effort_args: agent.effort_args.clone(),
                gate: agent.gate.clone(),
                gate_resume: agent.gate_resume.clone(),
                base: agent.base.clone(),
                env: agent.env.clone(),
                env_remove: agent.env_remove.clone().unwrap_or_default(),
                retry: agent.retry,
                prompt_cache_minutes: agent.prompt_cache_minutes,
                transport: agent.transport,
            };
            (name.clone(), described)
        })
        .collect()
}

pub(crate) const MOVE_AGENT: &str = "move [agent] settings to [agents]. To keep model or effort specific to the default agent, move them to [agents.profiles.<name>]. Values under [agents] now apply to all compatible agents";

pub(crate) fn move_profile(name: &str) -> Option<String> {
    (!matches!(name, "profiles" | "env"))
        .then(|| format!("move [agents.{name}] to [agents.profiles.{name}]"))
}

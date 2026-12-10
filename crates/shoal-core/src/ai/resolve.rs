use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::Result;

use super::{
    Agent, Agents, Arguments, Environment, IntegrationKind, SkillDirectory, Transport,
    builtin::{self, Provider},
    validate::skill_dir,
};
use crate::{
    agent::ModelChoice,
    reviews::output::{self, ResultFormat},
};

pub(crate) type Tools = BTreeMap<String, Tool>;

#[derive(Debug, Clone)]
pub struct Tool {
    pub(crate) name: String,
    /// A tool with only a skill directory or argument templates is not one.
    pub(crate) runs_as_agent: bool,
    pub launch: LaunchProfile,
    pub integration: IntegrationKind,
    /// The bases are listed nearest first. A launcher is resolved per config
    /// layer, so it is looked up along them there.
    pub(crate) bases: Vec<String>,
    skill_dir: Option<SkillDir>,
    pub retry: bool,
    pub(crate) proxy: crate::proxy::Choice,
    configured_prompt_cache: Option<Duration>,
    default_prompt_cache: Duration,
    pub(crate) model: ModelChoice,
    pub review_result: &'static ResultFormat,
}

/// A guess that keeps idle stop from treating the cache as expired the moment a
/// turn ends.
pub const DEFAULT_PROMPT_CACHE: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchProfile {
    pub arguments: Arguments,
    pub environment: Environment,
    pub(crate) effort_variable: Option<&'static str>,
}

impl LaunchProfile {
    pub fn effort_environment(&self, choice: &ModelChoice) -> Option<(&'static str, String)> {
        Some((self.effort_variable?, choice.effort.clone()?))
    }

    pub fn environment_with(&self, choice: &ModelChoice) -> Environment {
        self.environment
            .with_effort(self.effort_variable, choice.effort.as_deref())
    }
}

#[derive(Debug, Clone)]
enum SkillDir {
    Configured(PathBuf),
    Builtin(builtin::SkillDir),
}

impl Tool {
    pub fn prompt_cache(&self, reported: Option<Duration>) -> Duration {
        self.configured_prompt_cache
            .or(reported)
            .unwrap_or(self.default_prompt_cache)
    }

    pub(crate) fn receives_skills(&self) -> bool {
        self.runs_as_agent || matches!(self.skill_dir, Some(SkillDir::Configured(_)))
    }

    pub(crate) fn skill_dir(
        &self,
        environment: &BTreeMap<String, OsString>,
        home: &Path,
    ) -> Result<Option<SkillDirectory>> {
        match &self.skill_dir {
            None => Ok(None),
            Some(SkillDir::Configured(directory)) => Ok(Some(SkillDirectory {
                path: skill_dir(directory, home)?,
                homes: Vec::new(),
            })),
            Some(SkillDir::Builtin(directory)) => {
                let mut environment = environment.clone();
                self.launch.environment.layer(&mut environment, home);
                directory.path(&environment, home).map(Some)
            }
        }
    }
}

pub fn tools(entries: &Agents) -> Tools {
    builtin::PROVIDERS
        .iter()
        .map(|provider| provider.name)
        .chain(entries.keys().map(String::as_str))
        .map(|name| (name.to_owned(), tool(entries, name)))
        .collect()
}

pub(super) fn runs_as_agent(entries: &Agents, name: &str) -> bool {
    builtin::find(name).is_some()
        || entries
            .get(name)
            .is_some_and(|agent| agent.command.is_some() || agent.base.is_some())
}

/// A profile takes its nearest base's launcher, so it follows whatever layer
/// set it.
pub(crate) fn inherit_launchers<T: Clone>(tools: &Tools, commands: &mut BTreeMap<String, T>) {
    for (name, tool) in tools {
        if commands.contains_key(name) {
            continue;
        }
        let inherited = tool
            .bases
            .iter()
            .find_map(|base| commands.get(base))
            .cloned();
        if let Some(argv) = inherited {
            commands.insert(name.clone(), argv);
        }
    }
}

fn tool(entries: &Agents, name: &str) -> Tool {
    let lineage = lineage(entries, name);
    let configured: Vec<&Agent> = lineage
        .iter()
        .filter_map(|name| entries.get(*name))
        .collect();
    let builtin = lineage.last().and_then(|root| builtin::find(root));
    let launch = LaunchProfile {
        arguments: arguments(&configured, builtin),
        environment: environment(&configured),
        effort_variable: builtin.and_then(|provider| provider.effort_variable),
    };
    let integration = integration(&configured, builtin);
    Tool {
        name: name.to_owned(),
        runs_as_agent: runs_as_agent(entries, name),
        launch,
        integration,
        bases: lineage[1..].iter().map(|base| (*base).to_owned()).collect(),
        skill_dir: skill_directory(&configured, builtin),
        retry: retries(&configured, integration),
        proxy: proxy(&configured, integration),
        configured_prompt_cache: configured
            .iter()
            .find_map(|agent| agent.prompt_cache_minutes)
            .map(minutes),
        default_prompt_cache: builtin
            .and_then(|provider| provider.prompt_cache_minutes)
            .map_or(DEFAULT_PROMPT_CACHE, minutes),
        model: ModelChoice {
            model: configured.iter().find_map(|agent| agent.model.clone()),
            effort: configured.iter().find_map(|agent| agent.effort.clone()),
        },
        review_result: builtin.map_or(&output::PLAIN, |provider| provider.review_result),
    }
}

/// Validation rejects cycles; the bound keeps an unvalidated one finite.
fn lineage<'a>(entries: &'a Agents, name: &'a str) -> Vec<&'a str> {
    std::iter::successors(Some(name), |name| entries.get(*name)?.base.as_deref())
        .take(entries.len() + 1)
        .collect()
}

fn skill_directory(configured: &[&Agent], builtin: Option<&Provider>) -> Option<SkillDir> {
    configured
        .iter()
        .find_map(|agent| agent.skill_dir.clone())
        .map(SkillDir::Configured)
        .or_else(|| builtin.map(|provider| SkillDir::Builtin(provider.skill_dir)))
}

/// The integration a tool runs with: the ACP integration where its
/// transport is ACP, whatever its bases end at, else its built-in tool's.
fn integration(configured: &[&Agent], builtin: Option<&Provider>) -> IntegrationKind {
    let transport = (configured.iter().find_map(|agent| agent.transport))
        .or(builtin.map(|provider| provider.transport));
    match transport {
        Some(Transport::Acp) => IntegrationKind::Acp,
        Some(Transport::Terminal) | None => {
            builtin.map_or(IntegrationKind::None, |provider| provider.integration)
        }
    }
}

fn minutes(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

fn retries(configured: &[&Agent], integration: IntegrationKind) -> bool {
    configured
        .iter()
        .find_map(|agent| agent.retry)
        .unwrap_or(integration == IntegrationKind::Claude)
}

/// The proxy a tool's agents go through: the nearest one configured along
/// its bases, else the built-in `retry` for Claude Code's.
fn proxy(configured: &[&Agent], integration: IntegrationKind) -> crate::proxy::Choice {
    let default = match integration {
        IntegrationKind::Claude => crate::proxy::Choice::Retry,
        _ => crate::proxy::Choice::Off,
    };
    (configured.iter())
        .find_map(|agent| agent.proxy.clone())
        .unwrap_or(default)
}

fn arguments(configured: &[&Agent], builtin: Option<&Provider>) -> Arguments {
    let owned = |argv: &[&str]| argv.iter().map(|arg| arg.to_string()).collect();
    let pick = |entry: fn(&Agent) -> Option<&Vec<String>>, builtin: Option<&[&str]>| {
        configured
            .iter()
            .find_map(|agent| entry(agent))
            .cloned()
            .or_else(|| builtin.map(owned))
    };
    Arguments {
        instructions: pick(
            |agent| agent.instructions.as_ref(),
            builtin.and_then(|provider| provider.instructions),
        ),
        resume: pick(
            |agent| agent.resume.as_ref(),
            builtin.and_then(|provider| provider.resume),
        ),
        resume_latest: pick(
            |agent| agent.resume_latest.as_ref(),
            builtin.and_then(|provider| provider.resume_latest),
        ),
        fork: pick(
            |agent| agent.fork.as_ref(),
            builtin.and_then(|provider| provider.fork),
        ),
        add_dir: pick(
            |agent| agent.add_dir.as_ref(),
            builtin.and_then(|provider| provider.add_dir),
        ),
        model_args: pick(
            |agent| agent.model_args.as_ref(),
            builtin.and_then(|provider| provider.model_args),
        ),
        effort_args: pick(
            |agent| agent.effort_args.as_ref(),
            builtin.and_then(|provider| provider.effort_args),
        ),
        gate: pick(
            |agent| agent.gate.as_ref(),
            builtin.and_then(|provider| provider.gate),
        ),
        gate_resume: pick(
            |agent| agent.gate_resume.as_ref(),
            builtin.and_then(|provider| provider.gate_resume),
        ),
    }
}

fn environment(configured: &[&Agent]) -> Environment {
    let mut environment = Environment::default();
    for agent in configured.iter().rev() {
        for variable in &agent.env_remove {
            environment.set.remove(variable);
            environment.remove.insert(variable.clone());
        }
        for (variable, value) in &agent.env {
            environment.remove.remove(variable);
            environment.set.insert(variable.clone(), value.clone());
        }
    }
    environment
}

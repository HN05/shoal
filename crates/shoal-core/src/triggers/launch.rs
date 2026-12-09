use std::{collections::BTreeMap, str::FromStr};

use anyhow::{Context, Result, bail, ensure};
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::launches::{ItemChoice, Launch, SpaceChoice, StartTarget};
use shoal_protocol::priority::Priority;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use super::{input::Input, template::Template};
use crate::{
    agent::{Agent, ModelChoice},
    forge::items::{link::LinkKind, reference::ItemInput},
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchKeys {
    pub(crate) repository: Option<Template>,
    pub(crate) agent: Option<Template>,
    pub(crate) mode: Option<Template>,
    pub(crate) model: Option<Template>,
    pub(crate) effort: Option<Template>,
    pub(crate) branch: Option<Template>,
    pub(crate) base: Option<Template>,
    pub(crate) issue: Option<Template>,
    pub(crate) pr: Option<Template>,
    pub(crate) name: Option<Template>,
    pub(crate) priority: Option<Template>,
    pub(crate) permission: BTreeMap<String, Template>,
    pub(crate) in_space: Option<Template>,
    pub(crate) task: Option<Template>,
}

impl LaunchKeys {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.issue.is_none() || self.pr.is_none(),
            "a launch starts on an issue or a PR, not both"
        );
        ensure!(
            self.in_space.is_none() || self.repository.is_none(),
            "a launch in an existing workspace starts in its repository; drop repository"
        );
        self.read(&Input::default(), true).map(drop)
    }

    pub(crate) fn validate_continues(&self) -> Result<()> {
        ensure!(
            self.in_space.is_none(),
            "continue applies to a launch that starts a space; drop in"
        );
        ensure!(
            self.issue.is_some() || self.pr.is_some(),
            "continue needs issue or pr, the subject whose space a firing continues"
        );
        Ok(())
    }

    pub fn static_repository(&self) -> Option<String> {
        let repository = self
            .repository
            .as_ref()
            .filter(|template| template.is_static())?;
        repository.render(&Input::default()).ok()
    }

    pub fn launch(&self, input: &Input, repository: Option<String>) -> Result<Launch> {
        let mut launch = self.read(input, false)?;
        if launch.repository.is_none() && launch.in_workspace.is_none() {
            launch.repository = repository;
        }
        Ok(launch)
    }

    fn read(&self, input: &Input, only_static: bool) -> Result<Launch> {
        let render = |key: &str, template: &Option<Template>| -> Result<Option<String>> {
            match template {
                Some(template) if !only_static || template.is_static() => {
                    let text = template.render(input).with_context(|| key.to_owned())?;
                    ensure!(!text.trim().is_empty(), "{key} renders empty");
                    Ok(Some(text))
                }
                _ => Ok(None),
            }
        };
        let agent = (render("agent", &self.agent)?)
            .map(|text| Agent::from_str(&text).with_context(|| format!("agent {text}")))
            .transpose()?;
        let mode = (render("mode", &self.mode)?)
            .map(|text| ModeName::from_str(&text).with_context(|| format!("mode {text}")))
            .transpose()?;
        let priority = (render("priority", &self.priority)?)
            .map(|text| Priority::from_str(&text).with_context(|| format!("priority {text}")))
            .transpose()?;
        let name = (render("name", &self.name)?)
            .map(|text| SpaceName::from_str(&text).with_context(|| format!("name {text}")))
            .transpose()?;
        let issue = (render("issue", &self.issue)?)
            .map(|text| issue(&text))
            .transpose()?;
        let target = (render("pr", &self.pr)?)
            .map(|text| pull(&text))
            .transpose()?;
        let in_workspace = (render("in", &self.in_space)?)
            .map(|text| space(&text))
            .transpose()?;
        let mut assignments = Vec::new();
        for (key, value) in &self.permission {
            if let Some(value) = render(&format!("permission.{key}"), &Some(value.clone()))? {
                assignments.push(format!("{key}={value}"));
            }
        }
        let permissions = PermissionsConfig::assigned(&assignments)?;
        let model = ModelChoice {
            model: render("model", &self.model)?,
            effort: render("effort", &self.effort)?,
        };
        let branch = render("branch", &self.branch)?;
        if let Some(branch) = &branch {
            ensure!(
                !branch.contains(char::is_whitespace),
                "branch {branch:?} is not a branch name"
            );
        }
        Ok(Launch {
            target,
            repository: render("repository", &self.repository)?,
            branch,
            base: render("base", &self.base)?,
            issue: issue.map(ItemChoice::Named),
            in_workspace: in_workspace.map(SpaceChoice::Space),
            mode,
            agent,
            model,
            name,
            priority,
            permissions,
            task: self.task(input, only_static)?.into_iter().collect(),
            ..Launch::default()
        })
    }

    fn task(&self, input: &Input, only_static: bool) -> Result<Option<String>> {
        let Some(template) = (self.task.as_ref()).filter(|task| !only_static || task.is_static())
        else {
            return Ok(None);
        };
        let mut task = template.render_marked(input).context("task")?;
        ensure!(!task.trim().is_empty(), "task renders empty");
        if let Some(request) = template.request_read(input) {
            task = format!("{task}\n\n{}", request.note());
        }
        Ok(Some(task))
    }
}

fn issue(text: &str) -> Result<ItemInput> {
    let issue = ItemInput::from_str(text).with_context(|| format!("issue {text}"))?;
    if let Some(kind) = issue.kind() {
        ensure!(
            kind == LinkKind::Issue,
            "issue {text} is a {} URL",
            kind.noun()
        );
    }
    Ok(issue)
}

fn pull(text: &str) -> Result<StartTarget> {
    match StartTarget::from_str(text).with_context(|| format!("pr {text}"))? {
        target @ StartTarget::Pull(_) => Ok(target),
        _ => bail!("pr {text} is not a PR URL"),
    }
}

fn space(text: &str) -> Result<SpaceSelector> {
    match SpaceSelector::parse(text).with_context(|| format!("in {text}"))? {
        selector @ SpaceSelector::Id(_) => Ok(selector),
        _ => bail!("in {text}: name the space by its ID, which stays the same"),
    }
}

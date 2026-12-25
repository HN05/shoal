use std::collections::BTreeMap;

use anyhow::Context as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::firing_ids::FiringId;
use shoal_protocol::agent_tiers::SpaceAgentSettings;
use shoal_protocol::launches::LaunchSource;

use crate::agent::{Agent, ModelChoice};
use crate::config::modes::ModeName;
use crate::forge::items::reference::{ItemInput, ItemRef};
use crate::model::QueuedStart;
use crate::protocol::operations::{LaunchIssue, QueuedLaunch};

pub struct Planned {
    pub fields: PlannedFields,
    pub plan: StoredStart,
    pub narrowing: BTreeMap<String, String>,
    pub issue_labels: Vec<String>,
    pub source: Option<StoredSource>,
}

impl Planned {
    pub fn of(start: &QueuedStart) -> Self {
        let QueuedStart { launch, pr } = start;
        let QueuedLaunch {
            agent,
            prompt,
            mode,
            narrowing,
            model,
            args,
            fork,
            issue,
            run,
            env,
            now,
            here,
            replace,
            source,
            agent_settings,
            ranked,
        } = launch;
        let plan = StoredStart {
            launch: StoredLaunch {
                prompt: prompt.clone(),
                model: model.clone(),
                args: args.clone(),
                fork: fork.clone(),
                issue: issue.as_ref().map(|issue| issue.url.clone()),
                run: run.clone(),
                env: env.clone(),
                now: *now,
                here: *here,
                replace: *replace,
                agent_settings: agent_settings.clone(),
                ranked: *ranked,
            },
            pr: pr.clone(),
        };
        Self {
            fields: PlannedFields {
                agent: agent.clone(),
                mode: mode.clone(),
                issue_title: issue.as_ref().map(|issue| issue.title.clone()),
            },
            plan,
            narrowing: shoal_store::narrowings::narrowing_keys(narrowing),
            issue_labels: issue
                .as_ref()
                .map_or_else(Vec::new, |issue| issue.labels.clone()),
            source: source.as_ref().map(StoredSource::of),
        }
    }

    /// Refuses a narrowing that names a key this build lacks.
    pub fn start(self) -> anyhow::Result<QueuedStart> {
        let Self {
            fields:
                PlannedFields {
                    agent,
                    mode,
                    issue_title,
                },
            plan: StoredStart { launch, pr },
            narrowing,
            issue_labels,
            source,
        } = self;
        let StoredLaunch {
            prompt,
            model,
            args,
            fork,
            issue,
            run,
            env,
            now,
            here,
            replace,
            agent_settings,
            ranked,
        } = launch;
        let issue = match issue {
            Some(url) => Some(LaunchIssue {
                url,
                title: issue_title.context("the launch's issue has no title")?,
                labels: issue_labels,
            }),
            None => None,
        };
        let launch = QueuedLaunch {
            agent,
            prompt,
            mode,
            narrowing: shoal_store::narrowings::assigned(narrowing)?,
            model,
            args,
            fork,
            issue,
            run,
            env,
            now,
            here,
            replace,
            source: source.map(StoredSource::source),
            agent_settings,
            ranked,
        };
        Ok(QueuedStart { launch, pr })
    }
}

pub struct PlannedFields {
    pub agent: Agent,
    pub mode: Option<ModeName>,
    pub issue_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannedItem {
    Url(ItemRef),
    PrNumber(u64),
}

impl StoredStart {
    pub fn issue(&self) -> Option<&ItemRef> {
        self.launch.issue.as_ref()
    }

    pub fn items(&self) -> Vec<PlannedItem> {
        let pr = self.pr.clone().map(|pr| match pr {
            ItemInput::Url(url) => PlannedItem::Url(url),
            ItemInput::Number(number) => PlannedItem::PrNumber(number),
        });
        (self.launch.issue.clone().map(PlannedItem::Url).into_iter())
            .chain(pr)
            .collect()
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredStart {
    launch: StoredLaunch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pr: Option<ItemInput>,
}

impl StoredStart {
    pub fn model(&self) -> Option<&str> {
        self.launch.model.model.as_deref()
    }

    pub fn ranked(&self) -> bool {
        self.launch.ranked
    }

    pub fn agent_settings(&self) -> &SpaceAgentSettings {
        &self.launch.agent_settings
    }

    pub fn forks(&self) -> bool {
        self.launch.fork.is_some()
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct StoredLaunch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt: Option<String>,
    #[serde(default, skip_serializing_if = "ModelChoice::is_empty")]
    model: ModelChoice,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fork: Option<AgentSessionId>,
    /// The row's columns hold its title and labels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issue: Option<ItemRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<ItemRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    now: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    here: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    replace: bool,
    #[serde(default, skip_serializing_if = "SpaceAgentSettings::is_empty")]
    agent_settings: SpaceAgentSettings,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ranked: bool,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StoredSource {
    Manual,
    Trigger { name: String, firing: FiringId },
}

impl StoredSource {
    pub fn of(source: &LaunchSource) -> Self {
        match source.clone() {
            LaunchSource::Manual => Self::Manual,
            LaunchSource::Trigger { name, firing } => Self::Trigger { name, firing },
        }
    }

    pub fn firing(&self) -> Option<&FiringId> {
        match self {
            Self::Manual => None,
            Self::Trigger { firing, .. } => Some(firing),
        }
    }

    pub fn source(self) -> LaunchSource {
        match self {
            Self::Manual => LaunchSource::Manual,
            Self::Trigger { name, firing } => LaunchSource::Trigger { name, firing },
        }
    }
}

#[cfg(test)]
pub(super) mod tests;

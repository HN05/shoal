//! How a launch keeps the start it plans, in the agent queue's record and
//! a failed launch's alike: its agent, mode and issue title,
//! its permissions, source and issue labels, and the rest as a
//! [`StoredStart`].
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

/// What a launch plans, as the queue's record and a failed launch's record
/// keep it.
pub struct Planned {
    pub fields: PlannedFields,
    pub plan: StoredStart,
    /// Each key its `--permission` narrowing sets, with its value.
    pub narrowing: BTreeMap<String, String>,
    pub issue_labels: Vec<String>,
    pub source: Option<StoredSource>,
}

impl Planned {
    /// What `start` plans.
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

    /// The start it plans; refused when its narrowing names a key this
    /// build lacks or its issue has no title.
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

/// What a launch plans that its record keeps beside its plan.
pub struct PlannedFields {
    pub agent: Agent,
    pub mode: Option<ModeName>,
    pub issue_title: Option<String>,
}

/// The issue or PR a queued launch starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannedItem {
    Url(ItemRef),
    /// A PR of the launch's repository, by its number.
    PrNumber(u64),
}

impl StoredStart {
    /// The issue the launch starts on, if any.
    pub fn issue(&self) -> Option<&ItemRef> {
        self.launch.issue.as_ref()
    }

    /// The issue the launch starts on, and its PR.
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

/// What a launch keeps of the start it plans.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredStart {
    launch: StoredLaunch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pr: Option<ItemInput>,
}

impl StoredStart {
    /// The model the launch asks for over the configured one.
    pub fn model(&self) -> Option<&str> {
        self.launch.model.model.as_deref()
    }

    /// Whether the queue chooses the launch's agent from the space's agent
    /// tiers.
    pub fn ranked(&self) -> bool {
        self.launch.ranked
    }

    /// The agent settings the start gives its space.
    pub fn agent_settings(&self) -> &SpaceAgentSettings {
        &self.launch.agent_settings
    }

    /// Whether it forks a session, which only its agent's harness resumes.
    pub fn forks(&self) -> bool {
        self.launch.fork.is_some()
    }
}

/// What a launch keeps of its [`QueuedLaunch`].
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
    /// The URL of the issue it works on, whose title and labels the row's
    /// columns hold.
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

/// What a launch keeps of its [`LaunchSource`].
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

    /// The firing a trigger's launch came from.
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

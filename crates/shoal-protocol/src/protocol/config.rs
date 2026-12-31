use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{Forwarding, Target};
use crate::space_names::SpaceSelector;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigMethod {
    EditLabels {
        target: crate::labels::EditTarget,
        change: crate::labels::Change,
        space: Option<SpaceSelector>,
        directory: Option<std::path::PathBuf>,
    },
    /// The config file the repository of the space `space` tracks, as
    /// TOML, which a machine without that repository reads a child's modes
    /// under. Answers with [`super::Body::TrackedConfig`].
    TrackedConfig { space: SpaceSelector },
    /// The repository layer of the target's config, for the CLI to resolve
    /// against the global config it reads at launch.
    LayeredConfig { target: ConfigTarget },
    /// The value of `key` for the space `space`, which a process there
    /// cannot read itself. Answers with [`super::Body::ConfigValue`].
    ConfigValue {
        space: SpaceSelector,
        key: crate::config::value::ValueKey,
    },
    /// What Shoal can do with the sessions of `agent` under the settings of
    /// the space `space`. Answers with [`super::Body::AgentAbilities`].
    AgentAbilities {
        space: SpaceSelector,
        agent: crate::agent::Agent,
    },
    /// What `name` runs under the target's settings. Answers with
    /// [`super::Body::NamedCommand`].
    NamedCommand { target: ConfigTarget, name: String },
    /// The commands the target's settings configure. Answers with
    /// [`super::Body::CommandDefinitions`].
    Commands { target: ConfigTarget },
    /// Every setting of the target with its layer. Answers with
    /// [`super::Body::ConfigReport`].
    Report { target: ConfigTarget },
    /// Where the target's repository layers live, which the caller checks
    /// itself. Answers with [`super::Body::ConfigFiles`].
    ConfigFiles { target: ConfigTarget },
    /// The demos the settings of the space `space` configure. Answers with
    /// [`super::Body::ConfiguredDemos`].
    Demos { space: SpaceSelector },
    /// The agents the target's settings know whose programs `search_path`,
    /// the caller's, holds. Answers with [`super::Body::InstalledAgents`].
    InstalledAgents {
        target: ConfigTarget,
        search_path: String,
    },
}

impl ConfigMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::TrackedConfig { .. }
            | Self::LayeredConfig { .. }
            | Self::AgentAbilities { .. }
            | Self::NamedCommand { .. }
            | Self::Commands { .. }
            | Self::Report { .. }
            | Self::ConfigFiles { .. }
            | Self::Demos { .. }
            | Self::InstalledAgents { .. } => true,
            Self::ConfigValue { .. } | Self::EditLabels { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::EditLabels { .. } => false,
            Self::TrackedConfig { .. }
            | Self::LayeredConfig { .. }
            | Self::ConfigValue { .. }
            | Self::AgentAbilities { .. }
            | Self::NamedCommand { .. }
            | Self::Commands { .. }
            | Self::Report { .. }
            | Self::ConfigFiles { .. }
            | Self::Demos { .. }
            | Self::InstalledAgents { .. } => true,
        }
    }
}

impl ConfigMethod {
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::TrackedConfig { .. }
            | Self::LayeredConfig { .. }
            | Self::AgentAbilities { .. }
            | Self::NamedCommand { .. }
            | Self::Commands { .. }
            | Self::Report { .. }
            | Self::Demos { .. }
            | Self::InstalledAgents { .. } => Forwarding::Online,
            // Asked by a process of this machine, whose daemon reads it.
            Self::ConfigValue { .. } => Forwarding::Never,
            // The caller reads the files on its own machine.
            Self::ConfigFiles { .. } | Self::EditLabels { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::EditLabels { .. } => None,
            Self::TrackedConfig { space }
            | Self::ConfigValue { space, .. }
            | Self::AgentAbilities { space, .. }
            | Self::Demos { space } => Some(Target::Space(space)),
            Self::LayeredConfig { target }
            | Self::InstalledAgents { target, .. }
            | Self::NamedCommand { target, .. }
            | Self::Commands { target }
            | Self::Report { target }
            | Self::ConfigFiles { target } => match target {
                ConfigTarget::Space(space) => Some(Target::Space(space)),
                ConfigTarget::Repository(_) | ConfigTarget::Global => None,
            },
        }
    }
}

/// Whose repository config: a space's, a workspace's worktree file under
/// the saved config or a chat's repository's; the registered checkout's
/// before a workspace exists; or none, for the global config alone.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigTarget {
    Space(crate::space_names::SpaceSelector),
    Repository(crate::repository::Selector),
    Global,
}

impl ConfigTarget {
    /// The config of `space`. The user, whom no request takes as a space, has
    /// the config of the repository they act in.
    pub fn space(space: &crate::model::Space) -> Self {
        match space.id.is_root() {
            true => Self::repository_of(space),
            false => Self::Space(crate::space_names::SpaceSelector::id(&space.id)),
        }
    }

    /// The config of the repository `space` has, without the space's own.
    pub fn repository_of(space: &crate::model::Space) -> Self {
        match space.repository_id() {
            Some(id) => Self::Repository(id.clone().into()),
            None => Self::Global,
        }
    }
}

/// A target's repository config layers as the daemon read them. The
/// protocol carries them without reading them; `shoal-core` parses them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct RepositoryLayers(serde_json::Value);

impl RepositoryLayers {
    pub fn of(layers: &impl Serialize) -> Result<Self> {
        Ok(Self(serde_json::to_value(layers)?))
    }

    pub fn read<L: DeserializeOwned>(self) -> Result<L> {
        Ok(serde_json::from_value(self.0)?)
    }
}

#[cfg(test)]
mod tests;

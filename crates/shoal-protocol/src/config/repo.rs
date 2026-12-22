use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_states::states;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfigLayer {
    BuiltInDefault,
    SharedConfig,
    GlobalConfig,
    WorktreeFile,
    SharedRepository,
    LocalConfig,
}

impl ConfigLayer {
    pub fn is_repository(self) -> bool {
        matches!(
            self,
            Self::WorktreeFile | Self::SharedRepository | Self::LocalConfig
        )
    }
}

impl std::fmt::Display for ConfigLayer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::BuiltInDefault => "built-in default",
            Self::SharedConfig => "shared config",
            Self::GlobalConfig => "global config",
            Self::WorktreeFile => "worktree file",
            Self::SharedRepository => "shared repository config",
            Self::LocalConfig => "local config",
        })
    }
}

states!(
    #[derive(Default)]
    ConflictPolicy: ValueEnum {
        Auto => "auto",
        #[default]
        Suggest => "suggest",
    }
);

states!(
    #[derive(Default)]
    Lifetime {
        #[default]
        Lease => "lease",
        Workspace => "workspace",
    }
);

#[derive(Debug, Default, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PortDefinition {
    pub requires_approval: bool,
    pub approval_lifetime: Lifetime,
    pub port: Option<u16>,
    pub env: Option<String>,
    pub reason: Option<String>,
    pub on_conflict: Option<ConflictPolicy>,
}

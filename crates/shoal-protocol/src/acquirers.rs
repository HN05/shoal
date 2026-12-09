use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

shoal_states::states!(
    AcquirerKind {
        User => "user",
        Agent => "agent",
        Demo => "demo",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Acquirer {
    User,
    Agent { space_id: SpaceId },
    Demo { execution_id: ExecutionId },
}

impl Acquirer {
    pub fn from_parts(kind: AcquirerKind, id: String) -> Result<Self> {
        Ok(match kind {
            AcquirerKind::User if id == SpaceId::ROOT => Self::User,
            AcquirerKind::User => bail!("a lease the user acquired names space {id}"),
            AcquirerKind::Agent => Self::Agent {
                space_id: id.into(),
            },
            AcquirerKind::Demo => Self::Demo {
                execution_id: id.into(),
            },
        })
    }

    pub fn id(&self) -> &str {
        match self {
            Self::User => SpaceId::ROOT,
            Self::Agent { space_id } => space_id.as_str(),
            Self::Demo { execution_id } => execution_id.as_str(),
        }
    }

    pub fn kind(&self) -> AcquirerKind {
        match self {
            Self::User => AcquirerKind::User,
            Self::Agent { .. } => AcquirerKind::Agent,
            Self::Demo { .. } => AcquirerKind::Demo,
        }
    }

    pub fn agent_space(&self) -> Option<&SpaceId> {
        match self {
            Self::Agent { space_id } => Some(space_id),
            _ => None,
        }
    }

    pub fn renewed_by(&self, requested: &Acquirer) -> Acquirer {
        match requested {
            Self::User => Self::User,
            _ => self.clone(),
        }
    }
}

#[cfg(test)]
mod tests;

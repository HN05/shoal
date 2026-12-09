use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_selectors::Selector;

use crate::{forge::items::reference::ItemRef, space_names::SpaceName};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Registration {
    pub url: crate::forge::items::reference::ItemRef,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<Worker>,
}

shoal_states::states!(
    #[derive(Default)]
    Claim {
        #[default]
        Sole => "sole",
        Shared => "shared",
    }
);

impl Claim {
    pub fn is_sole(&self) -> bool {
        *self == Self::Sole
    }

    pub fn confirmed(yes: bool) -> Self {
        match yes {
            true => Self::Shared,
            false => Self::Sole,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Worker {
    pub id: SpaceId,
    pub number: Option<SpaceNumber>,
    pub name: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prs: Vec<ItemRef>,
}

impl fmt::Display for Worker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("space ")?;
        if let Some(number) = self.number {
            write!(f, "{} ", Selector::from(number))?;
        }
        write!(f, "\"{}\"", self.name)?;
        if let Some(machine) = &self.machine {
            write!(f, " on {machine}")?;
        }
        match self.prs.as_slice() {
            [] => Ok(()),
            prs => {
                let prs: Vec<_> = prs.iter().map(ItemRef::to_string).collect();
                write!(f, " (PR {})", prs.join(", "))
            }
        }
    }
}

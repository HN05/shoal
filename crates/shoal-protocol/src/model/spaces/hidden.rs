//! The one rule that decides whether a list shows a space, by its `hidden`
//! property, as [Hidden spaces](../../../../../docs/design/spaces.md#hidden-spaces)
//! says.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{RepositoryPart, Space};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HiddenSpaces {
    #[default]
    Left,
    Shown,
}

impl HiddenSpaces {
    pub fn shown_if(shown: bool) -> Self {
        match shown {
            true => Self::Shown,
            false => Self::Left,
        }
    }

    pub fn is_left(&self) -> bool {
        *self == Self::Left
    }

    pub fn shows(self, hidden: bool) -> bool {
        !hidden || self == Self::Shown
    }

    pub fn retain<W: RepositoryPart>(self, spaces: &mut Vec<Space<W>>) {
        spaces.retain(|space| self.shows(space.hidden));
    }
}

#[cfg(test)]
mod tests;

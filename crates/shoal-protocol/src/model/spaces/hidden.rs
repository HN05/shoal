//! The one rule that decides whether a list shows a space, by its `hidden`
//! property, as [Hidden spaces](../../../../../docs/design/spaces.md#hidden-spaces)
//! says.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{RepositoryPart, Space};

/// Whether a list, the inbox or a picker shows the hidden spaces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HiddenSpaces {
    /// Leave them out, as every list does unless asked.
    #[default]
    Left,
    /// Show them with the others, as `shoal list --hidden` does.
    Shown,
}

impl HiddenSpaces {
    /// Shown when `shown`, else left out.
    pub fn shown_if(shown: bool) -> Self {
        match shown {
            true => Self::Shown,
            false => Self::Left,
        }
    }

    /// Whether this leaves hidden spaces out, as a request leaves unsaid.
    pub fn is_left(&self) -> bool {
        *self == Self::Left
    }

    /// Whether a list shows a space whose `hidden` property is `hidden`.
    pub fn shows(self, hidden: bool) -> bool {
        !hidden || self == Self::Shown
    }

    /// Keep only the `spaces` a list showing this shows.
    pub fn retain<W: RepositoryPart>(self, spaces: &mut Vec<Space<W>>) {
        spaces.retain(|space| self.shows(space.hidden));
    }
}

#[cfg(test)]
mod tests;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{forge::items::item::Item, time::UnixTime};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpenItems {
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl OpenItems {
    pub fn read(items: Vec<Item>, at: UnixTime) -> Self {
        Self {
            items,
            read_at: Some(at),
            error: None,
        }
    }

    pub fn failed(self, error: String) -> Self {
        Self {
            error: Some(error),
            ..self
        }
    }
}

#[cfg(test)]
mod tests;

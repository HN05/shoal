use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Launch;
use crate::sessions::HostName;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Terminal {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub here: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focus: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attended: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shows: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_place: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<HostName>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attaching: Vec<HostName>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "attach", rename_all = "snake_case")]
pub enum Attach {
    Here,
    Beside { focused: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placing {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<Attach>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elsewhere: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub here: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_this_machine: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unplaceable: Option<String>,
}

impl Placing {
    pub fn apply(&self, launch: &mut Launch) {
        launch.here |= self.here;
        launch.needs_this_machine |= self.needs_this_machine;
        launch.now |= self.now;
        launch.unplaceable = self.unplaceable.clone();
    }
}

#[cfg(test)]
mod tests;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reviewer {
    pub name: String,
    pub display_name: String,
    pub team: bool,
}

impl Reviewer {
    pub fn user(name: impl Into<String>, display_name: Option<&str>) -> Self {
        Self {
            name: name.into(),
            display_name: display_name.unwrap_or_default().to_owned(),
            team: false,
        }
    }

    pub fn team(owner: &str, team: &str, display_name: Option<&str>) -> Self {
        Self {
            name: format!("{owner}/{team}"),
            display_name: display_name.unwrap_or_default().to_owned(),
            team: true,
        }
    }
}

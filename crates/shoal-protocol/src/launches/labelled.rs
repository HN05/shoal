use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::modes::ModeName;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LabelledMode {
    Called(ModeName),
    Several(SeveralModes),
    Unlabelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SeveralModes {
    pub item: String,
    pub modes: Vec<(ModeName, String)>,
}

impl std::fmt::Display for SeveralModes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let modes: Vec<_> = (self.modes.iter())
            .map(|(mode, label)| format!("{mode} (label {label})"))
            .collect();
        write!(
            f,
            "{}: its labels call for modes {}; name the mode or drop all but one label",
            self.item,
            modes.join(" and ")
        )
    }
}

impl std::error::Error for SeveralModes {}

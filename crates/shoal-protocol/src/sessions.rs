//! Generic code stores and passes a place's record; only the named host
//! reads its group, place and data.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::processes::Identity;

states!(
    /// The variants keep the order in which hosts claim a terminal.
    HostName: ValueEnum {
        Herdr => "herdr",
        Rex => "rex",
        Zmx => "zmx",
        Tmux => "tmux",
        Zellij => "zellij",
        Terminal => "terminal",
    }
);

impl std::str::FromStr for HostName {
    type Err = anyhow::Error;

    fn from_str(name: &str) -> anyhow::Result<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|host| host.as_str() == name)
            .ok_or_else(|| anyhow::anyhow!("unknown terminal host {name}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Origin {
    pub host: HostName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub data: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owned: bool,
    /// What tells the place apart from a later one under the same ID, for a
    /// host that reuses IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nested: Option<Box<Origin>>,
}

impl Origin {
    pub fn created(host: HostName, place: String) -> Self {
        Self {
            host,
            group: None,
            place: Some(place),
            data: BTreeMap::new(),
            owned: true,
            instance: None,
            nested: None,
        }
    }

    pub fn id(&self) -> &str {
        self.place.as_deref().unwrap_or_default()
    }

    /// Where the work in the place runs, which takes the keys Shoal types
    /// for it: the session nested in it, which takes them whether or not
    /// the place still shows it, else the place itself.
    pub fn into_typed(self) -> Origin {
        match self.nested {
            Some(nested) => *nested,
            None => self,
        }
    }

    pub fn with_nested(&self) -> impl Iterator<Item = &Origin> {
        std::iter::once(self).chain(self.nested.as_deref())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaceOwnership {
    Space,
    Elsewhere,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaceClose {
    Closed,
    OwnedElsewhere,
    HostCloses,
    NotRecorded,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct PlaceWatch {
    pub host: HostName,
    /// The server of the host the place is on, as its record names it, since
    /// servers number places alike.
    pub server: String,
    pub place: String,
    pub instance: Option<String>,
    pub kept_at: Option<String>,
    pub env: BTreeMap<String, String>,
    pub watcher: Identity,
}

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TerminalSession {
    pub name: String,
    pub agent: Option<crate::agent::Agent>,
    /// Terminals attached to the session; a host that cannot count them
    /// gives one while it shows the session.
    pub clients: u32,
}

impl TerminalSession {
    pub fn label(&self) -> String {
        let mut label = self.name.clone();
        if let Some(agent) = &self.agent {
            label.push_str(&format!("  {agent}"));
        }
        if self.clients > 0 {
            label.push_str("  attached");
        }
        label
    }
}

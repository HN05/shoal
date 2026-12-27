use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    ai::{Agent, Agents},
    config::options::{Merge, Options},
};

macro_rules! agent_options {
    ($($(#[$attr:meta])* $field:ident: $ty:ty,)*) => {
        #[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
        #[serde(default, deny_unknown_fields)]
        #[options(resolved = Self)]
        pub(crate) struct Profile {
            #[option(labels)]
            #[serde(skip_serializing_if="shoal_protocol::labels::Labels::is_empty")]
            pub(crate) labels: shoal_protocol::labels::Labels,
            pub(crate) family: Option<shoal_protocol::agent_tiers::AgentFamily>,
            $($(#[$attr])* pub(crate) $field: $ty,)*
        }

        #[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
        #[serde(default, deny_unknown_fields)]
        #[options(resolved = AgentSettings)]
        pub struct AgentConfig {
            #[serde(deserialize_with = "crate::agent::configured")]
            pub default: Option<crate::agent::Agent>,
            #[option(default = crate::config::RunLimit::Dynamic)]
            pub max_heavy_running: Option<crate::config::RunLimit>,
            #[option(default = vec!["/tmp".into()])]
            pub(crate) dirs: Option<Vec<String>>,
            pub git_profile: Option<String>,
            #[option(default = shoal_protocol::agent_tiers::AgentTiers::default())]
            pub ranking: Option<shoal_protocol::agent_tiers::AgentTiers>,
            #[option(default = shoal_protocol::agent_tiers::ProfileSwitch::Any)]
            pub switch: Option<shoal_protocol::agent_tiers::ProfileSwitch>,
            #[option(default = crate::agent_tiers::DEFAULT_SWITCH_AFTER_MINUTES)]
            pub switch_after_minutes: Option<u64>,
            #[option(named_sections)]
            pub(crate) profiles: BTreeMap<String, Profile>,
            $($(#[$attr])* pub(crate) $field: $ty,)*
        }

        impl AgentConfig {
            pub(crate) fn contains_option(key: &str) -> bool {
                matches!(key, "default" | "dirs" | "git_profile" | "max_heavy_running" | "profiles" | "ranking" | "switch" | "switch_after_minutes" $(| stringify!($field))*)
            }
        }

        impl Profile {
            fn describe(&self) -> Agent {
                Agent { family: self.family.clone(), $($field: self.$field.to_owned(),)* }
            }
        }

        impl AgentSettings {
            pub(crate) fn describe(&self) -> Agents {
                Agents {
                    defaults: Agent { family: None, $($field: self.$field.to_owned(),)* },
                    profiles: describe(&self.profiles),
                }
            }
        }
    };
}

crate::ai::profile_fields!(agent_options);

fn describe(profiles: &BTreeMap<String, Profile>) -> BTreeMap<String, Agent> {
    profiles
        .iter()
        .map(|(name, profile)| (name.clone(), profile.describe()))
        .collect()
}

impl AgentConfig {
    fn layered<'a>(layers: impl IntoIterator<Item = &'a Self>) -> anyhow::Result<Agents> {
        let mut merged = Self::built_in();
        for layer in layers {
            merged.merge(layer.clone(), Merge::SameLevel);
        }
        Ok(merged.resolve("agents")?.describe())
    }

    pub(crate) fn validate(&self) -> anyhow::Result<()> {
        if let Some(ranking) = &self.ranking {
            crate::config_error::at(&["agents", "ranking"], ranking.validate())?;
        }
        crate::ai::validate::layer(&Self::layered([self])?)
    }

    pub(super) fn fill_reference_targets(&mut self) {
        for (name, command) in crate::ai::default_commands() {
            let base = self.base.as_ref().filter(|base| **base != name);
            let profile = self.profiles.entry(name).or_default();
            if profile.command.is_some() || profile.base.is_some() {
                continue;
            }
            if let Some(base) = base {
                profile.base = Some(base.clone());
            } else {
                profile.command = Some(self.command.clone().unwrap_or(command));
            }
        }
    }

    pub(super) fn add_launchers<'a>(
        &mut self,
        layers: impl Iterator<Item = &'a Self>,
    ) -> anyhow::Result<()> {
        let configured = Self::layered(layers)?;
        if configured.defaults.command.is_some() {
            return Ok(());
        }
        for (name, command) in crate::ai::default_commands() {
            if configured.base(&name).is_none() {
                self.profiles.entry(name).or_default().command = Some(command);
            }
        }
        Ok(())
    }
}

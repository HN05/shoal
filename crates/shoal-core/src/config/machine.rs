use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use shoal_protocol::{apps::store::Entry, keep_awake::KeepAwake};

use super::{
    forges,
    memory_limit::{self, MemoryLimitSetting},
    overload, same_as,
};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Machine {
    #[serde(skip_serializing_if = "shoal_protocol::labels::Labels::is_empty")]
    pub labels: shoal_protocol::labels::Labels,
    #[serde(skip)]
    pub label_sources: shoal_protocol::labels::Sources,
    pub(crate) root_dir: Option<PathBuf>,
    pub auto_update: bool,
    pub(crate) load: overload::Load,
    #[serde(deserialize_with = "KeepAwake::deserialize_named")]
    pub keep_awake: KeepAwake,
    pub availability: shoal_protocol::hub::availability::AvailabilitySetting,
    pub takeover_after_minutes: shoal_protocol::hub::dark::TakeoverAfter,
    pub max_heavy_agents: MachineLimit,
    pub max_jobs: MachineLimit,
    #[serde(skip_serializing_if = "MemoryLimitSetting::follows_load")]
    pub memory_limit: MemoryLimitSetting,
    pub overload: overload::Overload,
    pub proxies: crate::config::proxies::Proxies,
    pub forges: forges::Forges,
    pub git_profiles: crate::config::git_profiles::Git,
    pub simulators: crate::sim::SimConfig,
    pub webhooks: Webhooks,
    pub hub: Hub,
    pub gateway: super::gateway::Gateway,
    pub app_store: AppStore,
    pub containers: Containers,
    pub log: super::daemon_log::DaemonLog,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sources: super::sources::Sources,
    pub skills: super::sources::SkillSettings,
    #[serde(skip)]
    pub(crate) same_as: same_as::References,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            labels: Default::default(),
            label_sources: Default::default(),
            root_dir: None,
            auto_update: true,
            load: Default::default(),
            keep_awake: Default::default(),
            availability: Default::default(),
            takeover_after_minutes: Default::default(),
            max_heavy_agents: Default::default(),
            max_jobs: Default::default(),
            memory_limit: Default::default(),
            overload: Default::default(),
            proxies: Default::default(),
            forges: Default::default(),
            git_profiles: Default::default(),
            simulators: Default::default(),
            webhooks: Default::default(),
            hub: Default::default(),
            gateway: Default::default(),
            app_store: Default::default(),
            containers: Default::default(),
            log: Default::default(),
            sources: Default::default(),
            skills: Default::default(),
            same_as: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MachineLimit {
    #[default]
    Dynamic,
    Fixed(u32),
}

impl MachineLimit {
    /// The cap on the count, none under `dynamic`.
    pub fn fixed(self) -> Option<u32> {
        match self {
            Self::Dynamic => None,
            Self::Fixed(limit) => Some(limit),
        }
    }
}

impl Serialize for MachineLimit {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Dynamic => serializer.serialize_str("dynamic"),
            Self::Fixed(limit) => serializer.serialize_u32(*limit),
        }
    }
}

impl<'de> Deserialize<'de> for MachineLimit {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Count(u32),
            Name(String),
        }

        match Raw::deserialize(deserializer) {
            Ok(Raw::Count(limit)) => Ok(Self::Fixed(limit)),
            Ok(Raw::Name(name)) if name == "dynamic" => Ok(Self::Dynamic),
            _ => Err(serde::de::Error::custom(
                "the limit must be 'dynamic' or a number from 0 up",
            )),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Webhooks {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listen: Option<std::net::SocketAddr>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hub {
    pub enabled: bool,
    pub listen: std::net::SocketAddr,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) url: Option<shoal_protocol::hub::HubUrl>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub connect: Vec<String>,
    pub escalate_after_minutes: u64,
    pub placement: shoal_protocol::placement::Policy,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) forward: std::collections::BTreeMap<
        shoal_protocol::hub::app_servers::PathPrefix,
        std::net::SocketAddr,
    >,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            enabled: false,
            listen: std::net::SocketAddr::from(([127, 0, 0, 1], 7474)),
            url: None,
            connect: Vec::new(),
            escalate_after_minutes: 30,
            placement: Default::default(),
            forward: Default::default(),
        }
    }
}

impl Hub {
    /// The prefix and address of the longest prefix of `forward` that
    /// covers `path`.
    pub fn forwarded(
        &self,
        path: &str,
    ) -> Option<(
        &shoal_protocol::hub::app_servers::PathPrefix,
        std::net::SocketAddr,
    )> {
        (self.forward.iter())
            .filter(|(prefix, _)| prefix.covers(path))
            .max_by_key(|(prefix, _)| prefix.as_str().len())
            .map(|(prefix, address)| (prefix, *address))
    }

    pub fn advertised(&self, bound: std::net::SocketAddr) -> shoal_protocol::hub::HubUrl {
        (self.url.clone()).unwrap_or_else(|| shoal_protocol::hub::HubUrl::of_listener(bound))
    }
}

/// `[machine]` as one file writes it: the keys it sets, with its `same_as`
/// references taken out.
#[derive(Debug, Default, Clone)]
pub(crate) struct Written {
    table: toml::Table,
    same_as: same_as::References,
}

impl Written {
    pub(crate) fn new(table: toml::Table, same_as: same_as::References) -> Self {
        Self { table, same_as }
    }

    /// What this table sets over the defaults, its references not followed.
    pub(crate) fn read(&self) -> Result<Machine> {
        let machine = super::parse::machine_table(&self.table)?;
        Ok(Machine {
            same_as: self.same_as.clone(),
            ..machine
        })
    }

    /// This table over `below`: each key it sets wins, a table merging key
    /// by key with the one below it, and each reference of `below` stays
    /// unless this table sets its key or names another value for it.
    fn over(self, below: Self) -> Result<Self> {
        let same_as = (self.same_as).over(&serde_json::to_value(&self.table)?, below.same_as);
        let mut table = below.table;
        merge_tables(&mut table, self.table);
        Ok(Self { table, same_as })
    }
}

fn merge_tables(base: &mut toml::Table, top: toml::Table) {
    for (key, value) in top {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(below)), toml::Value::Table(above)) => {
                merge_tables(below, above)
            }
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

impl Machine {
    pub fn work_memory_limit(&self) -> memory_limit::InEffect {
        self.memory_limit.in_effect(self.load)
    }

    /// Whether free swap on disk may hold admission's reserve for
    /// mispredictions, rather than RAM, as `load` decides.
    pub fn swap_covers_reserve(&self) -> bool {
        self.load.swap_covers_reserve()
    }

    /// How far memory may run past admission's plan, and for how long,
    /// where `swap_free` bytes of swap on disk are free: what `load` sets,
    /// unless the overload settings override it.
    pub fn overrun_margin(&self, swap_free: u64) -> overload::OverrunMargin {
        (self.overload.memory).overrun_margin(self.load, swap_free)
    }

    /// How far admission may plan the work's memory past the warning
    /// threshold, and for how long, where `swap_free` bytes of swap on disk
    /// are free: the overrun margin where `load` lets admission plan
    /// overruns, and none otherwise.
    pub fn planned_overrun(&self, swap_free: u64) -> overload::OverrunMargin {
        match self.load.plans_overruns() {
            true => self.overrun_margin(swap_free),
            false => overload::OverrunMargin {
                bytes: 0,
                lasts: std::time::Duration::ZERO,
                extends_while_it_helps: false,
            },
        }
    }

    /// The settings of a machine under `load` with nothing else written,
    /// as the queue's replay simulates one.
    pub fn under(load: overload::Load) -> Self {
        let mut machine = Self {
            load,
            ..Self::default()
        };
        (machine.overload).follow_load(load, &toml::Table::new());
        machine
    }

    /// `[machine]` of this machine's own global file over the shared
    /// file's, with each `same_as` reference followed and the overload
    /// thresholds the files leave out following `load`.
    pub(crate) fn layered(shared: Written, own: Written) -> Result<Self> {
        use shoal_protocol::{
            config::repo::ConfigLayer,
            labels::{Source, Sources},
        };
        let mut sources = Sources::default();
        for (written, layer) in [
            (&own, ConfigLayer::GlobalConfig),
            (&shared, ConfigLayer::SharedConfig),
        ] {
            if written.table.contains_key("labels") {
                sources.extend(&written.read()?.labels, Source::Config(layer));
            }
        }
        let written = own.over(shared)?;
        let mut machine = written.read()?;
        let overload = written
            .table
            .get("overload")
            .and_then(toml::Value::as_table);
        (machine.overload).follow_load(machine.load, overload.unwrap_or(&toml::Table::new()));
        machine.follow_references()?;
        machine.labels.extend(sources.0.keys().cloned());
        machine.label_sources = sources;
        Ok(machine)
    }

    fn follow_references(&mut self) -> Result<()> {
        let mut layers = [std::mem::take(self)];
        same_as::follow(
            &mut layers,
            |machine| &machine.same_as,
            |layers| Ok(serde_json::to_value(&layers[0])?),
            "machine",
        )?;
        let [machine] = layers;
        *self = machine;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppStore {
    pub max_entry_mib: u64,
    pub max_app_mib: u64,
}

impl AppStore {
    pub fn max_entry_bytes(&self) -> u64 {
        self.max_entry_mib << 20
    }

    pub fn max_app_bytes(&self) -> u64 {
        self.max_app_mib << 20
    }

    pub(crate) fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            (1..=Entry::MOST_MIB).contains(&self.max_entry_mib),
            "machine.app_store.max_entry_mib must be between 1 and {}",
            Entry::MOST_MIB
        );
        anyhow::ensure!(
            self.max_app_mib >= self.max_entry_mib,
            "machine.app_store.max_app_mib must be at least max_entry_mib"
        );
        Ok(())
    }
}

impl Default for AppStore {
    fn default() -> Self {
        Self {
            max_entry_mib: 16,
            max_app_mib: 256,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Containers {
    pub runtime: Option<shoal_protocol::containers::ContainerRuntime>,
}

#[cfg(test)]
mod tests;

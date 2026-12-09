use crate::config::repo::Lifetime;
use crate::space_names::SpaceName;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

use crate::validate;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    #[serde(default)]
    pub requires_approval: bool,
    #[serde(default)]
    pub approval_lifetime: Lifetime,
    pub device: String,
    /// Empty selects the latest available compatible iOS runtime.
    #[serde(default)]
    pub runtime: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SimConfig {
    pub max_booted: usize,
    pub max_devices: usize,
    pub idle_seconds: u64,
    pub allow_any: bool,
    pub default: Option<String>,
    pub profiles: BTreeMap<String, Profile>,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            max_booted: 2,
            max_devices: 4,
            idle_seconds: 120,
            allow_any: false,
            default: None,
            profiles: BTreeMap::new(),
        }
    }
}

impl SimConfig {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.max_booted > 0
                && self.max_booted <= 64
                && self.max_devices >= self.max_booted
                && self.max_devices <= 256,
            "machine.simulators limits require 1 <= max_booted <= 64 and max_booted <= max_devices <= 256"
        );
        ensure!(
            self.idle_seconds <= 86400,
            "machine.simulators.idle_seconds must be at most 86400"
        );
        if let Some(name) = &self.default {
            ensure!(
                self.profiles.contains_key(name),
                "unknown default simulator profile: {name}"
            );
        }
        for (name, profile) in &self.profiles {
            validate::name("simulator profile", name)?;
            ensure!(
                !profile.device.is_empty(),
                "simulator profile {name} requires a device"
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct SimRequest {
    /// Client-generated UUID that makes clean requests idempotent and auditable.
    pub request_id: String,
    pub clean: bool,
    pub name: String,
    pub profile: Option<String>,
    pub device: Option<String>,
    pub runtime: Option<String>,
    pub reason: Option<String>,
    #[serde(default)]
    pub queue: bool,
}

impl SimRequest {
    pub fn new(name: String) -> Self {
        Self {
            request_id: uuid::Uuid::new_v4().to_string(),
            clean: false,
            name,
            profile: None,
            device: None,
            runtime: None,
            reason: None,
            queue: false,
        }
    }
}

states!(SimulatorState {
    Creating => "creating",
    Booting => "booting",
    Leased => "leased",
    Idle => "idle",
    Failed => "failed",
});

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Simulator {
    pub id: String,
    pub udid: Option<String>,
    pub device: String,
    pub runtime: String,
    pub workspace_id: Option<SpaceId>,
    pub last_workspace_id: Option<SpaceId>,
    pub lease_name: Option<String>,
    pub reason: Option<String>,
    pub state: SimulatorState,
    pub last_used: crate::time::UnixTime,
    pub error: Option<String>,
    #[serde(default)]
    pub installed_apps: Option<usize>,
    pub acquirer: crate::acquirers::Acquirer,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SimulatorCatalog {
    pub device_types: Vec<DeviceType>,
    pub runtimes: Vec<Runtime>,
    pub policy: SimConfig,
    pub preferred: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inventory_error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SimulatorOverview {
    pub simulators: Vec<Simulator>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct DeviceType {
    pub identifier: String,
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Runtime {
    pub identifier: String,
    pub name: String,
    pub is_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing)]
    pub supported_device_types: Option<Vec<DeviceType>>,
}

impl Runtime {
    pub fn supports(&self, device: &DeviceType) -> bool {
        self.supported_device_types
            .as_ref()
            .is_none_or(|types| types.iter().any(|d| d.identifier == device.identifier))
    }

    pub fn ios_version(&self) -> Option<Vec<u64>> {
        self.identifier
            .strip_prefix("com.apple.CoreSimulator.SimRuntime.iOS-")?;
        self.version
            .as_deref()?
            .split('.')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()
    }
}

states!(CleanRequestStatus {
    Requested => "requested",
    Acquired => "acquired",
    /// No capacity; the same request ID may retry.
    Busy => "busy",
    Failed => "failed",
    Interrupted => "interrupted",
});

states!(CleanAction {
    Create => "create",
    Erase => "erase",
    CreateAfterEviction => "create_after_eviction",
});

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EvictedDevice {
    pub id: String,
    pub udid: Option<String>,
    pub installed_apps: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CleanRequest {
    pub workspace_id: SpaceId,
    pub workspace_name: SpaceName,
    pub repository_id: RepositoryId,
    pub execution_id: Option<ExecutionId>,
    pub requested_at: crate::time::UnixTime,
    pub updated_at: crate::time::UnixTime,
    pub attempts: u64,
    pub request: SimRequest,
    pub status: CleanRequestStatus,
    pub action: Option<CleanAction>,
    pub simulator_id: Option<String>,
    pub udid: Option<String>,
    pub apps_removed: Option<usize>,
    pub erase_completed: bool,
    pub evicted: Vec<EvictedDevice>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct AuditEntry {
    pub id: i64,
    #[serde(flatten)]
    pub request: CleanRequest,
}

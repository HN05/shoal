use super::{CachePlan, OutputTargets};
use crate::hub::Machine;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Request {
    pub machine: Option<String>,
    pub repository: Option<String>,
    #[serde(default)]
    pub requester: u32,
    pub resource: Resource,
    pub confirmed: Option<Plan>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    Outputs(Vec<SpaceId>),
    Caches,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    pub machine: Option<Machine>,
    pub outputs: OutputTargets,
    pub caches: BTreeMap<RepositoryId, CachePlan>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Recovery {
    pub plan: Plan,
    pub cache_estimates: BTreeMap<RepositoryId, u64>,
    pub disks: Vec<Disk>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Disk {
    pub path: PathBuf,
    pub device: Option<u64>,
    pub free_bytes: Option<u64>,
    pub pressure: Pressure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pressure {
    Unknown,
    Disabled,
    Stop,
    Cleanup,
    Warning,
    Reset,
    Clear,
}

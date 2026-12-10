use crate::config::repo::Lifetime;
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{approvals::SecretSpecification, config::value::Value};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct SecretRequest {
    pub reason: Option<String>,
    pub source: Option<SecretSpecification>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretGrant {
    pub name: String,
    pub approval: SecretApproval,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretApproval {
    Approved,
    NotNeededForCaller,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CatalogSecret {
    pub name: String,
    /// Programs that receive the value; empty means the agent's environment.
    pub tools: Vec<String>,
    pub requires_approval: bool,
    pub approval_lifetime: Lifetime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretCatalog {
    pub secrets: Vec<CatalogSecret>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Secret {
    pub value: Value,
    /// Programs that receive the value each time they run; empty gives it to
    /// the agent's environment instead.
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub requires_approval: bool,
    #[serde(default)]
    pub approval_lifetime: Lifetime,
}

pub type Secrets = BTreeMap<String, Secret>;

//! Secrets: what a repository configures, and access to the ones that need
//! approval.
use crate::config::repo::Lifetime;
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{approvals::SecretSpecification, config::value::Value};

/// A request to fetch a configured secret.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct SecretRequest {
    pub reason: Option<String>,
    /// The source the caller will fetch from, when it was resolved earlier: a
    /// tool launcher serves its agent launch's configuration.
    pub source: Option<SecretSpecification>,
}

/// The caller may fetch the named secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SecretGrant {
    pub name: String,
    /// False when the secret needs no decision for this caller.
    pub approved: bool,
}

/// A configured secret without the command that fetches it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CatalogSecret {
    pub name: String,
    /// Programs that receive the value; empty means the agent's environment.
    pub tools: Vec<String>,
    pub requires_approval: bool,
    pub approval_lifetime: Lifetime,
}

/// The secrets configured for a workspace's agents.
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
    /// Scoped callers fetch it only after the user approves a request.
    #[serde(default)]
    pub requires_approval: bool,
    #[serde(default)]
    pub approval_lifetime: Lifetime,
}

/// Configured secrets keyed by the variable that carries each value.
pub type Secrets = BTreeMap<String, Secret>;

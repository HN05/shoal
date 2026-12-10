pub mod default_branch;
pub mod fork;

use anyhow::Result;
use serde_json::Value;

use crate::{capability, transport::account::Account};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    capability::{Capability, Supports},
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait RepositoryShapes {
    async fn pushable(&self, repo: &ForgeRepo, account: &Account) -> Result<bool>;
}

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Repositories: RepositoryShapes + Supports {
    async fn fork(&self, _repo: &ForgeRepo, _account: &Account) -> Result<String> {
        Err(capability::unsupported(self, Capability::Forks))
    }

    fn default_branch<'a>(&self, value: &'a Value) -> Option<&'a str> {
        value["default_branch"].as_str()
    }
}

#[cfg(test)]
mod tests;

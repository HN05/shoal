//! Terminal sessions Shoal created. Places the user opened stay theirs, even
//! when Shoal runs an agent in them.
pub(crate) mod herdr;
mod locking;
pub(crate) mod rex;
pub(crate) mod tmux;
pub(crate) mod zellij;
pub(crate) mod zmx;

pub use shoal_protocol::sessions::{HostName, Origin, PlaceClose, PlaceOwnership};

use crate::env::Environment;
use anyhow::Result;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use std::{collections::BTreeMap, path::Path, sync::Arc};

#[derive(Debug)]
pub struct Session {
    pub name: String,
    pub space: SpaceId,
}

/// The ownership that must still match when a session is closed. Demo launches
/// have unique IDs even when their host reuses a session name in one workspace.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Space(SpaceId),
    Demo(String),
}

/// Verified closes must exclude ownership replacement in the native namespace.
pub trait Host: Send + Sync {
    fn name(&self) -> HostName;
    fn ensure_installed(&self, env: &Environment) -> Result<()>;
    fn server(&self, _data: &BTreeMap<String, String>) -> String {
        String::new()
    }
    fn sessions<'a>(&'a self, state: &'a Path) -> BoxFuture<'a, Result<Vec<Session>>>;
    fn close<'a>(
        &'a self,
        state: &'a Path,
        place: &'a Origin,
        owner: &'a Owner,
        env: &'a Environment,
    ) -> BoxFuture<'a, Result<()>>;
}

pub trait OriginExt {
    /// What names the server holding the place among its host's servers,
    /// as the host reads its data; empty for a host with one server. Places
    /// of different servers may share an ID.
    fn server(&self) -> String;

    fn same_place(&self, other: &Origin) -> bool;
}

impl OriginExt for Origin {
    fn server(&self) -> String {
        host(self.host)
            .map(|host| host.server(&self.data))
            .unwrap_or_default()
    }

    fn same_place(&self, other: &Origin) -> bool {
        self.host == other.host
            && self.place == other.place
            && self.instance == other.instance
            && self.server() == other.server()
            && match (&self.nested, &other.nested) {
                (Some(nested), Some(other)) => nested.same_place(other),
                (nested, other) => nested.is_none() && other.is_none(),
            }
    }
}

pub fn hosts() -> Vec<Arc<dyn Host>> {
    HostName::ALL.iter().copied().filter_map(host).collect()
}

pub fn ensure_installed(name: HostName, env: &Environment) -> Result<()> {
    host(name).map_or(Ok(()), |host| host.ensure_installed(env))
}

fn host(name: HostName) -> Option<Arc<dyn Host>> {
    match name {
        HostName::Herdr => Some(Arc::new(herdr::Cleanup)),
        HostName::Rex => Some(Arc::new(rex::Cleanup)),
        HostName::Zmx => Some(Arc::new(zmx::Zmx)),
        HostName::Tmux => Some(Arc::new(tmux::Cleanup)),
        HostName::Zellij => Some(Arc::new(zellij::Cleanup)),
        HostName::Terminal => None,
    }
}

#[cfg(test)]
mod tests;

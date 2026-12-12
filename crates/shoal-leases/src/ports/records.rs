use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::model::PortReservation;

shoal_store::stored_record! {
    /// A port a space reserved, which goes with the space.
    pub(crate) PortKind(StoredPort) kind ports {
        const REFERENCES: &'static [Reference<StoredPort>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |port| Some(Key::new(port.workspace_id.as_str())),
            OnRemove::Cascade,
        )];
        const UNIQUE: &'static [Index<StoredPort>] = &[BY_PORT, BY_VARIABLE];
        const INDEXES: &'static [Index<StoredPort>] = &[BY_WORKSPACE];

        fn key(port: &StoredPort) -> Key {
            port_key(&port.workspace_id, &port.name)
        }

        fn space(port: &StoredPort) -> Option<SpaceId> {
            Some(port.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = PortWriter;
    samples = tests::ports();
}

/// The reservation of each port, of which there is one at most.
const BY_PORT: Index<StoredPort> = Index {
    name: "by_port",
    key: |port| Some(Key::new(port.port.to_string())),
};

/// The reservation that exports each variable in a workspace, of which
/// there is one at most.
const BY_VARIABLE: Index<StoredPort> = Index {
    name: "by_variable",
    key: |port| Some(Key::of(&[port.workspace_id.as_str(), &port.env_var])),
};

/// The ports of each workspace.
const BY_WORKSPACE: Index<StoredPort> = Index {
    name: "by_workspace",
    key: |port| Some(Key::new(port.workspace_id.as_str())),
};

/// A reservation as its record keeps it.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPort {
    workspace_id: SpaceId,
    name: String,
    port: u16,
    env_var: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

impl StoredPort {
    fn reservation(&self) -> PortReservation {
        PortReservation {
            workspace_id: self.workspace_id.clone(),
            name: self.name.clone(),
            port: self.port,
            env_var: self.env_var.clone(),
            reason: self.reason.clone(),
        }
    }
}

fn port_key(workspace: &SpaceId, name: &str) -> Key {
    Key::of(&[workspace.as_str(), name])
}

/// The ports `workspace` reserved, or every workspace's for none, by
/// workspace and name.
pub fn ports(state: &State, workspace: Option<&SpaceId>) -> Vec<PortReservation> {
    let mut ports: Vec<PortReservation> = match workspace {
        Some(workspace) => (state.find::<PortKind>(&BY_WORKSPACE, &Key::new(workspace.as_str())))
            .map(StoredPort::reservation)
            .collect(),
        None => (state.all::<PortKind>())
            .map(StoredPort::reservation)
            .collect(),
    };
    ports.sort_by(|a, b| (&a.workspace_id, &a.name).cmp(&(&b.workspace_id, &b.name)));
    ports
}

/// Record `reservation`, or replace the one of its name.
pub(crate) fn put(tx: &Write<'_>, reservation: PortReservation) {
    let PortReservation {
        workspace_id,
        name,
        port,
        env_var,
        reason,
    } = reservation;
    let stored = StoredPort {
        workspace_id,
        name,
        port,
        env_var,
        reason,
    };
    tx.put(&PortWriter::new(), stored);
}

/// Forget every port `workspace` reserved.
pub(crate) fn forget_all(tx: &Write<'_>, workspace: &SpaceId) {
    let keys: Vec<Key> = (tx
        .state()
        .find::<PortKind>(&BY_WORKSPACE, &Key::new(workspace.as_str())))
    .map(|port| port_key(&port.workspace_id, &port.name))
    .collect();
    for key in &keys {
        tx.remove(&PortWriter::new(), key);
    }
}

/// Forget the port `name` of `workspace`; whether it was reserved.
pub(super) fn remove(tx: &Write<'_>, workspace: &SpaceId, name: &str) -> bool {
    tx.remove(&PortWriter::new(), &port_key(workspace, name))
}

#[cfg(test)]
mod tests;

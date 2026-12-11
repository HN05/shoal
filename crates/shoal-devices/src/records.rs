//! The store's records of clients, devices and access tokens, which the
//! subsystem reads and changes through this module.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    devices::{Client, ClientId, Device, DeviceGrant, DeviceName},
    time::UnixTime,
};
use shoal_store::{
    Key, State, Write,
    kinds::{OnRemove, Reference},
};

use crate::tokens::{TagKey, TokenHash};

shoal_store::stored_record! {
    /// A client the user approved.
    pub(crate) ClientKind(StoredClient) kind device_clients {
        fn key(client: &StoredClient) -> Key {
            Key::new(client.id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = ClientWriter;
    samples = tests::clients();
}

shoal_store::stored_record! {
    /// A device, which goes with its client.
    pub(crate) DeviceKind(StoredDevice) kind devices {
        const REFERENCES: &'static [Reference<StoredDevice>] = &[Reference::kind::<ClientKind>(
            "client",
            |device| Some(Key::new(device.client.as_str())),
            OnRemove::Cascade,
        )];

        fn key(device: &StoredDevice) -> Key {
            Key::new(device.id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = DeviceWriter;
    samples = tests::devices();
}

shoal_store::stored_record! {
    /// An access token, by its hash, which goes with its device.
    pub(crate) AccessKind(StoredAccess) kind device_access_tokens {
        const REFERENCES: &'static [Reference<StoredAccess>] = &[Reference::kind::<DeviceKind>(
            "device",
            |access| Some(Key::new(access.device.as_str())),
            OnRemove::Cascade,
        )];

        fn key(access: &StoredAccess) -> Key {
            Key::new(access.hash.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = AccessWriter;
    samples = tests::access_tokens();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredClient {
    pub(crate) id: ClientId,
    pub(crate) approved_by: String,
    pub(crate) approved_at: UnixTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredDevice {
    pub(crate) id: DeviceId,
    pub(crate) client: ClientId,
    pub(crate) account: String,
    pub(crate) grant: DeviceGrant,
    pub(crate) name: DeviceName,
    pub(crate) signed_in_at: UnixTime,
    pub(crate) last_used: UnixTime,
    pub(crate) renewal: StoredRenewal,
}

/// What the store keeps of a device's renewal tokens: the generation and
/// hash of the current one, and the key that tags each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRenewal {
    pub(crate) generation: u64,
    pub(crate) hash: TokenHash,
    pub(crate) key: TagKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredAccess {
    pub(crate) hash: TokenHash,
    pub(crate) device: DeviceId,
    pub(crate) expires_at: UnixTime,
}

impl StoredClient {
    pub(crate) fn client(&self) -> Client {
        Client {
            id: self.id.clone(),
            approved_by: self.approved_by.clone(),
            approved_at: self.approved_at,
        }
    }
}

impl StoredDevice {
    pub(crate) fn device(&self) -> Device {
        Device {
            id: self.id.clone(),
            client: self.client.clone(),
            account: self.account.clone(),
            grant: self.grant,
            name: self.name.clone(),
            signed_in_at: self.signed_in_at,
            last_used: self.last_used,
        }
    }
}

pub(crate) fn client<'a>(state: &'a State, id: &ClientId) -> Option<&'a StoredClient> {
    state.get::<ClientKind>(&Key::new(id.as_str()))
}

pub(crate) fn clients(state: &State) -> impl Iterator<Item = &StoredClient> {
    state.all::<ClientKind>()
}

pub(crate) fn device<'a>(state: &'a State, id: &DeviceId) -> Option<&'a StoredDevice> {
    state.get::<DeviceKind>(&Key::new(id.as_str()))
}

pub(crate) fn devices(state: &State) -> impl Iterator<Item = &StoredDevice> {
    state.all::<DeviceKind>()
}

pub(crate) fn access<'a>(state: &'a State, hash: &TokenHash) -> Option<&'a StoredAccess> {
    state.get::<AccessKind>(&Key::new(hash.as_str()))
}

pub(crate) fn access_tokens(state: &State) -> impl Iterator<Item = &StoredAccess> {
    state.all::<AccessKind>()
}

pub(crate) fn put_client(tx: &Write<'_>, client: StoredClient) {
    tx.put(&ClientWriter::new(), client);
}

pub(crate) fn put_device(tx: &Write<'_>, device: StoredDevice) {
    tx.put(&DeviceWriter::new(), device);
}

pub(crate) fn put_access(tx: &Write<'_>, access: StoredAccess) {
    tx.put(&AccessWriter::new(), access);
}

/// Remove the client `id`, whose devices and their access tokens go with
/// it.
pub(crate) fn remove_client(tx: &Write<'_>, id: &ClientId) {
    tx.remove(&ClientWriter::new(), &Key::new(id.as_str()));
}

/// Remove the device `id`, whose access tokens go with it.
pub(crate) fn remove_device(tx: &Write<'_>, id: &DeviceId) {
    tx.remove(&DeviceWriter::new(), &Key::new(id.as_str()));
}

pub(crate) fn remove_access(tx: &Write<'_>, hash: &TokenHash) {
    tx.remove(&AccessWriter::new(), &Key::new(hash.as_str()));
}

#[cfg(test)]
pub(crate) mod tests;

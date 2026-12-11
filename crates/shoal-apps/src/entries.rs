//! The store's records of app entries. A change applies only from the
//! revision its writer read.
use std::collections::HashSet;

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::config::machine::AppStore;
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::apps::{
    AppName,
    store::{AppScope, ContentType, Entry, EntryKey, KeyPrefix, Revision, Stored, Write},
};
use shoal_store::{Key, State, kinds::Index};

use crate::{
    refusal::{Reason, Refusal},
    time::UnixTime,
};

shoal_store::stored_record! {
    /// An app's entry, with its bytes.
    pub(crate) EntryKind(StoredEntry) kind app_entries {
        const INDEXES: &'static [Index<StoredEntry>] = &[BY_APP, BY_HOLDER];

        fn key(entry: &StoredEntry) -> Key {
            entry_key(&entry.app, entry.scope, &entry.device, &entry.key)
        }
    }
    schema = crate::SCHEMA;
    writer = EntryWriter;
    samples = tests::entries();
}

shoal_store::stored_record! {
    /// The revision the daemon's latest change of its entries took, none
    /// before the first.
    pub(crate) RevisionKind(LatestRevision) kind app_revisions {
        fn key(_: &LatestRevision) -> Key {
            Key::new(LATEST)
        }
    }
    schema = crate::SCHEMA;
    writer = RevisionWriter;
    samples = tests::revisions();
}

/// The key of the one record of [`RevisionKind`].
const LATEST: &str = "latest";

/// The entries of each app, whoever holds them, which the app's limit
/// counts.
const BY_APP: Index<StoredEntry> = Index {
    name: "by_app",
    key: |entry| Some(Key::new(entry.app.as_str())),
};

/// The entries of each app that one holder has.
const BY_HOLDER: Index<StoredEntry> = Index {
    name: "by_holder",
    key: |entry| Some(holder_key(&entry.app, entry.scope, &entry.device)),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredEntry {
    app: AppName,
    scope: AppScope,
    /// The device whose own entry it is, as the daemon that keeps the
    /// devices holds it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    device: String,
    key: EntryKey,
    content_type: ContentType,
    revision: Revision,
    updated_at: UnixTime,
    #[serde(with = "serde_bytes")]
    #[schemars(with = "Vec<u8>")]
    bytes: Vec<u8>,
}

impl StoredEntry {
    fn entry(&self) -> Entry {
        Entry {
            key: self.key.clone(),
            content_type: self.content_type.clone(),
            revision: self.revision,
            size: self.bytes.len() as u64,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct LatestRevision {
    revision: Revision,
}

/// The key of the entry `key` of `app` in `scope` that `device` holds.
fn entry_key(app: &AppName, scope: AppScope, device: &str, key: &EntryKey) -> Key {
    Key::of(&[app.as_str(), scope.as_str(), device, key.as_str()])
}

/// The key [`BY_HOLDER`] maps the entries of `app` in `scope` that
/// `device` holds to.
fn holder_key(app: &AppName, scope: AppScope, device: &str) -> Key {
    Key::of(&[app.as_str(), scope.as_str(), device])
}

/// Whose entries a request reads or changes on this daemon.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Holder {
    /// Every machine and device of the user's.
    Shared,
    /// This machine's own.
    Own,
    /// A device's own, which the daemon that keeps the devices holds.
    Device(DeviceId),
}

impl Holder {
    /// Whose entries in `scope` this daemon's caller reaches: the device
    /// `device` it is, else this machine's own caller.
    pub fn of(scope: AppScope, device: Option<&DeviceId>) -> Self {
        match (scope, device) {
            (AppScope::Shared, _) => Self::Shared,
            (AppScope::Device, None) => Self::Own,
            (AppScope::Device, Some(device)) => Self::Device(device.clone()),
        }
    }

    /// The scope and device of its entries.
    fn place(&self) -> (AppScope, &str) {
        match self {
            Self::Shared => (AppScope::Shared, ""),
            Self::Own => (AppScope::Device, ""),
            Self::Device(device) => (AppScope::Device, device.as_str()),
        }
    }
}

/// Remove the own entries of every device but those of `kept`, of every
/// app, in the transaction that removes the others.
pub fn forget_other_devices(tx: &shoal_store::Write<'_>, kept: &HashSet<DeviceId>) {
    let state = tx.state();
    let gone = |entry: &&StoredEntry| {
        let device = DeviceId::from(entry.device.clone());
        entry.scope == AppScope::Device && !entry.device.is_empty() && !kept.contains(&device)
    };
    let held = (state.all::<EntryKind>())
        .filter(gone)
        .map(<EntryKind as shoal_store::kinds::Kind>::key);
    for key in held.collect::<Vec<_>>() {
        tx.remove(&EntryWriter::new(), &key);
    }
}

/// The entries of `app` that `holder` has, as one change leaves them.
pub(crate) struct Entries<'a> {
    holder: &'a Holder,
    app: &'a AppName,
}

impl<'a> Entries<'a> {
    pub(crate) fn of(holder: &'a Holder, app: &'a AppName) -> Self {
        Self { holder, app }
    }

    /// The entry under `key`, with its bytes.
    pub(crate) fn read(&self, state: &State, key: &EntryKey) -> Option<Stored> {
        let stored = self.stored(state, key)?;
        Some(Stored {
            entry: stored.entry(),
            bytes: stored.bytes.clone(),
        })
    }

    /// The entries whose keys start with `prefix`, without their bytes, by
    /// key.
    pub(crate) fn list(&self, state: &State, prefix: &KeyPrefix) -> Vec<Entry> {
        let (scope, device) = self.holder.place();
        let holder = holder_key(self.app, scope, device);
        let mut entries: Vec<Entry> = (state.find::<EntryKind>(&BY_HOLDER, &holder))
            .filter(|stored| stored.key.as_str().starts_with(prefix.as_str()))
            .map(StoredEntry::entry)
            .collect();
        entries.sort_by(|a, b| a.key.cmp(&b.key));
        entries
    }

    /// Refuse a write of `size` bytes as `write` before its bytes come: one
    /// that names a revision the entry is not at, or that would hold more
    /// than `limits` allow.
    pub(crate) fn check_write(
        &self,
        state: &State,
        write: &Write,
        size: u64,
        limits: &AppStore,
    ) -> Result<()> {
        let current = self.stored(state, &write.key).map(StoredEntry::entry);
        ensure_replaces(&write.key, current.as_ref(), write.replaces)?;
        ensure!(
            size <= limits.max_entry_bytes(),
            "an entry holds at most {} MiB; set [machine.app_store] max_entry_mib to allow more",
            limits.max_entry_mib
        );
        let replaced = current.map_or(0, |entry| entry.size);
        let total = self.app_bytes(state) - replaced + size;
        ensure!(
            total <= limits.max_app_bytes(),
            "the entries of {} would hold more than {} MiB; delete some, or set [machine.app_store] max_app_mib to allow more",
            self.app,
            limits.max_app_mib
        );
        Ok(())
    }

    /// Write `bytes` as `write`, refused as [`Self::check_write`] refuses
    /// it, and the entry it leaves.
    pub(crate) fn write(
        &self,
        tx: &shoal_store::Write<'_>,
        write: &Write,
        bytes: Vec<u8>,
        limits: &AppStore,
    ) -> Result<Entry> {
        self.check_write(&tx.state(), write, bytes.len() as u64, limits)?;
        let (scope, device) = self.holder.place();
        let stored = StoredEntry {
            app: self.app.clone(),
            scope,
            device: device.to_owned(),
            key: write.key.clone(),
            content_type: write.content_type.clone(),
            revision: next_revision(tx),
            updated_at: UnixTime::now(),
            bytes,
        };
        let entry = stored.entry();
        tx.put(&EntryWriter::new(), stored);
        Ok(entry)
    }

    /// Delete the entry under `key`, which must be at `replaces`.
    pub(crate) fn delete(
        &self,
        tx: &shoal_store::Write<'_>,
        key: &EntryKey,
        replaces: Revision,
    ) -> Result<()> {
        let current = self.stored(&tx.state(), key).map(StoredEntry::entry);
        ensure_replaces(key, current.as_ref(), Some(replaces))?;
        let (scope, device) = self.holder.place();
        tx.remove(
            &EntryWriter::new(),
            &entry_key(self.app, scope, device, key),
        );
        next_revision(tx);
        Ok(())
    }

    /// The record of the entry under `key`.
    fn stored<'s>(&self, state: &'s State, key: &EntryKey) -> Option<&'s StoredEntry> {
        let (scope, device) = self.holder.place();
        state.get::<EntryKind>(&entry_key(self.app, scope, device, key))
    }

    /// The bytes every entry of the app holds, whoever holds it.
    fn app_bytes(&self, state: &State) -> u64 {
        (state.find::<EntryKind>(&BY_APP, &Key::new(self.app.as_str())))
            .map(|stored| stored.bytes.len() as u64)
            .sum()
    }
}

/// The revision the next change takes, which no change took before.
fn next_revision(tx: &shoal_store::Write<'_>) -> Revision {
    let latest = (tx.state().get::<RevisionKind>(&Key::new(LATEST)))
        .map_or(Revision(0), |latest| latest.revision);
    let revision = Revision(latest.0 + 1);
    tx.put(&RevisionWriter::new(), LatestRevision { revision });
    revision
}

/// Refuse a change of the entry under `key`, now `current`, from a writer
/// that read it at `replaces`, none for no entry, unless it still is.
fn ensure_replaces(
    key: &EntryKey,
    current: Option<&Entry>,
    replaces: Option<Revision>,
) -> Result<()> {
    let now = current.map(|entry| entry.revision);
    if now == replaces {
        return Ok(());
    }
    let message = match (now, replaces) {
        (Some(now), Some(read)) => {
            format!("the entry {key} is at revision {now}, not {read}; read it again")
        }
        (Some(now), None) => format!("the entry {key} exists at revision {now}; read it first"),
        (None, _) => format!("the entry {key} no longer exists; read it again"),
    };
    Err(Refusal::new(Reason::StaleRevision, message).into())
}

#[cfg(test)]
mod tests;

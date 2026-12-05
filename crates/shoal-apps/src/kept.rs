//! The entries this daemon keeps. Each change is one store transaction and
//! wakes the watches of the entries.
use anyhow::Result;
use shoal_protocol::apps::{
    AppName,
    store::{Entry, EntryKey, KeyPrefix, Revision, Stored, Write},
};

use super::entries::{Entries, Holder};
use crate::Apps;

impl Apps {
    /// The entry of `app` under `key` that `holder` has, with its bytes.
    pub async fn read_entry(
        &self,
        holder: Holder,
        app: AppName,
        key: EntryKey,
    ) -> Result<Option<Stored>> {
        Ok(Entries::of(&holder, &app).read(&self.store.state(), &key))
    }

    /// The entries of `app` that `holder` has whose keys start with
    /// `prefix`, without their bytes.
    pub async fn list_entries(
        &self,
        holder: Holder,
        app: AppName,
        prefix: KeyPrefix,
    ) -> Result<Vec<Entry>> {
        Ok(Entries::of(&holder, &app).list(&self.store.state(), &prefix))
    }

    /// Refuse a write of `size` bytes as `write` before its bytes come, as
    /// writing them now would be refused.
    pub async fn check_write(
        &self,
        holder: Holder,
        app: AppName,
        write: Write,
        size: u64,
    ) -> Result<()> {
        let limits = self.config.current().machine.app_store;
        Entries::of(&holder, &app).check_write(&self.store.state(), &write, size, &limits)
    }

    /// Write `bytes` as `write` to the entries of `app` that `holder` has,
    /// and the entry it leaves.
    pub async fn write_entry(
        &self,
        holder: Holder,
        app: AppName,
        write: Write,
        bytes: Vec<u8>,
    ) -> Result<Entry> {
        let limits = self.config.current().machine.app_store;
        let written = (self.store)
            .write(move |tx| Entries::of(&holder, &app).write(tx, &write, bytes, &limits))
            .await?;
        self.changed();
        Ok(written)
    }

    /// Delete the entry of `app` under `key` that `holder` has, which must
    /// be at `replaces`.
    pub async fn delete_entry(
        &self,
        holder: Holder,
        app: AppName,
        key: EntryKey,
        replaces: Revision,
    ) -> Result<()> {
        (self.store)
            .write(move |tx| Entries::of(&holder, &app).delete(tx, &key, replaces))
            .await?;
        self.changed();
        Ok(())
    }
}

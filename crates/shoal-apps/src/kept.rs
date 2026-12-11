use anyhow::Result;
use shoal_protocol::apps::{
    AppName,
    store::{Entry, EntryKey, KeyPrefix, Revision, Stored, Write},
};

use super::entries::{Entries, Holder};
use crate::Apps;

impl Apps {
    pub async fn read_entry(
        &self,
        holder: Holder,
        app: AppName,
        key: EntryKey,
    ) -> Result<Option<Stored>> {
        Ok(Entries::of(&holder, &app).read(&self.store.state(), &key))
    }

    pub async fn list_entries(
        &self,
        holder: Holder,
        app: AppName,
        prefix: KeyPrefix,
    ) -> Result<Vec<Entry>> {
        Ok(Entries::of(&holder, &app).list(&self.store.state(), &prefix))
    }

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

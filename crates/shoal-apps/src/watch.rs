use std::collections::BTreeMap;

use anyhow::Result;
use shoal_protocol::{
    apps::{
        AppName,
        store::{Change, Entry, EntryKey, KeyPrefix},
    },
    protocol::Body,
};

use crate::{Apps, Holder};

pub trait Watcher: Send {
    fn send(&mut self, body: Body) -> impl Future<Output = Result<bool>> + Send;

    fn gone(&mut self) -> impl Future<Output = ()> + Send;
}

pub struct Watched {
    pub holder: Holder,
    pub app: AppName,
    pub prefix: KeyPrefix,
}

impl Apps {
    pub async fn watch_entries(&self, watched: Watched, watcher: &mut impl Watcher) -> Result<()> {
        // Watch before reading, so a change in between still wakes it.
        let mut changes = self.changes();
        let mut sent = self.watched_entries(&watched).await?;
        let snapshot = Body::AppEntries(sent.values().cloned().collect());
        if !watcher.send(snapshot).await? {
            return Ok(());
        }
        loop {
            tokio::select! {
                changed = changes.changed() => changed?,
                () = watcher.gone() => return Ok(()),
            }
            changes.borrow_and_update();
            let current = self.watched_entries(&watched).await?;
            for change in changed(&sent, &current) {
                if !watcher.send(Body::AppChange(change)).await? {
                    return Ok(());
                }
            }
            sent = current;
        }
    }

    async fn watched_entries(&self, watched: &Watched) -> Result<BTreeMap<EntryKey, Entry>> {
        let Watched {
            holder,
            app,
            prefix,
        } = watched;
        let listed = (self.list_entries(holder.clone(), app.clone(), prefix.clone())).await?;
        Ok(listed
            .into_iter()
            .map(|entry| (entry.key.clone(), entry))
            .collect())
    }
}

fn changed(before: &BTreeMap<EntryKey, Entry>, after: &BTreeMap<EntryKey, Entry>) -> Vec<Change> {
    let written = (after.iter())
        .filter(|(key, entry)| {
            before
                .get(*key)
                .is_none_or(|sent| sent.revision != entry.revision)
        })
        .map(|(_, entry)| Change::Written(entry.clone()));
    let deleted = (before.keys())
        .filter(|key| !after.contains_key(*key))
        .map(|key| Change::Deleted(key.clone()));
    written.chain(deleted).collect()
}

#[cfg(test)]
mod tests;

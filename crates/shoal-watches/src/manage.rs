//! Saving, ending and listing watches.
use anyhow::{Result, bail};
use shoal_core::refusal::{Reason, Refusal};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::watch_ids::WatchId;
use shoal_protocol::time::UnixTime;
use shoal_protocol::watches::{SavedWatch, WatchState, WatchedChanges};
use shoal_selectors::{Path, Selector};
use shoal_store::State;

use crate::Watches;
use crate::daemon::Daemon;
use crate::deliver;
use crate::follow::placed;
use crate::followed;
use crate::identity::Identity;
use crate::records::{self, StoredWatch};
use crate::turns;

impl Watches {
    /// Save a watch of each of `paths`, whole and readable to the space
    /// `owner`, or have the one it has of a path tell of `on`.
    pub async fn save(
        &self,
        daemon: &dyn Daemon,
        owner: &SpaceId,
        paths: Vec<Path>,
        on: &WatchedChanges,
    ) -> Result<Vec<WatchId>> {
        let known = self.current(daemon, Some(owner)).await;
        let mut watches: Vec<StoredWatch> = Vec::new();
        for path in paths {
            if (watches.iter()).any(|watch| watch.path == path) {
                continue;
            }
            if let Some(message) = followed::refusal(&path) {
                bail!(message);
            }
            let root = root_of(daemon, &path).await?;
            let own = root == Some(Identity::Space { id: owner.clone() });
            // An alert to the user starts no agent's turn.
            let refusal = (!owner.is_root()).then(|| turns::refusal(&path, own));
            if let Some(message) = refusal.flatten() {
                bail!(message);
            }
            let known = (known.iter()).find(|known| known.path == path && known.root == root);
            watches.push(StoredWatch {
                id: known.map_or_else(WatchId::generate, |known| known.id.clone()),
                owner: owner.clone(),
                path,
                root,
                on: on.clone(),
                created_at: UnixTime::now(),
                begun: false,
                suspended: None,
                unread: Vec::new(),
            });
        }
        let (records, owner) = (self.records.clone(), owner.clone());
        self.store
            .write(move |tx| {
                let state = tx.state();
                if records.is_done(&state, &owner) {
                    bail!("the space is done, so nothing would tell it of changes");
                }
                let mut saved = Vec::new();
                for watch in watches {
                    saved.push(watch.id.clone());
                    records::put_watch(
                        tx,
                        match records::watch(&state, &watch.id) {
                            Some(known) => StoredWatch {
                                path: watch.path,
                                on: watch.on,
                                ..known.clone()
                            },
                            None => watch,
                        },
                    );
                }
                Ok(saved)
            })
            .await
    }

    /// End the watches of `paths` that the space `owner` has, with what
    /// they saw and what waits to be told of them; those it ended.
    pub async fn end(
        &self,
        daemon: &dyn Daemon,
        owner: &SpaceId,
        paths: &[Path],
    ) -> Result<Vec<SavedWatch>> {
        let watches = self.current(daemon, Some(owner)).await;
        if let Some(path) = (paths.iter()).find(|path| !watches.iter().any(|w| w.path == **path)) {
            let message = format!("no saved watch of {path}; shoal view watches lists them");
            return Err(Refusal::new(Reason::NotFound, message).into());
        }
        let ended: Vec<SavedWatch> = {
            let state = self.store.state();
            (watches.into_iter())
                .filter(|watch| paths.contains(&watch.path))
                .map(|watch| shown(&state, watch))
                .collect()
        };
        let ids: Vec<WatchId> = ended.iter().map(|watch| watch.id.clone()).collect();
        self.store
            .write(move |tx| {
                for id in &ids {
                    records::remove_watch(tx, id);
                }
                Ok(())
            })
            .await?;
        Ok(ended)
    }

    /// The watches of the space `owner`, or of every one, in the order they
    /// were saved.
    pub async fn list(&self, daemon: &dyn Daemon, owner: Option<&SpaceId>) -> Vec<SavedWatch> {
        let watches = self.current(daemon, owner).await;
        let state = self.store.state();
        watches
            .into_iter()
            .map(|watch| shown(&state, watch))
            .collect()
    }

    /// The recorded watches, each path at the number its root has now.
    async fn current(&self, daemon: &dyn Daemon, owner: Option<&SpaceId>) -> Vec<StoredWatch> {
        let recorded: Vec<StoredWatch> = {
            let state = self.store.state();
            let watches = match owner {
                Some(owner) => records::watches_of(&state, owner),
                None => records::watches(&state),
            };
            watches.into_iter().cloned().collect()
        };
        let mut current = Vec::new();
        for watch in recorded {
            let place = match &watch.root {
                Some(root) => Some(daemon.roots().place(root).await),
                None => None,
            };
            current.push(placed(watch, place));
        }
        current
    }
}

async fn root_of(daemon: &dyn Daemon, path: &Path) -> Result<Option<Identity>> {
    match path.root() {
        Some(root) => daemon.roots().identify(root).await.map(Some),
        None => Ok(None),
    }
}

fn shown(state: &State, watch: StoredWatch) -> SavedWatch {
    let pending = (deliver::unread(state, &watch.owner).into_iter())
        .filter(|change| change.watch.as_ref() == Some(&watch.id))
        .count();
    let number = shoal_store::spaces::named(state, &watch.owner).and_then(|named| named.number);
    SavedWatch {
        members: watch.begun.then(|| records::member_count(state, &watch.id)),
        pending,
        space: match watch.owner.is_root() {
            true => None,
            false => number.map(Selector::Space),
        },
        state: match watch.suspended {
            Some(_) => WatchState::Suspended,
            None => WatchState::Active,
        },
        id: watch.id,
        path: watch.path,
        on: watch.on,
        unread: watch.unread,
        created_at: watch.created_at,
    }
}

#[cfg(test)]
mod tests;

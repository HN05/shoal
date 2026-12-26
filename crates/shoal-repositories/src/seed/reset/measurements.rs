use super::{Listing, OUTPUTS, Snapshot, SnapshotFiles, Workspace};
use anyhow::Result;
use shoal_ids::{
    checkpoint_numbers::CheckpointNumber, space_ids::SpaceId, worktree_ids::WorktreeId,
};
use shoal_protocol::events::EventKind;
use shoal_store::{
    RecordedExecutionKind, Store,
    kinds::Kind,
    log::{self, Query, Sequence},
};
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub struct Measurements {
    through: Option<Sequence>,
    sizes: HashMap<(SpaceId, String), Measured>,
}

struct Measured {
    tree: WorktreeId,
    starting_checkpoint: Option<CheckpointNumber>,
    seed: Arc<Snapshot>,
    bytes: u64,
}

impl Measurements {
    pub(super) async fn refresh(&mut self, store: &Store) -> Result<()> {
        let after = self.through.take();
        let (through, changes) = store
            .read_log(move |db| {
                let through = log::last_sequence(db)?;
                let Some(after) = after else {
                    return Ok((through, None));
                };
                if after < log::forgotten(db, log::EntryClass::State)? {
                    return Ok((through, None));
                }
                let query = Query {
                    kinds: Some(vec![
                        RecordedExecutionKind::NAME.into(),
                        EventKind::OutputsReset.as_str().into(),
                        EventKind::Removed.as_str().into(),
                    ]),
                    ..Query::after(after, u32::MAX)
                };
                Ok((through, Some(log::headers(db, &query)?)))
            })
            .await?;
        self.through = Some(through);
        match changes {
            Some(headers) => {
                for id in headers.into_iter().filter_map(|header| header.space) {
                    self.sizes.retain(|(space, _), _| *space != id);
                }
            }
            None => self.sizes.clear(),
        }
        Ok(())
    }

    pub(super) async fn bytes(&mut self, ws: &Workspace, seed: &mut SnapshotFiles) -> Result<u64> {
        let tree = &ws.repository.worktree.id;
        let starting_checkpoint = ws.copied_from.as_ref().map(|copy| copy.starting_checkpoint);
        let key = (
            ws.id.clone(),
            seed.layout.cache().unwrap_or_default().to_owned(),
        );
        if let Some(measured) = self.sizes.get(&key)
            && measured.tree == *tree
            && measured.starting_checkpoint == starting_checkpoint
            && measured.seed == seed.snapshot
        {
            return Ok(measured.bytes);
        }
        let files = match &seed.files {
            Some(files) => files,
            None => seed.files.insert(
                Listing::read(
                    seed.layout.snapshot().join(OUTPUTS),
                    seed.snapshot.paths.clone(),
                )
                .await?,
            ),
        };
        let listing = Listing::read(ws.path.clone(), seed.snapshot.paths.clone()).await?;
        let bytes = listing.bytes_beyond(files);
        self.sizes.insert(
            key,
            Measured {
                tree: tree.clone(),
                starting_checkpoint,
                seed: seed.snapshot.clone(),
                bytes,
            },
        );
        Ok(bytes)
    }
}

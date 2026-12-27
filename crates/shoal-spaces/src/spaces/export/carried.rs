use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::EventCause;
use anyhow::Result;

use crate::{
    model::{RemovedSpace, Repository, Space},
    transfer::{CarriedSpace, CarriedSpaceExt, Carrying, Manifest, ManifestExt, Placed},
};
use shoal_ids::space_ids::SpaceId;

impl Spaces {
    pub async fn carried_by(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        carrying: &Carrying,
    ) -> Result<Vec<Space>> {
        let spaces = self.present_spaces(daemon).await?;
        let placed: Vec<Placed<'_>> = spaces.iter().filter_map(Placed::space).collect();
        let carried = crate::transfer::carried_spaces(&placed, id, carrying);
        Ok((carried.iter())
            .filter_map(|id| spaces.iter().find(|space| &space.id == id))
            .cloned()
            .collect())
    }

    /// Read while the spaces exist, since each one's own config may describe
    /// its agents.
    pub(super) async fn agent_settings_of(
        &self,
        daemon: &dyn Daemon,
        spaces: impl Iterator<Item = &Space>,
    ) -> Vec<Result<crate::config::Effective>> {
        let mut settings = Vec::new();
        for space in spaces {
            settings.push(daemon.settings().space_settings(space).await);
        }
        settings
    }

    pub(super) async fn moving_record(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Result<RemovedSpace> {
        let checkpoint = self.move_checkpoint(daemon, space).await?;
        let mut record =
            (self.present_removal_record(daemon, &space.id, checkpoint, EventCause::Manual))
                .await?;
        self.carry_worktree_number(&mut record);
        Ok(record)
    }

    pub(super) fn carry_worktree_number(&self, record: &mut RemovedSpace) {
        if let Some(kept) = &mut record.worktree {
            let worktree = &kept.checkpoint.worktree_id;
            kept.number = shoal_store::spaces::worktree_number(&self.store.state(), worktree);
        }
    }

    pub(super) async fn manifest_of(
        &self,
        repos: &[Repository],
        record: RemovedSpace,
        carried: Vec<RemovedSpace>,
    ) -> Result<Manifest> {
        let repo =
            (record.repository_id.as_ref()).and_then(|id| repos.iter().find(|repo| &repo.id == id));
        let remote_url = repo.and_then(|repo| repo.origin.clone());
        let mut manifest = Manifest::of(remote_url, record);
        manifest.carried = self.carried_packages(repos, carried).await?;
        Ok(manifest)
    }

    async fn carried_packages(
        &self,
        repos: &[Repository],
        records: Vec<RemovedSpace>,
    ) -> Result<Vec<CarriedSpace>> {
        let machine = crate::process::machine::id();
        let mut carried = Vec::new();
        for record in records {
            let repo = (record.repository_id.as_ref())
                .and_then(|id| repos.iter().find(|repo| &repo.id == id));
            let remote_url = match repo {
                Some(repo) => repo.origin.clone(),
                None => None,
            };
            carried.push(CarriedSpace::of(remote_url, machine.clone(), record));
        }
        Ok(carried)
    }
}

pub(super) fn ensure_packable(space: &Space, carried: &[Space]) -> Result<()> {
    std::iter::once(space)
        .chain(carried)
        .try_for_each(super::worktree::ensure_packable)
}

/// Empty unless `carrying` carries the spaces below: a selection leaves them
/// here, below the space's record.
pub(super) fn taken_by_removal(
    records: &[RemovedSpace],
    id: &SpaceId,
    carrying: &Carrying,
) -> Vec<RemovedSpace> {
    if let Carrying::Selected(_) = carrying {
        return Vec::new();
    }
    let taken: Vec<&RemovedSpace> = (records.iter())
        .filter(|record| record.cause == EventCause::Parent)
        .collect();
    let placed: Vec<Placed<'_>> = taken.iter().map(|record| Placed::removed(record)).collect();
    let carried = crate::transfer::carried_spaces(&placed, id, carrying);
    (carried.iter())
        .filter_map(|id| taken.iter().find(|record| &record.space_id == id))
        .map(|record| (*record).clone())
        .collect()
}

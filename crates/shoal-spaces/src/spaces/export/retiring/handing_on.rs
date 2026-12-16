use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context, Result, bail};
use shoal_protocol::hub::packages::HandedOn;
use shoal_protocol::model::SentCheckpoint;
use shoal_protocol::protocol::{Body, Operation, RecoveryMethod};
use shoal_protocol::space_names::SpaceSelector;
use std::path::Path;

use crate::{
    git, log,
    model::{Checkpoint, Repository, Space},
    scope::Caller,
};

impl Spaces {
    /// Hand the work `checkpoint` keeps of the copy of `space` here on to
    /// the machine the space runs on now, which keeps it as a checkpoint of
    /// the space. None, logged, where it does not go, which leaves it only
    /// here.
    pub(super) async fn hand_on_work(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        checkpoint: &Checkpoint,
    ) -> Option<HandedOn> {
        match self.send_checkpoint(daemon, space, checkpoint).await {
            Ok(handed_on) => Some(handed_on),
            Err(error) => {
                log!(
                    "the work of {}'s copy here stays here, since it did not reach the space's machine: {error:#}",
                    space.name
                );
                None
            }
        }
    }

    /// Send `checkpoint` of `space` to the machine the hub lists the space
    /// on, with the bundle of its commits that the default branch lacks.
    async fn send_checkpoint(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        checkpoint: &Checkpoint,
    ) -> Result<HandedOn> {
        let selector = SpaceSelector::id(&space.id);
        let (machine, _) = (daemon.hub().machine_of(&selector).await?)
            .context("the hub lists the space on no machine")?;
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(&checkpoint.repository_id))
            .await?;
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("checkpoint.bundle");
        let sent = bundle_checkpoint(&repo, checkpoint, &file).await?;
        let receive = RecoveryMethod::ReceiveCheckpoint {
            workspace: selector,
            from: daemon.machines().machine_name().await,
            sent,
        };
        let operation = Operation::Recovery(receive);
        let relay = daemon.relay();
        match (relay.deliver_file(&machine, operation, Caller::root(), &file)).await? {
            Body::Checkpoint(kept) => Ok(HandedOn {
                machine: machine.name,
                checkpoint: kept.number,
            }),
            body => bail!("machine {} answered {body:?}", machine.name),
        }
    }
}

/// Write to `file` a bundle of the commits of `checkpoint` that the default
/// branch the other machine fetches lacks, or nothing when it has them all,
/// and describe what it sends.
async fn bundle_checkpoint(
    repo: &Repository,
    checkpoint: &Checkpoint,
    file: &Path,
) -> Result<SentCheckpoint> {
    let commit = &checkpoint.commit;
    let (prerequisite, bundled) =
        super::super::bundles::checkpoint_delivery(&repo.path, commit).await?;
    match bundled {
        true => {
            let reference = git::checkpoint::reference(commit);
            let exclude = prerequisite.as_deref();
            git::bundle::create(&repo.path, file, &reference, exclude).await?;
        }
        false => std::fs::write(file, [])?,
    }
    Ok(SentCheckpoint {
        branch: checkpoint.branch.clone(),
        head: checkpoint.head.clone(),
        commit: commit.clone(),
        files_omitted: checkpoint.files_omitted,
        prerequisite,
        bundled,
    })
}

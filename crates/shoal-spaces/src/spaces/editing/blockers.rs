use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    progress::{Blocker, RecordedBlocker},
    protocol::SpaceChange,
    state::BlockerKind,
};

use crate::{
    Spaces,
    daemon::Daemon,
    progress::{blockers::Named, editing::Edit},
    scope::Caller,
};

impl Spaces {
    pub(super) async fn blocker_edit(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        change: &SpaceChange,
    ) -> Result<Option<Edit>> {
        if !change.edits_blockers() {
            return Ok(None);
        }
        let repository = shoal_store::spaces::repository_of(&self.store.state(), id);
        let repository = repository.as_ref();
        let mut edit = Edit {
            external: caller.space_id != *id,
            ..Edit::default()
        };
        for blocker in self
            .named_blockers(daemon, repository, &change.remove_blocker, caller)
            .await?
        {
            let kind = kind(&blocker);
            let mut names = vec![blocker.to_string()];
            if let Blocker::Space(input) = &blocker
                && let Ok((_, target)) =
                    daemon.queue().space_blocker_target(repository, input).await
            {
                names.push(target);
            }
            edit.remove.push(Named { kind, names });
        }
        for blocker in self
            .named_blockers(daemon, repository, &change.add_blocker, caller)
            .await?
        {
            let added = resolve(daemon, repository, blocker, change.reason.as_deref()).await?;
            if !edit.add.contains(&added) {
                edit.add.push(added);
            }
        }
        Ok(Some(edit))
    }
}

async fn resolve(
    daemon: &dyn Daemon,
    repository: Option<&RepositoryId>,
    blocker: Blocker,
    reason: Option<&str>,
) -> Result<RecordedBlocker> {
    let (kind, target) = match &blocker {
        Blocker::Space(input) => {
            daemon
                .queue()
                .space_blocker_target(repository, input)
                .await?
        }
        _ => (kind(&blocker), blocker.to_string()),
    };
    Ok(RecordedBlocker {
        kind,
        name: target.clone(),
        target,
        reason: reason.unwrap_or("waiting for this work").into(),
        lookup_failed: None,
    })
}

fn kind(blocker: &Blocker) -> BlockerKind {
    match blocker {
        Blocker::Space(_) => BlockerKind::Space,
        Blocker::Issue(_) => BlockerKind::Issue,
        Blocker::Pr(_) => BlockerKind::Pr,
        Blocker::CiRun(_) => BlockerKind::CiRun,
    }
}

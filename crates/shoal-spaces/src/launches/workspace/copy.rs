use crate::Spaces;
use crate::daemon::Daemon;
use crate::spaces::location::Lookup;
use anyhow::{Context as _, Result};
use shoal_daemon_base::callers::reach::{Need, Question, Reading};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

use crate::{protocol::CopySource, scope::Caller, start_plan::CopyCreation};

pub(in crate::launches) struct Copied {
    pub creation: CopyCreation,
    pub repository: RepositoryId,
}

impl Spaces {
    pub(in crate::launches) async fn launch_copy(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Copied>> {
        if launch.copy.is_none() && launch.checkpoint.is_none() {
            return Ok(None);
        }
        let selector =
            match launch.copy.as_ref().and_then(SpaceChoice::named) {
                Some(selector) => selector.clone(),
                None => {
                    SpaceSelector::Id(caller.space_id.clone().unless_root().context(
                        "no current workspace. Specify the source with --copy <workspace>",
                    )?)
                }
            };
        let live = (daemon
            .coordination()
            .visible_spaces(
                daemon.coordination_daemon(),
                caller,
                Need::ReadControlled(Reading::Only),
            )
            .await?
            .into_iter())
        .filter_map(|space| space.into_workspace().ok())
        .find(|workspace| selector.selects(&workspace.id, workspace.number));
        let (workspace, repository, named) = match live {
            Some(workspace) => (
                workspace.id.clone(),
                workspace.repository_id().clone(),
                workspace.branch_or_name().to_owned(),
            ),
            // A live workspace outside the scope is one to ask to reach,
            // not a removed one.
            None if launch.checkpoint.is_some() => {
                if let Some(outside) = self
                    .outside_here(daemon, caller, &selector, Lookup::Control)
                    .await?
                {
                    return Err(outside);
                }
                self.removed_copy(daemon, &selector, caller).await?
            }
            None => match self.pooled_copy(daemon, caller, &selector).await? {
                Some(pooled) => pooled,
                None => {
                    return Err(self
                        .unseen(daemon, caller, &selector, Lookup::Control)
                        .await?);
                }
            },
        };
        let source = CopySource {
            workspace: SpaceSelector::id(&workspace),
            checkpoint: launch.checkpoint,
        };
        Ok(Some(Copied {
            creation: CopyCreation {
                source,
                name: format!("{named}-copy"),
            },
            repository,
        }))
    }

    pub(in crate::launches) async fn copy_within(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        source: &mut CopySource,
    ) -> Result<()> {
        if source.checkpoint.is_none() && !self.holds_space(&source.workspace).await? {
            return Ok(());
        }
        let coordination = daemon.coordination();
        (coordination.copy_within(daemon.coordination_daemon(), caller, source)).await
    }

    async fn pooled_copy(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
    ) -> Result<Option<(shoal_ids::space_ids::SpaceId, RepositoryId, String)>> {
        let Ok(Some((_, listed))) = daemon.hub().machine_of(selector).await else {
            return Ok(None);
        };
        let space = listed.space;
        if !space.pooled {
            return Ok(None);
        }
        let reached = daemon
            .hub()
            .reaches_elsewhere(caller, &space.id, Question::Control);
        if !reached.await? {
            return Ok(None);
        }
        let origin = (space.repository.and_then(|repository| repository.origin))
            .with_context(|| format!("workspace {selector} has no origin to copy it from"))?;
        let repositories = daemon.repositories().all().await?;
        let repository =
            crate::repository::with_origin(&repositories, &origin, &shoal_git::origins()).await;
        let repository = repository.with_context(|| {
            format!("this machine registers no repository of {origin}, which workspace {selector} works in")
        })?;
        Ok(Some((
            space.id,
            repository.id.clone(),
            space.name.to_string(),
        )))
    }

    async fn removed_copy(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller: &Caller,
    ) -> Result<(shoal_ids::space_ids::SpaceId, RepositoryId, String)> {
        let removed = (self.restorable_spaces(daemon, caller).await?.into_iter())
            .find(|removed| selector.given_id() == Some(&removed.space_id))
            .with_context(|| format!("no workspace or removed workspace {selector}"))?;
        let head = &removed.kept_worktree()?.head;
        let named = (head.branch()).map_or_else(|| removed.name.to_string(), ToString::to_string);
        let repository = removed.repository()?.clone();
        Ok((removed.space_id, repository, named))
    }
}

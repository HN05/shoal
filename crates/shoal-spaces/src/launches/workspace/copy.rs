//! The workspace a launch's new workspace copies: a live one, or with a
//! checkpoint of its own a removed one.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::spaces::location::Lookup;
use anyhow::{Context as _, Result};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

use crate::{protocol::CopySource, scope::Caller, start_plan::CopyCreation};

pub(in crate::launches) struct Copied {
    pub creation: CopyCreation,
    pub repository: RepositoryId,
}

impl Spaces {
    /// The workspace `--copy` names by number or ID, else the one the start
    /// was made in: live, or removed for a copy of one of its checkpoints.
    /// `None` when it asks for no copy.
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
            .visible_spaces(daemon.coordination_daemon(), caller, Question::Control)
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
            None => {
                return Err(self
                    .unseen(daemon, caller, &selector, Lookup::Control)
                    .await?);
            }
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

    /// Its ID, its repository, and its branch or else its name.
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

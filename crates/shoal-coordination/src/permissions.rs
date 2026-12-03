//! A space's effective permissions, as `docs/design/permissions.md`
//! describes them. They are computed at each check, never stored, so a
//! config change reaches running agents.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Context, Result};
use shoal_ids::repository_ids::RepositoryId;

use crate::{
    config::{
        Config,
        permissions::{self, PermissionChange, Permissions, PermissionsConfig},
    },
    model::{ModeSpace, Space, SpaceMode, Workspace},
    scope::Caller,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::routing::{ChainedMode, VouchedSpace},
    space_names::SpaceSelector,
};

impl Coordination {
    /// The permissions `caller` acts under for an action in the registered
    /// repository `repository`: its own space's, whichever space it acts on,
    /// or those its machine vouched for with the request it forwarded.
    pub async fn caller_permissions(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        repository: Option<&RepositoryId>,
    ) -> Result<Permissions> {
        self.caller_permissions_from(daemon, &self.config.current(), caller, repository)
            .await
    }

    /// [`Self::caller_permissions`] over a global snapshot the caller also
    /// reads, so one operation never combines two versions.
    pub async fn caller_permissions_from(
        &self,
        daemon: &dyn Daemon,
        config: &Config,
        caller: &Caller,
        repository: Option<&RepositoryId>,
    ) -> Result<Permissions> {
        if let Some(vouched) = &caller.vouched {
            return self.vouched_permissions(daemon, vouched, repository).await;
        }
        self.space_permissions_from(daemon, config, &caller.space_id, repository)
            .await
    }

    /// The effective permissions of the space `id`, one of this machine's,
    /// for an action in the registered repository `repository`, in whose
    /// config a chat without a repository resolves its mode; without one,
    /// such a chat resolves it in the global config.
    pub async fn space_permissions(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        repository: Option<&RepositoryId>,
    ) -> Result<Permissions> {
        self.space_permissions_from(daemon, &self.config.current(), id, repository)
            .await
    }

    /// [`Self::space_permissions`] over a global snapshot.
    async fn space_permissions_from(
        &self,
        daemon: &dyn Daemon,
        config: &Config,
        id: &SpaceId,
        repository: Option<&RepositoryId>,
    ) -> Result<Permissions> {
        if let Some(built_in) = built_in_permissions(id) {
            return Ok(built_in);
        }
        let space = daemon.spaces().space_by_id(id).await?;
        let agent = recorded_agent(&space);
        (self.permissions_below_parent(daemon, config, &space, agent, repository)).await
    }

    /// The permissions of a space another machine vouches for, for an
    /// action in `repository`: a chat's without a repository resolves its
    /// tree's modes in that repository's config, as on its own machine, and
    /// any other's are those its machine computed.
    async fn vouched_permissions(
        &self,
        daemon: &dyn Daemon,
        vouched: &VouchedSpace,
        repository: Option<&RepositoryId>,
    ) -> Result<Permissions> {
        match repository {
            Some(repository) if !vouched.chat_modes.is_empty() => {
                self.chained_permissions(daemon, &vouched.chat_modes, repository)
                    .await
            }
            _ => Ok(vouched.permissions),
        }
    }

    /// The effective permissions of a chat without a repository whose tree
    /// has `chain`'s modes, from the top down, for an action in
    /// `repository`: each mode resolved in its config, no wider than the
    /// one above, with what its `--permission` gives.
    pub async fn chained_permissions(
        &self,
        daemon: &dyn Daemon,
        chain: &[ChainedMode],
        repository: &RepositoryId,
    ) -> Result<Permissions> {
        let settings = daemon
            .settings()
            .space_settings_in(Some(repository))
            .await?;
        let mut effective: Option<Permissions> = None;
        for link in chain {
            let mode = (link.mode.as_ref()).map(|name| SpaceMode {
                name,
                space: ModeSpace {
                    worktree: false,
                    repository: false,
                },
            });
            let permissions = permissions::resolve(&settings, mode)
                .context("the permissions of a chat on another machine")?;
            let permissions = match effective {
                Some(above) => permissions.below(&above),
                None => permissions,
            };
            effective = Some(permissions.given(&link.given));
        }
        effective.context("a chat's tree has at least its own mode")
    }

    /// The modes of the tree of `space`, a chat without a repository, from
    /// the top down, which another machine resolves in the repository of
    /// each action; none for any other space.
    pub async fn chat_modes(&self, daemon: &dyn Daemon, space: &Space) -> Result<Vec<ChainedMode>> {
        if space.repository_id().is_some() || space.worktree().is_some() {
            return Ok(Vec::new());
        }
        // Above the top here, the chain goes on on another machine.
        let mut chain = match daemon.hub().reported_above(&space.id).await? {
            Some((_, above)) => above,
            None => Vec::new(),
        };
        for above in self.ancestors(&space.id).await?.into_iter().rev() {
            let above = daemon.spaces().space_by_id(&above.id).await?;
            chain.push(chained(&above));
        }
        chain.push(chained(space));
        Ok(chain)
    }

    /// Refuse the permissions `given` sets where `caller` does not hold them
    /// for an action in the registered repository `repository`: a caller
    /// gives only what its own space holds.
    pub async fn ensure_caller_holds(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        given: &PermissionsConfig,
        repository: Option<&RepositoryId>,
    ) -> Result<()> {
        if given.is_empty() {
            return Ok(());
        }
        given.ensure_held(&self.caller_permissions(daemon, caller, repository).await?)
    }

    /// Refuse `change` to the permissions of `space`'s agent where
    /// `giver` does not hold a value it sets, or the value a
    /// key it drops falls back to: the space's without what its agent was
    /// given.
    pub async fn ensure_change_held(
        &self,
        daemon: &dyn Daemon,
        giver: &Caller,
        space: &Space,
        change: &PermissionChange,
        repository: Option<&RepositoryId>,
    ) -> Result<()> {
        let held = self.caller_permissions(daemon, giver, repository).await?;
        // The fallback may take the hub, which a giver that holds each
        // dropped key at its widest, as the root does, need not reach.
        if !change.needs_fallback(&held) {
            return change.set.ensure_held(&held);
        }
        let mode = recorded_agent(space).map(|(mode, _)| (mode, PermissionsConfig::default()));
        let fallback = (self.permissions_below_parent(
            daemon,
            &self.config.current(),
            space,
            mode,
            repository,
        ))
        .await?;
        change.ensure_held(&fallback, &held)
    }

    /// Refuse an agent in `mode` of the space `space` names that `giver`
    /// queues or registers with `given`, which replaces what
    /// the space recorded, where it changes that as
    /// [`Self::ensure_change_held`] refuses a change, with the fallback of
    /// each key it drops in that agent's mode.
    pub async fn ensure_agent_held(
        &self,
        daemon: &dyn Daemon,
        giver: &Caller,
        space: &SpaceSelector,
        mode: &crate::config::modes::ModeName,
        given: &PermissionsConfig,
    ) -> Result<()> {
        let mut space = daemon.spaces().space(space).await?;
        space.mode = Some(mode.clone());
        let change = PermissionChange::between(&space.narrowing, given);
        let repository = space.repository_id().cloned();
        (self.ensure_change_held(daemon, giver, &space, &change, repository.as_ref())).await
    }

    /// The effective permissions an agent starting in `mode` in `workspace`
    /// with `narrowing` has, which its launch follows before the mode is
    /// recorded; without a mode, those of `workspace` itself, with the mode
    /// and narrowing it recorded, which a launch without an agent follows.
    pub async fn launch_permissions(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        mode: Option<&crate::config::modes::ModeName>,
        narrowing: PermissionsConfig,
    ) -> Result<Permissions> {
        let repository = workspace.repository_id().clone();
        let mode = mode.map(|name| SpaceMode {
            name,
            space: ModeSpace::WORKSPACE,
        });
        let space = Space::from(workspace);
        let config = self.config.current();
        let agent = match mode {
            Some(mode) => Some((mode, narrowing)),
            None => recorded_agent(&space),
        };
        (self.permissions_below_parent(daemon, &config, &space, agent, Some(&repository))).await
    }

    /// The permissions of `space`'s `agent`: those of its mode, none wider
    /// than the effective ones of the space above it, with what its
    /// `--permission` gives.
    async fn permissions_below_parent(
        &self,
        daemon: &dyn Daemon,
        config: &Config,
        space: &Space,
        agent: Option<RecordedAgent<'_>>,
        repository: Option<&RepositoryId>,
    ) -> Result<Permissions> {
        let parent = (self.parent_permissions(daemon, config, &space.id, repository)).await?;
        (self.agent_permissions(daemon, config, space, agent, parent, repository)).await
    }

    /// The effective permissions of the space above `id`, each space's
    /// narrowed by the one above it from the top-level space down, from
    /// those of the first space above on another machine, as its machine
    /// reports them; none for a top-level space.
    async fn parent_permissions(
        &self,
        daemon: &dyn Daemon,
        config: &Config,
        id: &SpaceId,
        repository: Option<&RepositoryId>,
    ) -> Result<Option<Permissions>> {
        let mut effective = daemon.hub().permissions_elsewhere(id, repository).await?;
        for above in self.ancestors(id).await?.into_iter().rev() {
            if let Some(built_in) = built_in_permissions(&above.id) {
                effective = Some(match effective {
                    Some(parent) => built_in.below(&parent),
                    None => built_in,
                });
                continue;
            }
            let space = daemon.spaces().space_by_id(&above.id).await?;
            let agent = recorded_agent(&space);
            effective = Some(
                (self.agent_permissions(daemon, config, &space, agent, effective, repository))
                    .await?,
            );
        }
        Ok(effective)
    }

    /// The permissions of `space`'s `agent`: those of its mode, none wider
    /// than `parent`'s, the effective ones of the space above it, with each
    /// key its `--permission` gives as given.
    async fn agent_permissions(
        &self,
        daemon: &dyn Daemon,
        config: &Config,
        space: &Space,
        agent: Option<RecordedAgent<'_>>,
        parent: Option<Permissions>,
        repository: Option<&RepositoryId>,
    ) -> Result<Permissions> {
        let settings = (daemon
            .settings()
            .space_settings_from(config, space, repository))
        .await?;
        let (mode, given) = agent.unzip();
        let permissions = permissions::resolve(&settings, mode)
            .with_context(|| format!("the permissions of {}", space.name))?;
        let permissions = match parent {
            Some(parent) => permissions.below(&parent),
            None => permissions,
        };
        Ok(permissions.given(&given.unwrap_or_default()))
    }
}

/// The permissions of the built-in space `id`, its mode's, which neither
/// config nor a space above changes; none for any other space.
fn built_in_permissions(id: &SpaceId) -> Option<Permissions> {
    let mode = crate::config::modes::ModeName::of_built_in(id)?;
    PermissionsConfig::of_built_in_mode(&mode).map(Permissions::of_mode)
}

/// The mode `space`'s agent started in, with what its `--permission` gave.
fn chained(space: &Space) -> ChainedMode {
    ChainedMode {
        mode: space.mode.clone(),
        given: space.narrowing,
    }
}

/// The mode an agent started in, with the `--permission` it started with.
type RecordedAgent<'a> = (SpaceMode<'a>, PermissionsConfig);

/// The mode and narrowing the agent of `space` started with; none for a
/// workspace that has had no agent.
fn recorded_agent(space: &Space) -> Option<RecordedAgent<'_>> {
    Some((space.space_mode()?, space.narrowing))
}

mod actions;

pub use actions::Grants;

#[cfg(test)]
mod tests;

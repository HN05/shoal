//! Permissions are computed at each check, never stored, so a config change
//! reaches running agents.
use crate::{Coordination, daemon::Daemon};
use anyhow::{Context, Result, bail};
use shoal_ids::repository_ids::RepositoryId;

use crate::{
    config::{
        Config,
        modes::ModeName,
        permissions::{self, PermissionChange, PermissionKey, Permissions, PermissionsConfig},
    },
    model::{Space, Workspace},
    scope::Caller,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::routing::{ChainedMode, VouchedSpace},
    space_names::SpaceSelector,
};

impl Coordination {
    pub async fn caller_permissions(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        repository: Option<&RepositoryId>,
    ) -> Result<Permissions> {
        self.caller_permissions_from(daemon, &self.config.current(), caller, repository)
            .await
    }

    /// The caller also reads `config`, so one operation never combines two
    /// versions.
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

    pub async fn space_permissions(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        repository: Option<&RepositoryId>,
    ) -> Result<Permissions> {
        self.space_permissions_from(daemon, &self.config.current(), id, repository)
            .await
    }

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
            let permissions = permissions::resolve(&settings, link.mode.as_ref())
                .context("the permissions of a space on another machine")?;
            let permissions = match effective {
                Some(above) => permissions.below(&above),
                None => permissions,
            };
            effective = Some(permissions.given(&link.given));
        }
        effective.context("a space's tree has at least its own mode")
    }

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
            if above.id.is_root() {
                continue;
            }
            let above = daemon.spaces().space_by_id(&above.id).await?;
            chain.push(chained(&above));
        }
        chain.push(chained(space));
        Ok(chain)
    }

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

    /// Refuse to convert `space` to an agent in `mode` with the permissions
    /// `given` when that raises a permission above what `caller` holds. What
    /// the space has already is no raise. The space above caps the mode as it
    /// caps any agent's.
    pub async fn ensure_conversion_held(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &Space,
        (mode, given): (&ModeName, &PermissionsConfig),
    ) -> Result<()> {
        let config = self.config.current();
        for repository in self.resolving_repositories(daemon, space).await? {
            let repository = repository.as_ref();
            let held = (self.caller_permissions_from(daemon, &config, caller, repository)).await?;
            // Nothing exceeds it, and the hub, which the rest may take, need
            // not answer.
            if PermissionsConfig::ROOT.ensure_held(&held).is_ok() {
                continue;
            }
            let resolved =
                |agent| self.permissions_below_parent(daemon, &config, space, agent, repository);
            let current = resolved(recorded_agent(space)).await?;
            let converted = resolved(Some((mode, *given))).await?;
            ensure_not_raised((&space.name, mode), &converted.raised_over(&current, &held))?;
        }
        Ok(())
    }

    /// The repositories whose config may decide the permissions of `space`:
    /// its own, or for a space without one, that of any action it takes.
    async fn resolving_repositories(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Result<Vec<Option<RepositoryId>>> {
        if let Some(own) = space.repository_id() {
            return Ok(vec![Some(own.clone())]);
        }
        let registered = daemon.repositories().repositories().await?;
        let each = registered.into_iter().map(|repository| Some(repository.id));
        Ok(std::iter::once(None).chain(each).collect())
    }

    pub async fn launch_permissions(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        mode: Option<&crate::config::modes::ModeName>,
        narrowing: PermissionsConfig,
    ) -> Result<Permissions> {
        let repository = workspace.repository_id().clone();
        let space = Space::from(workspace);
        let config = self.config.current();
        let agent = match mode {
            Some(mode) => Some((mode, narrowing)),
            None => recorded_agent(&space),
        };
        (self.permissions_below_parent(daemon, &config, &space, agent, Some(&repository))).await
    }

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

fn ensure_not_raised(
    (space, mode): (&str, &ModeName),
    raised: &[(PermissionKey, &'static str)],
) -> Result<()> {
    if raised.is_empty() {
        return Ok(());
    }
    let raised: Vec<String> = (raised.iter())
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    bail!(
        "converting {space} to the {mode} mode would raise permissions above yours: {}; its coordinator, where it holds them, or the user can run shoal convert",
        raised.join(", ")
    )
}

/// Neither config nor a space above changes a built-in space's permissions.
fn built_in_permissions(id: &SpaceId) -> Option<Permissions> {
    let mode = crate::config::modes::ModeName::of_built_in(id)?;
    PermissionsConfig::of_built_in_mode(&mode).map(Permissions::of_mode)
}

fn chained(space: &Space) -> ChainedMode {
    ChainedMode {
        mode: space.mode.clone(),
        given: space.narrowing,
    }
}

type RecordedAgent<'a> = (&'a ModeName, PermissionsConfig);

fn recorded_agent(space: &Space) -> Option<RecordedAgent<'_>> {
    Some((space.mode.as_ref()?, space.narrowing))
}

mod actions;

pub use actions::Grants;

#[cfg(test)]
mod tests;

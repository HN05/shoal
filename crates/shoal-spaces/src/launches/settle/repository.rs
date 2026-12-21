//! The caller's machine settles the repository before the machine the start
//! goes to, as a value every machine reads alike. `docs/design/spaces.md`
//! (Settling a start) describes it.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, anyhow};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{Launch, settling::Starts};
use shoal_protocol::space_names::SpaceSelector;

use super::elsewhere::carried_origin;
use super::step::{Asks, Step};
use crate::config::modes::{ModeName, ModeShapes};
use crate::launches::destination::{Destination, Machine};
use crate::launches::origins::named_elsewhere;
use crate::repository::NotRegistered;
use crate::scope::Caller;
use options::{Registered, RepositoryOptions};
use shoal_core::launches::fit;

mod chosen;
mod options;

pub(super) use chosen::{Chosen, Found, names_repository, needed_repository, registration};

impl Spaces {
    /// Only a name no registration here matches is looked for on other
    /// machines, so a name several registrations here carry stays refused.
    pub(super) async fn start_named_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Found>> {
        let Some(named) = crate::launches::origins::named_repository(launch) else {
            return Ok(None);
        };
        let found = self.named_repository(daemon, launch).await;
        let missing = match &found {
            Ok(Some(Found::Unregistered { .. })) => true,
            Err(error) => NotRegistered::refused(error),
            Ok(_) => false,
        };
        if !missing {
            return found;
        }
        let listed = self.listed_elsewhere(daemon, caller).await;
        match named_elsewhere(named, &listed)?.and_then(|listed| listed.url.clone()) {
            Some(url) => Ok(Some(Found::Elsewhere(url))),
            None => found,
        }
    }

    pub(super) async fn settle_start_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        (asks, starts): (Asks, Starts),
        caller: &Caller,
    ) -> Result<Step<Option<Chosen>>> {
        let found = match self.start_named_repository(daemon, launch, caller).await? {
            Some(found) => found,
            None => self.unnamed_repository(daemon, launch, caller).await?,
        };
        let found = match registration(found, asks)? {
            Step::Settled(found) => found,
            Step::Open(open) => return Ok(Step::Open(open)),
        };
        let first = (found.is_some(), asks, starts);
        if let Step::Open(open) =
            (self.mode_before_repository(daemon, launch, first, caller)).await?
        {
            return Ok(Step::Open(open));
        }
        self.picked_start_repository(daemon, launch, found, (asks, starts), caller)
            .await
    }

    async fn picked_start_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        found: Option<Chosen>,
        (asks, starts): (Asks, Starts),
        caller: &Caller,
    ) -> Result<Step<Option<Chosen>>> {
        let creates = starts == Starts::Workspace;
        let needs =
            found.is_none() && (creates || self.needs_repository(daemon, launch, caller).await?);
        if !needs {
            return Ok(Step::Settled(found));
        }
        let stays = self.stays_on_caller(daemon, launch, caller).await?;
        let options = self.repository_options(daemon, launch, caller).await?;
        chosen::repository(found, (needs, asks.picks, stays), options)
    }

    async fn unnamed_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Found> {
        let found = self.settling_repository(daemon, launch, caller).await?;
        if !matches!(found, Found::Repository(None))
            || !self.inherits_unregistered(daemon, launch).await?
        {
            return Ok(found);
        }
        let Some(SpaceSelector::Id(parent)) = &launch.parent else {
            return Ok(found);
        };
        // A parent outside the caller's scope is refused before its
        // repository is read.
        let mut named = launch.parent.clone();
        (daemon.coordination())
            .parent_below(daemon.coordination_daemon(), caller, &mut named)
            .await?;
        let url = daemon.hub().origin_url_elsewhere(parent).await?;
        let url = url.with_context(|| {
            format!("the machine of space {parent} reports no URL to clone its repository from")
        })?;
        Ok(Found::Elsewhere(url))
    }

    /// A mode the machine its facts fix does not define leaves it to the
    /// machine the start goes to.
    async fn needs_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<bool> {
        if fit::requires_repository(launch)? {
            return Ok(true);
        }
        let mode = (launch.mode.clone()).unwrap_or(ModeName::DEFAULT);
        let modes = self.repository_modes(daemon, launch, caller).await?;
        Ok(modes.get(mode.as_str()).is_some_and(|mode| mode.repository))
    }

    pub(super) async fn repository_modes(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<ModeShapes> {
        match self.launch_destination(daemon, launch, caller).await? {
            Destination::Fixed(Machine::Elsewhere(machine)) => {
                self.modes_on_machine(daemon, &machine, launch, caller)
                    .await
            }
            _ => self.local_launch_modes(daemon, launch, caller).await,
        }
    }

    async fn repository_options(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<RepositoryOptions> {
        let here = registered(daemon.repositories().all().await?).await;
        let listed = self.listed_elsewhere(daemon, caller).await;
        let only = match self.named_destination(daemon, launch).await? {
            Some(Machine::Elsewhere(machine)) => Some(machine.id),
            _ => None,
        };
        Ok(options::repository_options(here, listed, only.as_ref()))
    }

    pub(super) async fn chosen_here(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        chosen: Option<Chosen>,
        asks: Asks,
        caller: &Caller,
    ) -> Result<Step<Option<RepositoryId>>> {
        let url = match chosen {
            None => return Ok(Step::Settled(None)),
            Some(Chosen::Here(id)) => return Ok(Step::Settled(Some(id))),
            Some(Chosen::Elsewhere(url)) => url,
        };
        if self.inherits_unregistered(daemon, launch).await? {
            self.take_parent_repository(daemon, launch, caller).await?;
            let taken = launch.repository.as_deref().map(str::parse).transpose()?;
            return Ok(Step::Settled(taken));
        }
        let refusal = anyhow!(
            "repository {url} is registered only on other machines; start it on one of them with --machine <name>, or register it here with shoal repo add {url}"
        );
        let unregistered = Found::Unregistered {
            source: url,
            refusal,
        };
        Ok(match registration(unregistered, asks)? {
            Step::Open(open) => Step::Open(open),
            Step::Settled(Some(Chosen::Here(id))) => Step::Settled(Some(id)),
            Step::Settled(_) => Step::Settled(None),
        })
    }

    pub(super) async fn carried_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<RepositoryId>> {
        if let Some(origin) = carried_origin(launch) {
            let repositories = daemon.repositories().all().await?;
            let key = shoal_protocol::repository::url_key(origin);
            let found =
                crate::repository::with_origin(&repositories, &key, &shoal_git::origins()).await;
            return Ok(found.map(|repository| repository.id.clone()));
        }
        match self.settling_repository(daemon, launch, caller).await? {
            Found::Repository(found) => Ok(found),
            Found::Elsewhere(url) | Found::Unregistered { source: url, .. } => {
                anyhow::bail!("this machine has not registered repository {url}")
            }
        }
    }

    pub(super) async fn carried_here(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
    ) -> Result<Option<RepositoryId>> {
        let carries = carried_origin(launch).is_some();
        // A start that names its repository names it by the origin it
        // carries, which this machine names as its own.
        let named = carries && launch.repository.as_deref() == carried_origin(launch);
        if named {
            launch.repository = None;
        }
        // A mode without a repository goes without the one it carries.
        if carries && !self.carried_needed(daemon, launch, caller).await? {
            return Ok(None);
        }
        // A mode yet to be picked reads the config the start carries, so
        // this machine clones the repository only once a step needs it.
        // The start's arguments, or the mode it names, need it now.
        let needed_now = named || launch.mode.is_some() || fit::requires_repository(launch)?;
        let found = match self.carried_repository(daemon, launch, caller).await? {
            None if carries && needed_now => Some(self.registered_origin(daemon, launch).await?),
            found => found,
        };
        // The checks read it in the launch. A start whose arguments need no
        // repository and whose mode is yet to be picked keeps the fit they
        // ask for, which a named repository would narrow to the modes with
        // one.
        if carries && needed_now {
            name_carried(launch, found.as_ref());
        }
        Ok(found)
    }

    async fn carried_needed(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<bool> {
        let Some(mode) = &launch.mode else {
            return Ok(true);
        };
        let modes = self.launch_modes(daemon, launch, caller).await?;
        Ok(modes.get(mode.as_str()).is_none_or(|mode| mode.repository))
    }

    pub(super) async fn register_carried(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
    ) -> Result<RepositoryId> {
        let id = self.registered_origin(daemon, launch).await?;
        name_carried(launch, Some(&id));
        Ok(id)
    }

    async fn registered_origin(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
    ) -> Result<RepositoryId> {
        let origin = carried_origin(launch).context("the launch carries no origin")?;
        let repository = (daemon.repositories())
            .register_repository(origin.to_owned().into(), None, None)
            .await?;
        Ok(repository.id)
    }
}

pub(super) fn name_carried(launch: &mut Launch, found: Option<&RepositoryId>) {
    if let (None, Some(id)) = (&launch.repository, found) {
        launch.repository = Some(id.to_string());
    }
}

async fn registered(repositories: Vec<crate::model::Repository>) -> Vec<Registered> {
    let read = crate::git::origins();
    let origins = (repositories.iter()).map(|repository| read.identity_in_time(&repository.source));
    let origins = futures_util::future::join_all(origins).await;
    (repositories.into_iter().zip(origins))
        .map(|(repository, origin)| Registered { repository, origin })
        .collect()
}

//! The machine that settles the rest of a start, once its caller's machine
//! settled its repository, and the rounds that machine settles: the caller's
//! machine forwards them through the hub, carrying what only it has. See
//! `docs/design/hub.md` (Starting on another machine).
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail};
use shoal_protocol::hub::{Member, placement::Decision};
use shoal_protocol::launches::{
    Carried, CarriedCopy, Launch,
    settling::{Dialogue, SettledMachine, Settling},
};
use shoal_protocol::protocol::{LaunchMethod, Operation};
use shoal_protocol::space_names::SpaceSelector;

use super::decide::Chosen;
use crate::launches::destination::{Destination, Machine};
use crate::launches::elsewhere::unname_repository;
use crate::scope::Caller;

/// The machine that settles the rest of a start.
pub(super) enum Settles {
    Here,
    /// The hub's placement chose this other machine, which the caller
    /// names from the next round on.
    Placed(Box<Decision>),
    Elsewhere(Elsewhere),
}

/// Another machine that settles the rest of a start, and whether the hub's
/// placement chose it.
pub(super) struct Elsewhere {
    machine: Box<Member>,
    placement: Option<Box<Decision>>,
}

impl Spaces {
    /// Where the start's facts fix it, else where placement chose it in an
    /// earlier round, while that machine stays connected, else where
    /// placement chooses it now, among the machines that have the
    /// repository it `chose`.
    pub(super) async fn settling_machine(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        dialogue: &Dialogue,
        chosen: Option<&Chosen>,
        caller: &Caller,
    ) -> Result<Settles> {
        // `--here` needs the caller's machine unless the start names
        // another, as its launch records once it settles.
        let deciding = Launch {
            needs_this_machine: launch.needs_this_machine
                || (dialogue.terminal.here && launch.machine.is_none()),
            ..launch.clone()
        };
        match self.launch_destination(daemon, &deciding, caller).await? {
            Destination::Fixed(Machine::Here) => Ok(Settles::Here),
            Destination::Fixed(Machine::Elsewhere(machine)) => Ok(Settles::Elsewhere(Elsewhere {
                machine,
                placement: None,
            })),
            Destination::Placed => {
                if let Some(placed) = self.still_placed(daemon, dialogue).await? {
                    return Ok(placed);
                }
                self.place_settling(daemon, launch, dialogue, chosen, caller)
                    .await
            }
        }
    }

    /// The machine placement chose in an earlier round, unless it dropped
    /// out since.
    async fn still_placed(
        &self,
        daemon: &dyn Daemon,
        dialogue: &Dialogue,
    ) -> Result<Option<Settles>> {
        let Some(placed) =
            (dialogue.placed.as_ref()).filter(|placed| !dialogue.skipped.contains(&placed.machine))
        else {
            return Ok(None);
        };
        let Ok((machine, own)) = daemon
            .machines()
            .named_machine(placed.machine.as_ref())
            .await
        else {
            return Ok(None);
        };
        Ok(match (own, machine.connected) {
            (true, _) => Some(Settles::Here),
            (false, true) => Some(Settles::Elsewhere(Elsewhere {
                machine: Box::new(machine),
                placement: Some(placed.clone()),
            })),
            (false, false) => None,
        })
    }

    /// Asks the hub's placement, leaving out the machines the dialogue
    /// skips. A start that placement keeps here, or puts in the pool, or
    /// that the hub cannot place, settles here. One in a repository only
    /// other machines register is refused where none of them is connected.
    async fn place_settling(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        dialogue: &Dialogue,
        chosen: Option<&Chosen>,
        caller: &Caller,
    ) -> Result<Settles> {
        let Some(this) = daemon.machines().this_machine().await? else {
            return Ok(Settles::Here);
        };
        let mut placed = launch.clone();
        // Placement matches machines by the repository the start chose,
        // which may come from a space it goes below.
        if let Some(chosen) = chosen {
            unname_repository(&mut placed);
            placed.repository = Some(match chosen {
                Chosen::Here(id) => id.to_string(),
                Chosen::Elsewhere(url) => url.clone(),
            });
        }
        let request = self.placement_request(daemon, &mut placed, caller, &this.id);
        let decision = match request.await? {
            Some(mut request) => {
                request.skipped = dialogue.skipped.clone();
                daemon.machines().place_start(request).await.ok().flatten()
            }
            None => None,
        };
        let elsewhere = decision.filter(|decision| decision.machine != this.id && !decision.waits);
        match (elsewhere, chosen) {
            (Some(decision), _) => Ok(Settles::Placed(Box::new(decision))),
            (None, Some(Chosen::Elsewhere(url))) => bail!(
                "no connected machine of the hub registers repository {url}; start it once one connects, or register it here with shoal repo add {url}"
            ),
            (None, _) => Ok(Settles::Here),
        }
    }

    /// Forwards the round to the machine that settles the rest, carrying
    /// the repository by its origin, and a copy as the files it starts
    /// from. Its settled start names that machine.
    pub(super) async fn settle_elsewhere(
        &self,
        daemon: &dyn Daemon,
        mut launch: Launch,
        dialogue: &Dialogue,
        elsewhere: &Elsewhere,
        chosen: Option<&Chosen>,
        caller: &Caller,
    ) -> Result<Settling> {
        let machine = &elsewhere.machine;
        self.ensure_parent_takes_chosen(daemon, &launch, chosen)
            .await?;
        let carried = self.settling_carried(daemon, chosen, machine).await?;
        self.copy_settling(daemon, &mut launch, caller).await?;
        self.forwarded_spaces(daemon, &mut launch, caller).await?;
        unname_repository(&mut launch);
        launch.machine = None;
        // Only the launch carries a base there, with commits only this
        // machine may have, which that machine fetches as it starts.
        launch.base = None;
        launch.forwarded = Some(carried);
        let settle = LaunchMethod::Settle {
            launch: Box::new(launch),
            dialogue: dialogue.clone(),
        };
        let body = (daemon.relay())
            .ask_machine(machine, Operation::Launch(settle), caller)
            .await?;
        let mut settling = Settling::try_from(body)?;
        if let Settling::Settled(settled) = &mut settling {
            settled.machine = Some(SettledMachine {
                id: machine.id.clone(),
                name: machine.name.clone(),
                placement: elsewhere.placement.clone(),
            });
        }
        Ok(settling)
    }

    /// Refuses a repository the space the start goes below takes no space
    /// of, before that machine registers anything for it.
    async fn ensure_parent_takes_chosen(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        chosen: Option<&Chosen>,
    ) -> Result<()> {
        let Some(Chosen::Here(id)) = chosen else {
            return Ok(());
        };
        let parent = (launch.parent.as_ref()).and_then(SpaceSelector::given_id);
        let selector = id.into();
        self.ensure_parent_takes(daemon, Some(&selector), parent)
            .await
    }

    /// The repository by the URL of its origin, with the config it tracks
    /// where this machine has it.
    async fn settling_carried(
        &self,
        daemon: &dyn Daemon,
        chosen: Option<&Chosen>,
        machine: &Member,
    ) -> Result<Carried> {
        Ok(match chosen {
            None => Carried::default(),
            Some(Chosen::Elsewhere(url)) => Carried {
                origin: Some(url.clone()),
                ..Carried::default()
            },
            Some(Chosen::Here(id)) => {
                let repository = (daemon.repositories())
                    .repository(crate::repository::Selector::from(id.clone()))
                    .await?;
                let origin = crate::repository::remote_url_from_source(&repository.source).await?;
                let origin = origin.with_context(|| {
                    format!(
                        "repository {} has no origin that machine {} could clone",
                        repository.display_name(),
                        machine.name
                    )
                })?;
                Carried {
                    origin: Some(origin),
                    tracked_config: Some(daemon.repositories().tracked_config(&repository).await?),
                    ..Carried::default()
                }
            }
        })
    }

    /// A copy settles there as the copy its launch carries, from the copied
    /// workspace's HEAD, whose files the launch carries once it is sent.
    async fn copy_settling(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
    ) -> Result<()> {
        let Some(copied) = self.launch_copy(daemon, launch, caller).await? else {
            return Ok(());
        };
        let head = self.copy_head(daemon, &copied.creation.source).await?;
        (launch.copy, launch.checkpoint) = (None, None);
        launch.carried_copy = Some(CarriedCopy {
            files: head,
            name: copied.creation.name,
        });
        Ok(())
    }
}

/// The URL of the origin a launch another machine forwarded here carries.
pub(super) fn carried_origin(launch: &Launch) -> Option<&str> {
    launch.forwarded.as_ref()?.origin.as_deref()
}

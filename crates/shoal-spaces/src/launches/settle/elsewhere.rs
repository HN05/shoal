//! The machine that settles the rest of a start, once its caller's machine
//! settled its repository, and the rounds that machine settles: the caller's
//! machine forwards them through the hub, carrying what only it has. See
//! `docs/design/hub.md` (Starting on another machine).
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail};
use shoal_ids::{member_ids::MemberId, repository_ids::RepositoryId};
use shoal_protocol::hub::{
    Member,
    placement::{Decision, Placing},
};
use shoal_protocol::launches::{
    Carried, CarriedCopy, Launch,
    settling::{Dialogue, OpenChoice, SettledMachine, Settling},
};
use shoal_protocol::placement::snapshot::Request;
use shoal_protocol::protocol::{LaunchMethod, Operation};
use shoal_protocol::space_names::SpaceSelector;

use super::repository::Chosen;
use crate::launches::destination::{Destination, Machine};
use crate::launches::elsewhere::unname_repository;
use crate::log;
use crate::protocol::ConfigTarget;
use crate::scope::{Caller, Requester};

/// The machine that settles the rest of a start.
pub(super) enum Settles {
    Here,
    /// The hub's pool would keep the start, which this machine settles,
    /// under its own config, as the claimer's may differ.
    Pooled,
    /// The hub's placement chose this other machine, which the caller
    /// names from the next round on.
    Placed(Box<Decision>),
    Elsewhere(Elsewhere),
    /// The machine placement chose in an earlier round dropped out.
    DroppedOut(MemberId),
    /// What the caller answers before placement, such as the mode the
    /// start runs in, which placement weighs.
    Open(OpenChoice),
}

/// Another machine that settles the rest of a start, and whether the hub's
/// placement chose it.
pub(super) struct Elsewhere {
    machine: Box<Member>,
    placement: Option<Box<Decision>>,
}

impl Spaces {
    /// Where placement chose it in an earlier round, while that machine
    /// stays connected, so the answers that machine offered settle there,
    /// else where the start's facts fix it, else where placement chooses
    /// it now, among the machines that have the repository it `chose`.
    pub(super) async fn settling_machine(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        dialogue: &Dialogue,
        chosen: Option<&Chosen>,
        caller: &Caller,
    ) -> Result<Settles> {
        if let Some(placed) = self.still_placed(daemon, dialogue).await? {
            return Ok(placed);
        }
        // `--here`, and an agent the caller runs its own way, need the
        // caller's machine unless the start names another, as its launch
        // records once it settles.
        let runs_here =
            dialogue.terminal.here || self.runs_own_way(daemon, launch, dialogue, caller).await?;
        let deciding = Launch {
            needs_this_machine: launch.needs_this_machine
                || (runs_here && launch.machine.is_none()),
            ..launch.clone()
        };
        match self.launch_destination(daemon, &deciding, caller).await? {
            // The caller's machine settles a start that follows its copied
            // space into the hub's pool, as it settles any pooled start.
            Destination::Fixed(Machine::Here | Machine::Pool) => Ok(Settles::Here),
            Destination::Fixed(Machine::Elsewhere(machine)) => Ok(Settles::Elsewhere(Elsewhere {
                machine,
                placement: None,
            })),
            Destination::Placed => {
                let mode = self.mode_before_placement(daemon, launch, dialogue, chosen, caller);
                if let Some(open) = mode.await? {
                    return Ok(Settles::Open(open));
                }
                self.place_settling(daemon, launch, dialogue, chosen, caller)
                    .await
            }
        }
    }

    /// Whether the caller would run the agent the start names in its own
    /// terminal, outside Shoal's terminal hosts, as this machine's settings
    /// define it. Nothing attaches to such an agent from another machine.
    async fn runs_own_way(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        dialogue: &Dialogue,
        caller: &Caller,
    ) -> Result<bool> {
        let Some(agent) = &launch.agent else {
            return Ok(false);
        };
        let terminal = &dialogue.terminal;
        if !(caller.starts_in_its_terminal() && terminal.attended) {
            return Ok(false);
        }
        let settings = (daemon.settings())
            .target_settings_with_templates(ConfigTarget::Global)
            .await?;
        let integration = shoal_core::agents::agent_integration(&settings, agent);
        Ok(integration.launch().is_detached())
    }

    /// The machine placement chose in an earlier round. One that dropped
    /// out since answers so, for the caller to take back the answers it
    /// offered before placement chooses again.
    async fn still_placed(
        &self,
        daemon: &dyn Daemon,
        dialogue: &Dialogue,
    ) -> Result<Option<Settles>> {
        let Some(placed) = dialogue.placed.as_ref() else {
            return Ok(None);
        };
        let dropped = Some(Settles::DroppedOut(placed.machine.clone()));
        let Ok((machine, own)) = daemon
            .machines()
            .named_machine(placed.machine.as_ref())
            .await
        else {
            return Ok(dropped);
        };
        Ok(match (own, machine.connected) {
            (true, _) => Some(Settles::Here),
            (false, true) => Some(Settles::Elsewhere(Elsewhere {
                machine: Box::new(machine),
                placement: Some(placed.clone()),
            })),
            (false, false) => dropped,
        })
    }

    /// Asks the hub's placement, leaving out the machines the dialogue
    /// skips. Its choice, this machine too, settles the later rounds and the
    /// launch. A start the pool would hold, or that the hub cannot place,
    /// settles here, as far as this machine does not refuse it. One in a repository only other machines register is
    /// refused where none of them is connected.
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
        let placing = self
            .settling_placement(daemon, (launch, chosen), dialogue, caller, &this.id)
            .await;
        match (placing, chosen) {
            (Some(Placing::Pool(_)), _) => Ok(Settles::Pooled),
            (Some(Placing::Machine(decision)), _) => Ok(Settles::Placed(Box::new(decision))),
            (None, Some(Chosen::Elsewhere(url))) => {
                self.registering_machine(daemon, url, dialogue, caller)
                    .await
            }
            (None, _) => Ok(Settles::Here),
        }
    }

    /// Where the hub places the start, made on the machine `this`, without
    /// the machines the dialogue skips; none where the hub cannot be asked,
    /// as its launch would leave it here.
    async fn settling_placement(
        &self,
        daemon: &dyn Daemon,
        (launch, chosen): (&Launch, Option<&Chosen>),
        dialogue: &Dialogue,
        caller: &Caller,
        this: &MemberId,
    ) -> Option<Placing> {
        // One in a repository only other machines register waits in the
        // queue of the machine placement chose, since a claimer starts from
        // what this machine registers.
        let elsewhere_only = matches!(chosen, Some(Chosen::Elsewhere(_)));
        let poolable = crate::launches::pooling::poolable(launch) && !elsewhere_only;
        let request = self.chosen_request(daemon, launch, chosen, caller, this);
        match request.await {
            Ok(Some(mut request)) => {
                request.skipped = dialogue.skipped.clone();
                let placing = daemon.machines().place_start(request, poolable).await;
                placing.ok().flatten()
            }
            Ok(None) => None,
            Err(error) => {
                log!(
                    "could not place a start among the hub's machines, so it settles here: {error:#}"
                );
                None
            }
        }
    }

    /// The round of a start the hub's pool would keep, which this machine
    /// refused with `refusal`: the machine placement chooses for it among
    /// the others settles it under its own config, as one placed there
    /// would. The refusal stands where placement chooses none of them.
    pub(super) async fn settle_unpooled(
        &self,
        daemon: &dyn Daemon,
        (launch, found): (&Launch, Option<RepositoryId>),
        dialogue: &Dialogue,
        caller: &Caller,
        refusal: anyhow::Error,
    ) -> Result<Settling> {
        let Some(this) = daemon.machines().this_machine().await? else {
            return Err(refusal);
        };
        let chosen = found.map(Chosen::Here);
        let request = self.chosen_request(daemon, launch, chosen.as_ref(), caller, &this.id);
        let Ok(Some(mut request)) = request.await else {
            return Err(refusal);
        };
        request.skipped = dialogue.skipped.clone();
        match daemon.machines().place_start(request, false).await {
            Ok(Some(Placing::Machine(decision))) if decision.machine != this.id => {
                Ok(Settling::Placed {
                    decision: Box::new(decision),
                })
            }
            _ => Err(refusal),
        }
    }

    /// A connected machine that registers the origin of `url`, where a
    /// start placement found no room for waits in that machine's queue;
    /// refused where none is connected.
    async fn registering_machine(
        &self,
        daemon: &dyn Daemon,
        url: &str,
        dialogue: &Dialogue,
        caller: &Caller,
    ) -> Result<Settles> {
        let key = shoal_protocol::repository::url_key(url);
        let listed = self.listed_elsewhere(daemon, caller).await;
        let machines = daemon.machines().joined_machines().await?;
        let registering = (machines.into_iter()).find(|machine| {
            machine.connected
                && !dialogue.skipped.contains(&machine.id)
                && (listed.iter()).any(|listed| {
                    listed.machine_id == machine.id
                        && listed.origin.as_deref() == Some(key.as_str())
                })
        });
        match registering {
            Some(machine) => Ok(Settles::Elsewhere(Elsewhere {
                machine: Box::new(machine),
                placement: None,
            })),
            None => bail!(
                "no connected machine of the hub registers repository {url}; start it once one connects, or register it here with shoal repo add {url}"
            ),
        }
    }

    /// The placement request of the start, by what its arguments ask, which
    /// matches machines by the origin of the repository it chose, whatever
    /// gave it, such as the space it goes below.
    pub(super) async fn chosen_request(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        chosen: Option<&Chosen>,
        caller: &Caller,
        this: &MemberId,
    ) -> Result<Option<Request>> {
        let mut placed = launch.clone();
        let request = self
            .placement_request(daemon, &mut placed, caller, this)
            .await?;
        let Some((url, elsewhere)) = self.chosen_origin(daemon, chosen).await? else {
            return Ok(request);
        };
        if let Some(mut request) = request {
            request.origin = Some(shoal_protocol::repository::url_key(&url));
            request.origin_elsewhere = elsewhere;
            return Ok(Some(request));
        }
        // Its arguments need a repository, which it then names.
        let mut named = launch.clone();
        unname_repository(&mut named);
        named.repository = Some(url);
        self.placement_request(daemon, &mut named, caller, this)
            .await
    }

    /// The URL of the origin of the repository the start chose, and
    /// whether only other machines register it; none for one without an
    /// origin.
    async fn chosen_origin(
        &self,
        daemon: &dyn Daemon,
        chosen: Option<&Chosen>,
    ) -> Result<Option<(String, bool)>> {
        Ok(match chosen {
            None => None,
            Some(Chosen::Elsewhere(url)) => Some((url.clone(), true)),
            Some(Chosen::Here(id)) => {
                let repository = (daemon.repositories())
                    .repository(crate::repository::Selector::from(id.clone()))
                    .await?;
                let url = shoal_git::origins().source_url(&repository.source).await?;
                url.map(|url| (url, false))
            }
        })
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
        let named = crate::launches::origins::named_repository(&launch).is_some();
        let carried = self
            .settling_carried(daemon, (chosen, named), machine)
            .await?;
        if !self.copies_there(daemon, &launch, machine).await? {
            self.copy_settling(daemon, &mut launch, caller).await?;
        }
        self.forwarded_spaces(daemon, &mut launch, caller).await?;
        unname_repository(&mut launch);
        // A repository the start names stays named, by its origin's URL, so
        // that machine offers only the modes that take one.
        if named {
            launch.repository = carried.origin.clone();
        }
        launch.machine = None;
        launch.forwarded = Some(carried);
        let settle = LaunchMethod::Settle {
            launch: Box::new(launch),
            dialogue: dialogue.clone(),
        };
        let asked = (daemon.relay())
            .ask_machine(machine, Operation::Launch(settle), caller)
            .await;
        // A machine placement chose that dropped out before the round left
        // is placed again, as one found gone before it.
        let body = match asked {
            Err(error) if elsewhere.placement.is_some() && daemon.relay().never_sent(&error) => {
                let machine = machine.id.clone();
                return Ok(Settling::DroppedOut { machine });
            }
            asked => asked?,
        };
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
        self.ensure_parent_takes(
            daemon,
            Some(&selector),
            &shoal_ids::space_ids::SpaceId::or_root(parent),
        )
        .await
    }

    /// The repository by the URL of its origin, with the config it tracks
    /// where this machine has it. One the start does not name and that has
    /// no origin, as its checkout gave it, goes as none, which a mode
    /// without a repository needs none of there.
    async fn settling_carried(
        &self,
        daemon: &dyn Daemon,
        (chosen, named): (Option<&Chosen>, bool),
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
                let origin = shoal_git::origins().source_url(&repository.source).await?;
                if origin.is_none() && !named {
                    return Ok(Carried::default());
                }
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

    /// A settled start the hub's placement kept on this machine names it,
    /// so its launch goes nowhere else.
    pub(super) async fn placed_here(
        &self,
        daemon: &dyn Daemon,
        mut settling: Settling,
        dialogue: &Dialogue,
    ) -> Result<Settling> {
        let (Settling::Settled(settled), Some(placed)) = (&mut settling, &dialogue.placed) else {
            return Ok(settling);
        };
        let Some(this) = daemon.machines().this_machine().await? else {
            return Ok(settling);
        };
        if placed.machine == this.id && settled.machine.is_none() {
            settled.machine = Some(SettledMachine {
                id: this.id,
                name: placed.name.clone(),
                placement: Some(placed.clone()),
            });
        }
        Ok(settling)
    }
}

/// The URL of the origin a launch another machine forwarded here carries.
pub(super) fn carried_origin(launch: &Launch) -> Option<&str> {
    launch.forwarded.as_ref()?.origin.as_deref()
}

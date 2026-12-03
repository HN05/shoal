//! Settling a start's launch with its caller, one round at a time. Each
//! round runs the steps on the launch with the answers so far, and ends at
//! the first refusal or open choice, else with the settled start. What the
//! arguments refuse comes first, a repository they name included, then the
//! spaces the start copies, starts in or forks from, then its repository and
//! the machine it goes to, which settles what its settings refuse or leave
//! open; the mode comes before the choices it decides.
//! `docs/design/spaces.md` (Settling a start) describes the dialogue.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{
    Launch,
    settling::{Dialogue, OpenChoice, Settled, Settling, Starts},
};
use std::ops::ControlFlow;

use crate::{
    config::modes::{ModeName, ModeShapes},
    model::Workspace,
    protocol::ConfigTarget,
    scope::{Caller, Requester},
};
use decide::{Asks, ModeChoice, Picked, Source, Step};
use elsewhere::{Settles, carried_origin};
use settings::SoFar;
use shoal_core::launches::{self, SpaceRepository, fit};

mod agent;
mod decide;
mod elsewhere;
mod placing;
mod reads;
mod repository;
mod settings;
mod spaces;

/// The value a step settles, or the end of the round with the choice it
/// leaves open.
macro_rules! settled {
    ($step:expr) => {
        match $step {
            Step::Settled(value) => value,
            Step::Open(open) => return Ok(Settling::Open(open)),
        }
    };
}

/// What every step of a round reads of the round so far.
struct Round<'a> {
    dialogue: &'a Dialogue,
    /// The launch as its caller sent it, with its arguments decided.
    given: &'a Launch,
    asks: Asks,
    /// The launch carries the origin of a repository this machine has not
    /// registered, which it registers as it launches the start.
    carries_origin: bool,
    /// The launch names the space it goes below, or forks it, rather than
    /// taking a scoped caller's own.
    names_parent: bool,
    caller: &'a Caller,
    /// The environment the daemon inherited.
    inherited: &'a shoal_core::env::Environment,
}

impl Spaces {
    /// One round of the dialogue that settles `launch` with its caller. The
    /// caller's machine settles what every machine reads alike, the spaces
    /// the start names and its repository, then the machine the start goes
    /// to, which settles the rest.
    pub async fn settle_launch(
        &self,
        daemon: &dyn Daemon,
        mut launch: Launch,
        dialogue: &Dialogue,
        caller: &Caller,
    ) -> Result<Settling> {
        settled!(decide::arguments(&mut launch, dialogue)?);
        let given = launch.clone();
        let below_repository = self.below_repository(daemon, &launch).await?;
        let asks = Asks::of(dialogue, caller.registers_repositories(), below_repository);
        // A repository the arguments name holds whatever spaces follow.
        let forwarded = launch.forwarded.is_some();
        if !forwarded
            && let Some(named) = self.start_named_repository(daemon, &launch, caller).await?
        {
            settled!(decide::registration(named, asks)?);
            self.check_named_mode(daemon, &launch, caller).await?;
        }
        self.refuse_named_outsiders(daemon, &launch, caller).await?;
        settled!(
            self.settle_given_spaces(daemon, &mut launch, asks.picks, caller)
                .await?
        );
        let names_parent = launch.parent.is_some();
        self.place_below(daemon, &mut launch, caller).await?;
        let found = match forwarded {
            true => {
                // Refuses one that needs its caller's machine.
                self.launch_destination(daemon, &launch, caller).await?;
                self.carried_here(daemon, &mut launch, caller).await?
            }
            false => {
                match (self.settle_on_caller(
                    daemon,
                    &mut launch,
                    (dialogue, asks, names_parent),
                    caller,
                ))
                .await?
                {
                    ControlFlow::Continue(found) => found,
                    ControlFlow::Break(settling) => return Ok(settling),
                }
            }
        };
        let carries_origin = forwarded && found.is_none() && carried_origin(&launch).is_some();
        let round = Round {
            dialogue,
            given: &given,
            asks,
            carries_origin,
            names_parent,
            caller,
            inherited: self.config.inherited(),
        };
        let settling = match dialogue.starts {
            Starts::Agent => self.settle_agent_start(daemon, launch, found, &round).await,
            Starts::Workspace => self.settle_created(daemon, launch, found, &round).await,
        };
        self.placed_here(daemon, settling?, dialogue).await
    }

    /// Refuses a mode the named repository does not define, or whose kind
    /// refuses the launch, before a picker opens for a space the start
    /// copies or forks, which leaves that repository's modes as they are.
    /// Only a start that stays here reads this machine's modes; the
    /// workspace `--in` names defines its own.
    async fn check_named_mode(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<()> {
        let Some(mode) = (launch.mode.as_ref()).filter(|_| launch.in_workspace.is_none()) else {
            return Ok(());
        };
        let alone = daemon.machines().other_machines().await.is_empty();
        if !alone && !self.stays_on_caller(daemon, launch, caller).await? {
            return Ok(());
        }
        let modes = self.launch_modes(daemon, launch, caller).await?;
        decide::ensure_fits(launch, mode, &modes)
    }

    /// The start's repository, then the machine that settles the rest: here,
    /// which goes on with the repository, else another machine, whose
    /// answer ends the round. A creation starts no agent, so it stays with
    /// its caller.
    async fn settle_on_caller(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        (dialogue, asks, names_parent): (&Dialogue, Asks, bool),
        caller: &Caller,
    ) -> Result<ControlFlow<Settling, Option<RepositoryId>>> {
        let settling = (asks, dialogue.starts);
        let chosen = match self
            .settle_start_repository(daemon, launch, settling, caller)
            .await?
        {
            Step::Settled(chosen) => chosen,
            Step::Open(open) => return Ok(ControlFlow::Break(Settling::Open(open))),
        };
        let settles = match dialogue.starts {
            Starts::Agent => {
                let named = decide::as_named(launch, names_parent);
                (self.settling_machine(daemon, &named, dialogue, chosen.as_ref(), caller)).await?
            }
            Starts::Workspace => Settles::Here,
        };
        let elsewhere = match settles {
            Settles::Here => None,
            Settles::Placed(decision) => {
                return Ok(ControlFlow::Break(Settling::Placed { decision }));
            }
            Settles::DroppedOut(machine) => {
                return Ok(ControlFlow::Break(Settling::DroppedOut { machine }));
            }
            Settles::Elsewhere(elsewhere) => Some(elsewhere),
        };
        if let Some(elsewhere) = elsewhere {
            let launch = launch.clone();
            let settled = self.settle_elsewhere(
                daemon,
                launch,
                dialogue,
                &elsewhere,
                chosen.as_ref(),
                caller,
            );
            return Ok(ControlFlow::Break(settled.await?));
        }
        Ok(
            match self
                .chosen_here(daemon, launch, chosen, asks, caller)
                .await?
            {
                Step::Settled(found) => ControlFlow::Continue(found),
                Step::Open(open) => ControlFlow::Break(Settling::Open(open)),
            },
        )
    }

    /// The space a new space goes below, which is the caller's own unless it
    /// names another, and its spaces by ID.
    async fn place_below(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
    ) -> Result<()> {
        if launch.in_workspace.is_none() {
            daemon
                .coordination()
                .parent_below(daemon.coordination_daemon(), caller, &mut launch.parent)
                .await?;
        }
        self.select_launch_spaces(daemon, launch).await
    }

    /// Whether the launch goes below a space in a repository, whose
    /// children take that repository; a master session takes them in any.
    async fn below_repository(&self, daemon: &dyn Daemon, launch: &Launch) -> Result<bool> {
        Ok(match &launch.parent {
            Some(parent) => {
                self.parent_repository(daemon, parent).await? != SpaceRepository::Without
            }
            None => false,
        })
    }

    /// A start's agent: the items it picks, its mode, the existing
    /// workspace it goes into, its repository, its source and its agent.
    async fn settle_agent_start(
        &self,
        daemon: &dyn Daemon,
        mut launch: Launch,
        found: Option<RepositoryId>,
        round: &Round<'_>,
    ) -> Result<Settling> {
        let modes = self.launch_modes(daemon, &launch, round.caller).await?;
        if let Some(picked) = decide::picked_item(&launch) {
            return self
                .open_item(daemon, &launch, (picked, found), &modes, round)
                .await;
        }
        let choice = self.mode_choice(daemon, &launch, round).await?;
        let found =
            (self.chosen_repository(daemon, &mut launch, &choice, found, &modes, round)).await?;
        let so_far = SoFar {
            found: found.as_ref(),
            modes: &modes,
            mode: None,
            workspace: None,
        };
        self.check_agent(daemon, &launch, so_far, round).await?;
        let workspace = settled!(self.checked(daemon, &launch, round).await?);
        let modes = match &workspace {
            Some(workspace) => self.workspace_modes(daemon, workspace).await?,
            None => modes,
        };
        let mode = settled!(chosen_mode(&launch, choice, &modes)?);
        launch.mode = Some(mode.clone());
        decide::ensure_fits(&launch, &mode, &modes)?;
        let configured = decide::configured(&launch, &mode, &modes)?;
        let found = (self.mode_repository(daemon, &mut launch, configured, found, round)).await?;
        let worker = decide::starts_workspace(configured);
        if worker && workspace.is_none() {
            let asks = round.asks.picks && found.is_some();
            settled!(
                self.open_source(daemon, &launch, found.as_ref(), asks, round)
                    .await?
            );
        }
        let so_far = SoFar {
            found: found.as_ref(),
            modes: &modes,
            mode: configured,
            workspace: workspace.as_ref(),
        };
        let settings = self.start_settings(daemon, &launch, so_far, round).await?;
        let agent = settled!(self.settled_agent(&launch, &settings, round));
        let issue_linked = worker && decide::links_issue(workspace.as_ref());
        let started = (&mode, agent.as_ref());
        let placing = placing::settled_placing(&settings, started, issue_linked, round)?;
        Ok(Settling::Settled(Box::new(Settled {
            mode,
            agent,
            placing,
            machine: None,
        })))
    }

    /// A workspace without an agent, in the worker's mode: its repository,
    /// what the daemon refuses of it, and its source.
    async fn settle_created(
        &self,
        daemon: &dyn Daemon,
        mut launch: Launch,
        found: Option<RepositoryId>,
        round: &Round<'_>,
    ) -> Result<Settling> {
        if let Some(picked) = decide::picked_item(&launch) {
            let modes = self.launch_modes(daemon, &launch, round.caller).await?;
            return self
                .open_item(daemon, &launch, (picked, found), &modes, round)
                .await;
        }
        let found = match decide::needed_repository(found, true, round.carries_origin)? {
            None if round.carries_origin => Some(self.register_carried(daemon, &mut launch).await?),
            found => found,
        };
        // The daemon checks a creation as the workspace of a worker's start.
        launch.mode = Some(ModeName::DEFAULT);
        if round.asks.prompts {
            let checked = decide::as_named(&launch, round.names_parent);
            self.check_creation_launch(daemon, checked, round.caller)
                .await?;
        }
        settled!(
            self.open_source(daemon, &launch, found.as_ref(), round.asks.picks, round)
                .await?
        );
        Ok(Settling::Settled(Box::new(Settled {
            mode: ModeName::DEFAULT,
            agent: None,
            placing: Default::default(),
            machine: None,
        })))
    }

    /// The issue, PR or CI run the launch asks for without naming it, which
    /// what its named mode, and a start's agent, refuse comes before. Only a caller that
    /// picks gets it, in the repository the launch has or it picks first.
    async fn open_item(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        (picked, found): (Picked, Option<RepositoryId>),
        modes: &ModeShapes,
        round: &Round<'_>,
    ) -> Result<Settling> {
        if let Some(mode) = &launch.mode {
            decide::ensure_fits(launch, mode, modes)?;
        }
        anyhow::ensure!(round.asks.picks, picked.unpicked());
        let needs = fit::requires_repository(launch)?;
        let found = decide::needed_repository(found, needs, round.carries_origin)?;
        let found = match (found, round.carries_origin) {
            (None, true) => Some(self.register_carried(daemon, &mut launch.clone()).await?),
            (found, _) => found,
        };
        if round.dialogue.starts == Starts::Agent {
            let so_far = SoFar {
                found: found.as_ref(),
                modes,
                mode: None,
                workspace: None,
            };
            self.check_agent(daemon, launch, so_far, round).await?;
        }
        let repository = found.ok_or_else(|| picked.without_repository())?;
        let open = self
            .item_options(daemon, launch, picked, &repository, modes, round.caller)
            .await?;
        Ok(Settling::Open(open))
    }

    /// The labels of its item read only where the launch names no mode.
    async fn mode_choice(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        round: &Round<'_>,
    ) -> Result<ModeChoice> {
        let named = (launch.mode.clone()).or_else(|| launches::setup_mode(launch));
        let labelled = match &named {
            Some(_) => shoal_protocol::launches::LabelledMode::Unlabelled,
            None => {
                self.labelled_launch_mode(daemon, launch, round.caller)
                    .await?
            }
        };
        let default = launches::default_mode(launch);
        decide::mode(named, labelled, round.asks.picks, default)
    }

    /// A named mode refuses what it cannot take and puts the mode in the
    /// launch, whose checks then read no labels again; the repository is
    /// then the one that mode needs. A mode the caller picks later needs
    /// the one the arguments call for.
    async fn chosen_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        choice: &ModeChoice,
        found: Option<RepositoryId>,
        modes: &ModeShapes,
        round: &Round<'_>,
    ) -> Result<Option<RepositoryId>> {
        let Some(mode) = choice.named() else {
            let needs = fit::requires_repository(launch)?;
            return decide::needed_repository(found, needs, round.carries_origin);
        };
        decide::ensure_fits(launch, mode, modes)?;
        launch.mode = Some(mode.clone());
        let configured = decide::configured(launch, mode, modes)?;
        (self.mode_repository(daemon, launch, configured, found, round)).await
    }

    /// None for a mode without a repository. A chat in an existing
    /// workspace's worktree takes the workspace's, and a setup's mode, which
    /// its setup settles, needs none of its own. A mode that needs one
    /// takes the origin the launch carries, which this machine registers
    /// now, since the start's checks read the repository.
    async fn mode_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        configured: Option<&crate::config::modes::ModeShape>,
        found: Option<RepositoryId>,
        round: &Round<'_>,
    ) -> Result<Option<RepositoryId>> {
        if configured.is_some_and(|mode| !mode.repository) {
            return Ok(None);
        }
        if launch.in_workspace.is_some() {
            return Ok(found);
        }
        let needs = configured.is_some();
        match decide::needed_repository(found, needs, round.carries_origin)? {
            None if needs && round.carries_origin => {
                self.register_carried(daemon, launch).await.map(Some)
            }
            found => {
                // The mode reads the repository a forwarded launch carried.
                if needs && launch.forwarded.is_some() {
                    repository::name_carried(launch, found.as_ref());
                }
                Ok(found)
            }
        }
    }

    /// The existing workspace the start goes into, refusing what the launch
    /// refuses there. Its stopped or asleep agent the launch does not
    /// replace is the caller's to resume or replace, once nothing else
    /// refuses the replacing launch.
    async fn checked(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        round: &Round<'_>,
    ) -> Result<Step<Option<Workspace>>> {
        let launch = &decide::as_named(launch, round.names_parent);
        let error = match self
            .check_launch(daemon, launch.clone(), round.caller)
            .await
        {
            Ok(workspace) => return Ok(Step::Settled(workspace)),
            Err(error) => error,
        };
        if !decide::asks_about_stopped(&error, round.asks.prompts) {
            return Err(error);
        }
        let replacing = Launch {
            replace: true,
            ..launch.clone()
        };
        let workspace = (self.check_launch(daemon, replacing, round.caller).await?)
            .context("the start goes into no existing workspace")?;
        Ok(Step::Open(OpenChoice::StoppedAgent {
            id: workspace.id,
            number: workspace.number,
        }))
    }

    async fn workspace_modes(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<ModeShapes> {
        let target = ConfigTarget::Space(shoal_protocol::space_names::SpaceSelector::id(
            &workspace.id,
        ));
        let settings = daemon
            .settings()
            .target_settings_with_templates(target)
            .await?;
        Ok(crate::config::modes::shapes(&settings.modes))
    }

    /// What a new workspace starts from, which the caller picks where the
    /// launch names nothing and `asks` holds.
    async fn open_source(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        found: Option<&RepositoryId>,
        asks: bool,
        round: &Round<'_>,
    ) -> Result<Step<()>> {
        Ok(match decide::source(launch, round.dialogue, asks)? {
            Source::Settled => Step::Settled(()),
            Source::Name => Step::Open(OpenChoice::BranchName { refused: None }),
            Source::Pick => Step::Open(OpenChoice::Source),
            Source::Branch => {
                let repository = found.context("a source is picked in a repository")?;
                let branches = self
                    .branch_options(daemon, repository, round.caller)
                    .await?;
                Step::Open(OpenChoice::Branch { options: branches })
            }
        })
    }
}

/// The mode of the start: the named one, which `modes` must define unless
/// a setup settles it, else one the caller picks among those that fit.
fn chosen_mode(launch: &Launch, choice: ModeChoice, modes: &ModeShapes) -> Result<Step<ModeName>> {
    match choice {
        ModeChoice::Named(mode) => {
            decide::configured(launch, &mode, modes)?;
            Ok(Step::Settled(mode))
        }
        ModeChoice::Pick(several) => {
            decide::picked_mode(modes, fit::fit(launch)?, several.as_ref())
        }
    }
}

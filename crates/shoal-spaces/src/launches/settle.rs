//! Settling a start's launch with its caller, one round at a time. Each
//! round runs the steps on the launch with the answers so far, and ends at
//! the first refusal or open choice, else with the settled start. What a
//! launch refuses comes before what it asks, and the mode before the
//! choices it decides. `docs/design/spaces.md` (Settling a start) describes
//! the dialogue.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{
    Launch, SpaceChoice,
    settling::{Dialogue, OpenChoice, Settled, Settling, Starts},
};
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    config::modes::{ModeName, ModeShapes},
    model::{Repository, Workspace},
    protocol::ConfigTarget,
    scope::{Caller, Requester},
};
use decide::{Asks, ModeChoice, Pickable, Picked, Source, Step};
use shoal_core::launches::{self, SpaceRepository, fit};

mod decide;
mod reads;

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
    asks: Asks,
    /// Who settles a repository the start needs and found none of.
    pickable: Pickable,
    /// The start goes to another joined machine, as it names or its
    /// blockers do, which checks and picks its own agent.
    elsewhere: bool,
    repositories: Vec<Repository>,
    caller: &'a Caller,
}

impl Spaces {
    /// One round of the dialogue that settles `launch` with its caller.
    pub async fn settle_launch(
        &self,
        daemon: &dyn Daemon,
        mut launch: Launch,
        dialogue: &Dialogue,
        caller: &Caller,
    ) -> Result<Settling> {
        settled!(decide::arguments(&mut launch, dialogue)?);
        let below_repository = self.below_repository(daemon, &launch).await?;
        let asks = Asks::of(dialogue, caller.registers_repositories(), below_repository);
        if dialogue.arguments_only {
            return self.check_arguments(daemon, launch, asks, caller).await;
        }
        let elsewhere = self.place_settling(daemon, &mut launch, caller).await?;
        let found = self.settling_repository(daemon, &launch, caller).await?;
        let found = settled!(decide::registration(found, asks)?);
        let unregistered = self.below_unregistered(daemon, &launch).await?;
        let round = Round {
            dialogue,
            asks,
            pickable: decide::pickable(elsewhere || unregistered, asks),
            elsewhere,
            repositories: daemon.repositories().all().await?,
            caller,
        };
        match dialogue.starts {
            Starts::Agent => self.settle_agent_start(daemon, launch, found, &round).await,
            Starts::Workspace => self.settle_created(daemon, launch, found, &round).await,
        }
    }

    /// What a round that checks only the arguments refuses: a repository
    /// they name or link that none registered is, which the caller may
    /// register first, and what the kind of space of the mode they name
    /// cannot take.
    async fn check_arguments(
        &self,
        daemon: &dyn Daemon,
        mut launch: Launch,
        asks: Asks,
        caller: &Caller,
    ) -> Result<Settling> {
        let found = self.settling_repository(daemon, &launch, caller).await?;
        settled!(decide::registration(found, asks)?);
        let named = reads::names_its_repository(&launch);
        self.check_named_mode(daemon, &mut launch, named, caller)
            .await?;
        Ok(Settling::Checked)
    }

    /// Refuses a mode the launch names whose kind of space cannot take its
    /// arguments, or that the machine it goes to does not define where the
    /// arguments `named` its repository. A repository it names that defines
    /// the mode is registered by then. One it inherits may still change
    /// with what the caller's own pickers fill in, such as a fork's parent.
    async fn check_named_mode(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        named: bool,
        caller: &Caller,
    ) -> Result<()> {
        let Some(mode) = launch.mode.clone() else {
            return Ok(());
        };
        // A bare `--in` outside a workspace leaves the workspace, and so
        // its modes, to the caller's picker.
        if launch.in_workspace == Some(SpaceChoice::Current) {
            let Some(workspace) = self.launch_directory_workspace(launch).await? else {
                return Ok(());
            };
            launch.in_workspace = Some(SpaceChoice::Space(SpaceSelector::Id(workspace)));
        }
        self.route_to_blockers(daemon, launch, caller).await?;
        let modes = self.launch_modes(daemon, launch, caller).await?;
        let known = named || launch.in_workspace.is_some();
        decide::named_mode_fits(launch, &mode, &modes, known)
    }

    /// Where the launch goes before its steps read anything: the machine
    /// its blockers run on, the space a new space goes below, which for a
    /// scoped caller is its own unless it names another, its spaces by ID,
    /// and the repository of a parent another machine runs, which this
    /// machine registers. Returns whether
    /// it goes to another machine, which settles the rest there.
    async fn place_settling(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        caller: &Caller,
    ) -> Result<bool> {
        self.route_to_blockers(daemon, launch, caller).await?;
        if self.launches_elsewhere(daemon, launch).await? {
            return Ok(true);
        }
        if launch.in_workspace.is_none() && !caller.reaches_every_space() {
            daemon
                .coordination()
                .parent_below(daemon.coordination_daemon(), caller, &mut launch.parent)
                .await?;
        }
        self.select_launch_spaces(daemon, launch).await?;
        self.take_parent_repository(daemon, launch, caller).await?;
        Ok(false)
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

    /// Whether the launch goes below another machine's space in a
    /// repository this machine has not registered.
    async fn below_unregistered(&self, daemon: &dyn Daemon, launch: &Launch) -> Result<bool> {
        Ok(match &launch.parent {
            Some(parent) => {
                self.parent_repository(daemon, parent).await? == SpaceRepository::Unregistered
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
        let found = settled!(self.chosen_repository(&mut launch, &choice, found, &modes, round)?);
        self.check_agent(daemon, &launch, (found.as_ref(), &modes), round)
            .await?;
        let workspace = match round.asks.prompts {
            true => settled!(self.checked(daemon, &launch, round).await?),
            false => None,
        };
        let modes = match &workspace {
            Some(workspace) => self.workspace_modes(daemon, workspace).await?,
            None => modes,
        };
        let mode = settled!(chosen_mode(&launch, choice, &modes)?);
        launch.mode = Some(mode.clone());
        decide::ensure_fits(&launch, &mode, &modes)?;
        let configured = decide::configured(&launch, &mode, &modes)?;
        let found = settled!(self.mode_repository(&launch, configured, found, round)?);
        let worker = decide::starts_workspace(configured);
        if worker && workspace.is_none() {
            let asks = round.asks.picks && found.is_some();
            settled!(
                self.open_source(daemon, &launch, found.as_ref(), asks, round)
                    .await?
            );
        }
        // A request another machine forwarded here names this machine's
        // repository by an ID only it knows.
        let hosted_here = (decide::hosts_chat(&launch, &modes) && launch.forwarded.is_none())
            .then_some(found.as_ref())
            .flatten();
        let target = match settled_target(configured, workspace.as_ref(), hosted_here) {
            Some(target) => target,
            None => {
                self.launch_target(daemon, &launch, found.as_ref(), round)
                    .await?
            }
        };
        let agent_target = self.agent_target(daemon, &launch, (found.as_ref(), &modes), round);
        let agent_target = agent_target.await?;
        let agent = settled!(
            self.settled_agent(daemon, &launch, &agent_target, round)
                .await?
        );
        let issue_linked = worker && decide::links_issue(workspace.as_ref());
        Ok(Settling::Settled(Box::new(Settled {
            target,
            mode,
            agent,
            issue_linked,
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
        let options = round.repositories.clone();
        let found = settled!(decide::repository(found, true, round.pickable, options)?);
        // The daemon checks a creation as the workspace of a worker's start.
        launch.mode = Some(ModeName::DEFAULT);
        if round.asks.prompts {
            self.check_creation_launch(daemon, launch.clone(), round.caller)
                .await?;
        }
        settled!(
            self.open_source(daemon, &launch, found.as_ref(), round.asks.picks, round)
                .await?
        );
        let target = match found {
            Some(found) => ConfigTarget::Repository(found.into()),
            None => ConfigTarget::Global,
        };
        Ok(Settling::Settled(Box::new(Settled {
            target,
            mode: ModeName::DEFAULT,
            agent: None,
            issue_linked: false,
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
        let options = round.repositories.clone();
        let needs = fit::requires_repository(launch)?;
        let found = settled!(decide::repository(found, needs, round.pickable, options)?);
        if round.dialogue.starts == Starts::Agent {
            self.check_agent(daemon, launch, (found.as_ref(), modes), round)
                .await?;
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
        let labelled = match &launch.mode {
            Some(_) => shoal_protocol::launches::LabelledMode::Unlabelled,
            None => {
                self.labelled_launch_mode(daemon, launch, round.caller)
                    .await?
            }
        };
        let default = launches::default_mode(launch);
        decide::mode(launch.mode.clone(), labelled, round.asks.picks, default)
    }

    /// A named mode refuses what it cannot take and puts the mode in the
    /// launch, whose checks then read no labels again; the repository is
    /// then the one that mode needs. A mode the caller picks later needs
    /// the one the arguments call for.
    fn chosen_repository(
        &self,
        launch: &mut Launch,
        choice: &ModeChoice,
        found: Option<RepositoryId>,
        modes: &ModeShapes,
        round: &Round<'_>,
    ) -> Result<Step<Option<RepositoryId>>> {
        let Some(mode) = choice.named() else {
            let needs = fit::requires_repository(launch)?;
            let options = round.repositories.clone();
            return decide::repository(found, needs, round.pickable, options);
        };
        decide::ensure_fits(launch, mode, modes)?;
        launch.mode = Some(mode.clone());
        let configured = decide::configured(launch, mode, modes)?;
        self.mode_repository(launch, configured, found, round)
    }

    /// None for a mode without a repository. A chat in an existing
    /// workspace's worktree takes the workspace's, and a setup's mode, which
    /// its setup settles, needs none of its own.
    fn mode_repository(
        &self,
        launch: &Launch,
        configured: Option<&crate::config::modes::ModeShape>,
        found: Option<RepositoryId>,
        round: &Round<'_>,
    ) -> Result<Step<Option<RepositoryId>>> {
        if configured.is_some_and(|mode| !mode.repository) {
            return Ok(Step::Settled(None));
        }
        if launch.in_workspace.is_some() {
            return Ok(Step::Settled(found));
        }
        let options = round.repositories.clone();
        decide::repository(found, configured.is_some(), round.pickable, options)
    }

    /// Refuses an agent that is off or that no command starts, a model it
    /// cannot take, and an agent that cannot start from the fork the launch
    /// names, under the settings of where it goes so far. Whether its
    /// programs are installed the launch checks where it runs. Another
    /// machine checks its own.
    async fn check_agent(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        (found, modes): (Option<&RepositoryId>, &ModeShapes),
        round: &Round<'_>,
    ) -> Result<()> {
        if round.elsewhere {
            return Ok(());
        }
        let target = self
            .agent_target(daemon, launch, (found, modes), round)
            .await?;
        let settings = daemon
            .settings()
            .target_settings_with_templates(target)
            .await?;
        let default = settings.agent.default.clone();
        let Some(agent) = launch.agent.clone().or(default) else {
            return Ok(());
        };
        crate::agents::ensure_known(&agent, &settings)?;
        let model = crate::agents::resolve_model(&settings, &agent, launch.model.clone());
        crate::agents::check_model(&settings, &agent, &model)?;
        if launch.fork.is_some() {
            crate::agents::ensure_forks(&settings, &agent)?;
        }
        Ok(())
    }

    /// Whose settings a start runs under before its mode and workspace are
    /// settled: the existing workspace it names or whose branch it names,
    /// else its repository's, else the global config. A chat in a
    /// workspace's worktree runs under its repository's.
    async fn agent_target(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        (found, modes): (Option<&RepositoryId>, &ModeShapes),
        round: &Round<'_>,
    ) -> Result<ConfigTarget> {
        let hosted = decide::hosts_chat(launch, modes);
        let launch = match hosted {
            true => Launch {
                in_workspace: None,
                ..launch.clone()
            },
            false => launch.clone(),
        };
        self.launch_target(daemon, &launch, found, round).await
    }

    /// Whose settings the launch names: the existing workspace it starts
    /// in, else the one that has the branch it names, else its
    /// repository's, else the global config.
    async fn launch_target(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        found: Option<&RepositoryId>,
        round: &Round<'_>,
    ) -> Result<ConfigTarget> {
        if let Some(target) = launches::shape::workspace_target(launch) {
            return Ok(target);
        }
        let repository = (round.repositories.iter())
            .find(|repository| Some(&repository.id) == found)
            .cloned();
        let workspaces = match &launch.branch {
            Some(_) => self.launch_workspaces(daemon, round.caller).await?,
            None => Vec::new(),
        };
        launches::shape::repository_target(launch, repository, &workspaces).await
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

    /// The agent the start runs: the one it names, else the default under
    /// the settings of `target`, else one the caller picks. Another machine
    /// settles its own, and one the hub may place the start on may have a
    /// default, so a start without any leaves its agent to the launch.
    async fn settled_agent(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        target: &ConfigTarget,
        round: &Round<'_>,
    ) -> Result<Step<Option<crate::agent::Agent>>> {
        if round.elsewhere {
            return Ok(Step::Settled(launch.agent.clone()));
        }
        let settings = (daemon.settings())
            .target_settings_with_templates(target.clone())
            .await?;
        let default = settings.agent.default.clone();
        if let Some(agent) = launch.agent.clone().or(default) {
            return Ok(Step::Settled(Some(agent)));
        }
        let installed = match round.asks.picks {
            true => reads::installed_agents(&settings, launch),
            false => Vec::new(),
        };
        Ok(decide::agent_choice(installed))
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

/// Whose settings place the settled start's agent where its mode or the
/// existing workspace it goes into decide them: the global config for a
/// mode without a repository, the repository's of `hosted_here`, a chat in
/// a worktree on this machine, which runs under them, else the
/// workspace's, which names the machine that has it. None leaves them to
/// the launch.
fn settled_target(
    configured: Option<&crate::config::modes::ModeShape>,
    workspace: Option<&Workspace>,
    hosted_here: Option<&RepositoryId>,
) -> Option<ConfigTarget> {
    if configured.is_some_and(|mode| !mode.repository) {
        return Some(ConfigTarget::Global);
    }
    if let Some(repository) = hosted_here {
        return Some(ConfigTarget::Repository(repository.clone().into()));
    }
    let workspace = workspace?;
    Some(ConfigTarget::Space(
        shoal_protocol::space_names::SpaceSelector::id(&workspace.id),
    ))
}

#[cfg(test)]
mod tests;

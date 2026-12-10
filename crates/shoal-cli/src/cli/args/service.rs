//! Arguments of `shoal config`, `shoal update` and `shoal daemon`.
use crate::cli::args::space_arg::SpaceArg;
use std::{ffi::OsString, path::PathBuf};

use clap::{Args, Subcommand};

use crate::{
    agent::Agent,
    cli::args::{AgentParser, ModelArgs},
    protocol::ExitWhen,
};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ServiceCommand {
    /// Show and change Shoal configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Install the latest GitHub release, or the one --version names, here or on the hub.
    ///
    /// On a machine joined to a hub, the hub installs it, and the machines that follow its
    /// version install it too. Elsewhere, it replaces this machine's downloaded shoal. --version
    /// installs exactly that release, older or newer. A Homebrew installation is refused: run
    /// brew upgrade hn05/tap/shoal there.
    Update(UpdateArgs),
    /// Install, start, stop or restart the local daemon.
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },
    /// Pair your machines and devices into a network through its hub, join it and leave it.
    Network {
        #[command(subcommand)]
        command: super::network::NetworkCommand,
    },
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
    /// The release to install, such as 0.40.2.
    #[arg(long, short = 'V', value_name = "VERSION")]
    pub version: Option<String>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ConfigCommand {
    /// Set config values using TOML dotted keys (global by default), saved together.
    Set(ConfigSetArgs),
    /// Remove config keys or tables, falling back to lower layers or defaults.
    Unset(ConfigUnsetArgs),
    /// Show effective repository settings and the layer each value came from.
    Show(ConfigShowArgs),
    /// Check config files without applying them; exit 1 when one has an error.
    ///
    /// Checks the global and shared config, and the current space's repository config, or
    /// --repo's. A FILE is checked in the place it sits, over the global and shared config.
    Check(ConfigCheckArgs),
    /// Print the configuration reference for this release.
    Reference(ConfigReferenceArgs),
    /// Install a packaged global config, keeping the old file as config.toml.backup.
    Install(ConfigInstallArgs),
    /// Rewrite the config with the defaults; the old file becomes config.toml.backup.
    Reset(ConfigResetArgs),
    /// Have the daemon reread the global config without stopping running agents.
    Reload(ConfigReloadArgs),
    /// Have an agent write the global config in a chat without a repository,
    /// installing the default config first when there is none.
    Setup(Box<ConfigSetupArgs>),
}

#[derive(Debug, Args)]
pub struct ConfigSetArgs {
    /// KEY VALUE pairs; each value is TOML, or an unquoted string.
    #[arg(required = true, num_args = 2.., value_names = ["KEY", "VALUE"])]
    pub assignments: Vec<String>,
    /// Edit this repository's local config instead of the global file.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
    /// Edit the shared config, shared.toml, instead of the global file.
    #[arg(long, conflicts_with = "repository")]
    pub shared: bool,
}

#[derive(Debug, Args)]
pub struct ConfigUnsetArgs {
    #[arg(required = true)]
    pub keys: Vec<String>,
    /// Edit this repository's local config instead of the global file.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
    /// Edit the shared config, shared.toml, instead of the global file.
    #[arg(long, conflicts_with = "repository")]
    pub shared: bool,
}

#[derive(Debug, Args)]
pub struct ConfigShowArgs {
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Show this repository's settings in its registered checkout instead of a workspace's.
    #[arg(short = 'r', long = "repo", conflicts_with_all = ["workspace", "ItemSpace"])]
    pub repository: Option<String>,
}

#[derive(Debug, Args)]
pub struct ConfigCheckArgs {
    /// A config file to check: the global or shared config, a worktree's .shoal.toml or
    /// .shoal/config.toml, or a repository's local config.
    pub file: Option<PathBuf>,
    /// Check this repository's local config and its checkout's committed file.
    #[arg(short = 'r', long = "repo", conflicts_with = "file")]
    pub repository: Option<String>,
}

#[derive(Debug, Args)]
pub struct ConfigReferenceArgs {}

#[derive(Debug, Args)]
pub struct ConfigInstallArgs {
    /// Packaged config; omit to choose one.
    #[arg(value_parser = clap::builder::PossibleValuesParser::new(
        crate::config::PACKAGED.iter().map(|(name, _)| *name)
    ))]
    pub name: Option<String>,
}

#[derive(Debug, Args)]
pub struct ConfigResetArgs {}

#[derive(Debug, Args)]
pub struct ConfigReloadArgs {}

#[derive(Debug, Args)]
pub struct ConfigSetupArgs {
    /// Run in this terminal instead of a new tab or detached session.
    #[arg(short = 'H', long)]
    pub here: bool,
    /// Agent to start; defaults to agent.default, otherwise a picker.
    #[arg(short = 'a', long, value_parser = AgentParser)]
    pub agent: Option<Agent>,
    #[command(flatten)]
    pub model: ModelArgs,
    /// Arguments forwarded to the agent.
    #[arg(last = true)]
    pub args: Vec<OsString>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum DaemonCommand {
    /// Install and start the per-user daemon service.
    Install(DaemonInstallArgs),
    Start(DaemonStartArgs),
    /// Stop the daemon and every agent, once nothing the daemon runs itself
    /// would be cut off.
    Stop(DaemonStopArgs),
    /// Restart the daemon, once nothing it runs itself would be cut off;
    /// agents keep running.
    Restart(DaemonRestartArgs),
    /// Run in the foreground, without registering an OS service.
    Run(DaemonRunArgs),
    /// List the daemon's slow units of work, the newest first, with where
    /// their time went.
    ///
    /// A unit is a request, a hub call the daemon answers, a subscription's
    /// refresh or a background pass that took longer than 100ms.
    Slow(DaemonSlowArgs),
    /// Print the store's change log as JSON lines, the oldest entry first.
    ///
    /// Each line holds an entry's sequence number, its time, the rest of its
    /// header and its decoded body. Only the user reads the log.
    Dump(DaemonDumpArgs),
    /// Relay standard input and output to the running daemon's socket, as
    /// a machine's link to the hub does through [machine.hub] connect.
    ///
    /// It never starts the daemon: without one it exits with an error.
    Connect(DaemonConnectArgs),
}

#[derive(Debug, Args)]
pub struct DaemonInstallArgs {
    /// Preview the service definition without changing anything.
    #[arg(long)]
    pub dry_run: bool,
    /// Executable path to register (preserves symlinks for package upgrades).
    #[arg(long)]
    pub executable: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct DaemonStartArgs {}

#[derive(Debug, Args)]
pub struct DaemonRunArgs {
    #[arg(long, hide = true)]
    pub managed: bool,
}

#[derive(Debug, Args)]
pub struct DaemonConnectArgs {}

#[derive(Debug, Args)]
pub struct DaemonSlowArgs {
    /// Only units that ended within this long, such as 10m or 1h.
    #[arg(long, value_name = "DURATION")]
    pub since: Option<shoal_core::span::Span>,
    /// Read this joined machine's record instead, by the number or name shoal network ls shows, or
    /// its ID; without a value, this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "")]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
}

#[derive(Debug, Args)]
pub struct DaemonDumpArgs {
    /// Only entries after this sequence number.
    #[arg(long, value_name = "SEQUENCE")]
    pub since: Option<shoal_protocol::change_log::Sequence>,
    /// Only the entries of this space, by its number or ID; a removed space by its ID.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Only the entries of this class.
    #[arg(long, value_enum)]
    pub class: Option<shoal_protocol::change_log::EntryClass>,
    /// The records the store holds in memory, at the log's last entry whose
    /// change they hold, instead of the entries.
    #[arg(long, conflicts_with_all = ["since", "space", "ItemSpace", "class"])]
    pub records: bool,
}

#[derive(Debug, Args)]
pub struct DaemonStopArgs {
    #[command(flatten)]
    pub wait: ExitWait,
}

#[derive(Debug, Args)]
pub struct DaemonRestartArgs {
    #[command(flatten)]
    pub wait: ExitWait,
}

#[derive(Debug, Args)]
pub struct ExitWait {
    /// Refuse instead of waiting when such work runs.
    #[arg(long, conflicts_with = "force")]
    pub no_wait: bool,
    /// Stop at once, cutting off such work.
    #[arg(long)]
    pub force: bool,
}

impl DaemonCommand {
    /// Whether the command installs, starts, stops or runs the daemon, which
    /// the `daemon` permission governs. Reading the daemon's records, and
    /// relaying to it, leave the daemon running as it is.
    pub fn serves_the_daemon(&self) -> bool {
        match self {
            DaemonCommand::Install(_)
            | DaemonCommand::Start(_)
            | DaemonCommand::Stop(_)
            | DaemonCommand::Restart(_)
            | DaemonCommand::Run(_) => true,
            DaemonCommand::Slow(_) | DaemonCommand::Dump(_) | DaemonCommand::Connect(_) => false,
        }
    }
}

impl ExitWait {
    pub fn when(&self) -> ExitWhen {
        match (self.no_wait, self.force) {
            (_, true) => ExitWhen::Now,
            (true, false) => ExitWhen::IfIdle,
            (false, false) => ExitWhen::Idle,
        }
    }
}

#[cfg(test)]
mod tests;

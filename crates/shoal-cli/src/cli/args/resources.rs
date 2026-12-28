use clap::{Args, Subcommand, ValueEnum};

use super::{
    ConfirmationArgs,
    lease_paths::{AcquireOption, LeaseArg},
    space_arg::SpaceArg,
};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ResourcesCommand {
    /// Acquire a port, simulator, containers, resource permit, related repository or secret, or hold a thread.
    Acquire(Box<AcquireArgs>),
    /// Release what a path names: a lease, every lease of one kind or in one pool, or your hold on a thread. Without a path, every lease of the space.
    Release(ReleaseArgs),
    /// Show resource leases and usage.
    Leases(LeasesArgs),
    /// Show configured resources and availability.
    Catalog(CatalogArgs),
    /// Show recorded requests for a kind.
    History {
        #[command(subcommand)]
        kind: HistoryKind,
    },
}

#[derive(Debug, Args)]
pub struct LeasesArgs {
    /// List all spaces you control on this machine. Implies --all.
    /// Give its number, name or ID. Omit the value for this machine.
    #[arg(long, value_name = "MACHINE", num_args = 0..=1, default_missing_value = "", conflicts_with_all = ["space", "ItemSpace"])]
    pub machine: Option<shoal_protocol::hub::MachineSelector>,
    pub kind: Option<LeaseKind>,
    /// Workspace to show; defaults to the current space or picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Show every space.
    #[arg(short = 'A', long, conflicts_with_all = ["space", "ItemSpace"])]
    pub all: bool,
}

#[derive(Debug, Args)]
pub struct CatalogArgs {
    pub kind: Option<CatalogKind>,
    /// Workspace whose configuration to show; defaults to the current workspace or picker.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CatalogKind {
    /// Automatic range, named ports and conflict policy.
    Port,
    /// Device types, installed runtimes and machine profiles.
    Sim,
    /// The Compose file, its ports, when it starts and the runtime.
    Containers,
    /// Resource pools, their members and approval settings.
    Resource,
    /// Related repositories that can be borrowed.
    Repo,
    /// Agent secrets, the tools they serve and approval settings.
    Secret,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum HistoryKind {
    /// Review clean-device requests, including failed and busy requests.
    Sim(HistorySimArgs),
}

#[derive(Debug, Args)]
pub struct HistorySimArgs {
    /// Workspace to show; defaults to the current workspace or picker.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Show every managed workspace.
    #[arg(short = 'A', long, conflicts_with_all = ["workspace", "ItemSpace"])]
    pub all: bool,
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=50))]
    pub limit: u32,
    /// Show entries older than this audit ID.
    #[arg(long)]
    pub before: Option<i64>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum LeaseKind {
    Port,
    Sim,
    Containers,
    Resource,
    Repo,
}

#[derive(Debug, Args)]
pub struct AcquireArgs {
    /// Path of what to acquire, such as ports/web, sims, containers, resources/devices/tests, repos/docs or secrets/TOKEN, after another space as in s12/ports/web; or a thread to hold, such as s3/t2.
    #[arg(value_name = "PATH")]
    pub lease: LeaseArg,
    /// Name of the lease in its pool, as the path's last word also gives it; use different names to hold several.
    #[arg(long, value_name = "LEASE")]
    pub name: Option<String>,
    /// Explain what it is for.
    #[arg(long)]
    pub reason: Option<String>,
    /// Wait until acquired or denied.
    #[arg(long)]
    pub queue: bool,
    /// Pool member to acquire instead of any available one.
    #[arg(long, help_heading = RESOURCES)]
    pub member: Option<String>,
    /// Lock mode (defaults to permit for semaphores, write for rwlocks).
    #[arg(short = 'm', long, value_enum, help_heading = RESOURCES)]
    pub mode: Option<shoal_protocol::resources::LockMode>,
    /// Port number to reserve.
    #[arg(long, help_heading = PORTS)]
    pub port: Option<u16>,
    /// Environment variable exported to subsequent workspace commands.
    #[arg(long, help_heading = PORTS)]
    pub env: Option<String>,
    /// Override the repo's conflict behavior (default: suggest).
    #[arg(long, value_enum, help_heading = PORTS)]
    pub on_conflict: Option<crate::config::repo::ConflictPolicy>,
    /// Configured simulator profile.
    #[arg(long, conflicts_with_all = ["device", "runtime"], help_heading = SIMS)]
    pub profile: Option<String>,
    /// Device type name or identifier.
    #[arg(long, help_heading = SIMS)]
    pub device: Option<String>,
    /// Installed runtime; defaults to the latest compatible iOS runtime.
    #[arg(long, requires = "device", help_heading = SIMS)]
    pub runtime: Option<String>,
    /// Require a fresh or erased device; a reason is mandatory and audited.
    #[arg(long, requires = "reason", help_heading = SIMS)]
    pub clean: bool,
    /// Workspace to use where the path names none; defaults to the current space or picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

const RESOURCES: &str = "Options for resources";
const PORTS: &str = "Options for ports";
const SIMS: &str = "Options for sims";

impl AcquireArgs {
    /// The options given that only some kinds take.
    pub fn given(&self) -> Vec<AcquireOption> {
        [
            (AcquireOption::Name, self.name.is_some()),
            (AcquireOption::Queue, self.queue),
            (AcquireOption::Member, self.member.is_some()),
            (AcquireOption::Mode, self.mode.is_some()),
            (AcquireOption::Port, self.port.is_some()),
            (AcquireOption::Env, self.env.is_some()),
            (AcquireOption::OnConflict, self.on_conflict.is_some()),
            (AcquireOption::Profile, self.profile.is_some()),
            (AcquireOption::Device, self.device.is_some()),
            (AcquireOption::Runtime, self.runtime.is_some()),
            (AcquireOption::Clean, self.clean),
        ]
        .into_iter()
        .filter_map(|(option, given)| given.then_some(option))
        .collect()
    }
}

#[derive(Debug, Args)]
pub struct ReleaseArgs {
    /// Path of what to release, such as ports/web, resources/devices, sims or s12/leases; or a thread you hold, such as s3/t2.
    #[arg(value_name = "PATH")]
    pub lease: Option<LeaseArg>,
    /// Release only the lease of this name in the path's pool.
    #[arg(long, value_name = "LEASE", requires = "lease")]
    pub name: Option<String>,
    /// Workspace to use where the path names none; defaults to the current space or picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
}

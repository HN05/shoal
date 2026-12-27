use crate::cli::args::space_arg::SpaceArg;
use crate::forge::items::reference::ItemInput;
use clap::{Args, Subcommand, ValueEnum};
use shoal_protocol::threads::ThreadNumber;

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ResourcesCommand {
    /// Acquire a port, simulator, containers, resource permit or related repository, or hold a thread.
    Acquire {
        #[command(subcommand)]
        kind: AcquireKind,
        /// Workspace to use; defaults to the current space or picker.
        #[arg(short = 's', long, global = true)]
        space: Option<SpaceArg>,
        /// Select the space that opened this PR or has it assigned.
        #[arg(long, global = true, value_name = "NUMBER_OR_URL", value_parser = super::pull_input, conflicts_with = "issue")]
        pr: Option<super::ItemArg>,
        /// Select the space that opened this issue or has it assigned.
        #[arg(short = 'i', long, global = true, value_name = "NUMBER_OR_URL", value_parser = super::issue_input)]
        issue: Option<ItemInput>,
    },
    /// Release every lease, every lease of one kind, or a selected lease.
    Release {
        #[command(flatten)]
        every: ReleaseEveryArgs,
        #[command(subcommand)]
        kind: Option<ReleaseKind>,
        /// Workspace to use; defaults to the current space or picker.
        #[arg(short = 's', long, global = true)]
        space: Option<SpaceArg>,
        /// Select the space that opened this PR or has it assigned.
        #[arg(long, global = true, value_name = "NUMBER_OR_URL", value_parser = super::pull_input, conflicts_with = "issue")]
        pr: Option<super::ItemArg>,
        /// Select the space that opened this issue or has it assigned.
        #[arg(short = 'i', long, global = true, value_name = "NUMBER_OR_URL", value_parser = super::issue_input)]
        issue: Option<ItemInput>,
    },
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
pub struct LeaseOptions {
    /// Stable lease name; use different names to hold several leases.
    #[arg(long, default_value = "default")]
    pub name: String,
    /// Explain what the lease is used for.
    #[arg(long)]
    pub reason: Option<String>,
    /// Queue for capacity and wait until acquired or denied.
    #[arg(long)]
    pub queue: bool,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum AcquireKind {
    /// Keep a thread whatever its holders, until released.
    Hold(AcquireHoldArgs),
    #[command(flatten)]
    Lease(AcquireLease),
}

// Clap would show a doc comment here as the description of `shoal acquire`.
#[derive(Debug, Subcommand)]
pub enum AcquireLease {
    /// Reserve a named TCP port, or return the existing reservation.
    Port(AcquirePortArgs),
    /// Lease an Xcode simulator; repeated requests return the same named lease.
    Sim(AcquireSimArgs),
    /// Start the workspace's service containers; repeated requests return the running project.
    Containers(AcquireContainersArgs),
    /// Acquire a permit or reader/writer lock from a configured pool.
    Resource(AcquireResourceArgs),
    /// Borrow a configured related repository's checkout for reading.
    Repo(AcquireRepoArgs),
    /// Request access to a configured secret that requires approval.
    Secret(AcquireSecretArgs),
}

#[derive(Debug, Args)]
pub struct AcquireHoldArgs {
    /// Thread to keep, such as s3/t2.
    pub thread: ThreadNumber,
    #[arg(long)]
    pub reason: Option<String>,
}

#[derive(Debug, Args)]
pub struct AcquirePortArgs {
    /// Port name; omit to choose a configured port.
    pub name: Option<String>,
    #[arg(long)]
    pub port: Option<u16>,
    /// Environment variable exported to subsequent workspace commands.
    #[arg(long)]
    pub env: Option<String>,
    /// Explain what the reservation is used for.
    #[arg(long)]
    pub reason: Option<String>,
    /// Override the repo's conflict behavior (default: suggest).
    #[arg(long, value_enum)]
    pub on_conflict: Option<crate::config::repo::ConflictPolicy>,
}

#[derive(Debug, Args)]
pub struct AcquireSimArgs {
    #[command(flatten)]
    pub lease: LeaseOptions,
    /// Configured simulator profile.
    #[arg(long, conflicts_with_all = ["device", "runtime"])]
    pub profile: Option<String>,
    /// Device type name or identifier.
    #[arg(long)]
    pub device: Option<String>,
    /// Installed runtime; defaults to the latest compatible iOS runtime.
    #[arg(long, requires = "device")]
    pub runtime: Option<String>,
    /// Require a fresh or erased device; a reason is mandatory and audited.
    #[arg(long, requires = "reason")]
    pub clean: bool,
}

#[derive(Debug, Args)]
pub struct AcquireContainersArgs {
    /// Explain what the containers are used for.
    #[arg(long)]
    pub reason: Option<String>,
}

#[derive(Debug, Args)]
pub struct AcquireResourceArgs {
    /// Configured resource or pool; omit to choose one.
    pub pool: Option<String>,
    /// Pool member to acquire instead of any available one.
    #[arg(long)]
    pub member: Option<String>,
    /// Lock mode (defaults to permit for semaphores, write for rwlocks).
    #[arg(short = 'm', long, value_enum)]
    pub mode: Option<shoal_protocol::resources::LockMode>,
    #[command(flatten)]
    pub lease: LeaseOptions,
}

#[derive(Debug, Args)]
pub struct AcquireRepoArgs {
    /// Configured `kind = "repo"` resource name; omit to choose one.
    #[arg(value_name = "NAME")]
    pub resource: Option<String>,
    #[command(flatten)]
    pub lease: LeaseOptions,
}

#[derive(Debug, Args)]
pub struct AcquireSecretArgs {
    /// Variable name of the secret in `[secrets]`.
    pub name: String,
    /// Explain what the secret is needed for.
    #[arg(long)]
    pub reason: Option<String>,
    /// Wait until approved or denied.
    #[arg(long)]
    pub queue: bool,
}

// `shoal release` without a kind, which releases every lease of the space.
// A doc comment here would replace the command's description.
#[derive(Debug, Args)]
pub struct ReleaseEveryArgs {}

#[derive(Debug, Args)]
pub struct PoolSelection {
    /// Configured resource or pool; omit to release every lease of this kind.
    #[arg(value_name = "NAME")]
    pub pool: Option<String>,
    /// Release only this lease name.
    #[arg(long = "name", value_name = "LEASE", requires = "pool")]
    pub lease: Option<String>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ReleaseKind {
    /// Release your hold on a thread.
    Hold(ReleaseHoldArgs),
    #[command(flatten)]
    Lease(ReleaseLease),
}

#[derive(Debug, Subcommand)]
pub enum ReleaseLease {
    /// Release a port reservation, or every one.
    Port(ReleasePortArgs),
    /// Release a simulator lease, or every one.
    Sim(ReleaseSimArgs),
    /// Stop the workspace's service containers, keeping their volumes and ports.
    Containers(ReleaseContainersArgs),
    /// Release resource permits and locks.
    Resource(ReleaseResourceArgs),
    /// Release related repository leases.
    Repo(ReleaseRepoArgs),
    /// End a secret grant or cancel its request, or every one.
    Secret(ReleaseSecretArgs),
}

#[derive(Debug, Args)]
pub struct ReleaseHoldArgs {
    /// Thread whose hold of yours to release, such as s3/t2.
    pub thread: ThreadNumber,
}

#[derive(Debug, Args)]
pub struct ReleasePortArgs {
    pub name: Option<String>,
}

#[derive(Debug, Args)]
pub struct ReleaseSimArgs {
    #[arg(long)]
    pub name: Option<String>,
}

#[derive(Debug, Args)]
pub struct ReleaseContainersArgs {}

#[derive(Debug, Args)]
pub struct ReleaseResourceArgs {
    #[command(flatten)]
    pub selection: PoolSelection,
}

#[derive(Debug, Args)]
pub struct ReleaseRepoArgs {
    #[command(flatten)]
    pub selection: PoolSelection,
}

#[derive(Debug, Args)]
pub struct ReleaseSecretArgs {
    pub name: Option<String>,
}

//! Arguments of `shoal hub`.
use clap::{Args, Subcommand};
use shoal_protocol::hub::pairing::PairingCode;

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum HubCommand {
    /// Print a code that joins one machine or device to the hub.
    ///
    /// It runs on the hub, or on a machine that joined it. The code admits one join within
    /// ten minutes, and carries the hub's URL and its key's fingerprint.
    Pair(HubPairArgs),
    /// Join this machine to the hub, with a code from shoal hub pair or through a command.
    ///
    /// --connect runs the command, such as "ssh desk shoal daemon connect", whose standard input
    /// and output reach the hub's daemon. That joins without a code, and the command becomes
    /// [machine.hub] connect, this machine's route to the hub.
    Join(JoinArgs),
    /// Leave the hub, revoking this machine's credential there.
    Leave(HubLeaveArgs),
    /// List the hub's machines and devices, with its listener.
    Ls(HubLsArgs),
    /// Install the latest release on the hub, from any machine that joined it.
    ///
    /// A managed hub daemon restarts on it once idle, and the machines that follow its version
    /// install it too. A hub that Homebrew installed is refused: run brew upgrade hn05/tap/shoal
    /// there.
    Update(HubUpdateArgs),
    /// Revoke the credential of a machine or device, named by its number, ID or name.
    Revoke(HubRevokeArgs),
    /// Rename a machine or device, named by its number, ID or name.
    ///
    /// It renames the hub's own machine, joined machines and devices alike, from the hub or any
    /// joined machine. A setting whose on names the machine by its old name stops resolving, so
    /// it lists the settings the hub saw other machines fetch from it.
    Rename(HubRenameArgs),
}

#[derive(Debug, Args)]
pub struct HubPairArgs {}

#[derive(Debug, Args)]
pub struct HubLeaveArgs {}

#[derive(Debug, Args)]
pub struct HubLsArgs {}

#[derive(Debug, Args)]
pub struct HubUpdateArgs {}

#[derive(Debug, Args)]
pub struct HubRevokeArgs {
    pub member: String,
}

#[derive(Debug, Args)]
pub struct HubRenameArgs {
    pub member: String,
    /// The new name: at most 40 characters, neither digits alone nor lowercase letters followed
    /// by digits, and no other member's.
    pub name: String,
}

#[derive(Debug, Args)]
pub struct JoinArgs {
    /// The code shoal hub pair printed.
    #[arg(required_unless_present = "connect", conflicts_with = "connect")]
    pub code: Option<PairingCode>,
    /// A command whose standard input and output reach the hub's daemon.
    #[arg(long, value_name = "COMMAND")]
    pub connect: Option<String>,
    /// The name this machine takes on the hub, neither digits alone nor lowercase letters
    /// followed by digits; its host name by default.
    #[arg(long)]
    pub name: Option<String>,
}

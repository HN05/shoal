use clap::{Args, Subcommand};
use shoal_protocol::hub::pairing::PairingCode;
use shoal_selectors::Current;

/// What names a member of the network, which the hub looks up. The hub
/// knows no caller's current machine.
fn member(text: &str) -> Result<String, String> {
    match Current::parse(text) {
        Some(_) => Err(format!(
            "`{text}` names no member: give its number, name or ID, as shoal network ls lists them"
        )),
        None => Ok(text.to_owned()),
    }
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum NetworkCommand {
    /// Print a code that joins one machine to the network.
    ///
    /// It runs on the hub, or on a machine that joined it. The code admits one join within
    /// ten minutes, and carries the hub's URL and its key's fingerprint.
    Pair(NetworkPairArgs),
    /// Join this machine to the network, with a code from shoal network pair or through a
    /// command.
    ///
    /// --connect runs the command, such as "ssh desk shoal daemon connect", whose standard input
    /// and output reach the hub's daemon. That joins without a code, and the command becomes
    /// [machine.hub] connect, this machine's route to the hub.
    Join(JoinArgs),
    /// Leave the network, revoking this machine's credential on the hub.
    Leave(NetworkLeaveArgs),
    /// List the network's machines, with the hub's listener.
    ///
    /// --devices lists the clients that reach Shoal through a gateway instead, each with its
    /// devices.
    Ls(NetworkLsArgs),
    /// Revoke a machine's credential, a device, or a client with its devices.
    ///
    /// It takes a machine's number, name or ID, a device's ID, or a client's origin or app ID.
    /// Without one, it picks among the machines, or among the clients and devices with
    /// --devices. A revoked client's next sign-in asks for approval again.
    Revoke(NetworkRevokeArgs),
    /// Rename a machine, named by its number, ID or name.
    ///
    /// It renames the hub's own machine and joined machines alike, from the hub or any
    /// joined machine. A setting whose on names the machine by its old name stops resolving, so
    /// it lists the settings the hub saw other machines fetch from it.
    Rename(NetworkRenameArgs),
}

#[derive(Debug, Args)]
pub struct NetworkPairArgs {}

#[derive(Debug, Args)]
pub struct NetworkLeaveArgs {}

#[derive(Debug, Args)]
pub struct NetworkLsArgs {
    /// List the clients and their devices instead of the machines.
    #[arg(long)]
    pub devices: bool,
}

#[derive(Debug, Args)]
pub struct NetworkRevokeArgs {
    /// A machine's number, name or ID, a device's ID, or a client's origin or app ID.
    #[arg(value_parser = member)]
    pub target: Option<String>,
    /// Pick among the clients and devices instead of the machines.
    #[arg(long, conflicts_with = "target")]
    pub devices: bool,
    /// With --devices, revoke every device.
    #[arg(short = 'A', long, requires = "devices", conflicts_with = "target")]
    pub all: bool,
}

#[derive(Debug, Args)]
pub struct NetworkRenameArgs {
    #[arg(value_parser = member)]
    pub member: String,
    /// The new name: at most 40 characters, neither digits alone nor lowercase letters followed
    /// by digits, and no other member's.
    pub name: String,
}

#[derive(Debug, Args)]
pub struct JoinArgs {
    /// The code shoal network pair printed.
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

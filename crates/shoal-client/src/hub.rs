use anyhow::{Context as _, Result};
use shoal_protocol::{
    connection::ProtocolMismatch,
    hub::{
        Left, Membership, NetworkRevoked, Overview, Renamed, Updating, pairing::Pairing,
        placement::Asked,
    },
    placement::Placement,
    protocol::{self, HubMethod, JoinVia, Response},
};
use tokio::io::BufReader;

use crate::connection::{Daemon, Stream, not_running, open_buffered, request};

pub async fn pair(daemon: &impl Daemon) -> Result<Pairing> {
    request(daemon, HubMethod::PairHub).await
}

/// Join the hub `via` reaches, as a machine named `name`, or after its host.
pub async fn join(daemon: &impl Daemon, via: JoinVia, name: Option<String>) -> Result<Membership> {
    request(daemon, HubMethod::JoinHub { via, name }).await
}

pub async fn leave(daemon: &impl Daemon) -> Result<Left> {
    request(daemon, HubMethod::LeaveHub).await
}

/// Where `shoal update` installs the latest release, or exactly `version`:
/// the hub this machine joined installs it, or this machine does; none when
/// no daemon of this release answers to say which.
pub async fn update(daemon: &impl Daemon, version: Option<String>) -> Result<Option<Updating>> {
    answered_by_this_release(request(daemon, HubMethod::UpdateHub { version }).await)
}

/// The answer of a daemon of this release, none when no daemon runs or the
/// one that runs speaks another protocol.
fn answered_by_this_release<T>(answer: Result<T>) -> Result<Option<T>> {
    match answer {
        Ok(answer) => Ok(Some(answer)),
        Err(error) if not_running(&error) || error.is::<ProtocolMismatch>() => Ok(None),
        Err(error) => Err(error),
    }
}

pub async fn select_machine(
    daemon: &impl Daemon,
    selector: shoal_protocol::hub::MachineSelector,
) -> Result<shoal_protocol::hub::SelectedMachine> {
    request(daemon, protocol::MachineMethod::SelectMachine(selector)).await
}

pub async fn members(daemon: &impl Daemon) -> Result<Overview> {
    request(daemon, HubMethod::HubMembers).await
}

/// Revoke what `target` names: a device by its ID, a client by its origin
/// or app ID, else a machine.
pub async fn revoke(daemon: &impl Daemon, target: String) -> Result<NetworkRevoked> {
    request(daemon, HubMethod::Revoke { target }).await
}

pub async fn rename(daemon: &impl Daemon, member: String, name: String) -> Result<Renamed> {
    request(daemon, HubMethod::RenameHubMember { member, name }).await
}

/// A registration as the placer, which the hub asks to place each start
/// that names no machine under an `external` placement policy, for as long
/// as it stays open; a later registration takes over.
pub struct Placing {
    stream: BufReader<Stream>,
}

impl Placing {
    pub async fn serve(daemon: &impl Daemon) -> Result<Self> {
        let (stream, body) = open_buffered(daemon, HubMethod::ServePlacement).await?;
        <()>::try_from(body)?;
        Ok(Self { stream })
    }

    pub async fn next(&mut self) -> Result<Asked> {
        let response: Response = protocol::read(&mut self.stream)
            .await
            .context("the daemon ended the placer's registration")?;
        Asked::try_from(response.body)
    }
}

/// Answer the start the hub asked to place as `number` with `placement`,
/// its machines in order of preference.
pub async fn answer_placement(
    daemon: &impl Daemon,
    number: u64,
    placement: Placement,
) -> Result<()> {
    request(daemon, HubMethod::AnswerPlacement { number, placement }).await
}

#[cfg(not(target_arch = "wasm32"))]
mod relay;

#[cfg(not(target_arch = "wasm32"))]
pub use relay::relay;

#[cfg(test)]
mod tests;

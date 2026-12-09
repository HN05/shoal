//! Requests about the hub, and the relay that carries a member's link to
//! this machine's daemon.
use anyhow::{Context as _, Result};
use shoal_protocol::{
    connection::ProtocolMismatch,
    hub::{
        Left, Membership, Overview, Renamed, Revoked, Updating, pairing::Pairing, placement::Asked,
    },
    paths::Paths,
    placement::Placement,
    protocol::{self, HubMethod, JoinVia, Response},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader},
    net::UnixStream,
};

use crate::connection::{Daemon, not_running, open_buffered, request};

/// A new pairing code from the hub.
pub async fn pair(daemon: &impl Daemon) -> Result<Pairing> {
    request(daemon, HubMethod::PairHub).await
}

/// Join the hub `via` reaches, as a machine named `name`, or after its host.
pub async fn join(daemon: &impl Daemon, via: JoinVia, name: Option<String>) -> Result<Membership> {
    request(daemon, HubMethod::JoinHub { via, name }).await
}

/// Leave the hub, revoking this machine's credential there.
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

/// The hub's listener and members.
pub async fn members(daemon: &impl Daemon) -> Result<Overview> {
    request(daemon, HubMethod::HubMembers).await
}

/// Revoke the credential of the machine or device `member` names by ID or
/// name.
pub async fn revoke(daemon: &impl Daemon, member: String) -> Result<Revoked> {
    request(daemon, HubMethod::RevokeHubMember { member }).await
}

/// Rename the machine or device `member` names by ID or name to `name`.
pub async fn rename(daemon: &impl Daemon, member: String, name: String) -> Result<Renamed> {
    request(daemon, HubMethod::RenameHubMember { member, name }).await
}

/// A registration as the placer, which the hub asks to place each start
/// that names no machine under an `external` placement policy, for as long
/// as it stays open; a later registration takes over.
pub struct Placing {
    stream: BufReader<UnixStream>,
}

impl Placing {
    /// Register as the placer with the daemon of the hub's machine.
    pub async fn serve(daemon: &impl Daemon) -> Result<Self> {
        let (stream, body) = open_buffered(daemon, HubMethod::ServePlacement).await?;
        <()>::try_from(body)?;
        Ok(Self { stream })
    }

    /// The next start to place, which [`answer_placement`] answers by its
    /// number.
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

/// Carry `input` to the socket of the daemon `paths` names and its replies
/// to `output`, byte for byte, until the daemon closes the connection and
/// all it sent before has gone to `output`; the end of `input` closes the
/// daemon's side for reading. It never starts a daemon: one that does not
/// run fails it.
pub async fn relay(
    paths: &Paths,
    input: impl AsyncRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> Result<()> {
    let mut socket = tokio::net::UnixStream::connect(&paths.socket)
        .await
        .with_context(|| format!("no Shoal daemon runs for {}", paths.state.display()))?;
    let (mut from_daemon, to_daemon) = socket.split();
    let upstream = async move {
        send_to_daemon(input, to_daemon).await;
        std::future::pending().await
    };
    let downstream = async {
        tokio::io::copy(&mut from_daemon, &mut output).await?;
        output.flush().await
    };
    let relayed: std::io::Result<()> = tokio::select! {
        never = upstream => never,
        relayed = downstream => relayed,
    };
    relayed.context("relay to the daemon")
}

/// Carry `input` to the daemon until either side ends, then close the
/// daemon's side for reading and let `input` go. A daemon that closed the
/// connection fails the copy, which ends nothing: what it wrote before,
/// such as its reply to a member that leaves, still goes to the output.
async fn send_to_daemon(mut input: impl AsyncRead + Unpin, mut to_daemon: impl AsyncWrite + Unpin) {
    let _ = tokio::io::copy(&mut input, &mut to_daemon).await;
    let _ = to_daemon.shutdown().await;
}

#[cfg(test)]
mod tests;

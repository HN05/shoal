use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::protocol::{
    self, Body, ErrorCode, ExitRequest, ExitWhen, Response, Work, timing,
};
use tokio::{io::BufReader, net::UnixStream};

use super::{Daemon, answered, request_to};
use crate::clock::timeout;

/// Asks the daemon to exit as `request` says, whatever its release. While
/// the daemon waits for work its exit would cut off, `waiting` hears that
/// work each time it changes.
pub async fn exit(
    daemon: &impl Daemon,
    request: ExitRequest,
    mut waiting: impl FnMut(&[Work]),
) -> Result<ExitAnswer> {
    let when = request.when;
    let request = request_to(daemon, request);
    let paths =
        (daemon.endpoint().local()).context("only the daemon on this machine is asked to exit")?;
    let asked = async {
        let stream = UnixStream::connect(&paths.socket).await.ok()?;
        let mut stream = BufReader::new(stream);
        protocol::write(stream.get_mut(), &request).await.ok()?;
        let response = protocol::read::<Response>(&mut stream).await.ok()?;
        Some((response, stream))
    };
    // The answer reads the same in every protocol version. A daemon of a
    // release before MessagePack reads no request of this one, so it leaves
    // the exit unanswered.
    let Ok(Some((response, mut stream))) = timeout(timing::ADMIN_REQUEST_TIMEOUT, asked).await
    else {
        return Ok(ExitAnswer::Unanswered);
    };
    let mut waited_for = Vec::<Work>::new();
    let mut body = answered(&request, response.body);
    loop {
        match body {
            Body::Ok => return Ok(ExitAnswer::Exiting(Exiting { stream, waited_for })),
            Body::ExitWaits(work) if when == ExitWhen::IfIdle && Work::refuses_idle_exit(&work) => {
                return Ok(ExitAnswer::Refused(work));
            }
            Body::ExitWaits(work) => {
                waiting(&work);
                Work::list_new(&mut waited_for, work);
            }
            Body::Error {
                code:
                    ErrorCode::InvalidRequest
                    | ErrorCode::ProtocolMismatch
                    | ErrorCode::Updating
                    | ErrorCode::UpdateHeldByRollout,
                ..
            } => return Ok(ExitAnswer::Unanswered),
            body => return body.into_result().map(|_| ExitAnswer::Unanswered),
        }
        // The work waited for may take long, and the daemon may go meanwhile,
        // as for an update or another exit.
        body = match protocol::read::<Response>(&mut stream).await {
            Ok(response) => response.body,
            Err(_) => return Ok(ExitAnswer::Gone(waited_for)),
        };
    }
}

pub enum ExitAnswer {
    Exiting(Exiting),
    /// It runs the work, which its exit would cut off, and stays.
    Refused(Vec<Work>),
    /// It went while it waited for the work, which a daemon that follows
    /// may still run.
    Gone(Vec<Work>),
    /// No daemon answered the request, as when none runs, it is still
    /// starting, or its release predates the request.
    Unanswered,
}

pub struct Exiting {
    stream: BufReader<UnixStream>,
    pub waited_for: Vec<Work>,
}

impl Exiting {
    /// The spaces whose work the exit stopped and left for `shoal resume`,
    /// once its work has ended; `None` when the daemon does not say which.
    pub async fn stopped_spaces(mut self) -> Option<Vec<SpaceNumber>> {
        let limit = timing::DAEMON_WAIT_TIMEOUT + timing::WORKSPACE_STOP_TIMEOUT;
        let read = protocol::read::<Response>(&mut self.stream);
        match timeout(limit, read).await {
            Ok(Ok(Response {
                body: Body::Exited(exited),
                ..
            })) => exited.stopped_spaces(),
            _ => None,
        }
    }
}

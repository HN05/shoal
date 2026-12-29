use std::{
    fmt,
    io::{self, Write as _},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use rustix::{
    io::Errno,
    net::{AddressFamily, SocketAddrUnix, SocketType, sockopt},
};
use serde::Serialize;

use crate::{
    Answer, Ask, Asked, Perform, Refusal, Replied, RunId, Status, Timed, VERSION, frame::framed,
    installation, read_frame,
};

/// How long a status may take, including the service's activation.
const STATUS_LIMIT: Duration = Duration::from_secs(10);
/// How long a run may take, including the user's other runs before it.
const RUN_LIMIT: Duration = Duration::from_secs(60);

/// A caller of the service, which connects for each request, so a restarted
/// service needs no reconnection. Its calls block.
#[derive(Debug, Clone)]
pub struct Client {
    socket: PathBuf,
    version: &'static str,
    status_limit: Duration,
}

/// Why the service answers nothing useful. None of these stops work that
/// needs no privileges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// Nothing is installed at the service's socket.
    Absent,
    /// Root's policy does not let this user use the service.
    Denied,
    /// The service has another version than this caller.
    Incompatible { service: String },
    /// The service cannot trust or read its policy.
    Misconfigured,
    /// This user has too many requests open.
    Busy,
    /// The service is installed but gave no answer.
    Lost(String),
}

/// How one attempt at a run failed. After an attempt that may have taken
/// effect, the run stays open until the same ID is answered with success or
/// [`Self::Rejected`]. Any other answer speaks only for its own attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unperformed {
    /// This attempt took no effect, unless the service was
    /// [`Unavailable::Lost`]: then it may have.
    Unavailable(Unavailable),
    /// The run changed nothing.
    Rejected(String),
    /// This attempt may have taken effect.
    Unsettled(String),
}

impl Client {
    pub fn installed() -> Self {
        Self::at(Path::new(installation::SOCKET))
    }

    pub fn at(socket: &Path) -> Self {
        Self {
            socket: socket.to_owned(),
            version: VERSION,
            status_limit: STATUS_LIMIT,
        }
    }

    pub fn status(&self) -> Result<Status, Unavailable> {
        let request = self.request(&Ask::<()>::Status).map_err(lost)?;
        match self.exchange(&request, self.status_limit)? {
            Answer::Status(status) => Ok(status),
            other => Err(misplaced(&other)),
        }
    }

    /// Run `operation` once, however often the same `id` is asked for.
    pub fn perform<O: Serialize>(&self, id: RunId, operation: O) -> Result<(), Unperformed> {
        let ask = Ask::Perform(Perform { id, operation });
        let unsent = |error: io::Error| Unperformed::Rejected(error.to_string());
        let request = self.request(&ask).map_err(unsent)?;
        let answer = self.exchange(&request, RUN_LIMIT);
        match answer.map_err(Unperformed::Unavailable)? {
            Answer::Done => Ok(()),
            Answer::Refused(Refusal::Rejected(why) | Refusal::Malformed(why)) => {
                Err(Unperformed::Rejected(why))
            }
            Answer::Refused(Refusal::Unsettled(why)) => Err(Unperformed::Unsettled(why)),
            other => Err(Unperformed::Unavailable(misplaced(&other))),
        }
    }

    /// The frame that asks for `ask`, or an error if it is too long to send.
    fn request<O: Serialize>(&self, ask: &Ask<O>) -> io::Result<Vec<u8>> {
        let version = self.version.to_owned();
        framed(&serde_json::to_vec(&Asked { version, ask })?)
    }

    fn exchange(&self, request: &[u8], limit: Duration) -> Result<Answer, Unavailable> {
        let deadline = Instant::now() + limit;
        let stream = connect(&self.socket, limit).map_err(|error| unreached(&error))?;
        let mut timed = Timed::until(&stream, deadline);
        // A refused caller's reply can precede its request, and then the write fails.
        let sent = timed.write_all(request);
        let reply = match (read_frame(&mut timed), sent) {
            (Ok(reply), _) => reply,
            (Err(_), Err(error)) | (Err(error), Ok(())) => return Err(lost(error)),
        };
        self.understood(&reply)
    }

    fn understood(&self, reply: &[u8]) -> Result<Answer, Unavailable> {
        let replied: Replied = serde_json::from_slice(reply).map_err(lost)?;
        let answer = serde_json::from_str(replied.answer.get());
        match answer {
            Ok(Answer::Refused(Refusal::Denied)) => Err(Unavailable::Denied),
            _ if replied.version != self.version => Err(Unavailable::Incompatible {
                service: replied.version,
            }),
            Ok(Answer::Refused(Refusal::Misconfigured)) => Err(Unavailable::Misconfigured),
            Ok(Answer::Refused(Refusal::Busy)) => Err(Unavailable::Busy),
            Ok(answer) => Ok(answer),
            Err(error) => Err(lost(error)),
        }
    }
}

/// Connect within `limit`, which the standard library cannot bound: a socket
/// whose service accepts nothing holds connections once its backlog is full.
fn connect(socket: &Path, limit: Duration) -> rustix::io::Result<UnixStream> {
    let address = SocketAddrUnix::new(socket)?;
    let connection = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
    rustix::io::fcntl_setfd(&connection, rustix::io::FdFlags::CLOEXEC)?;
    sockopt::set_socket_timeout(&connection, sockopt::Timeout::Send, Some(limit))?;
    rustix::net::connect(&connection, &address)?;
    Ok(connection.into())
}

fn unreached(error: &Errno) -> Unavailable {
    match *error {
        Errno::NOENT | Errno::NOTDIR => Unavailable::Absent,
        error => lost(error),
    }
}

fn lost(why: impl Into<io::Error>) -> Unavailable {
    Unavailable::Lost(why.into().to_string())
}

fn misplaced(answer: &Answer) -> Unavailable {
    Unavailable::Lost(format!("the service answered {answer:?}"))
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str("the privileged service is not installed"),
            Self::Denied => f.write_str("the privileged service's policy does not name this user"),
            Self::Incompatible { service } => write!(
                f,
                "the privileged service has version {service}, and this Shoal {VERSION}"
            ),
            Self::Misconfigured => f.write_str(
                "the privileged service cannot use its policy; `journalctl -u \
                 shoal-privileged.service` says why",
            ),
            Self::Busy => f.write_str("the privileged service has too many requests of this user"),
            Self::Lost(why) => write!(f, "the privileged service gave no answer: {why}"),
        }
    }
}

impl std::error::Error for Unavailable {}

impl fmt::Display for Unperformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(unavailable) => unavailable.fmt(f),
            Self::Rejected(why) => write!(f, "the privileged service refused: {why}"),
            Self::Unsettled(why) => {
                write!(f, "the privileged service did not finish: {why}")
            }
        }
    }
}

impl std::error::Error for Unperformed {}

#[cfg(test)]
mod tests;

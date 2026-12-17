use super::{End, RejectReason};
use crate::Error;

const NORMAL_CLOSURE: u16 = 1000;
const PROVIDER_UNAVAILABLE: u16 = 1008;
const PROVIDER_FAILED: u16 = 1011;
const RECONNECT_REQUIRED: u16 = 1013;
const BLOCK_CLOSED: u16 = 4000;

/// How a block stream's connection failed.
#[derive(Debug)]
pub(crate) enum Failure {
    /// The connection ended without a close frame, or its transport failed.
    Dropped,
    Closed {
        code: u16,
        reason: String,
    },
    Rejected(RejectReason),
    /// Nothing listens on the server's socket.
    Unreachable(Error),
    /// The control connection could not provide a ticket.
    Control(Error),
    /// The control connection reached a new server process.
    ServerRestarted,
    /// The stream's bytes broke the format.
    Corrupt(Error),
}

/// Where the stream was when the failure happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Streaming,
    Resuming,
    Opening,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Continue the stream on a new connection from the last delivered byte.
    Resume,
    /// Start a new stream from a new snapshot, which replaces the history.
    Restart,
    End(End),
    Fail,
}

pub(crate) fn next_step(stage: Stage, failure: &Failure) -> Step {
    match failure {
        Failure::ServerRestarted => Step::End(End::ServerRestarted),
        Failure::Closed { code, .. } => match *code {
            BLOCK_CLOSED => Step::End(End::BlockClosed),
            NORMAL_CLOSURE => Step::End(End::Finished),
            PROVIDER_UNAVAILABLE | PROVIDER_FAILED => Step::Fail,
            RECONNECT_REQUIRED => Step::Restart,
            _ if stage == Stage::Opening => Step::Restart,
            _ => Step::Resume,
        },
        Failure::Dropped => match stage {
            Stage::Streaming | Stage::Resuming => Step::Resume,
            Stage::Opening => Step::Restart,
        },
        Failure::Rejected(reason) => match (stage, reason) {
            (Stage::Opening, RejectReason::AlreadyStreaming | RejectReason::WrongSubprotocol) => {
                Step::Fail
            }
            (Stage::Opening, RejectReason::Unknown(_)) => Step::Fail,
            _ => Step::Restart,
        },
        Failure::Unreachable(_) | Failure::Corrupt(_) => Step::Restart,
        Failure::Control(error) if error.is_missing_target() => Step::End(End::BlockClosed),
        Failure::Control(error) if error.retryable() => Step::Restart,
        Failure::Control(_) => Step::Fail,
    }
}

impl Failure {
    pub(crate) fn into_error(self) -> Error {
        match self {
            Self::Dropped => Error::DataLost,
            Self::Closed { code, reason } => Error::Closed { code, reason },
            Self::Rejected(reason) => Error::DataRejected(reason),
            Self::Unreachable(error) | Self::Control(error) | Self::Corrupt(error) => error,
            Self::ServerRestarted => Error::StreamEnded,
        }
    }
}

use std::time::Duration;

use crate::protocol::{self, ErrorCode, timing};

#[derive(Debug)]
pub struct ProtocolMismatch {
    pub daemon: u32,
    pub awaits: Option<AwaitedRestart>,
    /// The daemon's reason for refusing the request, written for its sender.
    pub refusal: Option<String>,
}

/// The restart onto the installed update that a refused request waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwaitedRestart {
    /// Once the daemon's work allows.
    Update,
    /// Once the hub's rollout switches the machine, and then the daemon's
    /// work allows.
    Rollout,
}

impl AwaitedRestart {
    /// The restart that a refusal with `code` promises, if any.
    pub fn promised_by(code: &ErrorCode) -> Option<Self> {
        match code {
            ErrorCode::Updating => Some(Self::Update),
            ErrorCode::UpdateHeldByRollout => Some(Self::Rollout),
            _ => None,
        }
    }

    /// How long a request waits for the restart before it fails.
    pub fn wait_limit(self) -> Duration {
        match self {
            Self::Update => timing::UPDATE_WAIT_TIMEOUT,
            Self::Rollout => timing::ROLLOUT_STAGE_LIMIT + timing::UPDATE_WAIT_TIMEOUT,
        }
    }
}

impl std::fmt::Display for ProtocolMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(refusal) = &self.refusal {
            return write!(f, "daemon protocol mismatch: {refusal}");
        }
        write!(
            f,
            "daemon protocol mismatch: the daemon speaks protocol {}, this Shoal {}; run `shoal daemon install` to update the managed daemon, or restart a foreground daemon with the installed version",
            self.daemon,
            protocol::VERSION
        )
    }
}

impl std::error::Error for ProtocolMismatch {}

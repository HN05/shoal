//! What `shoal status` prints, of this machine's space or another's.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::sessions::TerminalSession;

use crate::output::{daemon::Status, one_of};
use shoal_protocol::status::ReportedStatus;
use shoal_protocol::{model::FoundSpace, status::SpaceStatus, transcripts::Transcript};

/// The daemon's space status with the terminal sessions the CLI finds.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct StatusView {
    #[serde(flatten)]
    pub status: SpaceStatus,
    pub sessions: Vec<TerminalSession>,
    /// Why sessions could not be listed; status still reports the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions_error: Option<String>,
    /// Every session the space's agents reported, with its files here.
    #[serde(default)]
    pub transcripts: Vec<Transcript>,
    /// Why transcripts could not be listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcripts_error: Option<String>,
}

one_of! {
    /// What `shoal status` prints: a space's status, as its machine reports
    /// it or as it last reported to the hub, the spaces an item or a
    /// resource finds, or Shoal's own outside any space.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Statuses {
        Space(StatusView),
        Found(Vec<FoundSpace>),
        Reported(ReportedStatus),
        Shoal(Status),
    }
}

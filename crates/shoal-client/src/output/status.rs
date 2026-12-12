use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::sessions::TerminalSession;

use crate::output::{daemon::Status, one_of};
use shoal_protocol::status::ReportedStatus;
use shoal_protocol::{model::FoundSpace, status::SpaceStatus, transcripts::Transcript};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct StatusView {
    #[serde(flatten)]
    pub status: SpaceStatus,
    pub sessions: Vec<TerminalSession>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions_error: Option<String>,
    #[serde(default)]
    pub transcripts: Vec<Transcript>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcripts_error: Option<String>,
}

one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Statuses {
        Space(StatusView),
        Found(Vec<FoundSpace>),
        Lines(shoal_protocol::status_lines::StatusLines),
        Reported(ReportedStatus),
        Shoal(Status),
    }
}

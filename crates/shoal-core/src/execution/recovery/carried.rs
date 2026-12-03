//! What a restored agent carries over from the saved agent it restores
//! until its hooks report a session of its own: that agent's session and how
//! its space changed since it ran. An agent that exits or stops before
//! reporting one, such as a converted agent whose first start in the new
//! place fails, then leaves the same restore behind instead of one without
//! its session.
use shoal_ids::agent_session_ids::AgentSessionId;

use serde::{Deserialize, Serialize};

use super::{Copied, HandoffBrief, LastSession, Record};

/// The session an execution continues, with how its space changed since
/// the agent that reported it ran.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carried {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
    /// As [`Record::moved`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    /// As [`Record::copied`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied: Option<Copied>,
    /// As [`Record::converted`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub converted: bool,
    /// As [`Record::handoff`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<HandoffBrief>,
}

impl Carried {
    /// What the stopped agent `record` carries.
    pub fn of_record(record: &Record) -> Self {
        Self {
            session: record.session.clone(),
            moved: record.moved,
            copied: record.copied,
            converted: record.converted,
            handoff: record.handoff.clone(),
        }
    }

    /// What the last session `last` carries.
    pub fn of_last_session(last: &LastSession) -> Self {
        Self {
            session: last.session.clone(),
            moved: last.moved,
            copied: last.copied,
            converted: last.converted,
            handoff: last.handoff.clone(),
        }
    }

    /// `record`, which keeps no session of its own, with this session and
    /// these changes of its space.
    pub fn kept_in(self, record: Record) -> Record {
        Record {
            session: self.session,
            moved: record.moved || self.moved,
            copied: record.copied.or(self.copied),
            converted: record.converted || self.converted,
            handoff: record.handoff.or(self.handoff),
            ..record
        }
    }
}

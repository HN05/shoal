//! An agent that exits or stops before its hooks report a session of its own,
//! such as a converted agent whose first start in the new place fails, leaves
//! the same restore behind instead of one without its session.
use shoal_ids::agent_session_ids::AgentSessionId;

use serde::{Deserialize, Serialize};

use super::{Copied, HandoffBrief, LastSession, Record, RestartBrief};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carried {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied: Option<Copied>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub converted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<HandoffBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<RestartBrief>,
}

impl Carried {
    pub fn of_record(record: &Record) -> Self {
        Self {
            session: record.session.clone(),
            moved: record.moved,
            copied: record.copied,
            converted: record.converted,
            handoff: record.handoff.clone(),
            restart: record.restart.clone(),
        }
    }

    pub fn of_last_session(last: &LastSession) -> Self {
        Self {
            session: last.session.clone(),
            moved: last.moved,
            copied: last.copied,
            converted: last.converted,
            handoff: last.handoff.clone(),
            restart: last.restart.clone(),
        }
    }

    pub fn kept_in(self, record: Record) -> Record {
        Record {
            session: self.session,
            moved: record.moved || self.moved,
            copied: record.copied.or(self.copied),
            converted: record.converted || self.converted,
            handoff: record.handoff.or(self.handoff),
            restart: record.restart.or(self.restart),
            ..record
        }
    }
}

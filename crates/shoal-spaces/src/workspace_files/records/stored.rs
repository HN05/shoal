//! What an attached file's row keeps as JSON: who attached it, and the
//! session file a handoff's copy copies.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};
use shoal_protocol::files::{Attacher, SessionCopy};
use shoal_protocol::integrations::IntegrationKind;
use std::path::PathBuf;

use crate::agent::Agent;

/// Who attached a file.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum StoredAttacher {
    User,
    Agent {
        agent: Agent,
        execution: ExecutionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<AgentSessionId>,
    },
}

impl From<Attacher> for StoredAttacher {
    fn from(attacher: Attacher) -> Self {
        match attacher {
            Attacher::User => Self::User,
            Attacher::Agent {
                agent,
                execution,
                session,
            } => Self::Agent {
                agent,
                execution,
                session,
            },
        }
    }
}

impl From<StoredAttacher> for Attacher {
    fn from(attacher: StoredAttacher) -> Self {
        match attacher {
            StoredAttacher::User => Self::User,
            StoredAttacher::Agent {
                agent,
                execution,
                session,
            } => Self::Agent {
                agent,
                execution,
                session,
            },
        }
    }
}

/// The session file a handoff's copy copies.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredSessionCopy {
    agent: Agent,
    session: AgentSessionId,
    integration: IntegrationKind,
    file: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    transcript: bool,
}

impl From<SessionCopy> for StoredSessionCopy {
    fn from(copy: SessionCopy) -> Self {
        let SessionCopy {
            agent,
            session,
            integration,
            file,
            transcript,
        } = copy;
        Self {
            agent,
            session,
            integration,
            file,
            transcript,
        }
    }
}

impl From<StoredSessionCopy> for SessionCopy {
    fn from(copy: StoredSessionCopy) -> Self {
        let StoredSessionCopy {
            agent,
            session,
            integration,
            file,
            transcript,
        } = copy;
        Self {
            agent,
            session,
            integration,
            file,
            transcript,
        }
    }
}

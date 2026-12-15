use agent_client_protocol::v1::schema::{AgentCapabilities, InitializeResponse};
use serde::Deserialize as _;

/// The session methods and fields an agent advertises beyond those every
/// agent serves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Advertised {
    pub resume: bool,
    pub load: bool,
    pub fork: bool,
    pub(crate) system_prompt: bool,
    pub(crate) additional_directories: bool,
}

impl Advertised {
    pub(crate) fn of(capabilities: &AgentCapabilities) -> Self {
        let session = &capabilities.session_capabilities;
        Self {
            resume: session.resume.is_some(),
            load: capabilities.load_session,
            fork: session.fork.is_some(),
            system_prompt: session.system_prompt.is_some(),
            additional_directories: session.additional_directories.is_some(),
        }
    }

    /// What the agent advertised in `initialized`, its answer to the
    /// `initialize` request as the client recorded it; none for anything
    /// else.
    pub fn recorded(initialized: &serde_json::Value) -> Option<Self> {
        let response = InitializeResponse::deserialize(initialized).ok()?;
        Some(Self::of(&response.agent_capabilities))
    }
}

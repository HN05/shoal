use std::collections::BTreeMap;

use crate::connection::Prepared;
use shoal_protocol::{
    config::modes::ModeName,
    model::Workspace,
    protocol::{
        AgentChange, AgentSwitch, ConversionMethod, CreationOptions, operations::StartedWorkspace,
    },
};
use shoal_protocol::{links::issue::Claim, space_names::SpaceSelector};

pub struct NewWorkspace {
    pub chat: SpaceSelector,
    pub branch: String,
    pub issue: Option<crate::forge::items::reference::ItemInput>,
    pub claim: Claim,
    pub base: Option<String>,
    pub options: CreationOptions,
    /// The mode its agent restarts in; `worker` without one.
    pub mode: Option<ModeName>,
    pub agent: AgentChange,
}

pub fn to_workspace(
    new: NewWorkspace,
    env: BTreeMap<String, String>,
) -> Prepared<StartedWorkspace> {
    let NewWorkspace {
        chat,
        branch,
        issue,
        claim,
        base,
        options,
        mode,
        agent,
    } = new;
    let method = ConversionMethod::ConvertToWorkspace {
        chat,
        branch,
        issue,
        claim,
        base,
        options,
        mode,
        agent,
        env: Some(env),
    };
    Prepared::new(method)
}

/// The workspace becomes a chat once its agent's turn ends, in `chat` mode
/// without `mode`.
pub fn to_chat(
    workspace: SpaceSelector,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Prepared<Workspace> {
    Prepared::new(ConversionMethod::ConvertToChat {
        workspace,
        mode,
        agent,
    })
}

pub fn to_agent(
    space: SpaceSelector,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Prepared<Box<AgentSwitch>> {
    Prepared::new(ConversionMethod::ConvertAgent { space, mode, agent })
}

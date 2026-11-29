//! Converting a space to the other kind, or its work to another agent tool.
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

/// The workspace a chat becomes.
pub struct NewWorkspace {
    pub chat: SpaceSelector,
    /// The branch the workspace works on, an existing one or a new one.
    pub branch: String,
    pub issue: Option<crate::forge::items::reference::ItemInput>,
    /// Whether it takes on `issue` while other spaces work it.
    pub claim: Claim,
    /// The branch a new branch starts from.
    pub base: Option<String>,
    pub options: CreationOptions,
    /// The mode its agent restarts in; `worker` without one.
    pub mode: Option<ModeName>,
    /// How its agent carries on there.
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

/// Make `workspace` a chat in `mode`, `chat` without one, once its agent's
/// turn ends, its agent carrying on there as `agent` says.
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

/// Hand the work of `space` over to the agent tool `agent` names, in
/// `mode`, the space's own without one.
pub fn to_agent(
    space: SpaceSelector,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Prepared<Box<AgentSwitch>> {
    Prepared::new(ConversionMethod::ConvertAgent { space, mode, agent })
}

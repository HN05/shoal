use std::collections::BTreeMap;

use crate::connection::Prepared;
use shoal_protocol::{
    config::modes::ModeName,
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

pub fn to_agent(
    space: SpaceSelector,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Prepared<Box<AgentSwitch>> {
    Prepared::new(ConversionMethod::ConvertAgent { space, mode, agent })
}

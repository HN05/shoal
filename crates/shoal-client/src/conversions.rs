use crate::connection::Prepared;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    config::modes::ModeName,
    protocol::{AgentChange, AgentSwitch, ConversionMethod},
};

pub fn to_agent(
    space: SpaceSelector,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Prepared<Box<AgentSwitch>> {
    Prepared::new(ConversionMethod::ConvertAgent { space, mode, agent })
}

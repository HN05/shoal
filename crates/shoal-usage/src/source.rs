use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, member_ids::MemberId,
};
use shoal_protocol::usage::{Account, Tokens};
use shoal_time::UnixTime;

use crate::entries::Made;
use crate::reading::Response;
use crate::record::{Tool, Usage};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub machine: Option<MemberId>,
    pub execution: ExecutionId,
    pub session: AgentSessionId,
    pub tool: Tool,
    pub mode: String,
    pub origin: Option<String>,
    pub account: Option<Account>,
}

impl Source {
    pub fn record(&self, response: Response, read_at: UnixTime) -> Made {
        let usage = Usage {
            machine: self.machine.clone(),
            execution: self.execution.clone(),
            session: self.session.clone(),
            agent: response.agent,
            turn: response.turn,
            tokens: Tokens::of(&response.usage),
            response: response.usage.response,
            tool: Tool {
                name: self.tool.name.clone(),
                version: response.usage.tool_version,
            },
            model: response.usage.model,
            service_tier: response.usage.service_tier,
            mode: self.mode.clone(),
            origin: self.origin.clone(),
            account: self.account.clone(),
        };
        Made {
            at: response.at.unwrap_or(read_at),
            usage,
        }
    }
}

#[cfg(test)]
mod tests;

use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, member_ids::MemberId,
};
use shoal_protocol::usage::Tokens;
use shoal_time::UnixTime;

use crate::entries::Made;
use crate::reading::Response;
use crate::record::{Account, Tool, Usage};

/// What each record of one session holds beside its response, which its
/// reader knows rather than its files.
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
    /// The record of `response`, read at `read_at`, the time it takes when
    /// its report states none.
    pub fn record(&self, response: Response, read_at: UnixTime) -> Made {
        let usage = Usage {
            machine: self.machine.clone(),
            execution: self.execution.clone(),
            session: self.session.clone(),
            agent: response.agent,
            turn: response.turn,
            tokens: Tokens::of(&response.usage),
            response: response.usage.response,
            tool: self.tool.clone(),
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

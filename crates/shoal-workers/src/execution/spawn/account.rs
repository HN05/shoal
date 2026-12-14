use std::ffi::OsString;

use shoal_protocol::{model::ExecutionPlan, transcripts::AgentEnvironment, usage::Account};

use super::AgentLaunch;

impl AgentLaunch {
    pub(in crate::execution) fn usage_account(
        &self,
        command: &[OsString],
        plan: &ExecutionPlan,
    ) -> Option<Account> {
        if let Some(account) = self
            .proxy
            .as_ref()
            .and_then(|proxy| proxy.usage_account.as_ref())
        {
            return Some(account.clone());
        }
        let integration = crate::agents::integration(self.integration?);
        let configured = self.configured_environment(&plan.environment);
        let environment = AgentEnvironment {
            removed: &self.environment.remove,
            ..AgentEnvironment::new(&self.home, &configured, &self.inherited)
        };
        integration.usage_account(command, &plan.space.path, &environment)
    }
}

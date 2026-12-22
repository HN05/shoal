use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::agent::Agent;
use crate::config::{options::Options, permissions::PermissionKey};

#[derive(Debug, Default, Clone, Serialize, Deserialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Gate)]
pub struct GateConfig {
    #[serde(deserialize_with = "crate::agent::configured")]
    pub agent: Option<Agent>,
    /// The gate's own agent tiers, over `[agents]`'s.
    pub ranking: Option<shoal_protocol::agent_tiers::AgentTiers>,
    pub(crate) instructions: Option<String>,
    /// The cases the gate passes to the user, each of which an escalation
    /// quotes word for word.
    #[option(default = Vec::new())]
    pub(crate) escalate: Option<Vec<String>>,
    #[option(section)]
    pub(crate) issue_open: GateKeyConfig,
    #[option(section)]
    pub(crate) pr_open: GateKeyConfig,
    #[option(section)]
    pub(crate) issue_other_repositories: GateKeyConfig,
    #[option(section)]
    pub(crate) merge: GateKeyConfig,
    #[option(section)]
    pub(crate) push: GateKeyConfig,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = GateKey)]
pub(crate) struct GateKeyConfig {
    pub(crate) instructions: Option<String>,
    #[option(default = Vec::new())]
    pub(crate) escalate: Option<Vec<String>>,
}

impl GateConfig {
    /// Refuse invalid tiers of the gate's own, and an escalation case without
    /// text, which no verdict could quote.
    pub(crate) fn validate(&self) -> Result<()> {
        if let Some(ranking) = &self.ranking {
            crate::config_error::at(&["gate", "ranking"], ranking.validate())?;
        }
        let tables = [
            ("gate", &self.escalate),
            ("gate.issue_open", &self.issue_open.escalate),
            ("gate.pr_open", &self.pr_open.escalate),
            (
                "gate.issue_other_repositories",
                &self.issue_other_repositories.escalate,
            ),
            ("gate.merge", &self.merge.escalate),
            ("gate.push", &self.push.escalate),
        ];
        for (table, cases) in tables {
            ensure!(
                cases.iter().flatten().all(|case| !case.trim().is_empty()),
                "{table}.escalate: a case needs text"
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GateRules {
    pub instructions: Vec<String>,
    pub escalate: Vec<String>,
}

impl Gate {
    pub fn rules(&self, governing: &[PermissionKey]) -> GateRules {
        let keys = governing.iter().filter_map(|&key| self.key(key));
        let tables = std::iter::once((&self.instructions, &self.escalate))
            .chain(keys.map(|key| (&key.instructions, &key.escalate)));
        let mut rules = GateRules::default();
        for (instructions, escalate) in tables {
            rules.instructions.extend(instructions.clone());
            for case in escalate {
                if !rules.escalate.contains(case) {
                    rules.escalate.push(case.clone());
                }
            }
        }
        rules
    }

    fn key(&self, key: PermissionKey) -> Option<&GateKey> {
        match key {
            PermissionKey::IssueOpen => Some(&self.issue_open),
            PermissionKey::PrOpen => Some(&self.pr_open),
            PermissionKey::IssueOtherRepositories => Some(&self.issue_other_repositories),
            PermissionKey::Merge => Some(&self.merge),
            PermissionKey::Push => Some(&self.push),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;

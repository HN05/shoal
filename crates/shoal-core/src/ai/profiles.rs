use std::collections::BTreeMap;

use super::builtin;

#[derive(Debug, Default)]
pub struct Agents {
    pub(crate) defaults: Agent,
    pub(crate) profiles: BTreeMap<String, Agent>,
}

impl Agents {
    pub(crate) fn entries(&self) -> impl Iterator<Item = (String, &Agent)> {
        std::iter::once(("agents".to_owned(), &self.defaults)).chain(
            self.profiles
                .iter()
                .map(|(name, agent)| (format!("agents.profiles.{name}"), agent)),
        )
    }

    pub(super) fn runs_as_agent(&self, name: &str) -> bool {
        builtin::find(name).is_some()
            || self
                .profiles
                .get(name)
                .is_some_and(|agent| agent.command.is_some() || agent.base.is_some())
    }

    pub(crate) fn base(&self, name: &str) -> Option<&str> {
        let explicit = self
            .profiles
            .get(name)
            .and_then(|agent| agent.base.as_deref());
        explicit.or_else(|| {
            self.defaults
                .base
                .as_deref()
                .filter(|base| *base != name && self.runs_as_agent(name))
        })
    }
}

macro_rules! profile_fields {
    ($declare:ident) => {
        $declare! {
            command: Option<Vec<String>>,
            resume_command: Option<Vec<String>>,
            enabled: Option<bool>,
            base: Option<String>,
            instructions: Option<Vec<String>>,
            resume: Option<Vec<String>>,
            resume_latest: Option<Vec<String>>,
            fork: Option<Vec<String>>,
            add_dir: Option<Vec<String>>,
            model: Option<String>,
            effort: Option<String>,
            model_args: Option<Vec<String>>,
            effort_args: Option<Vec<String>>,
            gate: Option<Vec<String>>,
            gate_resume: Option<Vec<String>>,
            #[option(named)]
            env: std::collections::BTreeMap<String, String>,
            env_remove: Option<Vec<String>>,
            retry: Option<bool>,
            prompt_cache_minutes: Option<u64>,
            transport: Option<crate::ai::Transport>,
            skill_dir: Option<std::path::PathBuf>,
            instructions_file: Option<std::path::PathBuf>,
            proxy: Option<crate::proxy::Choice>,
        }
    };
}
pub(crate) use profile_fields;

macro_rules! agent {
    ($($(#[$attr:meta])* $field:ident: $ty:ty,)*) => {
        #[derive(Debug, Default)]
        pub(crate) struct Agent {
            /// The family of a profile, which `[agents]` cannot share.
            pub(crate) family: Option<shoal_protocol::agent_tiers::AgentFamily>,
            $(pub(crate) $field: $ty,)*
        }
    };
}

profile_fields!(agent);

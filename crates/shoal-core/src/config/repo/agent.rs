use crate::agent::Agent;
use crate::config::options::Options;

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Deserialize, Serialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = AgentSettings)]
pub struct AgentConfig {
    #[option(named_sections, default = crate::config::agents::built_in())]
    pub(crate) profiles: std::collections::BTreeMap<String, crate::config::agents::AgentToolConfig>,
    #[serde(deserialize_with = "crate::agent::configured")]
    pub default: Option<Agent>,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    #[option(default = crate::config::RunLimit::Dynamic)]
    pub max_heavy_running: Option<crate::config::RunLimit>,
    #[option(default = vec!["/tmp".into()])]
    pub(crate) dirs: Option<Vec<String>>,
    pub git_profile: Option<String>,
}

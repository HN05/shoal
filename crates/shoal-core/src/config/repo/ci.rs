//! The `[ci]` section.
use crate::config::options::Options;

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, Options)]
#[serde(default, deny_unknown_fields)]
#[options(resolved = Ci)]
pub struct CiConfig {
    #[option(default = false)]
    pub cancel_on_conflict: Option<bool>,
    #[option(default = false)]
    pub cancel_superseded: Option<bool>,
}

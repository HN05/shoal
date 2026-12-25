use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a machine reports of its runs: by repository origin, the median
/// duration in seconds of each run key's whole runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Medians(pub BTreeMap<crate::repository::OriginKey, Runs>);

/// The median duration in seconds of each run key's whole runs.
pub type Runs = BTreeMap<String, u64>;

/// A machine's speed at a repository's work, in percent of the machines it
/// shares run keys with there: 200 takes half their time.
pub type Speed = u32;

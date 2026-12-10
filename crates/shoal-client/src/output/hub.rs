use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::hub::pairing::Pairing;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Paired {
    #[serde(flatten)]
    pub pairing: Pairing,
    pub join: String,
    pub installer: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

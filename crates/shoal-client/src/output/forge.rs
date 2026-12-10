use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ApiResponse(pub serde_json::Value);

crate::output::one_of! {
    pub enum CiActOutcome {
        Checks(crate::forge::ci::CiActed),
        Run(crate::forge::ci::run_action::RunActed),
    }
}

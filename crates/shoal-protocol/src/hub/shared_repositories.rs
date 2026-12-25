use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::repository::OriginKey;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SharedRepository {
    pub url: String,
    pub name: String,
}

pub type Edit = super::sharing::Edit<OriginKey, SharedRepository>;

pub type Copy = super::sharing::Copy<OriginKey, SharedRepository>;

pub type ConfigEdit = super::sharing::Edit<OriginKey, String>;

pub type ConfigCopy = super::sharing::Copy<OriginKey, String>;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct Account {
    pub hash: AccountHash,
    pub login: Login,
}

impl Account {
    pub fn new(login: Login, identity: &str) -> Option<Self> {
        (!identity.trim().is_empty()).then(|| Self {
            login,
            hash: AccountHash::of(identity),
        })
    }
}

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String")]
pub struct AccountHash(String);

impl AccountHash {
    pub fn of(account: &str) -> Self {
        let digest = Sha256::digest(account.as_bytes());
        Self(hex::encode(&digest[..16]))
    }
}

impl TryFrom<String> for AccountHash {
    type Error = &'static str;

    fn try_from(hash: String) -> Result<Self, Self::Error> {
        if hash.len() != 32 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("invalid account hash");
        }
        Ok(Self(hash))
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Login {
    Subscription,
    ApiKey,
    Gateway,
}

#[cfg(test)]
mod tests;

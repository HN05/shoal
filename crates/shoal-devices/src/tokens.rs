//! The store keeps a token's hash, never the token. A renewal token reads
//! `<device>.<generation>.<nonce>.<tag>`. The tag, an HMAC under a key the
//! device's record keeps, proves that Shoal issued the token. So an earlier
//! generation that comes back is a reuse, which revokes the device, and a
//! forged one revokes nothing.
use std::fmt;

use anyhow::{Result, anyhow};
use ring::{
    digest, hmac,
    rand::{SecureRandom as _, SystemRandom},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::devices::{AccessToken, RenewalToken};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub(crate) struct TokenHash(String);

impl TokenHash {
    pub(crate) fn of(token: &str) -> Self {
        Self(hex::encode(digest::digest(
            &digest::SHA256,
            token.as_bytes(),
        )))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub(crate) struct TagKey(String);

impl fmt::Debug for TagKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TagKey(<redacted>)")
    }
}

impl TagKey {
    fn key(&self) -> hmac::Key {
        hmac::Key::new(hmac::HMAC_SHA256, self.0.as_bytes())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Fresh {
    pub(crate) device: DeviceId,
    pub(crate) access: AccessToken,
    pub(crate) nonce: String,
    pub(crate) key: TagKey,
}

impl Fresh {
    pub(crate) fn draw() -> Result<Self> {
        Ok(Self {
            device: DeviceId::generate(),
            access: AccessToken::from(random()?),
            nonce: random()?,
            key: TagKey(random()?),
        })
    }
}

pub(crate) fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    (SystemRandom::new().fill(&mut bytes))
        .map_err(|_| anyhow!("the system has no random bytes"))?;
    Ok(hex::encode(bytes))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Renewal {
    pub(crate) device: DeviceId,
    pub(crate) generation: u64,
    nonce: String,
    tag: String,
}

impl Renewal {
    pub(crate) fn issue(device: &DeviceId, generation: u64, nonce: &str, key: &TagKey) -> Self {
        let signed = signed(device, generation, nonce);
        let tag = hmac::sign(&key.key(), signed.as_bytes());
        Self {
            device: device.clone(),
            generation,
            nonce: nonce.to_owned(),
            tag: hex::encode(tag.as_ref()),
        }
    }

    pub(crate) fn read(token: &RenewalToken) -> Option<Self> {
        let mut parts = token.expose().split('.');
        let (device, generation, nonce, tag) =
            (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() || device.is_empty() {
            return None;
        }
        Some(Self {
            device: DeviceId::from(device.to_owned()),
            generation: generation.parse().ok()?,
            nonce: nonce.to_owned(),
            tag: tag.to_owned(),
        })
    }

    pub(crate) fn tagged_by(&self, key: &TagKey) -> bool {
        let Ok(tag) = hex::decode(&self.tag) else {
            return false;
        };
        let signed = signed(&self.device, self.generation, &self.nonce);
        hmac::verify(&key.key(), signed.as_bytes(), &tag).is_ok()
    }

    pub(crate) fn token(&self) -> RenewalToken {
        let Self {
            device,
            generation,
            nonce,
            tag,
        } = self;
        RenewalToken::from(format!("{device}.{generation}.{nonce}.{tag}"))
    }
}

fn signed(device: &DeviceId, generation: u64, nonce: &str) -> String {
    format!("{device}.{generation}.{nonce}")
}

#[cfg(test)]
pub(crate) fn key(text: &str) -> TagKey {
    TagKey(text.to_owned())
}

#[cfg(test)]
mod tests;

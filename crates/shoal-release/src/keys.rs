use anyhow::{Context as _, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use ring::signature::{ED25519, ED25519_PUBLIC_KEY_LEN, UnparsedPublicKey};

const EMBEDDED: &str = include_str!("../trusted-keys.txt");

/// The keys whose signature makes a release official. Outside tests they come
/// only from this build, so no caller, server or hub can add one.
#[derive(Debug)]
pub struct TrustedKeys(Vec<TrustedKey>);

#[derive(Debug)]
struct TrustedKey {
    name: String,
    public: [u8; ED25519_PUBLIC_KEY_LEN],
}

impl TrustedKeys {
    pub fn embedded() -> Self {
        Self::read(EMBEDDED).expect("a test reads the embedded keys")
    }

    #[cfg(feature = "test-support")]
    pub fn parse(text: &str) -> Result<Self> {
        Self::read(text)
    }

    pub(crate) fn read(text: &str) -> Result<Self> {
        let mut keys: Vec<TrustedKey> = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (name, encoded) = line.split_once(' ').context("a trusted key has no name")?;
            ensure!(
                keys.iter().all(|key| key.name != name),
                "two trusted keys are named {name}"
            );
            let public = BASE64
                .decode(encoded)
                .ok()
                .and_then(|bytes| bytes.try_into().ok())
                .with_context(|| format!("trusted key {name} is not an Ed25519 public key"))?;
            keys.push(TrustedKey {
                name: name.to_owned(),
                public,
            });
        }
        Ok(Self(keys))
    }

    /// One valid signature suffices, so a release can carry those of an old
    /// and a new key while machines move to the new one. Each names its public
    /// key, because a retired key can sign for old builds that trust it.
    pub(crate) fn check(&self, message: &[u8], signatures: &str) -> Result<()> {
        ensure!(!self.0.is_empty(), "this build trusts no release key");
        let mut mismatched = None;
        for (public, signature) in signatures.lines().filter_map(|line| line.split_once(' ')) {
            let Some(key) = self
                .0
                .iter()
                .find(|key| BASE64.encode(key.public) == public)
            else {
                continue;
            };
            if key.signed(message, signature) {
                return Ok(());
            }
            mismatched = Some(&key.name);
        }
        match mismatched {
            Some(name) => bail!("the signature by release key {name} does not match the manifest"),
            None => bail!("no trusted release key signed the manifest"),
        }
    }
}

impl TrustedKey {
    fn signed(&self, message: &[u8], encoded: &str) -> bool {
        BASE64.decode(encoded).is_ok_and(|signature| {
            UnparsedPublicKey::new(&ED25519, self.public)
                .verify(message, &signature)
                .is_ok()
        })
    }
}

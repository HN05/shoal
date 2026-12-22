//! The encryption of Happy's session records and messages, which must match
//! happy-cli's byte for byte.
use aes_gcm::{
    Aes256Gcm,
    aead::{Aead as _, Generate, KeyInit as _},
};
use anyhow::{Context, Result, ensure};
use crypto_secretbox::{
    XSalsa20Poly1305,
    aead::{Aead, AeadCore, KeyInit, Nonce, OsRng, rand_core::RngCore},
};
use salsa20::{cipher::consts::U10, hsalsa};
use x25519_dalek::{PublicKey, StaticSecret};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Variant {
    Legacy,
    DataKey,
}

impl Variant {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Variant::Legacy => "legacy",
            Variant::DataKey => "dataKey",
        }
    }
}

pub(crate) fn random_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    key
}

pub(crate) fn encrypt(key: &[u8], variant: Variant, plaintext: &[u8]) -> Result<Vec<u8>> {
    ensure!(key.len() == 32, "Happy encryption keys are 32 bytes");
    match variant {
        Variant::Legacy => {
            let cipher = XSalsa20Poly1305::new_from_slice(key)?;
            let nonce = XSalsa20Poly1305::generate_nonce(&mut OsRng);
            let ciphertext = cipher
                .encrypt(&nonce, plaintext)
                .context("secretbox encryption failed")?;
            Ok([nonce.as_slice(), ciphertext.as_slice()].concat())
        }
        Variant::DataKey => {
            let cipher = Aes256Gcm::new_from_slice(key)?;
            let nonce = aes_gcm::Nonce::generate();
            let ciphertext = cipher
                .encrypt(&nonce, plaintext)
                .context("AES-GCM encryption failed")?;
            Ok([&[0u8][..], nonce.as_slice(), ciphertext.as_slice()].concat())
        }
    }
}

pub(crate) fn seal_for_account(data: &[u8], account_public_key: &[u8]) -> Result<Vec<u8>> {
    let recipient: [u8; 32] = account_public_key
        .try_into()
        .context("Happy account public key must be 32 bytes")?;
    let ephemeral = StaticSecret::from(random_key());
    let nonce = XSalsa20Poly1305::generate_nonce(&mut OsRng);
    seal(data, &PublicKey::from(recipient), &ephemeral, &nonce)
}

fn seal(
    data: &[u8],
    recipient: &PublicKey,
    ephemeral: &StaticSecret,
    nonce: &Nonce<XSalsa20Poly1305>,
) -> Result<Vec<u8>> {
    let ciphertext = salsa_box(recipient, ephemeral)
        .encrypt(nonce, data)
        .context("box encryption failed")?;
    Ok([
        &[0u8][..],
        PublicKey::from(ephemeral).as_bytes().as_slice(),
        nonce.as_slice(),
        ciphertext.as_slice(),
    ]
    .concat())
}

/// NaCl's `crypto_box`, which happy-cli's tweetnacl opens: X25519, then
/// HSalsa20 with a zero input to derive the XSalsa20-Poly1305 key.
pub(crate) fn salsa_box(public: &PublicKey, secret: &StaticSecret) -> XSalsa20Poly1305 {
    let shared = secret.diffie_hellman(public);
    let key: [u8; 32] = hsalsa::<U10>(shared.as_bytes().into(), &Default::default()).into();
    XSalsa20Poly1305::new(&key.into())
}

#[cfg(test)]
mod tests;

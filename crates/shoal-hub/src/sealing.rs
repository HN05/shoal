//! Sealing a link, as [`shoal_protocol::hub::link`] describes.
use anyhow::{Result, anyhow};
use ring::{
    aead,
    agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519},
    hkdf,
    rand::SystemRandom,
};
use shoal_protocol::hub::{
    ExchangeKey,
    link::{HUB_TO_MEMBER, MEMBER_TO_HUB, Signer, Transcript},
};

/// This side's ephemeral key for one link's exchange.
pub struct Exchange {
    private: EphemeralPrivateKey,
    pub public: ExchangeKey,
}

/// The keys of one link: of the frames this side sends, and of those it
/// receives.
pub struct Keys {
    pub sending: Sealer,
    pub receiving: Opener,
}

impl Exchange {
    pub fn new() -> Result<Self> {
        let private = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new())
            .map_err(|_| anyhow!("could not make an exchange key"))?;
        let public = private
            .compute_public_key()
            .map_err(|_| anyhow!("could not read an exchange key"))?;
        Ok(Self {
            public: ExchangeKey::try_from(public.as_ref())?,
            private,
        })
    }

    /// The keys of the link whose handshake `transcript` holds, for `side`.
    pub fn keys(self, transcript: &Transcript, side: Signer) -> Result<Keys> {
        let theirs = match side {
            Signer::Hub => &transcript.hello.exchange,
            Signer::Member => &transcript.hub_exchange,
        };
        let peer = UnparsedPublicKey::new(&X25519, theirs.as_bytes());
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, &transcript.salt());
        let [to_hub, to_member] = agreement::agree_ephemeral(self.private, &peer, |shared| {
            let secret = salt.extract(shared);
            [MEMBER_TO_HUB, HUB_TO_MEMBER].map(|info| derive(&secret, info))
        })
        .map_err(|_| anyhow!("the other side's exchange key is not a valid X25519 key"))?;
        let (sending, receiving) = match side {
            Signer::Hub => (to_member?, to_hub?),
            Signer::Member => (to_hub?, to_member?),
        };
        Ok(Keys {
            sending: Sealer {
                key: sending,
                next: 0,
            },
            receiving: Opener {
                key: receiving,
                next: 0,
            },
        })
    }
}

/// The key HKDF expands `secret` to with `info`.
fn derive(secret: &hkdf::Prk, info: &[u8]) -> Result<aead::LessSafeKey> {
    let info = [info];
    let okm = (secret.expand(&info, &aead::CHACHA20_POLY1305))
        .map_err(|_| anyhow!("could not derive a link key"))?;
    Ok(aead::LessSafeKey::new(aead::UnboundKey::from(okm)))
}

/// The channel every frame of a link goes on, until a carrier gives each
/// stream a channel of its own.
const CHANNEL: u32 = 0;

/// The nonce of frame `seq` of `channel`: the channel, then the number,
/// each big-endian.
fn nonce(channel: u32, seq: u64) -> aead::Nonce {
    let mut nonce = [0; aead::NONCE_LEN];
    nonce[..4].copy_from_slice(&channel.to_be_bytes());
    nonce[4..].copy_from_slice(&seq.to_be_bytes());
    aead::Nonce::assume_unique_for_key(nonce)
}

/// Seals the frames one side sends, in order.
pub struct Sealer {
    key: aead::LessSafeKey,
    next: u64,
}

impl Sealer {
    /// `frame` encrypted, with its tag after it.
    pub fn seal(&mut self, mut frame: Vec<u8>) -> Vec<u8> {
        let seq = self.next;
        self.next += 1;
        (self
            .key
            .seal_in_place_append_tag(nonce(CHANNEL, seq), aead::Aad::empty(), &mut frame))
        .expect("ChaCha20-Poly1305 seals any frame a link takes");
        frame
    }
}

/// Opens the frames one side receives, each once and in order: a frame
/// opens only with the number of the one after the last that opened.
pub struct Opener {
    key: aead::LessSafeKey,
    next: u64,
}

impl Opener {
    pub fn open(&mut self, mut sealed: Vec<u8>) -> Result<Vec<u8>> {
        let opened = (self.key)
            .open_in_place(nonce(CHANNEL, self.next), aead::Aad::empty(), &mut sealed)
            .map_err(|_| anyhow!("a hub link frame does not open with the link's key"))?;
        let length = opened.len();
        sealed.truncate(length);
        self.next += 1;
        Ok(sealed)
    }

    pub fn fresh(&self) -> bool {
        self.next == 0
    }
}

#[cfg(test)]
pub(crate) mod tests;

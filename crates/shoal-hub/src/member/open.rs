use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::{
    hub::{
        Fingerprint, Nonce, PublicKey, Route, Signature,
        link::{
            Frame, Hello, HubVersion, Intent, Opening, Refusal, RefusalProof, Signer, Transcript,
            Updates,
        },
    },
    protocol::{Method, Request, VERSION},
};

use super::connect::Transport;
use crate::{
    Hub,
    identity::{Identity, nonce, verify},
    log,
    pairing::code_proof,
    sealing::Exchange,
    shown,
    transport::Channel,
};

const OPEN_TIMEOUT: Duration = Duration::from_secs(60);

pub(super) struct Plan {
    pub route: Route,
    pub intent: Intent,
    pub key: Identity,
    pub code: Option<String>,
    pub expected: Expected,
    pub updates: Updates,
}

pub(super) enum Opened {
    Welcomed(Welcomed),
    /// Anyone between the sides could have sent a refusal that did not come
    /// `sealed`.
    Refused(Box<LinkRefused>),
}

pub(super) struct LinkRefused {
    pub refusal: Refusal,
    pub sealed: bool,
    pub hub_version: Option<HubVersion>,
}

pub(super) struct Welcomed {
    pub member: MemberId,
    pub number: MemberNumber,
    pub name: String,
    pub hub_key: PublicKey,
}

pub(super) enum Expected {
    Key(PublicKey),
    Fingerprint(Fingerprint),
    Any,
}

impl Expected {
    fn admits(&self, key: &PublicKey) -> bool {
        match self {
            Self::Key(expected) => expected == key,
            Self::Fingerprint(expected) => expected == &key.fingerprint(),
            Self::Any => true,
        }
    }
}

impl Hub {
    pub(super) async fn open_link(&self, plan: Plan) -> Result<(Transport, Opened)> {
        let Plan {
            route,
            intent,
            key,
            code,
            expected,
            updates,
        } = plan;
        let late = || {
            anyhow!(
                "the hub at {route} did not answer within {}s",
                OPEN_TIMEOUT.as_secs()
            )
        };
        let connected = tokio::time::timeout(OPEN_TIMEOUT, Transport::connect(&route)).await;
        let mut transport = connected.map_err(|_| late())??;
        let opened = self.open_on(transport.channel(), intent, &key, code, expected, updates);
        match tokio::time::timeout(OPEN_TIMEOUT, opened).await {
            Ok(Ok(opened)) => Ok((transport, opened)),
            Ok(Err(error)) => Err(transport.failure(error).await),
            Err(_) => Err(late()),
        }
    }

    async fn open_on(
        &self,
        channel: &mut Channel,
        intent: Intent,
        identity: &Identity,
        code: Option<String>,
        expected: Expected,
        updates: Updates,
    ) -> Result<Opened> {
        let exchange = Exchange::new()?;
        let hello = Hello {
            version: env!("CARGO_PKG_VERSION").into(),
            nonce: nonce(),
            exchange: exchange.public.clone(),
            instance: self.hub_instance(),
            updates,
            intent,
        };
        channel.send_json(&opening(&hello)?).await?;
        let (key, transcript) = match channel.expect::<Frame>().await? {
            Frame::Refused(refusal) => {
                let hub_version = hub_version(&refusal, &hello.nonce, &expected);
                if hub_version.is_some()
                    && let Some(proof) = refusal_proof(&refusal, &hello, identity)
                {
                    prove_refused(channel, &proof).await;
                }
                return Ok(Opened::Refused(Box::new(LinkRefused {
                    refusal,
                    sealed: false,
                    hub_version,
                })));
            }
            Frame::Challenge {
                key,
                nonce,
                exchange: theirs,
                signature,
            } => {
                let transcript = Transcript {
                    hello,
                    hub_nonce: nonce,
                    hub_exchange: theirs,
                };
                check_hub(&key, &transcript, &signature, &expected)?;
                (key, transcript)
            }
            frame => bail!(
                "expected the hub's challenge, not {}",
                shown(&format!("{frame:?}"))
            ),
        };
        let signed = transcript.signed(Signer::Member);
        let code = code.map(|code| code_proof(&code, &signed));
        let signature = identity.sign(&signed);
        channel.send(&Frame::Proof { signature, code }).await?;
        channel
            .seal(exchange.keys(&transcript, Signer::Member)?)
            .await?;
        Ok(match channel.expect::<Frame>().await? {
            Frame::Welcome {
                member,
                number,
                name,
                ..
            } => Opened::Welcomed(Welcomed {
                member,
                number,
                name,
                hub_key: key,
            }),
            Frame::Refused(refusal) => Opened::Refused(Box::new(LinkRefused {
                hub_version: hub_version(&refusal, &transcript.hello.nonce, &expected),
                refusal,
                sealed: channel.sealed_last(),
            })),
            frame => bail!(
                "expected the hub's welcome, not {}",
                shown(&format!("{frame:?}"))
            ),
        })
    }

    /// Tells this installation from a copy of its state directory elsewhere.
    fn hub_instance(&self) -> String {
        use sha2::Digest as _;
        let machine =
            crate::process::machine::id().unwrap_or_else(crate::process::machine::hostname);
        let digest = sha2::Sha256::new()
            .chain_update(machine)
            .chain_update([0])
            .chain_update(self.paths.state.as_os_str().as_encoded_bytes())
            .finalize();
        hex::encode(digest)
    }
}

fn check_hub(
    key: &PublicKey,
    transcript: &Transcript,
    signature: &Signature,
    expected: &Expected,
) -> Result<()> {
    if !verify(key, &transcript.signed(Signer::Hub), signature) {
        bail!("the hub's signature does not check");
    }
    if !expected.admits(key) {
        bail!(
            "the hub's key is not the one this machine paired with, so something between them poses as the hub"
        );
    }
    Ok(())
}

fn hub_version(refusal: &Refusal, nonce: &Nonce, expected: &Expected) -> Option<HubVersion> {
    let signed = refusal.version.as_ref()?;
    let bytes = HubVersion::signed(&signed.version, signed.schema, nonce);
    let checks = expected.admits(&signed.key) && verify(&signed.key, &bytes, &signed.signature);
    checks.then(|| signed.clone())
}

fn refusal_proof(refusal: &Refusal, hello: &Hello, identity: &Identity) -> Option<RefusalProof> {
    let challenge = refusal.challenge.as_ref()?;
    let Intent::Connect { member } = &hello.intent else {
        return None;
    };
    let signed = RefusalProof::signed(member, &hello.version, &hello.nonce, challenge);
    Some(RefusalProof {
        signature: identity.sign(&signed),
    })
}

async fn prove_refused(channel: &Channel, proof: &RefusalProof) {
    if let Err(error) = channel.send_json_written(proof).await {
        log!("hub: could not prove this machine's key to the hub that refused it: {error:#}");
    }
}

fn opening(hello: &Hello) -> Result<Request> {
    let hello = serde_json::to_value(hello).context("write the hub link hello")?;
    Ok(Request {
        protocol: VERSION,
        id: 1,
        method: Method::HubLink(Opening::HubLink(hello)),
        scope: None,
        listing_on: None,
        gateway: None,
    })
}

#[cfg(test)]
mod tests;

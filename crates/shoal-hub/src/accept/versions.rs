use std::{collections::HashMap, time::Duration};

use serde_json::Value;
use shoal_daemon_base::notifications::About;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        Member, Nonce, PublicKey,
        link::{Frame, HubVersion, Refusal, RefusalProof, RefusalReason, Updates},
    },
    protocol,
};
use tokio::time::Instant;

use super::{PROOF_TIMEOUT, refusal};
use crate::{
    Hub,
    daemon::Daemon,
    identity, log, members,
    packages::dark::{self, restarts::window_ends as restart_window_ends},
    time::UnixTime,
    transport::Channel,
};

const OWN_VERSION: &str = env!("CARGO_PKG_VERSION");

impl Hub {
    pub(super) async fn refuse_version(
        &self,
        daemon: &dyn Daemon,
        opening: &Value,
        protocol: u32,
    ) -> ReleaseRefused {
        let recorded = self.refused_member(opening).await;
        let member = recorded.as_ref().map(|recorded| &recorded.member);
        let message = self.alert_refused(daemon, opening, protocol, member).await;
        let nonce: Option<Nonce> = serde_json::from_value(opening["nonce"].clone()).ok();
        let challenged = (nonce.as_ref().zip(recorded)).and_then(|(nonce, recorded)| {
            Challenged::of(recorded, opening, nonce, identity::nonce())
        });
        let version = match &nonce {
            Some(nonce) => self.signed_version(nonce).await,
            None => None,
        };
        let refusal = Refusal {
            version,
            challenge: (challenged.as_ref()).map(|challenged| challenged.challenge.clone()),
            ..refusal(RefusalReason::Version, message)
        };
        ReleaseRefused {
            refusal,
            challenged,
        }
    }

    /// The refusal goes under a daemon operation,
    /// if the daemon is not exiting; the wait for the member holds none.
    pub(super) async fn refuse_release(&self, mut channel: Channel, refused: ReleaseRefused) {
        let ReleaseRefused {
            refusal,
            challenged,
        } = refused;
        log!("hub: refused a link: {}", refusal.message);
        let operation = self.gates.operation_unless_exiting().await;
        let sent = channel.send_json_written(&Frame::Refused(refusal)).await;
        drop(operation);
        if let (Ok(()), Some(challenged)) = (sent, challenged)
            && let Some(proof) = answer(&mut channel).await
            && challenged.proves(&proof)
        {
            self.hear_refused(challenged).await;
        }
        channel.close().await;
    }

    /// Until a link of the member opens, its refusals' silence may take it
    /// dark again. A revocation since the refusal leaves its records, and so
    /// does a daemon that is exiting, whose update never waits for a write
    /// outside an operation.
    async fn hear_refused(&self, challenged: Challenged) {
        let Challenged {
            member, version, ..
        } = challenged;
        log!("hub: member {member}, refused for running Shoal {version}, proved its key");
        let Some(_operation) = self.gates.operation_unless_exiting().await else {
            return;
        };
        let (id, at) = (member.clone(), UnixTime::now());
        let at_risk = self.capacities.at_risk(&member);
        let heard = (self.store).write(move |tx| {
            if !members::admitted(&tx.state(), &id) {
                return Ok(());
            }
            dark::refusals::hear(tx, &id, at, at_risk)?;
            members::runs(tx, &id, &version)
        });
        if let Err(error) = heard.await {
            log!("hub: could not record that member {member} is back: {error:#}");
        }
    }

    /// What a peer sends here is not yet authenticated. So the alert names
    /// only a member the hub recorded, keeps the claimed version short and
    /// printable, and comes at most once an hour for each member, or for all
    /// joiners together.
    async fn alert_refused(
        &self,
        daemon: &dyn Daemon,
        opening: &Value,
        protocol: u32,
        member: Option<&Member>,
    ) -> String {
        let theirs = claimed_version(opening);
        let name = match member {
            Some(member) => format!("machine {}", member.name),
            None => "a machine joining".to_owned(),
        };
        let newer = shoal_core::update::is_newer(&theirs, OWN_VERSION)
            .unwrap_or(protocol > protocol::VERSION);
        let updates = serde_json::from_value(opening["updates"].clone()).unwrap_or(Updates::Manual);
        let Advice { update, grace } = advice(updates, newer);
        let message = format!(
            "The hub refused {name}, which runs Shoal {theirs} (protocol {protocol}); this hub runs Shoal {OWN_VERSION} (protocol {}) and takes only that one: {update}",
            protocol::VERSION
        );
        let alerted = member.map(|member| member.id.clone());
        let connected_until = (alerted.as_ref())
            .and_then(|member| restart_window_ends(&self.store.state(), member))
            .map(instant_at);
        if self.refusal_alerts.due(alerted, grace, connected_until) {
            self.notify(
                daemon,
                About::named(None),
                AlertKind::HubRefused,
                message.to_string(),
            )
            .await;
        }
        message
    }

    async fn signed_version(&self, nonce: &Nonce) -> Option<HubVersion> {
        let identity = self.hub_identity().await.ok()?;
        let schema = self.store.state_version();
        Some(HubVersion {
            version: OWN_VERSION.to_owned(),
            schema,
            key: identity.public.clone(),
            signature: identity.sign(&HubVersion::signed(OWN_VERSION, schema, nonce)),
        })
    }

    async fn refused_member(&self, opening: &Value) -> Option<members::Recorded> {
        let id = opening["intent"]["connect"]["member"].as_str()?;
        let id = MemberId::from(id.to_owned());
        let own = self.hub_identity().await.ok()?.public.clone();
        members::find(&self.store.state(), &id, &own)
    }
}

pub(super) struct ReleaseRefused {
    refusal: Refusal,
    challenged: Option<Challenged>,
}

struct Challenged {
    member: MemberId,
    key: PublicKey,
    challenge: Nonce,
    signed: Vec<u8>,
    version: String,
}

impl Challenged {
    fn of(
        recorded: members::Recorded,
        opening: &Value,
        nonce: &Nonce,
        challenge: Nonce,
    ) -> Option<Self> {
        if recorded.revoked_at.is_some() {
            return None;
        }
        let claimed = opening["version"].as_str().unwrap_or_default();
        let member = recorded.member.id;
        let signed = RefusalProof::signed(&member, claimed, nonce, &challenge);
        Some(Self {
            member,
            key: recorded.key,
            challenge,
            signed,
            version: claimed_version(opening),
        })
    }

    fn proves(&self, proof: &RefusalProof) -> bool {
        identity::verify(&self.key, &self.signed, &proof.signature)
    }
}

async fn answer(channel: &mut Channel) -> Option<RefusalProof> {
    match tokio::time::timeout(PROOF_TIMEOUT, channel.receive::<RefusalProof>()).await {
        Ok(Ok(proof)) => proof,
        Ok(Err(_)) | Err(_) => None,
    }
}

const ALERT_EVERY: Duration = Duration::from_secs(60 * 60);

/// A member that follows the hub's version installs it meanwhile, and its
/// daemon restarts on it once idle.
pub(crate) const FOLLOW_GRACE: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, PartialEq, Eq)]
struct Advice {
    update: String,
    grace: Duration,
}

fn advice(updates: Updates, newer: bool) -> Advice {
    let advice = |update: String, grace| Advice { update, grace };
    match (updates, newer) {
        // It installs an older release only where that reads its state.
        (Updates::Follows, true) => advice("run shoal update on the hub".into(), FOLLOW_GRACE),
        (Updates::Follows, false) => advice(
            format!("it did not install that one; run shoal update --version {OWN_VERSION} on it"),
            FOLLOW_GRACE,
        ),
        (_, true) => advice("run shoal update on the hub".into(), Duration::ZERO),
        (Updates::Homebrew, false) => advice(
            format!("run {} on it", shoal_core::update::HOMEBREW_UPGRADE),
            Duration::ZERO,
        ),
        (Updates::Manual, false) => advice(
            format!("run shoal update --version {OWN_VERSION} on it"),
            Duration::ZERO,
        ),
    }
}

/// Every joiner shares the key `None`, so the map stays as small as the
/// members are many.
#[derive(Default)]
pub(crate) struct RefusalAlerts(std::sync::Mutex<HashMap<Option<MemberId>, Refused>>);

struct Refused {
    since: Instant,
    alerted: Option<Instant>,
}

impl RefusalAlerts {
    fn due(
        &self,
        member: Option<MemberId>,
        grace: Duration,
        connected_until: Option<Instant>,
    ) -> bool {
        let now = Instant::now();
        let mut refused = self.0.lock().unwrap();
        let refused = refused.entry(member).or_insert(Refused {
            since: now,
            alerted: None,
        });
        let since = connected_until.map_or(refused.since, |until| until.max(refused.since));
        let due = now >= since
            && now.duration_since(since) >= grace
            && (refused.alerted).is_none_or(|alerted| now.duration_since(alerted) >= ALERT_EVERY);
        if due {
            refused.alerted = Some(now);
        }
        due
    }

    pub(super) fn taken(&self, member: &MemberId) {
        self.0.lock().unwrap().remove(&Some(member.clone()));
    }
}

fn instant_at(at: UnixTime) -> Instant {
    Instant::now() + at.duration_since(UnixTime::now())
}

pub(super) fn same_release(protocol: u32, opening: &Value) -> bool {
    protocol == protocol::VERSION && claimed_version(opening) == OWN_VERSION
}

fn claimed_version(opening: &Value) -> String {
    let claimed = opening["version"].as_str().unwrap_or_default();
    let version: String = (claimed.chars())
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
        .collect();
    match version.is_empty() {
        true => "of another release".into(),
        false => shoal_text::cut_bytes(version, 32),
    }
}

#[cfg(test)]
mod tests;

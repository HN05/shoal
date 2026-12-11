//! The hub's refusal of a member that runs another release: its alert to
//! the user, and the member's proof of its key in answer, which tells the
//! hub that the member is back.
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

/// The only Shoal version the hub takes.
const OWN_VERSION: &str = env!("CARGO_PKG_VERSION");

impl Hub {
    /// The refusal of a member that runs another version or speaks
    /// `protocol`, with the hub's version signed over its nonce, once the hub
    /// alerted the user to it. A member the hub recorded and has not revoked
    /// is challenged to prove its key in answer.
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

    /// Send `refused` on `channel`, then hear the proof of the member's key
    /// it answers with, when the hub challenged it, until it closes or
    /// [`PROOF_TIMEOUT`] passes. The refusal goes under a daemon operation,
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

    /// Hear back from the member `challenged` names, which proved its key in
    /// answer to the hub's refusal: as when its link opens, it is no longer
    /// dark nor away for a planned restart, and it runs the version it
    /// claimed. Until a link of it opens, its refusals' silence may take it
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

    /// Alert the user to the refusal of `member`, none for a joiner, which
    /// runs another version or speaks `protocol`, naming the update it needs,
    /// and return what the alert says. For a member that follows the hub,
    /// the alert waits until it has not followed for [`FOLLOW_GRACE`]. A
    /// member within the window of a planned restart counts as connected, so
    /// its refusal counts from the window's end.
    ///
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

    /// The hub's version signed over `nonce`, that of the refused member's
    /// hello.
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

    /// The member the hub recorded that the refused `opening` connects as,
    /// revoked or not; none for a joiner.
    async fn refused_member(&self, opening: &Value) -> Option<members::Recorded> {
        let id = opening["intent"]["connect"]["member"].as_str()?;
        let id = MemberId::from(id.to_owned());
        let own = self.hub_identity().await.ok()?.public.clone();
        members::find(&self.store.state(), &id, &own)
    }
}

/// The hub's refusal of a member of another release, and the challenge it
/// sets the member, if any.
pub(super) struct ReleaseRefused {
    refusal: Refusal,
    challenged: Option<Challenged>,
}

/// A refused member the hub recorded, which it challenged to prove its key.
struct Challenged {
    member: MemberId,
    key: PublicKey,
    challenge: Nonce,
    /// What the member's proof signs.
    signed: Vec<u8>,
    /// The version it claims, held short and printable.
    version: String,
}

impl Challenged {
    /// The challenge of `recorded`, which sent `opening` with its `nonce`,
    /// to sign `challenge`; none for a member the hub revoked.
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

    /// Whether `proof` proves the member's key.
    fn proves(&self, proof: &RefusalProof) -> bool {
        identity::verify(&self.key, &self.signed, &proof.signature)
    }
}

/// The refused member's proof of its key on `channel`; none once it closes,
/// sends anything else, or sends nothing within [`PROOF_TIMEOUT`].
async fn answer(channel: &mut Channel) -> Option<RefusalProof> {
    match tokio::time::timeout(PROOF_TIMEOUT, channel.receive::<RefusalProof>()).await {
        Ok(Ok(proof)) => proof,
        Ok(Err(_)) | Err(_) => None,
    }
}

/// How often the hub alerts the user to refusing the same member, or any
/// joiner, for another version.
const ALERT_EVERY: Duration = Duration::from_secs(60 * 60);

/// How long the hub refuses a member that follows its version before it
/// alerts the user: it installs that version meanwhile, and its daemon
/// restarts on it once idle.
const FOLLOW_GRACE: Duration = Duration::from_secs(30 * 60);

/// The update the hub's alert names for a member that `updates` as it
/// does, `newer` than the hub or not, and how long it waits first.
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

/// Each member the hub refuses for another version, or any joiner: since
/// when, and when it last alerted the user to it; a recorded member or
/// none, so it stays as small as the members are many.
#[derive(Default)]
pub(crate) struct RefusalAlerts(std::sync::Mutex<HashMap<Option<MemberId>, Refused>>);

struct Refused {
    since: Instant,
    alerted: Option<Instant>,
}

impl RefusalAlerts {
    /// Whether an alert about `member`, none for a joiner, is due once the
    /// hub has refused it for `grace`, which it then is not for
    /// [`ALERT_EVERY`]. Until `connected_until`, the member counts as
    /// connected, so its refusal counts from then.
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

    /// Forget the refusals of `member`, which the hub took.
    pub(super) fn taken(&self, member: &MemberId) {
        self.0.lock().unwrap().remove(&Some(member.clone()));
    }
}

/// The instant of this process's clock at `at`, the present for a time
/// past.
fn instant_at(at: UnixTime) -> Instant {
    Instant::now() + at.duration_since(UnixTime::now())
}

/// Whether the member that sent `opening` in a request of `protocol` runs
/// the hub's own release.
pub(super) fn same_release(protocol: u32, opening: &Value) -> bool {
    protocol == protocol::VERSION && claimed_version(opening) == OWN_VERSION
}

/// The Shoal version `opening` claims, held to a short run of the
/// characters a version takes.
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

//! The hub's refusal of a member that runs another release, and its alert
//! to the user about it.
use std::{collections::HashMap, time::Duration};

use serde_json::Value;
use shoal_daemon_base::notifications::About;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        Nonce,
        link::{HubVersion, Refusal, RefusalReason, Updates},
    },
    protocol,
};
use tokio::time::Instant;

use super::refusal;
use crate::{
    Hub, daemon::Daemon, members, packages::dark::restarts::window_ends as restart_window_ends,
    time::UnixTime,
};

/// The only Shoal version the hub takes.
const OWN_VERSION: &str = env!("CARGO_PKG_VERSION");

impl Hub {
    /// The refusal of a member that runs another version or speaks `protocol`,
    /// with the hub's version signed over its nonce. First it records an alert
    /// that names the member, its version and the update it needs. For a member
    /// that follows the hub, the alert waits until it has not followed for
    /// [`FOLLOW_GRACE`]. A member within the window of a planned restart counts
    /// as connected, so its refusal counts from the window's end.
    ///
    /// What a peer sends here is not yet authenticated. So the alert names only
    /// a member the hub recorded, keeps the claimed version short and
    /// printable, and comes at most once an hour for each member, or for all
    /// joiners together.
    pub(super) async fn refuse_version(
        &self,
        daemon: &dyn Daemon,
        opening: &Value,
        protocol: u32,
    ) -> Refusal {
        let theirs = claimed_version(opening);
        let (alerted, name) = self.refused_member(opening).await;
        let newer = shoal_core::update::is_newer(&theirs, OWN_VERSION)
            .unwrap_or(protocol > protocol::VERSION);
        let updates = serde_json::from_value(opening["updates"].clone()).unwrap_or(Updates::Manual);
        let Advice { update, grace } = advice(updates, newer);
        let message = format!(
            "The hub refused {name}, which runs Shoal {theirs} (protocol {protocol}); this hub runs Shoal {OWN_VERSION} (protocol {}) and takes only that one: {update}",
            protocol::VERSION
        );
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
        Refusal {
            version: self.signed_version(opening).await,
            ..refusal(RefusalReason::Version, message)
        }
    }

    /// The hub's version signed over the nonce of the hello `opening`, none
    /// when it carries none the hub reads.
    async fn signed_version(&self, opening: &Value) -> Option<HubVersion> {
        let nonce: Nonce = serde_json::from_value(opening["nonce"].clone()).ok()?;
        let identity = self.hub_identity().await.ok()?;
        let schema = self.store.state_version();
        Some(HubVersion {
            version: OWN_VERSION.to_owned(),
            schema,
            key: identity.public.clone(),
            signature: identity.sign(&HubVersion::signed(OWN_VERSION, schema, &nonce)),
        })
    }

    /// Who an alert about the refused `opening` is for, and how it names
    /// them: a member the hub recorded, or any machine or device joining.
    async fn refused_member(&self, opening: &Value) -> (Option<MemberId>, String) {
        let joining = (None, "a machine or device joining".to_owned());
        let Some(id) = opening["intent"]["connect"]["member"].as_str() else {
            return joining;
        };
        let id = MemberId::from(id.to_owned());
        let Ok(own) = (self.hub_identity().await).map(|identity| identity.public.clone()) else {
            return joining;
        };
        match members::find(&self.store.state(), &id, &own) {
            Some(recorded) => {
                let name = format!("{} {}", recorded.member.kind, recorded.member.name);
                (Some(id), name)
            }
            _ => joining,
        }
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

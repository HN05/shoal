//! Joining the hub and leaving it.
use anyhow::{Result, bail};
use shoal_daemon_base::claims::{Claim, ClaimKind};
use shoal_protocol::{
    hub::{
        Left, MemberKind, Membership, Route,
        link::{Call, HubVersion, Intent, Joining},
    },
    protocol::JoinVia,
};

use super::{
    follow,
    open::{Expected, LinkRefused, Opened, Plan, Welcomed},
};
use crate::{
    Hub,
    daemon::Daemon,
    identity::{Identity, KeyPair},
    membership::{self, Joined},
    refusal::{Reason, Refusal},
    time::UnixTime,
};

/// The one subject of a membership claim.
const MEMBERSHIP: &str = "membership";

impl Hub {
    /// Join the hub `via` reaches, as a machine named `name`, or after its
    /// host.
    pub async fn join_hub(
        &self,
        daemon: &dyn Daemon,
        via: JoinVia,
        name: Option<String>,
    ) -> Result<Membership> {
        let _change = self.claim(ClaimKind::Membership, MEMBERSHIP).await?;
        // Read under the claim, which an automatic update holds while it
        // replaces the binary: a join that waited for it ends here.
        let updated = shoal_core::installed::started().installed().is_some();
        self.ensure_joinable(daemon, updated).await?;
        let key = KeyPair::generate()?;
        let identity = Identity::new(&key)?;
        let (route, expected, code) = match via {
            JoinVia::Code(code) => (
                Route::Url(code.url),
                Expected::Fingerprint(code.key),
                Some(code.code),
            ),
            JoinVia::Command(command) => (Route::Command(command), Expected::Any, None),
        };
        let intent = Intent::Join(Joining {
            kind: MemberKind::Machine,
            name: name.unwrap_or_else(crate::process::machine::hostname),
            key: identity.public.clone(),
        });
        let plan = Plan {
            route: route.clone(),
            intent,
            key: identity,
            code,
            expected,
            updates: self.updates(daemon),
        };
        let refused = match self.open_link(plan).await?.1 {
            Opened::Welcomed(welcomed) => Ok(welcomed),
            Opened::Refused(refused) => Err(*refused),
        };
        let welcomed = match refused {
            Ok(welcomed) => welcomed,
            Err(LinkRefused {
                hub_version:
                    Some(HubVersion {
                        version, schema, ..
                    }),
                ..
            }) if !follow::reads_state(schema, self.store.state_version()) => bail!(
                "the hub runs Shoal {version}, older than this machine's {}, which cannot read the state this machine keeps; update the hub, then join again",
                env!("CARGO_PKG_VERSION")
            ),
            Err(LinkRefused {
                hub_version: Some(HubVersion { version, .. }),
                ..
            }) => bail!(
                "the hub runs Shoal {version} and takes only that one; {}",
                follow::join_advice(&version)
            ),
            Err(LinkRefused { refusal, .. }) => {
                bail!("the hub refused this machine: {}", refusal.message)
            }
        };
        let membership = self.save_membership(welcomed, key, route).await?;
        self.member.wake.notify_one();
        Ok(membership)
    }

    /// Refuse a join of a daemon an update `updated` the binary of, or that
    /// [`joinable`] refuses as it stands.
    async fn ensure_joinable(&self, daemon: &dyn Daemon, updated: bool) -> Result<()> {
        let joined = self.store.read(|db| membership::load(db)).await?;
        joinable(updated, self.is_hub(daemon), joined.as_ref())?;
        Ok(())
    }

    /// Keep this machine's membership of the hub that `welcomed` it, which
    /// it proves with `key` and joined `through`.
    async fn save_membership(
        &self,
        welcomed: Welcomed,
        key: KeyPair,
        through: Route,
    ) -> Result<Membership> {
        let Welcomed {
            member,
            number,
            name,
            hub_key,
        } = welcomed;
        let joined = Joined {
            membership: Membership {
                member,
                number,
                name,
                through,
                joined_at: UnixTime::now(),
            },
            key,
            hub_key,
            revoked: false,
        };
        let membership = joined.membership.clone();
        self.store
            .write(move |tx| membership::save(tx, &joined))
            .await?;
        // Another hub's machines may take the names the last one's had.
        self.config.values().forget_all();
        Ok(membership)
    }

    /// Keep this machine from joining or leaving a hub until the returned
    /// claim drops, waiting for a join or leave under way to end first.
    pub async fn hold_membership(&self) -> Result<Claim> {
        self.claim(ClaimKind::Membership, MEMBERSHIP).await
    }

    /// Leave the hub: revoke this machine's credential there, when the hub
    /// is reachable, and forget the membership and the values other
    /// machines printed for it.
    pub async fn leave_hub(&self) -> Result<Left> {
        let _change = self.claim(ClaimKind::Membership, MEMBERSHIP).await?;
        let Some(joined) = self.store.read(|db| membership::load(db)).await? else {
            return Err(Refusal::new(Reason::NotFound, "this machine joined no hub").into());
        };
        let member = &joined.membership.member;
        let revoked = joined.revoked || self.through_hub_as(member, Call::Leave).await.is_ok();
        self.forget_hub_unless_joined(membership::forget).await?;
        self.config.values().forget_all();
        self.member.wake.notify_one();
        Ok(Left {
            membership: joined.membership,
            revoked,
        })
    }
}

/// Why a machine may not join a hub: an update `updated` its daemon's
/// binary, whose restart would bring it to another release than the hub
/// took it at; it `is_hub`; or it `joined` one already, which did not
/// revoke it.
fn joinable(updated: bool, is_hub: bool, joined: Option<&Joined>) -> Result<(), Refusal> {
    if updated {
        return Err(Refusal::new(
            Reason::NotReady,
            "an update replaced Shoal since this daemon started, and the hub would take this machine at the release the daemon restarts from; run shoal hub join again once the daemon runs the update",
        ));
    }
    if is_hub {
        return Err(Refusal::new(
            Reason::NotReady,
            "this machine is the hub, which joins no other",
        ));
    }
    if let Some(joined) = joined
        && !joined.revoked
    {
        return Err(Refusal::new(
            Reason::NameTaken,
            format!(
                "this machine joined the hub already, as {} ({}); run shoal hub leave first",
                joined.membership.name, joined.membership.member
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

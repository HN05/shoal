//! The hub role, its members and the keys they pair with. See
//! `docs/design/hub.md`.
use std::{fmt, net::SocketAddr, str::FromStr};

use anyhow::{Context as _, Result, bail, ensure};
use base64::Engine as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::Digest as _;
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_states::{states, text_key};

use crate::time::UnixTime;

pub mod alerts;
pub mod app_servers;
pub mod availability;
pub mod dark;
pub mod directory;
pub mod link;
pub mod numbering;
pub mod packages;
pub mod pairing;
pub mod placement;
pub mod polls;
pub mod pool;
pub mod repository_listing;
pub mod reruns;
pub mod routing;
pub mod shared_config;
pub mod shared_repositories;
pub mod sharing;
pub mod upstream_limits;

states! {
    /// What a credential belongs to, which the joiner states and the hub
    /// records on it.
    MemberKind {
        /// A daemon, which reports its own spaces and carries its callers'
        /// requests.
        Machine => "machine",
        /// An app, such as Quay, which acts as the user.
        Device => "device",
    }
}

/// The machine a `--machine` names: this one, which the flag without a
/// value names, or a joined machine by the number, name or ID `shoal network ls`
/// shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MachineSelector {
    This,
    Named(String),
}

impl MachineSelector {
    /// The name a request carries where it names this machine by naming
    /// none.
    pub fn named(self) -> Option<String> {
        match self {
            Self::This => None,
            Self::Named(named) => Some(named),
        }
    }
}

/// An empty value names this machine, as `--machine` without one does.
impl FromStr for MachineSelector {
    type Err = std::convert::Infallible;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(match text {
            "" => Self::This,
            named => Self::Named(named.to_owned()),
        })
    }
}

/// The address the hub advertises, `[machine.hub] url`: the `http` or
/// `https` URL its members reach its listener at, through whatever proxy or
/// tunnel is in front of it, without a query or fragment.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HubUrl(String);

impl HubUrl {
    /// The URL a member reaches a listener on `address` at directly.
    pub fn of_listener(address: SocketAddr) -> Self {
        Self(format!("http://{address}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The WebSocket URL a member opens its link at.
    pub fn link(&self) -> String {
        let (scheme, rest) = self.parts();
        let scheme = if scheme == "https" { "wss" } else { "ws" };
        format!("{scheme}://{rest}{}", link::PATH)
    }

    /// Whether traffic to it crosses the network unencrypted: `http` to a
    /// host other than this machine's loopback.
    pub fn unencrypted_remote(&self) -> bool {
        let (scheme, rest) = self.parts();
        scheme == "http" && !is_loopback(host(rest))
    }

    /// The scheme and what follows `://`.
    fn parts(&self) -> (&str, &str) {
        self.0
            .split_once("://")
            .expect("a parsed hub URL has a scheme")
    }
}

/// The host of `authority_and_path`, without its port or IPv6 brackets.
fn host(authority_and_path: &str) -> &str {
    let authority = authority_and_path
        .split('/')
        .next()
        .unwrap_or(authority_and_path);
    if let Some(bracketed) = authority.strip_prefix('[') {
        return bracketed.split(']').next().unwrap_or(bracketed);
    }
    authority
        .rsplit_once(':')
        .map_or(authority, |(host, _)| host)
}

/// Whether `host` names this machine's loopback interface.
fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

impl FromStr for HubUrl {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let Some((scheme, rest)) = text.split_once("://") else {
            bail!("a hub URL starts with http:// or https://, not {text}");
        };
        ensure!(
            scheme == "http" || scheme == "https",
            "a hub URL starts with http:// or https://, not {scheme}://"
        );
        ensure!(!host(rest).is_empty(), "the hub URL {text} names no host");
        ensure!(
            !rest.contains(['?', '#']) && !rest.contains(char::is_whitespace),
            "the hub URL {text} has a query, fragment or space"
        );
        Ok(Self(format!("{scheme}://{}", rest.trim_end_matches('/'))))
    }
}

impl fmt::Display for HubUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

text_key!(HubUrl);

/// Defines `$name`, `$len` bytes written as unpadded base64url text.
macro_rules! encoded {
    ($(#[$meta:meta])* $name:ident, $len:literal) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, Hash)]
        pub struct $name([u8; $len]);

        impl $name {
            pub fn as_bytes(&self) -> &[u8] {
                &self.0
            }
        }

        impl TryFrom<&[u8]> for $name {
            type Error = anyhow::Error;

            fn try_from(bytes: &[u8]) -> Result<Self> {
                let bytes = bytes.try_into().with_context(|| {
                    format!(
                        "{} takes {} bytes, not {}",
                        stringify!($name),
                        $len,
                        bytes.len()
                    )
                })?;
                Ok(Self(bytes))
            }
        }

        impl FromStr for $name {
            type Err = anyhow::Error;

            fn from_str(text: &str) -> Result<Self> {
                let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(text)
                    .with_context(|| format!("{} is not base64url", stringify!($name)))?;
                Self::try_from(bytes.as_slice())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.0))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        text_key!($name);
    };
}

encoded!(
    /// An Ed25519 public key, which proves a member or the hub.
    PublicKey,
    32
);
encoded!(
    /// An Ed25519 signature.
    Signature,
    64
);
encoded!(
    /// Random bytes one side of a link sends for the other to sign.
    Nonce,
    32
);
encoded!(
    /// An ephemeral X25519 public key, which one side of a link sends for
    /// the key exchange that seals it.
    ExchangeKey,
    32
);
encoded!(
    /// An HMAC-SHA256 tag, which proves a joiner holds a pairing code.
    Mac,
    32
);
encoded!(
    /// The SHA-256 digest of a public key, which a pairing code carries for
    /// the joiner to check the hub's key against.
    Fingerprint,
    32
);

impl PublicKey {
    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint(sha2::Sha256::digest(self.0).into())
    }
}

/// The joined machine an answer comes from, as the hub names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Machine {
    pub id: MemberId,
    pub name: String,
}

impl From<&Member> for Machine {
    fn from(member: &Member) -> Self {
        Self {
            id: member.id.clone(),
            name: member.name.clone(),
        }
    }
}

/// A machine or device paired with the hub, the hub's own machine included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    pub id: MemberId,
    /// The number the hub gave it; 0 where only its ID is known.
    pub number: MemberNumber,
    pub kind: MemberKind,
    pub name: String,
    /// The Shoal version it last connected with; the hub's own for the hub.
    pub version: Option<String>,
    pub joined_at: UnixTime,
    /// When its link last carried a frame; none for one that never
    /// connected, and for the hub, which is always there.
    pub last_seen: Option<UnixTime>,
    /// Whether its link is open now, as the hub's own machine always is.
    pub connected: bool,
    /// When the window of the planned restart it is away for ends, which
    /// alerts and escalations count it connected until; none while it
    /// is away for no planned restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restarting_until: Option<UnixTime>,
    /// Whether it is the hub's own machine.
    pub hub: bool,
    /// A machine's availability and why; none for a device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub availability: Option<availability::Classified>,
    /// What a connected machine last reported of its repositories, the
    /// agents it can launch and its queue's room, which the hub places new
    /// spaces by; none before it reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<crate::placement::snapshot::Capacity>,
    /// A connected machine's speed at each repository's work, by origin,
    /// against the other connected machines that ran it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub speeds: std::collections::BTreeMap<String, crate::placement::speeds::Speed>,
    /// The repositories a connected machine alone serves among the
    /// connected `always_on` machines, by what each last reported, which
    /// placement spares it for; none before it reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclusive: Option<crate::placement::snapshot::Exclusive>,
    /// Why a connected machine last said it could not give the hub its
    /// capacity; none once a report with it got through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreported: Option<placement::Unreported>,
}

impl Member {
    /// The machine `id` that a listing names but the hub's members leave
    /// out, as one never seen, named by its ID.
    pub fn unlisted(id: MemberId) -> Self {
        Self {
            name: id.to_string(),
            id,
            number: MemberNumber::default(),
            kind: MemberKind::Machine,
            version: None,
            joined_at: UnixTime::from_seconds(0),
            last_seen: None,
            connected: false,
            restarting_until: None,
            hub: false,
            availability: None,
            capacity: None,
            speeds: Default::default(),
            exclusive: None,
            unreported: None,
        }
    }

    /// How lists name it: by its number, then its name; by its name alone
    /// where its number is unknown.
    pub fn label(&self) -> String {
        match self.number.get() {
            0 => self.name.clone(),
            _ => format!(
                "{} {}",
                shoal_selectors::Selector::from(self.number),
                self.name
            ),
        }
    }

    /// Whether it is a connected machine whose capacity the hub lacks, so
    /// that placement skips it.
    pub fn undescribed(&self) -> bool {
        self.kind == MemberKind::Machine && self.connected && self.capacity.is_none()
    }

    /// Since when alerts and escalations count it away at `now`: since the
    /// hub last saw it, or since the window of its planned restart ended;
    /// none while its link is open or that window lasts.
    pub fn away_since(&self, now: UnixTime) -> Option<UnixTime> {
        let seen = self.last_seen.unwrap_or(self.joined_at);
        match self.restarting_until {
            _ if self.connected => None,
            Some(until) if now < until => None,
            until => Some(until.map_or(seen, |until| until.max(seen))),
        }
    }

    /// That it is offline, with when the hub last saw it, as of `now`.
    pub fn offline(&self, now: UnixTime) -> String {
        let seen = match self.last_seen {
            Some(seen) => format!("last seen {}", seen.local_ago(now)),
            None => "never connected".into(),
        };
        format!("machine {} is offline ({seen})", self.name)
    }
}

/// The hub's listener: where it listens, which Shoal never encrypts, and the
/// URL it advertises.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Listener {
    /// The address it is bound to; none while it cannot bind.
    pub address: Option<SocketAddr>,
    pub url: HubUrl,
    /// Why it is not listening.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What `shoal network ls` shows: the hub's listener, its members, and the
/// members it revoked whose numbers it still holds back.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Overview {
    pub listener: Listener,
    pub members: Vec<Member>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked: Vec<RevokedMember>,
}

/// A member the hub revoked, or that left, which keeps its number until
/// the number's quiet period ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RevokedMember {
    #[serde(flatten)]
    pub member: Member,
    pub revoked_at: UnixTime,
}

/// How a member reaches the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// A WebSocket to the hub's URL.
    Url(HubUrl),
    /// The standard input and output of a command, `[machine.hub] connect`,
    /// that relays them to the hub's daemon.
    Command(Vec<String>),
}

impl fmt::Display for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Url(url) => url.fmt(f),
            Self::Command(command) => f.write_str(&command.join(" ")),
        }
    }
}

/// This machine's membership of a hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Membership {
    /// The ID the hub gave this machine.
    pub member: MemberId,
    /// The number the hub gave this machine; 0 until a welcome says.
    pub number: MemberNumber,
    pub name: String,
    /// The URL this machine paired at, or the command it joined through.
    pub through: Route,
    pub joined_at: UnixTime,
}

/// The hub role this daemon takes, which `shoal status` shows.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum HubRole {
    /// It is the hub.
    Hub {
        listener: Listener,
        availability: availability::Classified,
    },
    /// It joined a hub, which it reaches by `route`: `[machine.hub]
    /// connect` when set, else what it joined through.
    Member {
        membership: Membership,
        route: Route,
        connected: bool,
        /// Why its link is down, or why it no longer tries to open one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
        /// The availability the hub last told this machine it has, none
        /// before it did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        availability: Option<availability::Classified>,
    },
}

/// A member whose credential the hub revoked, with the settings whose
/// values it fetched from other machines' commands, which it may still
/// hold, so they need rotating.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Revoked {
    pub member: Member,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fetched: Vec<Fetched>,
}

/// A setting whose value a machine fetched from another machine's command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fetched {
    pub setting: String,
    /// The name of the machine that ran the command.
    pub machine: String,
    /// When the machine last fetched it.
    pub last_at: UnixTime,
}

/// A member the hub renamed, with the settings other machines fetched from
/// its commands, whose `on` may name it by the name it had.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Renamed {
    /// The name it had.
    pub previous: String,
    pub member: Member,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fetched_from: Vec<FetchedFrom>,
}

/// A setting whose value a machine fetched from the renamed machine's
/// command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FetchedFrom {
    pub setting: String,
    /// The name of the machine that fetched it.
    pub requester: String,
    /// When that machine last fetched it.
    pub last_at: UnixTime,
}

/// What `shoal network leave` did.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Left {
    pub membership: Membership,
    /// Whether the hub revoked the credential; one that could not be
    /// reached still lists the machine until `shoal network revoke` there.
    pub revoked: bool,
}

/// Where `shoal update` installs a release, as the daemon answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Updating {
    /// The hub this machine joined installed it.
    Hub(HubUpdate),
    /// This machine installs `version`, or the latest: it is the hub, in no
    /// hub, or refused by its hub, which runs `hub_release`, for running
    /// another release.
    Here {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hub_release: Option<String>,
    },
}

/// What `shoal update` from a machine joined to the hub did there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HubUpdate {
    /// The version the hub ran.
    pub previous: String,
    /// The release it installed, none when it already ran the one asked
    /// for; its machines follow it once its daemon runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<String>,
    /// Whether its daemon restarts on the release once idle, as a managed
    /// one does; a foreground one needs a restart.
    pub restarts: bool,
}

#[cfg(test)]
mod tests;

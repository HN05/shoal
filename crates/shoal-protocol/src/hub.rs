use std::{fmt, net::SocketAddr, str::FromStr};

use anyhow::{Context as _, Result, bail, ensure};
use base64::Engine as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::Digest as _;
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_states::text_key;

use crate::time::UnixTime;

pub mod alerts;
pub mod app_servers;
pub mod availability;
pub mod dark;
pub mod directory;
pub mod link;
pub mod notices;
pub mod numbering;
pub mod packages;
pub mod pairing;
pub mod placement;
pub mod polls;
pub mod pool;
pub mod repository_listing;
pub mod reruns;
pub mod rollouts;
pub mod routing;
pub mod shared_config;
pub mod shared_repositories;
pub mod sharing;
pub mod upstream_limits;
pub mod worktrees;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MachineSelector {
    This,
    Named(String),
}

impl MachineSelector {
    pub fn named(self) -> Option<String> {
        match self {
            Self::This => None,
            Self::Named(named) => Some(named),
        }
    }
}

impl FromStr for MachineSelector {
    type Err = std::convert::Infallible;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let this = shoal_selectors::Current::Machine.to_string();
        Ok(match text {
            "" => Self::This,
            text if text == this => Self::This,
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
    pub fn of_listener(address: SocketAddr) -> Self {
        Self(format!("http://{address}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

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

    fn parts(&self) -> (&str, &str) {
        self.0
            .split_once("://")
            .expect("a parsed hub URL has a scheme")
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    Here,
    Other(MemberId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SelectedMachine {
    pub name: String,
    pub location: Location,
    pub online: bool,
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    pub id: MemberId,
    /// The number the hub gave it; 0 where only its ID is known.
    pub number: MemberNumber,
    pub name: String,
    pub version: Option<String>,
    pub joined_at: UnixTime,
    pub last_seen: Option<UnixTime>,
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restarting_until: Option<UnixTime>,
    pub hub: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub availability: Option<availability::Classified>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<crate::placement::snapshot::Capacity>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub speeds:
        std::collections::BTreeMap<crate::repository::OriginKey, crate::placement::speeds::Speed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclusive: Option<crate::placement::snapshot::Exclusive>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreported: Option<placement::Unreported>,
}

/// The ID a machine that joined no network goes by.
const ALONE: &str = "alone";

impl Member {
    /// This machine, which joined no network, under `name`. No network
    /// numbers it, and it reports its capacity to none, so a reader measures
    /// what it shows.
    pub fn alone(name: String) -> Self {
        Self {
            name,
            version: Some(env!("CARGO_PKG_VERSION").into()),
            connected: true,
            ..Self::unlisted(Self::alone_id())
        }
    }

    pub fn alone_id() -> MemberId {
        MemberId::from(ALONE.to_owned())
    }

    pub fn is_alone(&self) -> bool {
        self.id.as_str() == ALONE
    }

    /// `m.` for this machine alone, which has no number.
    pub fn selector(&self) -> shoal_selectors::Selector {
        match self.is_alone() {
            true => shoal_selectors::Selector::ThisMachine,
            false => shoal_selectors::Selector::Machine(self.number),
        }
    }

    pub fn unlisted(id: MemberId) -> Self {
        Self {
            name: id.to_string(),
            id,
            number: MemberNumber::default(),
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

    pub fn undescribed(&self) -> bool {
        self.connected && self.capacity.is_none()
    }

    pub fn away_since(&self, now: UnixTime) -> Option<UnixTime> {
        let seen = self.last_seen.unwrap_or(self.joined_at);
        match self.restarting_until {
            _ if self.connected => None,
            Some(until) if now < until => None,
            until => Some(until.map_or(seen, |until| until.max(seen))),
        }
    }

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
    pub address: Option<SocketAddr>,
    pub url: HubUrl,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Overview {
    pub listener: Listener,
    pub members: Vec<Member>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked: Vec<RevokedMember>,
    /// The rollout the hub records, with each machine's stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollout: Option<rollouts::Rollout>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RevokedMember {
    #[serde(flatten)]
    pub member: Member,
    pub revoked_at: UnixTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Route {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Membership {
    pub member: MemberId,
    /// The number the hub gave this machine; 0 until a welcome says.
    pub number: MemberNumber,
    pub name: String,
    pub through: Route,
    pub joined_at: UnixTime,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum HubRole {
    Hub {
        listener: Listener,
        availability: availability::Classified,
    },
    Member {
        membership: Membership,
        route: Route,
        connected: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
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

/// What `shoal network revoke` revoked: a machine's credential, or
/// devices.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NetworkRevoked {
    /// Boxed, as it keeps the enum small.
    Machine(Box<Revoked>),
    Devices(crate::devices::RevokedDevices),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fetched {
    pub setting: String,
    pub machine: String,
    pub last_at: UnixTime,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Renamed {
    pub previous: String,
    pub member: Member,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fetched_from: Vec<FetchedFrom>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FetchedFrom {
    pub setting: String,
    pub requester: String,
    pub last_at: UnixTime,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Left {
    pub membership: Membership,
    /// Whether the hub revoked the credential; one that could not be
    /// reached still lists the machine until `shoal network revoke` there.
    pub revoked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Updating {
    Hub(HubUpdate),
    /// This machine installs `version`, or the latest: it is in no hub, or
    /// refused by its hub, which runs `hub_release`, for running another
    /// release.
    Here {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hub_release: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HubUpdate {
    pub running: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollout: Option<rollouts::Rollout>,
    /// Whether the hub's daemon restarts on the release once it switches,
    /// as a managed one does; a foreground one needs a restart.
    pub restarts: bool,
}

#[cfg(test)]
mod tests;

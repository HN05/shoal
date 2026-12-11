//! The clients and devices that reach Shoal through a gateway, as
//! `docs/design/devices.md` describes them, and the tokens they hold.
use std::{fmt, str::FromStr, time::Duration};

use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::device_ids::DeviceId;
use shoal_states::states;

use crate::time::UnixTime;

/// What a device signs in through: a web origin, such as
/// `https://quay.example.com`, or a native app's ID, such as
/// `com.example.quay`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ClientId {
    Origin(String),
    App(String),
}

/// The most characters a client's origin or app ID takes.
const MAX_CLIENT_CHARS: usize = 255;

impl ClientId {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Origin(text) | Self::App(text) => text,
        }
    }
}

impl FromStr for ClientId {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        ensure!(
            !text.is_empty() && text.chars().count() <= MAX_CLIENT_CHARS,
            "a client is a web origin or an app ID of 1 to {MAX_CLIENT_CHARS} characters"
        );
        match text.split_once("://") {
            Some((scheme, rest)) => origin(scheme, rest).map(Self::Origin),
            None => app_id(text).map(Self::App),
        }
    }
}

/// The origin of `scheme` and `rest`, its host and port, in the lowercase
/// a browser sends.
fn origin(scheme: &str, rest: &str) -> Result<String> {
    let scheme = scheme.to_ascii_lowercase();
    ensure!(
        scheme == "https" || scheme == "http",
        "a client's origin starts with https:// or http://, not {scheme}://"
    );
    let authority = rest.to_ascii_lowercase();
    ensure!(
        !authority.is_empty()
            && (authority.chars()).all(|c| c.is_ascii_alphanumeric() || "-.:[]".contains(c)),
        "a client's origin is a scheme, a host and a port, without a path: {scheme}://{rest}"
    );
    Ok(format!("{scheme}://{authority}"))
}

/// `text` as a native app's ID: dot-separated parts of letters, digits,
/// hyphens and underscores, at least two of them.
fn app_id(text: &str) -> Result<String> {
    let parts: Vec<&str> = text.split('.').collect();
    let part = |part: &&str| {
        !part.is_empty()
            && (part.chars()).all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    if parts.len() < 2 || !parts.iter().all(part) {
        bail!(
            "a client is a web origin, such as https://quay.example.com, or an app ID, such as com.example.quay, not {text}"
        );
    }
    Ok(text.to_owned())
}

impl fmt::Display for ClientId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for ClientId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ClientId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for ClientId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ClientId".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        String::json_schema(generator)
    }
}

/// The name an app gives its device at sign-in, such as "Quay on iPhone":
/// one line of at most [`MAX_DEVICE_NAME_CHARS`] characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct DeviceName(String);

pub const MAX_DEVICE_NAME_CHARS: usize = 80;

impl DeviceName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for DeviceName {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let name = text.trim();
        ensure!(!name.is_empty(), "a device's name cannot be empty");
        ensure!(
            !name.chars().any(char::is_control),
            "a device's name is one line without control characters"
        );
        ensure!(
            name.chars().count() <= MAX_DEVICE_NAME_CHARS,
            "a device's name is at most {MAX_DEVICE_NAME_CHARS} characters"
        );
        Ok(Self(name.to_owned()))
    }
}

impl<'de> Deserialize<'de> for DeviceName {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl fmt::Display for DeviceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

states! {
    /// What a device may do. Every device acts as the user for now; a
    /// narrower grant would be checked by the same code.
    DeviceGrant {
        User => "user",
    }
}

/// A recorded client: who approved it and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Client {
    pub id: ClientId,
    /// The provider's username that approved it at a sign-in.
    pub approved_by: String,
    pub approved_at: UnixTime,
}

/// A device: an app install signed in through a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Device {
    pub id: DeviceId,
    pub client: ClientId,
    /// The provider's username it signed in as.
    pub account: String,
    pub grant: DeviceGrant,
    pub name: DeviceName,
    pub signed_in_at: UnixTime,
    /// When it last signed in or renewed its tokens.
    pub last_used: UnixTime,
}

/// The device a request acts for, as its token or the machine that
/// forwards the request vouches.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct VouchedDevice {
    pub id: DeviceId,
    pub grant: DeviceGrant,
}

/// The device an access token stands for, and when the token expires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CheckedAccess {
    pub device: VouchedDevice,
    pub expires_at: UnixTime,
}

/// A client with its devices, as `shoal network ls --devices` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClientDevices {
    pub client: Client,
    pub devices: Vec<Device>,
}

/// Defines `$name` as a secret held as text, whose `Debug` redacts it and
/// whose text only `expose` gives, where it is sent.
macro_rules! secret {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn expose(&self) -> &str {
                &self.0
            }
        }

        impl From<String> for $name {
            fn from(text: String) -> Self {
                Self(text)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(<redacted>)"))
            }
        }
    };
}

pub(crate) use secret;

secret!(
    /// What a device presents, through the gateway, with each request. It
    /// lasts [`ACCESS_LIFETIME`].
    AccessToken
);

secret!(
    /// What a device presents to renew its tokens. Each renewal replaces
    /// it, and one used twice revokes its device.
    RenewalToken
);

secret!(
    /// What the daemon gives the gateway it starts, which the gateway
    /// presents with every request it relays or makes.
    GatewayCredential
);

/// How long an access token lasts, fixed in code.
pub const ACCESS_LIFETIME: Duration = Duration::from_secs(15 * 60);

/// How long a device that does not renew its tokens stays, fixed in code.
pub const DEVICE_LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The tokens a sign-in or a renewal gives a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceTokens {
    pub device: DeviceId,
    pub access: AccessToken,
    pub access_expires_at: UnixTime,
    pub renewal: RenewalToken,
}

/// What a request the gateway relays or makes carries: the credential the
/// daemon gave it, and for a device's request what the device presents.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GatewayPass {
    pub credential: GatewayCredential,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DevicePass>,
}

/// What the gateway presents for a device's request: the device's access
/// token, and the key the gateway gave the connection, which renews it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DevicePass {
    pub access: AccessToken,
    pub connection: ConnectionKey,
}

/// The gateway's name for one connection it relays, unique among the
/// daemon's open connections.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ConnectionKey(#[schemars(with = "String")] uuid::Uuid);

impl ConnectionKey {
    pub fn generate() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

impl fmt::Display for ConnectionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The devices a revocation names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Revocation {
    Device(DeviceId),
    /// The client, whose devices go with it, and whose next sign-in asks
    /// for approval again.
    Client(ClientId),
    /// Every device.
    AllDevices,
}

/// What a revocation took: the client it named, if any, and the devices
/// that went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RevokedDevices {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<Client>,
    pub devices: Vec<Device>,
}

/// A machine's request of the clients and devices the hub keeps, which
/// the machine checked its caller for.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Keeping {
    Client(ClientId),
    Approve {
        client: ClientId,
        account: String,
    },
    SignIn {
        client: ClientId,
        account: String,
        name: DeviceName,
    },
    Renew(RenewalToken),
    /// The device an access token stands for.
    Vouch(AccessToken),
    List,
    Revoke(Revocation),
}

/// The hub's answer to a [`Keeping`].
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    Client(Option<Client>),
    Approved(Client),
    Tokens(DeviceTokens),
    Vouched(CheckedAccess),
    Listed(Vec<ClientDevices>),
    Revoked(RevokedDevices),
    /// Its refusal, which the machine passes on with its reason.
    Refused {
        reason: crate::refusal::Reason,
        message: String,
    },
}

#[cfg(test)]
mod tests;

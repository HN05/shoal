//! The network of machines that share a hub, and the clients and devices
//! that reach Shoal through a gateway.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, devices, hub};
use shoal_protocol::{
    devices::{ClientDevices, Revocation, RevokedDevices},
    hub::{Left, Membership, NetworkRevoked, Overview, Renamed, pairing::Pairing},
    protocol::{ErrorCode, JoinVia},
};

use crate::{
    declaration::{Declaration, Effect, Method},
    session::Context,
};

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
/// Only the user's own terminal changes the network's machines; any other
/// caller is refused with `not_ready`.
const MEMBERSHIP_ERRORS: &[ErrorCode] = &[
    ErrorCode::NotFound,
    ErrorCode::NotReady,
    ErrorCode::ScopeDenied,
];

/// The hub's listener and the machines of its network.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Members {}

impl Declaration for Members {
    const NAME: &'static str = "shoal/network/members";
    const CLIENT: Option<&'static str> = Some("shoal_client::hub::members");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Overview;
}

impl Method for Members {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Overview> {
        hub::members(&context.daemon).await
    }
}

/// A code another machine joins this one's network with.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pair {}

impl Declaration for Pair {
    const NAME: &'static str = "shoal/network/pair";
    const CLIENT: Option<&'static str> = Some("shoal_client::hub::pair");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = MEMBERSHIP_ERRORS;
    type Result = Pairing;
}

impl Method for Pair {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Pairing> {
        hub::pair(&context.daemon).await
    }
}

/// Join the network of the hub `via` reaches, by the code its pairing
/// gave or a command whose standard input and output reach its daemon, as
/// the machine `name`, else after the host.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Join {
    pub via: JoinVia,
    #[serde(default)]
    pub name: Option<String>,
}

impl Declaration for Join {
    const NAME: &'static str = "shoal/network/join";
    const CLIENT: Option<&'static str> = Some("shoal_client::hub::join");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("via");
    const ERRORS: &'static [ErrorCode] = MEMBERSHIP_ERRORS;
    type Result = Membership;
}

impl Method for Join {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Membership> {
        hub::join(&context.daemon, self.via, self.name).await
    }
}

/// Leave the network this machine joined.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Leave {}

impl Declaration for Leave {
    const NAME: &'static str = "shoal/network/leave";
    const CLIENT: Option<&'static str> = Some("shoal_client::hub::leave");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = MEMBERSHIP_ERRORS;
    type Result = Left;
}

impl Method for Leave {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Left> {
        hub::leave(&context.daemon).await
    }
}

/// Rename the machine `member`, by its name or ID, to `name`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rename {
    pub member: String,
    pub name: String,
}

impl Declaration for Rename {
    const NAME: &'static str = "shoal/network/rename";
    const CLIENT: Option<&'static str> = Some("shoal_client::hub::rename");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("member");
    const ERRORS: &'static [ErrorCode] = MEMBERSHIP_ERRORS;
    type Result = Renamed;
}

impl Method for Rename {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Renamed> {
        hub::rename(&context.daemon, self.member, self.name).await
    }
}

/// Revoke what `target` names: a device by its ID, a client by its origin
/// or app ID, else a machine of the network.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Revoke {
    pub target: String,
}

impl Declaration for Revoke {
    const NAME: &'static str = "shoal/network/revoke";
    const CLIENT: Option<&'static str> = Some("shoal_client::hub::revoke");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("target");
    const ERRORS: &'static [ErrorCode] = MEMBERSHIP_ERRORS;
    type Result = NetworkRevoked;
}

impl Method for Revoke {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<NetworkRevoked> {
        hub::revoke(&context.daemon, self.target).await
    }
}

/// The clients that reach Shoal through a gateway, with their devices.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Devices {}

impl Declaration for Devices {
    const NAME: &'static str = "shoal/network/devices";
    const CLIENT: Option<&'static str> = Some("shoal_client::devices::list");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Vec<ClientDevices>;
}

impl Method for Devices {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<ClientDevices>> {
        devices::list(&context.daemon).await
    }
}

/// Revoke every client's devices.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevokeAllDevices {}

impl Declaration for RevokeAllDevices {
    const NAME: &'static str = "shoal/network/revoke_all_devices";
    const CLIENT: Option<&'static str> = Some("shoal_client::devices::revoke");
    const EFFECT: Effect = Effect::Write;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = RevokedDevices;
}

impl Method for RevokeAllDevices {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<RevokedDevices> {
        devices::revoke(&context.daemon, Revocation::AllDevices).await
    }
}

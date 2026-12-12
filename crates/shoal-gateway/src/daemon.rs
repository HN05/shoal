use shoal_client::connection::{Daemon, Endpoint};
use shoal_protocol::{
    devices::{AccessToken, ConnectionKey, DevicePass, GatewayCredential, GatewayPass},
    paths::Paths,
    protocol::Request,
    scope_tokens::ScopeToken,
};

/// The gateway's own daemon, which it calls with the credential the daemon
/// gave it.
pub(crate) struct Credentialed {
    paths: Paths,
    credential: GatewayCredential,
}

impl Credentialed {
    pub(crate) fn new(paths: Paths, credential: GatewayCredential) -> Self {
        Self { paths, credential }
    }

    /// `request`, a device's, as the gateway relays it: for the device whose
    /// token is `access`, on the connection `connection`. Whatever pass or
    /// scope the app wrote goes.
    pub(crate) fn relayed(
        &self,
        mut request: Request,
        access: AccessToken,
        connection: ConnectionKey,
    ) -> Request {
        request.scope = None;
        request.gateway = Some(GatewayPass {
            credential: self.credential.clone(),
            device: Some(DevicePass { access, connection }),
        });
        request
    }
}

impl Daemon for Credentialed {
    fn endpoint(&self) -> Endpoint<'_> {
        Endpoint::Socket(&self.paths)
    }

    fn scope(&self) -> Option<ScopeToken> {
        None
    }

    fn gateway(&self) -> Option<GatewayPass> {
        Some(GatewayPass {
            credential: self.credential.clone(),
            device: None,
        })
    }
}

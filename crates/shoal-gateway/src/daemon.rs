use shoal_client::connection::Daemon;
use shoal_protocol::{
    devices::{GatewayCredential, GatewayPass},
    paths::Paths,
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

}

impl Daemon for Credentialed {
    fn paths(&self) -> &Paths {
        &self.paths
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

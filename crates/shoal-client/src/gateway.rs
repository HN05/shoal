use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::{
    devices::RevokedDevices,
    protocol::{Body, DeviceMethod, ErrorCode},
    scope_tokens::ScopeToken,
};
use tokio::sync::watch;

use crate::connection::{Daemon, Endpoint, request};

mod relay;
mod session;
mod sign_in;
mod web;

pub(crate) use relay::Relayed;
use session::Session;
pub use session::{Keeper, Kept, SignedOut};
pub use sign_in::{Browser, SignIn, sign_in};
pub use web::Web;

/// A device signed in through a gateway, whose requests reach Shoal through
/// the gateway's relay with its tokens, as `docs/design/gateway.md` says.
/// Clones share the device's tokens.
#[derive(Clone)]
pub struct Device(Arc<Session>);

impl Device {
    /// The device `kept` names, whose renewed tokens `keeper` keeps.
    pub fn new(web: Web, kept: Kept, keeper: Arc<dyn Keeper>) -> Self {
        Self(Arc::new(Session::new(web, kept, keeper)))
    }

    /// Whether the device is signed in: `None` while it is, then why it no
    /// longer is, once it was revoked or removed or it signed out.
    pub fn signed_out(&self) -> watch::Receiver<Option<SignedOut>> {
        self.0.watch_signed_out()
    }

    /// Renew the device's tokens now, as it does on its own before they
    /// expire, such as when the app comes back after a long sleep.
    pub async fn renew(&self) -> Result<()> {
        self.0.renew().await
    }

    /// Sign the device out: Shoal revokes it, and its app forgets it.
    pub async fn sign_out(&self) -> Result<RevokedDevices> {
        let revoked = request(self, DeviceMethod::SignOutDevice).await?;
        self.0.end("it signed out".into()).await;
        Ok(revoked)
    }

    pub(crate) async fn connect(&self) -> Result<Relayed> {
        relay::open(self.0.clone()).await
    }

    /// Hear `body`, the daemon's reply to a request: a refusal of the
    /// device's token signs it out once its renewal is refused too.
    pub(crate) async fn heard(&self, body: &Body) {
        let refused = matches!(
            body,
            Body::Error {
                code: ErrorCode::SignedOut,
                ..
            }
        );
        if refused {
            let _ = self.0.renew().await;
        }
    }
}

impl std::fmt::Debug for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Device")
    }
}

impl Daemon for Device {
    fn endpoint(&self) -> Endpoint<'_> {
        Endpoint::Gateway(self)
    }

    fn scope(&self) -> Option<ScopeToken> {
        None
    }
}

#[cfg(test)]
mod tests;

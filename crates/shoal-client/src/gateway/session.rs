use std::{sync::Arc, time::Duration};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    devices::{AccessToken, RenewalToken},
    gateway::{TokenAnswer, WebUrl},
    time::UnixTime,
};
use tokio::sync::{Mutex, watch};

use super::web::{Refused, Web};
use crate::platform::{Boxed, MaybeSend, MaybeSync};

/// How long before its access token expires a device renews it, so that a
/// request or a connection's renewal never presents an expired one.
pub(crate) const RENEW_AHEAD: Duration = Duration::from_secs(2 * 60);

/// What an app keeps of its device between runs: the gateway it signed in
/// through, and the tokens of its last renewal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub gateway: WebUrl,
    pub device: DeviceId,
    pub access: AccessToken,
    pub access_expires_at: UnixTime,
    pub renewal: RenewalToken,
}

impl Kept {
    /// The tokens `answer` gives a device of `gateway` at `now`.
    pub(crate) fn answered(gateway: WebUrl, answer: TokenAnswer, now: UnixTime) -> Self {
        Self {
            gateway,
            device: answer.device,
            access: answer.access_token,
            access_expires_at: now + Duration::from_secs(answer.expires_in),
            renewal: answer.refresh_token,
        }
    }

    /// Whether its access token still serves a request at `now`.
    pub(crate) fn fresh(&self, now: UnixTime) -> bool {
        now + RENEW_AHEAD < self.access_expires_at
    }
}

/// Where an app keeps its device's tokens: the Keychain on Apple
/// platforms, its origin's IndexedDB in a browser. Only the app's own
/// storage holds them.
pub trait Keeper: MaybeSend + MaybeSync {
    /// What is kept now, which another instance of the app, such as
    /// another tab, may have renewed since this one read it.
    fn load(&self) -> Boxed<'_, Result<Option<Kept>>>;
    /// Keep `kept` in place of what was kept before.
    fn keep<'a>(&'a self, kept: &'a Kept) -> Boxed<'a, Result<()>>;
    /// Forget the device, which signed out or was revoked or removed.
    fn forget(&self) -> Boxed<'_, Result<()>>;
}

/// Why a device is no longer signed in, so its app signs in again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedOut {
    /// The gateway's account of it, such as that the device was revoked.
    pub reason: String,
}

impl std::fmt::Display for SignedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the device is signed out: {}", self.reason)
    }
}

impl std::error::Error for SignedOut {}

/// A device's tokens, renewed one renewal at a time.
pub(crate) struct Session {
    web: Web,
    keeper: Arc<dyn Keeper>,
    /// The latest tokens, none once the device signed out.
    tokens: Mutex<Option<Kept>>,
    signed_out: watch::Sender<Option<SignedOut>>,
}

impl Session {
    pub(crate) fn new(web: Web, kept: Kept, keeper: Arc<dyn Keeper>) -> Self {
        Self {
            web,
            keeper,
            tokens: Mutex::new(Some(kept)),
            signed_out: watch::Sender::new(None),
        }
    }

    pub(crate) fn web(&self) -> &Web {
        &self.web
    }

    pub(crate) fn watch_signed_out(&self) -> watch::Receiver<Option<SignedOut>> {
        self.signed_out.subscribe()
    }

    /// The gateway and an access token that serves a request now, renewed
    /// first when it would expire soon.
    pub(crate) async fn access(&self) -> Result<(WebUrl, AccessToken, UnixTime)> {
        let mut tokens = self.tokens.lock().await;
        let fresh = (tokens.as_ref()).is_some_and(|kept| kept.fresh(crate::clock::now()));
        if !fresh {
            self.renew_locked(&mut tokens).await?;
        }
        let kept = tokens.as_ref().ok_or_else(|| self.why_signed_out())?;
        Ok((
            kept.gateway.clone(),
            kept.access.clone(),
            kept.access_expires_at,
        ))
    }

    /// Renew the device's tokens now.
    pub(crate) async fn renew(&self) -> Result<()> {
        let mut tokens = self.tokens.lock().await;
        self.renew_locked(&mut tokens).await
    }

    /// The access token that follows the one expiring at `expires_at`, once
    /// it is due, none once the device signed out.
    pub(crate) async fn after(
        self: Arc<Self>,
        expires_at: UnixTime,
    ) -> Option<(AccessToken, UnixTime)> {
        let due = expires_at - RENEW_AHEAD;
        crate::clock::sleep(due.duration_since(crate::clock::now())).await;
        let (_, access, expires_at) = self.access().await.ok()?;
        Some((access, expires_at))
    }

    /// Sign the device out once the daemon refused it: forget its tokens
    /// and tell the app.
    pub(crate) async fn end(&self, reason: String) {
        let mut tokens = self.tokens.lock().await;
        self.end_locked(&mut tokens, reason).await;
    }

    async fn renew_locked(&self, tokens: &mut Option<Kept>) -> Result<()> {
        let Some(ours) = tokens.as_ref() else {
            bail!(self.why_signed_out());
        };
        let latest = self.latest(ours).await?;
        if latest != *ours && latest.fresh(crate::clock::now()) {
            *tokens = Some(latest);
            return Ok(());
        }
        match self.web.renew(&latest.gateway, &latest.renewal).await {
            Ok(answer) => {
                let kept = Kept::answered(latest.gateway, answer, crate::clock::now());
                self.keeper.keep(&kept).await?;
                *tokens = Some(kept);
                Ok(())
            }
            Err(Refused::Grant(reason)) => {
                self.end_locked(tokens, reason).await;
                bail!(self.why_signed_out())
            }
            Err(Refused::Failed(error)) => Err(error.context("renew the device's tokens")),
        }
    }

    /// The newest of `ours` and the tokens the keeper holds for the same
    /// device, which another instance of the app may have renewed.
    async fn latest(&self, ours: &Kept) -> Result<Kept> {
        let kept = self.keeper.load().await?;
        let newer = kept.filter(|kept| {
            kept.device == ours.device && kept.access_expires_at > ours.access_expires_at
        });
        Ok(newer.unwrap_or_else(|| ours.clone()))
    }

    async fn end_locked(&self, tokens: &mut Option<Kept>, reason: String) {
        if tokens.take().is_none() {
            return;
        }
        // The device is gone whether or not the keeper forgets it.
        let _ = self.keeper.forget().await;
        self.signed_out.send_replace(Some(SignedOut { reason }));
    }

    fn why_signed_out(&self) -> anyhow::Error {
        let reason = (self.signed_out.borrow().clone()).map_or_else(
            || "it signed out".to_owned(),
            |signed_out| signed_out.reason,
        );
        SignedOut { reason }.into()
    }
}

#[cfg(test)]
mod tests;

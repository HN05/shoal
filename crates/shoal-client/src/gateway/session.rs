use std::{future::Future, sync::Arc, time::Duration};

use anyhow::{Context as _, Result, bail};
use backon::ExponentialBuilder;
use serde::{Deserialize, Serialize};
use shoal_ids::device_ids::DeviceId;
use shoal_protocol::{
    devices::{AccessToken, RenewalToken},
    gateway::{TokenAnswer, WebUrl},
    time::UnixTime,
};
use shoal_retry::Delays;
use tokio::sync::{Mutex, oneshot, watch};

use super::web::{Refused, Web};
use crate::platform::{Boxed, MaybeSend, MaybeSync};

/// How long before its access token expires a device renews it, so that a
/// request or a connection's renewal never presents an expired one.
pub(crate) const RENEW_AHEAD: Duration = Duration::from_secs(2 * 60);

/// The delays before a connection asks again for the access token that
/// renews it, after a renewal failed without signing the device out. Many
/// devices may lose their gateway at once, so the delays spread.
fn renewal_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(30))
        .with_jitter()
}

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
    /// Forget `device`, which signed out or was revoked or removed, unless
    /// the keeper holds another device, which another instance of the app
    /// signed in since.
    fn forget<'a>(&'a self, device: &'a DeviceId) -> Boxed<'a, Result<()>>;
    /// Run `work`, which loads, keeps or forgets, while no other instance
    /// of the app does, as a browser's Web Lock holds its tabs apart: a
    /// renewal token presented twice revokes its device.
    fn exclusively<'a>(&'a self, work: Boxed<'a, ()>) -> Boxed<'a, ()>;
}

/// How a renewal under the keeper's exclusion ended.
enum Renewal {
    /// Another instance of the app renewed the device; its tokens serve.
    Adopted(Kept),
    /// The gateway issued `kept`, and keeping them came to `stored`.
    Issued {
        kept: Kept,
        stored: Result<()>,
    },
    /// The gateway refused the renewal token, for the reason it gives.
    Refused(String),
    Failed(anyhow::Error),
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
    /// The renewal tokens this instance spent since it last kept its
    /// tokens, which the keeper may still hold.
    spent: std::sync::Mutex<Vec<RenewalToken>>,
    signed_out: watch::Sender<Option<SignedOut>>,
}

impl Session {
    pub(crate) fn new(web: Web, kept: Kept, keeper: Arc<dyn Keeper>) -> Self {
        Self {
            web,
            keeper,
            tokens: Mutex::new(Some(kept)),
            spent: std::sync::Mutex::default(),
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
    pub(crate) async fn access(self: &Arc<Self>) -> Result<(WebUrl, AccessToken, UnixTime)> {
        self.detached(async |session| session.access_now().await)
            .await
    }

    /// Renew the device's tokens now.
    pub(crate) async fn renew(self: &Arc<Self>) -> Result<()> {
        self.detached(async |session| {
            let mut tokens = session.tokens.lock().await;
            session.renew_locked(&mut tokens).await
        })
        .await
    }

    /// The access token that follows the one expiring at `expires_at`, once
    /// it is due, asking again after a failure until it has one; none once
    /// the device signed out.
    pub(crate) async fn after(
        self: Arc<Self>,
        expires_at: UnixTime,
    ) -> Option<(AccessToken, UnixTime)> {
        let due = expires_at - RENEW_AHEAD;
        crate::clock::sleep(due.duration_since(crate::clock::now())).await;
        let mut delays = Delays::new(renewal_retries());
        loop {
            match self.access().await {
                Ok((_, access, expires_at)) => return Some((access, expires_at)),
                Err(error) if error.is::<SignedOut>() => return None,
                Err(_) => crate::clock::sleep(delays.take()).await,
            }
        }
    }

    /// Sign the device out once the daemon refused it: forget its tokens
    /// and tell the app.
    pub(crate) async fn end(&self, reason: String) {
        let mut tokens = self.tokens.lock().await;
        self.end_locked(&mut tokens, reason).await;
    }

    /// `step`'s outcome, which runs in a task of its own: a caller that goes,
    /// such as a relay that closes, must not cut a renewal off between the
    /// gateway's rotating the tokens and the app's keeping them.
    async fn detached<T, F>(self: &Arc<Self>, step: impl FnOnce(Arc<Self>) -> F) -> Result<T>
    where
        F: Future<Output = Result<T>> + MaybeSend + 'static,
        T: MaybeSend + 'static,
    {
        let (done, outcome) = oneshot::channel();
        let step = step(self.clone());
        crate::platform::spawn(async move {
            let _ = done.send(step.await);
        });
        outcome.await.context("the renewal's task ended")?
    }

    async fn access_now(&self) -> Result<(WebUrl, AccessToken, UnixTime)> {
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

    /// Renew `tokens` under the keeper's exclusion. Tokens the gateway
    /// issued serve even when keeping them failed: the renewal token
    /// before them no longer works.
    async fn renew_locked(&self, tokens: &mut Option<Kept>) -> Result<()> {
        let Some(ours) = tokens.clone() else {
            bail!(self.why_signed_out());
        };
        let mut renewal = None;
        let renewing = async {
            renewal = Some(self.renew_exclusively(&ours).await);
        };
        self.keeper.exclusively(Box::pin(renewing)).await;
        match renewal.context("the keeper ran no renewal")? {
            Renewal::Adopted(kept) => {
                *tokens = Some(kept);
                Ok(())
            }
            Renewal::Issued { kept, stored } => {
                *tokens = Some(kept);
                stored.context("keep the device's renewed tokens")
            }
            Renewal::Refused(reason) => {
                self.end_locked(tokens, reason).await;
                bail!(self.why_signed_out())
            }
            Renewal::Failed(error) => Err(error.context("renew the device's tokens")),
        }
    }

    /// Renew `ours`, or take what another instance of the app renewed since.
    async fn renew_exclusively(&self, ours: &Kept) -> Renewal {
        let held = match self.keeper.load().await {
            Ok(held) => held,
            Err(error) => return Renewal::Failed(error),
        };
        // Another instance signed another device in or out since, which the
        // keeper keeps.
        let replaced = !held.as_ref().is_some_and(|held| held.device == ours.device);
        let latest = self.latest(ours, held);
        if latest != *ours && latest.fresh(crate::clock::now()) {
            return Renewal::Adopted(latest);
        }
        match self.web.renew(&latest.gateway, &latest.renewal).await {
            Ok(answer) => {
                self.spent().push(latest.renewal);
                let kept = Kept::answered(latest.gateway, answer, crate::clock::now());
                let stored = match replaced {
                    true => Ok(()),
                    false => self.keeper.keep(&kept).await,
                };
                if stored.is_ok() {
                    self.spent().clear();
                }
                Renewal::Issued { kept, stored }
            }
            Err(Refused::Grant(reason)) => Renewal::Refused(reason),
            Err(Refused::Failed(error)) => Renewal::Failed(error),
        }
    }

    /// `held`, what the keeper holds, when another instance of the app
    /// renewed `ours`'s device since; under the keeper's exclusion, it is
    /// the newest, unless it holds a renewal token this instance spent and
    /// could not keep the tokens after.
    fn latest(&self, ours: &Kept, held: Option<Kept>) -> Kept {
        let renewed = held.filter(|kept| {
            kept.device == ours.device
                && kept.renewal != ours.renewal
                && !self.spent().contains(&kept.renewal)
        });
        renewed.unwrap_or_else(|| ours.clone())
    }

    fn spent(&self) -> std::sync::MutexGuard<'_, Vec<RenewalToken>> {
        (self.spent.lock()).unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn end_locked(&self, tokens: &mut Option<Kept>, reason: String) {
        let Some(ended) = tokens.take() else {
            return;
        };
        // The device is gone whether or not the keeper forgets it.
        let forgetting = async {
            let _ = self.keeper.forget(&ended.device).await;
        };
        self.keeper.exclusively(Box::pin(forgetting)).await;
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

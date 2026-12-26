use shoal_core::config::values::Values;
use std::{ffi::OsString, os::unix::ffi::OsStrExt, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use shoal_core::secrets::{self, Secret};
use shoal_core::triggers::{
    Source,
    webhook::{self, Signed},
};
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::triggers::{Fired, RunOrigin, WebhookRequest};
use tokio::sync::OwnedSemaphorePermit;

use super::super::{
    Configured,
    firing::Firing,
    state::deliveries::{self, Delivery},
};
use super::failing::Failed;
use crate::{Runner, daemon::Daemon, log, time::UnixTime};

pub(in crate::triggers) enum Delivered {
    Accepted,
    /// The trigger is paused or the signature is wrong, which the caller cannot
    /// tell apart.
    Refused,
}

/// The command holds a delivery permit meanwhile.
const SECRET_TIMEOUT: Duration = Duration::from_secs(15);

/// Fails once its command takes longer than [`SECRET_TIMEOUT`], as one waiting
/// for an unlock would. A secret another machine prints comes through `values`.
pub(super) async fn fetch_secret(name: &str, secret: &Secret, values: &Values) -> Result<OsString> {
    let fetch = async {
        match secret.value.on() {
            Some(_) => (values.resolve(&format!("secrets.{name}.value"), &secret.value))
                .await
                .map(OsString::from),
            None => secrets::fetch(name, &secret.value, None, values.inherited()).await,
        }
    };
    let fetched = tokio::time::timeout(SECRET_TIMEOUT, fetch);
    match fetched.await {
        Ok(value) => value,
        Err(_) => anyhow::bail!(
            "secrets.{name} did not print its value within {} seconds",
            SECRET_TIMEOUT.as_secs()
        ),
    }
}

struct Route<'a> {
    repository: Option<&'a str>,
    name: &'a str,
}

impl<'a> Route<'a> {
    fn parse(path: &'a str) -> Option<Self> {
        let route = path.strip_prefix("/webhooks/")?;
        match route.split('/').collect::<Vec<_>>()[..] {
            [name] => Some(Self {
                repository: None,
                name,
            }),
            [repository, name] => Some(Self {
                repository: Some(repository),
                name,
            }),
            _ => None,
        }
    }
}

impl Runner {
    /// Keeps the delivery before it is accepted, and holds `permit` until its
    /// firing ends.
    pub(in crate::triggers) async fn deliver_webhook(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        path: &str,
        request: WebhookRequest,
        body: &[u8],
        permit: OwnedSemaphorePermit,
    ) -> Result<Delivered> {
        let Some((trigger, signed)) = self.routed_trigger(&**daemon, path).await? else {
            return Ok(Delivered::Refused);
        };
        let at = UnixTime::now();
        if self.trigger_state(&trigger, at).await?.paused {
            return Ok(Delivered::Refused);
        }
        if let Some(signed) = &signed
            && !self
                .signature_verifies(&**daemon, &trigger, signed, &request, body)
                .await?
        {
            return Ok(Delivered::Refused);
        }
        let delivery = self.keep_delivery(&trigger, at, request).await?;
        self.fire_webhook(daemon, trigger, delivery, permit);
        Ok(Delivered::Accepted)
    }

    async fn routed_trigger(
        &self,
        daemon: &dyn Daemon,
        path: &str,
    ) -> Result<Option<(Configured, Option<Signed>)>> {
        let Some(route) = Route::parse(path) else {
            return Ok(None);
        };
        let repository = match route.repository {
            Some(name) => match repository_named(daemon, name).await? {
                Some(repository) => Some(repository),
                None => return Ok(None),
            },
            None => None,
        };
        let triggers = self.triggers_of(daemon, repository.as_ref()).await?;
        let trigger = (triggers.into_iter())
            .find(|trigger| trigger.repository == repository && trigger.name == route.name);
        Ok(trigger.and_then(|trigger| match &trigger.trigger.source {
            Source::Webhook(webhook) => {
                let signed = webhook.signed.clone();
                Some((trigger, signed))
            }
            Source::Timer(_) | Source::UnownedIssue(_) | Source::PullRequest(_) => None,
        }))
    }

    /// Fetches the secret's value now, which nothing keeps.
    async fn signature_verifies(
        &self,
        daemon: &dyn Daemon,
        trigger: &Configured,
        signed: &Signed,
        request: &WebhookRequest,
        body: &[u8],
    ) -> Result<bool> {
        let secret = self.trigger_secret(daemon, trigger, signed).await?;
        let value = fetch_secret(&signed.secret, &secret, self.config.values()).await?;
        Ok(signed.signature.verifies(value.as_bytes(), request, body))
    }

    /// A repository's trigger reads it only from that repository's local
    /// config, which no other repository's agents receive. A global trigger
    /// reads it from the global config, whose triggers' secrets reach no agent.
    async fn trigger_secret(
        &self,
        daemon: &dyn Daemon,
        trigger: &Configured,
        signed: &Signed,
    ) -> Result<Secret> {
        let (mut secrets, file) = match &trigger.repository {
            Some(repository) => {
                let layers = daemon.settings().repository_layers(repository).await?;
                (layers.local_config.secrets, "the repository's local config")
            }
            None => (
                self.config().global_settings()?.secrets,
                "the global config",
            ),
        };
        (secrets.remove(&signed.secret)).with_context(|| {
            format!(
                "the {} names secret {}, which {file} does not configure",
                trigger.label(),
                signed.secret
            )
        })
    }

    pub(super) async fn keep_delivery(
        &self,
        trigger: &Configured,
        at: UnixTime,
        request: WebhookRequest,
    ) -> Result<i64> {
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        self.store
            .write(move |tx| Ok(deliveries::keep(tx, (&scope, &name), at, request)))
            .await
    }

    /// The trigger pass fires a delivery this leaves.
    fn fire_webhook(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        trigger: Configured,
        delivery: i64,
        permit: OwnedSemaphorePermit,
    ) {
        let (runner, daemon) = (self.clone(), daemon.clone());
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(error) = runner.fire_kept_delivery(&daemon, &trigger, delivery).await {
                log!("{} did not fire yet: {error:#}", trigger.label());
            }
        });
    }

    pub(super) async fn fire_kept_delivery(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        delivery: i64,
    ) -> Result<()> {
        let _firing = self.claim_firing().await?;
        self.fire_delivery(daemon, trigger, delivery).await
    }

    /// Under the firing claim, for the deliveries a restart or a failed firing
    /// left. One whose firing keeps failing for a day, as for a trigger the
    /// config no longer defines, is given up.
    pub(in crate::triggers) async fn fire_left_deliveries(
        &self,
        daemon: &Arc<dyn Daemon>,
        triggers: &[Configured],
        now: UnixTime,
    ) {
        let kept = deliveries::all(&self.store.state());
        let failing = &self.triggers.failing_deliveries;
        failing.keep(&kept.iter().map(|delivery| delivery.id).collect());
        for delivery in kept {
            let trigger = (triggers.iter())
                .find(|trigger| trigger.scope() == delivery.scope && trigger.name == delivery.name);
            let fired = match trigger {
                Some(trigger) => self.fire_delivery(daemon, trigger, delivery.id).await,
                None => Err(anyhow::anyhow!("no configured trigger has that name")),
            };
            match fired {
                Ok(()) => failing.fired(delivery.id),
                Err(error) => match failing.failed(delivery.id, now) {
                    Failed::Retried => log!(
                        "trigger {} of {} did not fire yet: {error:#}",
                        delivery.name,
                        delivery.scope
                    ),
                    Failed::GivenUp => self.give_up_delivery(&delivery, &error).await,
                },
            }
        }
    }

    async fn give_up_delivery(&self, delivery: &Delivery, error: &anyhow::Error) {
        let message = format!(
            "Shoal gave up a webhook request that trigger {} of {} accepted: its firing failed \
             for a day, last with: {error:#}",
            delivery.name, delivery.scope
        );
        log!("{message}");
        if let Err(error) = self.forget_delivery(delivery.id).await {
            log!("the webhook request stays kept: {error:#}");
            return;
        }
        let alert = NewAlert::shoal(AlertKind::RunnerFailed, About::default(), message);
        self.notifications.notify_user(alert).await;
    }

    /// Under the firing claim. Fires nothing when another firing took the
    /// delivery or a pause came meanwhile.
    async fn fire_delivery(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        id: i64,
    ) -> Result<()> {
        let Some(delivery) = deliveries::get(&self.store.state(), id) else {
            return Ok(());
        };
        if self.trigger_state(trigger, UnixTime::now()).await?.paused {
            return self.forget_delivery(id).await;
        }
        let firing = Firing {
            origin: RunOrigin::Source,
            input: webhook::input(&trigger.name, &delivery.request, delivery.at),
            at: delivery.at,
            item: None,
            consumes: false,
            delivery: Some(id),
        };
        match self.fire_trigger(daemon, trigger, firing).await? {
            // Its run took the delivery as it was recorded.
            Fired::Ran { .. } => Ok(()),
            Fired::Dropped { .. } => self.forget_delivery(id).await,
        }
    }

    async fn forget_delivery(&self, id: i64) -> Result<()> {
        self.store
            .write(move |tx| {
                deliveries::forget(tx, id);
                Ok(())
            })
            .await
    }
}

async fn repository_named(
    daemon: &dyn Daemon,
    name: &str,
) -> Result<Option<shoal_ids::repository_ids::RepositoryId>> {
    let repositories = daemon.repositories().repositories().await?;
    let mut named =
        (repositories.into_iter()).filter(|repository| repository.display_name() == name);
    Ok(match (named.next(), named.next()) {
        (Some(repository), None) => Some(repository.id),
        _ => None,
    })
}

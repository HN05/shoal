use std::sync::Arc;

use anyhow::Result;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{HubRole, Machine, Overview};

use crate::{Hub, answers, daemon::Daemon, identity, members};

impl Hub {
    /// None in a daemon that leaves the user's config to the installed Shoal,
    /// which takes the hub role there.
    pub(crate) fn hub_settings(
        &self,
        daemon: &dyn Daemon,
    ) -> Option<shoal_core::config::machine::Hub> {
        (daemon.settings().acts_on_global_config())
            .then(|| self.config.current().machine.hub.clone())
    }

    pub fn is_hub(&self, daemon: &dyn Daemon) -> bool {
        Self::configured_as_hub(
            daemon
                .settings()
                .acts_on_global_config()
                .then_some(&self.config),
        )
    }

    pub fn configured_as_hub(
        config: Option<&shoal_daemon_base::config_state::ConfigState>,
    ) -> bool {
        config.is_some_and(|config| config.current().machine.hub.enabled)
    }

    pub fn reaches_other_machines(&self, daemon: &dyn Daemon) -> bool {
        self.is_hub(daemon) || self.member.calls().is_some()
    }

    pub async fn this_machine(&self, daemon: &dyn Daemon) -> Result<Option<Machine>> {
        if self.is_hub(daemon) {
            let own = self.own_machine(daemon).await?;
            let (id, name) = (own.id, own.name);
            return Ok(Some(Machine { id, name }));
        }
        let joined = crate::membership::load(&self.store.state());
        Ok(joined.map(|joined| Machine {
            id: joined.membership.member,
            name: joined.membership.name,
        }))
    }

    pub async fn hub_role(&self, daemon: &dyn Daemon) -> Result<Option<HubRole>> {
        if self.is_hub(daemon) {
            return Ok(Some(HubRole::Hub {
                listener: self.hub_listener(daemon),
                availability: self.own_availability().await?,
            }));
        }
        self.membership_role().await
    }

    pub async fn hub_overview(&self, daemon: &dyn Daemon) -> Result<Overview> {
        if self.is_hub(daemon) {
            return self.local_hub_overview(daemon).await;
        }
        self.through_hub(shoal_protocol::hub::link::Call::Members)
            .await
            .and_then(answers::overview)
    }

    pub async fn machine_name(&self, daemon: &dyn Daemon) -> String {
        let named = match self.hub_role(daemon).await {
            Ok(Some(HubRole::Hub { .. })) => {
                self.own_machine(daemon).await.ok().map(|own| own.name)
            }
            Ok(Some(HubRole::Member { membership, .. })) => Some(membership.name),
            _ => None,
        };
        named.unwrap_or_else(crate::process::machine::hostname)
    }

    pub(crate) async fn own_machine(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<shoal_protocol::hub::Member> {
        let own = self.own_member().await?;
        let members = self.local_hub_overview(daemon).await?.members;
        (members.into_iter())
            .find(|member| member.id == own)
            .ok_or_else(|| anyhow::anyhow!("the hub's own machine is not recorded"))
    }

    pub(crate) async fn connected_machines(&self) -> std::collections::HashSet<MemberId> {
        let mut connected = self.links.connected();
        connected.extend(self.own_member().await.ok());
        connected
    }

    /// Reads the published records, so the hub's answers wait for the
    /// store's thread only until it records its own machine.
    pub(crate) async fn own_member(&self) -> Result<MemberId> {
        let own = self.hub_identity().await?.public.clone();
        if let Some(id) = members::own(&self.store.state(), &own) {
            return Ok(id);
        }
        let name = crate::process::machine::hostname();
        self.store
            .write(move |tx| {
                members::record_own(tx, &own, &name)?;
                members::own(&tx.state(), &own)
                    .ok_or_else(|| anyhow::anyhow!("the hub's own machine is not recorded"))
            })
            .await
    }
}

impl Hub {
    pub(crate) async fn hub_identity(&self) -> Result<Arc<identity::Identity>> {
        let identity = &self.identity;
        let identity = identity.get_or_try_init(|| async {
            let key = self.store.write(identity::stored_or_new_key).await?;
            identity::Identity::new(&key).map(Arc::new)
        });
        identity.await.cloned()
    }
}

//! Only a machine's daemon asks for another machine's values, never a
//! scoped caller.
use std::sync::{Arc, Weak};

use anyhow::{Result, anyhow};
use futures_util::future::BoxFuture;
use shoal_core::config::values::{Remote, Unanswered};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    config::value::Resolved,
    hub::{
        Member,
        link::{Call, Reply},
    },
    time::UnixTime,
};

use crate::{Hub, daemon::Daemon, log, members, value_fetches};

struct ThroughHub {
    hub: Arc<Hub>,
    daemon: Weak<dyn Daemon>,
}

impl Remote for ThroughHub {
    fn run<'a>(
        &'a self,
        machine: &'a str,
        setting: &'a str,
        command: &'a [String],
    ) -> BoxFuture<'a, Result<String, Unanswered>> {
        Box::pin(async move {
            let daemon = (self.daemon.upgrade())
                .ok_or_else(|| Unanswered::Unreachable(anyhow!("the daemon is stopping")))?;
            let asked = Asked {
                machine,
                setting,
                command,
            };
            self.hub.fetch_value(&*daemon, asked).await
        })
    }
}

pub(super) struct Asked<'a> {
    pub(super) machine: &'a str,
    pub(super) setting: &'a str,
    pub(super) command: &'a [String],
}

pub(super) struct Requester<'a> {
    pub(super) id: &'a MemberId,
    pub(super) name: &'a str,
}

impl Hub {
    pub(crate) fn connect_values(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) {
        let remote = ThroughHub {
            hub: self.clone(),
            daemon: Arc::downgrade(daemon),
        };
        self.config.values().connect(Arc::new(remote));
    }

    async fn fetch_value(
        &self,
        daemon: &dyn Daemon,
        asked: Asked<'_>,
    ) -> Result<String, Unanswered> {
        let (id, name) = (self.own_identity(daemon).await).map_err(Unanswered::Unreachable)?;
        if id.as_str() == asked.machine || name.as_str() == asked.machine {
            return run_value(asked.command).await.map_err(Unanswered::Failed);
        }
        let reply = if self.is_hub(daemon) {
            let own = Requester {
                id: &id,
                name: &name,
            };
            (self.route_value(own, asked).await).map_err(Unanswered::Failed)?
        } else {
            self.ask_hub(asked).await?
        };
        answered(reply)
    }

    async fn ask_hub(&self, asked: Asked<'_>) -> Result<Reply, Unanswered> {
        let calls = (self.hub_calls().await).map_err(Unanswered::Unreachable)?;
        let call = Call::Value {
            machine: asked.machine.to_owned(),
            setting: asked.setting.to_owned(),
            command: asked.command.to_vec(),
        };
        (calls.call(call).await).map_err(unanswered)
    }

    async fn own_identity(&self, daemon: &dyn Daemon) -> Result<(MemberId, String)> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            let name = members::name(&self.store.state(), &own);
            let name = name.ok_or_else(|| anyhow!("the hub's own machine is not recorded"))?;
            return Ok((own, name));
        }
        let joined = crate::membership::load(&self.store.state());
        let joined = joined.ok_or_else(|| anyhow!("this machine is joined to no hub"))?;
        Ok((joined.membership.member, joined.membership.name))
    }

    pub(super) async fn route_value(&self, from: Requester<'_>, asked: Asked<'_>) -> Result<Reply> {
        let target = self.value_machine(asked.machine).await?;
        let reply = match target.hub {
            true => Reply::Value(Resolved(run_value(asked.command).await?)),
            false => self.ask_value_machine(&target, from.name, &asked).await,
        };
        if let Reply::Value(_) = reply {
            self.record_fetch(from.id, &target.id, asked.setting)
                .await?;
        }
        Ok(reply)
    }

    async fn ask_value_machine(
        &self,
        target: &Member,
        requester: &str,
        asked: &Asked<'_>,
    ) -> Reply {
        let Some(calls) = self.link_to(&target.id).await else {
            let message = super::routing::offline(target).to_string();
            return Reply::Unreachable { message };
        };
        let call = Call::RunValue {
            requester: requester.to_owned(),
            setting: asked.setting.to_owned(),
            command: asked.command.to_vec(),
        };
        let error = match calls.call(call).await {
            Ok(reply) => return reply,
            Err(error) => error.context(target.name.clone()),
        };
        match unanswered(error) {
            Unanswered::Unreachable(error) => Reply::Unreachable {
                message: format!("{error:#}"),
            },
            Unanswered::Failed(error) => Reply::Failed {
                message: format!("{error:#}"),
            },
        }
    }

    async fn record_fetch(
        &self,
        requester: &MemberId,
        machine: &MemberId,
        setting: &str,
    ) -> Result<()> {
        let fetch = value_fetches::Fetch {
            requester: requester.clone(),
            machine: machine.clone(),
            setting: setting.to_owned(),
            at: UnixTime::now(),
        };
        (self.store)
            .write(move |tx| value_fetches::record(tx, &fetch))
            .await
    }

    async fn value_machine(&self, named: &str) -> Result<Member> {
        let own = self.hub_identity().await?.public.clone();
        members::select(&self.store.state(), named, &own)
    }

    pub(super) async fn serve_value(
        &self,
        requester: &str,
        setting: &str,
        command: &[String],
    ) -> Result<Reply> {
        log!("hub: running the command of {setting} for {requester}");
        Ok(Reply::Value(Resolved(run_value(command).await?)))
    }
}

fn unanswered(error: anyhow::Error) -> Unanswered {
    let link_failed =
        error.is::<crate::session::Unsent>() || error.is::<crate::session::Unanswered>();
    match link_failed {
        true => Unanswered::Unreachable(error),
        false => Unanswered::Failed(error),
    }
}

fn answered(reply: Reply) -> Result<String, Unanswered> {
    match reply {
        Reply::Value(Resolved(value)) => Ok(value),
        Reply::Unreachable { message } => Err(Unanswered::Unreachable(anyhow!(message))),
        Reply::Failed { message } => Err(Unanswered::Failed(anyhow!(message))),
        reply => Err(Unanswered::Failed(super::session::unexpected(reply))),
    }
}

async fn run_value(command: &[String]) -> Result<String> {
    shoal_core::value::bounded_output(command).await
}

#[cfg(test)]
mod tests;

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use backon::ExponentialBuilder;
use shoal_daemon_base::claims::{Claim, ClaimKind};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    Member, PublicKey, Renamed,
    link::{Call, Reply},
};
use shoal_retry::Delays;

use crate::{
    Hub,
    daemon::Daemon,
    log, members, membership,
    refusal::{Reason, Refusal},
    session::{Calls, unexpected},
    value_fetches,
};
use shoal_store::State;

const MAX_NAME_CHARS: usize = 40;

fn name_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(5 * 60))
}

impl Hub {
    pub async fn rename_hub_member(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: String,
        name: String,
    ) -> Result<Renamed> {
        if self.is_hub(daemon) {
            return self.rename_member(&selector, &name).await;
        }
        match (self.through_hub(Call::Rename {
            member: selector,
            name,
        }))
        .await?
        {
            Reply::Renamed(renamed) => Ok(renamed),
            reply => Err(unexpected(reply)),
        }
    }

    /// A rename claims the member's name until
    /// the machine answers, since it applies each call it hears at once.
    pub(super) async fn rename_member(
        self: &Arc<Self>,
        selector: &str,
        name: &str,
    ) -> Result<Renamed> {
        self.own_member().await?;
        let own = self.hub_identity().await?.public.clone();
        let name = checked_name(name)?;
        let id = self.selected_member(selector, &own).await?;
        let _telling = self.claim(ClaimKind::MemberName, id.as_str()).await?;
        let renamed = (self.store)
            .write(move |tx| {
                let mut member = members::select(&tx.state(), id.as_str(), &own)?;
                ensure_free(&tx.state(), &name, &member.id)?;
                members::rename(tx, &member.id, &name)?;
                let fetched_from = value_fetches::from(&tx.state(), &member.id);
                let previous = std::mem::replace(&mut member.name, name);
                Ok(Renamed {
                    previous,
                    member,
                    fetched_from,
                })
            })
            .await?;
        self.tell_renamed(&renamed.member).await;
        Ok(renamed)
    }

    async fn selected_member(&self, selector: &str, own: &PublicKey) -> Result<MemberId> {
        Ok(members::select(&self.store.state(), selector, own)?.id)
    }

    /// A rename either finds those calls or wrote before this reads.
    pub(super) async fn tell_name_since_welcome(self: Arc<Self>, welcomed: Member) {
        let Some(_telling) = self.name_claimed(&welcomed.id).await else {
            tokio::spawn(self.keep_telling_name(welcomed.id));
            return;
        };
        let Some(recorded) = self.recorded_member(&welcomed.id).await else {
            return;
        };
        if recorded.name != welcomed.name {
            self.tell_renamed(&recorded).await;
        }
    }

    async fn tell_renamed(self: &Arc<Self>, member: &Member) {
        if !self.told_name(member).await {
            tokio::spawn((self.clone()).keep_telling_name(member.id.clone()));
        }
    }

    async fn keep_telling_name(self: Arc<Self>, id: MemberId) {
        let mut delays = Delays::new(name_retries());
        loop {
            tokio::time::sleep(delays.take()).await;
            if self.told_recorded_name(&id).await {
                return;
            }
        }
    }

    /// Tells the name under the claim of the member's name, so it never hears
    /// a name a later rename replaced.
    async fn told_recorded_name(&self, id: &MemberId) -> bool {
        let Some(_telling) = self.name_claimed(id).await else {
            return false;
        };
        match self.recorded_member(id).await {
            Some(member) => self.told_name(&member).await,
            None => true,
        }
    }

    async fn name_claimed(&self, id: &MemberId) -> Option<Claim> {
        match self.claim(ClaimKind::MemberName, id.as_str()).await {
            Ok(claim) => Some(claim),
            Err(error) => {
                log!("hub: could not claim {id}'s name: {error:#}");
                None
            }
        }
    }

    async fn told_name(&self, member: &Member) -> bool {
        let Some(calls) = self.links.calls(&member.id) else {
            return true;
        };
        let revision = (self.name_revisions).fetch_add(1, Ordering::Relaxed) + 1;
        let call = Call::Named {
            member: member.id.clone(),
            name: member.name.clone(),
            revision,
        };
        match calls.call(call).await {
            Ok(Reply::Delivered) => true,
            Ok(reply) => {
                log!("hub: {} answered its new name with {reply:?}", member.id);
                false
            }
            Err(error) => {
                log!("hub: could not tell {} its new name: {error:#}", member.id);
                false
            }
        }
    }

    async fn recorded_member(&self, id: &MemberId) -> Option<Member> {
        match self.hub_identity().await {
            Ok(identity) => {
                let recorded = members::find(&self.store.state(), id, &identity.public);
                recorded.map(|recorded| recorded.member)
            }
            Err(error) => {
                log!("hub: could not read {id}'s name: {error:#}");
                None
            }
        }
    }

    /// The write reads in its own transaction whether another link replaced
    /// `calls` or a newer name came first.
    pub(super) async fn take_name(&self, calls: &Arc<Calls>, told: Named) -> Result<()> {
        let Some(link) = self.member.link_of(calls) else {
            return Ok(());
        };
        let Named {
            member,
            name,
            revision,
        } = told;
        (self.store)
            .write(move |tx| membership::named(tx, &member, &name, link, revision))
            .await
    }
}

pub(super) struct Named {
    pub(super) member: MemberId,
    pub(super) name: String,
    pub(super) revision: u64,
}

fn checked_name(name: &str) -> Result<String> {
    let name = name.trim();
    ensure!(!name.is_empty(), "a machine's name cannot be empty");
    ensure!(
        !name.chars().any(char::is_control),
        "a machine's name is one line without control characters"
    );
    ensure!(
        name.chars().count() <= MAX_NAME_CHARS,
        "a machine's name is at most {MAX_NAME_CHARS} characters"
    );
    if let Some(why) = members::unselectable_name(name) {
        bail!("{why}");
    }
    Ok(name.to_owned())
}

fn ensure_free(state: &State, name: &str, id: &MemberId) -> Result<()> {
    ensure!(
        !members::is_id(state, name),
        "{name} is a member's ID, which selects that member"
    );
    if members::name_held(state, name, id) {
        let message = format!(
            "another machine is named {name}; rename that one first, or choose another name"
        );
        return Err(Refusal::new(Reason::NameTaken, message).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;

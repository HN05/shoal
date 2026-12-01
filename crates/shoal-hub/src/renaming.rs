//! Renaming a member of the hub, and a joined machine's copy of its own
//! name.
use std::{
    sync::{Arc, Weak, atomic::Ordering},
    time::Duration,
};

use anyhow::{Result, ensure};
use rusqlite::Connection;
use shoal_daemon_base::claims::{Claim, ClaimKind};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{
    Member, MemberKind, PublicKey, Renamed,
    link::{Call, Reply},
};

use crate::{
    Hub,
    daemon::Daemon,
    log, members, membership,
    refusal::{Reason, Refusal},
    session::{Calls, unexpected},
    value_fetches,
};

/// The most characters a member's name holds.
const MAX_NAME_CHARS: usize = 40;

/// The first wait before telling a machine its name again, which doubles
/// up to [`MAX_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(5 * 60);

impl Hub {
    /// Rename the member `selector` names to `name`, on the hub itself or
    /// through this machine's link.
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

    /// As the hub: rename the member `selector` names to `name`, then tell
    /// it while its link is open. The reply names the settings other
    /// machines fetched from it. A rename claims the member's name until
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
                let mut member = members::select(tx, id.as_str(), &own)?;
                ensure_free(tx, &name, &member.id)?;
                members::rename(tx, &member.id, &name)?;
                let fetched_from = value_fetches::from(tx, &member.id)?;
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

    /// The ID of the member `selector` names.
    async fn selected_member(&self, selector: &str, own: &PublicKey) -> Result<MemberId> {
        let (selector, own) = (selector.to_owned(), own.clone());
        (self.store)
            .read(move |tx| Ok(members::select(tx, &selector, &own)?.id))
            .await
    }

    /// As the hub: tell the machine `welcomed`, whose link now serves the
    /// hub's calls, the name it has when a rename changed it after its
    /// welcome. A rename either finds those calls or wrote before this reads.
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

    /// Tell the renamed `member` its name, and keep telling it in the
    /// background once that fails, as while the machine cannot write it.
    async fn tell_renamed(self: &Arc<Self>, member: &Member) {
        if !self.told_name(member).await {
            tokio::spawn((self.clone()).keep_telling_name(member.id.clone()));
        }
    }

    /// Tell the member `id` the name the hub records for it again, after
    /// each failure, until it keeps one.
    async fn keep_telling_name(self: Arc<Self>, id: MemberId) {
        let mut wait = FIRST_RETRY;
        loop {
            tokio::time::sleep(wait).await;
            if self.told_recorded_name(&id).await {
                return;
            }
            wait = (wait * 2).min(MAX_RETRY);
        }
    }

    /// Whether the member `id` has the name the hub records for it, once
    /// told under the claim of its name, so it never hears a name a later
    /// rename replaced; or whether it is gone. False when that is to be
    /// tried again, as when the claim cannot be recorded.
    async fn told_recorded_name(&self, id: &MemberId) -> bool {
        let Some(_telling) = self.name_claimed(id).await else {
            return false;
        };
        match self.recorded_member(id).await {
            Some(member) => self.told_name(&member).await,
            None => true,
        }
    }

    /// The claim of the name of the member `id`, none when the store
    /// cannot record it, which the log says.
    async fn name_claimed(&self, id: &MemberId) -> Option<Claim> {
        match self.claim(ClaimKind::MemberName, id.as_str()).await {
            Ok(claim) => Some(claim),
            Err(error) => {
                log!("hub: could not claim {id}'s name: {error:#}");
                None
            }
        }
    }

    /// Whether `member` has its name, as far as its link goes: the machine
    /// kept it, or nothing reaches it now. A device keeps its own name, and
    /// a machine whose link is closed learns it from its next welcome.
    async fn told_name(&self, member: &Member) -> bool {
        if member.kind != MemberKind::Machine {
            return true;
        }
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

    /// The member `id` as the hub records it, none once it is gone or the
    /// store cannot be read, which the log says.
    async fn recorded_member(&self, id: &MemberId) -> Option<Member> {
        let recorded = async {
            let own = self.hub_identity().await?.public.clone();
            let id = id.clone();
            self.store
                .read(move |tx| members::find(tx, &id, &own))
                .await
        };
        match recorded.await {
            Ok(recorded) => recorded.map(|recorded| recorded.member),
            Err(error) => {
                log!("hub: could not read {id}'s name: {error:#}");
                None
            }
        }
    }

    /// As a joined machine: keep the name `told` brought on the link
    /// `calls`, unless another link replaced it or a newer name came first.
    pub(super) async fn take_name(&self, calls: &Arc<Calls>, told: Named) -> Result<()> {
        let mut names = self.member.names.lock().await;
        let current = (self.member.calls()).is_some_and(|current| Arc::ptr_eq(&current, calls));
        if !current || !names.older_than(calls, told.revision) {
            return Ok(());
        }
        let Named { member, name, .. } = told;
        (self.store)
            .write(move |tx| membership::named(tx, &member, &name))
            .await?;
        *names = Told {
            link: Arc::downgrade(calls),
            revision: told.revision,
        };
        Ok(())
    }
}

/// A name the hub told this machine, with its revision.
pub(super) struct Named {
    pub(super) member: MemberId,
    pub(super) name: String,
    pub(super) revision: u64,
}

/// The newest name a link brought this machine, by its revision.
#[derive(Default)]
pub(crate) struct Told {
    link: Weak<Calls>,
    revision: u64,
}

impl Told {
    /// Whether a name of `revision` on the link `calls` is newer than this.
    fn older_than(&self, calls: &Arc<Calls>, revision: u64) -> bool {
        !Weak::ptr_eq(&self.link, &Arc::downgrade(calls)) || revision > self.revision
    }
}

/// `name` with its surrounding whitespace trimmed, refused when it is
/// empty, too long, made only of digits, which select a member by number,
/// or holds a control character.
fn checked_name(name: &str) -> Result<String> {
    let name = name.trim();
    ensure!(
        !name.is_empty(),
        "a machine's or device's name cannot be empty"
    );
    ensure!(
        !name.chars().any(char::is_control),
        "a machine's or device's name is one line without control characters"
    );
    ensure!(
        name.chars().count() <= MAX_NAME_CHARS,
        "a machine's or device's name is at most {MAX_NAME_CHARS} characters"
    );
    ensure!(
        !MemberNumber::selects(name),
        "a name made only of digits would read as a member's number"
    );
    Ok(name.to_owned())
}

/// Refuse `name` for the member `id` when it would select another member:
/// it is a member's ID, or another member the hub has not revoked has it.
fn ensure_free(tx: &Connection, name: &str, id: &MemberId) -> Result<()> {
    ensure!(
        !members::is_id(tx, name)?,
        "{name} is a member's ID, which selects that member"
    );
    if members::name_held(tx, name, id)? {
        let message = format!(
            "another machine or device is named {name}; rename that one first, or choose another name"
        );
        return Err(Refusal::new(Reason::NameTaken, message).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;

//! Renaming a member of the hub, and a joined machine's copy of its own
//! name.
use std::sync::Arc;

use anyhow::{Result, ensure};
use rusqlite::Connection;
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{
    Member, MemberKind, Renamed,
    link::{Call, Reply},
};

use crate::{
    Hub,
    daemon::Daemon,
    log, members, membership,
    refusal::{Reason, Refusal},
    session::unexpected,
    value_fetches,
};

/// The most characters a member's name holds.
const MAX_NAME_CHARS: usize = 40;

impl Hub {
    /// Rename the member `selector` names to `name`, on the hub itself or
    /// through this machine's link.
    pub async fn rename_hub_member(
        &self,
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
    /// machines fetched from it. Renames take turns until the machine
    /// answers, since it applies each call it hears at once.
    pub(super) async fn rename_member(&self, selector: &str, name: &str) -> Result<Renamed> {
        self.own_member().await?;
        let own = self.hub_identity().await?.public.clone();
        let (selector, name) = (selector.to_owned(), checked_name(name)?);
        let _ordered = self.renames.lock().await;
        let renamed = (self.store)
            .write(move |tx| {
                let mut member = members::select(tx, &selector, &own)?;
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

    /// Tell the renamed `member` its name, when it is a machine whose link
    /// is open. One that is offline learns it from its next link's welcome.
    async fn tell_renamed(&self, member: &Member) {
        if member.kind != MemberKind::Machine {
            return;
        }
        let Some(calls) = self.links.calls(&member.id) else {
            return;
        };
        let call = Call::Named {
            member: member.id.clone(),
            name: member.name.clone(),
        };
        match calls.call(call).await {
            Ok(Reply::Delivered) => {}
            Ok(reply) => log!("hub: {} answered its new name with {reply:?}", member.id),
            Err(error) => log!("hub: could not tell {} its new name: {error:#}", member.id),
        }
    }

    /// As the hub: tell the machine `welcomed`, whose link now serves the
    /// hub's calls, the name it has when a rename changed it after its
    /// welcome. A rename either finds those calls or wrote before this reads.
    pub(super) async fn tell_name_since_welcome(self: Arc<Self>, welcomed: Member) {
        let own = match self.hub_identity().await {
            Ok(identity) => identity.public.clone(),
            Err(error) => return log!("hub: could not read the hub's key: {error:#}"),
        };
        let _ordered = self.renames.lock().await;
        let id = welcomed.id.clone();
        let recorded = self.store.read(move |tx| members::find(tx, &id, &own));
        match recorded.await {
            Ok(Some(recorded)) if recorded.member.name != welcomed.name => {
                self.tell_renamed(&recorded.member).await
            }
            Ok(_) => {}
            Err(error) => log!("hub: could not read {}'s name: {error:#}", welcomed.id),
        }
    }

    /// As a joined machine: keep the name the hub renamed this machine, as
    /// `member`, to.
    pub(super) async fn take_name(&self, member: MemberId, name: String) -> Result<()> {
        (self.store)
            .write(move |tx| membership::named(tx, &member, &name))
            .await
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

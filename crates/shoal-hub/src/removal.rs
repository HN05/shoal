//! Removing a space whose tree goes on on other machines.
use anyhow::{Result, anyhow, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::{
        Member,
        directory::Listed,
        link::Reply,
        routing::{Delivery, Forwarded, Vouched},
    },
    model::{EventCause, SpaceRef},
    protocol::{Body, Operation, RemovalMethod, Response},
    removal::UnsavedWork,
    space_names::{SpaceName, SpaceSelector},
};

use futures_util::future::BoxFuture;

use crate::{Hub, daemon::Daemon, forwarding::Elsewhere};

/// What a removal asks of the spaces directly below its space that other
/// machines run. Each one's own machine removes it, as it removes a child
/// of a space it removes.
pub struct BelowElsewhere<'a> {
    /// Leave the spaces the user holds, as a workspace process's removal
    /// does.
    pub refuse_holds: bool,
    /// The IDs of the only spaces below it the removal takes, when the
    /// caller confirmed those it saw.
    pub confirmed: Option<&'a [SpaceId]>,
    /// The cause of the removal this one is part of, which each child's removal
    /// takes. For a removal someone asked for, the hub holds a child's removal
    /// while its machine is offline. An unattended removal tries again on its
    /// next round instead, so its rounds pile up no removals.
    pub cause: EventCause,
}

impl Hub {
    /// Remove the spaces directly below the space `id` that other machines
    /// run as `below` asks, returning their names; one that cannot go, or
    /// that `below` does not take, refuses the removal of `id`. While the
    /// hub cannot be asked, none are known, and they stay.
    pub async fn remove_children_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        below: BelowElsewhere<'_>,
    ) -> Result<Vec<SpaceName>> {
        self.remove_below(daemon, id, &below).await
    }

    /// Remove the spaces directly below the space `id` that other machines
    /// run or the hub's pool keeps, as `below` asks. No machine runs a
    /// pooled space to remove the spaces below it with it, so those go
    /// first, deepest first.
    fn remove_below<'a>(
        &'a self,
        daemon: &'a dyn Daemon,
        id: &'a SpaceId,
        below: &'a BelowElsewhere<'a>,
    ) -> BoxFuture<'a, Result<Vec<SpaceName>>> {
        Box::pin(async move {
            let mut removed = Vec::new();
            for (child, holder) in self.children_elsewhere(daemon, id).await? {
                let (name, child_id) = (&child.space.name, &child.space.id);
                if below
                    .confirmed
                    .is_some_and(|confirmed| !confirmed.contains(child_id))
                {
                    bail!(
                        "{name} ({child_id}), below it {holder}, was not confirmed; remove it first"
                    );
                }
                if matches!(holder, Holder::Pool) {
                    removed.extend(self.remove_below(daemon, child_id, below).await?);
                }
                self.remove_on(daemon, &holder, child_id, below)
                    .await
                    .map_err(|error| {
                        anyhow!("{name} ({child_id}) {holder} cannot go: {error:#}")
                    })?;
                removed.push(name.clone());
            }
            Ok(removed)
        })
    }

    /// The spaces below the space `id` on other machines, as a removal
    /// shows those it takes, deepest first.
    pub async fn descendants_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Vec<SpaceRef>> {
        let Some((machine, directory)) = self.directory_or_known(daemon).await? else {
            return Ok(Vec::new());
        };
        let mut found: Vec<&Listed> = Vec::new();
        let mut above = vec![id.clone()];
        while let Some(parent) = above.pop() {
            for listed in directory.tree_spaces() {
                let below = listed.space.parent.as_ref() == Some(&parent)
                    && !found.iter().any(|known| known.space.id == listed.space.id);
                if below {
                    above.push(listed.space.id.clone());
                    found.push(listed);
                }
            }
        }
        let elsewhere = found
            .into_iter()
            .filter(|listed| listed.away_from(&machine));
        Ok(elsewhere.rev().map(space_ref).collect())
    }

    /// The spaces directly below the space `id` that other machines run or
    /// the hub's pool keeps, each with what holds it, as the hub lists them,
    /// or as it last did while it cannot be asked.
    pub(crate) async fn children_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Vec<(Listed, Holder)>> {
        let Some((machine, directory)) = self.directory_or_known(daemon).await? else {
            return Ok(Vec::new());
        };
        Ok((directory.tree_spaces())
            .filter(|listed| listed.space.parent.as_ref() == Some(id) && listed.away_from(&machine))
            .filter_map(|listed| {
                let holder = match listed.space.pooled {
                    true => Holder::Pool,
                    false => Holder::Machine(Box::new(directory.machine(&listed.machine)?.clone())),
                };
                Some((listed.clone(), holder))
            })
            .collect())
    }

    /// Remove the space `id` where `holder` keeps it, as the user, as
    /// `below` asks: with its unsaved files once its checkpoint keeps them,
    /// the spaces below it that the removal confirmed, and the user's holds
    /// where it leaves them.
    async fn remove_on(
        &self,
        daemon: &dyn Daemon,
        holder: &Holder,
        id: &SpaceId,
        below: &BelowElsewhere<'_>,
    ) -> Result<()> {
        // Its unsaved files go only once its checkpoint keeps them, as a
        // child's here do.
        let unsaved = UnsavedWork::Confirmed {
            files: true,
            detached_head: None,
            files_restorable: true,
            children: below.confirmed.map(<[SpaceId]>::to_vec),
        };
        let method = Operation::Removal(RemovalMethod::RemoveSpace {
            space: SpaceSelector::id(id),
            unsaved,
            keep_user_holds: below.refuse_holds,
            above: Some(below.cause),
        });
        let request = Forwarded {
            caller: Vouched::User,
            method: serde_json::to_value(method)?,
            summary: format!("the removal of space {id} with the space above it"),
            space: Some(id.clone()),
            unheard: false,
        };
        let frames = match holder {
            Holder::Machine(machine) => {
                (self.removed_on_machine(daemon, machine, request, below.cause)).await?
            }
            Holder::Pool => self.removed_from_pool(daemon, id, request).await?,
        };
        for frame in frames {
            let response: Response = serde_json::from_value(frame)?;
            if let Body::Error { message, .. } = response.body {
                bail!("{message}");
            }
        }
        Ok(())
    }
}

impl Hub {
    /// The frames of the removal `request` that `machine` answers, which a
    /// removal of `cause` that someone asked for has the hub hold while
    /// the machine is offline.
    async fn removed_on_machine(
        &self,
        daemon: &dyn Daemon,
        machine: &Member,
        request: Forwarded,
        cause: EventCause,
    ) -> Result<Vec<serde_json::Value>> {
        let delivery = match cause {
            EventCause::Manual => Delivery::Queued,
            _ => Delivery::Now,
        };
        match self
            .send_forwarded(daemon, machine, request, delivery)
            .await?
        {
            Reply::Answered(answered) => Ok(answered.frames),
            Reply::Queued(_) => bail!(
                "machine {} is offline, so the hub holds its removal until it connects",
                machine.name
            ),
            reply => bail!("the hub answered with an unexpected {reply:?}"),
        }
    }

    /// The frames of the removal `request` of the pooled space `id`, which
    /// the hub answers from its pool's record.
    async fn removed_from_pool(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        request: Forwarded,
    ) -> Result<Vec<serde_json::Value>> {
        let space = SpaceSelector::id(id);
        match self.forward_routed(daemon, &space, request).await {
            Some(Ok(Elsewhere::Answered(frames))) => Ok(frames),
            Some(Ok(_)) => bail!("the hub answered the removal of a pooled space unexpectedly"),
            Some(Err(error)) => Err(error),
            None => bail!("the hub could not be asked to take it out of its pool"),
        }
    }
}

/// What keeps a space below another that goes on away from this machine.
pub(crate) enum Holder {
    /// The machine that runs it.
    Machine(Box<Member>),
    /// The hub's pool, where it waits for a machine to claim it.
    Pool,
}

impl std::fmt::Display for Holder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Machine(machine) => write!(f, "on machine {}", machine.name),
            Self::Pool => f.write_str("in the hub's pool"),
        }
    }
}

/// How a removal names `listed`, a space on another machine.
pub(crate) fn space_ref(listed: &Listed) -> SpaceRef {
    SpaceRef {
        id: listed.space.id.clone(),
        name: listed.space.name.clone(),
        worktree: listed.space.worktree.clone(),
    }
}

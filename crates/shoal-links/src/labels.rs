mod proposals;

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use shoal_daemon_base::callers::Caller;
use shoal_forge::{
    conventions::labels::{
        LabelRequests, change::LabelChangeRequests, deletion::LabelDeletionRequests,
    },
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    conventions::labels::{Label, LabelRefusal},
};
use shoal_protocol::{
    approvals::ProposedLabelChange,
    config::permissions::{Acting, PermissionKey, Permissions},
    links::label::{
        Changed, DeletionStep, LabelChange, LabelDeletion, LabelOutcome, PlannedDeletion,
    },
    protocol::RepoTarget,
};

use crate::{
    Links,
    actions::{Proposer, proposer},
    daemon::Daemon,
    place::{Access, Place},
    space::LinkSpace,
    target::ForgeTarget,
};

impl Links {
    pub async fn change_label(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        change: LabelChange,
        caller: &Caller,
    ) -> Result<LabelOutcome> {
        let changing = self.changing_labels(daemon, target, caller).await?;
        let forge = changing.target.forge()?;
        if changing.acting == Acting::Direct {
            let label = apply(forge, &changing.account, &change).await?;
            return Ok(LabelOutcome::Changed(Changed { label }));
        }
        let (space, proposer) = changing.proposer(daemon, caller).await?;
        let proposed =
            self.propose_label(daemon, space, forge, &changing.account, change, proposer);
        Ok(LabelOutcome::Proposed(proposed.await?))
    }

    pub async fn delete_label(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        step: DeletionStep,
        caller: &Caller,
    ) -> Result<LabelDeletion> {
        let changing = self.changing_labels(daemon, target, caller).await?;
        let forge = changing.target.forge()?;
        let account = &changing.account;
        if changing.acting != Acting::Direct {
            let plan = forge.plan_label_deletion(account, step.name()).await?;
            let (space, proposer) = changing.proposer(daemon, caller).await?;
            let change = ProposedLabelChange::Delete(plan);
            let proposed = self.record_label_proposal(daemon, space, forge, change, None, proposer);
            return Ok(LabelDeletion::Proposed(proposed.await?));
        }
        let repository = forge.repository_url();
        Ok(match step {
            DeletionStep::Plan { name } => {
                let plan = forge.plan_label_deletion(account, &name).await?;
                LabelDeletion::Planned(PlannedDeletion { repository, plan })
            }
            DeletionStep::Confirm { plan } => {
                let deleted = forge.delete_label(account, plan.clone()).await;
                deleted.map_err(unconfirmed)?;
                LabelDeletion::Deleted(PlannedDeletion { repository, plan })
            }
        })
    }

    async fn changing_labels(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        caller: &Caller,
    ) -> Result<Changing> {
        let target = (self.forge_target(daemon, target, None, Access::Change, caller)).await?;
        let account = self.target_account(&target, Access::Change, caller);
        let repository = target.own_place().map(Place::repository_id);
        let permissions = daemon.permissions().caller_permissions(caller, repository);
        let acting = labels_acting(&permissions.await?)?;
        Ok(Changing {
            target,
            account,
            acting,
        })
    }
}

struct Changing {
    target: ForgeTarget,
    account: Account,
    acting: Acting,
}

impl Changing {
    async fn proposer(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<(&LinkSpace, Proposer)> {
        let space = (self.target.own_place().and_then(Place::space))
            .context("only a space proposes a label change")?;
        Ok((space, proposer(daemon, caller).await))
    }
}

/// A refusal comes before any write, so the label stays.
fn unconfirmed(error: anyhow::Error) -> anyhow::Error {
    match error.downcast_ref::<LabelRefusal>() {
        Some(refusal) => anyhow::anyhow!("{refusal}, so Shoal deleted nothing"),
        None => error,
    }
}

fn labels_acting(permissions: &Permissions) -> Result<Acting> {
    let labels = permissions.labels;
    if labels.value == Acting::Deny {
        bail!(
            "agents here cannot change the repository's labels: {}",
            labels.cited(PermissionKey::Labels.as_str())
        );
    }
    Ok(labels.value)
}

async fn apply(forge: &ForgeRepo, account: &Account, change: &LabelChange) -> Result<Label> {
    let changed = match change {
        LabelChange::Create(new) => forge.create_label(account, new).await?,
        LabelChange::Edit { name, edit } => {
            let target = forge.label_target(account, name).await?;
            forge.edit_label(account, &target, edit).await?
        }
    };
    Ok(changed.label)
}

#[cfg(test)]
mod tests;

use std::sync::Arc;

use anyhow::{Context, Result, anyhow, ensure};
use shoal_daemon_base::alerts::AlertKind;
use shoal_forge::{
    conventions::labels::{change::LabelChangeRequests, deletion::LabelDeletionRequests},
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    conventions::labels::{Label, LabelRefusal, deletion::DeletionPlan},
};
use shoal_protocol::{
    approvals::{
        ApprovalRequest, DecisionStatus, LabelSpecification, ProposalDecision, ProposedLabelChange,
        Specification, Target,
    },
    links::{Proposed, label::LabelChange},
    time::UnixTime,
};

use crate::{
    Links,
    actions::Proposer,
    daemon::{Daemon, ProposalKind},
    proposals::proposal,
    space::LinkSpace,
};

impl Links {
    pub(super) async fn propose_label(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        forge: &ForgeRepo,
        account: &Account,
        change: LabelChange,
        proposer: Proposer,
    ) -> Result<Proposed> {
        let (change, result) = match change {
            LabelChange::Create(new) => {
                let result = forge.planned_label(account, &new).await?;
                (ProposedLabelChange::Create(new), result)
            }
            LabelChange::Edit { name, edit } => {
                let (current, result) = forge.planned_edit(account, &name, &edit).await?;
                (ProposedLabelChange::Edit { current, edit }, result)
            }
        };
        (self.record_label_proposal(daemon, space, forge, change, Some(result), proposer)).await
    }

    pub(super) async fn record_label_proposal(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        forge: &ForgeRepo,
        change: ProposedLabelChange,
        result: Option<Label>,
        proposer: Proposer,
    ) -> Result<Proposed> {
        let name = change.target_name().to_owned();
        let specification = Specification::Label(LabelSpecification {
            repository: forge.repository_url(),
            change,
            result,
            agent: proposer.agent,
        });
        let request = proposal(&space.id, Target::LabelChange, &name, specification);
        let files = self.gates.lock_proposal_files().await;
        self.record_proposal(daemon, request, ProposalKind::Label, files)
            .await
    }

    pub(crate) async fn approve_label_proposal(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        mut request: ApprovalRequest,
        space: Option<&LinkSpace>,
        decision: &ProposalDecision,
    ) -> Result<(ApprovalRequest, String)> {
        let (forge, account) = (self.proposer_forge_account(daemon, &request, space)).await?;
        let proposed = (request.proposed_label().cloned()).context("the proposal has no label")?;
        ensure!(
            forge.repository_url() == proposed.repository,
            "approval request {} changes a label of {}, and its space now acts in {}; deny it",
            request.number.approval(),
            proposed.repository,
            forge.repository_url()
        );
        ensure!(
            !(matches!(proposed.change, ProposedLabelChange::Delete(_)) && decision.edits_label()),
            "approval request {} deletes a label, which takes no name, color or description; approve or deny it as proposed",
            request.number.approval()
        );
        (self.store_edits(daemon, &forge, &account, &mut request, &proposed, decision)).await?;
        let change = &(request.proposed_label())
            .context("the proposal has no label")?
            .change;
        let made = match make(&forge, &account, change).await {
            Ok(made) => made,
            Err(error) => return Err(self.refuse_label(daemon, &request, &proposed, error).await),
        };
        let message = approved_message(&request, decision, &made);
        if let Specification::Label(proposed) = &mut request.specification {
            proposed.result = made.into_label();
        }
        request.status = DecisionStatus::Approved;
        request.decided_at = Some(UnixTime::now());
        Ok((request, message))
    }

    /// Storing before the write lets a retry after a write whose decision
    /// went unrecorded make the same change. An edit the forge refuses
    /// leaves the stored request as it was.
    async fn store_edits(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        forge: &ForgeRepo,
        account: &Account,
        request: &mut ApprovalRequest,
        proposed: &LabelSpecification,
        decision: &ProposalDecision,
    ) -> Result<()> {
        if !decision.edits_label() {
            return Ok(());
        }
        request.edit(decision);
        let Specification::Label(edited) = &mut request.specification else {
            anyhow::bail!("the proposal has no label");
        };
        match planned(forge, account, &edited.change).await {
            Ok(result) => edited.result = result,
            Err(error) if !is_refusal(&error) => return Err(error),
            Err(error) => {
                if made_already(forge, account, &edited.change)
                    .await?
                    .is_none()
                {
                    return Err(self.refuse_label(daemon, request, proposed, error).await);
                }
                return Ok(());
            }
        }
        self.save_proposal(request.clone()).await
    }

    async fn refuse_label(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
        proposed: &LabelSpecification,
        error: anyhow::Error,
    ) -> anyhow::Error {
        let Some(refusal) = (error.downcast_ref::<LabelRefusal>())
            .filter(|refusal| outdates(&proposed.change, refusal))
        else {
            return error;
        };
        if let Err(retiring) = self.retire_approval(request.key.clone()).await {
            return retiring;
        }
        let number = request.number.approval();
        let command = match proposed.change {
            ProposedLabelChange::Create(_) => "create",
            ProposedLabelChange::Edit { .. } => "edit",
            ProposedLabelChange::Delete(_) => "rm",
        };
        let message = format!(
            "Approval {number} to {} is outdated: {refusal}. Run shoal label {command} again to propose the change for the labels as they are now.",
            request.subject()
        );
        (daemon.alerts())
            .tell_space(&request.space_id, AlertKind::ApprovalDecided, message)
            .await;
        anyhow!(
            "approval request {number} is outdated: {refusal}; the agent was told to propose it again"
        )
    }
}

#[derive(Debug)]
enum Made {
    Label(Label),
    Deleted(DeletionPlan),
}

impl Made {
    fn into_label(self) -> Option<Label> {
        match self {
            Self::Label(label) => Some(label),
            Self::Deleted(_) => None,
        }
    }
}

/// An earlier approval may have written the change before its decision was
/// stored, so a refused write counts as made where the forge already has
/// the label as the change leaves it.
async fn make(forge: &ForgeRepo, account: &Account, change: &ProposedLabelChange) -> Result<Made> {
    let written = match change {
        ProposedLabelChange::Create(new) => forge.create_label(account, new).await,
        ProposedLabelChange::Edit { current, edit } => {
            forge.edit_label(account, current, edit).await
        }
        ProposedLabelChange::Delete(plan) => {
            forge.delete_label(account, plan.clone()).await?;
            return Ok(Made::Deleted(plan.clone()));
        }
    };
    match written {
        Ok(written) => Ok(Made::Label(written.label)),
        Err(error) if is_refusal(&error) => match made_already(forge, account, change).await? {
            Some(label) => Ok(Made::Label(label)),
            None => Err(error),
        },
        Err(error) => Err(error),
    }
}

async fn planned(
    forge: &ForgeRepo,
    account: &Account,
    change: &ProposedLabelChange,
) -> Result<Option<Label>> {
    match change {
        ProposedLabelChange::Create(new) => forge.planned_label(account, new).await.map(Some),
        ProposedLabelChange::Edit { current, edit } => forge
            .planned_edit_of(account, current, edit)
            .await
            .map(Some),
        ProposedLabelChange::Delete(_) => Ok(None),
    }
}

/// A deletion is never found made, since another deletion of the label
/// might have removed it.
async fn made_already(
    forge: &ForgeRepo,
    account: &Account,
    change: &ProposedLabelChange,
) -> Result<Option<Label>> {
    match change {
        ProposedLabelChange::Create(new) => forge.created_already(account, new).await,
        ProposedLabelChange::Edit { current, edit } => {
            forge.edited_already(account, current, edit).await
        }
        ProposedLabelChange::Delete(_) => Ok(None),
    }
}

fn is_refusal(error: &anyhow::Error) -> bool {
    error.downcast_ref::<LabelRefusal>().is_some()
}

/// A name only the approver chose leaves the proposal current.
fn outdates(proposed: &ProposedLabelChange, refusal: &LabelRefusal) -> bool {
    match refusal {
        LabelRefusal::Changed { .. }
        | LabelRefusal::PlanOutdated { .. }
        | LabelRefusal::UsesChanged { .. } => true,
        LabelRefusal::Taken { name, .. } => proposed.new_name() == Some(name),
        _ => false,
    }
}

fn approved_message(request: &ApprovalRequest, decision: &ProposalDecision, made: &Made) -> String {
    let adjusted = match *decision == ProposalDecision::default() {
        true => "",
        false => " with the approver's changes",
    };
    let outcome = match made {
        Made::Label(label) => format!("The repository's label is now {}.", label.described()),
        Made::Deleted(plan) => format!(
            "Shoal deleted label {}, which was on {}. Closed issues and PRs lost it too.",
            plan.label.label.name, plan.uses
        ),
    };
    format!(
        "Approval {} to {} was approved{adjusted}. {outcome}",
        request.number.approval(),
        request.subject(),
    )
}

#[cfg(test)]
mod tests;

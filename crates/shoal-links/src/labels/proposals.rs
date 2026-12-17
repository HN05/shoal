//! Label changes a space proposes, and making an approved one.
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, ensure};
use shoal_daemon_base::alerts::AlertKind;
use shoal_forge::{conventions::labels::change::LabelChangeRequests, transport::account::Account};
use shoal_forge_types::{
    ForgeRepo,
    conventions::labels::{Label, LabelRefusal},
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
    /// Record `change` for approval instead of making it, once `forge`
    /// shows that it could make it now.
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

    /// Make the approved change with the approver's `decision` as the agent
    /// account, while the forge has the label as the proposal read it and
    /// no other label holds the proposed name. Otherwise the request is
    /// outdated and its agent told to propose the change again.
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
        (self.store_edits(daemon, &forge, &account, &mut request, &proposed, decision)).await?;
        let change = &(request.proposed_label())
            .context("the proposal has no label")?
            .change;
        let label = match make(&forge, &account, change).await {
            Ok(label) => label,
            Err(error) => return Err(self.refuse_label(daemon, &request, &proposed, error).await),
        };
        let message = approved_message(&request, decision, &label);
        if let Specification::Label(proposed) = &mut request.specification {
            proposed.result = label;
        }
        request.status = DecisionStatus::Approved;
        request.decided_at = Some(UnixTime::now());
        Ok((request, message))
    }

    /// Edit `request` by the approver's `decision` and store it with the
    /// label the edited change makes, once the forge shows that it could
    /// make it now. Storing before the write lets a retry after a write
    /// whose decision went unrecorded make the same change. An edit the
    /// forge refuses leaves the stored request as it was.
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

    /// The error that refuses the approval of `request` for `error`, after
    /// outdating the request and telling its agent when the forge's labels
    /// changed since the agent `proposed` it.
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

/// Make `change` as `account`. A refused write finds the change made when
/// the forge already has the label as the change leaves it, since an
/// earlier approval may have written it before its decision was stored.
async fn make(forge: &ForgeRepo, account: &Account, change: &ProposedLabelChange) -> Result<Label> {
    let written = match change {
        ProposedLabelChange::Create(new) => forge.create_label(account, new).await,
        ProposedLabelChange::Edit { current, edit } => {
            forge.edit_label(account, current, edit).await
        }
    };
    match written {
        Ok(written) => Ok(written.label),
        Err(error) if is_refusal(&error) => {
            made_already(forge, account, change).await?.ok_or(error)
        }
        Err(error) => Err(error),
    }
}

/// The label `change` makes, refusing what making it now would refuse.
async fn planned(
    forge: &ForgeRepo,
    account: &Account,
    change: &ProposedLabelChange,
) -> Result<Label> {
    match change {
        ProposedLabelChange::Create(new) => forge.planned_label(account, new).await,
        ProposedLabelChange::Edit { current, edit } => {
            forge.planned_edit_of(account, current, edit).await
        }
    }
}

/// The repository's label as `change` leaves it, where the forge has it so.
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
    }
}

fn is_refusal(error: &anyhow::Error) -> bool {
    error.downcast_ref::<LabelRefusal>().is_some()
}

/// Whether `refusal` shows the forge's labels changed since `proposed` was
/// made: its label changed or went, or another label took the name it
/// proposed. A name only the approver chose leaves the proposal current.
fn outdates(proposed: &ProposedLabelChange, refusal: &LabelRefusal) -> bool {
    match refusal {
        LabelRefusal::Changed { .. } => true,
        LabelRefusal::Taken { name, .. } => name == proposed.new_name(),
        _ => false,
    }
}

fn approved_message(
    request: &ApprovalRequest,
    decision: &ProposalDecision,
    label: &Label,
) -> String {
    let adjusted = match *decision == ProposalDecision::default() {
        true => "",
        false => " with the approver's changes",
    };
    format!(
        "Approval {} to {} was approved{adjusted}. The repository's label is now {}.",
        request.number.approval(),
        request.subject(),
        label.described(),
    )
}

#[cfg(test)]
mod tests;

//! Which requests influence the agent of the space they name, as
//! `docs/design/reviews.md` says under Influence: every request group
//! declares it with no default arm, so a new method decides it.
use anyhow::Result;
use shoal_daemon_base::callers::reach::Need;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::protocol::{
    AgentMethod, AlertMethod, AlertTarget, ConversionMethod, LaunchMethod, Operation, ThreadMethod,
    WorkspaceMethod,
};
use shoal_protocol::reviews::InfluenceKind;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::{Thread, ThreadNumber};

use super::super::{Manager, scope::Caller};

/// A request that may influence the agent of a space it names.
pub(super) trait Influencing {
    /// The space whose agent the request influences, and how; none for a
    /// request that names no other space's agent or only acts on its
    /// lifecycle. A post in a thread names its thread, so its handler
    /// decides it.
    fn influence(&self) -> Option<Influenced<'_>>;
}

/// The space whose agent a request influences, how, and the space the
/// request acts as when a process without a token names one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Influenced<'a> {
    pub space: &'a SpaceSelector,
    pub kind: InfluenceKind,
    pub from: Option<&'a SpaceSelector>,
}

impl<'a> Influenced<'a> {
    fn of(space: &'a SpaceSelector, kind: InfluenceKind) -> Self {
        Self {
            space,
            kind,
            from: None,
        }
    }

    fn acting_as(self, from: &'a Option<SpaceSelector>) -> Self {
        Self {
            from: from.as_ref(),
            ..self
        }
    }
}

impl Influencing for Operation {
    fn influence(&self) -> Option<Influenced<'_>> {
        match self {
            Self::Alert(method) => method.influence(),
            Self::Thread(method) => method.influence(),
            Self::Launch(method) => method.influence(),
            Self::Agent(method) => method.influence(),
            Self::Conversion(method) => method.influence(),
            // A chat's agent moves into the worktree it adds.
            Self::Workspace(WorkspaceMethod::AddWorktree {
                space: Some(space), ..
            }) => Some(Influenced::of(space, InfluenceKind::Conversion)),
            Self::Daemon(_)
            | Self::Repository(_)
            | Self::Workspace(_)
            | Self::Space(_)
            | Self::Place(_)
            | Self::Permission(_)
            | Self::Config(_)
            | Self::Diff(_)
            | Self::Merging(_)
            | Self::Removal(_)
            | Self::Recovery(_)
            | Self::Execution(_)
            | Self::Assignment(_)
            | Self::Chat(_)
            | Self::Queue(_)
            | Self::Overview(_)
            | Self::Demo(_)
            | Self::File(_)
            | Self::Item(_)
            | Self::Ci(_)
            | Self::Branch(_)
            | Self::Operations(_)
            | Self::Edit(_)
            | Self::Review(_)
            | Self::Approval(_)
            | Self::Port(_)
            | Self::Secret(_)
            | Self::Resource(_)
            | Self::Simulator(_)
            | Self::Container(_)
            | Self::Subscription(_)
            | Self::Trigger(_)
            | Self::Watch(_)
            | Self::Hub(_)
            | Self::App(_)
            | Self::Machine(_)
            | Self::Device(_) => None,
        }
    }
}

/// A message down to one space influences its agent. One to a set's
/// members names several, so its handler records it on each it reached.
impl Influencing for AlertMethod {
    fn influence(&self) -> Option<Influenced<'_>> {
        match self {
            Self::SendAlert {
                to: AlertTarget::Space { space },
                from,
                ..
            } => Some(Influenced::of(space, InfluenceKind::Message).acting_as(from)),
            Self::SendAlert {
                to: AlertTarget::Up | AlertTarget::Spaces { .. },
                ..
            }
            | Self::ListAlerts { .. }
            | Self::AlertInChat { .. }
            | Self::SendCopy { .. }
            | Self::WithdrawCopy { .. }
            | Self::ReturnCopy { .. }
            | Self::WithdrawAlert { .. }
            | Self::MarkAlertsRead { .. }
            | Self::ClearAlerts
            | Self::WatchAlerts { .. } => None,
        }
    }
}

/// A thread opened with a space, or forwarded to it, is a message to its
/// agent, since its findings are the only threads a reviewer's review
/// opens. An invite names several spaces, so its handler records it.
impl Influencing for ThreadMethod {
    fn influence(&self) -> Option<Influenced<'_>> {
        match self {
            Self::OpenThread {
                to: Some(to), from, ..
            }
            | Self::ForwardThread {
                to: Some(to), from, ..
            } => Some(Influenced::of(to, InfluenceKind::Message).acting_as(from)),
            Self::OpenThread { to: None, .. }
            | Self::ForwardThread { to: None, .. }
            | Self::InviteToThread { .. }
            | Self::OpenComment { .. }
            | Self::Post { .. }
            | Self::AmendPost { .. }
            | Self::ReactToPost { .. }
            | Self::PostInChat { .. }
            | Self::RepliedInChat { .. }
            | Self::HoldThread { .. }
            | Self::ReleaseThread { .. }
            | Self::ResolveThread { .. }
            | Self::ListThreads { .. }
            | Self::ShowThread { .. }
            | Self::AnsweredOffer { .. }
            | Self::LinkThread { .. }
            | Self::UnlinkThread { .. }
            | Self::SwitchThread { .. }
            | Self::CurrentThread { .. }
            | Self::AddEdits { .. }
            | Self::RemoveEdits { .. }
            | Self::AwaitPost { .. } => None,
        }
    }
}

impl Influencing for LaunchMethod {
    fn influence(&self) -> Option<Influenced<'_>> {
        match self {
            Self::Launch { launch } => {
                tasked_space(launch).map(|in_space| Influenced::of(in_space, InfluenceKind::Task))
            }
            Self::Settle { .. } | Self::LaunchModes { .. } | Self::ReceiveSession { .. } => None,
        }
    }
}

/// The existing space `launch` starts an agent in, when the start tells it
/// something of its own: a task, a prompt, a fork of a session, a mode or
/// permissions. A start that only starts the space's agent again acts on
/// its lifecycle.
fn tasked_space(launch: &Launch) -> Option<&SpaceSelector> {
    let Some(SpaceChoice::Space(space)) = &launch.in_workspace else {
        return None;
    };
    let tells = !launch.task.is_empty()
        || launch.prompt.is_some()
        || launch.fork.is_some()
        || launch.fork_from.is_some()
        || launch.mode.is_some()
        || !launch.permissions.is_empty();
    tells.then_some(space)
}

/// A restart changes what the agent does by giving it a task, clearing its
/// conversation or changing its permissions, a resume only by the last.
impl Influencing for AgentMethod {
    fn influence(&self) -> Option<Influenced<'_>> {
        let permissions =
            |space, change: bool| change.then(|| Influenced::of(space, InfluenceKind::Permissions));
        match self {
            Self::RestartAgent { space, restart, .. } if restart.brief().is_some() => {
                Some(Influenced::of(space, InfluenceKind::Task))
            }
            Self::RestartAgent { space, restart, .. } => permissions(
                space,
                restart.change.as_ref().is_some_and(|c| !c.is_empty()),
            ),
            Self::ResumeAgent { space, resume } => {
                permissions(space, resume.change.as_ref().is_some_and(|c| !c.is_empty()))
            }
            Self::SetAgentState { .. }
            | Self::SetProgress { .. }
            | Self::Progress { .. }
            | Self::Sleep { .. }
            | Self::StartWokenTurn { .. }
            | Self::ReportTurnFailure { .. }
            | Self::ReportSubagent { .. }
            | Self::ReportSubagentRequest { .. }
            | Self::ReportWakeEnd { .. }
            | Self::ReportProxyRetry { .. }
            | Self::ReportUpstreamReset { .. }
            | Self::ReportUpstreamLimit { .. }
            | Self::ReportUpstreamAnswered { .. }
            | Self::ReportJobContainers { .. }
            | Self::ReportInput { .. }
            | Self::ReportTyping { .. }
            | Self::ReportAttach { .. }
            | Self::AwaitAgentWake { .. }
            | Self::ListAgents
            | Self::SpaceAgents { .. }
            | Self::CheckInterrupt { .. }
            | Self::InterruptTurns { .. }
            | Self::CancelRestart { .. }
            | Self::AgentSession { .. }
            | Self::AgentUpdates { .. }
            | Self::WaitAgentUpdates { .. }
            | Self::UpdatesWaiting { .. }
            | Self::GitCredential { .. }
            | Self::AcknowledgePrUpdates { .. } => None,
        }
    }
}

/// Every conversion restarts the agent with new instructions.
impl Influencing for ConversionMethod {
    fn influence(&self) -> Option<Influenced<'_>> {
        match self {
            Self::Convert { space, .. } => Some(Influenced::of(space, InfluenceKind::Conversion)),
        }
    }
}

/// Record that `caller`'s post in the thread `number` influences the agent
/// of each other space it reaches. A thread the caller cannot read is left
/// to the post, which is refused.
pub(super) async fn record_post(
    manager: &Manager,
    caller: &Caller,
    number: ThreadNumber,
) -> Result<()> {
    let Ok(thread) = manager.coordination.thread(manager, caller, number).await else {
        return Ok(());
    };
    let recipients = manager.coordination.recipients(thread.id).await?;
    let reviewer = finding_reviewer(manager, &thread).await;
    for space in influenced(&recipients, reviewer.as_ref()) {
        (manager.reviews)
            .record_influence_on(caller, space, InfluenceKind::Message)
            .await?;
    }
    Ok(())
}

/// The reviewer whose review raised `thread`, none for a thread that is no
/// finding or a review the user or a space wrote. A forward may have
/// passed the finding's opener role on, so its review names the reviewer,
/// and the opener only stands in for a review this machine cannot read.
async fn finding_reviewer(manager: &Manager, thread: &Thread) -> Option<SpaceId> {
    let finding = thread.finding.as_ref()?;
    let review = match finding.review {
        Some(id) => manager.reviews.review(manager, id).await.ok(),
        None => None,
    };
    let read = review.map(|review| review.reviewer().map(|space| space.id.clone()));
    exempt(read, thread.opener_id())
}

/// The reviewer a finding's posts leave uninfluenced: the one its review
/// names when this machine reads the review, `read`, none for a review
/// without a reviewer, else the finding's `opener`.
fn exempt(read: Option<Option<SpaceId>>, opener: Option<&SpaceId>) -> Option<SpaceId> {
    match read {
        Some(reviewer) => reviewer,
        None => opener.cloned(),
    }
}

/// The spaces among `recipients` of a post whose agents the post
/// influences: all but `reviewer`, the reviewer of a finding, whose posts
/// there discuss its own review.
fn influenced<'a>(recipients: &'a [SpaceId], reviewer: Option<&SpaceId>) -> Vec<&'a SpaceId> {
    (recipients.iter())
        .filter(|space| Some(*space) != reviewer)
        .collect()
}

/// Record that `caller`'s invite of `spaces` into the thread `number`
/// influences their agents, and, as a post, those of the spaces in it.
pub(super) async fn record_invite(
    manager: &Manager,
    caller: &Caller,
    number: ThreadNumber,
    spaces: &[SpaceSelector],
) -> Result<()> {
    record_post(manager, caller, number).await?;
    for space in spaces {
        (manager.reviews)
            .record_influence(manager, caller, space, InfluenceKind::Message)
            .await?;
    }
    Ok(())
}

/// A message to a set's `members` influences the agent of each that the
/// sending of it does not refuse for the caller's scope, recorded before it
/// goes out, as any influence is.
pub(super) async fn record_set_message(
    manager: &Manager,
    caller: &Caller,
    members: &[SpaceSelector],
) -> Result<()> {
    for member in members {
        let reached = (manager.coordination).reached_space(manager, caller, member, Need::Below);
        if reached.await.is_err() {
            continue;
        }
        (manager.reviews)
            .record_influence(manager, caller, member, InfluenceKind::Message)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;

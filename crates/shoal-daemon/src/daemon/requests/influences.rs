//! Which requests influence the agent of the space they name, as
//! `docs/design/reviews.md` says under Influence: every request group
//! declares it with no default arm, so a new method decides it.
use anyhow::Result;
use shoal_protocol::alerts::Reached;
use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::protocol::{
    AgentMethod, AlertMethod, AlertTarget, ConversionMethod, LaunchMethod, Operation, ThreadMethod,
};
use shoal_protocol::reviews::InfluenceKind;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::ThreadNumber;

use super::super::{Manager, scope::Caller};

/// A request that may influence the agent of a space it names.
pub(super) trait Influencing {
    /// The space whose agent the request influences, and how; none for a
    /// request that names no other space's agent or only acts on its
    /// lifecycle. A post in a thread names its thread, so its handler
    /// decides it.
    fn influence(&self) -> Option<(&SpaceSelector, InfluenceKind)>;
}

impl Influencing for Operation {
    fn influence(&self) -> Option<(&SpaceSelector, InfluenceKind)> {
        match self {
            Self::Alert(method) => method.influence(),
            Self::Thread(method) => method.influence(),
            Self::Launch(method) => method.influence(),
            Self::Agent(method) => method.influence(),
            Self::Conversion(method) => method.influence(),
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
            | Self::Hold(_)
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
            | Self::Hub(_)
            | Self::App(_)
            | Self::Machine(_) => None,
        }
    }
}

/// A message down to one space influences its agent. One to every space
/// below names none, so its handler records what it reached.
impl Influencing for AlertMethod {
    fn influence(&self) -> Option<(&SpaceSelector, InfluenceKind)> {
        match self {
            Self::SendAlert {
                to: AlertTarget::Space { space },
                ..
            } => Some((space, InfluenceKind::Message)),
            Self::SendAlert {
                to: AlertTarget::Up | AlertTarget::All { .. },
                ..
            }
            | Self::ListAlerts { .. }
            | Self::AlertInChat { .. }
            | Self::WithdrawAlert { .. }
            | Self::MarkAlertsRead { .. }
            | Self::ClearAlerts
            | Self::WatchAlerts { .. } => None,
        }
    }
}

/// A thread opened with a space, or forwarded to it, is a message to its
/// agent, since its findings are the only threads a reviewer's review
/// opens.
impl Influencing for ThreadMethod {
    fn influence(&self) -> Option<(&SpaceSelector, InfluenceKind)> {
        match self {
            Self::OpenThread { to: Some(to), .. } | Self::ForwardThread { to: Some(to), .. } => {
                Some((to, InfluenceKind::Message))
            }
            Self::OpenThread { to: None, .. }
            | Self::ForwardThread { to: None, .. }
            | Self::OpenComment { .. }
            | Self::CloseOpened { .. }
            | Self::ReopenOpened { .. }
            | Self::Post { .. }
            | Self::PostInChat { .. }
            | Self::RepliedInChat { .. }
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
    fn influence(&self) -> Option<(&SpaceSelector, InfluenceKind)> {
        match self {
            Self::Launch { launch } => {
                tasked_space(launch).map(|in_space| (in_space, InfluenceKind::Task))
            }
            Self::Settle { .. }
            | Self::LaunchModes { .. }
            | Self::ReceiveSession { .. }
            | Self::Entering { .. } => None,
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

/// A restart or a resume changes what the agent does only by changing its
/// permissions.
impl Influencing for AgentMethod {
    fn influence(&self) -> Option<(&SpaceSelector, InfluenceKind)> {
        let permissions =
            |space, change: bool| change.then_some((space, InfluenceKind::Permissions));
        match self {
            Self::RestartAgent { space, restart } => permissions(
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
    fn influence(&self) -> Option<(&SpaceSelector, InfluenceKind)> {
        match self {
            Self::ConvertToWorkspace { chat: space, .. }
            | Self::ConvertToChat {
                workspace: space, ..
            }
            | Self::ConvertAgent { space, .. } => Some((space, InfluenceKind::Conversion)),
        }
    }
}

/// Record that `caller` messaged each space a message to every agent
/// below `reached`, since such a message names none of them.
pub(super) async fn record_reached(
    manager: &Manager,
    caller: &Caller,
    reached: &Reached,
) -> Result<()> {
    let spaces = [&reached.now, &reached.on_start, &reached.without_agent];
    for space in spaces.into_iter().flatten() {
        (manager.reviews)
            .record_influence_on(caller, &space.space.id, InfluenceKind::Message)
            .await?;
    }
    Ok(())
}

/// Record that `caller`'s post in the thread `number` influences the agent
/// of each other space in it, unless the thread is a finding, whose posts
/// discuss the review. A thread the caller cannot read is left to the post,
/// which is refused.
pub(super) async fn record_post(
    manager: &Manager,
    caller: &Caller,
    number: ThreadNumber,
) -> Result<()> {
    let Ok(thread) = manager.coordination.thread(manager, caller, number).await else {
        return Ok(());
    };
    if thread.finding.is_some() {
        return Ok(());
    }
    let holder = thread.holder.space().map(|space| &space.id);
    let opener = thread.opener_space.as_ref().map(|space| &space.id);
    for space in [opener, holder].into_iter().flatten() {
        (manager.reviews)
            .record_influence_on(caller, space, InfluenceKind::Message)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;

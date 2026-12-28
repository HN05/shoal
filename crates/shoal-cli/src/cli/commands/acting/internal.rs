use crate::cli::{
    args::internal::{EnvArgs, InternalCommand},
    commands::environment,
    ui::Acting,
};

/// Only exporting a space's environment picks a space.
pub(super) fn acting(command: &InternalCommand) -> Option<Acting> {
    match command {
        InternalCommand::Env(EnvArgs { revoke, .. }) => {
            Some(environment::exporting(revoke.clone()))
        }
        InternalCommand::Events(_)
        | InternalCommand::MenuRows(_)
        | InternalCommand::MenuNext(_)
        | InternalCommand::StateVersion(_)
        | InternalCommand::ApprovalRows(_)
        | InternalCommand::ApprovalDecide(_)
        | InternalCommand::SpaceOverview(_)
        | InternalCommand::EntityDetails(_)
        | InternalCommand::ProxyReport(_)
        | InternalCommand::AgentState(_)
        | InternalCommand::TurnFailed(_)
        | InternalCommand::TurnInterrupted(_)
        | InternalCommand::Plan(_)
        | InternalCommand::Edit(_)
        | InternalCommand::CheckWrites(_)
        | InternalCommand::RefusedCall(_)
        | InternalCommand::Deliver(_)
        | InternalCommand::Wake(_)
        | InternalCommand::SubagentStart(_)
        | InternalCommand::Subagent(_)
        | InternalCommand::WorktreeCreate(_)
        | InternalCommand::WorktreeRemove(_)
        | InternalCommand::Merge(_)
        | InternalCommand::PlaceWatch(_)
        | InternalCommand::HerdrWatch(_)
        | InternalCommand::Detached(_)
        | InternalCommand::Runner(_)
        | InternalCommand::FollowRun(_)
        | InternalCommand::SecretTool(_)
        | InternalCommand::PushGate(_)
        | InternalCommand::GitCredential(_)
        | InternalCommand::Operation(_)
        | InternalCommand::Gateway(_)
        | InternalCommand::ImportMoved(_)
        | InternalCommand::PlaceSessions(_)
        | InternalCommand::Attach(_)
        | InternalCommand::ShowDemo(_)
        | InternalCommand::QueueStart(_)
        | InternalCommand::ResumeHere(_)
        | InternalCommand::Place(_)
        | InternalCommand::Session(_)
        | InternalCommand::Demo(_)
        | InternalCommand::PlaceDemo(_)
        | InternalCommand::Launch(_)
        | InternalCommand::TakeOver(_)
        | InternalCommand::CopyIgnored(_) => None,
    }
}

use super::{Verdict, workspace_error};
use crate::model::Space;
use crate::space_state::{Claim, Presence, SpaceState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionEvent {
    Mark { cleanup: bool },
    Undo,
}

impl CompletionEvent {
    pub fn judge(self, space: &Space, state: &SpaceState) -> Verdict {
        if self == Self::Undo && state.work.done.is_none() {
            return Verdict::Lacking(None);
        }
        match state.presence {
            Presence::Removing if space.worktree().is_none() => self.effects(state),
            Presence::Ready => self.effects(state),
            Presence::Moving { .. } => Verdict::Refused(anyhow::anyhow!("space {space} is moving")),
            presence => Verdict::Refused(workspace_error(space, presence.workspace().unwrap())),
        }
    }

    fn effects(self, state: &SpaceState) -> Verdict {
        match (self, &state.work.done) {
            (Self::Mark { cleanup }, Some(done))
                if done.cleanup == cleanup
                    && !state.work.blocked
                    && !state.retention.contains(&Claim::WaitingThread) =>
            {
                Verdict::CheckEffects
            }
            _ => Verdict::Accepted,
        }
    }
}

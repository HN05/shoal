//! Telling an agent that its turn's final message went unsent though the
//! command that marked the turn said it would go: the user's prompt
//! answered the turn, or sending failed when the turn ended.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::chat_marks::ChatMark;

use crate::{alerts::AlertKind, follow_ups::FollowUp};

/// As text that follows "as".
fn destination(mark: &ChatMark) -> String {
    match mark {
        ChatMark::Post { thread } => format!("a post in thread {}", thread.thread()),
        ChatMark::Alert { to } => format!("an alert to {}", to.describe()),
    }
}

/// Tells the agent of the space `id` that the message `mark` named went
/// unsent, for `why`.
pub(super) fn unsent(id: &SpaceId, mark: &ChatMark, why: &str) -> FollowUp {
    let message = format!(
        "Your turn's final message was not sent as {}, which `shoal send --in-chat` marked: {why}. Send it again if it still applies.",
        destination(mark)
    );
    FollowUp::TellAgent(id.clone(), AlertKind::ChatMessageUnsent, message)
}

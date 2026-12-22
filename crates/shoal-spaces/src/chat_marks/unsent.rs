use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_protocol::chat_marks::ChatMark;

use crate::alerts::AlertKind;

fn destination(mark: &ChatMark) -> String {
    match mark {
        ChatMark::Post { thread } => format!("a post in thread {}", thread.thread()),
        ChatMark::Alert { to } => format!("an alert to {}", to.describe()),
    }
}

/// The alert that tells a space's agent its turn's final message went
/// unsent as `mark` marked it.
pub(super) fn unsent(mark: &ChatMark, why: &str) -> NewAlert {
    let message = format!(
        "Your turn's final message was not sent as {}, which `shoal send --in-chat` marked: {why}. Send it again if it still applies.",
        destination(mark)
    );
    NewAlert::shoal(AlertKind::ChatMessageUnsent, About::default(), message)
}

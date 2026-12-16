use std::path::Path;

use anyhow::Result;
use serde_json::Value;
use shoal_protocol::protocol::{AlertMethod, Operation, ThreadMethod};

use super::{Caller, Manager};

/// `method` with the `[[selector]]` references of the text it writes
/// resolved here, where `caller` wrote them, and written out by whole
/// selector, since the machine it goes to cannot resolve them.
pub(super) async fn resolved_here(
    manager: &Manager,
    caller: &Caller,
    method: &Value,
) -> Result<Value> {
    let Ok(mut operation) = serde_json::from_value::<Operation>(method.clone()) else {
        return Ok(method.clone());
    };
    let Some((text, directory)) = written_text(&mut operation) else {
        return Ok(method.clone());
    };
    let rendered = manager
        .coordination
        .rendered_whole(manager, caller, directory, text);
    *text = rendered.await?;
    Ok(serde_json::to_value(operation)?)
}

fn written_text(operation: &mut Operation) -> Option<(&mut String, Option<&Path>)> {
    match operation {
        Operation::Thread(ThreadMethod::OpenThread {
            opening, directory, ..
        }) => Some((opening.post_text_mut()?, directory.as_deref())),
        Operation::Thread(ThreadMethod::Post {
            post, directory, ..
        }) => Some((&mut post.text, directory.as_deref())),
        Operation::Thread(
            ThreadMethod::ForwardThread {
                note, directory, ..
            }
            | ThreadMethod::InviteToThread {
                note, directory, ..
            },
        ) => Some((note.as_mut()?, directory.as_deref())),
        Operation::Alert(AlertMethod::SendAlert {
            message, directory, ..
        }) => Some((message, directory.as_deref())),
        _ => None,
    }
}

#[cfg(test)]
mod tests;

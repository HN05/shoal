use anyhow::Result;
use serde_json::Value;
use shoal_protocol::{
    protocol::{AlertMethod, Operation, ThreadMethod},
    references::WrittenIn,
};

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
    let Some((text, written_in)) = written_text(&mut operation) else {
        return Ok(method.clone());
    };
    let rendered = manager
        .coordination
        .rendered_whole(manager, caller, written_in, text);
    *text = rendered.await?;
    Ok(serde_json::to_value(operation)?)
}

fn written_text(operation: &mut Operation) -> Option<(&mut String, &WrittenIn)> {
    match operation {
        Operation::Thread(ThreadMethod::OpenThread {
            opening,
            written_in,
            ..
        }) => Some((opening.post_text_mut()?, written_in)),
        Operation::Thread(ThreadMethod::Post {
            post, written_in, ..
        }) => Some((&mut post.text, written_in)),
        Operation::Thread(
            ThreadMethod::ForwardThread {
                note, written_in, ..
            }
            | ThreadMethod::InviteToThread {
                note, written_in, ..
            },
        ) => Some((note.as_mut()?, written_in)),
        Operation::Alert(AlertMethod::SendAlert {
            message,
            written_in,
            ..
        }) => Some((message, written_in)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;

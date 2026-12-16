use anyhow::Result;
use serde_json::Value;
use shoal_protocol::{
    protocol::{AlertMethod, Operation, ThreadMethod},
    references::WrittenIn,
    space_names::SpaceSelector,
};

use super::{Caller, Manager};
use crate::daemon::requests::acting::acting;

/// `method` with the `[[selector]]` references of the text it writes
/// resolved here, where `caller`, acting as the space the request names
/// as `from` as a local request does, wrote them, and written out by whole
/// selector, since the machine it goes to cannot resolve them.
pub(super) async fn resolved_here(
    manager: &Manager,
    caller: &Caller,
    method: &Value,
) -> Result<Value> {
    let Ok(mut operation) = serde_json::from_value::<Operation>(method.clone()) else {
        return Ok(method.clone());
    };
    let Some(written) = written_text(&mut operation) else {
        return Ok(method.clone());
    };
    let acting = acting(manager, caller, written.from.cloned()).await?;
    let rendered =
        manager
            .coordination
            .rendered_whole(manager, &acting, written.written_in, written.text);
    *written.text = rendered.await?;
    Ok(serde_json::to_value(operation)?)
}

/// The text a request writes, where it was written, and the space the
/// request names as `from`.
struct Written<'a> {
    text: &'a mut String,
    written_in: &'a WrittenIn,
    from: Option<&'a SpaceSelector>,
}

fn written_text(operation: &mut Operation) -> Option<Written<'_>> {
    let (text, written_in, from) = match operation {
        Operation::Thread(ThreadMethod::OpenThread {
            opening,
            written_in,
            from,
            ..
        }) => (opening.post_text_mut()?, written_in, from),
        Operation::Thread(ThreadMethod::Post {
            post,
            written_in,
            from,
            ..
        }) => (&mut post.text, written_in, from),
        Operation::Thread(
            ThreadMethod::ForwardThread {
                note,
                written_in,
                from,
                ..
            }
            | ThreadMethod::InviteToThread {
                note,
                written_in,
                from,
                ..
            },
        ) => (note.as_mut()?, written_in, from),
        Operation::Alert(AlertMethod::SendAlert {
            message,
            written_in,
            from,
            ..
        }) => (message, written_in, from),
        _ => return None,
    };
    Some(Written {
        text,
        written_in,
        from: from.as_ref(),
    })
}

#[cfg(test)]
mod tests;

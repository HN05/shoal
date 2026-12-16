//! Who a request that sends or changes something acts as: a scoped caller
//! as its own space, and the user as the space a request names as `from`,
//! as a session in it that Shoal did not start does, or else as the user.
use anyhow::Result;
use shoal_daemon_base::callers::Requester;
use shoal_protocol::space_names::SpaceSelector;

use super::super::{Manager, scope::Caller};

/// Who acts: a scoped caller, or the user acting as the space `from`
/// names, as a session in it that Shoal did not start does, or else the
/// user at space 0.
pub(in crate::daemon) async fn acting(
    manager: &Manager,
    caller: &Caller,
    from: Option<SpaceSelector>,
) -> Result<Caller> {
    // A process without a token names the space it runs in as `from`.
    let (false, Some(from)) = (caller.carries_token(), from) else {
        return Ok(caller.clone());
    };
    // One the hub lists on another machine, as the chat of a request that
    // machine forwarded here, which only it has.
    let id = manager.spaces.space_id_anywhere(manager, &from).await?;
    Ok(Caller::of_space(id))
}

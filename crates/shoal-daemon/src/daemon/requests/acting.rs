use anyhow::Result;
use shoal_daemon_base::callers::Requester;
use shoal_protocol::space_names::SpaceSelector;

use super::super::{Manager, scope::Caller};

pub(in crate::daemon) async fn acting(
    manager: &Manager,
    caller: &Caller,
    from: Option<SpaceSelector>,
) -> Result<Caller> {
    let (false, Some(from)) = (caller.carries_token(), from) else {
        return Ok(caller.clone());
    };
    let id = manager.spaces.space_id_anywhere(manager, &from).await?;
    Ok(Caller::of_space(id))
}

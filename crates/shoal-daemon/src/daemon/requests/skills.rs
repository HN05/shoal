//! The daemon's answer to a change of a skill source, which the caller's
//! `skills` permission governs.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::permitted_actions::Action;
use shoal_protocol::{
    config::permissions::PermissionKey,
    skills::{SkillChange, SkillChangeOutcome},
};
use shoal_skills::Planning;

use super::super::{Manager, scope::Caller};

/// Plan `change`, let `caller` make it as its `skills` permission allows,
/// with the diff the approval shows, and make it.
pub(super) async fn change(
    manager: &Arc<Manager>,
    caller: &Caller,
    change: SkillChange,
) -> Result<SkillChangeOutcome> {
    manager
        .coordination
        .refuse_denied(&**manager, caller, PermissionKey::Skills, None)
        .await?;
    let planned = match manager.skills.plan_change(change).await? {
        Planning::Answer(answer) => return Ok(answer),
        Planning::Write(planned) => *planned,
    };
    let action =
        Action::new(PermissionKey::Skills, planned.action()).with_detail(planned.diff().to_owned());
    manager
        .coordination
        .authorize_action(&**manager, caller, action)
        .await?;
    Ok(SkillChangeOutcome::Changed(
        manager.skills.apply_change(planned).await?,
    ))
}

#[cfg(test)]
mod tests;

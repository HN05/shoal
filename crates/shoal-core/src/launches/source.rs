//! Whether a launch names what a new workspace starts from, which a
//! terminal otherwise picks.
use anyhow::Result;
use shoal_protocol::launches::{Launch, StartTarget};

/// A repository alone names none.
pub fn names_nothing(launch: &Launch) -> bool {
    names_no_branch(launch) && launch.base.is_none()
}

/// A base or a repository alone settles no branch.
pub fn names_no_branch(launch: &Launch) -> bool {
    let names_link = !matches!(launch.target, None | Some(StartTarget::Repository(_)));
    launch.in_workspace.is_none()
        && launch.branch.is_none()
        && launch.issue.is_none()
        && launch.pr.is_none()
        && launch.ci.is_none()
        && launch.copy.is_none()
        && launch.checkpoint.is_none()
        && !names_link
}

/// A launch that names no branch begins as a chat, whose agent makes it a
/// workspace once it knows the work, so what only a branch takes is refused.
pub fn ensure_branch_takes(launch: &Launch) -> Result<()> {
    match names_no_branch(launch) {
        true => super::ensure_begins_as_chat(launch),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests;

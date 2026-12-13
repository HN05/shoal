use anyhow::{Result, ensure};
use shoal_refs::BranchName;

pub fn branch_name(branch: &str) -> Result<BranchName> {
    shoal_refs::check_branch_name(branch)?;
    ensure!(
        !shoal_refs::is_reserved_branch_name(branch),
        "branch name is ambiguous as a Git revision: {branch}"
    );
    Ok(BranchName::from(branch))
}

pub const CHECKPOINT_NAME_CHARS: usize = 200;

pub fn check_checkpoint_name(name: &str) -> Result<()> {
    ensure!(
        name.chars().count() <= CHECKPOINT_NAME_CHARS,
        "checkpoint names have at most {CHECKPOINT_NAME_CHARS} characters"
    );
    Ok(())
}

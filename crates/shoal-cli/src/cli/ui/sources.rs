//! What a new workspace starts from, picked on a terminal: a new branch, an
//! existing one, an issue or a PR, and the existing branch.
use anyhow::Result;
use shoal_protocol::launches::settling::{Answer, BranchOption, PickedSource};

use super::{pick, pick_choice};
use crate::{cli::context::Context, forge::items::link::ItemKind};

/// A branch, issue or PR is picked next.
pub fn pick_source(ctx: &Context) -> Result<Answer> {
    #[derive(Clone, Copy)]
    enum Source {
        New,
        Existing,
        Issue,
        Pull,
    }
    let source = pick_choice(
        ctx,
        "Workspace> ",
        &[
            (Source::New, "Create a new branch"),
            (Source::Existing, "Use an existing branch"),
            (Source::Issue, "Use an issue"),
            (Source::Pull, "Use a pull request"),
        ],
    )?;
    Ok(match source {
        Source::New => Answer::Source(PickedSource::NewBranch),
        Source::Existing => Answer::Source(PickedSource::ExistingBranch),
        Source::Issue => Answer::SourceItem(ItemKind::Issue),
        Source::Pull => Answer::SourceItem(ItemKind::Pr),
    })
}

/// The existing branch a new workspace starts on, among `branches`.
pub fn pick_branch(ctx: &Context, branches: Vec<BranchOption>) -> Result<Answer> {
    pick(ctx, "Branch> ", branch_entries(branches)).map(Answer::Branch)
}

/// Each branch as the launch names it, labelled with where it is and the
/// workspace on it.
fn branch_entries(branches: Vec<BranchOption>) -> Vec<(String, String)> {
    (branches.into_iter())
        .map(|option| {
            let label = match &option.remote {
                Some(remote) => format!("{remote}/{}  (remote)", option.name),
                None => format!("{}  (local)", option.name),
            };
            let label = match &option.workspace {
                Some(workspace) => format!("{label}  [workspace: {workspace}]"),
                None => label,
            };
            (option.branch, label)
        })
        .collect()
}

#[cfg(test)]
mod tests;

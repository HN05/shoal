use crate::cli::args::changes::BranchBaseArgs;
use crate::cli::args::{changes::DiffArgs, diff_target::DiffTarget};
use crate::cli::{
    args::{
        changes::{BranchCommand, ChangesCommand, IssueCommand, PrCommand},
        ci::CiCommand,
    },
    commands::{
        base, branch_create, branch_rename, conflicts, diff, items, merge, review, unmerge,
    },
    ui::Acting,
};

pub(super) fn acting(command: &ChangesCommand) -> Option<Acting> {
    match command {
        ChangesCommand::Branch { command } => branch(command),
        // A PR's diff is read in a space's context, as its other reads are.
        ChangesCommand::Diff(
            DiffArgs {
                thread: Some(_), ..
            }
            | DiffArgs {
                target: Some(DiffTarget::Pr(_) | DiffTarget::CurrentPr),
                ..
            },
        ) => None,
        ChangesCommand::Diff(_) => Some(diff::reading()),
        ChangesCommand::Conflicts(_) => Some(conflicts::checking()),
        ChangesCommand::Review { command } => Some(review::acting(command)),
        ChangesCommand::Pr { command } => pr(command),
        ChangesCommand::Issue { command } => issue(command),
        ChangesCommand::Ci { command } => ci(command),
        ChangesCommand::Merge(args) => merge::acting(args),
        ChangesCommand::Unmerge(_) => Some(unmerge::unmerging()),
    }
}

fn branch(command: &BranchCommand) -> Option<Acting> {
    match command {
        BranchCommand::Rename(_) => Some(branch_rename::renaming()),
        BranchCommand::Create(_) => Some(branch_create::creating()),
        BranchCommand::Base(BranchBaseArgs { command, .. }) => Some(base::basing(command.as_ref())),
        // The forge's branches are listed and deleted in a space's context.
        BranchCommand::Ls(_) | BranchCommand::Delete(_) => None,
    }
}

/// A command that acts on a PR reads it in the context of the space it names.
fn pr(command: &PrCommand) -> Option<Acting> {
    match command {
        PrCommand::Open(_) => Some(items::opening_pull()),
        PrCommand::Revert(_) => Some(items::reverting()),
        PrCommand::Ls(_)
        | PrCommand::Edit(_)
        | PrCommand::Reviewers(_)
        | PrCommand::Comment(_)
        | PrCommand::Review(_)
        | PrCommand::React(_)
        | PrCommand::Reply(_)
        | PrCommand::Resolve(_)
        | PrCommand::Unresolve(_)
        | PrCommand::Close(_)
        | PrCommand::Reopen(_)
        | PrCommand::Update(_) => None,
    }
}

/// A command that acts on an issue reads it in the context of the space it
/// names.
fn issue(command: &IssueCommand) -> Option<Acting> {
    match command {
        IssueCommand::Open(_) => Some(items::opening_issue()),
        IssueCommand::Ls(_)
        | IssueCommand::Edit(_)
        | IssueCommand::Comment(_)
        | IssueCommand::React(_)
        | IssueCommand::Close(_)
        | IssueCommand::Reopen(_) => None,
    }
}

fn ci(command: &CiCommand) -> Option<Acting> {
    match command {
        CiCommand::Ls(_)
        | CiCommand::Run(_)
        | CiCommand::Rerun(_)
        | CiCommand::Cancel(_)
        | CiCommand::Approve(_) => None,
    }
}

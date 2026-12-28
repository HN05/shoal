//! The commands whose arguments take a path, from the table that completes
//! them and the parsers that read them.
use clap::{Arg, Command, CommandFactory, builder::ValueParser};
use shoal_selectors::Kind;

use super::decorate::{Completion, Target, completion_of};

/// The visible commands an argument of which takes `text`, a path to an
/// entity of `kind`, to a set of them where `set`, or else to a member of
/// them where `member`. An option that takes one is left out.
pub(in crate::cli) fn commands_taking(
    text: &str,
    kind: Kind,
    set: bool,
    member: bool,
) -> Vec<Vec<String>> {
    let mut root = crate::cli::Cli::command();
    root.build();
    let mut taking = Vec::new();
    let mut open = vec![(Vec::<String>::new(), &root)];
    while let Some((path, command)) = open.pop() {
        let parent = path.iter().rev().nth(1).map_or("", String::as_str);
        let name = path.last().map_or("", String::as_str);
        // `send` reads its target apart from its text, which its parser
        // cannot tell from it.
        let read = |arg: &Arg| match (parent, name) {
            ("", "send") => crate::cli::commands::send::sends_to(text),
            _ => reads(arg.get_value_parser(), text),
        };
        let takes = |arg: &Arg| {
            !arg.is_hide_set()
                && completion_of(arg.get_id().as_str(), parent, name)
                    .is_some_and(|completion| offers(completion, kind, set, member))
                && read(arg)
        };
        if command.get_positionals().any(takes) {
            taking.push(path.clone());
        }
        for child in command
            .get_subcommands()
            .filter(|child| !child.is_hide_set())
        {
            let mut path = path.clone();
            path.push(child.get_name().to_owned());
            open.push((path, child));
        }
    }
    taking.sort();
    taking
}

/// Whether an argument with this completion is one for such a path. The
/// parser of a space decides which others it takes, such as the PR of
/// `diff`.
fn offers(completion: Completion, kind: Kind, set: bool, member: bool) -> bool {
    let (Completion::Live(target) | Completion::ThenText(target)) = completion else {
        return false;
    };
    let one = |of: Kind| kind == of && !set && !member;
    match target {
        Target::Selectors(accepts) if member => accepts.members && accepts.kinds.contains(&kind),
        Target::Selectors(accepts) => accepts.kinds.contains(&kind) && (accepts.sets || !set),
        Target::Spaces | Target::Workspaces | Target::ResumeSpaces | Target::RemovedSpaces => {
            !member
        }
        Target::Repositories => one(Kind::Repository),
        Target::Machines => one(Kind::Machine),
        Target::Threads => one(Kind::Thread),
        // Its parser tells a lease from the space's other members.
        Target::Leases(_) => one(Kind::Thread) || (kind == Kind::Space && member),
        Target::ApprovalRequests => one(Kind::Approval),
        Target::Reviews | Target::UnpublishedReviews => one(Kind::Review),
        _ => false,
    }
}

fn reads(parser: &ValueParser, text: &str) -> bool {
    let command = Command::new("shoal").arg(Arg::new("value").value_parser(parser.clone()));
    command.try_get_matches_from(["shoal", text]).is_ok()
}

#[cfg(test)]
mod tests;

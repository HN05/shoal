//! Which completer each argument gets, by its ID and the command it belongs
//! to.
use std::{ffi::OsStr, sync::Arc};

use clap::Command;
use clap_complete::engine::{
    ArgValueCompleter, CompletionCandidate, PathCompleter, ValueCompleter,
};

use super::{typed::Typed, values::Fixed};
use crate::cli::ui;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Target {
    Commands,
    Repositories,
    /// The refs `git switch` takes: branches, and remote ones as
    /// `remote/branch`.
    Refs,
    /// Branch names, local or remote, without the remote.
    Branches,
    /// Workspaces, each described by why the command would refuse it.
    Workspaces,
    Spaces,
    ResumeSpaces,
    RemovedSpaces,
    Pools,
    Members,
    ResourceNames,
    ApprovalRequests,
    Threads,
    Ports,
    ReservedPorts,
    SimNames,
}

/// Attach a completer to each argument whose values Shoal knows.
/// `path` names `command` below the root.
pub(super) fn decorate(command: Command, path: &[String], typed: Arc<Typed>) -> Command {
    let name = path.last().cloned().unwrap_or_default();
    let parent = match path {
        [.., parent, _] => parent.as_str(),
        _ => "",
    };
    // A positional workspace or space argument beside `--all` offers it first
    // among the names, so the flag itself is not listed again after them. A
    // `--space` option never completes where a flag is typed, so `--all`
    // stays listed beside it.
    let positional = |id: &str| command.get_positionals().any(|arg| arg.get_id() == id);
    let has = |id: &str| command.get_arguments().any(|arg| arg.get_id() == id);
    let offer_all = (positional("workspace") || positional("space")) && has("all");
    command
        .mut_args(|arg| {
            let arg = own_first(arg);
            if offer_all && arg.get_id() == "all" {
                return arg.hide(true);
            }
            match completion_of(arg.get_id().as_str(), parent, name.as_str()) {
                Some(Completion::Live(target)) => {
                    arg.add(live(target, offer_all && !typed.all, typed.clone()))
                }
                Some(Completion::PathThenText) => {
                    let id = arg.get_id().to_string();
                    arg.add(path_then_text(id, typed.clone()))
                }
                Some(Completion::Fixed(fixed)) => {
                    let typed = typed.clone();
                    arg.add(ArgValueCompleter::new(move |current: &OsStr| {
                        typed.fixed(fixed, current)
                    }))
                }
                None => arg,
            }
        })
        .mut_subcommands(|subcommand| {
            let mut path = path.to_vec();
            path.push(subcommand.get_name().to_owned());
            decorate(subcommand, &path, typed.clone())
        })
}

/// What completes an argument's values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Completion {
    /// Shoal's records or the repository's branches, looked up as typed.
    Live(Target),
    Fixed(Fixed),
    /// A file's path then free text, such as a line comment's.
    PathThenText,
}

/// The completer of `target`'s values, which offers `--all` first among
/// the spaces when `offer_all`.
fn live(target: Target, offer_all: bool, typed: Arc<Typed>) -> ArgValueCompleter {
    let offer_all = offer_all
        && matches!(
            target,
            Target::Workspaces | Target::Spaces | Target::ResumeSpaces
        );
    ArgValueCompleter::new(move |current: &OsStr| {
        let mut values = typed.complete(target, current);
        if offer_all && "--all".starts_with(current.to_string_lossy().as_ref()) {
            let all = CompletionCandidate::new("--all").help(Some(ui::ALL_WORKSPACES.into()));
            values.insert(0, all);
        }
        values
    })
}

/// The completer of the argument `id`'s `PATH TEXT` pairs, which offers
/// files for the path and nothing for the text.
fn path_then_text(id: String, typed: Arc<Typed>) -> ArgValueCompleter {
    ArgValueCompleter::new(
        move |current: &OsStr| match typed.completes_second_of_pair(&id) {
            true => vec![],
            false => PathCompleter::file().complete(current),
        },
    )
}

/// How the argument `id` of the command `name`, below `parent`, completes.
pub(super) fn completion_of(id: &str, parent: &str, name: &str) -> Option<Completion> {
    if let Some(target) = target_of(id, parent, name) {
        return Some(Completion::Live(target));
    }
    if let ("lines" | "old_lines", "pr", "review") = (id, parent, name) {
        return Some(Completion::PathThenText);
    }
    let fixed = match (id, parent, name) {
        ("mode", _, "start") | ("mode", "convert", _) => Fixed::Modes,
        ("git_profile", _, _) => Fixed::GitProfiles,
        ("name", "acquire" | "release", "secret") => Fixed::Secrets,
        ("profile", "acquire", "sim") => Fixed::SimulatorProfiles,
        ("name", "demo", "start") => Fixed::Demos,
        ("agent", _, "start") | ("agent", "review", "run") => Fixed::Agents,
        ("priority", _, _) => Fixed::Priorities,
        ("effort", _, _) => Fixed::Efforts,
        // A new agent has no value to drop.
        ("permissions", "", "start") => Fixed::Permissions { drops: false },
        ("permissions", _, _) => Fixed::Permissions { drops: true },
        ("assignments", "config", "set") => Fixed::ConfigAssignments,
        ("keys", "config", "unset") => Fixed::ConfigKeys,
        ("reaction", _, "react") => Fixed::Reactions,
        _ => return None,
    };
    Some(Completion::Fixed(fixed))
}

/// A command's deferred arguments follow the global ones its parent added
/// first; doubling the display order puts each own argument before a global
/// one it ties with.
fn own_first(arg: clap::Arg) -> clap::Arg {
    let order = 2 * arg.get_display_order() + usize::from(arg.is_global_set());
    arg.display_order(order)
}

fn target_of(id: &str, parent: &str, name: &str) -> Option<Target> {
    match (id, parent, name) {
        ("number" | "duplicate_of_approval", _, "approvals")
        | ("number", "approvals", "withdraw") => Some(Target::ApprovalRequests),
        ("thread", _, _) | ("of", "thread", "resolve") => Some(Target::Threads),
        ("name", "", "run") => Some(Target::Commands),
        ("repository" | "repository_override" | "repo", _, _) => Some(Target::Repositories),
        // A branch that exists, or the ref a new branch starts from.
        ("branch" | "base", "", "start" | "create")
        | ("branch" | "base", "convert", "workspace")
        | ("target", "", "conflicts") => Some(Target::Refs),
        // The forge and Shoal's records name a branch without its remote.
        ("branch", "ci", "ls" | "run")
        | ("base", "pr", "open" | "edit")
        | ("base", "base", "set")
        | ("branches", "branch", "delete") => Some(Target::Branches),
        ("space", _, "resume") => Some(Target::ResumeSpaces),
        ("space", _, "restore") => Some(Target::RemovedSpaces),
        // Attaching reaches chats' sessions too.
        ("workspace", _, "attach") => Some(Target::Spaces),
        ("workspace", _, _) | ("in_workspace", _, "start") | ("copy", "", "start" | "create") => {
            Some(Target::Workspaces)
        }
        ("parent", "", "start" | "create") | ("into", "", "absorb") | ("from", "files", "add") => {
            Some(Target::Spaces)
        }
        ("space", _, _) | ("spaces", "cleanup", "spaces") => Some(Target::Spaces),
        ("name", "acquire", "port") => Some(Target::Ports),
        ("pool", "acquire" | "release", "resource" | "repo") | ("resource", "acquire", "repo") => {
            Some(Target::Pools)
        }
        ("member", "acquire", "resource") => Some(Target::Members),
        ("name", "release", "port") => Some(Target::ReservedPorts),
        ("name", "release", "sim") => Some(Target::SimNames),
        ("lease", "release", _) => Some(Target::ResourceNames),
        _ => None,
    }
}

use std::{any::TypeId, ffi::OsStr, sync::Arc};

use clap::{Command, builder::PossibleValue};
use clap_complete::engine::{
    ArgValueCompleter, CompletionCandidate, PathCompleter, ValueCompleter,
};

use shoal_selectors::{Accepts, Kind};

use super::{typed::Typed, values::Fixed};
use crate::cli::{args::space_arg::SpaceArg, ui};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Target {
    Labels {
        removing: bool,
    },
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
    /// The actions of the surface a post in the typed thread answers.
    SurfaceActions,
    Ports,
    ReservedPorts,
    SimNames,
    Edits,
    Reviews,
    UnpublishedReviews,
    LinkedIssues,
    QueueEntries,
    Sessions,
    SavedExecutions,
    /// The saved executions a discard takes: all but an agent a wrapper
    /// waits to restore.
    DiscardableExecutions,
    Checkpoints,
    RunningDemos,
    Machines,
    SimulatorRuntimes,
    SimulatorDevices,
    AttachedFiles,
    AttachedFileIds,
    KeptBranches,
    Blockers,
    /// The spaces by their IDs and queued agents by their entries' IDs,
    /// which a start waits for.
    BlockingWork,
    /// The selectors a position accepts.
    Selectors(Accepts),
    /// What a new blocker of a space names, but that space, which cannot
    /// block itself.
    NewBlockers,
}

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
                Some(Completion::Live(Target::Selectors(accepts))) => {
                    let named = arg.get_possible_values();
                    arg.add(selectors(accepts, named, typed.clone()))
                }
                Some(Completion::Live(target)) => {
                    let sets = arg.get_value_parser().type_id() == TypeId::of::<SpaceArg>();
                    let offer_all = offer_all && !typed.all;
                    arg.add(live(target, offer_all, sets, typed.clone()))
                }
                Some(Completion::PathThenText) => {
                    let id = arg.get_id().to_string();
                    let path = |_: &Typed, current: &OsStr| PathCompleter::file().complete(current);
                    arg.add(then_text(id, typed.clone(), path))
                }
                Some(Completion::ThenText(target)) => {
                    let id = arg.get_id().to_string();
                    let first =
                        move |typed: &Typed, current: &OsStr| typed.complete(target, current);
                    arg.add(then_text(id, typed.clone(), first))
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Completion {
    Live(Target),
    Fixed(Fixed),
    /// A file's path then free text, such as a line comment's.
    PathThenText,
    /// A value of the target then free text, such as a thread then a
    /// post's text.
    ThenText(Target),
}

/// The completer of `target`'s values, which offers `--all` first among
/// the spaces when `offer_all`. A word with an owner, a filter or a
/// condition names a set of spaces where the argument takes `sets`.
fn live(target: Target, offer_all: bool, sets: bool, typed: Arc<Typed>) -> ArgValueCompleter {
    let spaces = matches!(
        target,
        Target::Workspaces | Target::Spaces | Target::ResumeSpaces
    );
    let offer_all = offer_all && spaces;
    ArgValueCompleter::new(move |current: &OsStr| {
        let selector = current
            .to_str()
            .is_some_and(|word| word.contains(['/', ':', '[']));
        let target = match target {
            _ if !selector => target,
            _ if spaces && sets => Target::Selectors(SPACE_SETS),
            target => target,
        };
        let mut values = typed.complete(target, current);
        if offer_all && "--all".starts_with(current.to_string_lossy().as_ref()) {
            let all = CompletionCandidate::new("--all").help(Some(ui::ALL_WORKSPACES.into()));
            values.insert(0, all);
        }
        values
    })
}

/// The completer of a position that `accepts` selectors, which also
/// offers the `named` words its parser takes that name no selector here.
fn selectors(accepts: Accepts, named: Vec<PossibleValue>, typed: Arc<Typed>) -> ArgValueCompleter {
    ArgValueCompleter::new(move |current: &OsStr| {
        let text = current.to_string_lossy();
        let completed = typed.complete(Target::Selectors(accepts), current);
        let offered = |name: &str| completed.iter().any(|word| word.get_value() == name);
        let mut values: Vec<_> = (named.iter())
            .filter(|value| !value.is_hide_set() && value.get_name().starts_with(text.as_ref()))
            .filter(|value| !offered(value.get_name()))
            .map(|value| CompletionCandidate::new(value.get_name()).help(value.get_help().cloned()))
            .collect();
        values.extend(completed);
        values
    })
}

/// The completer of the argument `id`'s pairs of a value then text, which
/// offers what `first` gives for the value and nothing for the text.
fn then_text(
    id: String,
    typed: Arc<Typed>,
    first: impl Fn(&Typed, &OsStr) -> Vec<CompletionCandidate> + Send + Sync + 'static,
) -> ArgValueCompleter {
    ArgValueCompleter::new(
        move |current: &OsStr| match typed.completes_second_of_pair(&id) {
            true => vec![],
            false => first(&typed, current),
        },
    )
}

pub(super) fn completion_of(id: &str, parent: &str, name: &str) -> Option<Completion> {
    if let Some(target) = target_of(id, parent, name) {
        return Some(Completion::Live(target));
    }
    match (id, parent, name) {
        ("lines" | "old_lines", "pr", "review") => return Some(Completion::PathThenText),
        ("args", "", "send") => return Some(Completion::ThenText(Target::Selectors(SENT_TO))),
        ("args", "", "link" | "unlink") => {
            return Some(Completion::ThenText(Target::Selectors(one(LINKED))));
        }
        _ => {}
    }
    let fixed = match (id, parent, name) {
        ("mode", _, "start") | ("mode", "", "convert") => Fixed::Modes,
        ("git_profile", _, _) => Fixed::GitProfiles,
        ("name", "acquire" | "release", "secret") => Fixed::Secrets,
        ("profile", "acquire", "sim") => Fixed::SimulatorProfiles,
        ("name", "demo", "start") => Fixed::Demos,
        ("name", "trigger", _) => Fixed::Triggers,
        ("agent", _, "start" | "convert") | ("agent", "review", "run") => Fixed::Agents,
        ("priority", _, _) => Fixed::Priorities,
        ("effort", _, _) => Fixed::Efforts,
        // A new agent has no value to drop.
        ("permissions", "", "start") => Fixed::Permissions { drops: false },
        ("permissions", _, _) => Fixed::Permissions { drops: true },
        ("assignments", "config", "set") => Fixed::ConfigAssignments,
        ("keys", "config", "unset") => Fixed::ConfigKeys,
        ("reaction", _, "react") => Fixed::Reactions,
        ("recommend", "", "send") => Fixed::Choices,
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
    if let Some(accepts) = selectors_of(id, parent, name) {
        return Some(Target::Selectors(accepts));
    }
    match (id, parent, name) {
        ("label", "", "start") | ("add_label" | "remove_label", "", "set") => {
            Some(Target::Labels {
                removing: id == "remove_label",
            })
        }
        ("number" | "duplicate_of_approval", _, "approvals")
        | ("number", "approvals", "withdraw") => Some(Target::ApprovalRequests),
        ("thread", _, _) | ("of", "", "resolve") => Some(Target::Threads),
        ("action", "", "send") => Some(Target::SurfaceActions),
        ("name", "", "run") => Some(Target::Commands),
        ("repository" | "repository_override" | "repo", _, _) => Some(Target::Repositories),
        // A branch that exists, or the ref a new branch starts from.
        ("branch" | "base", "", "start")
        | ("branch" | "base", "worktree", "add")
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
        // A space reads the worktree of a workspace, and diff a PR's too.
        ("workspace", _, _)
        | ("target", "", "diff")
        | ("in_workspace", _, "start")
        | ("copy", "", "start")
        | ("reads", _, "start") => Some(Target::Workspaces),
        ("parent", "", "start" | "restore") | ("into", "", "absorb") | ("from", "files", "add") => {
            Some(Target::Spaces)
        }
        ("space", _, _)
        | ("spaces", "cleanup", "spaces" | "outputs")
        | ("spaces", "thread", "invite")
        | ("target", "review", "request")
        | ("parent", "", "reparent") => Some(Target::Spaces),
        ("name", "acquire", "port") | ("ports", "demo", "start") => Some(Target::Ports),
        ("pool", "acquire" | "release", "resource" | "repo") | ("resource", "acquire", "repo") => {
            Some(Target::Pools)
        }
        ("member", "acquire", "resource") => Some(Target::Members),
        ("name", "release", "port") => Some(Target::ReservedPorts),
        ("name", "release", "sim") => Some(Target::SimNames),
        ("lease", "release", _) => Some(Target::ResourceNames),
        ("runtime", "acquire", "sim") => Some(Target::SimulatorRuntimes),
        ("device", "acquire", "sim") => Some(Target::SimulatorDevices),
        ("edits", "edits", "claim" | "unclaim")
        | ("edits", "thread", "add" | "remove")
        | ("edits", "", "send") => Some(Target::Edits),
        ("review", "review", "cancel" | "vouch") => Some(Target::Reviews),
        ("review", "review", "publish") => Some(Target::UnpublishedReviews),
        // A space starts work on an issue it links, or a child on its parent's.
        ("issue", "", "start") | ("issue", "worktree", "add") => Some(Target::LinkedIssues),
        ("entry", "queue", _) => Some(Target::QueueEntries),
        ("session", "", "attach") => Some(Target::Sessions),
        ("execution", "", "resume") => Some(Target::SavedExecutions),
        ("execution", "", "restore") => Some(Target::DiscardableExecutions),
        ("checkpoint", "", "restore" | "start" | "move") => Some(Target::Checkpoints),
        ("name", "demo", "open" | "stop" | "screen" | "send") => Some(Target::RunningDemos),
        ("machine" | "machines", _, _) => Some(Target::Machines),
        ("member" | "target", "network", _) => Some(Target::Machines),
        ("files", "files", "cp" | "rm") => Some(Target::AttachedFiles),
        ("ids", "files", "add" | "cp" | "rm") => Some(Target::AttachedFileIds),
        ("remove_blocker", "", "progress" | "set") => Some(Target::Blockers),
        ("add_blocker", "", "start" | "set") => Some(Target::BlockingWork),
        ("add_blocker", "", "progress") => Some(Target::NewBlockers),
        ("names", "cleanup", "branches") => Some(Target::KeptBranches),
        _ => None,
    }
}

/// A set of spaces, such as `m1/s:-done`, which `SpaceArg` takes.
const SPACE_SETS: Accepts = Accepts {
    kinds: &[Kind::Space],
    sets: true,
    members: false,
    owned: true,
};

/// What `send` sends to: a space or a set of spaces, a thread, an issue, a
/// PR or a post of one.
const SENT_TO: Accepts = Accepts {
    kinds: &[Kind::Space, Kind::Thread, Kind::Post, Kind::Issue, Kind::Pr],
    sets: true,
    members: false,
    owned: true,
};

/// The issues, PRs, CI runs and threads `link` and `unlink` take.
const LINKED: &[Kind] = &[Kind::Issue, Kind::Pr, Kind::Ci, Kind::Thread];

/// A position that takes one entity of `kinds`.
pub(super) const fn one(kinds: &'static [Kind]) -> Accepts {
    Accepts {
        kinds,
        sets: false,
        members: false,
        owned: true,
    }
}

/// A position that takes one item of `kinds` of the space's own
/// repository, never after its owner.
const fn bare(kinds: &'static [Kind]) -> Accepts {
    Accepts {
        owned: false,
        ..one(kinds)
    }
}

/// What the positions that take selectors of several kinds, or an issue,
/// PR or CI run, accept. Other positions of one kind complete their own
/// records.
fn selectors_of(id: &str, parent: &str, name: &str) -> Option<Accepts> {
    use Kind::*;
    Some(match (id, parent, name) {
        ("item" | "more", "", "view") => Accepts {
            kinds: &Kind::ALL,
            sets: true,
            members: true,
            owned: true,
        },
        ("space", "", "status") => Accepts {
            kinds: &Kind::ALL,
            sets: true,
            members: false,
            owned: true,
        },
        ("item" | "more", "", "watch" | "unwatch") => Accepts {
            kinds: &Kind::ALL,
            sets: true,
            members: true,
            owned: true,
        },
        ("item", "", "ready") => one(&[Issue, Pr, Ci]),
        ("blockers", "issue", "open") | ("add_blocker" | "remove_blocker", "issue", "edit") => {
            bare(&[Issue, Pr])
        }
        ("add_sub_issue" | "remove_sub_issue", "issue", "edit") => bare(&[Issue]),
        ("id", "alert", "withdraw") => one(&[Alert]),
        ("conversation", "", _) | ("post", "", "amend" | "react") => {
            one(&[Thread, Post, Issue, Pr])
        }
        // A space starts work on an issue it links, which completes by its
        // bare number instead.
        ("issue", "", "start") | ("issue", "worktree", "add") => return None,
        ("pr", "", "merge") => one(&[Pr]),
        ("issue", _, _) | ("item", "issue", _) => bare(&[Issue]),
        ("pr", _, _) | ("item", "pr", _) => bare(&[Pr]),
        ("run", "ci", _) | ("ci", "", "start") => bare(&[Ci]),
        _ => return None,
    })
}

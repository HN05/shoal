//! Which completer each argument gets, by its ID and the command it belongs
//! to.
use std::{collections::BTreeSet, ffi::OsStr, sync::Arc};

use clap::Command;
use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};

use super::typed::Typed;
use crate::cli::ui;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Target {
    Commands,
    Repositories,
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

/// Attach live completers to the arguments that name daemon-managed objects.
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
            let target = target_of(arg.get_id().as_str(), parent, name.as_str());
            if let Some(target) = target {
                let typed = typed.clone();
                let offer_all = offer_all
                    && !typed.all
                    && matches!(
                        target,
                        Target::Workspaces | Target::Spaces | Target::ResumeSpaces
                    );
                arg.add(ArgValueCompleter::new(move |current: &OsStr| {
                    let mut values = typed.complete(target, current);
                    if offer_all && "--all".starts_with(current.to_string_lossy().as_ref()) {
                        let all =
                            CompletionCandidate::new("--all").help(Some(ui::ALL_WORKSPACES.into()));
                        values.insert(0, all);
                    }
                    values
                }))
            } else if name == "start" && arg.get_id() == "mode" {
                let typed = typed.clone();
                arg.add(ArgValueCompleter::new(move |current: &OsStr| {
                    (typed.settings().modes.iter())
                        .filter(|mode| {
                            mode.as_str()
                                .starts_with(current.to_string_lossy().as_ref())
                        })
                        .map(|mode| CompletionCandidate::new(mode.as_str()))
                        .collect::<Vec<_>>()
                }))
            } else if (name == "start" || (parent == "review" && name == "run"))
                && arg.get_id() == "agent"
            {
                let typed = typed.clone();
                arg.add(ArgValueCompleter::new(move |current: &OsStr| {
                    let search_path = typed.env.path();
                    typed
                        .settings()
                        .agents
                        .iter()
                        .filter(|agent| {
                            agent.name().starts_with(current.to_string_lossy().as_ref())
                        })
                        .filter(|name| typed.launchable(name, search_path))
                        .cloned()
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .map(CompletionCandidate::new)
                        .collect::<Vec<_>>()
                }))
            } else if parent == "repo" && name == "add" && arg.get_id() == "source" {
                arg.value_hint(clap::ValueHint::DirPath)
            } else {
                arg
            }
        })
        .mut_subcommands(|subcommand| {
            let mut path = path.to_vec();
            path.push(subcommand.get_name().to_owned());
            decorate(subcommand, &path, typed.clone())
        })
}

/// A command's deferred arguments follow the global ones its parent added
/// first; doubling the display order puts each own argument before a global
/// one it ties with.
fn own_first(arg: clap::Arg) -> clap::Arg {
    let order = 2 * arg.get_display_order() + usize::from(arg.is_global_set());
    arg.display_order(order)
}

pub(super) fn target_of(id: &str, parent: &str, name: &str) -> Option<Target> {
    match (id, parent, name) {
        ("id", _, "approvals") | ("id", "approvals", "withdraw") => Some(Target::ApprovalRequests),
        ("thread" | "of", "thread", _) => Some(Target::Threads),
        ("name", _, "run") => Some(Target::Commands),
        ("repository" | "repository_override" | "repo", _, _) => Some(Target::Repositories),
        ("branch", _, "start") => Some(Target::Branches),
        ("space", _, "resume") => Some(Target::ResumeSpaces),
        ("space", _, "restore") => Some(Target::RemovedSpaces),
        // Attaching reaches chats' sessions too.
        ("workspace", _, "attach") => Some(Target::Spaces),
        ("workspace", _, _) | ("in_workspace", _, "start") => Some(Target::Workspaces),
        ("parent", _, "start") => Some(Target::Spaces),
        ("space", _, _) => Some(Target::Spaces),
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

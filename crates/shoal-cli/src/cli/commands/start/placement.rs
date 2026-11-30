//! Where the agent of a start runs when it runs in its caller, and whether
//! it skips the queue there because the user waits for it.
use super::detached::leaves_caller;
use crate::{
    cli::context::Context,
    config::{Effective, modes::ModeName},
};
use shoal_protocol::launches::{Launch, StartTarget};
use shoal_workers::hosting;

#[derive(Debug, Clone, Copy, Default)]
pub(in crate::cli::commands) struct StartOptions {
    /// Run in this terminal instead of a new tab or detached session.
    pub here: bool,
    /// Focus the new tab or session whatever the `focus` setting says.
    pub focus: bool,
    /// Wait for a new workspace's preparation before returning.
    pub wait: bool,
}

impl StartOptions {
    pub(in crate::cli::commands) fn of(args: &crate::cli::args::create::StartArgs) -> Self {
        Self {
            here: args.here,
            focus: args.focus,
            wait: args.wait,
        }
    }
}

pub(in crate::cli::commands) use shoal_workers::starts::Attach;

/// `None` leaves the agent's start to the daemon. An `issue_linked` workspace's
/// own issue prompts the agent where the launch names nothing to start on.
pub(in crate::cli::commands) fn attach(
    ctx: &Context,
    (launch, issue_linked): (&Launch, bool),
    agent: Option<&crate::agent::Agent>,
    settings: &Effective,
    options: &StartOptions,
) -> Option<Attach> {
    if launch.machine.is_some() {
        return None;
    }
    let own_way = own_way(agent, settings);
    if leaves_caller(ctx, options.here) {
        return own_way.then_some(Attach::Here);
    }
    // Without a host that opens places beside it, a terminal runs
    // every start's agent here.
    if options.here || !hosting::opens_beside(ctx.caller(), settings) {
        return Some(Attach::Here);
    }
    let requested = options.focus.then_some(crate::terminal::Placement::Focus);
    let waits_for_user = agent.is_none() || waits(launch, issue_linked);
    let placement =
        crate::terminal::Placement::of(settings, &mode(launch), requested, waits_for_user);
    // The queue starts only an agent of its own in the background; a
    // shell, or an agent that runs its own way, takes a place from here.
    let queued = agent.is_some() && !own_way;
    match (placement, queued) {
        (crate::terminal::Placement::Focus, _) => Some(Attach::Beside { focused: true }),
        (crate::terminal::Placement::Background, false) => Some(Attach::Beside { focused: false }),
        (crate::terminal::Placement::Background, true) => None,
    }
}

/// The user's waiting never lets a scoped caller's start skip the queue.
pub(in crate::cli::commands) fn in_caller(
    ctx: &Context,
    (launch, issue_linked): (&mut Launch, bool),
    (agent, settings): (Option<&crate::agent::Agent>, &Effective),
    options: &StartOptions,
) {
    launch.here = true;
    // A launch that named this machine needs it already.
    launch.needs_this_machine |=
        needs_this_machine(options, ctx.on_terminal(), own_way(agent, settings));
    let setting = settings.focus(&mode(launch));
    let waits_for_user = ctx.on_terminal() && waits(launch, issue_linked);
    let now = starts_now(launch, setting, options, waits_for_user);
    launch.now |= !crate::env::is_scoped() && now;
}

/// Whether a start on another machine attaches this terminal to its agent
/// there: `--focus` asks, or the user waits for it as for one here. A caller
/// the start leaves, and an agent that runs its own way, wait for nothing.
pub(in crate::cli::commands) fn focuses_elsewhere(
    ctx: &Context,
    started: (&Launch, bool),
    (agent, settings): (Option<&crate::agent::Agent>, &Effective),
    options: &StartOptions,
) -> bool {
    let attended = !leaves_caller(ctx, false) && !own_way(agent, settings);
    waited_for(attended, started, settings, options)
}

/// Whether the user waits for the agent of a start, which only an `attended`
/// caller does without `--focus`.
fn waited_for(
    attended: bool,
    (launch, issue_linked): (&Launch, bool),
    settings: &Effective,
    options: &StartOptions,
) -> bool {
    let waits_for_user = attended && waits(launch, issue_linked);
    starts_now(
        launch,
        settings.focus(&mode(launch)),
        options,
        waits_for_user,
    )
}

/// Whether the caller runs or attaches to the agent of a launch sent with
/// `now`. On a machine the hub placed it on `elsewhere`, it does only for one
/// that skips that machine's queue; one that queues is reported as a
/// background start is.
pub(in crate::cli::commands) fn attaches(now: bool, elsewhere: bool) -> bool {
    now || !elsewhere
}

/// `--here` asks for the agent on this machine, so the hub never places it
/// elsewhere and a machine that cannot run it refuses the start. A caller
/// without a terminal waits for an agent it cannot attach to elsewhere, and
/// nothing attaches to one that runs its own way.
fn needs_this_machine(options: &StartOptions, on_terminal: bool, own_way: bool) -> bool {
    options.here || !on_terminal || own_way
}

/// The user waits for one `--focus` focuses, or for one that waits for input on
/// a terminal unless the `focus` setting sends it to the background. The
/// setting alone cannot switch the limit off. A start that waits for work
/// queues.
fn starts_now(
    launch: &Launch,
    setting: Option<bool>,
    options: &StartOptions,
    waits_for_user: bool,
) -> bool {
    options.focus || (launch.blockers.is_empty() && waits_for_user && setting != Some(false))
}

/// Whether `agent` runs its own way in this caller, outside Shoal's terminal
/// hosts, which a scoped caller's queue starts instead.
fn own_way(agent: Option<&crate::agent::Agent>, settings: &Effective) -> bool {
    !crate::env::is_scoped()
        && agent.is_some_and(|agent| shoal_workers::launch::runs_its_own_way(agent, settings))
}

fn mode(launch: &Launch) -> ModeName {
    (launch.mode.clone()).unwrap_or(ModeName::DEFAULT)
}

/// Whether the agent of `launch` waits for the user's input: it starts on
/// no issue, task or prompt, nor on the issue of an `issue_linked`
/// workspace.
fn waits(launch: &Launch, issue_linked: bool) -> bool {
    let on_issue = issue_linked
        || launch.issue.is_some()
        || matches!(
            launch.target,
            Some(StartTarget::Issue(_) | StartTarget::Number(_))
        );
    !on_issue && launch.task.is_empty() && launch.prompt.is_none()
}

#[cfg(test)]
mod tests;

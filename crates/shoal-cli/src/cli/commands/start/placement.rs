use std::io::IsTerminal;

use crate::cli::context::Context;
use shoal_protocol::launches::placing::Terminal;

#[derive(Debug, Clone, Copy, Default)]
pub(in crate::cli::commands) struct StartOptions {
    pub here: bool,
    pub focus: bool,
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

pub(in crate::cli::commands) fn terminal(ctx: &Context, options: &StartOptions) -> Terminal {
    Terminal {
        here: options.here,
        focus: options.focus,
        attended: ctx.on_terminal(),
        shows: std::io::stdin().is_terminal() && std::io::stdout().is_terminal(),
        in_place: ctx.place.is_some(),
        hosts: crate::terminal::hosts::serving_hosts(&ctx.env),
        attaching: crate::terminal::hosts::attaching_hosts(&ctx.env),
    }
}

/// Whether the caller runs or attaches to the agent of a launch sent with
/// `now`. On a machine the hub placed it on `elsewhere`, it does only for one
/// that skips that machine's queue; one that queues is reported as a
/// background start is.
pub(in crate::cli::commands) fn attaches(now: bool, elsewhere: bool) -> bool {
    now || !elsewhere
}

#[cfg(test)]
mod tests;

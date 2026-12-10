use anyhow::{Context as _, Result};
use shoal_protocol::protocol::JoinVia;

use crate::cli::{
    args::network::{JoinArgs, NetworkLeaveArgs},
    context::CommandContext,
    leaf::{Effect, LeafCommand},
    output::Style,
};
use shoal_protocol::hub::{Left, Membership};

impl LeafCommand for JoinArgs {
    const PATH: &'static [&'static str] = &["network", "join"];
    const EFFECT: Effect = Effect::Action;
    type Output = Membership;
}

impl LeafCommand for NetworkLeaveArgs {
    const PATH: &'static [&'static str] = &["network", "leave"];
    const EFFECT: Effect = Effect::Action;
    type Output = Left;
}

pub(super) async fn join(ctx: &CommandContext<JoinArgs>, args: JoinArgs) -> Result<i32> {
    let JoinArgs {
        code,
        connect,
        name,
    } = args;
    let via = match (code, connect) {
        (Some(code), _) => JoinVia::Code(code),
        (None, Some(command)) => JoinVia::Command(command_words(&command)?),
        (None, None) => unreachable!("clap requires a code or --connect"),
    };
    let membership = crate::client::hub::join(&ctx.paths, via, name).await?;
    let message = format!(
        "Joined the network as {} ({})",
        membership.name, membership.member
    );
    ctx.emit_styled(Style::Success, &message, membership)?;
    Ok(0)
}

fn command_words(command: &str) -> Result<Vec<String>> {
    let words = shlex::split(command).with_context(|| format!("unbalanced quotes in {command}"))?;
    anyhow::ensure!(!words.is_empty(), "--connect names no command");
    Ok(words)
}

pub(super) async fn leave(ctx: &CommandContext<NetworkLeaveArgs>) -> Result<i32> {
    let left = crate::client::hub::leave(&ctx.paths).await?;
    let message = match left.revoked {
        true => "Left the network; the hub revoked this machine's credential".to_owned(),
        false => format!(
            "Left the network, but the hub could not be reached; run shoal network revoke {} there",
            left.membership.member
        ),
    };
    ctx.emit_styled(Style::Success, &message, left)?;
    Ok(0)
}

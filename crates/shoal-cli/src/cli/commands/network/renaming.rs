use anyhow::Result;
use shoal_protocol::hub::Renamed;

use crate::{
    cli::{
        args::network::NetworkRenameArgs,
        context::CommandContext,
        leaf::{Effect, LeafCommand},
        output::Style,
    },
    time::UnixTime,
};

impl LeafCommand for NetworkRenameArgs {
    const PATH: &'static [&'static str] = &["network", "rename"];
    const EFFECT: Effect = Effect::Action;
    type Output = Renamed;
}

pub(super) async fn rename(
    ctx: &CommandContext<NetworkRenameArgs>,
    args: NetworkRenameArgs,
) -> Result<i32> {
    let renamed = crate::client::hub::rename(&ctx.paths, args.member, args.name).await?;
    let message = renamed_message(&renamed, UnixTime::now());
    ctx.emit_styled(Style::Success, &message, renamed)?;
    Ok(0)
}

/// The rename, then each setting another machine fetched from the renamed
/// one, whose `on` may still name it by the name it had.
fn renamed_message(renamed: &Renamed, now: UnixTime) -> String {
    let member = &renamed.member;
    let number = match member.number.get() {
        0 => String::new(),
        number => format!("{number} "),
    };
    let mut message = format!(
        "Renamed machine {number}{} to {} ({})",
        renamed.previous, member.name, member.id
    );
    if !renamed.fetched_from.is_empty() {
        message.push_str(&format!(
            "\nOther machines fetched these settings from {0}; change on = \"{0}\" to on = \"{1}\" in their config:",
            renamed.previous, member.name
        ));
    }
    for fetched in &renamed.fetched_from {
        message.push_str(&format!(
            "\n  {} on {}, last {}",
            fetched.setting,
            fetched.requester,
            fetched.last_at.local_ago(now)
        ));
    }
    message
}

#[cfg(test)]
mod tests;

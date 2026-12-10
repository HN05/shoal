use anyhow::Result;

use crate::{
    cli::{
        args::network::NetworkPairArgs,
        context::CommandContext,
        leaf::{Effect, LeafCommand},
        output::{Palette, Style},
    },
    client::output::hub::Paired,
};

impl LeafCommand for NetworkPairArgs {
    const PATH: &'static [&'static str] = &["network", "pair"];
    const EFFECT: Effect = Effect::Action;
    type Output = Paired;
}

pub(super) async fn pair(ctx: &CommandContext<NetworkPairArgs>) -> Result<i32> {
    let pairing = crate::client::hub::pair(&ctx.paths).await?;
    let url = &pairing.code.url;
    let warnings = (url.unencrypted_remote())
        .then(|| {
            format!(
                "{url} is http:// to another machine, so links cross the network unencrypted; put a proxy or tunnel with TLS in front of the listener and set [machine.hub] url to its https:// address"
            )
        })
        .into_iter()
        .collect();
    let join = pairing.code.join_command();
    let installer = pairing.code.installer();
    let paired = Paired {
        pairing,
        join,
        installer,
        warnings,
    };
    ctx.show(paired, |paired| {
        let palette = Palette::stdout(false);
        outln!(
            "On the machine to join, run this by {}; it admits one join:",
            paired.pairing.expires_at.local_minutes()
        );
        outln!("  {}", palette.paint(Style::Heading, &paired.join));
        outln!("On a computer without Shoal, run instead:");
        outln!("  {}", paired.installer);
        for warning in &paired.warnings {
            eprintln!(
                "{} {warning}",
                Palette::stderr(false).paint(Style::Warning, "warning:")
            );
        }
    })?;
    Ok(0)
}

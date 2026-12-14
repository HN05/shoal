use anyhow::Result;
use futures_util::future::join_all;
use shoal_protocol::{
    model::Located,
    priority::Priority,
    protocol::SpaceChange,
    space_names::{SpaceName, SpaceSelector},
};

use crate::{
    cli::{args::space::SetArgs, context::CommandContext, ui},
    client::output::spaces::SpaceEdits,
};

pub(super) async fn set_below(
    ctx: &CommandContext<SetArgs>,
    space: SpaceSelector,
    name: Option<SpaceName>,
    priority: Priority,
) -> Result<i32> {
    let located = crate::client::spaces::select(&ctx.paths, vec![space], Vec::new(), true).await?;
    let mut root_name = name;
    let sets = located.iter().map(|target| {
        let change = SpaceChange {
            name: root_name.take(),
            priority: Some(priority),
            ..Default::default()
        };
        super::apply(ctx, SpaceSelector::id(target.id()), change)
    });
    let results = join_all(sets).await;
    let mut report = ui::Report::new("edit");
    for (space, result) in located.iter().zip(results) {
        match result {
            Ok(set) => report.done(ctx, &super::message(&set), set),
            Err(error) => report.failed(ctx, &label(space), &error),
        }
    }
    report.finish(ctx, "", |set, failed| SpaceEdits { set, failed })
}

fn label(space: &Located) -> String {
    match space {
        Located::Here(space) => space.name.to_string(),
        Located::Elsewhere { space, machine } => crate::cli::commands::space_selection::on_machine(
            &space.space.name,
            Some(&machine.name),
        ),
    }
}

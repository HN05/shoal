use crate::cli::args::space_arg::ItemSpace;
use std::ffi::OsString;

use anyhow::Result;
use shoal_protocol::{
    change_log::{RecordLine, Sequence},
    space_names::SpaceSelector,
};

use crate::{
    cli::{
        args::service::DaemonDumpArgs,
        context::{CommandContext, json_line},
        leaf::{Effect, LeafCommand},
        ui,
    },
    client::{
        change_log::{self, Entries},
        output::daemon::Dumped,
    },
    installed::{
        self,
        arguments::{arguments, replace_option, without_option},
    },
};

impl LeafCommand for DaemonDumpArgs {
    const PATH: &'static [&'static str] = &["daemon", "dump"];
    const EFFECT: Effect = Effect::Read;
    type Output = Dumped;
}

pub(super) async fn run(ctx: &CommandContext<DaemonDumpArgs>, args: DaemonDumpArgs) -> Result<i32> {
    if let Some(path) = args.database {
        change_log::copy_store(&ctx.paths, std::path::absolute(path)?).await?;
        return Ok(0);
    }
    match args.records {
        true => print_records(ctx).await,
        false => print_entries(ctx, args).await,
    }
}

async fn print_records(ctx: &CommandContext<DaemonDumpArgs>) -> Result<i32> {
    for line in change_log::records(&ctx.paths).await? {
        let printed = match line {
            RecordLine::State(at) => json_line::<DaemonDumpArgs, _>(at)?,
            RecordLine::Record(record) => json_line::<DaemonDumpArgs, _>(record)?,
        };
        outln!("{printed}");
    }
    Ok(0)
}

async fn print_entries(ctx: &CommandContext<DaemonDumpArgs>, args: DaemonDumpArgs) -> Result<i32> {
    let after = args.since.unwrap_or(Sequence::START);
    let space = ui::given_space(ctx, args.space, args.by_item).await?;
    let mut entries = Entries::new(after, space, args.class);
    loop {
        // The installed release prints on from the entries this one printed,
        // of the space they named.
        let (cursor, space) = (entries.cursor(), entries.space().cloned());
        installed::resume_with(move || resumed(arguments(), cursor, space));
        let Some(entry) = entries.next(&ctx.paths).await? else {
            return Ok(0);
        };
        outln!("{}", json_line::<DaemonDumpArgs, _>(entry)?);
    }
}

/// The command's `arguments`, resumed after `cursor` in `space`, which
/// replaces the space either spelling of the option named.
fn resumed(
    arguments: Vec<OsString>,
    cursor: Sequence,
    space: Option<SpaceSelector>,
) -> Vec<OsString> {
    let arguments = replace_option(arguments, "--since", &cursor.to_string());
    let Some(space) = space else {
        return arguments;
    };
    let arguments = without_option(arguments, "-s");
    let arguments = (ItemSpace::FLAGS.iter())
        .fold(arguments, |arguments, flag| without_option(arguments, flag));
    replace_option(arguments, "--space", &space.to_string())
}

#[cfg(test)]
mod tests;

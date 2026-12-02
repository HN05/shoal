//! `shoal daemon dump`: the store's change log, as JSON lines.
use anyhow::Result;
use shoal_protocol::change_log::{Entry, Sequence};

use crate::{
    cli::{
        args::service::DaemonDumpArgs,
        context::{CommandContext, json_line},
        leaf::LeafCommand,
    },
    client::change_log::Entries,
    installed::{self, arguments::arguments_with},
};

impl LeafCommand for DaemonDumpArgs {
    const PATH: &'static [&'static str] = &["daemon", "dump"];
    type Output = Entry;
}

pub(super) async fn run(ctx: &CommandContext<DaemonDumpArgs>, args: DaemonDumpArgs) -> Result<i32> {
    let after = args.since.unwrap_or(Sequence::START);
    let mut entries = Entries::new(after, args.space, args.class);
    loop {
        // The installed release prints on from the entries this one printed.
        let cursor = entries.cursor();
        installed::resume_with(move || arguments_with("--since", Some(cursor)));
        let Some(entry) = entries.next(&ctx.paths).await? else {
            return Ok(0);
        };
        outln!("{}", json_line::<DaemonDumpArgs, _>(entry)?);
    }
}

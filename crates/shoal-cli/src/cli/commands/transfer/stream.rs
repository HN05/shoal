//! A move to standard output, which needs this command until it copied the
//! package. The daemon holds a move's package for it, and claims the move
//! while the command reads it, so a command that goes before leaves the space
//! to the daemon to finish.
use std::{
    io::Write as _,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};

use crate::cli::context::Context;
use crate::transfer::{MoveDestination, MoveOrder, MoveReport, SpaceMoved};
use shoal_protocol::{protocol::HeldPackageOf, space_names::SpaceSelector};
use shoal_workers::moves::{self, Planned};

pub(super) struct Streaming {
    package: PathBuf,
    /// The daemon holds a move of the space here, through which the package
    /// is read; a copy, a removed space's record and another machine's space
    /// leave only the file.
    moved_here: bool,
}

impl Streaming {
    /// Refused where ending the spaces would end this command first.
    pub(super) async fn start(ctx: &Context, order: &MoveOrder) -> Result<Option<Self>> {
        let MoveDestination::Client { path } = &order.destination else {
            return Ok(None);
        };
        ensure_survives(ctx, order).await?;
        let package = path.clone();
        let space = order.spaces.first().context("a move takes a space")?;
        let moved_here = !order.keep
            && !moves::runs_elsewhere(&ctx.paths, order).await?
            && !moves::takes_record(&ctx.paths, space).await;
        Ok(Some(Self {
            package,
            moved_here,
        }))
    }

    pub(super) async fn deliver(
        self,
        ctx: &Context,
        order: &MoveOrder,
        report: MoveReport,
    ) -> Result<i32> {
        let [moved] = report.moved.as_slice() else {
            let failed = report.failed.first().map(|failed| failed.error.as_str());
            anyhow::bail!("{}", failed.unwrap_or("the move wrote no package"));
        };
        match self.moved_here {
            true => read_to_stdout(ctx, moved).await?,
            false => copy_to_stdout(&self.package)?,
        }
        if !order.keep {
            end_moved_space(ctx, moved).await?;
        }
        eprintln!("Exported {}", exported(order, moved));
        Ok(0)
    }
}

fn copy_to_stdout(path: &Path) -> Result<()> {
    let mut file = std::fs::File::open(path)?;
    crate::stdout::write(|stdout| {
        std::io::copy(&mut file, stdout)?;
        stdout.flush()
    })?;
    Ok(())
}

/// Through the daemon, under the move's claim, so it never finishes the move
/// while this command still copies it.
async fn read_to_stdout(ctx: &Context, moved: &SpaceMoved) -> Result<()> {
    let space = SpaceSelector::id(&moved.id);
    let ticket = (moved.ticket.clone()).context("the move named no package to read")?;
    let mut stdout = Stdout;
    let of = HeldPackageOf::Move(ticket);
    let read = crate::client::transfer::read_held_package(&ctx.paths, space, of, &mut stdout);
    match read.await {
        Ok(()) => crate::stdout::flush(),
        // A reader that went ends the command as a closed standard output
        // does wherever it prints.
        Err(error) if stdout_closed(&error) => Err(crate::stdout::StdoutClosed.into()),
        Err(error) => Err(error),
    }
}

/// Whether `error` is standard output's reader going away.
fn stdout_closed(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe)
    })
}

/// Standard output, which a package read writes into as it arrives.
struct Stdout;

impl std::io::Write for Stdout {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        std::io::stdout().lock().write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stdout().lock().flush()
    }
}

/// A removed space's record stays where it is kept.
async fn end_moved_space(ctx: &Context, moved: &SpaceMoved) -> Result<()> {
    if moves::takes_record(&ctx.paths, &moved.id).await {
        return Ok(());
    }
    let selector = SpaceSelector::id(&moved.id);
    let ticket = (moved.ticket.clone()).context("the move named no ticket to end it with")?;
    let Err(error) = crate::client::transfer::end_moved(&ctx.paths, selector, (ticket, None)).await
    else {
        return Ok(());
    };
    let space = crate::client::spaces::shown(&ctx.paths, &moved.id).await;
    Err(error.context(format!(
        "it now exists where it runs and wherever its package went; once the work you want is there, shoal rm {space} removes it there"
    )))
}

fn exported(order: &MoveOrder, moved: &SpaceMoved) -> String {
    match order.keep {
        true => format!("a copy of {}", moved.name),
        false => moved.name.to_string(),
    }
}

async fn ensure_survives(ctx: &Context, order: &MoveOrder) -> Result<()> {
    // Another machine's space runs neither this process nor its terminal.
    if moves::runs_elsewhere(&ctx.paths, order).await? {
        return Ok(());
    }
    for planned in moves::plan(&ctx.paths, order).await? {
        let Planned::Ending { checked, .. } = planned else {
            continue;
        };
        let carried = (checked.carried.iter()).map(|space| (&space.id, space.name.as_str()));
        for (id, name) in std::iter::once((checked.id(), checked.name().as_str())).chain(carried) {
            ensure!(
                crate::env::own_space(&ctx.env).as_ref() != Some(id),
                "this process runs in {name}, which the move ends before the package reaches standard output; move it to a file with -o, or from another terminal"
            );
            ensure!(
                !shoal_workers::hosting::closes_with(ctx.caller(), id).await?,
                "this terminal closes when the move ends {name}, ending the stream; move it to a file with -o, or from another terminal"
            );
        }
    }
    Ok(())
}

use std::io::{IsTerminal as _, Write as _};
use std::pin::pin;
use std::time::Duration;

use anyhow::{Result, ensure};
use shoal_protocol::view_rows::names_one_section;
use shoal_selectors::Path;

use super::{Asked, partial, render, request, table, warn, warning, with_own_sessions};
use crate::cli::{args::items::ViewArgs, context::CommandContext};
use crate::client::entity_views::ViewRequest;
use crate::client::live_views::LiveView;
use crate::client::output::view::{EntityView, LiveChange, Views};
use crate::stdout;

/// How often a view that has nothing to print checks that its caller still
/// reads it.
const READER_CHECK: Duration = Duration::from_secs(1);

const CLEAR_SCREEN: &str = "\x1b[H\x1b[2J";

/// Prints what `paths` reach and each change of it until it is stopped or
/// its output is closed.
pub(in crate::cli::commands) async fn show(
    ctx: &CommandContext<ViewArgs>,
    paths: Vec<Path>,
    asked: Asked,
) -> Result<i32> {
    let paged = asked.limit.is_some() || asked.after.is_some();
    let request = request(ctx, paths, asked).await?;
    ensure!(
        !paged || names_one_section(&request.paths),
        "--live shows every entity; --limit and --after page only a section of one"
    );
    let opened = LiveView::open(ctx.paths.clone(), request.clone());
    let (mut live, first) = ctx.progress("Reading", opened).await?;
    let mut shown = Shown {
        ctx,
        request: &request,
        views: Vec::new().into(),
    };
    shown.print(vec![first]).await?;
    loop {
        let changes = while_read(live.next()).await?;
        shown.print(changes).await?;
    }
}

/// `work`'s result, unless the reader of stdout goes first.
async fn while_read<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    let mut work = pin!(work);
    loop {
        tokio::select! {
            done = &mut work => return done,
            () = tokio::time::sleep(READER_CHECK) => stdout::check_open()?,
        }
    }
}

struct Shown<'a> {
    ctx: &'a CommandContext<ViewArgs>,
    request: &'a ViewRequest,
    /// What a terminal shows now.
    views: Views,
}

impl Shown<'_> {
    /// A line per change in JSON. A terminal shows the whole view again, and
    /// any other output what each change says.
    async fn print(&mut self, changes: Vec<LiveChange>) -> Result<()> {
        let redrawn = !self.ctx.json && std::io::stdout().is_terminal();
        for mut change in changes {
            for view in views_of(&mut change) {
                with_own_sessions(self.ctx, view).await;
            }
            match redrawn {
                true => self.views.apply(change),
                false => self.ctx.show(change, |change| self.print_text(change))?,
            }
        }
        if redrawn {
            stdout::write(|stdout| stdout.write_all(CLEAR_SCREEN.as_bytes()))?;
            for note in partial(&self.views.partial, &self.views.views) {
                outln!("{}", warning(note));
            }
            render::views(&self.views, self.request, false);
        }
        stdout::flush()
    }

    fn print_text(&self, change: &LiveChange) {
        match change {
            LiveChange::Snapshot(views) => {
                warn(partial(&views.partial, &views.views));
                render::views(views, self.request, false);
            }
            LiveChange::Added { view, .. } | LiveChange::Changed { view } => {
                let view = std::slice::from_ref(view.as_ref());
                warn(partial(&[], view));
                render::entities(view, self.request, false);
            }
            LiveChange::Moved {
                selector,
                entity,
                index,
            } => {
                let name = table::name(*selector, entity);
                outln!("{name}  moved to position {}", index + 1);
            }
            LiveChange::Removed { selector, entity } => {
                outln!("{}  no longer listed", table::name(*selector, entity));
            }
            LiveChange::Partial { partial } => warn(partial.iter().collect()),
        }
    }
}

fn views_of(change: &mut LiveChange) -> &mut [EntityView] {
    match change {
        LiveChange::Snapshot(views) => &mut views.views,
        LiveChange::Added { view, .. } | LiveChange::Changed { view } => {
            std::slice::from_mut(view.as_mut())
        }
        LiveChange::Moved { .. } | LiveChange::Removed { .. } | LiveChange::Partial { .. } => {
            &mut []
        }
    }
}

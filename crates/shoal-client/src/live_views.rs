//! A view kept current: it reads everything its paths reach again after the
//! daemon's commits, and after a while for what no commit tells of, such as
//! another machine's memory, and gives what differs. Dropping it ends it.
use std::time::Duration;

use anyhow::Result;
use shoal_protocol::change_log::Sequence;
use shoal_protocol::following::{Pace, Shown};
use shoal_protocol::protocol::OverviewMethod;

use crate::clock::{Instant, sleep, timeout_at};
use crate::connection::{
    Daemon, after_restart, await_reply, is_unreachable, not_found, scope_denied, stream_closed,
};
use crate::entity_views::{self, Unread, ViewRequest};
use crate::output::view::{Details, EntityView, LiveChange, Views};
use members::Members;

mod members;

/// How many times as long as a read took the next one waits, so that a slow
/// one, such as of many diffs, does not keep the machine busy.
const REST: u32 = 4;

/// A view that follows what its paths reach.
pub struct LiveView<D> {
    daemon: D,
    view: ViewRequest,
    members: Members,
    last: Read,
}

/// A read of the view, or a try that failed.
#[derive(Debug, Clone, Copy)]
struct Read {
    /// The last commit before it.
    commit: Sequence,
    started: Instant,
    took: Duration,
    /// When the next one follows it.
    pace: Pace,
}

impl<D: Daemon> LiveView<D> {
    /// Follow every entity `view` asks for, whatever its page, starting
    /// with a [`LiveChange::Snapshot`]. Where the paths name one thing
    /// alone, failing to read it now fails.
    pub async fn open(daemon: D, view: ViewRequest) -> Result<(Self, LiveChange)> {
        // The commit comes first, so one made during the read makes the next.
        let commit = commit_other_than(&daemon, None).await?;
        let started = Instant::now();
        let views = entity_views::read_every(&daemon, &view, view.unread()).await?;
        let live = Self {
            members: Members::of(&views)?,
            last: Read {
                commit,
                started,
                took: started.elapsed(),
                pace: Pace::of(&view.paths, views.views.iter().map(shown)),
            },
            daemon,
            view,
        };
        Ok((live, LiveChange::Snapshot(views)))
    }

    /// The next changes, at least one, across daemon restarts. A read that
    /// fails keeps what the view held, until an entity the paths name by its
    /// selector is gone, which fails.
    pub async fn next(&mut self) -> Result<Vec<LiveChange>> {
        loop {
            self.until_due().await?;
            let commit = commit_other_than(&self.daemon, None).await?;
            let (started, read) = self.read().await?;
            let changes = match read {
                Ok(views) => {
                    self.last.pace = Pace::of(&self.view.paths, views.views.iter().map(shown));
                    self.members.advance(views)?
                }
                Err(error) => self.members.unread(format!(
                    "the view shows what it read last, since it cannot be read now: {error:#}"
                )),
            };
            self.last = Read {
                commit,
                started,
                took: started.elapsed(),
                pace: self.last.pace,
            };
            if !changes.is_empty() {
                return Ok(changes);
            }
        }
    }

    /// What the paths reach now, or why that cannot be read now, with when
    /// the read started. Fails where no later read would do better.
    async fn read(&self) -> Result<(Instant, Result<Views>)> {
        after_restart(|| async {
            let started = Instant::now();
            match entity_views::read_every(&self.daemon, &self.view, Unread::Stated).await {
                Err(error) if !passes(&error) => Err(error),
                read => Ok((started, read)),
            }
        })
        .await
    }

    async fn until_due(&self) -> Result<()> {
        let Read {
            commit,
            started,
            took,
            pace,
        } = self.last;
        let commit = commit_other_than(&self.daemon, Some(commit));
        if let Ok(commit) = timeout_at(started + pace.idle, commit).await {
            commit?;
        }
        let earliest = started + pace.apart.max(took * REST);
        sleep(earliest.saturating_duration_since(Instant::now())).await;
        Ok(())
    }
}

/// Whether a later read may do without `error`, such as a forge's: what the
/// view names is not gone, and the daemon answered.
fn passes(error: &anyhow::Error) -> bool {
    let unanswered = is_unreachable(error) || stream_closed(error) || scope_denied(error);
    !unanswered && !not_found(error)
}

fn shown(view: &EntityView) -> Shown<'_> {
    let line = match &view.details {
        Some(Details::Overview(overview)) => Some(&overview.line.line),
        _ => view.line.as_ref(),
    };
    Shown {
        entity: &view.entity,
        line,
        state: line.is_some() || view.details.is_some(),
    }
}

async fn commit_other_than(daemon: &impl Daemon, after: Option<Sequence>) -> Result<Sequence> {
    let method = || OverviewMethod::AwaitCommit { after };
    await_reply(daemon, method, false).await?.try_into()
}

#[cfg(test)]
mod tests;

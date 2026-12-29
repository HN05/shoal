use anyhow::{Result, bail};
use futures_util::future::{BoxFuture, FutureExt as _};
use futures_util::{StreamExt as _, stream};
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::entities::{Entity, Page};
use shoal_protocol::status_lines::{Line, StatusLine, StatusLines, TaskLine};
use shoal_selectors::{Query, Reader, Selector};

use crate::daemon::Daemon;
use crate::sets::{self, Candidate, Graph};

mod items;
pub(crate) use items::ReadPr;
mod numbered;
mod spaces;

const CONCURRENT_READS: usize = 8;

/// The status line of each entity on the page `page` of those `selectors`
/// name, as [`crate::resolve_set`] pages them. A line whose state cannot be
/// read says why, and leaves the other lines as they are. A task's space
/// has a line only where one selector names it alone.
pub async fn status_lines(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: Option<&SpaceId>,
    selectors: &[Query],
    page: &Page,
) -> Result<StatusLines> {
    let mut paged = match sets::paged(daemon, caller, context, selectors, page).await {
        Ok(paged) => paged,
        Err(refusal) => return task_line(daemon, caller, selectors, refusal).await,
    };
    let graph = match paged.graph {
        Some(graph) => graph,
        None => {
            let graph = sets::load(daemon, caller).await?;
            paged.partial.extend(graph.partial.iter().cloned());
            graph
        }
    };
    let describing = Describing {
        daemon,
        caller,
        graph: &graph,
        reader: paged.context.reader,
    };
    // Boxed, each read is a `Send` future the daemon's tasks can hold.
    let reads: Vec<BoxFuture<'_, StatusLine>> = (paged.shown.iter())
        .map(|candidate| describing.status_line(candidate).boxed())
        .collect();
    let lines = stream::iter(reads)
        .buffered(CONCURRENT_READS)
        .collect()
        .await;
    Ok(StatusLines {
        lines,
        total: paged.total,
        next: paged.next.map(|next| paged.context.reader.read(next)),
        partial: paged.partial,
    })
}

/// The line of the task's space that `selectors` name as their one
/// selector, which sets refuse; `refusal` for any other selectors.
async fn task_line(
    daemon: &dyn Daemon,
    caller: &Caller,
    selectors: &[Query],
    refusal: anyhow::Error,
) -> Result<StatusLines> {
    let [Query::One(selector @ Selector::Space(number))] = selectors else {
        return Err(refusal);
    };
    let Some((_, line)) = task(daemon, caller, *number).await? else {
        return Err(refusal);
    };
    Ok(StatusLines {
        lines: vec![StatusLine {
            selector: *selector,
            line,
        }],
        total: 1,
        next: None,
        partial: Vec::new(),
    })
}

/// The task's space `number` with its line, which the caller must read;
/// none where that number names no task's space.
pub(crate) async fn task(
    daemon: &dyn Daemon,
    caller: &Caller,
    number: SpaceNumber,
) -> Result<Option<(Entity, Line)>> {
    let Some(task) = daemon.spaces().task(number).await? else {
        return Ok(None);
    };
    let message = format!("{} is not a space you read", Selector::Space(number));
    daemon
        .reach()
        .ensure_reads(caller, &task.id, message)
        .await?;
    let line = Line::Task(TaskLine {
        name: task.name.clone(),
        task: task.task,
        status: task.status,
    });
    let (id, name) = (task.id, task.name);
    Ok(Some((Entity::Space { id, name }, line)))
}

pub(crate) struct Describing<'a> {
    pub daemon: &'a dyn Daemon,
    pub caller: &'a Caller,
    pub graph: &'a Graph,
    pub reader: Reader,
}

impl Describing<'_> {
    pub(crate) async fn status_line(&self, candidate: &Candidate) -> StatusLine {
        let line = match self.line(candidate).await {
            Ok(line) => line,
            Err(error) => Line::Unread {
                error: format!("{error:#}"),
            },
        };
        StatusLine {
            selector: self.reader.read(candidate.selector),
            line,
        }
    }

    pub(crate) async fn line(&self, candidate: &Candidate) -> Result<Line> {
        Ok(match (candidate.selector, &candidate.entity) {
            (_, Entity::Space { id, .. }) => Line::Space(self.space(id).await?),
            (_, Entity::Machine { id, .. }) => Line::Machine(self.machine(id).await?),
            (Selector::Repository(number), _) => Line::Repository(self.repository(number).await?),
            (Selector::Issue(item), Entity::Item { url }) => {
                Line::Issue(self.issue(item, url).await?)
            }
            (Selector::Pr(item), Entity::Item { .. }) => Line::Pr(self.pr(item).await?.line),
            (Selector::Ci(item), Entity::Item { .. }) => Line::Ci(self.run(item).await?),
            (_, Entity::Thread { number }) => Line::Thread(self.thread(*number).await?),
            (_, Entity::Alert { number }) => Line::Alert(self.alert(*number).await?),
            (_, Entity::Approval { number }) => Line::Approval(self.approval(*number).await?),
            (_, Entity::ThreadPost { thread, number }) => {
                Line::Post(self.post(*thread, *number).await?)
            }
            (_, Entity::Review { workspace, number }) => {
                Line::Review(self.review(workspace, *number).await?)
            }
            (selector, _) => bail!("{selector} names no entity of its kind"),
        })
    }
}

#[cfg(test)]
mod tests;

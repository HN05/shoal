use std::path::Path;

use anyhow::{Result, bail};
use shoal_daemon_base::callers::Caller;
use shoal_protocol::entities::{Entity, Page};
use shoal_protocol::references::{MAX_MEMBERS, Mention, Mentioned};
use shoal_protocol::status_lines::Line;
use shoal_selectors::{Query, Referent, ReviewItem, Reviewed, Selector, Written};

use crate::daemon::Daemon;
use crate::lines::Describing;
use crate::sets::{self, Candidate};

/// The entities the reference `written` names for `caller`, writing in its
/// current space, which the user's working directory `directory` decides,
/// as they stand now, its selectors in full. A reference to one entity that
/// names none, or that cannot be read, is refused; a set keeps its first
/// [`MAX_MEMBERS`] members and counts the rest.
pub async fn mention(
    daemon: &dyn Daemon,
    caller: &Caller,
    directory: Option<&Path>,
    written: Written,
) -> Result<Mention> {
    let query = match written.referent {
        Referent::Query(query) => query,
        Referent::Current(current) => {
            let resolved = crate::resolve_current(daemon, caller, directory, current).await?;
            Query::One(resolved.selector)
        }
    };
    let space = crate::current::current_space(daemon, caller, directory).await?;
    let context = space.and_then(|space| space.id.unless_root());
    let page = Page {
        limit: Some(MAX_MEMBERS as u32),
        after: None,
    };
    let paged = sets::paged(
        daemon,
        caller,
        context.as_ref(),
        std::slice::from_ref(&query),
        &page,
    )
    .await?;
    let graph = match paged.graph {
        Some(graph) => graph,
        None => sets::load(daemon, caller).await?,
    };
    let describing = Describing {
        daemon,
        caller,
        graph: &graph,
        reader: paged.context.reader,
    };
    let mut entities = Vec::with_capacity(paged.shown.len());
    for candidate in &paged.shown {
        let (line, numbers) = describing.described(candidate).await;
        if let (Query::One(_), Some(Line::Unread { error })) = (&query, &line) {
            bail!("{} cannot be read: {error}", candidate.selector);
        }
        entities.push(mentioned(candidate, line.as_ref(), numbers));
    }
    Ok(Mention {
        written: written.selector,
        selector: query.whole_for(&paged.context.reader),
        entities,
        total: paged.total,
    })
}

impl Describing<'_> {
    /// The status line of `candidate`, and every number of a thread. A post
    /// or review of an issue or PR has none, so it has the issue's or PR's
    /// only when that cannot be read.
    async fn described(&self, candidate: &Candidate) -> (Option<Line>, Vec<Selector>) {
        match &candidate.entity {
            Entity::Thread { number } => match self.read_thread(*number).await {
                Ok(thread) => {
                    let numbers = (thread.numbers.iter())
                        .map(|party| party.number.thread())
                        .collect();
                    (Some(Line::Thread(self.thread_line(thread))), numbers)
                }
                Err(error) => (Some(unread(&error)), Vec::new()),
            },
            Entity::ItemPost { url, .. } | Entity::PrReview { url, .. } => {
                let followed = Candidate {
                    selector: followed(candidate.selector),
                    entity: Entity::Item { url: url.clone() },
                    holds: Vec::new(),
                    shared: None,
                    queue_position: None,
                };
                match self.status_line(&followed).await.line {
                    unread @ Line::Unread { .. } => (Some(unread), Vec::new()),
                    _ => (None, Vec::new()),
                }
            }
            _ => (Some(self.status_line(candidate).await.line), Vec::new()),
        }
    }
}

/// The issue or PR whose post or review `selector` names.
fn followed(selector: Selector) -> Selector {
    match selector {
        Selector::Post(post) => post.conversation.selector(),
        Selector::Review(ReviewItem {
            reviewed: Reviewed::Pr(pr),
            ..
        }) => Selector::Pr(pr),
        other => other,
    }
}

/// `candidate` as a reference names it: its whole selector, the `numbers`
/// of a thread, and its name, state and URL where it has them: an issue's
/// or PR's for a post or review of it.
fn mentioned(candidate: &Candidate, line: Option<&Line>, numbers: Vec<Selector>) -> Mentioned {
    let url = match &candidate.entity {
        Entity::Item { url } | Entity::ItemPost { url, .. } | Entity::PrReview { url, .. } => {
            Some(url.to_string())
        }
        _ => None,
    };
    Mentioned {
        selector: candidate.selector,
        numbers,
        kind: Selector::kind(&candidate.selector),
        name: line.and_then(Line::name),
        state: line.and_then(Line::state),
        url,
    }
}

fn unread(error: &anyhow::Error) -> Line {
    Line::Unread {
        error: format!("{error:#}"),
    }
}

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use anyhow::{Result, bail};
use futures_util::future::{BoxFuture, FutureExt as _};
use futures_util::{StreamExt as _, stream};
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::Page;
use shoal_protocol::field_rows::{Field, FieldRow, FieldRows};
use shoal_selectors::{Entities, Member, Path, Property, Query, Selector};

use crate::daemon::Daemon;
use crate::lines::Describing;
use crate::sets::{self, Candidate, Finding, Shared};

const CONCURRENT_READS: usize = 8;

/// The properties `paths` name of each entity on the page `page` of those
/// they reach, as [`crate::resolve_set`] pages them. An entity several
/// paths reach is one row with the properties of each. A row whose
/// properties cannot be read says why, and the other rows stay.
pub async fn field_rows(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: Option<&SpaceId>,
    paths: &[Path],
    page: &Page,
) -> Result<FieldRows> {
    let mut finding = Finding::of(daemon, caller, context).await?;
    let mut found = Vec::new();
    let mut named: HashMap<Reached, Vec<Property>> = HashMap::new();
    for path in paths {
        let (query, property) = property_path(path)?;
        for candidate in finding.found(query).await? {
            let properties = named.entry(Reached::of(&candidate)).or_default();
            if !properties.contains(&property) {
                properties.push(property);
            }
            found.push(candidate);
        }
    }
    let mut paged = finding.paged(found, page);
    let graph = match paged.graph.take() {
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
    let reads: Vec<BoxFuture<'_, FieldRow>> = (paged.shown.iter())
        .map(|candidate| {
            let properties = named
                .get(&Reached::of(candidate))
                .map_or(&[][..], Vec::as_slice);
            describing.row(candidate, properties).boxed()
        })
        .collect();
    let rows = stream::iter(reads)
        .buffered(CONCURRENT_READS)
        .collect()
        .await;
    Ok(FieldRows {
        rows,
        total: paged.total,
        next: paged.next.map(|next| paged.context.reader.read(next)),
        partial: paged.partial,
    })
}

/// An entity as paths reach it: a thread that several spaces number by
/// its one canonical number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Reached {
    Shared(Shared),
    Selector(Selector),
}

impl Reached {
    fn of(candidate: &Candidate) -> Self {
        match candidate.shared {
            Some(shared) => Self::Shared(shared),
            None => Self::Selector(candidate.selector),
        }
    }
}

/// The entities `path` starts from and the property it names of each; the
/// client resolves a current entity before it asks.
fn property_path(path: &Path) -> Result<(&Query, Property)> {
    match (&path.entities, &path.member) {
        (Entities::Query(query), Some(Member::Property(property))) => Ok((query, *property)),
        _ => bail!("`{path}` names no property of an entity a selector names"),
    }
}

impl Describing<'_> {
    async fn row(&self, candidate: &Candidate, properties: &[Property]) -> FieldRow {
        let selector = self.reader.read(candidate.selector);
        match self.held(candidate).await {
            Ok(held) => FieldRow {
                selector,
                fields: (properties.iter())
                    .map(|&property| Field {
                        property,
                        value: held.value(property),
                    })
                    .collect(),
                error: None,
            },
            Err(error) => FieldRow {
                selector,
                fields: Vec::new(),
                error: Some(format!("{error:#}")),
            },
        }
    }
}

#[cfg(test)]
mod tests;

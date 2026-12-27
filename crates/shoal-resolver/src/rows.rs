use std::borrow::Cow;
use std::collections::HashMap;

use anyhow::{Result, bail};
use futures_util::future::{BoxFuture, FutureExt as _};
use futures_util::{StreamExt as _, stream};
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::Page;
use shoal_protocol::view_rows::{
    Field, Layout, NamedSection, ViewRow, ViewRows, names_one_section,
};
use shoal_selectors::{Current, Entities, Member, Path, Property, Query, Reader, Selector};

use crate::daemon::Daemon;
use crate::lines::{self, Describing};
use crate::resolution::Context;
use crate::sets::{self, Candidate, Finding, Shared};

const CONCURRENT_READS: usize = 8;

#[derive(Debug, Clone, Copy)]
pub struct Viewing<'a> {
    pub paths: &'a [Path],
    pub layout: Layout,
    pub page: &'a Page,
}

/// What `paths` name of each entity on the page `page` of those they
/// reach, as [`crate::resolve_set`] pages them. An entity several paths
/// reach is one row with what each names. A row whose state or properties
/// cannot be read says why, and the other rows stay. A task's space has a
/// row only where one path names it alone.
pub async fn view_rows(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: Option<&SpaceId>,
    viewing: Viewing<'_>,
) -> Result<ViewRows> {
    let Viewing {
        paths,
        layout,
        page,
    } = viewing;
    let mut finding = Finding::of(daemon, caller, context).await?;
    let mut found = Vec::new();
    let mut named: HashMap<Reached, Named> = HashMap::new();
    for path in paths {
        let candidates = match finding.found(&*query(path)?).await {
            Ok(candidates) => candidates,
            Err(refusal) => return task_row(daemon, caller, paths, refusal).await,
        };
        for candidate in candidates {
            (named.entry(Reached::of(&candidate)).or_default()).add(path.member.as_ref());
            found.push(candidate);
        }
    }
    let mut paged = finding.paged(found, page);
    let details = layout.details(paged.total);
    let alone = names_one_section(paths);
    let reader = paged.context.reader;
    let shown: Vec<Shown<'_>> = (paged.shown.iter())
        .map(|candidate| {
            let named = named.remove(&Reached::of(candidate)).unwrap_or_default();
            let shows = named.shows(details, alone);
            Shown {
                candidate,
                named,
                shows,
            }
        })
        .collect();
    let rows = match (paged.graph.take(), shown.iter().any(Shown::reads_records)) {
        (_, false) => shown.into_iter().map(|shown| shown.row(reader)).collect(),
        (loaded, true) => {
            let graph = match loaded {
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
                reader,
            };
            described(&describing, shown).await
        }
    };
    Ok(ViewRows {
        rows,
        total: paged.total,
        next: paged.next.map(|next| reader.read(next)),
        partial: paged.partial,
    })
}

async fn described(describing: &Describing<'_>, shown: Vec<Shown<'_>>) -> Vec<ViewRow> {
    let reads: Vec<BoxFuture<'_, ViewRow>> = (shown.into_iter())
        .map(|shown| describing.row(shown).boxed())
        .collect();
    stream::iter(reads)
        .buffered(CONCURRENT_READS)
        .collect()
        .await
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

/// What the paths that reach one entity name of it, in their order.
#[derive(Debug, Default)]
struct Named {
    whole: bool,
    properties: Vec<Property>,
    sections: Vec<NamedSection>,
}

impl Named {
    /// What the row shows where entities named whole show their `details`
    /// and the paths name one section `alone`.
    fn shows(&self, details: bool, alone: bool) -> Shows {
        match (self.whole, self.sections.is_empty()) {
            (true, _) if details => Shows::Details,
            (true, _) => Shows::Line,
            (false, false) if !alone => Shows::Line,
            (false, _) => Shows::Members,
        }
    }

    fn add(&mut self, member: Option<&Member>) {
        let mut section = |section, entry, field| {
            let named = NamedSection {
                section,
                entry,
                field,
            };
            if !self.sections.contains(&named) {
                self.sections.push(named);
            }
        };
        match member {
            None => self.whole = true,
            Some(Member::Property(property)) if self.properties.contains(property) => {}
            Some(Member::Property(property)) => self.properties.push(*property),
            Some(Member::Section(named)) => section(*named, None, None),
            Some(Member::Entry {
                section: named,
                name,
            }) => section(*named, Some(name.clone()), None),
            Some(Member::Lease { kind, name }) => section(kind.section(), Some(name.clone()), None),
            Some(Member::LeaseValue { kind, name, field }) => {
                section(kind.section(), Some(name.clone()), Some(*field));
            }
        }
    }
}

/// What a row shows of the entity beside the members paths name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shows {
    Details,
    Line,
    Members,
}

/// An entity on the page with what its row holds.
struct Shown<'a> {
    candidate: &'a Candidate,
    named: Named,
    shows: Shows,
}

impl Shown<'_> {
    /// Whether the row holds the entity's status line or its properties.
    fn reads_records(&self) -> bool {
        self.shows == Shows::Line || !self.named.properties.is_empty()
    }

    /// The row without its status line and properties.
    fn row(self, reader: Reader) -> ViewRow {
        ViewRow {
            selector: reader.read(self.candidate.selector),
            entity: self.candidate.entity.clone(),
            detailed: self.shows == Shows::Details,
            line: None,
            fields: Vec::new(),
            error: None,
            sections: self.named.sections,
        }
    }
}

/// `paths` in full, with the owners that a reader in the space `context`
/// leaves out, so that they reach the same whoever reads them.
pub async fn whole_paths(
    daemon: &dyn Daemon,
    context: Option<&SpaceId>,
    paths: &[Path],
) -> Result<Vec<Path>> {
    let context = Context::of(daemon, context).await?;
    (paths.iter())
        .map(|path| {
            Ok(Path {
                entities: Entities::Query(query(path)?.whole_for(&context.reader)),
                member: path.member.clone(),
            })
        })
        .collect()
}

/// The entities `path` starts from. The client resolves a current entity
/// before it asks, except this machine, which is the daemon's own and names
/// itself `m.` in no network.
fn query(path: &Path) -> Result<Cow<'_, Query>> {
    match &path.entities {
        Entities::Query(query) => Ok(Cow::Borrowed(query)),
        Entities::Current(Current::Machine) => Ok(Cow::Owned(Query::One(Selector::ThisMachine))),
        Entities::Acting => bail!("`{path}` names no space, which the client resolves"),
        Entities::Current(_) => bail!("`{path}` names a current entity, which the client resolves"),
    }
}

/// The row of the task's space that `paths` name as their one entity,
/// which sets refuse; `refusal` for any other paths.
async fn task_row(
    daemon: &dyn Daemon,
    caller: &Caller,
    paths: &[Path],
    refusal: anyhow::Error,
) -> Result<ViewRows> {
    let [
        Path {
            entities: Entities::Query(Query::One(Selector::Space(number))),
            member: None,
        },
    ] = paths
    else {
        return Err(refusal);
    };
    let Some((entity, line)) = lines::task(daemon, caller, *number).await? else {
        return Err(refusal);
    };
    Ok(ViewRows {
        rows: vec![ViewRow {
            selector: Selector::Space(*number),
            entity,
            detailed: false,
            line: Some(line),
            fields: Vec::new(),
            error: None,
            sections: Vec::new(),
        }],
        total: 1,
        next: None,
        partial: Vec::new(),
    })
}

impl Describing<'_> {
    async fn row(&self, shown: Shown<'_>) -> ViewRow {
        let line = match shown.shows {
            Shows::Line => Some(self.status_line(shown.candidate).await.line),
            Shows::Details | Shows::Members => None,
        };
        let (fields, error) = self.fields(shown.candidate, &shown.named.properties).await;
        ViewRow {
            line,
            fields,
            error,
            ..shown.row(self.reader)
        }
    }

    /// The `properties` that could be read, and why any others could not.
    async fn fields(
        &self,
        candidate: &Candidate,
        properties: &[Property],
    ) -> (Vec<Field>, Option<String>) {
        if properties.is_empty() {
            return (Vec::new(), None);
        }
        let held = match self.held(candidate).await {
            Ok(held) => held,
            Err(error) => return (Vec::new(), Some(format!("{error:#}"))),
        };
        let mut fields = Vec::new();
        let mut unread = Vec::new();
        for &property in properties {
            match held.value(property) {
                Ok(value) => fields.push(Field { property, value }),
                Err(error) => unread.push(format!("{error:#}")),
            }
        }
        (fields, (!unread.is_empty()).then(|| unread.join("; ")))
    }
}

#[cfg(test)]
mod tests;

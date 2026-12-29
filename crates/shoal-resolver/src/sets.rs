use std::sync::Mutex;

use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::entities::{Entity, Members, Page, Resolved};
use shoal_selectors::{Kind, Query, Relation, Selector, Set, Walk, Way};

use crate::daemon::Daemon;
use crate::resolution::{Context, canonical_thread, one};
use shoal_protocol::refusal::{Reason, Refusal};

mod chains;
pub(crate) mod graph;
mod pages;
pub mod states;
pub(crate) mod steps;

use chains::Elsewhere;
pub(crate) use graph::{Candidate, Graph, Shared};
use steps::Stepping;

pub async fn whole_selectors(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: Option<&SpaceId>,
    selectors: &[Query],
) -> Result<(Vec<Selector>, Vec<String>)> {
    let found = paged(daemon, caller, context, selectors, &Page::default()).await?;
    Ok((
        found
            .shown
            .into_iter()
            .map(|candidate| candidate.selector)
            .collect(),
        found.partial,
    ))
}

pub async fn resolve_set(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: Option<&SpaceId>,
    selectors: &[Query],
    page: &Page,
) -> Result<Members> {
    let paged = paged(daemon, caller, context, selectors, page).await?;
    let reader = &paged.context.reader;
    let members = (paged.shown.into_iter())
        .map(|candidate| Resolved {
            selector: reader.read(candidate.selector),
            entity: candidate.entity,
        })
        .collect();
    Ok(Members {
        members,
        total: paged.total,
        next: paged.next.map(|next| reader.read(next)),
        partial: paged.partial,
    })
}

/// A page of what selectors name, with the context they resolved in and
/// the spaces, machines and repositories a set read, if any did.
pub(crate) struct Paged {
    pub context: Context,
    pub graph: Option<Graph>,
    pub shown: Vec<Candidate>,
    pub total: usize,
    pub next: Option<Selector>,
    pub partial: Vec<String>,
}

pub(crate) async fn paged(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: Option<&SpaceId>,
    selectors: &[Query],
    page: &Page,
) -> Result<Paged> {
    let mut finding = Finding::of(daemon, caller, context).await?;
    let mut found = Vec::new();
    for query in selectors {
        found.extend(finding.found(query).await?);
    }
    Ok(finding.paged(found, page))
}

/// What selectors name in one context, from one read of the spaces,
/// machines and repositories, which the first set makes.
pub(crate) struct Finding<'a> {
    daemon: &'a dyn Daemon,
    caller: &'a Caller,
    context: Context,
    graph: Option<Graph>,
    partial: Vec<String>,
}

impl<'a> Finding<'a> {
    pub(crate) async fn of(
        daemon: &'a dyn Daemon,
        caller: &'a Caller,
        context: Option<&SpaceId>,
    ) -> Result<Self> {
        Ok(Self {
            daemon,
            caller,
            context: Context::of(daemon, context).await?,
            graph: None,
            partial: Vec::new(),
        })
    }

    /// The entity or the members `query` names.
    pub(crate) async fn found(&mut self, query: &Query) -> Result<Vec<Candidate>> {
        let (daemon, caller) = (self.daemon, self.caller);
        match query {
            Query::One(selector) => {
                let (entity, selector) = one(daemon, caller, &self.context, *selector).await?;
                let shared = shared(daemon, caller, &entity).await?;
                Ok(vec![Candidate {
                    shared,
                    queue_position: None,
                    selector,
                    entity,
                    holds: Vec::new(),
                }])
            }
            Query::Set(set) => {
                let graph = match &mut self.graph {
                    Some(graph) => graph,
                    None => self.graph.insert(load(daemon, caller).await?),
                };
                if self.partial.is_empty() {
                    self.partial.extend(graph.partial.iter().cloned());
                }
                let (members, left_out) =
                    members(daemon, caller, &self.context, graph, set).await?;
                self.partial.extend(left_out);
                Ok(members)
            }
        }
    }

    /// The page `page` of `found`, each member once.
    pub(crate) fn paged(self, found: Vec<Candidate>, page: &Page) -> Paged {
        let page = Page {
            after: page.after.map(|after| self.context.reader.whole(after)),
            ..page.clone()
        };
        let (shown, total, next) = pages::paged(found, &page);
        Paged {
            context: self.context,
            graph: self.graph,
            shown,
            total,
            next,
            partial: self.partial,
        }
    }
}

/// The thread or post `entity` names, by its thread's canonical number,
/// which another selector may name too.
async fn shared(daemon: &dyn Daemon, caller: &Caller, entity: &Entity) -> Result<Option<Shared>> {
    Ok(match *entity {
        Entity::Thread { number } => Some(Shared::Thread(
            canonical_thread(daemon, caller, number).await?,
        )),
        Entity::ThreadPost { thread, number } => Some(Shared::Post {
            thread: canonical_thread(daemon, caller, thread).await?,
            number,
        }),
        _ => None,
    })
}

pub(crate) async fn load(daemon: &dyn Daemon, caller: &Caller) -> Result<Graph> {
    let spaces = daemon.spaces().readable(caller).await?;
    let repositories = daemon.repositories().registered().await?;
    let partial = [
        spaces.unreachable.as_ref(),
        repositories.unreachable.as_ref(),
    ];
    let partial = unreached(partial.into_iter().flatten().next());
    Ok(Graph {
        here: daemon.machines().here().await?,
        spaces: spaces.members,
        machines: daemon.machines().machines().await?,
        repositories: repositories.members,
        partial,
    })
}

fn unreached(why: Option<&String>) -> Vec<String> {
    let note = |why| {
        format!(
            "the hub cannot be asked, so the other machines' spaces and repositories are left out: {why}"
        )
    };
    why.map(note).into_iter().collect()
}

/// The members of `set`, each step resolved from the members of the step
/// before it, with each source that listed only part of its members.
pub(crate) async fn members(
    daemon: &dyn Daemon,
    caller: &Caller,
    context: &Context,
    graph: &Graph,
    set: &Set,
) -> Result<(Vec<Candidate>, Vec<String>)> {
    let walked = set.walk();
    let mut partial = Vec::new();
    let mut found = Vec::new();
    for (at, walk) in walked.iter().enumerate() {
        let stepping = Stepping {
            daemon,
            caller,
            graph,
            walk: walk.clone(),
            partial: Mutex::new(Vec::new()),
        };
        found = match at {
            0 => first(&stepping, context, set, walk).await?,
            _ => chains::walk(&stepping, walk, &found, Elsewhere::LeaveOut).await?,
        };
        partial.extend(stepping.left_out());
    }
    Ok((found, partial))
}

/// The members the first step of `set` reaches: from its entity, else from
/// the entity in the context that owns its kind, else every one of it the
/// caller reads.
async fn first(
    at: &Stepping<'_>,
    context: &Context,
    set: &Set,
    walk: &Walk,
) -> Result<Vec<Candidate>> {
    let (daemon, caller) = (at.daemon, at.caller);
    if let Some(from) = set.from() {
        let (entity, from) = one(daemon, caller, context, from).await?;
        let shared = match walk.way {
            Way::Itself => shared(daemon, caller, &entity).await?,
            Way::To(_) | Way::Down(_) | Way::Up => None,
        };
        let start = [Candidate {
            selector: from,
            entity,
            holds: Vec::new(),
            shared,
            queue_position: None,
        }];
        return chains::walk(at, walk, &start, Elsewhere::Refuse).await;
    }
    let kind = walk.kind;
    let Some(owner) = kind.owner() else {
        let found = every(daemon, caller, at.graph, kind).await?;
        return chains::kept(at, walk, found).await;
    };
    let from = context_owner(context, owner).ok_or_else(|| ownerless(set, owner))?;
    let (entity, from) = one(daemon, caller, context, from).await?;
    let relation = Relation::between(owner, kind).expect("an owner steps to the kind it numbers");
    let found = steps::step(at, relation, from, &entity).await?;
    chains::kept(at, walk, found).await
}

fn context_owner(context: &Context, owner: Kind) -> Option<Selector> {
    match owner {
        Kind::Repository => context.reader.repository.map(Selector::Repository),
        Kind::Space => context.reader.space.map(Selector::Space),
        _ => None,
    }
}

fn ownerless(set: &Set, owner: Kind) -> anyhow::Error {
    let message = format!(
        "`{set}` names no {owner} outside one: name it before the kind, as in {}1/{set}",
        owner.prefix()
    );
    Refusal::new(Reason::NotFound, message).into()
}

async fn every(
    daemon: &dyn Daemon,
    caller: &Caller,
    graph: &Graph,
    kind: Kind,
) -> Result<Vec<Candidate>> {
    Ok(match kind {
        Kind::Space => graph.spaces.iter().map(graph::space_candidate).collect(),
        Kind::Machine => graph
            .machines
            .iter()
            .map(graph::machine_candidate)
            .collect(),
        Kind::Repository => (graph.repositories.iter())
            .map(|registered| graph::repository_candidate(&registered.repository))
            .collect(),
        Kind::Alert => {
            let alerts = daemon.alerts().held(caller).await?;
            steps::numbered_alerts(alerts.iter())
        }
        owned => anyhow::bail!("every {owned} belongs to an owner"),
    })
}

#[cfg(test)]
mod tests;

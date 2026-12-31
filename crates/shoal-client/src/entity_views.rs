//! What paths show of the entities they reach: the page of rows the daemon
//! answers, then each entity's details and sections, each read as its kind
//! holds them.
use anyhow::{Context as _, Result, bail};
use futures_util::{StreamExt as _, stream};
use shoal_protocol::entities::{Entity, Page};
use shoal_protocol::protocol::{ItemContext, RepoTarget};
use shoal_protocol::sections::Content;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::status_lines::Line;
use shoal_protocol::threads::ThreadNumber;
use shoal_protocol::view_rows::{Layout, NamedSection, ViewRow, ViewRows};
use shoal_selectors::{Entities, Path, Query, Selector};

use crate::connection::Daemon;
use crate::forge::items::{
    link::Selection,
    reference::{ItemInput, ItemRef},
};
use crate::output::view::{Details, EntityView, SectionShown, SectionView, Views, paths_from};
use crate::overviews::{self, SectionPart};

/// How many entities are read at once, each of which may read its forge.
const CONCURRENT_READS: usize = 4;

const ROWS_PER_READ: u32 = 100;

#[derive(Debug, Clone, Default)]
pub struct ViewRequest {
    pub paths: Vec<Path>,
    /// The space an item without its owner takes it from.
    pub space: Option<SpaceSelector>,
    /// The repository of an issue, PR or CI run that names none, which
    /// wins over the space's.
    pub repository: Option<shoal_protocol::repository::Selector>,
    pub layout: Layout,
    pub page: Page,
    /// Which part of the one section the paths name shows, as
    /// [`shoal_protocol::view_rows::names_one_section`] says.
    pub limit: Option<u32>,
    pub after: Option<String>,
    /// Whether an issue's or PR's details hold its comments and reviews.
    pub comments: bool,
}

impl ViewRequest {
    /// Failing to read the one thing that the paths name of an entity by its
    /// selector fails the whole view.
    pub(crate) fn unread(&self) -> Unread {
        match self.paths.as_slice() {
            [
                Path {
                    entities: Entities::Query(Query::One(_)),
                    ..
                },
            ] => Unread::Refused,
            _ => Unread::Stated,
        }
    }
}

/// What `view` asks for. A part that cannot be read says why, and the
/// others stay; where the paths name one thing alone, its failure is the
/// answer.
pub async fn read(daemon: &impl Daemon, view: &ViewRequest) -> Result<Views> {
    shown(daemon, view, rows(daemon, view).await?, view.unread()).await
}

/// Every entity that `view` asks for, on one page, where a part that cannot
/// be read is as `unread` says.
pub(crate) async fn read_every(
    daemon: &impl Daemon,
    view: &ViewRequest,
    unread: Unread,
) -> Result<Views> {
    shown(daemon, view, every_row(daemon, view).await?, unread).await
}

/// What becomes of a part of a view that cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unread {
    /// It says why, and the others stay.
    Stated,
    /// Its failure is the view's.
    Refused,
}

async fn shown(
    daemon: &impl Daemon,
    view: &ViewRequest,
    rows: ViewRows,
    unread: Unread,
) -> Result<Views> {
    let reading = Reading {
        daemon,
        view,
        unread,
        items: ItemReads::of(daemon, view.space.as_ref(), &rows).await?,
    };
    let views: Vec<Result<EntityView>> = stream::iter(rows.rows)
        .map(|row| reading.entity(row))
        .buffered(CONCURRENT_READS)
        .collect()
        .await;
    Ok(Views {
        views: views.into_iter().collect::<Result<_>>()?,
        total: rows.total,
        next: rows.next,
        partial: rows.partial,
    })
}

/// Every entity `paths` reach, on one page, each with its status line, for
/// a client to choose among.
pub async fn choices(daemon: &impl Daemon, view: &ViewRequest) -> Result<ViewRows> {
    let mut request = ViewRequest {
        layout: Layout::Summary,
        ..view.clone()
    };
    for path in &mut request.paths {
        path.member = None;
    }
    every_row(daemon, &request).await
}

/// The rows of every page of `view`, on one.
async fn every_row(daemon: &impl Daemon, view: &ViewRequest) -> Result<ViewRows> {
    let mut request = ViewRequest {
        page: Page {
            limit: Some(ROWS_PER_READ),
            after: None,
        },
        ..view.clone()
    };
    let mut every = rows(daemon, &request).await?;
    while let Some(after) = every.next.take() {
        request.page.after = Some(after);
        every = joined(every, rows(daemon, &request).await?);
    }
    Ok(every)
}

/// `read` and the page after it as one. An entity that moved between the
/// reads of both is on it once, and a source that failed for either is
/// named.
fn joined(mut read: ViewRows, page: ViewRows) -> ViewRows {
    for row in page.rows {
        if !read.rows.iter().any(|held| held.entity.is(&row.entity)) {
            read.rows.push(row);
        }
    }
    for source in page.partial {
        if !read.partial.contains(&source) {
            read.partial.push(source);
        }
    }
    ViewRows {
        total: read.rows.len(),
        next: page.next,
        ..read
    }
}

async fn rows(daemon: &impl Daemon, view: &ViewRequest) -> Result<ViewRows> {
    let (paths, page) = (view.paths.clone(), view.page.clone());
    let (space, repository) = (view.space.clone(), view.repository.clone());
    overviews::rows(daemon, paths, space, repository, view.layout, page).await
}

struct Reading<'a, D> {
    daemon: &'a D,
    view: &'a ViewRequest,
    unread: Unread,
    items: ItemReads,
}

impl<D: Daemon> Reading<'_, D> {
    async fn entity(&self, row: ViewRow) -> Result<EntityView> {
        let unread = match &row.line {
            Some(Line::Unread { error }) => Some(error),
            _ => row.error.as_ref(),
        };
        if let Some(error) = unread.filter(|_| self.unread == Unread::Refused) {
            bail!("{error}");
        }
        let details = match row.detailed {
            true => Some(self.details(&row).await),
            false => None,
        };
        let details = self.stated(details.transpose(), |error| Some(Details::Unread { error }))?;
        let mut sections = Vec::with_capacity(row.sections.len());
        for named in row.sections {
            let shown = self.section(row.selector, &named).await;
            let shown = self.stated(shown, |error| SectionShown::Unread { error })?;
            sections.push(SectionView {
                section: named.section,
                entry: named.entry,
                field: named.field,
                shown,
            });
        }
        let paths = match details {
            None | Some(Details::Unread { .. }) => Vec::new(),
            Some(_) => paths_from(row.selector),
        };
        Ok(EntityView {
            selector: Some(row.selector),
            entity: row.entity,
            line: row.line,
            details,
            fields: row.fields,
            error: row.error,
            sections,
            paths,
        })
    }

    /// `read`, or what says why it failed where the view states that.
    fn stated<T>(&self, read: Result<T>, unread: impl FnOnce(String) -> T) -> Result<T> {
        match read {
            Err(error) if self.unread == Unread::Stated => Ok(unread(format!("{error:#}"))),
            read => read,
        }
    }

    async fn details(&self, row: &ViewRow) -> Result<Details> {
        Ok(match &row.entity {
            Entity::Item { url } => self.item(row.selector, url).await?,
            Entity::Thread { number } => {
                let thread = crate::threads::show(self.daemon, ThreadNumber::Full(*number));
                Details::Thread(Box::new(thread.await?))
            }
            Entity::Review { workspace, number } => {
                let workspace = Some(SpaceSelector::id(workspace));
                let review = crate::reviews::show(workspace, Some(*number));
                Details::Review(Box::new(review.send(self.daemon).await?))
            }
            Entity::Space { .. }
            | Entity::Machine { .. }
            | Entity::Repository { .. }
            | Entity::Alert { .. }
            | Entity::Approval { .. }
            | Entity::ThreadPost { .. }
            | Entity::ItemPost { .. }
            | Entity::PrReview { .. } => {
                let space = self.view.space.clone();
                let overview = overviews::overview(self.daemon, row.selector, space, None);
                Details::Overview(Box::new(overview.await?))
            }
        })
    }

    async fn item(&self, selector: Selector, url: &ItemRef) -> Result<Details> {
        let selection = Selection {
            kind: Some(url.kind()),
            input: Some(ItemInput::Url(url.clone())),
        };
        let target = self.items.target(self.daemon, selector).await?;
        let shown = crate::views::read(self.daemon, target, selection, self.view.comments).await?;
        (shown.into_iter())
            .find_map(|shown| shown.details)
            .with_context(|| format!("the daemon showed nothing of {url}"))
    }

    async fn section(&self, selector: Selector, named: &NamedSection) -> Result<SectionShown> {
        let content = overviews::section(
            self.daemon,
            selector,
            named.section,
            self.view.space.clone(),
            None,
            SectionPart {
                entry: named.entry.clone(),
                limit: self.view.limit,
                after: self.view.after.clone(),
            },
        );
        let content: Content = content.await?;
        if let (Some(field), Content::Leases(leases)) = (named.field, &content) {
            return Ok(SectionShown::Value(leases.value(field)));
        }
        Ok(match self.view.layout {
            Layout::Summary => SectionShown::Summary(content.summary()),
            Layout::Fitting | Layout::Full => SectionShown::Content(Box::new(content)),
        })
    }
}

/// Where the forge items a view reaches are read from.
enum ItemReads {
    /// The space whose links and workers they show.
    Space(SpaceSelector),
    /// The registered checkout of each one's repository, for a caller
    /// without a space or a space without a repository.
    Checkouts,
}

impl ItemReads {
    async fn of(
        daemon: &impl Daemon,
        space: Option<&SpaceSelector>,
        rows: &ViewRows,
    ) -> Result<Self> {
        let items = |row: &ViewRow| matches!(row.entity, Entity::Item { .. });
        let Some(space) = space.filter(|_| rows.rows.iter().any(items)) else {
            return Ok(Self::Checkouts);
        };
        let read = shoal_protocol::reach::Question::Read;
        let found = crate::spaces::present_space(daemon, space, read).await?;
        Ok(match found {
            Some(found) if found.repository_id().is_none() => Self::Checkouts,
            _ => Self::Space(space.clone()),
        })
    }

    async fn target(&self, daemon: &impl Daemon, item: Selector) -> Result<RepoTarget> {
        let context = match self {
            Self::Space(space) => ItemContext::space(space.clone()),
            Self::Checkouts => {
                let (Selector::Issue(item) | Selector::Pr(item) | Selector::Ci(item)) = item else {
                    bail!("{item} is not an issue, PR or CI run");
                };
                let Some(number) = item.repository else {
                    return Ok(RepoTarget::default());
                };
                let repository = Selector::Repository(number);
                match crate::spaces::resolve(daemon, repository, None)
                    .await?
                    .entity
                {
                    Entity::Repository { id, .. } => ItemContext::Checkout(id),
                    _ => bail!("{repository} names no repository"),
                }
            }
        };
        Ok(context.into())
    }
}

#[cfg(test)]
mod tests;

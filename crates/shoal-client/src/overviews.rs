use anyhow::Result;
use shoal_protocol::entities::Page;
use shoal_protocol::protocol::OverviewMethod;
use shoal_protocol::sections::{Content, Overview};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::view_rows::{Layout, ViewRows};
use shoal_selectors::{Path, Section, Selector};

use crate::connection::{Daemon, request};

/// The overview of the entity `selector` names, where an item without its
/// owner is in the repository `repository` names, else takes the one of
/// the space `space`.
pub async fn overview(
    daemon: &impl Daemon,
    selector: Selector,
    space: Option<SpaceSelector>,
    repository: Option<shoal_protocol::repository::Selector>,
) -> Result<Overview> {
    let method = OverviewMethod::ViewOverview {
        selector,
        space,
        repository,
    };
    let overview: Box<Overview> = request(daemon, method).await?;
    Ok(*overview)
}

/// What a section read holds: only the entry `entry`, or at most `limit`
/// entries of a log or files of a diff, those of a diff after the path
/// `after`.
#[derive(Debug, Clone, Default)]
pub struct SectionPart {
    pub entry: Option<String>,
    pub limit: Option<u32>,
    pub after: Option<String>,
}

/// The part `part` of the section `section` of the entity `selector` names.
pub async fn section(
    daemon: &impl Daemon,
    selector: Selector,
    section: Section,
    space: Option<SpaceSelector>,
    repository: Option<shoal_protocol::repository::Selector>,
    part: SectionPart,
) -> Result<Content> {
    let method = OverviewMethod::ViewSection {
        selector,
        section,
        entry: part.entry,
        space,
        repository,
        limit: part.limit,
        after: part.after,
    };
    let content: Box<Content> = request(daemon, method).await?;
    Ok(*content)
}

pub async fn labels(
    daemon: &impl Daemon,
    query: shoal_protocol::labels::Query,
    space: Option<SpaceSelector>,
    directory: Option<std::path::PathBuf>,
) -> Result<shoal_protocol::labels::Report> {
    request(
        daemon,
        OverviewMethod::ViewLabels {
            query,
            space,
            directory,
        },
    )
    .await
}

/// What `paths` name of each entity on the page `page` of those they
/// reach, an item without its owner in the repository `repository` names,
/// else in that of the space `space`.
pub async fn rows(
    daemon: &impl Daemon,
    paths: Vec<Path>,
    space: Option<SpaceSelector>,
    repository: Option<shoal_protocol::repository::Selector>,
    layout: Layout,
    page: Page,
) -> Result<ViewRows> {
    let method = OverviewMethod::ViewRows {
        paths,
        space,
        repository,
        layout,
        page,
    };
    let rows: Box<ViewRows> = request(daemon, method).await?;
    Ok(*rows)
}

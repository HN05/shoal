use anyhow::Result;
use shoal_protocol::protocol::OverviewMethod;
use shoal_protocol::sections::{Content, Overview};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Section, Selector};

use crate::connection::{Daemon, request};

/// The overview of the entity `selector` names, where an item without its
/// owner takes the one of the space `space`.
pub async fn overview(
    daemon: &impl Daemon,
    selector: Selector,
    space: Option<SpaceSelector>,
) -> Result<Overview> {
    let method = OverviewMethod::ViewOverview { selector, space };
    let overview: Box<Overview> = request(daemon, method).await?;
    Ok(*overview)
}

/// The section `section` of the entity `selector` names: at most `limit`
/// entries of a log or files of a diff, those of a diff after the path
/// `after`.
pub async fn section(
    daemon: &impl Daemon,
    selector: Selector,
    section: Section,
    space: Option<SpaceSelector>,
    limit: Option<u32>,
    after: Option<String>,
) -> Result<Content> {
    let method = OverviewMethod::ViewSection {
        selector,
        section,
        space,
        limit,
        after,
    };
    let content: Box<Content> = request(daemon, method).await?;
    Ok(*content)
}

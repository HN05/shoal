//! Views of what paths reach, as `shoal view` shows them: the rows of the
//! entities they name, each entity's overview and sections, and labels.
//! An issue, PR or CI run without its repository is of the repository
//! `repository` names, else of the space `space`, else of the space or
//! checkout the client runs in. In `rows` paths and `labels` targets,
//! current selectors such as `s.` resolve where the client runs.
//! `overview` and `read_section` take a resolved selector.
use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{connection::Daemon, overviews, view_paths};
use shoal_protocol::{
    entities::Page,
    labels::Report,
    protocol::ErrorCode,
    sections::{Content, Overview},
    space_names::SpaceSelector,
    view_rows::{Layout, ViewRows},
};
use shoal_selectors::{Path, Section, Selector};

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

fn invalid_selector(error: anyhow::Error) -> anyhow::Error {
    match error.downcast::<shoal_selectors::Refusal>() {
        Ok(refusal) => current::invalid(refusal.to_string()),
        Err(error) => error,
    }
}

const ERRORS: &[ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];

/// What `paths`, such as `s12/threads` or `s/progress`, name of each
/// entity on the page `page` of those they reach, laid out as `layout`
/// says. For a detailed row, read issues and PRs with `shoal/items/view`,
/// CI runs with `shoal/ci/run`, threads with `shoal/threads/show`, local
/// reviews with `shoal/reviews/show` and other entities with
/// `shoal/views/overview`. Read sections with `shoal/views/read_section`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rows {
    pub paths: Vec<Path>,
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub page: Page,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for Rows {
    const NAME: &'static str = "shoal/views/rows";
    const CLIENT: Option<&'static str> = Some("shoal_client::overviews::rows");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = ViewRows;
}

impl Method for Rows {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ViewRows> {
        let place = current::view_place(context, self.space, self.repository).await?;
        let paths = place
            .paths(&context.daemon, self.paths)
            .await
            .map_err(invalid_selector)?;
        let (space, repository) = (place.space, place.repository);
        overviews::rows(
            &context.daemon,
            paths,
            space,
            repository,
            self.layout,
            self.page,
        )
        .await
    }
}

/// The overview of the entity `selector` names: its fields and the
/// sections it has.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadOverview {
    pub selector: Selector,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for ReadOverview {
    const NAME: &'static str = "shoal/views/overview";
    const CLIENT: Option<&'static str> = Some("shoal_client::overviews::overview");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("selector");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Overview;
}

impl Method for ReadOverview {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Overview> {
        let place = current::view_place(context, self.space, self.repository).await?;
        let selector = place.selector(&context.daemon, self.selector).await?;
        overviews::overview(&context.daemon, selector, place.space, place.repository).await
    }
}

/// The section `section` of the entity `selector` names: only its entry
/// `entry`, or at most `limit` entries of a log or files of a diff, those
/// of a diff after the path `after`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadSection {
    pub selector: Selector,
    pub section: Section,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
    #[serde(default)]
    pub repository: Option<String>,
}

impl Declaration for ReadSection {
    const NAME: &'static str = "shoal/views/read_section";
    const CLIENT: Option<&'static str> = Some("shoal_client::overviews::section");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("selector");
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Content;
}

impl Method for ReadSection {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Content> {
        let place = current::view_place(context, self.space, self.repository).await?;
        let selector = place.selector(&context.daemon, self.selector).await?;
        let part = overviews::SectionPart {
            entry: self.entry,
            limit: self.limit,
            after: self.after,
        };
        let (space, repository) = (place.space, place.repository);
        overviews::section(
            &context.daemon,
            selector,
            self.section,
            space,
            repository,
            part,
        )
        .await
    }
}

/// The labels of the entities the labels path `target` names, such as
/// `s12`, `s.` or `r:ios/s`, by the layer that sets each, else how many
/// entities carry each label.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Labels {
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Labels {
    const NAME: &'static str = "shoal/views/labels";
    const CLIENT: Option<&'static str> = Some("shoal_client::overviews::labels");
    const EFFECT: Effect = Effect::Read;
    const ERRORS: &'static [ErrorCode] = ERRORS;
    type Result = Report;
}

impl Method for Labels {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Report> {
        let query =
            view_paths::labels_query(&context.daemon, self.target.as_deref(), context.directory())
                .await
                .map_err(invalid_selector)?;
        let space = match self.space {
            Some(named) => Some(current::space(context, named).await?),
            None => current::here(context).await?,
        };
        let directory = context.directory().map(ToOwned::to_owned);
        overviews::labels(&context.daemon, query, space, directory).await
    }
}

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::forge::{activity::view::ItemView, ci::run_view::RunView, items::link::LinkKind};
use crate::output::items::SessionView;
use shoal_protocol::{
    entities::Entity,
    links::issue::Worker,
    model::Relation,
    reviews::Review,
    sections::{Content, Overview, Summary},
    status_lines::Line,
    threads::Thread,
    view_rows::Field,
};
use shoal_selectors::{LeaseField, Property, Section, Selector, Value};

/// What `view` shows of the entities its paths reach, one entry each,
/// whether they reach none, one or many.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Views {
    pub views: Vec<EntityView>,
    /// How many entities the paths reach in all.
    pub total: usize,
    /// The entity after which the next page starts; none on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Selector>,
    /// Each source that listed only part of its members, so the paths may
    /// reach more entities.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
}

/// One entity with what every path that reaches it names.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct EntityView {
    /// None for an item of a repository that no machine registers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<Selector>,
    pub entity: Entity,
    /// Its status line, unless its details hold its state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Line>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    /// Why the properties that `fields` lacks could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SectionView>,
    /// With its details, each path from it that shows more, such as `/pr`
    /// or `/memory/free`: its relations, sections and properties.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
}

/// Everything `view` shows of one entity, by what its kind holds.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Details {
    Overview(Box<Overview>),
    Item(Box<ShownItem>),
    Run(Box<ShownRun>),
    Thread(Box<Thread>),
    Review(Box<Review>),
    Unread { error: String },
}

/// A section of an entity, or with `entry` only that entry of it, or with
/// `field` only that value of the lease `entry` names.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct SectionView {
    pub section: Section,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<LeaseField>,
    pub shown: SectionShown,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SectionShown {
    Content(Box<Content>),
    /// A space's sessions, with what this machine finds of them.
    Sessions(Box<SessionView>),
    /// The value of a lease; none where it records none.
    Value(Option<Value>),
    /// What it holds in one line; none for a section without content.
    Summary(Option<Summary>),
    Unread {
        error: String,
    },
}

/// What a live view reports: first what its paths reach, then each change
/// of that, to apply in turn. An `index` counts from 0 in the list that the
/// change leaves.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum LiveChange {
    /// Everything the paths reach, which replaces what came before.
    Snapshot(Views),
    /// An entity the paths now reach.
    Added { index: usize, view: Box<EntityView> },
    /// An entity that shows something else, with all that it shows.
    Changed { view: Box<EntityView> },
    /// An entity that takes another place among the others.
    Moved {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selector: Option<Selector>,
        entity: Entity,
        index: usize,
    },
    /// An entity the paths no longer reach.
    Removed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selector: Option<Selector>,
        entity: Entity,
    },
    /// The sources that now list only part of their members, none once all
    /// list them. An entity that such a source stopped listing stays.
    Partial { partial: Vec<String> },
}

impl Views {
    /// What a live view shows after `change`.
    pub fn apply(&mut self, change: LiveChange) {
        match change {
            LiveChange::Snapshot(views) => *self = views,
            LiveChange::Added { index, view } => self.place(index, *view),
            LiveChange::Changed { view } => {
                if let Some(index) = self.position(&view.entity) {
                    self.views[index] = *view;
                }
            }
            LiveChange::Moved { entity, index, .. } => {
                if let Some(from) = self.position(&entity) {
                    let view = self.views.remove(from);
                    self.place(index, view);
                }
            }
            LiveChange::Removed { entity, .. } => {
                self.views.retain(|held| !held.entity.is(&entity));
            }
            LiveChange::Partial { partial } => self.partial = partial,
        }
        self.total = self.views.len();
    }

    fn position(&self, entity: &Entity) -> Option<usize> {
        self.views.iter().position(|held| held.entity.is(entity))
    }

    fn place(&mut self, index: usize, view: EntityView) {
        self.views.insert(index.min(self.views.len()), view);
    }
}

impl From<Vec<EntityView>> for Views {
    /// All that a command shows, on one page.
    fn from(views: Vec<EntityView>) -> Self {
        Self {
            total: views.len(),
            views,
            next: None,
            partial: Vec::new(),
        }
    }
}

impl From<Thread> for EntityView {
    fn from(thread: Thread) -> Self {
        let entity = Entity::Thread {
            number: thread.canonical(),
        };
        let selector = Some(thread.number.thread());
        Self::detailed(selector, entity, Details::Thread(Box::new(thread)))
    }
}

impl From<Review> for EntityView {
    fn from(review: Review) -> Self {
        let entity = Entity::Review {
            workspace: review.workspace_id.clone(),
            number: review.number,
        };
        let selector = Some(review.selector());
        Self::detailed(selector, entity, Details::Review(Box::new(review)))
    }
}

/// The paths one step from an entity of the kind `selector` names.
pub fn paths_from(selector: Selector) -> Vec<String> {
    let kind = selector.kind();
    let steps = kind
        .steps()
        .into_iter()
        .map(|step| step.prefix().to_owned());
    let sections = Section::named(kind)
        .into_iter()
        .map(|section| section.to_string());
    let properties = Property::of(kind).iter().map(|property| property.path());
    (steps.chain(sections).chain(properties))
        .map(|path| format!("/{path}"))
        .collect()
}

impl EntityView {
    pub fn detailed(selector: Option<Selector>, entity: Entity, details: Details) -> Self {
        Self {
            paths: selector.map(paths_from).unwrap_or_default(),
            selector,
            entity,
            line: None,
            details: Some(details),
            fields: Vec::new(),
            error: None,
            sections: Vec::new(),
        }
    }

    /// Whether part of what the paths name of it could not be read.
    pub fn failed(&self) -> bool {
        let details = match &self.details {
            Some(Details::Unread { .. }) => true,
            Some(Details::Item(item)) => item.view.details.is_none(),
            Some(Details::Run(run)) => matches!(run.read, RunRead::Failed { .. }),
            Some(Details::Overview(_) | Details::Thread(_) | Details::Review(_)) | None => false,
        };
        let line = matches!(self.line, Some(Line::Unread { .. }));
        let section = |section: &SectionView| matches!(section.shown, SectionShown::Unread { .. });
        details || line || self.error.is_some() || self.sections.iter().any(section)
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ShownItem {
    #[serde(flatten)]
    pub view: Box<ItemView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<Worker>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ShownRun {
    pub kind: LinkKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
    #[serde(flatten)]
    pub read: RunRead,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RunRead {
    Read(Box<RunView>),
    Failed { url: String, errors: Vec<String> },
}

#[cfg(test)]
mod tests;

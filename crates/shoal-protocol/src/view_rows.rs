use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::{
    Entities, LeaseField, Member, Path, Property, Query, Section, Selector, Value,
};

use crate::entities::Entity;
use crate::status_lines::Line;

/// How much `view` shows of each entity a path names whole, and of each
/// section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// The details of an entity that is the only one the paths reach, the
    /// status lines of several, and the content of sections.
    #[default]
    Fitting,
    /// A status line per entity, and a line per section.
    Summary,
    /// The details of every entity, and the content of sections.
    Full,
}

impl Layout {
    /// Whether an entity named whole shows its details, where the paths
    /// reach `total` entities.
    pub fn details(self, total: usize) -> bool {
        match self {
            Self::Fitting => total == 1,
            Self::Summary => false,
            Self::Full => true,
        }
    }
}

/// Whether `paths` name one section of one entity, which shows alone.
pub fn names_one_section(paths: &[Path]) -> bool {
    matches!(
        paths,
        [Path {
            entities: Entities::Query(Query::One(_)) | Entities::Current(_) | Entities::Acting,
            member: Some(
                Member::Section(_)
                    | Member::Entry { .. }
                    | Member::Lease { .. }
                    | Member::LeaseValue { .. },
            ),
        }]
    )
}

/// A page of what paths reach, one row per entity, in the order
/// [`crate::entities::Members`] lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewRows {
    pub rows: Vec<ViewRow>,
    /// How many entities the paths reach in all.
    pub total: usize,
    /// The entity after which the next page starts; none on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Selector>,
    /// Each source that listed only part of its members, so the paths may
    /// reach more entities than the rows hold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
}

/// One entity with what every path that reaches it names, each once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewRow {
    pub selector: Selector,
    pub entity: Entity,
    /// Whether it shows its details, which the client reads.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detailed: bool,
    /// Its status line, where the view shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Line>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    /// Why the properties that `fields` lacks could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<NamedSection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Field {
    pub property: Property,
    /// None where the entity does not record it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

/// A section of an entity, or with `entry` only that entry of it, or with
/// `field` only that value of the lease `entry` names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NamedSection {
    pub section: Section,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<LeaseField>,
}

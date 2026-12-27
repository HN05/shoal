use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    Entities, Kind, LeaseField, LeaseKind, LeaseNaming, Member, Op, Path, Property, Query, Section,
    Selector, Set, Type,
};

/// What a path names and what may follow it, from the closed tables that
/// parse and complete paths. It reads no entity, so it is the same for an
/// empty set and says nothing about whether an entity exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Schema {
    pub path: String,
    /// The kind of the entities it names, or whose member it names.
    pub kind: Kind,
    pub names: Described,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Described {
    Entity {
        #[serde(flatten)]
        members: Members,
        #[serde(flatten)]
        narrowing: Narrowing,
        /// The items it numbers, each of which may follow it.
        items: Vec<StepSchema>,
    },
    Set {
        #[serde(flatten)]
        members: Members,
        #[serde(flatten)]
        narrowing: Narrowing,
        /// The filters it has without naming any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<String>,
    },
    Property(PropertySchema),
    Section(SectionSchema),
    /// One entry of a section.
    Entry {
        section: Section,
        name: String,
        /// What to append to it to name each of its values; none but for a
        /// lease.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        values: Vec<String>,
    },
    /// A value of one lease, which nothing follows.
    LeaseValue {
        kind: LeaseKind,
        name: String,
        value: LeaseField,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Members {
    pub properties: Vec<PropertySchema>,
    pub sections: Vec<SectionSchema>,
    pub steps: Vec<StepSchema>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PropertySchema {
    /// What to append to an entity or a set to name it.
    pub path: String,
    pub value: Type,
    /// The units a literal compared with it takes one of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<String>,
    pub operators: Vec<Op>,
    /// A set its comparison narrows, such as `m[memory/free<10GiB]`; none
    /// for a kind no set holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SectionSchema {
    pub path: String,
    /// What to append to it to name one entry; none for a section without
    /// named entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

/// What follows a path to reach entities of `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StepSchema {
    pub path: String,
    pub kind: Kind,
}

/// What may still narrow an entity or the last step of a set, which takes
/// filters or a condition, never both.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Narrowing {
    pub filters: Vec<String>,
    /// It with a condition; none where it is narrowed already.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

impl Schema {
    /// The schema of `path`, whose entities are of `kind`.
    pub fn of(path: &Path, kind: Kind) -> Self {
        let names = match (&path.member, &path.entities) {
            (Some(Member::Property(property)), _) => {
                Described::Property(PropertySchema::of(*property, kind))
            }
            (Some(Member::Section(section)), _) => Described::Section(SectionSchema::of(*section)),
            (Some(Member::Entry { section, name }), _) => Described::Entry {
                section: *section,
                name: name.clone(),
                values: Vec::new(),
            },
            (Some(Member::Lease { kind: lease, name }), _) => Described::lease(*lease, name, kind),
            (
                Some(Member::LeaseValue {
                    kind: lease,
                    name,
                    field,
                }),
                _,
            ) => Described::LeaseValue {
                kind: *lease,
                name: name.clone(),
                value: *field,
            },
            (None, Entities::Query(Query::Set(set))) => Described::Set {
                members: Members::of(kind),
                narrowing: Narrowing::of(set),
                default: set.default_filters().map(|filters| filters.to_string()),
            },
            (None, Entities::Current(_) | Entities::Acting) => Described::Entity {
                members: Members {
                    steps: Vec::new(),
                    ..Members::of(kind)
                },
                narrowing: Narrowing::default(),
                items: Vec::new(),
            },
            (None, Entities::Query(Query::One(entity))) => Described::entity(*entity),
        };
        Self {
            path: path.to_string(),
            kind,
            names,
        }
    }

    /// The schema of one entity of `kind` that `text` names other than by
    /// a path, such as a PR by its URL.
    pub fn of_entity(text: String, kind: Kind) -> Self {
        Self {
            path: text,
            kind,
            names: Described::Entity {
                members: Members {
                    properties: Vec::new(),
                    sections: Vec::new(),
                    steps: Vec::new(),
                },
                narrowing: Narrowing::default(),
                items: Vec::new(),
            },
        }
    }
}

impl Described {
    /// The lease or the pool `name` of an entity of `holder`, which names a
    /// value only where one space holds the lease.
    fn lease(kind: LeaseKind, name: &str, holder: Kind) -> Self {
        let pool = name.split('/').count() < kind.naming().words();
        if pool {
            return Self::Section(SectionSchema {
                path: format!("/{kind}/{name}"),
                entry: Some("/<name>".to_owned()),
            });
        }
        let values = (kind.fields().iter())
            .filter(|_| holder == Kind::Space)
            .map(|field| format!("/{field}"))
            .collect();
        Self::Entry {
            section: kind.section(),
            name: name.to_owned(),
            values,
        }
    }

    fn entity(entity: Selector) -> Self {
        let kind = entity.kind();
        let numbered = |item: &Kind| item.owner() == Some(kind) || item.within().contains(&kind);
        let items = (Kind::ALL.into_iter())
            .filter(numbered)
            .map(|item| StepSchema {
                path: format!("/{}<number>", item.prefix()),
                kind: item,
            })
            .collect();
        Self::Entity {
            members: Members::of(kind),
            narrowing: Narrowing {
                filters: Narrowing::filters(kind),
                condition: Narrowing::condition(&entity, kind),
            },
            items,
        }
    }
}

impl Members {
    fn of(kind: Kind) -> Self {
        let properties = Property::of(kind).iter();
        let sections = Section::named(kind).into_iter();
        Self {
            properties: properties
                .map(|property| PropertySchema::of(*property, kind))
                .collect(),
            sections: sections.map(SectionSchema::of).collect(),
            steps: (kind.onward().into_iter())
                .map(|(step, kind)| StepSchema {
                    path: format!("/{step}"),
                    kind,
                })
                .collect(),
        }
    }
}

impl PropertySchema {
    fn of(property: Property, kind: Kind) -> Self {
        let value = property.value_type();
        let condition = format!("{}[{}]", kind.prefix(), property.comparison());
        Self {
            path: format!("/{property}"),
            value,
            units: value.units().into_iter().map(str::to_owned).collect(),
            operators: value.operators().to_vec(),
            condition: kind.forms_sets().then_some(condition),
        }
    }
}

impl SectionSchema {
    fn of(section: Section) -> Self {
        Self {
            path: format!("/{section}"),
            entry: match LeaseKind::of(section).map(LeaseKind::naming) {
                Some(LeaseNaming::Name) => Some("/<name>".to_owned()),
                Some(LeaseNaming::PoolAndName) => Some("/<pool>/<name>".to_owned()),
                Some(LeaseNaming::Alone) => None,
                None => (section.entries()).map(|named_by| format!("/<{named_by}>")),
            },
        }
    }
}

impl Narrowing {
    fn of(set: &Set) -> Self {
        let kind = set.kind();
        Self {
            filters: match set.takes_filters() {
                true => Self::filters(kind),
                false => Vec::new(),
            },
            condition: Self::condition(set, kind).filter(|_| set.takes_condition()),
        }
    }

    fn filters(kind: Kind) -> Vec<String> {
        let filters = kind.filters().iter();
        filters.map(|filter| format!(":{filter}")).collect()
    }

    fn condition(narrowed: &impl std::fmt::Display, kind: Kind) -> Option<String> {
        let property = Property::of(kind).first()?;
        Some(format!("{narrowed}[{}]", property.comparison()))
    }
}

#[cfg(test)]
mod tests;

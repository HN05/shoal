use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::{Property, Selector, Value};

/// A page of the properties that paths name, one row per entity they
/// reach, in the order [`crate::entities::Members`] lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FieldRows {
    pub rows: Vec<FieldRow>,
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

/// The properties of one entity that any path names, each once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FieldRow {
    pub selector: Selector,
    pub fields: Vec<Field>,
    /// Why its properties could not be read, which leaves `fields` empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Field {
    pub property: Property,
    /// None where the entity does not record it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

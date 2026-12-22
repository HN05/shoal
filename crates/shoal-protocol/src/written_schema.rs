//! The JSON Schema of what a type writes, which pins hold and the Python
//! package reads.
use schemars::{
    JsonSchema, Schema,
    generate::SchemaSettings,
    transform::{Transform, transform_subschemas},
};
use serde_json::Value;

/// The JSON Schema of what `T` writes: a field `skip_serializing_if` leaves
/// out is optional, and one it always writes is required.
pub fn of<T: JsonSchema>() -> Value {
    SchemaSettings::draft2020_12()
        .for_serialize()
        .with_transform(WithoutDescriptions)
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value()
}

/// Drops each schema's `description`, which its doc comment gives: it says
/// what a type means, and only the shape decides what a reader takes.
#[derive(Clone)]
struct WithoutDescriptions;

impl Transform for WithoutDescriptions {
    fn transform(&mut self, schema: &mut Schema) {
        schema.remove("description");
        transform_subschemas(self, schema);
    }
}

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use schemars::{
    JsonSchema, Schema,
    generate::SchemaSettings,
    transform::{Transform, transform_subschemas},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use self::shape::Shape;

mod coverage;
mod shape;
#[cfg(test)]
mod tests;

pub const WRITE_PINS: &str = "SHOAL_WRITE_PINS";

/// Pin `T`'s JSON shape as `name`, which may hold `/`: its schema in
/// `<name>.schema.json` and `samples` in `<name>.samples.json`. Each sample
/// must read back as `T` and match the schema, and the samples together must
/// take every variant and every optional field both present and absent. With
/// [`WRITE_PINS`] set, it writes both files instead of comparing them.
pub fn pin<T: JsonSchema + Serialize + DeserializeOwned>(name: &str, samples: &[T]) -> Result<()> {
    Pins::of_package()?.check(name, samples)
}

pub fn pin_in<T: JsonSchema + Serialize + DeserializeOwned>(
    dir: &Path,
    name: &str,
    samples: &[T],
) -> Result<()> {
    Pins::in_dir(dir.to_owned()).check(name, samples)
}

struct Pins {
    dir: PathBuf,
    write: bool,
}

impl Pins {
    fn of_package() -> Result<Self> {
        // Read at run time: a test binary a workspace keeps from its seed
        // build was compiled in the seed's checkout.
        let package = std::env::var_os("CARGO_MANIFEST_DIR").context("no CARGO_MANIFEST_DIR")?;
        Ok(Self::in_dir(Path::new(&package).join("tests/pins")))
    }

    fn in_dir(dir: PathBuf) -> Self {
        Self {
            dir,
            write: std::env::var_os(WRITE_PINS).is_some(),
        }
    }

    fn check<T: JsonSchema + Serialize + DeserializeOwned>(
        &self,
        name: &str,
        samples: &[T],
    ) -> Result<()> {
        ensure!(!samples.is_empty(), "pin {name} has no samples");
        let schema = schema_of::<T>();
        let samples = encoded(samples)?;
        read_back::<T>(&samples)?;
        let shape = Shape::new(&schema)?;
        shape.matched_by(&samples)?;
        coverage::check(&shape, &samples)?;
        self.golden(&format!("{name}.schema.json"), &schema)?;
        self.golden(&format!("{name}.samples.json"), &Value::Array(samples))
    }

    fn golden(&self, file: &str, value: &Value) -> Result<()> {
        let path = self.dir.join(file);
        match self.write {
            true => write_golden(&path, value),
            false => compare_golden(&path, value),
        }
    }
}

/// The JSON Schema of what `T` writes: a field `skip_serializing_if` leaves
/// out is optional, and one it always writes is required.
fn schema_of<T: JsonSchema>() -> Value {
    SchemaSettings::draft2020_12()
        .for_serialize()
        .with_transform(WithoutDescriptions)
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value()
}

/// Drops each schema's `description`, which its doc comment gives: it says
/// what a type means, and a pin fails only when the shape changes.
#[derive(Clone)]
struct WithoutDescriptions;

impl Transform for WithoutDescriptions {
    fn transform(&mut self, schema: &mut Schema) {
        schema.remove("description");
        transform_subschemas(self, schema);
    }
}

fn encoded<T: Serialize>(samples: &[T]) -> Result<Vec<Value>> {
    Ok((samples.iter())
        .map(serde_json::to_value)
        .collect::<serde_json::Result<_>>()?)
}

fn read_back<T: Serialize + DeserializeOwned>(samples: &[Value]) -> Result<()> {
    for (index, sample) in samples.iter().enumerate() {
        let decoded = T::deserialize(sample)
            .with_context(|| format!("sample {index} does not read back: {sample}"))?;
        let encoded = serde_json::to_value(decoded)?;
        ensure!(
            encoded == *sample,
            "sample {index} reads back as other JSON: {sample} becomes {encoded}"
        );
    }
    Ok(())
}

fn compare_golden(path: &Path, value: &Value) -> Result<()> {
    let pinned = read_golden(path)?;
    if let Some(at) = first_difference(&pinned, value, String::new()) {
        bail!(
            "{} differs at `{at}` from what the type gives; once the change is meant, \
             write it anew with {WRITE_PINS}=1",
            path.display()
        );
    }
    Ok(())
}

fn read_golden(path: &Path) -> Result<Value> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => bail!(
            "{} is missing; write it with {WRITE_PINS}=1",
            path.display()
        ),
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    serde_json::from_str(&text).with_context(|| format!("{} is no JSON", path.display()))
}

fn write_golden(path: &Path, value: &Value) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let text = golden_text(value)?;
    fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

/// The text of a golden file holding `value`, its objects' keys sorted
/// whatever order its maps keep.
fn golden_text(value: &Value) -> Result<String> {
    Ok(serde_json::to_string_pretty(&sorted(value))? + "\n")
}

fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(object) => {
            let mut entries: Vec<_> = object.iter().collect();
            entries.sort_by_key(|(key, _)| *key);
            let entries = entries.into_iter();
            Value::Object(
                entries
                    .map(|(key, value)| (key.clone(), sorted(value)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        _ => value.clone(),
    }
}

fn first_difference(pinned: &Value, found: &Value, at: String) -> Option<String> {
    match (pinned, found) {
        (Value::Object(pinned), Value::Object(found)) => {
            let mut keys: Vec<_> = pinned.keys().chain(found.keys()).collect();
            keys.sort();
            keys.dedup();
            keys.into_iter().find_map(|key| {
                let at = format!("{at}/{}", key.replace('~', "~0").replace('/', "~1"));
                match (pinned.get(key), found.get(key)) {
                    (Some(pinned), Some(found)) => first_difference(pinned, found, at),
                    _ => Some(at),
                }
            })
        }
        (Value::Array(pinned), Value::Array(found)) => {
            let shared = pinned.len().min(found.len());
            (0..shared)
                .find_map(|index| {
                    first_difference(&pinned[index], &found[index], format!("{at}/{index}"))
                })
                .or_else(|| (pinned.len() != found.len()).then(|| format!("{at}/{shared}")))
        }
        _ => (pinned != found).then_some(at),
    }
}

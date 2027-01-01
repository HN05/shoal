use anyhow::{Context, Result, bail};
use rmpv::Value;

const FIELDS_BEFORE_FIFO: usize = 4;

pub(super) fn unknown_in_each_step(record: &mut Value) -> Result<()> {
    let runs = field(record, "runs")?;
    let Value::Array(runs) = runs else {
        bail!("a record's runs are no array");
    };
    for run in runs {
        let steps = field(field(run, "curve")?, "steps")?;
        let Value::Array(steps) = steps else {
            bail!("a curve's steps are no array");
        };
        for step in steps {
            match step {
                Value::Array(values) if values.len() == FIELDS_BEFORE_FIFO => {
                    values.push(Value::from("unknown"));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn field<'a>(map: &'a mut Value, name: &str) -> Result<&'a mut Value> {
    let Value::Map(fields) = map else {
        bail!("a record holds no map where {name} belongs");
    };
    let found = fields
        .iter_mut()
        .find(|(key, _)| key.as_str() == Some(name));
    found
        .map(|(_, value)| value)
        .with_context(|| format!("a record lacks {name}"))
}

#[cfg(test)]
mod tests;

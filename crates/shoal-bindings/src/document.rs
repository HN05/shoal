//! The parts of the committed OpenRPC document that the generators read:
//! the standard method and schema fields and Shoal's `x-shoal-*`
//! extensions.
use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::Error;

pub const SCHEMAS_REF: &str = "#/components/schemas/";

#[derive(Debug, Deserialize)]
pub struct Document {
    pub info: Info,
    pub methods: Vec<MethodDescription>,
    pub components: Components,
    #[serde(rename = "x-shoal-notifications", default)]
    pub notifications: Vec<NotificationDescription>,
    #[serde(rename = "x-shoal-failure")]
    pub failure: FailureDescription,
}

#[derive(Debug, Deserialize)]
pub struct Info {
    /// The public protocol, `major.minor`.
    pub version: String,
}

#[derive(Debug, Deserialize)]
pub struct Components {
    pub schemas: BTreeMap<String, Value>,
}

#[derive(Debug, Deserialize)]
pub struct MethodDescription {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub params: Vec<ParamDescription>,
    pub result: ResultDescription,
    #[serde(rename = "x-shoal-target", default)]
    pub target: Option<String>,
    #[serde(rename = "x-shoal-notification", default)]
    pub notification: Option<String>,
    #[serde(rename = "x-shoal-effect")]
    pub effect: Effect,
}

/// Whether a method only reads, so that a client may send it again after
/// losing its reply, or writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Read,
    Write,
}

#[derive(Debug, Deserialize)]
pub struct ParamDescription {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub schema: Value,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Deserialize)]
pub struct ResultDescription {
    pub schema: Value,
}

#[derive(Debug, Deserialize)]
pub struct NotificationDescription {
    pub name: String,
    pub params: Value,
}

#[derive(Debug, Deserialize)]
pub struct FailureDescription {
    /// The JSON-RPC error code of every Shoal failure.
    pub code: i64,
    /// The schema of a failure's `error.data`.
    pub data: Value,
}

impl Document {
    /// Read `text`, refusing a reference to a schema it does not define.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let document: Self = serde_json::from_str(text)
            .map_err(|error| Error::new("the document", error.to_string()))?;
        document.check_references()?;
        Ok(document)
    }

    fn check_references(&self) -> Result<(), Error> {
        for (name, schema) in &self.components.schemas {
            self.check(&format!("schema {name}"), schema)?;
        }
        for method in &self.methods {
            for param in &method.params {
                let place = format!("method {}, param {}", method.name, param.name);
                self.check(&place, &param.schema)?;
            }
            self.check(
                &format!("method {}, result", method.name),
                &method.result.schema,
            )?;
        }
        for notification in &self.notifications {
            self.check(
                &format!("notification {}", notification.name),
                &notification.params,
            )?;
        }
        self.check("the failure's data", &self.failure.data)
    }

    fn check(&self, place: &str, schema: &Value) -> Result<(), Error> {
        match schema {
            Value::Object(object) => {
                if let Some(reference) = object.get("$ref") {
                    self.definition(place, reference)?;
                }
                for (key, child) in object {
                    self.check(&format!("{place}.{key}"), child)?;
                }
                Ok(())
            }
            Value::Array(items) => (items.iter()).try_for_each(|item| self.check(place, item)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Ok(()),
        }
    }

    /// The name of the definition `reference` names.
    pub fn definition<'a>(&self, place: &str, reference: &'a Value) -> Result<&'a str, Error> {
        let name = (reference.as_str())
            .and_then(|reference| reference.strip_prefix(SCHEMAS_REF))
            .ok_or_else(|| {
                Error::new(place, format!("refers to {reference}, outside the schemas"))
            })?;
        if !self.components.schemas.contains_key(name) {
            return Err(Error::new(
                place,
                format!("refers to the missing schema {name}"),
            ));
        }
        Ok(name)
    }
}

#[cfg(test)]
mod tests;

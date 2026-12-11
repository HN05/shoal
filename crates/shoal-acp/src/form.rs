use std::collections::BTreeMap;

use agent_client_protocol::v1::schema::{
    ElicitationContentValue, ElicitationPropertySchema, ElicitationSchema, EnumOption,
    MultiSelectItems, StringFormat, StringPropertySchema,
};

/// A form the agent asks the user to fill in.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub title: Option<String>,
    pub description: Option<String>,
    /// Its fields, in the order of their keys.
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// The key its value goes under in the answer.
    pub key: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub required: bool,
    pub input: Input,
}

/// What a field takes, with the value it starts with.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// Text of the lengths, in characters, between its bounds, that
    /// matches its pattern and is an email address where it says so.
    Text {
        min_length: Option<u32>,
        max_length: Option<u32>,
        /// A regular expression the text matches somewhere.
        pattern: Option<String>,
        email: bool,
        default: Option<String>,
    },
    /// A number between its bounds.
    Number {
        minimum: Option<f64>,
        maximum: Option<f64>,
        default: Option<f64>,
    },
    /// A whole number between its bounds.
    Integer {
        minimum: Option<i64>,
        maximum: Option<i64>,
        default: Option<i64>,
    },
    Boolean {
        default: Option<bool>,
    },
    /// One of the options, by its value.
    Choice {
        options: Vec<Choice>,
        default: Option<String>,
    },
    /// Any of the options, by their values, as many as its bounds allow.
    Choices {
        options: Vec<Choice>,
        min_items: Option<u64>,
        max_items: Option<u64>,
        default: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub title: String,
}

/// The value given for a field.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    Integer(i64),
    Number(f64),
    Boolean(bool),
    Texts(Vec<String>),
}

impl Form {
    /// The form `schema` asks for; none when a field takes a kind of
    /// value this client does not know, which it cannot ask for.
    pub(crate) fn of(schema: ElicitationSchema) -> Option<Self> {
        let required = schema.required.unwrap_or_default();
        let fields = (schema.properties.into_iter())
            .map(|(key, property)| {
                let (title, description, input) = described_input(property)?;
                Some(Field {
                    required: required.contains(&key),
                    key,
                    title,
                    description,
                    input,
                })
            })
            .collect::<Option<_>>()?;
        Some(Self {
            title: schema.title,
            description: schema.description,
            fields,
        })
    }
}

/// The title, description and input of a field of `property`.
fn described_input(
    property: ElicitationPropertySchema,
) -> Option<(Option<String>, Option<String>, Input)> {
    Some(match property {
        ElicitationPropertySchema::String(text) => (
            text.title.clone(),
            text.description.clone(),
            text_input(text)?,
        ),
        ElicitationPropertySchema::Number(number) => {
            let input = Input::Number {
                minimum: number.minimum,
                maximum: number.maximum,
                default: number.default,
            };
            (number.title, number.description, input)
        }
        ElicitationPropertySchema::Integer(integer) => {
            let input = Input::Integer {
                minimum: integer.minimum,
                maximum: integer.maximum,
                default: integer.default,
            };
            (integer.title, integer.description, input)
        }
        ElicitationPropertySchema::Boolean(boolean) => {
            let input = Input::Boolean {
                default: boolean.default,
            };
            (boolean.title, boolean.description, input)
        }
        ElicitationPropertySchema::Array(array) => {
            let options = match array.items {
                MultiSelectItems::String(items) => untitled(items.values),
                MultiSelectItems::Titled(items) => titled(items.options),
                _ => return None,
            };
            let input = Input::Choices {
                options,
                min_items: array.min_items,
                max_items: array.max_items,
                default: array.default.unwrap_or_default(),
            };
            (array.title, array.description, input)
        }
        _ => return None,
    })
}

/// The input of `text`, whose options keep to its length bounds; none for
/// a format this client cannot check, such as a date, or for options
/// constrained by a pattern or a format.
fn text_input(text: StringPropertySchema) -> Option<Input> {
    let options = match (text.one_of, text.enum_values) {
        (Some(options), _) => titled(options),
        (None, Some(values)) => untitled(values),
        (None, None) => {
            let email = match text.format {
                None => false,
                Some(StringFormat::Email) => true,
                Some(_) => return None,
            };
            return Some(Input::Text {
                min_length: text.min_length,
                max_length: text.max_length,
                pattern: text.pattern,
                email,
                default: text.default,
            });
        }
    };
    if text.pattern.is_some() || text.format.is_some() {
        return None;
    }
    let fits = |option: &Choice| {
        let length = u32::try_from(option.value.chars().count()).unwrap_or(u32::MAX);
        text.min_length.is_none_or(|min| length >= min)
            && text.max_length.is_none_or(|max| length <= max)
    };
    Some(Input::Choice {
        options: options.into_iter().filter(fits).collect(),
        default: text.default,
    })
}

fn titled(options: Vec<EnumOption>) -> Vec<Choice> {
    (options.into_iter())
        .map(|option| Choice {
            value: option.value,
            title: option.title,
        })
        .collect()
}

fn untitled(values: Vec<String>) -> Vec<Choice> {
    (values.into_iter())
        .map(|value| Choice {
            title: value.clone(),
            value,
        })
        .collect()
}

/// The content of an answer that gives `values`.
pub(crate) fn content(
    values: BTreeMap<String, Value>,
) -> BTreeMap<String, ElicitationContentValue> {
    (values.into_iter())
        .map(|(key, value)| {
            let value = match value {
                Value::Text(text) => ElicitationContentValue::String(text),
                Value::Integer(integer) => ElicitationContentValue::Integer(integer),
                Value::Number(number) => ElicitationContentValue::Number(number),
                Value::Boolean(boolean) => ElicitationContentValue::Boolean(boolean),
                Value::Texts(texts) => ElicitationContentValue::StringArray(texts),
            };
            (key, value)
        })
        .collect()
}

#[cfg(test)]
mod tests;

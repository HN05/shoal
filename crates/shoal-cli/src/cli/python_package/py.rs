use std::collections::BTreeSet;

use serde_json::Value;

/// A Python type expression, as an annotation or an alias writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Py {
    /// A class or alias that the types module declares.
    Named(String),
    /// A name the runtime declares, such as an argument's value type.
    Runtime(&'static str),
    Any,
    Str,
    Int,
    Float,
    Bool,
    Bytes,
    None,
    Literal(Vec<Value>),
    List(Box<Py>),
    Tuple(Vec<Py>),
    Dict(Box<Py>),
    Optional(Box<Py>),
    Union(Vec<Py>),
}

/// The names of `typing` that expressions use, which no declared class may
/// take.
pub(super) const TYPING: [&str; 7] = [
    "Any", "Dict", "List", "Literal", "Optional", "Tuple", "Union",
];

impl Py {
    pub(super) fn optional(self) -> Self {
        match self {
            Self::Optional(_) | Self::Any | Self::None => self,
            other => Self::Optional(Box::new(other)),
        }
    }

    /// One member's union is that member, and a union takes the members of
    /// a union within it.
    pub(super) fn union(members: Vec<Py>) -> Self {
        let mut flat: Vec<Py> = Vec::new();
        for member in members {
            let inner = match member {
                Self::Union(inner) => inner,
                other => vec![other],
            };
            for member in inner {
                if !flat.contains(&member) {
                    flat.push(member);
                }
            }
        }
        match <[Py; 1]>::try_from(flat) {
            Ok([only]) => only,
            Err(flat) => Self::Union(flat),
        }
    }

    pub(super) fn render(&self) -> String {
        match self {
            Self::Named(name) => name.clone(),
            Self::Runtime(name) => (*name).to_owned(),
            Self::Any => "Any".into(),
            Self::Str => "str".into(),
            Self::Int => "int".into(),
            Self::Float => "float".into(),
            Self::Bool => "bool".into(),
            Self::Bytes => "bytes".into(),
            Self::None => "None".into(),
            Self::Literal(values) => format!("Literal[{}]", joined(values.iter().map(literal))),
            Self::List(item) => format!("List[{}]", item.render()),
            Self::Tuple(items) => format!("Tuple[{}]", joined(items.iter().map(Py::render))),
            Self::Dict(value) => format!("Dict[str, {}]", value.render()),
            Self::Optional(inner) => format!("Optional[{}]", inner.render()),
            Self::Union(members) => format!("Union[{}]", joined(members.iter().map(Py::render))),
        }
    }

    /// The names it refers to: of the types module, the runtime and
    /// `typing`.
    pub(super) fn names(&self, names: &mut Names) {
        match self {
            Self::Named(name) => {
                names.declared.insert(name.clone());
            }
            Self::Runtime(name) => {
                names.runtime.insert(*name);
            }
            Self::Any => names.typing("Any"),
            Self::Str | Self::Int | Self::Float | Self::Bool | Self::Bytes | Self::None => {}
            Self::Literal(_) => names.typing("Literal"),
            Self::List(item) => {
                names.typing("List");
                item.names(names);
            }
            Self::Tuple(items) => {
                names.typing("Tuple");
                items.iter().for_each(|item| item.names(names));
            }
            Self::Dict(value) => {
                names.typing("Dict");
                value.names(names);
            }
            Self::Optional(inner) => {
                names.typing("Optional");
                inner.names(names);
            }
            Self::Union(members) => {
                names.typing("Union");
                members.iter().for_each(|member| member.names(names));
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Names {
    pub(super) declared: BTreeSet<String>,
    pub(super) runtime: BTreeSet<&'static str>,
    pub(super) typing: BTreeSet<&'static str>,
    /// Whether it calls the runtime's helpers, through the module itself so
    /// that no command's function takes a helper's name.
    pub(super) helpers: bool,
}

impl Names {
    fn typing(&mut self, name: &'static str) {
        self.typing.insert(name);
    }

    /// The import lines that bring these names into a module of the package,
    /// `depth` packages below its root.
    pub(super) fn imports(&self, depth: usize) -> Vec<String> {
        let up = ".".repeat(depth + 1);
        let mut lines = Vec::new();
        if !self.typing.is_empty() {
            lines.push(import_line("typing", self.typing.iter().copied()));
        }
        if !self.runtime.is_empty() {
            lines.push(import_line(
                &format!("{up}_runtime"),
                self.runtime.iter().copied(),
            ));
        }
        if self.helpers {
            lines.push(format!("from {up} import _runtime"));
        }
        if !self.declared.is_empty() {
            lines.push(import_line(
                &format!("{up}types"),
                self.declared.iter().map(String::as_str),
            ));
        }
        lines
    }
}

fn import_line<'a>(module: &str, names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    let single = format!("from {module} import {}", names.join(", "));
    if single.len() <= LINE {
        return single;
    }
    let lines: Vec<String> = names.iter().map(|name| format!("    {name},\n")).collect();
    format!("from {module} import (\n{})", lines.concat())
}

/// The length a generated line keeps within where it can.
pub(super) const LINE: usize = 99;

fn joined(items: impl Iterator<Item = String>) -> String {
    items.collect::<Vec<_>>().join(", ")
}

/// `value` as a Python literal.
pub(super) fn literal(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        // A JSON string's escapes are Python's too.
        Value::Number(_) | Value::String(_) => value.to_string(),
        Value::Array(items) => format!("[{}]", joined(items.iter().map(literal))),
        Value::Object(entries) => format!(
            "{{{}}}",
            joined(entries.iter().map(|(key, value)| format!(
                "{}: {}",
                Value::from(key.as_str()),
                literal(value)
            )))
        ),
    }
}

/// `name` as a Python identifier: a keyword takes a trailing underscore.
pub(super) fn identifier(name: &str) -> String {
    let name = name.replace('-', "_");
    match KEYWORDS.contains(&name.as_str()) {
        true => format!("{name}_"),
        false => name,
    }
}

const KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

/// `words` in PascalCase: `retained_checked_out` becomes
/// `RetainedCheckedOut`.
pub(super) fn pascal(words: &str) -> String {
    words
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect()
}

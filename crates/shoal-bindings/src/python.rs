//! The Python bindings: the package `shoal.rpc` inside the package that
//! shoal-core installs, with a frozen dataclass for each record, a string
//! enum for each enum and a function for each method.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

use crate::{
    Error,
    document::Effect,
    model::{Body, Field, Method, Model, Type},
    names::{identifier, is_identifier, upper_snake},
};

/// The package's directory below the repository's root.
pub const PACKAGE: &str = "crates/shoal-core/src/python/shoal/rpc";

/// The Rust list that embeds the package's files in shoal-core.
pub const EMBEDDED: &str = "crates/shoal-core/src/python/rpc_files.rs";

const HEADER: &str = "# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.\n";

const CODEC: &str = include_str!("python/codec.py");
const RUNTIME: &str = include_str!("python/runtime.py");
const SESSION: &str = include_str!("python/session.py");

const KEYWORDS: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

/// What the generated modules import from `typing`.
const TYPING: &str =
    "from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union\n";

/// What the package's root defines besides its modules and the methods
/// without a subject.
const ROOT_NAMES: [&str; 11] = [
    "Call",
    "Disconnected",
    "PROTOCOL",
    "REQUEST_CANCELLED",
    "ResponseError",
    "RpcError",
    "Session",
    "Updates",
    "follow",
    "install",
    "start",
];

/// The names the types module imports, which no type may take.
const IMPORTED: [&str; 10] = [
    "Any",
    "Callable",
    "Dict",
    "List",
    "Literal",
    "Optional",
    "Tuple",
    "Union",
    "dataclasses",
    "enum",
];

/// Each file of the package, by its path below the repository's root, and
/// the list that embeds them.
pub fn files(model: &Model) -> Result<BTreeMap<String, String>, Error> {
    let mut package = BTreeMap::new();
    package.insert("_codec.py".to_owned(), format!("{HEADER}{CODEC}"));
    package.insert("_runtime.py".to_owned(), format!("{HEADER}{RUNTIME}"));
    package.insert("_session.py".to_owned(), format!("{HEADER}{SESSION}"));
    package.insert("types.py".to_owned(), types(model)?);
    package.insert("errors.py".to_owned(), errors(model));
    package.insert("events.py".to_owned(), events(model)?);
    let mut subjects: BTreeMap<&str, Vec<&Method>> = BTreeMap::new();
    let mut root = Vec::new();
    for method in &model.methods {
        match &method.subject {
            Some(subject) => subjects.entry(subject).or_default().push(method),
            None => root.push(method),
        }
    }
    for (subject, methods) in &subjects {
        let module = subject_module(methods)?;
        if package.insert(format!("{subject}.py"), module).is_some() {
            let place = format!("subject {subject}");
            return Err(Error::new(
                &place,
                "its module takes the name of a generated module",
            ));
        }
    }
    let subjects: Vec<&str> = subjects.keys().copied().collect();
    for method in &root {
        let name = identifier(&method.operation, &KEYWORDS);
        let mut modules = package.keys().map(|path| path.trim_end_matches(".py"));
        if ROOT_NAMES.contains(&name.as_str()) || modules.any(|module| module == name) {
            let place = format!("method {}", method.name);
            return Err(Error::new(
                &place,
                "its function takes a name the package's root defines",
            ));
        }
    }
    package.insert("__init__.py".to_owned(), init(model, &root, &subjects)?);
    let embedded = embedded(package.keys());
    let mut files: BTreeMap<String, String> = (package.into_iter())
        .map(|(path, text)| (format!("{PACKAGE}/{path}"), text))
        .collect();
    files.insert(EMBEDDED.to_owned(), embedded);
    Ok(files)
}

fn embedded<'a>(paths: impl Iterator<Item = &'a String>) -> String {
    let entries: Vec<String> = paths
        .map(|path| format!("    (\"rpc/{path}\", include_str!(\"shoal/rpc/{path}\")),\n"))
        .collect();
    format!(
        "// Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.\n\n\
         /// Each file of the package `shoal.rpc`, by its path below `shoal`.\n\
         #[rustfmt::skip]\n\
         pub(super) const RPC_FILES: [(&str, &str); {}] = [\n{}];\n",
        entries.len(),
        entries.concat()
    )
}

/// `text` as the body of a docstring indented by `indent`.
fn docstring(text: &str, indent: &str) -> String {
    let escaped = text.replace('\\', "\\\\").replace("\"\"\"", "\\\"\\\"\\\"");
    let lines: Vec<String> = (escaped.lines())
        .map(|line| match line {
            "" => String::new(),
            line => format!("{indent}{line}"),
        })
        .collect();
    let mut body = lines.join("\n");
    // A quote right before the closing quotes would end the string early.
    if body.ends_with('"') {
        body.push(' ');
    }
    format!("{indent}\"\"\"{}\"\"\"\n", body.trim_start())
}

fn class_name(name: &str) -> Result<&str, Error> {
    if is_identifier(name) && !KEYWORDS.contains(&name) && !IMPORTED.contains(&name) {
        Ok(name)
    } else {
        Err(Error::new(
            &format!("type {name}"),
            "its name is no Python identifier, or one the module imports",
        ))
    }
}

fn expression(ty: &Type) -> String {
    match ty {
        Type::Any => "Any".into(),
        Type::Null => "None".into(),
        Type::Bool => "bool".into(),
        Type::Integer => "int".into(),
        Type::WideInteger => "_codec.Wide".into(),
        Type::Number => "float".into(),
        Type::String => "str".into(),
        Type::Literal(value) => format!("Literal[{}]", string(value)),
        Type::List(item) => format!("List[{}]", expression(item)),
        Type::Tuple(items) => {
            let items: Vec<String> = items.iter().map(expression).collect();
            format!("Tuple[{}]", items.join(", "))
        }
        Type::Map(values) => format!("Dict[str, {}]", expression(values)),
        Type::Named(name) => name.clone(),
    }
}

fn string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// Every name of a definition that `ty` mentions.
fn mentioned(ty: &Type, names: &mut BTreeSet<String>) {
    match ty {
        Type::Named(name) => {
            names.insert(name.clone());
        }
        Type::List(inner) | Type::Map(inner) => mentioned(inner, names),
        Type::Tuple(items) => items.iter().for_each(|item| mentioned(item, names)),
        Type::Any
        | Type::Null
        | Type::Bool
        | Type::Integer
        | Type::WideInteger
        | Type::Number
        | Type::String
        | Type::Literal(_) => {}
    }
}

/// The members of `values`, each named for its wire spelling.
fn members(place: &str, values: &[String]) -> Result<Vec<(String, String)>, Error> {
    let mut seen = BTreeMap::new();
    let mut members = Vec::new();
    for value in values {
        let member = upper_snake(value);
        if !is_identifier(&member) {
            return Err(Error::new(place, format!("{value} spells no identifier")));
        }
        if let Some(other) = seen.insert(member.clone(), value) {
            return Err(Error::new(
                place,
                format!("{other} and {value} both name {member}"),
            ));
        }
        members.push((member, value.clone()));
    }
    Ok(members)
}

fn enum_class(name: &str, description: Option<&str>, values: &[(String, String)]) -> String {
    let mut text = format!("class {name}(str, enum.Enum):\n");
    if let Some(description) = description {
        text += &docstring(description, "    ");
    }
    for (member, value) in values {
        let _ = writeln!(text, "    {member} = {}", string(value));
    }
    text
}

fn types(model: &Model) -> Result<String, Error> {
    let mut enums = String::new();
    let mut classes = String::new();
    let mut aliases = BTreeMap::new();
    for (name, definition) in &model.definitions {
        let name = class_name(name)?;
        let description = definition.description.as_deref();
        match &definition.body {
            Body::Enum(values) => {
                let values = members(&format!("enum {name}"), values)?;
                enums += &format!("\n\n{}", enum_class(name, description, &values));
            }
            Body::Record(fields) => {
                classes += &format!("\n\n{}", record(model, name, description, fields)?);
            }
            Body::Alias(ty) => {
                aliases.insert(name, expression(ty));
            }
            Body::Union(union) => {
                let members: Vec<String> = union.members.iter().map(expression).collect();
                let expression = match &members[..] {
                    [only] => only.clone(),
                    _ => format!("Union[{}]", members.join(", ")),
                };
                aliases.insert(name, expression);
            }
        }
    }
    let mut text = format!(
        "{HEADER}\"\"\"The public API's types.\"\"\"\nfrom __future__ import annotations\n\n\
         import dataclasses\nimport enum\n{TYPING}\nfrom . import _codec\n"
    );
    text += &enums;
    text += &classes;
    text += "\n\n";
    for name in alias_order(model, &aliases) {
        let _ = writeln!(text, "{name} = {}", aliases[name.as_str()]);
    }
    Ok(text)
}

/// The aliases in an order where each follows those it names.
fn alias_order(model: &Model, aliases: &BTreeMap<&str, String>) -> Vec<String> {
    fn visit(
        name: &str,
        model: &Model,
        aliases: &BTreeMap<&str, String>,
        order: &mut Vec<String>,
        seen: &mut BTreeSet<String>,
    ) {
        if !seen.insert(name.to_owned()) {
            return;
        }
        let mut names = BTreeSet::new();
        match model
            .definitions
            .get(name)
            .map(|definition| &definition.body)
        {
            Some(Body::Alias(ty)) => mentioned(ty, &mut names),
            Some(Body::Union(union)) => union
                .members
                .iter()
                .for_each(|ty| mentioned(ty, &mut names)),
            _ => {}
        }
        for other in names
            .iter()
            .filter(|other| aliases.contains_key(other.as_str()))
        {
            visit(other, model, aliases, order, seen);
        }
        order.push(name.to_owned());
    }
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    for name in aliases.keys() {
        visit(name, model, aliases, &mut order, &mut seen);
    }
    order
}

fn record(
    model: &Model,
    name: &str,
    description: Option<&str>,
    fields: &[Field],
) -> Result<String, Error> {
    let mut text = format!("@dataclasses.dataclass(frozen=True)\nclass {name}:\n");
    if let Some(description) = description {
        text += &docstring(description, "    ");
    }
    let tag = tag_of(model, name);
    if let Some((field, value)) = &tag {
        let _ = writeln!(text, "    _tag = ({}, {})", string(field), string(value));
    }
    let required = fields
        .iter()
        .filter(|field| field.required && !matches!(field.ty, Type::Literal(_)));
    let literals = fields
        .iter()
        .filter(|field| matches!(field.ty, Type::Literal(_)));
    let optional = fields
        .iter()
        .filter(|field| !field.required && !matches!(field.ty, Type::Literal(_)));
    let mut lines = Vec::new();
    for field in required {
        lines.push(field_line(field, &expression(&field.ty), None));
    }
    for field in literals {
        let Type::Literal(value) = &field.ty else {
            continue;
        };
        lines.push(field_line(
            field,
            &expression(&field.ty),
            Some(&string(value)),
        ));
    }
    for field in optional {
        let ty = format!("Optional[{}]", expression(&field.ty));
        lines.push(field_line(field, &ty, Some("None")));
    }
    if lines.is_empty() {
        lines.push("    pass\n".into());
    }
    text += &lines.concat();
    Ok(text)
}

/// The tag field and value of `name` when it is a member of a tagged union.
fn tag_of(model: &Model, name: &str) -> Option<(String, String)> {
    model.definitions.values().find_map(|definition| {
        let Body::Union(union) = &definition.body else {
            return None;
        };
        let tag = union.tag.as_ref()?;
        let member = union
            .members
            .iter()
            .find(|member| **member == Type::Named(name.to_owned()))?;
        let field = model
            .record(member)?
            .iter()
            .find(|field| field.name == tag.field)?;
        match &field.ty {
            Type::Literal(value) => Some((tag.field.clone(), value.clone())),
            _ => None,
        }
    })
}

fn field_line(field: &Field, ty: &str, default: Option<&str>) -> String {
    let name = identifier(&field.name, &KEYWORDS);
    let mut line = format!("    {name}: {ty}");
    match (name == field.name, default) {
        (true, Some(default)) => {
            let _ = write!(line, " = {default}");
        }
        (true, None) => {}
        (false, Some(default)) => {
            let _ = write!(
                line,
                " = _codec.named({}, default={default})",
                string(&field.name)
            );
        }
        (false, None) => {
            let _ = write!(line, " = _codec.named({})", string(&field.name));
        }
    }
    line.push('\n');
    if let Some(description) = &field.description {
        line += &docstring(description, "    ");
    }
    line
}

fn errors(model: &Model) -> String {
    format!(
        "{HEADER}\"\"\"How a request fails.\"\"\"\nfrom __future__ import annotations\n\n\
         from typing import Any, Optional\n\n\
         from . import _codec\nfrom ._runtime import ResponseError\nfrom .types import Failure, FailureCode\n\n\
         FAILURE = {}\n\"\"\"The JSON-RPC error code of every Shoal failure.\"\"\"\n\n\n\
         class RpcError(Exception):\n\
         \x20   \"\"\"A failed request: `rpc_code` is its JSON-RPC error code, and a\n\
         \x20   Shoal failure's `failure` gives its `code` and details.\"\"\"\n\n\
         \x20   def __init__(self, rpc_code: int, message: str, failure: Optional[Failure]) -> None:\n\
         \x20       super().__init__(message)\n\
         \x20       self.rpc_code = rpc_code\n\
         \x20       self.message = message\n\
         \x20       self.failure = failure\n\n\
         \x20   @property\n\
         \x20   def code(self) -> Optional[FailureCode]:\n\
         \x20       return self.failure.code if self.failure is not None else None\n\n\
         \x20   @property\n\
         \x20   def details(self) -> Any:\n\
         \x20       return self.failure.details if self.failure is not None else None\n\n\
         \x20   @classmethod\n\
         \x20   def of(cls, error: ResponseError) -> \"RpcError\":\n\
         \x20       failure = None\n\
         \x20       if error.code == FAILURE and error.data is not None:\n\
         \x20           failure = _codec.decode(Failure, error.data)\n\
         \x20       return cls(error.code, error.message, failure)\n",
        model.failure_code
    )
}

fn events(model: &Model) -> Result<String, Error> {
    let values = members("the events", &model.events)?;
    let class = enum_class(
        "Event",
        Some("What a notification reports, such as a space's record that changed."),
        &values,
    );
    Ok(format!(
        "{HEADER}\"\"\"The events the notifications report.\"\"\"\nimport enum\n\n\n{class}"
    ))
}

fn subject_module(methods: &[&Method]) -> Result<String, Error> {
    let mut functions = String::new();
    let mut names = BTreeSet::new();
    for method in methods {
        functions += &format!("\n\n{}", function(method, &mut names)?);
    }
    Ok(format!("{HEADER}{}{functions}", imports(&names)))
}

fn imports(names: &BTreeSet<String>) -> String {
    let mut text =
        format!("from __future__ import annotations\n\n{TYPING}\nfrom . import _codec, _runtime\n");
    if !names.is_empty() {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let _ = writeln!(
            text,
            "from .types import (\n    {},\n)",
            names.join(",\n    ")
        );
    }
    text
}

fn init(model: &Model, root: &[&Method], subjects: &[&str]) -> Result<String, Error> {
    let mut functions = String::new();
    let mut names = BTreeSet::new();
    for method in root {
        functions += &format!("\n\n{}", function(method, &mut names)?);
    }
    let mut modules: Vec<&str> = subjects.to_vec();
    modules.extend(["errors", "events", "types"]);
    modules.sort_unstable();
    Ok(format!(
        "{HEADER}\"\"\"Shoal's public API over JSON-RPC: a function for each method, which\n\
         sends its request through the caller's `shoal rpc` session, or the function\n\
         a runtime passes to `install`.\"\"\"\n\
         {}from ._runtime import ResponseError, install\n\
         from ._session import REQUEST_CANCELLED, Call, Disconnected, Session, Updates, follow, start\n\
         from .errors import RpcError\n\
         from . import {}\n\nPROTOCOL = {}\n\"\"\"The public protocol these bindings speak, which \
         `initialize` names.\"\"\"\n{functions}",
        imports(&names),
        modules.join(", "),
        string(&model.protocol),
    ))
}

/// The function of `method`: its target first, its other parameters by
/// keyword, and a handler of the notifications it starts.
fn function(method: &Method, names: &mut BTreeSet<String>) -> Result<String, Error> {
    let name = identifier(&method.operation, &KEYWORDS);
    let argument = |field: &Field| identifier(&field.name, &KEYWORDS);
    let mut signature = Vec::new();
    if let Some(target) = &method.target {
        signature.push(format!(
            "    {}: {},\n",
            argument(target),
            expression(&target.ty)
        ));
    }
    if !method.params.is_empty() || method.notification.is_some() {
        signature.push("    *,\n".to_owned());
    }
    for field in method.params.iter().filter(|field| field.required) {
        signature.push(format!(
            "    {}: {},\n",
            argument(field),
            expression(&field.ty)
        ));
    }
    let mut notification = String::new();
    if let Some((notification_name, params_type)) = &method.notification {
        mentioned(params_type, names);
        let update = notification_name
            .rsplit('/')
            .next()
            .unwrap_or("notification");
        let handler = format!("on_{}", identifier(update, &KEYWORDS));
        let params_type = expression(params_type);
        signature.push(format!("    {handler}: Callable[[{params_type}], None],\n"));
        notification = format!(
            "        notification=({}, {params_type}, {handler}),\n",
            string(notification_name),
        );
    }
    for field in method.params.iter().filter(|field| !field.required) {
        let ty = expression(&field.ty);
        signature.push(format!("    {}: Optional[{ty}] = None,\n", argument(field)));
    }
    let mut params = String::new();
    for field in method.target.iter().chain(&method.params) {
        mentioned(&field.ty, names);
        let _ = writeln!(
            params,
            "            ({}, {}, {}),",
            string(&field.name),
            param_type(field),
            argument(field)
        );
    }
    mentioned(&method.result, names);
    let result = expression(&method.result);
    let mut text = format!("def {name}(\n{}) -> {result}:\n", signature.concat());
    if let Some(description) = &method.description {
        text += &docstring(description, "    ");
    }
    let writes = match method.effect {
        Effect::Read => "",
        Effect::Write => "        write=True,\n",
    };
    let _ = write!(
        text,
        "    return _runtime.call(\n        {},\n        [\n{params}        ],\n        {result},\n{notification}{writes}    )\n",
        string(&method.name),
    );
    Ok(text)
}

fn param_type(field: &Field) -> String {
    if field.required {
        expression(&field.ty)
    } else {
        format!("Optional[{}]", expression(&field.ty))
    }
}

#[cfg(test)]
mod tests;

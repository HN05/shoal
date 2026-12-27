//! The Lua bindings: Lua language server annotations for each type, named
//! constants for each enumerated value, and a function for each method that
//! a runtime binds to its request function.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

use crate::{
    Error,
    model::{Body, Field, Method, Model, Type},
    names::{constant, is_identifier, snake},
};

/// The directory of the generated modules below the library's root.
pub const DIRECTORY: &str = "shoal/generated";

const HEADER: &str =
    "-- Generated from crates/shoal-bindings/openrpc.json when shoal-core builds.\n";

const KEYWORDS: [&str; 22] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

/// The table that holds the failure codes, and the one that holds the
/// events, at the root of the bindings.
const ERRORS: &str = "errors";
const EVENTS: &str = "events";

/// The keys of the constants' root besides the subjects.
const ROOT_KEYS: [&str; 3] = ["PROTOCOL", ERRORS, EVENTS];

/// Each generated module, by its path below the library's root.
pub fn files(model: &Model) -> Result<BTreeMap<String, String>, Error> {
    let namespaces = namespaces(model)?;
    let mut files = BTreeMap::new();
    files.insert(format!("{DIRECTORY}/types.lua"), types(model));
    files.insert(
        format!("{DIRECTORY}/constants.lua"),
        constants(model, &namespaces)?,
    );
    files.insert(format!("{DIRECTORY}/methods.lua"), methods(model));
    Ok(files)
}

fn annotation(ty: &Type) -> String {
    match ty {
        Type::Any => "any".into(),
        Type::Null => "nil".into(),
        Type::Bool => "boolean".into(),
        Type::Integer => "integer".into(),
        Type::WideInteger | Type::String => "string".into(),
        Type::Number => "number".into(),
        Type::Literal(value) => string(value),
        Type::List(item) => list(item),
        Type::Tuple(items) => match items.split_first() {
            Some((first, rest)) if rest.iter().all(|item| item == first) => list(first),
            _ => list(&Type::Any),
        },
        Type::Map(values) => format!("table<string, {}>", annotation(values)),
        Type::Named(name) => format!("shoal.{name}"),
    }
}

fn string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn list(item: &Type) -> String {
    let item = annotation(item);
    if item.contains('|') {
        format!("({item})[]")
    } else {
        format!("{item}[]")
    }
}

/// A key of a table constructor or index, bracketed where it is a keyword.
fn key(name: &str) -> String {
    if is_identifier(name) && !KEYWORDS.contains(&name) {
        name.to_owned()
    } else {
        format!("[{}]", string(name))
    }
}

/// `table.name`, or `table["name"]` where `name` is a keyword.
fn index(table: &str, name: &str) -> String {
    if is_identifier(name) && !KEYWORDS.contains(&name) {
        format!("{table}.{name}")
    } else {
        format!("{table}[{}]", string(name))
    }
}

fn comment(text: &str) -> String {
    text.lines().map(|line| format!("---{line}\n")).collect()
}

fn types(model: &Model) -> String {
    let mut text = format!("{HEADER}---@meta\n");
    for (name, definition) in &model.definitions {
        text.push('\n');
        if let Some(description) = &definition.description {
            text += &comment(description);
        }
        match &definition.body {
            Body::Enum(values) => {
                let values: Vec<String> = values.iter().map(|value| string(value)).collect();
                let _ = writeln!(text, "---@alias shoal.{name} {}", values.join("|"));
            }
            Body::Alias(ty) => {
                let _ = writeln!(text, "---@alias shoal.{name} {}", annotation(ty));
            }
            Body::Union(union) => {
                let members: Vec<String> = union.members.iter().map(annotation).collect();
                let _ = writeln!(text, "---@alias shoal.{name} {}", members.join("|"));
            }
            Body::Record(fields) => {
                let _ = writeln!(text, "---@class shoal.{name}");
                for field in fields {
                    let optional = if field.required { "" } else { "?" };
                    let _ = write!(
                        text,
                        "---@field {}{optional} {}",
                        field.name,
                        annotation(&field.ty)
                    );
                    match &field.description {
                        Some(description) => {
                            let _ = writeln!(text, " {}", description.replace('\n', " "));
                        }
                        None => text.push('\n'),
                    }
                }
            }
        }
    }
    text
}

/// The table below the bindings' root that holds each enum's constants:
/// the subject whose singular begins the enum's name, as `threads.kind`
/// for `ThreadKind`, when that subject's methods reach it, else the first
/// subject whose methods reach it.
fn namespaces(model: &Model) -> Result<BTreeMap<String, (String, String)>, Error> {
    let subjects: Vec<&str> = (model.methods.iter())
        .filter_map(|method| method.subject.as_deref())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut reached: BTreeMap<String, String> = BTreeMap::new();
    let mut reaching: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for method in &model.methods {
        let Some(subject) = &method.subject else {
            continue;
        };
        let mut names = BTreeSet::new();
        let roots = (method
            .target
            .iter()
            .chain(&method.params)
            .map(|field| &field.ty))
        .chain([&method.result])
        .chain(method.notification.iter().map(|(_, params)| params));
        for root in roots {
            reach(model, root, &mut names);
        }
        for name in names {
            reaching
                .entry(name.clone())
                .or_default()
                .insert(subject.clone());
            reached.entry(name).or_insert_with(|| subject.clone());
        }
    }
    let failure_codes = failure_codes(model);
    let mut namespaces = BTreeMap::new();
    for (name, definition) in &model.definitions {
        if !matches!(definition.body, Body::Enum(_)) || Some(name.as_str()) == failure_codes {
            continue;
        }
        let prefixed = subjects.iter().find_map(|subject| {
            let singular = crate::names::pascal(subject.strip_suffix('s').unwrap_or(subject));
            let rest = name.strip_prefix(&singular)?;
            let reaches = reaching
                .get(name)
                .is_some_and(|reaching| reaching.contains(*subject));
            (!rest.is_empty() && reaches).then(|| (subject.to_string(), snake(rest)))
        });
        let namespace = prefixed.or_else(|| {
            let subject = reached.get(name)?;
            Some((subject.clone(), snake(name)))
        });
        if let Some(namespace) = namespace {
            namespaces.insert(name.clone(), namespace);
        }
    }
    let mut taken: BTreeMap<(String, String), String> = BTreeMap::new();
    for method in &model.methods {
        if let Some(subject) = &method.subject {
            taken.insert(
                (subject.clone(), snake(&method.operation)),
                method.name.clone(),
            );
        }
    }
    for (name, namespace) in &namespaces {
        if let Some(other) = taken.insert(namespace.clone(), name.clone()) {
            return Err(Error::new(
                &format!("enum {name}"),
                format!(
                    "its constants take shoal.{}.{}, which {other} has",
                    namespace.0, namespace.1
                ),
            ));
        }
    }
    Ok(namespaces)
}

/// The name of the enum of failure codes.
fn failure_codes(model: &Model) -> Option<&str> {
    let code = model
        .record(&model.failure)?
        .iter()
        .find(|field| field.name == "code")?;
    match &code.ty {
        Type::Named(name) => Some(name),
        _ => None,
    }
}

/// Every definition that `ty` names, directly or through others.
fn reach(model: &Model, ty: &Type, names: &mut BTreeSet<String>) {
    match ty {
        Type::Named(name) => {
            if !names.insert(name.clone()) {
                return;
            }
            match model
                .definitions
                .get(name)
                .map(|definition| &definition.body)
            {
                Some(Body::Alias(ty)) => reach(model, ty, names),
                Some(Body::Record(fields)) => fields
                    .iter()
                    .for_each(|field| reach(model, &field.ty, names)),
                Some(Body::Union(union)) => {
                    union
                        .members
                        .iter()
                        .for_each(|member| reach(model, member, names));
                    if let Some(tag) = &union.tag {
                        names.insert(tag.values.clone());
                    }
                }
                Some(Body::Enum(_)) | None => {}
            }
        }
        Type::List(inner) | Type::Map(inner) => reach(model, inner, names),
        Type::Tuple(items) => items.iter().for_each(|item| reach(model, item, names)),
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

/// The constants of `values`, each named for its wire spelling.
fn table(place: &str, values: &[String], indent: &str) -> Result<String, Error> {
    let mut seen = BTreeMap::new();
    let mut text = String::from("{\n");
    for value in values {
        let constant = constant(value);
        if !is_identifier(&constant) {
            return Err(Error::new(place, format!("{value} spells no identifier")));
        }
        if let Some(other) = seen.insert(constant.clone(), value) {
            return Err(Error::new(
                place,
                format!("{other} and {value} both name {constant}"),
            ));
        }
        let _ = writeln!(text, "{indent}    {constant} = {},", string(value));
    }
    let _ = write!(text, "{indent}}}");
    Ok(text)
}

fn constants(
    model: &Model,
    namespaces: &BTreeMap<String, (String, String)>,
) -> Result<String, Error> {
    let mut subjects: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for (name, (subject, constant)) in namespaces {
        subjects.entry(subject).or_default().push((constant, name));
    }
    for method in &model.methods {
        if let Some(subject) = &method.subject {
            subjects.entry(subject).or_default();
        }
    }
    if let Some(subject) = subjects.keys().find(|subject| ROOT_KEYS.contains(subject)) {
        return Err(Error::new(
            &format!("subject {subject}"),
            "its constants take a key the bindings' root holds",
        ));
    }
    let mut text = format!(
        "{HEADER}---The public API's protocol, its failure codes and events, and each\n\
         ---enum's values, by the subject that uses it.\nreturn {{\n    PROTOCOL = {},\n",
        string(&model.protocol)
    );
    let _ = writeln!(
        text,
        "    {ERRORS} = {},",
        table("the failure codes", &model.errors, "    ")?
    );
    let _ = writeln!(
        text,
        "    {EVENTS} = {},",
        table("the events", &model.events, "    ")?
    );
    for (subject, enums) in subjects {
        let _ = writeln!(text, "    {} = {{", key(subject));
        let mut enums = enums;
        enums.sort_unstable();
        for (constant, name) in enums {
            let Some(Body::Enum(values)) = model
                .definitions
                .get(name)
                .map(|definition| &definition.body)
            else {
                continue;
            };
            let values = table(&format!("enum {name}"), values, "        ")?;
            let _ = writeln!(text, "        {} = {values},", key(constant));
        }
        text += "    },\n";
    }
    text += "}\n";
    Ok(text)
}

fn methods(model: &Model) -> String {
    let mut subjects: BTreeMap<&str, Vec<&Method>> = BTreeMap::new();
    let mut root = Vec::new();
    for method in &model.methods {
        match &method.subject {
            Some(subject) => subjects.entry(subject).or_default().push(method),
            None => root.push(method),
        }
    }
    let mut text = format!(
        "{HEADER}---@class shoal.Error\n\
         ---@field code? string The failure code of a Shoal failure, such as `not_found`.\n\
         ---@field message string\n\
         ---@field details? shoal.Details What a client acts on, such as the approval request.\n\
         ---@field rpc_code integer The JSON-RPC error code.\n\n\
         ---What sends the methods' requests. `request` sends one and passes the\n\
         ---JSON-RPC error and result through `decode`. With a callback, it calls\n\
         ---the callback once with what `decode` returns, `(err, result)`. A call\n\
         ---returns what `request` returns: `require(\"shoal\")` gives the request\n\
         ---with a callback, and the result inside `shoal.async`.\n\
         ---@class shoal.Runtime\n\
         ---@field request fun(method: string, params: table, decode: fun(err: table?, result: any): (shoal.Error?, any), callback?: function, notification?: {{method: string, handler: function}}): any\n\n\
         ---Turn a JSON-RPC error into a `shoal.Error`.\n\
         ---@param err table\n\
         ---@return shoal.Error\n\
         local function failure(err)\n\
         \x20   local data = err.data\n\
         \x20   if type(data) ~= \"table\" or err.code ~= {} then\n\
         \x20       data = {{}}\n\
         \x20   end\n\
         \x20   return {{ code = data.code, message = err.message, details = data.details, rpc_code = err.code }}\n\
         end\n\n\
         ---@param err table?\n\
         ---@param result any\n\
         local function decode(err, result)\n\
         \x20   if err ~= nil then\n\
         \x20       return failure(err), nil\n\
         \x20   end\n\
         \x20   return nil, result\n\
         end\n\n\
         ---Bind each method to `runtime`, whose `request` sends one request and\n\
         ---delivers what `decode` makes of its response.\n\
         ---@param runtime shoal.Runtime\n\
         return function(runtime)\n\
         \x20   local request = runtime.request\n\
         \x20   local api = {{}}\n",
        model.failure_code
    );
    for method in root {
        text += &function(method, "api");
    }
    for (subject, methods) in subjects {
        let table = index("api", subject);
        let _ = writeln!(text, "    {table} = {{}}");
        for method in methods {
            text += &function(method, &table);
        }
    }
    text += "    return api\nend\n";
    text
}

/// The function of `method`: its target first, its other parameters in a
/// table, an optional callback last, and before it the handler of the
/// notifications it starts.
fn function(method: &Method, table: &str) -> String {
    let mut text = String::from("\n");
    if let Some(description) = &method.description {
        text += &comment(description).replace("---", "    ---");
    }
    let mut arguments = Vec::new();
    if let Some(target) = &method.target {
        let _ = writeln!(
            text,
            "    ---@param {} {}",
            argument(&target.name),
            annotation(&target.ty)
        );
        arguments.push(argument(&target.name));
    }
    let optional = if method.params.iter().any(|field| field.required) {
        ""
    } else {
        "?"
    };
    let _ = writeln!(
        text,
        "    ---@param opts{optional} {}",
        options(&method.params)
    );
    arguments.push("opts".to_owned());
    let mut notification = String::new();
    if let Some((name, params)) = &method.notification {
        let _ = writeln!(
            text,
            "    ---@param on_update fun(params: {})",
            annotation(params)
        );
        arguments.push("on_update".to_owned());
        notification = format!(", {{ method = {}, handler = on_update }}", string(name));
    }
    let _ = writeln!(
        text,
        "    ---@param callback? fun(err: shoal.Error?, result: {}?)",
        annotation(&method.result)
    );
    arguments.push("callback".to_owned());
    let _ = writeln!(
        text,
        "    ---@return {}|shoal.Request? result Inside `shoal.async`, the result; with a callback, the request.",
        annotation(&method.result)
    );
    let _ = writeln!(
        text,
        "    {} = function({})",
        index(table, &method.operation),
        arguments.join(", ")
    );
    text += "        opts = opts or {}\n        local params = {\n";
    if let Some(target) = &method.target {
        let _ = writeln!(
            text,
            "            {} = {},",
            key(&target.name),
            argument(&target.name)
        );
    }
    for field in &method.params {
        let _ = writeln!(
            text,
            "            {} = {},",
            key(&field.name),
            index("opts", &field.name)
        );
    }
    let _ = writeln!(
        text,
        "        }}\n        return request({}, params, decode, callback{notification})\n    end",
        string(&method.name)
    );
    text
}

fn argument(name: &str) -> String {
    if KEYWORDS.contains(&name) {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}

fn options(params: &[Field]) -> String {
    let fields: Vec<String> = (params.iter())
        .map(|field| {
            let optional = if field.required { "" } else { "?" };
            format!("{}{optional}: {}", field.name, annotation(&field.ty))
        })
        .collect();
    format!("{{{}}}", fields.join(", "))
}

#[cfg(test)]
mod tests;

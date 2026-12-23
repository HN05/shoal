use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Map, Value};

use super::{
    blocks::{Blocks, Named, def_name, is_null, reserved, unique},
    py::{Names, Py, identifier, literal, pascal},
};

/// The types module: a frozen dataclass for each object, and an alias for
/// each other named type.
pub(super) struct Types<'a> {
    schemas: &'a [Value],
    blocks: &'a Blocks,
    taken: BTreeSet<String>,
    classes: Vec<Class>,
    aliases: Vec<(String, Py)>,
}

struct Class {
    name: String,
    fields: Vec<Field>,
}

struct Field {
    name: String,
    json: String,
    py: Py,
    /// What an absent field reads as; a required field has none.
    absent: Option<Value>,
}

/// One shape an object takes: its own fields, with those of the types it
/// flattens in.
#[derive(Clone, Default)]
struct Alternative<'a> {
    fields: Vec<(&'a str, &'a Value, bool)>,
}

impl<'a> Types<'a> {
    pub(super) fn new(schemas: &'a [Value], blocks: &'a Blocks) -> Result<Self> {
        let mut taken = reserved();
        taken.extend(blocks.each().into_iter().map(|(name, _)| name.to_owned()));
        let mut types = Self {
            schemas,
            blocks,
            taken,
            classes: Vec::new(),
            aliases: Vec::new(),
        };
        for (name, named) in blocks.each() {
            types
                .declare(name, named)
                .with_context(|| format!("declare {name}"))?;
        }
        Ok(types)
    }

    /// The type of what schema `schema` describes.
    pub(super) fn root(&mut self, schema: usize) -> Result<Py> {
        if let Some(name) = self.blocks.root(schema) {
            return Ok(Py::Named(name.to_owned()));
        }
        let root = &self.schemas[schema];
        let title = root
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Output");
        self.expression(root, schema, &pascal(title))
    }

    pub(super) fn listing_and_item(&self, output: &Py) -> Result<(Py, Py)> {
        if let [first, second] = self.union_members(output) {
            for (listing, item) in [(first, second), (second, first)] {
                if self.union_members(listing).iter().any(|variant| {
                    matches!(variant, Py::List(inner) if self.union_members(item).contains(inner))
                }) {
                    return Ok((listing.clone(), item.clone()));
                }
            }
        }
        bail!("expected a choice between a list and a single entry, got {output:?}")
    }

    /// What a command that takes `--live` prints without it, and each line it
    /// prints with it.
    pub(super) fn once_and_live(&self, output: &Py) -> Result<(Py, Py)> {
        let live = Py::Named("LiveChange".into());
        let (lines, once): (Vec<Py>, Vec<Py>) =
            (self.union_members(output).iter().cloned()).partition(|member| *member == live);
        ensure!(
            !lines.is_empty() && !once.is_empty(),
            "expected a choice between an output and a live change, got {output:?}"
        );
        Ok((Py::union(once), live))
    }

    fn union_members<'b>(&'b self, py: &'b Py) -> &'b [Py] {
        match py {
            Py::Union(members) => members,
            Py::Named(name) => match self.aliases.iter().find(|(alias, _)| alias == name) {
                Some((_, Py::Union(members))) => members,
                _ => std::slice::from_ref(py),
            },
            _ => std::slice::from_ref(py),
        }
    }

    fn declare(&mut self, name: &str, named: &Named) -> Result<()> {
        let schema = &self.schemas[named.schema];
        let value = match &named.def {
            Some(def) => &schema["$defs"][def],
            None => schema,
        };
        let py = match is_object(value) {
            true => self.object(value, named.schema, name)?,
            false => self.expression(value, named.schema, name)?,
        };
        if py != Py::Named(name.to_owned()) {
            self.aliases.push((name.to_owned(), py));
        }
        Ok(())
    }

    fn expression(&mut self, value: &'a Value, schema: usize, hint: &str) -> Result<Py> {
        let Value::Object(entries) = value else {
            return match value {
                Value::Bool(true) => Ok(Py::Any),
                other => bail!("no type admits only {other}"),
            };
        };
        if is_object(value) {
            let name = unique(hint, &mut self.taken);
            let py = self.object(value, schema, &name)?;
            let lists_null = (entries.get("type").and_then(Value::as_array))
                .is_some_and(|types| types.iter().any(|kind| kind == "null"));
            return Ok(match lists_null {
                true => py.optional(),
                false => py,
            });
        }
        if let Some(reference) = entries.get("$ref").and_then(Value::as_str) {
            return Ok(Py::Named(
                self.blocks.referenced(schema, reference)?.to_owned(),
            ));
        }
        if let Some(branches) = choice(entries) {
            return self.choice(branches, schema, hint);
        }
        if let Some(values) = entries.get("enum").and_then(Value::as_array) {
            return Ok(literal_of(values));
        }
        if let Some(value) = entries.get("const") {
            return Ok(literal_of(std::slice::from_ref(value)));
        }
        match entries.get("type") {
            None => Ok(Py::Any),
            Some(Value::Array(types)) => self.nullable(entries, types, schema, hint),
            Some(Value::String(kind)) => self.typed(entries, kind, schema, hint),
            Some(other) => bail!("no type {other}"),
        }
    }

    /// A type that lists `null` among its types.
    fn nullable(
        &mut self,
        entries: &'a Map<String, Value>,
        types: &[Value],
        schema: usize,
        hint: &str,
    ) -> Result<Py> {
        let others: Vec<&Value> = types.iter().filter(|kind| *kind != "null").collect();
        let [Value::String(kind)] = others.as_slice() else {
            bail!("no type admits each of {types:?}");
        };
        let py = self.typed(entries, kind, schema, hint)?;
        Ok(match types.len() > others.len() {
            true => py.optional(),
            false => py,
        })
    }

    fn typed(
        &mut self,
        entries: &'a Map<String, Value>,
        kind: &str,
        schema: usize,
        hint: &str,
    ) -> Result<Py> {
        Ok(match kind {
            "string" => Py::Str,
            "integer" => Py::Int,
            "number" => Py::Float,
            "boolean" => Py::Bool,
            "null" => Py::None,
            "array" => self.array(entries, schema, hint)?,
            "object" => match entries.get("additionalProperties") {
                Some(Value::Object(values)) if !values.is_empty() => {
                    let value = &entries["additionalProperties"];
                    Py::Dict(Box::new(self.expression(
                        value,
                        schema,
                        &format!("{hint}Value"),
                    )?))
                }
                _ => Py::Dict(Box::new(Py::Any)),
            },
            other => bail!("no type {other}"),
        })
    }

    fn array(&mut self, entries: &'a Map<String, Value>, schema: usize, hint: &str) -> Result<Py> {
        let length = |key: &str| entries.get(key).and_then(Value::as_u64);
        let fixed = match (length("minItems"), length("maxItems")) {
            (Some(min), Some(max)) if min == max => Some(usize::try_from(min)?),
            _ => None,
        };
        if let Some(prefix) = entries.get("prefixItems").and_then(Value::as_array) {
            if fixed != Some(prefix.len()) {
                bail!("cannot represent a variable-length array with prefixItems");
            }
            let items = prefix
                .iter()
                .map(|item| self.expression(item, schema, &format!("{hint}Item")))
                .collect::<Result<Vec<_>>>()?;
            return Ok(Py::Tuple(items));
        }
        let items = entries.get("items").context("an array without items")?;
        let item = self.expression(items, schema, &format!("{hint}Item"))?;
        Ok(match fixed {
            Some(len) => Py::Tuple(std::iter::repeat_n(item, len).collect()),
            None => Py::List(Box::new(item)),
        })
    }

    /// A choice between types: a union of each branch's type, where each
    /// object branch is a class of its own for each shape it takes.
    fn choice(&mut self, branches: &'a [Value], schema: usize, hint: &str) -> Result<Py> {
        let mut members = Vec::new();
        let mut objects = Vec::new();
        for branch in branches.iter().filter(|branch| !is_null(branch)) {
            match is_object(branch) {
                true => {
                    for alternative in self.alternatives(branch, schema)? {
                        objects.push(alternative);
                        members.push(None);
                    }
                }
                false => members.push(Some(self.expression(branch, schema, hint)?)),
            }
        }
        let mut classes = self.variants(hint, &objects, schema)?.into_iter();
        let members = (members.into_iter())
            .map(|member| member.or_else(|| classes.next()))
            .collect::<Option<Vec<_>>>()
            .context("a variant without a class")?;
        let py = Py::union(members);
        Ok(match branches.iter().any(is_null) {
            true => py.optional(),
            false => py,
        })
    }

    /// An object, as one class, or as a union of a class for each shape.
    fn object(&mut self, value: &'a Value, schema: usize, name: &str) -> Result<Py> {
        let alternatives = self.alternatives(value, schema)?;
        if let [alternative] = alternatives.as_slice() {
            let alternative = alternative.clone();
            self.class(name.to_owned(), &alternative, schema)?;
            return Ok(Py::Named(name.to_owned()));
        }
        Ok(Py::union(self.variants(name, &alternatives, schema)?))
    }

    /// A class for each of `alternatives`, named for what tells it apart.
    fn variants(
        &mut self,
        hint: &str,
        alternatives: &[Alternative<'a>],
        schema: usize,
    ) -> Result<Vec<Py>> {
        let mut classes = Vec::new();
        for (alternative, suffix) in alternatives.iter().zip(suffixes(alternatives)) {
            let name = unique(&format!("{hint}{suffix}"), &mut self.taken);
            self.class(name.clone(), alternative, schema)?;
            classes.push(Py::Named(name));
        }
        Ok(classes)
    }

    fn class(&mut self, name: String, alternative: &Alternative<'a>, schema: usize) -> Result<()> {
        let mut fields = Vec::new();
        for (json, value, required) in &alternative.fields {
            let hint = format!("{name}{}", pascal(json));
            let py = self.expression(value, schema, &hint)?;
            let (py, absent) = match (required, value.get("default")) {
                (true, _) => (py, None),
                (false, Some(default)) => (py, Some(default.clone())),
                (false, None) => (py.optional(), Some(Value::Null)),
            };
            fields.push(Field {
                name: identifier(json),
                json: (*json).to_owned(),
                py,
                absent,
            });
        }
        self.classes.push(Class { name, fields });
        Ok(())
    }

    /// Each shape `value` takes: its own properties, with those of what it
    /// refers to and of each branch it flattens in.
    fn alternatives(&self, value: &'a Value, schema: usize) -> Result<Vec<Alternative<'a>>> {
        let required: BTreeSet<&str> = (value.get("required").and_then(Value::as_array))
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let own = Alternative {
            fields: (value.get("properties").and_then(Value::as_object))
                .into_iter()
                .flatten()
                .map(|(name, value)| (name.as_str(), value, required.contains(name.as_str())))
                .collect(),
        };
        let mut shapes = vec![own];
        if let Some(reference) = value.get("$ref").and_then(Value::as_str) {
            let target = &self.schemas[schema]["$defs"][def_name(reference)?];
            shapes = merged(&shapes, &self.flattened(target, schema)?);
        }
        if let Some(entries) = value.as_object()
            && let Some(branches) = choice(entries)
        {
            let mut each = Vec::new();
            for branch in branches {
                match is_null(branch) {
                    true => each.push(Alternative::default()),
                    false => each.extend(self.flattened(branch, schema)?),
                }
            }
            shapes = merged(&shapes, &each);
        }
        Ok(shapes)
    }

    fn flattened(&self, value: &'a Value, schema: usize) -> Result<Vec<Alternative<'a>>> {
        if let Some(reference) = value.get("$ref").and_then(Value::as_str)
            && !is_object(value)
        {
            let target = &self.schemas[schema]["$defs"][def_name(reference)?];
            return self.flattened(target, schema);
        }
        match is_object(value) {
            true => self.alternatives(value, schema),
            false => bail!("an object flattens in what is no object: {value}"),
        }
    }

    pub(super) fn render(&self) -> String {
        let mut names = Names::default();
        let mut classes: Vec<&Class> = self.classes.iter().collect();
        classes.sort_by(|a, b| a.name.cmp(&b.name));
        let rendered: Vec<String> = (classes.iter())
            .map(|class| render_class(class, &mut names))
            .collect();
        let aliases: Vec<String> = (ordered(&self.aliases).iter())
            .map(|(name, py)| {
                py.names(&mut names);
                render_alias(name, py)
            })
            .collect();
        let mut imports = vec![
            "from __future__ import annotations".to_owned(),
            String::new(),
            "from dataclasses import dataclass".to_owned(),
        ];
        let typing = Names {
            typing: names.typing,
            ..Names::default()
        };
        imports.extend(typing.imports(0));
        imports.push(String::new());
        imports.push("from . import _runtime".to_owned());
        let mut text = imports.join("\n") + "\n";
        for class in rendered {
            text += &format!("\n\n{class}");
        }
        if !aliases.is_empty() {
            text += "\n\n";
            text += &aliases.concat();
        }
        text
    }
}

/// An object: a type with properties, or one that flattens other objects
/// into its own.
fn is_object(value: &Value) -> bool {
    let has = |key: &str| value.get(key).is_some();
    let object = value.get("type") == Some(&"object".into());
    has("properties")
        || ((has("$ref") || object) && (has("oneOf") || has("anyOf")))
        || (has("$ref") && object)
}

fn choice(entries: &Map<String, Value>) -> Option<&[Value]> {
    (entries.get("oneOf").or_else(|| entries.get("anyOf")))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
}

fn literal_of(values: &[Value]) -> Py {
    let others: Vec<Value> = values
        .iter()
        .filter(|value| !value.is_null())
        .cloned()
        .collect();
    let py = Py::Literal(others.clone());
    match others.len() < values.len() {
        true => py.optional(),
        false => py,
    }
}

/// Each of `shapes` with each of `with`, the later fields replacing those of
/// the same name.
fn merged<'a>(shapes: &[Alternative<'a>], with: &[Alternative<'a>]) -> Vec<Alternative<'a>> {
    let mut merged = Vec::new();
    for shape in shapes {
        for other in with {
            let mut fields = shape.fields.clone();
            for field in &other.fields {
                match fields.iter_mut().find(|(name, ..)| *name == field.0) {
                    Some(existing) => *existing = (field.0, field.1, existing.2 || field.2),
                    None => fields.push(*field),
                }
            }
            merged.push(Alternative { fields });
        }
    }
    merged
}

/// What tells each alternative apart, for its class's name: the values of
/// its constant fields, such as a tag, else the required field that the
/// fewest others require.
fn suffixes(alternatives: &[Alternative<'_>]) -> Vec<String> {
    let required = |alternative: &Alternative<'_>| -> BTreeSet<String> {
        (alternative.fields.iter())
            .filter(|(_, _, required)| *required)
            .map(|(name, ..)| (*name).to_owned())
            .collect()
    };
    let shared = (alternatives.iter().map(required))
        .reduce(|shared, each| shared.intersection(&each).cloned().collect())
        .unwrap_or_default();
    let mut requiring: BTreeMap<String, usize> = BTreeMap::new();
    for name in alternatives.iter().flat_map(required) {
        *requiring.entry(name).or_default() += 1;
    }
    let mut taken = BTreeSet::new();
    (alternatives.iter().enumerate())
        .map(|(index, alternative)| {
            let tags: String = (alternative.fields.iter())
                .filter_map(|(_, value, _)| value.get("const")?.as_str())
                .map(pascal)
                .collect();
            let own = (alternative.fields.iter())
                .filter(|(name, _, required)| *required && !shared.contains(*name))
                .min_by_key(|(name, ..)| requiring.get(*name).copied().unwrap_or_default())
                .map(|(name, ..)| pascal(name))
                .unwrap_or_default();
            let suffix = [tags, own]
                .into_iter()
                .find(|suffix| !suffix.is_empty())
                .unwrap_or_else(|| format!("Variant{}", index + 1));
            unique(&suffix, &mut taken)
        })
        .collect()
}

fn render_class(class: &Class, names: &mut Names) -> String {
    let mut lines = vec![
        "@dataclass(frozen=True)".to_owned(),
        format!("class {}:", class.name),
    ];
    for field in &class.fields {
        field.py.names(names);
        let mut options = Vec::new();
        if field.name != field.json {
            options.push(format!("json={}", Value::from(field.json.as_str())));
        }
        if let Some(absent) = &field.absent {
            options.push(format!("absent={}", literal(absent)));
        }
        let default = match options.is_empty() {
            true => String::new(),
            false => format!(" = _runtime.field({})", options.join(", ")),
        };
        lines.push(format!(
            "    {}: {}{default}",
            field.name,
            field.py.render()
        ));
    }
    if class.fields.is_empty() {
        lines.push("    pass".to_owned());
    }
    lines.join("\n") + "\n"
}

fn render_alias(name: &str, py: &Py) -> String {
    let single = format!("{name} = {}\n", py.render());
    if single.len() <= super::py::LINE {
        return single;
    }
    let (open, members): (&str, Vec<String>) = match py {
        Py::Union(members) => ("Union", members.iter().map(Py::render).collect()),
        Py::Literal(values) => ("Literal", values.iter().map(literal).collect()),
        _ => return single,
    };
    let members: Vec<String> = members
        .iter()
        .map(|member| format!("    {member},\n"))
        .collect();
    format!("{name} = {open}[\n{}]\n", members.concat())
}

/// The aliases in an order where each comes after those it names, which
/// Python evaluates when it defines it.
fn ordered(aliases: &[(String, Py)]) -> Vec<(String, Py)> {
    let declared: BTreeSet<&str> = aliases.iter().map(|(name, _)| name.as_str()).collect();
    let mut pending: Vec<(String, Py, BTreeSet<String>)> = (aliases.iter())
        .map(|(name, py)| {
            let mut names = Names::default();
            py.names(&mut names);
            let needs = (names.declared.into_iter())
                .filter(|name| declared.contains(name.as_str()))
                .collect();
            (name.clone(), py.clone(), needs)
        })
        .collect();
    pending.sort_by(|a, b| a.0.cmp(&b.0));
    let mut done: BTreeSet<String> = BTreeSet::new();
    let mut ordered = Vec::new();
    while !pending.is_empty() {
        let ready = pending
            .iter()
            .position(|(_, _, needs)| needs.iter().all(|need| done.contains(need)))
            .unwrap_or(0);
        let (name, py, _) = pending.remove(ready);
        done.insert(name.clone());
        ordered.push((name, py));
    }
    ordered
}

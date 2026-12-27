//! The document's methods and types in terms every generated language
//! shares: records, string enums, unions and the types of their fields.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::{
    Error,
    document::{Document, Effect, MethodDescription},
    names::pascal,
};

/// The schema keywords the generators understand; a schema with another
/// one is refused.
const KEYWORDS: [&str; 20] = [
    "$ref",
    "additionalProperties",
    "allOf",
    "anyOf",
    "const",
    "default",
    "description",
    "enum",
    "format",
    "items",
    "maxItems",
    "maximum",
    "minItems",
    "minimum",
    "oneOf",
    "pattern",
    "properties",
    "required",
    "type",
    // A set arrives as a list, which bindings read as any other list.
    "uniqueItems",
];

/// Keywords that describe a schema without constraining it.
const ANNOTATIONS: [&str; 2] = ["default", "description"];

/// The most items of a fixed-length array that bindings spell out one by
/// one, as Python's `Tuple[int, int]` does.
const MAX_TUPLE: u64 = 16;

/// Formats of 64-bit integers, which travel as decimal strings.
const WIDE_FORMATS: [&str; 2] = ["int64", "uint64"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Any,
    Null,
    Bool,
    Integer,
    /// A 64-bit integer, a decimal string on the wire.
    WideInteger,
    Number,
    String,
    /// One constant string, such as a union member's tag.
    Literal(String),
    List(Box<Type>),
    Tuple(Vec<Type>),
    /// An object whose keys are any strings.
    Map(Box<Type>),
    Named(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub description: Option<String>,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Alias(Type),
    /// Strings, each spelt as on the wire.
    Enum(Vec<String>),
    Record(Vec<Field>),
    Union(Union),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// As spelt on the wire.
    pub name: String,
    pub ty: Type,
    pub required: bool,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Union {
    pub members: Vec<Type>,
    /// The field whose constant value tells the members apart, when every
    /// member is a record that carries one.
    pub tag: Option<Tag>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub field: String,
    /// The enum of the tag's values.
    pub values: String,
}

#[derive(Debug)]
pub struct Method {
    /// `shoal/<subject>/<operation>`.
    pub name: String,
    /// None for `shoal/initialize`.
    pub subject: Option<String>,
    pub operation: String,
    pub description: Option<String>,
    /// The required parameter that names what the method acts on, which
    /// bindings take first and by position.
    pub target: Option<Field>,
    /// The other parameters, required ones first.
    pub params: Vec<Field>,
    pub result: Type,
    /// The notification the method starts, with the type of its params.
    pub notification: Option<(String, Type)>,
    pub effect: Effect,
}

#[derive(Debug)]
pub struct Model {
    pub protocol: String,
    pub methods: Vec<Method>,
    pub definitions: BTreeMap<String, Definition>,
    /// The type of a failure's `error.data`.
    pub failure: Type,
    /// The JSON-RPC error code of every Shoal failure.
    pub failure_code: i64,
    /// Every failure code `error.data.code` carries.
    pub errors: Vec<String>,
    /// The events the notifications report, such as `space.changed`.
    pub events: Vec<String>,
}

impl Model {
    pub fn build(document: &Document) -> Result<Self, Error> {
        let mut builder = Builder {
            document,
            definitions: BTreeMap::new(),
        };
        for (name, schema) in &document.components.schemas {
            let definition = builder.definition(name, schema, &format!("schema {name}"))?;
            builder.declare(name, definition, &format!("schema {name}"))?;
        }
        let methods = (document.methods.iter())
            .map(|method| builder.method(method))
            .collect::<Result<Vec<_>, _>>()?;
        let failure = builder.ty(&document.failure.data, "Failure", "the failure's data")?;
        builder.name_tags();
        let mut model = Self {
            protocol: document.info.version.clone(),
            methods,
            definitions: builder.definitions,
            failure,
            failure_code: document.failure.code,
            errors: Vec::new(),
            events: Vec::new(),
        };
        model.errors = model.failure_codes()?;
        model.events = model.events();
        Ok(model)
    }

    pub fn record(&self, ty: &Type) -> Option<&[Field]> {
        match self.body(ty)? {
            Body::Record(fields) => Some(fields),
            Body::Alias(_) | Body::Enum(_) | Body::Union(_) => None,
        }
    }

    pub fn body(&self, ty: &Type) -> Option<&Body> {
        let Type::Named(name) = ty else { return None };
        Some(&self.definitions.get(name)?.body)
    }

    fn failure_codes(&self) -> Result<Vec<String>, Error> {
        let code =
            (self.record(&self.failure).into_iter().flatten()).find(|field| field.name == "code");
        match code.and_then(|code| self.body(&code.ty)) {
            Some(Body::Enum(values)) => Ok(values.clone()),
            _ => Err(Error::new(
                "the failure's data",
                "its `code` is no enum of the failure codes",
            )),
        }
    }

    /// For each notification's update variants: `<kind>.<update>` for each
    /// kind of record the variant carries or names by a key, else
    /// `<update>`.
    fn events(&self) -> Vec<String> {
        let mut events = BTreeSet::new();
        let notifications = (self.methods.iter()).filter_map(|method| method.notification.as_ref());
        for (_, params) in notifications {
            for field in self.record(params).into_iter().flatten() {
                let Some(Body::Union(union)) = self.body(&field.ty) else {
                    continue;
                };
                let Some(tag) = &union.tag else { continue };
                for member in &union.members {
                    let Some(update) = self.tag_value(member, &tag.field) else {
                        continue;
                    };
                    let kinds = self.carried_kinds(member, &tag.field);
                    if kinds.is_empty() {
                        events.insert(update.to_owned());
                    }
                    for kind in kinds {
                        events.insert(format!("{kind}.{update}"));
                    }
                }
            }
        }
        events.into_iter().collect()
    }

    fn tag_value<'a>(&'a self, member: &Type, tag: &str) -> Option<&'a str> {
        let field = self
            .record(member)?
            .iter()
            .find(|field| field.name == tag)?;
        match &field.ty {
            Type::Literal(value) => Some(value),
            _ => None,
        }
    }

    /// The tags of a tagged union that a field of `member` holds, or the
    /// values of the enum in the `tag` field of a record it holds, as a key
    /// names the kind of record it keys.
    fn carried_kinds(&self, member: &Type, tag: &str) -> Vec<String> {
        for field in self.record(member).into_iter().flatten() {
            match self.body(&field.ty) {
                Some(Body::Union(Union {
                    members,
                    tag: Some(tag),
                })) => {
                    return (members.iter())
                        .filter_map(|member| self.tag_value(member, &tag.field))
                        .map(str::to_owned)
                        .collect();
                }
                Some(Body::Record(fields)) => {
                    let named =
                        (fields.iter())
                            .filter(|field| field.name == tag)
                            .find_map(|field| match self.body(&field.ty) {
                                Some(Body::Enum(values)) => Some(values.clone()),
                                _ => None,
                            });
                    if let Some(values) = named {
                        return values;
                    }
                }
                _ => {}
            }
        }
        Vec::new()
    }
}

struct Builder<'a> {
    document: &'a Document,
    definitions: BTreeMap<String, Definition>,
}

/// The fields of one shape an object takes, and the branch of its union
/// that it comes from.
#[derive(Clone)]
struct Alternative {
    fields: Vec<Field>,
    branch: usize,
    /// The definition a branch that refers to one names.
    label: Option<String>,
}

impl Builder<'_> {
    fn declare(&mut self, name: &str, definition: Definition, place: &str) -> Result<(), Error> {
        match self.definitions.get(name) {
            Some(existing) if *existing == definition => Ok(()),
            Some(_) => Err(Error::new(
                place,
                format!("its type takes the name {name}, which another type has"),
            )),
            None => {
                self.definitions.insert(name.to_owned(), definition);
                Ok(())
            }
        }
    }

    /// Declare `definition`, which no schema of the document names, as
    /// `hint`, or else the first of `hint2`, `hint3` and on that neither a
    /// schema nor another type takes; the name it takes.
    fn synthesize(&mut self, hint: &str, definition: Definition) -> String {
        for number in 1.. {
            let name = match number {
                1 => hint.to_owned(),
                number => format!("{hint}{number}"),
            };
            if self.document.components.schemas.contains_key(&name) {
                continue;
            }
            match self.definitions.get(&name) {
                Some(existing) if *existing == definition => return name,
                Some(_) => continue,
                None => {
                    self.definitions.insert(name.clone(), definition);
                    return name;
                }
            }
        }
        unreachable!("an unbounded range ends")
    }

    fn method(&mut self, method: &MethodDescription) -> Result<Method, Error> {
        let place = format!("method {}", method.name);
        let (subject, operation) = match method.name.split('/').collect::<Vec<_>>()[..] {
            ["shoal", operation] => (None, operation.to_owned()),
            ["shoal", subject, operation] => (Some(subject.to_owned()), operation.to_owned()),
            _ => {
                return Err(Error::new(
                    &place,
                    "its name is not shoal/<subject>/<operation>",
                ));
            }
        };
        let hint = pascal(&format!("{}_{operation}", subject.as_deref().unwrap_or("")));
        let mut target = None;
        let mut params = Vec::new();
        for param in &method.params {
            let field = Field {
                name: param.name.clone(),
                ty: self.ty(
                    &param.schema,
                    &format!("{hint}{}", pascal(&param.name)),
                    &format!("{place}, param {}", param.name),
                )?,
                required: param.required,
                description: param.description.clone(),
            };
            if param.required && method.target.as_deref() == Some(param.name.as_str()) {
                target = Some(field);
            } else {
                params.push(field);
            }
        }
        let result = self.ty(
            &method.result.schema,
            &format!("{hint}Result"),
            &format!("{place}, result"),
        )?;
        let notification = match &method.notification {
            None => None,
            Some(name) => {
                let document = self.document;
                let described = (document.notifications.iter())
                    .find(|notification| notification.name == *name)
                    .ok_or_else(|| Error::new(&place, format!("starts the undescribed {name}")))?;
                let hint = pascal(name.rsplit('/').next().unwrap_or(name));
                let place = format!("notification {name}");
                Some((name.clone(), self.ty(&described.params, &hint, &place)?))
            }
        };
        Ok(Method {
            name: method.name.clone(),
            subject,
            operation,
            description: method.description.clone(),
            target,
            params,
            result,
            notification,
            effect: method.effect,
        })
    }

    /// What the schema `schema`, a definition of its own, defines.
    fn definition(&mut self, name: &str, schema: &Value, place: &str) -> Result<Definition, Error> {
        let description = description(schema);
        let object = checked(schema, place)?;
        let body = match object {
            None => Body::Alias(Type::Any),
            Some(object) => {
                if let Some(values) = string_enum(object) {
                    Body::Enum(values)
                } else if is_structured_object(object) {
                    let alternatives = self.alternatives(object, name, place)?;
                    self.shapes(name, alternatives)
                } else if let Some(members) = union_members(object) {
                    self.union(name, members, place)?
                } else {
                    Body::Alias(self.ty(schema, name, place)?)
                }
            }
        };
        Ok(Definition { description, body })
    }

    /// The type of what `schema` describes, declaring a definition named
    /// `hint` for an inline record, enum or union.
    fn ty(&mut self, schema: &Value, hint: &str, place: &str) -> Result<Type, Error> {
        let Some(object) = checked(schema, place)? else {
            return Ok(Type::Any);
        };
        if let Some(reference) = object.get("$ref") {
            return Ok(Type::Named(
                self.document.definition(place, reference)?.to_owned(),
            ));
        }
        if let Some(Value::Array(members)) = object.get("allOf")
            && let [member] = &members[..]
            && !is_structured_object(object)
        {
            return self.ty(member, hint, place);
        }
        if let Some(Value::String(value)) = object.get("const") {
            return Ok(Type::Literal(value.clone()));
        }
        if string_enum(object).is_some()
            || is_structured_object(object)
            || union_members(object).is_some()
        {
            let definition = self.definition(hint, schema, place)?;
            return Ok(Type::Named(self.synthesize(hint, definition)));
        }
        match object.get("type").and_then(Value::as_str) {
            Some("string") => {
                let format = object.get("format").and_then(Value::as_str);
                if format.is_some_and(|format| WIDE_FORMATS.contains(&format)) {
                    Ok(Type::WideInteger)
                } else {
                    Ok(Type::String)
                }
            }
            Some("integer") => Ok(Type::Integer),
            Some("number") => Ok(Type::Number),
            Some("boolean") => Ok(Type::Bool),
            Some("null") => Ok(Type::Null),
            Some("array") => self.array(object, hint, place),
            Some("object") => match object.get("additionalProperties") {
                Some(Value::Bool(_)) | None => Ok(Type::Map(Box::new(Type::Any))),
                Some(values) => {
                    let values = self.ty(values, &format!("{hint}Value"), place)?;
                    Ok(Type::Map(Box::new(values)))
                }
            },
            _ => Err(Error::new(
                place,
                "its schema names no type this generator reads",
            )),
        }
    }

    fn array(
        &mut self,
        object: &Map<String, Value>,
        hint: &str,
        place: &str,
    ) -> Result<Type, Error> {
        let items = object
            .get("items")
            .ok_or_else(|| Error::new(place, "an array without items"))?;
        if let Value::Array(items) = items {
            return self.tuple(items, hint, place);
        }
        let item = self.ty(items, &format!("{hint}Item"), &format!("{place}[]"))?;
        let length = |key: &str| object.get(key).and_then(Value::as_u64);
        match (length("minItems"), length("maxItems")) {
            (None, None) => Ok(Type::List(Box::new(item))),
            (Some(minimum), Some(maximum)) if minimum == maximum && minimum <= MAX_TUPLE => {
                let length = usize::try_from(minimum).unwrap_or_default();
                Ok(Type::Tuple(vec![item; length]))
            }
            (Some(minimum), Some(maximum)) if minimum == maximum => Err(Error::new(
                place,
                format!("an array of {minimum} items, more than a tuple of {MAX_TUPLE}"),
            )),
            _ => Err(Error::new(place, "an array whose length is a range")),
        }
    }

    /// A tuple whose items each have their own schema, as a Rust tuple's
    /// schema gives them.
    fn tuple(&mut self, items: &[Value], hint: &str, place: &str) -> Result<Type, Error> {
        let items = (items.iter().enumerate())
            .map(|(index, item)| {
                let hint = format!("{hint}Item{}", index + 1);
                self.ty(item, &hint, &format!("{place}[{index}]"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Type::Tuple(items))
    }

    /// Each shape an object takes: its own fields, with those of what it
    /// flattens in and each of its alternatives.
    fn alternatives(
        &mut self,
        object: &Map<String, Value>,
        hint: &str,
        place: &str,
    ) -> Result<Vec<Alternative>, Error> {
        let required: BTreeSet<&str> = (object.get("required").and_then(Value::as_array))
            .map(|required| required.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut own = Vec::new();
        if let Some(Value::Object(properties)) = object.get("properties") {
            for (name, schema) in properties {
                own.push(Field {
                    name: name.clone(),
                    ty: self.ty(
                        schema,
                        &format!("{hint}{}", pascal(name)),
                        &format!("{place}.{name}"),
                    )?,
                    required: required.contains(name.as_str()),
                    description: description(schema),
                });
            }
        }
        let mut alternatives = vec![Alternative {
            fields: own,
            branch: 0,
            label: None,
        }];
        if let Some(Value::Array(flattened)) = object.get("allOf") {
            for member in flattened {
                let members = self.member_alternatives(member, hint, place)?;
                alternatives = product(&alternatives, &members, |left, _| left);
            }
        }
        for key in ["oneOf", "anyOf"] {
            if let Some(Value::Array(branches)) = object.get(key) {
                let mut members = Vec::new();
                for (index, branch) in branches.iter().enumerate() {
                    let label = (branch.get("$ref").and_then(Value::as_str))
                        .and_then(|reference| reference.rsplit('/').next())
                        .map(str::to_owned);
                    let shapes = self.member_alternatives(branch, hint, place)?;
                    members.extend(shapes.into_iter().map(|shape| Alternative {
                        branch: index,
                        label: label.clone(),
                        ..shape
                    }));
                }
                alternatives = product(&alternatives, &members, |_, right| right);
            }
        }
        Ok(alternatives)
    }

    /// The shapes of an object that another flattens in or offers as an
    /// alternative.
    fn member_alternatives(
        &mut self,
        member: &Value,
        hint: &str,
        place: &str,
    ) -> Result<Vec<Alternative>, Error> {
        let Some(object) = checked(member, place)? else {
            return Err(Error::new(
                place,
                "flattens in a schema that allows anything",
            ));
        };
        if let Some(reference) = object.get("$ref") {
            let document = self.document;
            let name = document.definition(place, reference)?;
            let schema = &document.components.schemas[name];
            let object = checked(schema, place)?.ok_or_else(|| {
                Error::new(place, format!("flattens in {name}, which allows anything"))
            })?;
            if !is_structured_object(object) {
                return Err(Error::new(
                    place,
                    format!("flattens in {name}, which is no object"),
                ));
            }
            return self.alternatives(object, name, &format!("schema {name}"));
        }
        if !is_structured_object(object) {
            return Err(Error::new(place, "an alternative that is no object"));
        }
        self.alternatives(object, hint, place)
    }

    /// The record of one alternative, else a union of a record for each.
    fn shapes(&mut self, name: &str, alternatives: Vec<Alternative>) -> Body {
        if let [_] = &alternatives[..] {
            let fields = alternatives
                .into_iter()
                .next()
                .map(|shape| shape.fields)
                .unwrap_or_default();
            return Body::Record(fields);
        }
        Body::Union(self.members(name, alternatives))
    }

    /// A union of a member for each branch, each named for what tells it
    /// apart: a record for a branch of one shape, else a union of its own.
    fn members(&mut self, name: &str, alternatives: Vec<Alternative>) -> Union {
        let mut branches: Vec<(usize, Option<String>, Vec<Vec<Field>>)> = Vec::new();
        for shape in alternatives {
            match branches
                .iter_mut()
                .find(|(branch, ..)| *branch == shape.branch)
            {
                Some((.., shapes)) => shapes.push(shape.fields),
                None => branches.push((shape.branch, shape.label, vec![shape.fields])),
            }
        }
        if let [(_, _, shapes)] = &mut branches[..] {
            branches = (std::mem::take(shapes).into_iter().enumerate())
                .map(|(index, shape)| (index, None, vec![shape]))
                .collect();
        }
        let representatives: Vec<Vec<Field>> = (branches.iter())
            .map(|(.., shapes)| shapes.first().cloned().unwrap_or_default())
            .collect();
        let tag = tag_field(&representatives).filter(|field| {
            branches
                .iter()
                .all(|(.., shapes)| shares_literal(shapes, field))
        });
        let mut members = Vec::new();
        for (index, (_, label, shapes)) in branches.into_iter().enumerate() {
            let suffix = match (&tag, label) {
                (None, Some(label)) => label,
                _ => member_suffix(&representatives, index, tag.as_deref()),
            };
            let member = format!("{name}{suffix}");
            let body = match <[Vec<Field>; 1]>::try_from(shapes) {
                Ok([fields]) => Body::Record(fields),
                Err(shapes) => {
                    let shapes = (shapes.into_iter().enumerate())
                        .map(|(branch, fields)| Alternative {
                            fields,
                            branch,
                            label: None,
                        })
                        .collect();
                    Body::Union(self.members(&member, shapes))
                }
            };
            let definition = Definition {
                description: None,
                body,
            };
            members.push(Type::Named(self.synthesize(&member, definition)));
        }
        Union {
            members,
            tag: tag.map(|field| Tag {
                values: format!("{name}{}", pascal(&field)),
                field,
            }),
        }
    }

    /// A union of `members`, or an enum when each is a string constant or
    /// a string enum.
    fn union(&mut self, name: &str, members: &[Value], place: &str) -> Result<Body, Error> {
        if let Some(known) = open_enum(members) {
            let definition = Definition {
                description: None,
                body: Body::Enum(known),
            };
            let known = self.synthesize(&format!("{name}Known"), definition);
            return Ok(Body::Union(Union {
                members: vec![Type::Named(known), Type::String],
                tag: None,
            }));
        }
        let strings: Option<Vec<Vec<String>>> = (members.iter())
            .map(|member| {
                let object = checked(member, place).ok()??;
                match object.get("const") {
                    Some(Value::String(value)) => Some(vec![value.clone()]),
                    _ => string_enum(object),
                }
            })
            .collect();
        if let Some(strings) = strings {
            return Ok(Body::Enum(strings.concat()));
        }
        let mut alternatives = Vec::new();
        let mut others = Vec::new();
        for (index, member) in members.iter().enumerate() {
            match checked(member, place)? {
                Some(object) if is_structured_object(object) => {
                    let shapes = self.alternatives(object, name, place)?;
                    alternatives.extend(shapes.into_iter().map(|shape| Alternative {
                        branch: index,
                        ..shape
                    }));
                }
                _ => {
                    let hint = format!("{name}{}", index + 1);
                    others.push(self.ty(member, &hint, place)?);
                }
            }
        }
        let mut union = self.members(name, alternatives);
        if !others.is_empty() {
            union.tag = None;
            union.members.splice(0..0, others);
        }
        Ok(Body::Union(union))
    }

    /// Declare the enum of each tagged union's tags, or reuse the enum of
    /// its name when that holds the same values.
    fn name_tags(&mut self) {
        let mut tags = Vec::new();
        for (name, definition) in &self.definitions {
            let Body::Union(Union {
                members,
                tag: Some(tag),
            }) = &definition.body
            else {
                continue;
            };
            let values: Vec<String> = (members.iter())
                .filter_map(|member| match member {
                    Type::Named(member) => match &self.definitions.get(member)?.body {
                        Body::Record(fields) => fields.iter().find_map(|field| match &field.ty {
                            Type::Literal(value) if field.name == tag.field => Some(value.clone()),
                            _ => None,
                        }),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            tags.push((name.clone(), tag.values.clone(), values));
        }
        for (union, hint, values) in tags {
            let name = match self.definitions.get(&hint) {
                Some(Definition {
                    body: Body::Enum(existing),
                    ..
                }) if existing.iter().collect::<BTreeSet<_>>() == values.iter().collect() => hint,
                _ => {
                    let definition = Definition {
                        description: None,
                        body: Body::Enum(values),
                    };
                    self.synthesize(&hint, definition)
                }
            };
            if let Some(Definition {
                body: Body::Union(Union { tag: Some(tag), .. }),
                ..
            }) = self.definitions.get_mut(&union)
            {
                tag.values = name;
            }
        }
    }
}

/// `schema`'s keywords, or none for a schema that allows anything; an
/// error for a keyword the generators do not read.
fn checked<'a>(schema: &'a Value, place: &str) -> Result<Option<&'a Map<String, Value>>, Error> {
    match schema {
        Value::Bool(true) => Ok(None),
        Value::Object(object) if object.keys().all(|key| ANNOTATIONS.contains(&key.as_str())) => {
            Ok(None)
        }
        Value::Object(object) => {
            if let Some(keyword) = object.keys().find(|key| !KEYWORDS.contains(&key.as_str())) {
                return Err(Error::new(
                    place,
                    format!("its schema uses `{keyword}`, which this generator does not read"),
                ));
            }
            Ok(Some(object))
        }
        _ => Err(Error::new(
            place,
            format!("{schema} is no schema this generator reads"),
        )),
    }
}

fn description(schema: &Value) -> Option<String> {
    schema
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn string_enum(object: &Map<String, Value>) -> Option<Vec<String>> {
    let values = object.get("enum")?.as_array()?;
    values
        .iter()
        .map(|value| value.as_str().map(str::to_owned))
        .collect()
}

/// The known names of an open enum, whose members are those names and any
/// other string: the only schema a generator reads `not` in.
fn open_enum(members: &[Value]) -> Option<Vec<String>> {
    let [Value::Object(known), Value::Object(other)] = members else {
        return None;
    };
    let string = |object: &Map<String, Value>| object.get("type") == Some(&Value::from("string"));
    let only = |object: &Map<String, Value>, keys: &[&str]| {
        object.keys().all(|key| keys.contains(&key.as_str()))
    };
    let names = string_enum(known)?;
    let others = other.get("not")?.as_object()?;
    (string(known)
        && only(known, &["type", "enum", "description"])
        && string(other)
        && only(other, &["type", "not"])
        && only(others, &["enum"])
        && string_enum(others).as_ref() == Some(&names))
    .then_some(names)
}

/// An object with fields or alternatives, rather than a map.
fn is_structured_object(object: &Map<String, Value>) -> bool {
    let typed = object.get("type").and_then(Value::as_str) == Some("object")
        || (object.contains_key("properties") && !object.contains_key("type"));
    typed
        && (object.contains_key("properties")
            || object.contains_key("oneOf")
            || object.contains_key("anyOf")
            || object.contains_key("allOf"))
}

fn union_members(object: &Map<String, Value>) -> Option<&[Value]> {
    let members = object.get("oneOf").or_else(|| object.get("anyOf"))?;
    members.as_array().map(Vec::as_slice)
}

/// Every alternative of `first` with every one of `second`, a field of the
/// second replacing one of the same name, in the branch `branch` picks.
fn product(
    first: &[Alternative],
    second: &[Alternative],
    branch: fn(usize, usize) -> usize,
) -> Vec<Alternative> {
    let mut combined = Vec::new();
    for left in first {
        for right in second {
            let mut fields: Vec<Field> = (left.fields.iter())
                .filter(|field| !right.fields.iter().any(|other| other.name == field.name))
                .cloned()
                .collect();
            fields.extend(right.fields.iter().cloned());
            let label = right.label.clone().or_else(|| left.label.clone());
            let branch = branch(left.branch, right.branch);
            combined.push(Alternative {
                fields,
                branch,
                label,
            });
        }
    }
    combined
}

/// Whether every shape gives `field` one and the same constant value.
fn shares_literal(shapes: &[Vec<Field>], field: &str) -> bool {
    let values: BTreeSet<Option<&str>> = (shapes.iter())
        .map(|fields| {
            fields.iter().find_map(|each| match &each.ty {
                Type::Literal(value) if each.name == field => Some(value.as_str()),
                _ => None,
            })
        })
        .collect();
    values.len() == 1 && !values.contains(&None)
}

/// The field whose constant value differs in every alternative.
fn tag_field(alternatives: &[Vec<Field>]) -> Option<String> {
    let first = alternatives.first()?;
    first
        .iter()
        .map(|field| &field.name)
        .find(|name| {
            let values: Option<BTreeSet<&str>> = (alternatives.iter())
                .map(|fields| {
                    fields.iter().find_map(|field| match &field.ty {
                        Type::Literal(value) if field.name == **name => Some(value.as_str()),
                        _ => None,
                    })
                })
                .collect();
            values.is_some_and(|values| values.len() == alternatives.len())
        })
        .cloned()
}

/// What tells the alternative `index` apart in its record's name: its
/// tag's value, else its first required field that some other alternative
/// lacks, or of a lone alternative its first required field, else its
/// position.
fn member_suffix(alternatives: &[Vec<Field>], index: usize, tag: Option<&str>) -> String {
    let fields = &alternatives[index];
    let tagged = fields.iter().find_map(|field| match &field.ty {
        Type::Literal(value) if Some(field.name.as_str()) == tag => Some(pascal(value)),
        _ => None,
    });
    let distinct = || {
        (fields.iter())
            .filter(|field| field.required)
            .find(|field| {
                alternatives.len() == 1
                    || (alternatives.iter()).any(|other| {
                        !other
                            .iter()
                            .any(|each| each.required && each.name == field.name)
                    })
            })
            .map(|field| pascal(&field.name))
    };
    tagged
        .or_else(distinct)
        .unwrap_or_else(|| format!("{}", index + 1))
}

#[cfg(test)]
mod tests;

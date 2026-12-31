use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Filter, Filters, Kind, Property, Refusal, Type};

mod reading;

/// What a bracketed condition keeps of a set, as in
/// `s[priority>80 & !done]`: `|` binds loosest, then `&`, then `!`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Predicate {
    Any(Vec<Predicate>),
    All(Vec<Predicate>),
    Not(Box<Predicate>),
    State(Filter),
    /// A property that is yes or no, such as a space's `worktree`.
    Holds(Property),
    Compare(Comparison),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Comparison {
    pub property: Property,
    pub op: Op,
    pub value: Value,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub enum Op {
    #[serde(rename = "=")]
    Eq,
    #[serde(rename = "!=")]
    Ne,
    #[serde(rename = "<")]
    Lt,
    #[serde(rename = "<=")]
    Le,
    #[serde(rename = ">")]
    Gt,
    #[serde(rename = ">=")]
    Ge,
}

/// A property's value, or a literal a predicate compares one with. A size
/// counts bytes.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case", tag = "type", content = "value")]
#[schemars(rename = "PropertyValue")]
pub enum Value {
    Text(String),
    Number(u64),
    Bytes(u64),
    Bool(bool),
}

impl Predicate {
    pub(crate) fn parse(whole: &str, kind: Kind, text: &str) -> Result<Self, Refusal> {
        reading::parse(whole, kind, text)
    }

    /// The condition `filters` spell with `:`, `-` and `,`.
    pub fn of_filters(filters: &Filters) -> Self {
        let term = |term: &crate::Term| match term.negated {
            true => Self::Not(Box::new(Self::State(term.filter))),
            false => Self::State(term.filter),
        };
        let clauses = (filters.clauses().iter())
            .map(|clause| one_or(clause.iter().map(term).collect(), Self::Any))
            .collect();
        one_or(clauses, Self::All)
    }

    /// Whether a member keeps it, where `state` says which states the member
    /// is in and `value` gives its properties. A comparison with a value
    /// the member lacks does not hold.
    pub fn holds(
        &self,
        state: &impl Fn(Filter) -> bool,
        value: &impl Fn(Property) -> Option<Value>,
    ) -> bool {
        match self {
            Self::Any(parts) => parts.iter().any(|part| part.holds(state, value)),
            Self::All(parts) => parts.iter().all(|part| part.holds(state, value)),
            Self::Not(part) => !part.holds(state, value),
            Self::State(filter) => state(*filter),
            Self::Holds(property) => value(*property) == Some(Value::Bool(true)),
            Self::Compare(comparison) => {
                (value(comparison.property)).is_some_and(|held| comparison.holds(&held))
            }
        }
    }

    /// The states it names.
    pub fn states(&self) -> Vec<Filter> {
        let mut states = Vec::new();
        self.visit(&mut |atom| {
            if let Self::State(filter) = atom {
                states.push(*filter);
            }
        });
        states
    }

    /// The properties it reads.
    pub fn properties(&self) -> Vec<Property> {
        let mut properties = Vec::new();
        self.visit(&mut |atom| match atom {
            Self::Holds(property) => properties.push(*property),
            Self::Compare(comparison) => properties.push(comparison.property),
            _ => {}
        });
        properties
    }

    /// Whether every member it keeps is in the state `filter`.
    pub fn requires(&self, filter: Filter) -> bool {
        match self {
            Self::State(state) => *state == filter,
            Self::All(parts) => parts.iter().any(|part| part.requires(filter)),
            Self::Any(parts) => parts.iter().all(|part| part.requires(filter)),
            Self::Not(_) | Self::Holds(_) | Self::Compare(_) => false,
        }
    }

    fn visit(&self, atom: &mut impl FnMut(&Self)) {
        match self {
            Self::Any(parts) | Self::All(parts) => parts.iter().for_each(|part| part.visit(atom)),
            Self::Not(part) => part.visit(atom),
            _ => atom(self),
        }
    }

    fn write(&self, f: &mut fmt::Formatter<'_>, within: Binding) -> fmt::Result {
        let (parts, binding, joint) = match self {
            Self::Any(parts) => (parts, Binding::Any, " | "),
            Self::All(parts) => (parts, Binding::All, " & "),
            Self::Not(part) => {
                f.write_str("!")?;
                return part.write(f, Binding::Not);
            }
            Self::State(filter) => return write!(f, "{filter}"),
            Self::Holds(property) => return write!(f, "{property}"),
            Self::Compare(comparison) => return write!(f, "{comparison}"),
        };
        let grouped = within > binding;
        if grouped {
            f.write_str("(")?;
        }
        for (at, part) in parts.iter().enumerate() {
            if at > 0 {
                f.write_str(joint)?;
            }
            part.write(f, binding)?;
        }
        if grouped {
            f.write_str(")")?;
        }
        Ok(())
    }
}

/// How tightly an operator binds its operands: a part that binds more
/// loosely than what holds it takes parentheses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Binding {
    Any,
    All,
    Not,
}

fn one_or(mut parts: Vec<Predicate>, many: fn(Vec<Predicate>) -> Predicate) -> Predicate {
    match parts.len() {
        1 => parts.remove(0),
        _ => many(parts),
    }
}

impl Comparison {
    pub fn holds(&self, held: &Value) -> bool {
        use std::cmp::Ordering;
        let order = match (held, &self.value) {
            (Value::Number(held), Value::Number(value))
            | (Value::Bytes(held), Value::Bytes(value)) => held.cmp(value),
            (Value::Text(held), Value::Text(value)) => match held == value {
                true => Ordering::Equal,
                false => return self.op == Op::Ne,
            },
            (Value::Bool(held), Value::Bool(value)) => match held == value {
                true => Ordering::Equal,
                false => return self.op == Op::Ne,
            },
            _ => return false,
        };
        match self.op {
            Op::Eq => order.is_eq(),
            Op::Ne => order.is_ne(),
            Op::Lt => order.is_lt(),
            Op::Le => order.is_le(),
            Op::Gt => order.is_gt(),
            Op::Ge => order.is_ge(),
        }
    }
}

impl Op {
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Eq => "=",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
        }
    }

    /// The operator that says the same with its operands swapped.
    const fn swapped(self) -> Self {
        match self {
            Self::Eq | Self::Ne => self,
            Self::Lt => Self::Gt,
            Self::Le => Self::Ge,
            Self::Gt => Self::Lt,
            Self::Ge => Self::Le,
        }
    }
}

/// The units a size takes, largest first.
const BYTE_UNITS: [(&str, u64); 10] = [
    ("TiB", 1 << 40),
    ("GiB", 1 << 30),
    ("MiB", 1 << 20),
    ("KiB", 1 << 10),
    ("TB", 1_000_000_000_000),
    ("GB", 1_000_000_000),
    ("MB", 1_000_000),
    ("kB", 1_000),
    ("KB", 1_000),
    ("B", 1),
];

impl Type {
    /// The operators that compare its values.
    pub const fn operators(self) -> &'static [Op] {
        match self {
            Self::Number | Self::Bytes => &[Op::Eq, Op::Ne, Op::Lt, Op::Le, Op::Gt, Op::Ge],
            Self::Text | Self::Bool => &[Op::Eq, Op::Ne],
        }
    }

    /// The units its literals take, largest first; none for a type whose
    /// literals have none.
    pub fn units(self) -> Vec<&'static str> {
        match self {
            Self::Bytes => BYTE_UNITS.iter().map(|(name, _)| *name).collect(),
            Self::Text | Self::Number | Self::Bool => Vec::new(),
        }
    }
}

impl Property {
    /// A comparison it takes in a condition, such as `memory/free<10GiB`.
    pub fn comparison(self) -> String {
        let (op, value) = match self.value_type() {
            Type::Text => (Op::Eq, "\"text\""),
            Type::Number => (Op::Lt, "80"),
            Type::Bytes => (Op::Lt, "10GiB"),
            Type::Bool => (Op::Eq, "true"),
        };
        format!("{self}{}{value}", op.symbol())
    }
}

impl Value {
    pub const fn value_type(&self) -> Type {
        match self {
            Self::Text(_) => Type::Text,
            Self::Number(_) => Type::Number,
            Self::Bytes(_) => Type::Bytes,
            Self::Bool(_) => Type::Bool,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => {
                f.write_str("\"")?;
                for char in text.chars() {
                    if matches!(char, '"' | '\\') {
                        f.write_str("\\")?;
                    }
                    write!(f, "{char}")?;
                }
                f.write_str("\"")
            }
            Self::Number(number) => write!(f, "{number}"),
            Self::Bytes(bytes) => {
                let binary = BYTE_UNITS.iter().take(4);
                let unit = binary
                    .copied()
                    .find(|(_, size)| *bytes > 0 && bytes % size == 0);
                let (unit, size) = unit.unwrap_or(("B", 1));
                write!(f, "{}{unit}", bytes / size)
            }
            Self::Bool(value) => write!(f, "{value}"),
        }
    }
}

impl fmt::Display for Comparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}{}", self.property, self.op.symbol(), self.value)
    }
}

impl fmt::Display for Predicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, Binding::Any)
    }
}

#[cfg(test)]
pub(crate) mod tests;

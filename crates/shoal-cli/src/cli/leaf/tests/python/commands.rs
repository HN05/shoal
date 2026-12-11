use std::{
    any::TypeId,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use anyhow::{Context as _, Result, bail, ensure};
use clap::{Arg, ArgAction, Command};
use serde_json::Value;

use super::{
    Passthrough,
    py::{LINE, Names, Py, identifier},
};

/// A command as a function of the module.
pub(super) struct Function {
    pub(super) name: String,
    params: Vec<Param>,
    path: String,
    /// Each flag's encoding: a helper of the runtime and its arguments.
    options: Vec<(&'static str, String)>,
    positionals: Vec<String>,
    trailing: Option<String>,
    /// Whether the command fills its positional arguments from the last,
    /// so that one missing may come before one given.
    missing: bool,
    /// Each parameter's name, by its argument's id.
    names: BTreeMap<String, String>,
    /// The condition under which the command prints what it runs or
    /// fetches instead of its output, as a Python expression.
    passthrough: Option<String>,
    output: Py,
}

struct Param {
    name: String,
    py: Py,
    kind: ParamKind,
}

enum ParamKind {
    Positional { required: bool },
    Variadic,
    Keyword { default: Option<&'static str> },
}

/// The flags no command's function takes: what the runtime passes itself,
/// and what makes a command stream.
const LEFT_OUT: [&str; 2] = ["json", "follow"];

/// The parameter every function takes for what the command reads from
/// standard input.
const STDIN: &str = "stdin";

impl Function {
    /// The function of `command`, at `path`, which returns `output`, or
    /// what it passes through where `passthrough` says. It leaves out the
    /// root's global arguments, which every command takes, by their ids in
    /// `root`; a command's own argument may share an id with one.
    pub(super) fn of(
        command: &Command,
        path: &[&str],
        root: &BTreeSet<String>,
        (output, passthrough): (Py, &[Passthrough]),
    ) -> Result<Self> {
        let mut function = Self {
            name: identifier(path.last().context("an empty path")?),
            params: Vec::new(),
            path: path.join(" "),
            options: Vec::new(),
            positionals: Vec::new(),
            trailing: None,
            missing: command.is_allow_missing_positional_set(),
            names: BTreeMap::new(),
            passthrough: None,
            output,
        };
        let arguments = (command.get_arguments())
            .filter(|arg| !arg.is_hide_set())
            .filter(|arg| !(arg.is_global_set() && root.contains(arg.get_id().as_str())))
            .filter(|arg| !LEFT_OUT.contains(&arg.get_long().unwrap_or_default()))
            .filter(|arg| !matches!(arg.get_action(), ArgAction::Help | ArgAction::Version));
        for arg in arguments {
            function
                .take(arg)
                .with_context(|| format!("the argument {}", arg.get_id()))?;
        }
        function.pass_through(passthrough)?;
        function.take_stdin()?;
        if function.missing {
            function.leading_optionals_as_keywords();
        }
        // Python takes keyword-only parameters after the positional ones.
        (function.params).sort_by_key(|param| matches!(param.kind, ParamKind::Keyword { .. }));
        function.check_order()?;
        Ok(function)
    }

    pub(super) fn callable(mut self) -> Self {
        self.name = "__call__".into();
        self
    }

    fn take(&mut self, arg: &Arg) -> Result<()> {
        // A flag's parameter takes the flag's name, as people type it.
        let name = identifier(arg.get_long().unwrap_or(arg.get_id().as_str()));
        ensure!(
            self.params.iter().all(|param| param.name != name),
            "two arguments named {name}"
        );
        (self.names).insert(arg.get_id().to_string(), name.clone());
        let value = value_type(arg);
        match arg.is_positional() {
            true => self.positional(arg, name, value),
            false => self.flag(arg, name, value),
        }
    }

    /// Take what the command reads from standard input, such as
    /// `progress --steps`, as text or bytes.
    fn take_stdin(&mut self) -> Result<()> {
        let name = STDIN.to_owned();
        ensure!(
            self.params.iter().all(|param| param.name != name),
            "an argument named {name}"
        );
        self.keyword(name, Py::union(vec![Py::Str, Py::Bytes]), false);
        Ok(())
    }

    /// Return what the command passes through, besides its output, under
    /// the condition `arguments` give.
    fn pass_through(&mut self, arguments: &[Passthrough]) -> Result<()> {
        if arguments.is_empty() {
            return Ok(());
        }
        let mut conditions = Vec::new();
        for (id, value) in arguments {
            let name = self
                .names
                .get(*id)
                .with_context(|| format!("no argument {id}"))?;
            conditions.push(match value {
                None => format!("_runtime.given({name})"),
                Some(value) => format!(
                    "_runtime.given({name}) and str({name}) == {}",
                    Value::from(*value)
                ),
            });
        }
        self.passthrough = Some(conditions.join(" or "));
        let output = std::mem::replace(&mut self.output, Py::None);
        self.output = Py::union(vec![output, Py::Runtime("Passed")]);
        Ok(())
    }

    fn positional(&mut self, arg: &Arg, name: String, value: Py) -> Result<()> {
        let range = arg.get_num_args().context("no value count")?;
        if arg.is_last_set() {
            let py = Py::List(Box::new(value));
            self.keyword(name.clone(), py, arg.is_required_set());
            self.trailing = Some(name);
            return Ok(());
        }
        if range.max_values() > 1 {
            self.positionals.push(format!("*{name}"));
            self.params.push(Param {
                name,
                py: value,
                kind: ParamKind::Variadic,
            });
            return Ok(());
        }
        let required = arg.is_required_set();
        self.positionals.push(name.clone());
        self.params.push(Param {
            name,
            py: if required { value } else { value.optional() },
            kind: ParamKind::Positional { required },
        });
        Ok(())
    }

    fn flag(&mut self, arg: &Arg, name: String, value: Py) -> Result<()> {
        let flag = match (arg.get_long(), arg.get_short()) {
            (Some(long), _) => format!("--{long}"),
            (None, Some(short)) => format!("-{short}"),
            (None, None) => bail!("a flag without a name"),
        };
        let flag = Value::from(flag);
        let (py, encoding) = match arg.get_action() {
            ArgAction::SetTrue | ArgAction::SetFalse => {
                self.switch(name.clone(), Py::Bool, "False");
                self.options.push(("switch", format!("{flag}, {name}")));
                return Ok(());
            }
            ArgAction::Count => {
                self.switch(name.clone(), Py::Int, "0");
                self.options.push(("count", format!("{flag}, {name}")));
                return Ok(());
            }
            ArgAction::Set | ArgAction::Append => valued(arg, &flag, (&name, value))?,
            other => bail!("no function takes a flag that does {other:?}"),
        };
        self.keyword(name, py, arg.is_required_set());
        self.options.push(encoding);
        Ok(())
    }

    fn switch(&mut self, name: String, py: Py, default: &'static str) {
        self.params.push(Param {
            name,
            py,
            kind: ParamKind::Keyword {
                default: Some(default),
            },
        });
    }

    fn keyword(&mut self, name: String, py: Py, required: bool) {
        let (py, default) = match required {
            true => (py, None),
            false => (py.optional(), Some("None")),
        };
        self.params.push(Param {
            name,
            py,
            kind: ParamKind::Keyword { default },
        });
    }

    /// Each optional positional argument before a required one becomes a
    /// keyword parameter, which Python takes, while the command line keeps
    /// its place.
    fn leading_optionals_as_keywords(&mut self) {
        let last_required = (self.params.iter())
            .rposition(|param| matches!(param.kind, ParamKind::Positional { required: true }));
        for param in self.params.iter_mut().take(last_required.unwrap_or(0)) {
            if matches!(param.kind, ParamKind::Positional { required: false }) {
                param.kind = ParamKind::Keyword {
                    default: Some("None"),
                };
            }
        }
    }

    /// Python takes no required positional parameter after an optional one,
    /// nor one after a variadic one.
    fn check_order(&self) -> Result<()> {
        let mut optional = false;
        let mut variadic = false;
        for param in &self.params {
            match param.kind {
                ParamKind::Positional { required } => {
                    ensure!(!variadic, "a positional argument follows a variadic one");
                    ensure!(
                        !(required && optional),
                        "a required argument follows an optional one"
                    );
                    optional |= !required;
                }
                ParamKind::Variadic => {
                    ensure!(!variadic, "two variadic arguments");
                    variadic = true;
                }
                ParamKind::Keyword { .. } => {}
            }
        }
        Ok(())
    }

    pub(super) fn names(&self, names: &mut Names) {
        names.helpers = true;
        for param in &self.params {
            param.py.names(names);
        }
        self.output.names(names);
    }

    pub(super) fn render(&self) -> String {
        let signature = self.signature();
        let mut arguments = vec![Value::from(self.path.as_str()).to_string()];
        let positionals = format!("[{}]", self.positionals.join(", "));
        let options: Vec<String> = (self.options.iter())
            .map(|(helper, arguments)| format!("_runtime.{helper}({arguments})"))
            .collect();
        arguments.push(list(&options, 2));
        if !self.positionals.is_empty() || self.trailing.is_some() {
            arguments.push(positionals);
        }
        if let Some(trailing) = &self.trailing {
            arguments.push(format!("trailing={trailing}"));
        }
        if self.trailing.is_some() || self.missing {
            arguments.push("separated=False".into());
        }
        if self.missing {
            arguments.push("missing=True".into());
        }
        arguments.push(format!("stdin={STDIN}"));
        if let Some(condition) = &self.passthrough {
            arguments.push(format!("passthrough={condition}"));
        }
        let call = wrapped("    return _runtime.call(", &arguments, ")", 1);
        format!("{signature}\n{call}\n")
    }

    fn signature(&self) -> String {
        let mut params = Vec::new();
        let mut keywords_open = false;
        for param in &self.params {
            let annotation = param.py.render();
            match &param.kind {
                ParamKind::Positional { required: true } => {
                    params.push(format!("{}: {annotation}", param.name));
                }
                ParamKind::Positional { required: false } => {
                    params.push(format!("{}: {annotation} = None", param.name));
                }
                ParamKind::Variadic => {
                    keywords_open = true;
                    params.push(format!("*{}: {annotation}", param.name));
                }
                ParamKind::Keyword { default } => {
                    if !keywords_open {
                        keywords_open = true;
                        params.push("*".into());
                    }
                    params.push(match default {
                        Some(default) => format!("{}: {annotation} = {default}", param.name),
                        None => format!("{}: {annotation}", param.name),
                    });
                }
            }
        }
        let open = format!("def {}(", self.name);
        let close = format!(") -> {}:", self.output.render());
        wrapped(&open, &params, &close, 0)
    }
}

/// The type of a flag that takes values, and the helper that encodes it.
fn valued(
    arg: &Arg,
    flag: &Value,
    (name, value): (&str, Py),
) -> Result<(Py, (&'static str, String))> {
    let range = arg.get_num_args().context("no value count")?;
    let repeated = matches!(arg.get_action(), ArgAction::Append);
    let each = |py: Py| match repeated {
        true => Py::List(Box::new(py)),
        false => py,
    };
    if let Some(delimiter) = arg.get_value_delimiter() {
        let py = Py::List(Box::new(value));
        let delimiter = Value::from(delimiter.to_string());
        return Ok((py, ("delimited", format!("{flag}, {name}, {delimiter}"))));
    }
    Ok(match (range.min_values(), range.max_values()) {
        (1, 1) => (each(value), ("value", format!("{flag}, {name}"))),
        (0, 1) => (
            each(Py::union(vec![Py::Bool, value])),
            ("optional_value", format!("{flag}, {name}")),
        ),
        (min, max) if min == max => (
            each(Py::Tuple(vec![value; min])),
            ("values", format!("{flag}, {name}, {min}")),
        ),
        (min, max) => bail!("no function takes a flag of {min} to {max} values"),
    })
}

fn value_type(arg: &Arg) -> Py {
    let possible: Vec<Value> = (arg.get_possible_values().into_iter())
        .filter(|value| !value.is_hide_set())
        .map(|value| Value::from(value.get_name()))
        .collect();
    if let Some(Value::String(first)) = possible.first()
        && closed(arg, first)
    {
        return Py::Literal(possible);
    }
    let id = arg.get_value_parser().type_id();
    let integers = [
        TypeId::of::<u8>(),
        TypeId::of::<u16>(),
        TypeId::of::<u32>(),
        TypeId::of::<u64>(),
        TypeId::of::<usize>(),
        TypeId::of::<i8>(),
        TypeId::of::<i16>(),
        TypeId::of::<i32>(),
        TypeId::of::<i64>(),
        TypeId::of::<isize>(),
    ];
    if integers.iter().any(|integer| id == *integer) {
        Py::Int
    } else if id == TypeId::of::<f64>() || id == TypeId::of::<f32>() {
        Py::Float
    } else if id == TypeId::of::<PathBuf>() {
        Py::Runtime("PathArg")
    } else {
        Py::Runtime("Text")
    }
}

/// Whether the values `arg` lists, of which `first` is one, are all it
/// takes. A parser that lists only some, such as a selector's kinds for
/// completion, takes a selector of that kind or a number too.
fn closed(arg: &Arg, first: &str) -> bool {
    let probing = Arg::new("probe").value_parser(arg.get_value_parser().clone());
    let probing = Command::new("probe").no_binary_name(true).arg(probing);
    [format!("{first}2765"), "1".to_owned()]
        .iter()
        .all(|probe| probing.clone().try_get_matches_from([probe]).is_err())
}

/// `open`, `items` and `close` on one line when it fits, else each item on
/// a line of its own, `depth` levels in.
fn wrapped(open: &str, items: &[String], close: &str, depth: usize) -> String {
    let single = format!("{open}{}{close}", items.join(", "));
    if single.len() + 4 * depth <= LINE || items.is_empty() {
        return single;
    }
    let indent = "    ".repeat(depth + 1);
    let lines: Vec<String> = items
        .iter()
        .map(|item| format!("{indent}{item},\n"))
        .collect();
    let close_indent = "    ".repeat(depth);
    format!("{open}\n{}{close_indent}{close}", lines.concat())
}

/// A Python list of `items`, on one line or one per line, `depth` levels
/// in.
fn list(items: &[String], depth: usize) -> String {
    let single = format!("[{}]", items.join(", "));
    if single.len() + 4 * depth <= LINE || items.is_empty() {
        return single;
    }
    let indent = "    ".repeat(depth + 1);
    let lines: Vec<String> = items
        .iter()
        .map(|item| format!("{indent}{item},\n"))
        .collect();
    format!("[\n{}{}]", lines.concat(), "    ".repeat(depth))
}

#[cfg(test)]
mod tests;

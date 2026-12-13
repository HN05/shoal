use serde_json::Value;

use super::super::py::{LINE, Names};
use super::{Function, ParamKind, STDIN};

impl Function {
    pub(in super::super) fn names(&self, names: &mut Names) {
        names.helpers = true;
        for param in &self.params {
            param.py.names(names);
        }
        self.output.names(names);
    }

    pub(in super::super) fn render(&self) -> String {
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

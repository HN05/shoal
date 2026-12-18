use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use anyhow::{Context as _, Result, bail};
use serde_json::Value;
use shoal_protocol::test_support::pins::WRITE_PINS;

use super::{
    commands::Function,
    py::{Names, Py},
};

const HEADER: &str = "# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.\n";

/// The package's files that no test generates.
const HANDWRITTEN: [&str; 3] = ["_parse.py", "_runtime.py", "_stream.py"];

/// The package's directory below `src/python`.
const PACKAGE: &str = "shoal";

/// The subpackage that `shoal run generate` writes from the public API,
/// which these tests leave alone.
const RPC: &str = "rpc";

/// The Rust list that embeds each of the package's files in shoal-core.
const EMBEDDED: &str = "files.rs";

/// What the package's root offers of the runtime: the exceptions it raises
/// and what a command that passes its output through returns.
const EXPORTED: [&str; 6] = [
    "ApprovalDenied",
    "ApprovalPending",
    "Held",
    "OutputMismatch",
    "Passed",
    "ShoalError",
];

/// A module of the package: a group of commands, or the root.
#[derive(Default)]
struct Module {
    functions: Vec<Function>,
    /// The command of a group that runs without a subcommand.
    callable: Option<Function>,
    children: BTreeSet<String>,
}

/// What each command's function returns and the outcomes every command
/// shares, for `_outputs.py`.
pub(super) struct Outputs {
    pub(super) each: Vec<(String, Py, bool)>,
    pub(super) error: Py,
    pub(super) approval: Py,
    pub(super) held: Py,
}

/// Each generated file of the package, by its path below the package.
pub(super) fn package(
    functions: Vec<(Vec<String>, Function)>,
    types: String,
    outputs: &Outputs,
) -> BTreeMap<String, String> {
    let mut files: BTreeMap<String, String> = (modules(functions).iter())
        .map(|(path, module)| {
            let (file, depth) = location(path, module);
            (file, render_module(module, depth, path.is_empty()))
        })
        .collect();
    files.insert("types.py".into(), HEADER.to_owned() + &types);
    files.insert("_outputs.py".into(), render_outputs(outputs));
    files
}

/// The package's modules by their paths: the root, each group with the
/// groups below it, and each command's function in its group's module, or
/// as the module's own call where the group runs on its own.
fn modules(functions: Vec<(Vec<String>, Function)>) -> BTreeMap<Vec<String>, Module> {
    let groups: BTreeSet<Vec<String>> = (functions.iter())
        .flat_map(|(path, _)| (1..path.len()).map(|length| path[..length].to_vec()))
        .collect();
    let mut modules: BTreeMap<Vec<String>, Module> = BTreeMap::new();
    modules.insert(Vec::new(), Module::default());
    for group in &groups {
        modules.entry(group.clone()).or_default();
        let Some((name, parent)) = group.split_last() else {
            continue;
        };
        modules
            .entry(parent.to_vec())
            .or_default()
            .children
            .insert(name.clone());
    }
    for (path, function) in functions {
        match groups.contains(&path) {
            true => modules.entry(path).or_default().callable = Some(function.callable()),
            false => {
                let parent = path[..path.len() - 1].to_vec();
                modules.entry(parent).or_default().functions.push(function);
            }
        }
    }
    modules
}

/// The file of the module at `path`, below the package, and how many
/// packages below the root it sits: a module with groups below it is a
/// package of its own.
fn location(path: &[String], module: &Module) -> (String, usize) {
    match path.is_empty() || !module.children.is_empty() {
        true => {
            let parts = path.iter().map(String::as_str).chain(["__init__.py"]);
            (parts.collect::<Vec<_>>().join("/"), path.len())
        }
        false => (format!("{}.py", path.join("/")), path.len() - 1),
    }
}

/// The generated files below `src/python`, by their paths there: the
/// package's and the list that embeds each of its files.
pub(super) fn sources(package: BTreeMap<String, String>) -> BTreeMap<String, String> {
    let names = (package.keys().map(String::as_str)).chain(HANDWRITTEN);
    let embedded = embedded(names.collect());
    let mut sources: BTreeMap<String, String> = (package.into_iter())
        .map(|(file, text)| (format!("{PACKAGE}/{file}"), text))
        .collect();
    sources.insert(EMBEDDED.into(), embedded);
    sources
}

fn embedded(mut names: Vec<&str>) -> String {
    names.sort_unstable();
    let entries: Vec<String> = (names.iter())
        .map(|name| format!("    (\"{name}\", include_str!(\"{PACKAGE}/{name}\")),\n"))
        .collect();
    format!(
        "// Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with\n\
         // SHOAL_WRITE_PINS=1.\n\n\
         /// Each file of the package, by its path below the package.\n\
         #[rustfmt::skip]\n\
         pub(super) const FILES: [(&str, &str); {}] = [\n{}];\n",
        names.len(),
        entries.concat()
    )
}

fn render_module(module: &Module, depth: usize, root: bool) -> String {
    let mut names = Names::default();
    let mut functions: Vec<&Function> = module.functions.iter().collect();
    functions.sort_by(|a, b| a.name.cmp(&b.name));
    let functions: Vec<&Function> = module.callable.iter().chain(functions).collect();
    for function in &functions {
        function.names(&mut names);
    }
    let mut children: Vec<&str> = module.children.iter().map(String::as_str).collect();
    if root {
        names.runtime.extend(EXPORTED);
        children.push("types");
        children.sort_unstable();
    }
    if module.callable.is_some() {
        names.helpers = true;
    }
    let mut lines = vec![
        HEADER.trim_end().to_owned(),
        "from __future__ import annotations".into(),
        String::new(),
    ];
    lines.extend(names.imports(depth));
    if !children.is_empty() {
        lines.push(format!("from . import {}", children.join(", ")));
    }
    let mut text = lines.join("\n") + "\n";
    for function in functions {
        text += &format!("\n\n{}", function.render());
    }
    if module.callable.is_some() {
        text += "\n\n_runtime.callable_module(__name__)\n";
    }
    text
}

fn render_outputs(outputs: &Outputs) -> String {
    let mut names = Names::default();
    let mut entries = Vec::new();
    let mut lines = Vec::new();
    for (path, py, streamed) in &outputs.each {
        py.names(&mut names);
        entries.push(format!(
            "    {}: {},\n",
            Value::from(path.as_str()),
            py.render()
        ));
        if *streamed {
            lines.push(Value::from(path.as_str()).to_string());
        }
    }
    for shared in [&outputs.error, &outputs.approval, &outputs.held] {
        shared.names(&mut names);
    }
    let imports = names.imports(0).join("\n");
    format!(
        "{HEADER}from __future__ import annotations\n\n{imports}\n\nOUTPUTS = {{\n{}}}\n\
         LINES = frozenset({{{}}})\nERROR = {}\nAPPROVAL = {}\nHELD = {}\n",
        entries.concat(),
        lines.join(", "),
        outputs.error.render(),
        outputs.approval.render(),
        outputs.held.render(),
    )
}

/// Compare the generated files with the package's, or with
/// [`WRITE_PINS`] set, write them and delete the generated files that are no
/// longer.
pub(super) fn check(dir: &Path, files: &BTreeMap<String, String>) -> Result<()> {
    let present = generated_files(dir)?;
    if std::env::var_os(WRITE_PINS).is_some() {
        return write(dir, files, &present);
    }
    let mut differences = Vec::new();
    for (file, text) in files {
        match std::fs::read_to_string(dir.join(file)) {
            Ok(present) if present == *text => {}
            Ok(_) => differences.push(format!("{file} differs")),
            Err(_) => differences.push(format!("{file} is missing")),
        }
    }
    for file in present.iter().filter(|file| !files.contains_key(*file)) {
        differences.push(format!("{file} is no longer generated"));
    }
    if !differences.is_empty() {
        bail!(
            "the Python package in {} differs from what the commands give: {}; \
             once the change is meant, write it anew with {WRITE_PINS}=1",
            dir.display(),
            differences.join(", ")
        );
    }
    Ok(())
}

fn write(dir: &Path, files: &BTreeMap<String, String>, present: &BTreeSet<String>) -> Result<()> {
    for (file, text) in files {
        let path = dir.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        std::fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
    }
    for file in present.iter().filter(|file| !files.contains_key(*file)) {
        let path = dir.join(file);
        std::fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
    }
    Ok(())
}

/// The files below `dir`, which is `src/python`, that a test generates.
fn generated_files(dir: &Path) -> Result<BTreeSet<String>> {
    let mut files = BTreeSet::new();
    if dir.join(EMBEDDED).exists() {
        files.insert(EMBEDDED.to_owned());
    }
    let package = dir.join(PACKAGE);
    let mut pending = vec![package.clone()];
    while let Some(next) = pending.pop() {
        let entries = match std::fs::read_dir(&next) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error).with_context(|| format!("read {}", next.display())),
        };
        for entry in entries {
            let path = entry?.path();
            if path.is_dir() {
                if path != package.join(RPC) {
                    pending.push(path);
                }
                continue;
            }
            let relative = path.strip_prefix(&package)?.to_string_lossy().into_owned();
            if relative.ends_with(".py") && !HANDWRITTEN.contains(&relative.as_str()) {
                files.insert(format!("{PACKAGE}/{relative}"));
            }
        }
    }
    Ok(files)
}

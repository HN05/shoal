//! Generates the files that the repository commits from Shoal's public API:
//! the OpenRPC document, the Python and Lua bindings generated from it, and
//! the rules of selectors that the Lua bindings read.
//! See the [apps design](../../../docs/design/apps.md#the-committed-contract).
pub mod coverage;
pub mod document;
pub mod files;
pub mod lua;
pub mod model;
pub mod names;
pub mod python;
pub mod selectors;

use std::{fmt, path::Path};

use files::Generated;

/// Why the document gives no bindings: what it names, such as a method's
/// param, and what is wrong there.
#[derive(Debug, PartialEq, Eq)]
pub struct Error {
    pub place: String,
    pub message: String,
}

impl Error {
    pub fn new(place: &str, message: impl Into<String>) -> Self {
        Self {
            place: place.to_owned(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.message)
    }
}

impl std::error::Error for Error {}

/// Every generated file, from the checked-out source: the OpenRPC document,
/// then the bindings read from that document alone.
pub fn generate() -> Result<Generated, Error> {
    let mut generated = Generated::default();
    let text = shoal_rpc::openrpc::text();
    let document = document::Document::parse(&text)?;
    generated.insert(shoal_rpc::openrpc::COMMITTED_PATH, text);
    let model = model::Model::build(&document)?;
    generated.own(python::PACKAGE);
    for (path, text) in python::files(&model)? {
        generated.insert(path, text);
    }
    generated.own(lua::DIRECTORY);
    for (path, text) in lua::files(&model)? {
        generated.insert(path, text);
    }
    generated.insert(selectors::path(), selectors::module(&selectors::rules()));
    Ok(generated)
}

/// The report of how the generated files below `root`, the repository's
/// root, differ from the source, or `None` when they are current. A second
/// generation that writes other bytes fails the check.
pub fn check(root: &Path) -> Result<Option<String>, String> {
    let generated = generate().map_err(|error| error.to_string())?;
    let again = generate().map_err(|error| error.to_string())?;
    let nondeterministic = generated.nondeterministic(&again);
    if !nondeterministic.is_empty() {
        let paths: Vec<String> = (nondeterministic.iter())
            .map(|path| path.display().to_string())
            .collect();
        let paths = paths.join(", ");
        return Err(format!("a second generation wrote other bytes to {paths}"));
    }
    let differences = files::compare(root, &generated).map_err(|error| error.to_string())?;
    Ok((!differences.is_empty()).then(|| files::report(&generated, &differences)))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod test_support;

#[cfg(test)]
shoal_core::prepare_test_process!();

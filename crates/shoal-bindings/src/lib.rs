//! Renders the Python and Lua bindings from the OpenRPC document of Shoal's
//! public API, and the rules of selectors that the Lua bindings read.
//! See the [apps design](../../../docs/design/apps.md#bindings).
pub mod document;
pub mod lua;
pub mod model;
pub mod names;
pub mod python;
pub mod selectors;

use std::{collections::BTreeMap, fmt};

use document::Document;
use model::Model;

/// The OpenRPC document of the public API, as `shoal run generate` writes it
/// from the declarations.
pub const DOCUMENT: &str = include_str!("../openrpc.json");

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

/// The model of the methods and types that `document` declares.
pub fn model(document: &str) -> Result<Model, Error> {
    Model::build(&Document::parse(document)?)
}

/// The generated modules of the Lua library, by their paths below the
/// library's root: the bindings of `model` and the rules of selectors.
pub fn lua_modules(model: &Model) -> Result<BTreeMap<String, String>, Error> {
    let mut modules = lua::files(model)?;
    modules.insert(selectors::path(), selectors::module(&selectors::rules()));
    Ok(modules)
}

#[cfg(test)]
mod test_support;

#[cfg(test)]
shoal_core::prepare_test_process!();

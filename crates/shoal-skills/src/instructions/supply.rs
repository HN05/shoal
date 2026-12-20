use std::collections::BTreeMap;

use shoal_core::config::sources::EnabledSource;

use super::{
    assemble::{self, Assembly},
    read,
};
use crate::clones::Clones;

/// One source's instructions, as a pass writes them.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Supplied {
    pub(crate) source: String,
    pub(crate) location: String,
    /// None until the source reads, so its sections stay as last written.
    pub(crate) assembly: Option<Assembly>,
}

pub(crate) struct Gathered {
    pub(crate) supplied: Vec<Supplied>,
    /// Each source's read error, or None once it reads; a Git source not
    /// cloned yet has none, since its fetch reports why.
    pub(crate) reads: Vec<(String, Option<String>)>,
}

pub(crate) fn gather(
    sources: &[EnabledSource],
    clones: &Clones,
    lineages: &BTreeMap<String, Vec<String>>,
) -> Gathered {
    let mut gathered = Gathered {
        supplied: Vec::new(),
        reads: Vec::new(),
    };
    for source in sources {
        let Some(kind) = &source.instructions else {
            continue;
        };
        let assembly = clones.readable_root(source).and_then(|root| {
            let files = read::files(&root.join(&kind.path));
            let error = files.as_ref().err().map(|error| format!("{error:#}"));
            gathered.reads.push((source.name.clone(), error));
            files.ok().map(|files| assemble::assemble(&files, lineages))
        });
        gathered.supplied.push(Supplied {
            source: source.name.clone(),
            location: source.location.to_string(),
            assembly,
        });
    }
    gathered
}

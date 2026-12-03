//! What the enabled sources supply now, read from their files: a Git
//! source's clone or a directory source's directory.
use shoal_core::config::sources::{EnabledSource, Location};

use crate::{
    clones::Clones,
    read,
    select::{self, Selection, Supplied},
    skill::Skill,
};

pub(crate) struct Gathered {
    pub(crate) selection: Selection,
    /// Each source's read error, or `None` once it read; a Git source
    /// not cloned yet has none, since its fetch reports why.
    pub(crate) reads: Vec<(String, Option<String>)>,
}

/// The selection over `built_in` and what each of `sources` supplies.
pub(crate) fn gather(built_in: Vec<Skill>, sources: &[EnabledSource], clones: &Clones) -> Gathered {
    let mut supplied = Vec::new();
    let mut reads = Vec::new();
    for source in sources {
        let Some(kind) = &source.skills else {
            continue;
        };
        let root = match &source.location {
            Location::Git { .. } => clones.path(&source.name),
            Location::Directory(path) => path.clone(),
        };
        let cloned = matches!(source.location, Location::Directory(_)) || root.is_dir();
        let skills = if cloned {
            match read::skills(&root, kind) {
                Ok(skills) => {
                    reads.push((source.name.clone(), None));
                    Some(skills)
                }
                Err(error) => {
                    reads.push((source.name.clone(), Some(format!("{error:#}"))));
                    None
                }
            }
        } else {
            None
        };
        supplied.push(Supplied {
            source: source.name.clone(),
            skills,
        });
    }
    Gathered {
        selection: select::select(built_in, supplied),
        reads,
    }
}

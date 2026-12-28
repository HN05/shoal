use shoal_selectors::LeaseKind;

use super::{CatalogPart, Content};

impl Content {
    /// What names each of its entries in a path; none for a section
    /// without named entries.
    pub fn entry_names(&self) -> Vec<String> {
        match self {
            Self::Files { files } => names(files, |file| file.name.clone()),
            Self::AlertFiles { files } => names(files, |file| file.name.clone()),
            Self::Branches { branches } => names(branches, |listed| listed.branch.name.to_string()),
            Self::Jobs { jobs } => names(jobs, |job| job.name.clone()),
            Self::Checkpoints { checkpoints } => {
                names(checkpoints, |checkpoint| checkpoint.number.to_string())
            }
            Self::Edits { edits } => names(edits, |edit| edit.number.to_string()),
            Self::Leases(leases) => leases.names(),
            Self::MachineLeases(leases) => leases.names(),
            Self::Catalog(_) => CatalogPart::names(),
            Self::History { .. } => vec![LeaseKind::Sims.to_string()],
            _ => Vec::new(),
        }
    }

    /// It with only its entry `name`; the names of the entries it holds
    /// where it holds none of that name, or holds no named entries.
    pub fn entry(self, name: &str) -> Result<Self, Vec<String>> {
        let names = self.entry_names();
        // The name of a pool stands for each lease in it.
        match self {
            Self::Leases(leases) => {
                let named = leases.named(name);
                let found = named.each().next().is_some();
                return match found {
                    true => Ok(Self::Leases(Box::new(named))),
                    false => Err(names),
                };
            }
            Self::MachineLeases(leases) => {
                let named = leases.named(name);
                return match named.spaces.is_empty() {
                    true => Err(names),
                    false => Ok(Self::MachineLeases(Box::new(named))),
                };
            }
            Self::Catalog(catalog) => {
                let part = catalog.part(CatalogPart::parse(name)?)?;
                return Ok(Self::Catalog(Box::new(part)));
            }
            _ => {}
        }
        let Some(at) = names.iter().position(|each| each == name) else {
            return Err(names);
        };
        Ok(match self {
            Self::Files { files } => Self::Files {
                files: only(files, at),
            },
            Self::AlertFiles { files } => Self::AlertFiles {
                files: only(files, at),
            },
            Self::Branches { branches } => Self::Branches {
                branches: only(branches, at),
            },
            Self::Jobs { jobs } => Self::Jobs {
                jobs: only(jobs, at),
            },
            Self::Checkpoints { checkpoints } => Self::Checkpoints {
                checkpoints: only(checkpoints, at),
            },
            Self::Edits { edits } => Self::Edits {
                edits: only(edits, at),
            },
            Self::History { requests } => Self::History { requests },
            _ => return Err(names),
        })
    }
}

fn names<T>(entries: &[T], named: impl Fn(&T) -> String) -> Vec<String> {
    entries.iter().map(named).collect()
}

fn only<T>(entries: Vec<T>, at: usize) -> Vec<T> {
    entries.into_iter().skip(at).take(1).collect()
}

#[cfg(test)]
mod tests;

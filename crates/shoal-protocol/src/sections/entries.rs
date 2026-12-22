use super::Content;

impl Content {
    /// It with only its entry `name`; the names of the entries it holds
    /// where it holds none of that name, or holds no named entries.
    pub fn entry(self, name: &str) -> Result<Self, Vec<String>> {
        Ok(match self {
            Self::Files { files } => Self::Files {
                files: one(files, name, |file| file.name.clone())?,
            },
            Self::AlertFiles { files } => Self::AlertFiles {
                files: one(files, name, |file| file.name.clone())?,
            },
            Self::Branches { branches } => Self::Branches {
                branches: one(branches, name, |listed| listed.branch.name.to_string())?,
            },
            Self::Jobs { jobs } => Self::Jobs {
                jobs: one(jobs, name, |job| job.name.clone())?,
            },
            Self::Checkpoints { checkpoints } => Self::Checkpoints {
                checkpoints: one(checkpoints, name, |checkpoint| {
                    checkpoint.number.to_string()
                })?,
            },
            Self::Edits { edits } => Self::Edits {
                edits: one(edits, name, |edit| edit.number.to_string())?,
            },
            _ => return Err(Vec::new()),
        })
    }
}

/// The entry of `entries` that `named` names `name`, else every name.
fn one<T>(
    entries: Vec<T>,
    name: &str,
    named: impl Fn(&T) -> String,
) -> Result<Vec<T>, Vec<String>> {
    let names: Vec<String> = entries.iter().map(named).collect();
    match names.iter().position(|each| each == name) {
        Some(at) => Ok(entries.into_iter().skip(at).take(1).collect()),
        None => Err(names),
    }
}

#[cfg(test)]
mod tests;
